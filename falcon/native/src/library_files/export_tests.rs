use super::*;
use crate::{
    library_files::tests::fresh,
    roll_model::{FixturePublications, Node},
    support::{read_export_manifest, SELECTION_FILE},
};
use falcon_decode::{
    dir_class::Tags,
    walk::{self, DiskLister, WalkControl},
};
use std::{fs, sync::atomic::AtomicU64, time::Instant};

struct Tree {
    base: PathBuf,
    root: PathBuf,
    dirs: Vec<PathBuf>,
    publications: FixturePublications,
}

impl Tree {
    fn new(names: &[&[&str]]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "falcon-library-export-{}-{}-{}",
            std::process::id(),
            support::unix_secs(SystemTime::now()),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let root = base.join("library");
        fs::create_dir_all(&root).unwrap();
        let dirs = names
            .iter()
            .enumerate()
            .map(|(i, names)| {
                let dir = root.join(format!("shoot-{i}"));
                fs::create_dir(&dir).unwrap();
                for name in *names {
                    let pixels: Vec<_> = (0..6 * 4 * 3).map(|p| (p * 13 % 256) as u8).collect();
                    let jpeg = falcon_decode::encode_jpeg_rgb(&pixels, 6, 4, 90).unwrap();
                    fs::write(dir.join(name).with_extension("jpg"), jpeg).unwrap();
                }
                dir
            })
            .collect();
        Self {
            base,
            root,
            dirs,
            publications: FixturePublications::default(),
        }
    }

    fn snapshot(&self) -> Arc<RollSnapshot> {
        let root = Node::saving_fixture(0, self.root.clone(), &[]);
        let mut folders = BTreeMap::from([(0, root)]);
        for (i, dir) in self.dirs.iter().enumerate() {
            let ix = (i + 1) as u32;
            let mut shots = falcon_decode::scan_folder(dir).unwrap();
            shots.sort_by(|a, b| a.name.cmp(&b.name));
            let mut node = Node::saving_fixture(ix, dir.clone(), &shots);
            node.parent = Some(0);
            folders.insert(ix, node);
        }
        Arc::new(RollSnapshot::mark_fixture(folders))
    }

    fn pin(&self, snapshot: &Arc<RollSnapshot>) -> FileSelection {
        self.publications.select(snapshot, snapshot.file_photos())
    }

    fn dest(&self, i: usize) -> PathBuf {
        self.dirs[i].join(EXPORT_SUBFOLDER)
    }

    fn output(&self, i: usize, name: &str) -> PathBuf {
        self.dest(i).join(format!("{name}_proof.png"))
    }

    fn readiness(&self, collide: WebCollide) -> ExportReady {
        prepare_export(
            self.pin(&self.snapshot()),
            recipe(),
            ExportDestination::EachFolder,
        )
        .unwrap()
        .scan_cloud(collide)
        .unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.base).unwrap();
    }
}

fn recipe() -> ExportRecipe {
    ExportRecipe {
        long: 320,
        quality: 83,
        watermark: Some(Watermark {
            rgba: vec![166, 95, 230, 255],
            w: 1,
            h: 1,
            scale: 0.5,
            opacity: 0.7,
            pos_x: 0.7,
            pos_y: 0.3,
        }),
        auto_orient: true,
        suffix: Some("proof".into()),
        format: WebFormat::Png,
        raw_policy: RawExportPolicy::Skip,
    }
}

fn wait(actions: &FileActions, stamp: u64) -> ExportResult {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(result) = actions.take_export_result() {
            assert_eq!(result.stamp, stamp);
            assert!(!actions.busy.load(Ordering::SeqCst));
            assert!(!actions.export_progress().running.load(Ordering::Relaxed));
            return result;
        }
        assert!(Instant::now() < deadline, "export worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn run(actions: &FileActions, ready: ExportReady, cloud: ExportCloud) -> ExportResult {
    let stamp = actions.export_selection(ready, cloud).unwrap();
    wait(actions, stamp)
}

fn saved_turn(dir: &Path, name: &str, turn: u8) {
    let json = serde_json::json!({ "photos": {}, "rotations": { (name): turn } });
    fs::write(dir.join(SELECTION_FILE), json.to_string()).unwrap();
}

fn cloud_marker(path: &Path) -> bool {
    path.with_extension("online-only").is_file()
}

fn mark_cloud(path: &Path) {
    fs::write(path.with_extension("online-only"), []).unwrap();
}

#[test]
fn same_encoder_same_bytes_in_both_folders_and_duplicate_keys_count_once() {
    let tree = Tree::new(&[&["same", "pair"], &["same"]]);
    fs::write(
        tree.dirs[0].join("pair.dng"),
        b"generated undecodable RAW partner",
    )
    .unwrap();
    let shot = |dir: &Path| falcon_decode::scan_folder(dir).unwrap();
    assert!(shot(&tree.dirs[0]).iter().any(|s| s.has_jpg && s.has_raw));
    for (i, dir) in tree.dirs.iter().enumerate() {
        let reference = tree.base.join(format!("photo-view-{i}"));
        fs::create_dir(&reference).unwrap();
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), reference.join(entry.file_name())).unwrap();
        }
        let shots = shot(&reference);
        let recipe = recipe();
        let (_, failed) = support::export_web_run(
            &reference,
            &shots,
            &vec![1; shots.len()],
            0,
            1,
            recipe.long,
            recipe.quality,
            recipe.watermark,
            recipe.auto_orient,
            &HashMap::new(),
            recipe.suffix.as_deref(),
            recipe.format,
            recipe.raw_policy,
            WebCollide::NotAsked,
            &ExportProgress::default(),
        );
        assert!(!failed);
    }
    let snap = tree.snapshot();
    let selection = tree
        .publications
        .select(&snap, snap.file_photos().chain(snap.file_photos()));
    let plan = prepare_export(selection, recipe(), ExportDestination::EachFolder).unwrap();
    assert_eq!(plan.numbers().deliverables, 3);
    let actions = fresh();
    let result = run(
        &actions,
        plan.scan_cloud(WebCollide::NotAsked).unwrap(),
        ExportCloud::Skip,
    );
    assert_eq!(
        result.totals,
        ExportCounts {
            exported: 3,
            ..Default::default()
        }
    );
    assert_eq!(result.totals.total(), 3);
    for (i, names) in [&["same", "pair"][..], &["same"][..]]
        .into_iter()
        .enumerate()
    {
        for name in names {
            let reference = tree
                .base
                .join(format!("photo-view-{i}"))
                .join(EXPORT_SUBFOLDER);
            assert_eq!(
                fs::read(tree.output(i, name)).unwrap(),
                fs::read(reference.join(format!("{name}_proof.png"))).unwrap(),
            );
        }
    }
    assert!(!tree.root.join(EXPORT_SUBFOLDER).exists());
}

#[test]
fn records_are_merged_per_folder_and_a_fresh_walk_tags_exports() {
    let tree = Tree::new(&[&["same"], &["same"]]);
    fs::create_dir(tree.dest(0)).unwrap();
    let old = tree.dest(0).join("previous.jpg");
    fs::write(&old, b"previous export bytes").unwrap();
    let record = support::stat_rec(&old).unwrap();
    assert!(support::save_export_manifest(
        &tree.dest(0),
        BTreeMap::from([("previous.jpg".into(), record)]),
        BTreeMap::new(),
    ));
    let snap = tree.snapshot();
    let ready = prepare_export(tree.pin(&snap), recipe(), ExportDestination::EachFolder)
        .unwrap()
        .scan_cloud(WebCollide::NotAsked)
        .unwrap();
    let result = run(&fresh(), ready, ExportCloud::Skip);
    assert_eq!(result.destinations, vec![tree.dest(0), tree.dest(1)]);
    assert_eq!(result.take_in_for(&snap), ExportTakeIn::Walk);
    assert_eq!(result.take_in_for(&tree.snapshot()), ExportTakeIn::Unchanged);
    for i in 0..2 {
        let report = &result.folders[&tree.dirs[i]];
        assert_eq!(report.destination, tree.dest(i));
        assert!(!report.manifest_failed);
        let manifest = read_export_manifest(&tree.dest(i)).unwrap();
        assert!(manifest.sources.is_empty());
        assert_eq!(
            manifest.files.get("same_proof.png").copied(),
            support::stat_rec(&tree.output(i, "same"))
        );
        assert_eq!(
            manifest.files.get("previous.jpg").copied(),
            (i == 0).then_some(record)
        );
    }
    let mut folders = Vec::new();
    walk::walk(
        Arc::new(DiskLister),
        &tree.root,
        &crate::roll_view::app_walk_config(),
        &WalkControl::new(),
        &mut |folder| folders.push(folder),
        &|_| {},
    );
    for dir in &tree.dirs {
        let source = folders.iter().find(|folder| &folder.path == dir).unwrap();
        let export = folders
            .iter()
            .find(|folder| folder.path == dir.join(EXPORT_SUBFOLDER))
            .unwrap();
        assert!(export.tags.contains(Tags::EXPORT));
        assert_eq!(export.parent, Some(source.ix));
    }
}

#[test]
fn export_a_record_only_destination_still_needs_a_walk_when_another_is_new() {
    let tree = Tree::new(&[&["old"], &["new"]]);
    fs::create_dir(tree.dest(0)).unwrap();
    fs::write(tree.output(0, "old"), b"existing generated deliverable").unwrap();
    let snap = tree.snapshot();
    let ready = prepare_export(tree.pin(&snap), recipe(), ExportDestination::EachFolder)
        .unwrap()
        .scan_cloud(WebCollide::Skip)
        .unwrap();
    let result = run(&fresh(), ready, ExportCloud::Skip);
    assert_eq!(result.destinations, [tree.dest(1)]);
    assert_eq!(result.totals.skipped_existing, 1);
    let record_only = &result.changes[&tree.dest(0)];
    assert!(record_only.added_record && !record_only.created && !record_only.wrote_files);
    assert!(result.changes[&tree.dest(1)].created);
    assert_eq!(result.take_in_for(&snap), ExportTakeIn::Walk);
}

#[test]
fn one_collision_answer_applies_across_folders() {
    let tree = Tree::new(&[&["a"], &["a"]]);
    fs::create_dir(tree.dest(0)).unwrap();
    fs::write(tree.output(0, "a"), b"keep until approved").unwrap();
    let first = tree.readiness(WebCollide::Skip);
    assert_eq!(first.numbers().collisions, 1);
    assert_eq!(first.numbers().deliverables, 2);
    assert_eq!(
        first
            .folders()
            .map(|(_, counts)| counts.collisions)
            .collect::<Vec<_>>(),
        [1, 0]
    );
    assert!(!tree.dest(1).exists(), "the scans write nothing");
    let actions = fresh();
    let skipped = run(&actions, first, ExportCloud::Skip);
    assert_eq!(
        skipped.totals,
        ExportCounts {
            exported: 1,
            skipped_existing: 1,
            ..Default::default()
        }
    );
    assert_eq!(
        fs::read(tree.output(0, "a")).unwrap(),
        b"keep until approved"
    );
    let next = tree.readiness(WebCollide::Overwrite);
    assert_eq!(next.numbers().collisions, 2);
    let done = run(&actions, next, ExportCloud::Skip);
    assert!(done.stamp > skipped.stamp);
    assert_eq!(
        done.totals,
        ExportCounts {
            exported: 2,
            ..Default::default()
        }
    );
    assert_eq!(
        fs::read(tree.output(0, "a")).unwrap(),
        fs::read(tree.output(1, "a")).unwrap()
    );
}

#[test]
fn cloud_skip_never_sniffs_or_decodes_an_online_only_photo() {
    let tree = Tree::new(&[&["cloud"], &["local"]]);
    let cloud = tree.dirs[0].join("cloud.jpg");
    let snap = tree.snapshot();
    // The pinned listing still calls it a JPEG. Reading these generated bytes would now
    // reclassify it as unsupported and count a different outcome.
    let avif_header = b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00avifmif1miafMA1B";
    fs::write(&cloud, avif_header).unwrap();
    mark_cloud(&cloud);
    let plan = prepare_with(
        tree.pin(&snap),
        recipe(),
        ExportDestination::EachFolder,
        cloud_marker,
    )
    .unwrap()
    .scan_cloud(WebCollide::NotAsked)
    .unwrap();
    assert_eq!(
        (plan.numbers().cloud_only, plan.numbers().downloads),
        (1, 1)
    );
    assert_eq!(plan.folders().next().unwrap().1.cloud_only, 1);
    assert!(!tree.dest(0).exists());
    let actions = fresh();
    let stamp = actions
        .start_export(
            plan,
            ExportCloud::default(),
            |shot, keep, source, progress| {
                assert_ne!(shot.name, "cloud");
                raw_export::decode_web_pixels(shot, keep, source, progress)
            },
        )
        .unwrap();
    let result = wait(&actions, stamp);
    assert_eq!(
        result.totals,
        ExportCounts {
            exported: 1,
            skipped_cloud: 1,
            ..Default::default()
        }
    );
    assert_eq!(result.folders[&tree.dirs[0]].counts.skipped_cloud, 1);
    assert!(result.folders[&tree.dirs[0]].item_failures.is_empty());
    assert!(!tree.output(0, "cloud").exists());
    assert!(!tree.dest(0).exists());
}

#[test]
fn photo_view_uses_its_writer_after_a_pending_library_record() {
    let tree = Tree::new(&[&["pending"]]);
    let dest = tree.dest(0);
    fs::create_dir(&dest).unwrap();
    let output = tree.output(0, "pending");
    fs::write(&output, b"generated export").unwrap();
    let progress = ExportProgress::default();
    assert!(progress.begin_manifest(dest.clone(), Some((&tree.base.join("other-root"), false))));
    progress
        .lock_publication()
        .record("pending_proof.png".into(), support::stat_rec(&output));
    assert!(!progress.finish_manifest(&[]));
    assert!(progress.begin_manifest(dest.clone(), None));
    assert!(progress.finish_manifest(&[]));
    assert!(read_export_manifest(&dest).unwrap().files.contains_key("pending_proof.png"));
}

fn readiness_with_cloud_markers(tree: &Tree, collide: WebCollide) -> ExportReady {
    prepare_with(
        tree.pin(&tree.snapshot()),
        recipe(),
        ExportDestination::EachFolder,
        cloud_marker,
    )
    .unwrap()
    .scan_cloud(collide)
    .unwrap()
}

#[test]
fn cloud_orientation_counts_and_skips_only_its_photo_until_download_is_agreed() {
    let tree = Tree::new(&[&["cloud", "local"]]);
    let sidecar = falcon_decode::sidecar_path_for(&tree.dirs[0].join("cloud.jpg"), false);
    fs::write(&sidecar, b"<tiff:Orientation>6</tiff:Orientation>").unwrap();
    mark_cloud(&sidecar);
    let ready = readiness_with_cloud_markers(&tree, WebCollide::NotAsked);
    assert_eq!((ready.numbers().cloud_only, ready.numbers().downloads), (1, 1));
    let actions = fresh();
    let skipped = run(&actions, ready, ExportCloud::Skip);
    assert_eq!(
        skipped.totals,
        ExportCounts { exported: 1, skipped_cloud: 1, ..Default::default() },
    );
    assert!(!tree.output(0, "cloud").exists());
    let ready = readiness_with_cloud_markers(&tree, WebCollide::Skip);
    let done = run(&actions, ready, ExportCloud::Download);
    assert_eq!(
        done.totals,
        ExportCounts { exported: 1, skipped_existing: 1, ..Default::default() },
    );
    let png = png::Decoder::new(fs::File::open(tree.output(0, "cloud")).unwrap())
        .read_info().unwrap();
    assert_eq!((png.info().width, png.info().height), (4, 6));
}

#[test]
fn cloud_record_counts_affected_photos_and_merges_only_with_download_agreed() {
    let tree = Tree::new(&[&["a", "b"], &["c"]]);
    let dest = tree.dest(0);
    fs::create_dir(&dest).unwrap();
    let prior = dest.join("old.jpg");
    fs::write(&prior, b"generated older output").unwrap();
    let stat = support::stat_rec(&prior).unwrap();
    assert!(support::save_export_manifest(
        &dest, BTreeMap::from([("old.jpg".into(), stat)]), BTreeMap::new(),
    ));
    let record = dest.join(support::EXPORT_MANIFEST_FILE);
    let before = fs::read(&record).unwrap();
    mark_cloud(&record);
    let ready = readiness_with_cloud_markers(&tree, WebCollide::NotAsked);
    assert_eq!((ready.numbers().cloud_only, ready.numbers().downloads), (2, 2));
    let actions = fresh();
    let skipped = run(&actions, ready, ExportCloud::Skip);
    assert_eq!(
        skipped.totals,
        ExportCounts { exported: 1, skipped_cloud: 2, ..Default::default() },
    );
    assert_eq!(fs::read(&record).unwrap(), before);
    assert!(!tree.output(0, "a").exists());
    assert!(!tree.output(0, "b").exists());
    let ready = readiness_with_cloud_markers(&tree, WebCollide::Skip);
    let done = run(&actions, ready, ExportCloud::Download);
    assert_eq!(
        done.totals,
        ExportCounts { exported: 2, skipped_existing: 1, ..Default::default() },
    );
    assert!(!done.folders[&tree.dirs[0]].manifest_failed);
    let manifest = read_export_manifest(&dest).unwrap();
    assert_eq!(manifest.files.len(), 3);
    assert_eq!(manifest.files["old.jpg"], stat);
}

#[test]
fn library_export_prescans_use_the_listing_without_sniffing_photo_bytes() {
    let tree = Tree::new(&[&["listed"]]);
    let photo = tree.dirs[0].join("listed.jpg");
    let snapshot = tree.snapshot();
    // Reclassifying by bytes in either pre-scan would see AVIF and exclude this target.
    fs::write(&photo, b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00avifmif1miafMA1B").unwrap();
    let sidecar = falcon_decode::sidecar_path_for(&photo, false);
    fs::write(&sidecar, b"<tiff:Orientation>6</tiff:Orientation>").unwrap();
    mark_cloud(&sidecar); // Keep the photo local so even a cloud-aware sniff would read it.
    for destination in [ExportDestination::EachFolder, ExportDestination::Root] {
        let plan = prepare_export_with_cloud(tree.pin(&snapshot), recipe(), destination, cloud_marker)
            .unwrap();
        assert_eq!(plan.numbers().deliverables, 1, "{destination:?} collision scan");
        let ready = plan.scan_cloud(WebCollide::NotAsked).unwrap();
        assert_eq!(ready.numbers().downloads, 1, "{destination:?} cloud scan");
    }
}

#[test]
fn library_export_does_not_create_a_destination_when_every_photo_is_skipped() {
    let tree = Tree::new(&[&["cloud"], &[]]);
    fs::write(tree.dirs[1].join("raw.dng"), b"generated RAW").unwrap();
    mark_cloud(&tree.dirs[0].join("cloud.jpg"));
    let snapshot = tree.snapshot();
    for destination in [ExportDestination::EachFolder, ExportDestination::Root] {
        let ready = prepare_export_with_cloud(tree.pin(&snapshot), recipe(), destination, cloud_marker)
            .unwrap()
            .scan_cloud(WebCollide::NotAsked)
            .unwrap();
        let actions = fresh();
        let stamp = actions
            .start_export(ready, ExportCloud::Skip, |_, _, _, _| {
                panic!("skipped photo reached the decoder");
            })
            .unwrap();
        let done = wait(&actions, stamp);
        assert!(!done.interrupted);
        assert_eq!(
            done.totals,
            ExportCounts {
                skipped_cloud: 1,
                skipped_raw_only: 1,
                ..Default::default()
            },
        );
        assert!(done.destinations.is_empty());
        assert!(!tree.root.join(EXPORT_SUBFOLDER).exists(), "{destination:?}");
        assert!((0..2).all(|i| !tree.dest(i).exists()), "{destination:?}");
    }
}

#[test]
fn library_export_refuses_a_destination_that_cannot_be_created_before_decoding() {
    fn block_destination_at_first_candidate(path: &Path) -> bool {
        let parent = path.parent().unwrap();
        if path.with_extension("block-local-export").is_file() {
            fs::write(parent.join(EXPORT_SUBFOLDER), b"generated blocker").unwrap();
        } else if path.with_extension("block-root-export").is_file() {
            fs::write(parent.parent().unwrap().join(EXPORT_SUBFOLDER), b"generated blocker").unwrap();
        }
        cloud_marker(path)
    }

    for destination in [ExportDestination::EachFolder, ExportDestination::Root] {
        let tree = Tree::new(&[&["a-cloud", "b-first", "c-second"], &["d-good"]]);
        mark_cloud(&tree.dirs[0].join("a-cloud.jpg"));
        let ready = prepare_export_with_cloud(
            tree.pin(&tree.snapshot()),
            recipe(),
            destination,
            block_destination_at_first_candidate,
        )
        .unwrap()
        .scan_cloud(WebCollide::NotAsked)
        .unwrap();
        let (marker, blocked, exported) = match destination {
            ExportDestination::EachFolder => ("block-local-export", tree.dest(0), 1),
            ExportDestination::Root => ("block-root-export", tree.root.join(EXPORT_SUBFOLDER), 0),
        };
        // Put a file at the destination after the worker sees it missing, so create_dir fails.
        fs::write(tree.dirs[0].join("b-first").with_extension(marker), []).unwrap();
        let actions = fresh();
        let decoded = Arc::new(Mutex::new(Vec::new()));
        let seen = decoded.clone();
        let good_dest = tree.dest(1);
        let stamp = actions
            .start_export(ready, ExportCloud::Skip, move |shot, keep, source, progress| {
                seen.lock().unwrap().push((shot.name.clone(), good_dest.is_dir()));
                raw_export::decode_web_pixels(shot, keep, source, progress)
            })
            .unwrap();
        let done = wait(&actions, stamp);

        let os_error = fs::create_dir(&blocked).unwrap_err().to_string();
        let refused = |report: &ExportFolderResult, count| {
            assert!(
                matches!(
                    &report.folder_failure,
                    Some(ExportFolderFailure::Destination(WebFolderFailure::Create(reason))) if reason == &os_error
                ),
                "{destination:?}: {:?}",
                report.folder_failure,
            );
            assert_eq!(
                report.counts,
                ExportCounts { failed: count, ..Default::default() },
            );
            assert!(report.item_failures.is_empty());
        };
        refused(&done.folders[&tree.dirs[0]], 3);
        if destination == ExportDestination::Root {
            refused(&done.folders[&tree.dirs[1]], 1);
            assert!(decoded.lock().unwrap().is_empty());
        } else {
            assert!(tree.output(1, "d-good").is_file());
            assert_eq!(*decoded.lock().unwrap(), [("d-good".into(), true)]);
        }
        assert_eq!(fs::read(&blocked).unwrap(), b"generated blocker");
        assert!(!done.interrupted);
        assert_eq!(
            done.totals,
            ExportCounts {
                exported,
                failed: 4 - exported,
                ..Default::default()
            },
        );
        assert_eq!(actions.export_progress().done.load(Ordering::Relaxed), 4);
    }
}

#[test]
fn download_only_agrees_to_the_files_counted_after_the_collision_answer() {
    let tree = Tree::new(&[&["cloud", "existing"], &["late"]]);
    mark_cloud(&tree.dirs[0].join("cloud.jpg"));
    mark_cloud(&tree.dirs[0].join("existing.jpg"));
    fs::create_dir(tree.dest(0)).unwrap();
    fs::write(tree.output(0, "existing"), b"existing").unwrap();
    let snap = tree.snapshot();
    let plan = prepare_with(
        tree.pin(&snap),
        recipe(),
        ExportDestination::EachFolder,
        cloud_marker,
    )
    .unwrap()
    .scan_cloud(WebCollide::Skip)
    .unwrap();
    assert_eq!(
        (plan.numbers().cloud_only, plan.numbers().downloads),
        (1, 1)
    );
    mark_cloud(&tree.dirs[1].join("late.jpg"));
    let result = run(&fresh(), plan, ExportCloud::Download);
    assert_eq!(
        result.totals,
        ExportCounts {
            exported: 1,
            skipped_existing: 1,
            skipped_cloud: 1,
            ..Default::default()
        }
    );
    assert!(tree.output(0, "cloud").is_file());
    assert_eq!(fs::read(tree.output(0, "existing")).unwrap(), b"existing");
    assert!(!tree.output(1, "late").exists());
}

#[test]
fn library_export_turns_are_resolved_by_folder_after_the_writer_barrier() {
    let tree = Tree::new(&[&["same"], &["same"]]);
    let ready = tree.readiness(WebCollide::NotAsked);
    let dirs = tree.dirs.clone();
    let mut actions = fresh();
    actions.writer_ready = Arc::new(move |scope| {
        for dir in &dirs {
            assert!(scope.contains(dir));
            assert!(scope.contains(&dir.join(EXPORT_SUBFOLDER)));
        }
        saved_turn(&dirs[0], "same", 1);
        saved_turn(&dirs[1], "same", 2);
        true
    });
    let result = run(&actions, ready, ExportCloud::Skip);
    assert_eq!(result.totals.exported, 2);
    let dimensions = |i| {
        let reader = png::Decoder::new(fs::File::open(tree.output(i, "same")).unwrap())
            .read_info()
            .unwrap();
        (reader.info().width, reader.info().height)
    };
    // Swapping the saved-turn lookups puts the portrait in the other folder.
    assert_eq!(dimensions(0), (4, 6));
    assert_eq!(dimensions(1), (6, 4));
    assert_ne!(
        fs::read(tree.output(0, "same")).unwrap(),
        fs::read(tree.output(1, "same")).unwrap()
    );

    // A held editing session has newer turns than the saved copy, including same-named photos.
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let index = Arc::new(crate::identity::ShotIndex::first(0));
    let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
    store.install(index.clone(), Vec::new(), Vec::new());
    let list = Arc::new(Mutex::new(crate::identity::LiveList::new(
        Arc::new(Vec::new()),
        index,
    )));
    let saving =
        crate::library_persistence::bind(Default::default(), table, list, store, Rc::new(|| {}));
    let snap = tree.snapshot();
    for (&key, turn) in snap.order.photos.iter().zip([2, 1]) {
        let marks = snap.fixture_marks(&[key]);
        let change = saving
            .borrow_mut()
            .turn_many(&marks, crate::library_saving::Turn::To(turn));
        assert_eq!(change.changed.len(), 1);
    }
    let result = run(
        &actions,
        tree.readiness(WebCollide::Overwrite),
        ExportCloud::Skip,
    );
    assert_eq!(result.totals.exported, 2);
    assert_eq!(dimensions(0), (6, 4));
    assert_eq!(dimensions(1), (4, 6));
}

#[test]
fn cancel_midway_keeps_progress_results_and_records_from_both_folders() {
    let tree = Tree::new(&[&["a"], &["b", "c"], &["d"]]);
    let ready = tree.readiness(WebCollide::NotAsked);
    let actions = fresh();
    let stamp = actions
        .start_export(ready, ExportCloud::Skip, |shot, keep, source, progress| {
            assert_eq!(progress.total.load(Ordering::Relaxed), 4);
            if shot.name == "c" {
                assert_eq!(progress.done.load(Ordering::Relaxed), 2);
                progress.cancel.store(true, Ordering::Relaxed);
            }
            raw_export::decode_web_pixels(shot, keep, source, progress)
        })
        .unwrap();
    let result = wait(&actions, stamp);
    assert!(result.interrupted);
    assert_eq!(
        result.totals,
        ExportCounts {
            exported: 2,
            cancelled: 2,
            ..Default::default()
        }
    );
    assert_eq!(result.totals.total(), 4);
    assert_eq!(actions.export_progress().done.load(Ordering::Relaxed), 2);
    assert_eq!(actions.export_progress().total.load(Ordering::Relaxed), 4);
    for (i, name) in ["a", "b"].into_iter().enumerate() {
        let record = read_export_manifest(&tree.dest(i)).unwrap();
        assert_eq!(
            record.files.keys().map(String::as_str).collect::<Vec<_>>(),
            [format!("{name}_proof.png")]
        );
        assert!(tree.output(i, name).is_file());
        assert!(fs::read_dir(tree.dest(i)).unwrap().all(|entry| entry
            .unwrap()
            .path()
            .extension()
            .is_none_or(|ext| ext != "part")));
    }
    assert!(!tree.output(1, "c").exists());
    assert!(!tree.dest(2).exists());
}

#[test]
fn a_new_listing_refuses_prescan_and_final_press() {
    let tree = Tree::new(&[&["a"], &["b"]]);
    let snapshot = tree.snapshot();
    let pinned = tree.pin(&snapshot);
    tree.publications.publish(&tree.snapshot());
    assert!(matches!(
        prepare_export(pinned, recipe(), ExportDestination::EachFolder),
        Err(SubmitError::ListChanged { selected: 2 })
    ));
    let ready = tree.readiness(WebCollide::NotAsked);
    tree.publications.publish(&tree.snapshot());
    let a = fresh();
    let submitted = a.export_selection(ready, ExportCloud::Skip);
    if let Ok(stamp) = submitted {
        wait(&a, stamp);
    }
    assert_eq!(submitted, Err(SubmitError::ListChanged { selected: 2 }));
    assert!(!a.busy.load(Ordering::SeqCst));
    assert!(a.take_export_result().is_none());
    assert!(!tree.dest(0).exists());
    assert!(!tree.dest(1).exists());
}

fn root_recipe(suffix: Option<&str>) -> ExportRecipe {
    ExportRecipe {
        suffix: suffix.map(str::to_owned),
        format: WebFormat::Jpeg,
        ..recipe()
    }
}

#[test]
fn library_root_export_names_follow_the_shown_order_and_repeat() {
    let mut tree = Tree::new(&[&["IMG_0001"], &["IMG_0001"], &["IMG_0001"]]);
    for i in 1..3 {
        let parent = tree.root.join(format!("camera-{i}"));
        fs::create_dir(&parent).unwrap();
        let path = parent.join("Day2");
        fs::rename(&tree.dirs[i], &path).unwrap();
        tree.dirs[i] = path;
    }
    // The shown order is allowed to differ from folder numbers and from selection input order.
    let mut snap = tree.snapshot();
    let shown = Arc::get_mut(&mut snap).unwrap();
    let mut order = shown.order.photos.to_vec();
    order.swap(1, 2);
    shown.order.ranks = Arc::new(order.iter().enumerate().map(|(i, &key)| (key, i)).collect());
    shown.order.photos = Arc::new(order);
    let out = tree.root.join(EXPORT_SUBFOLDER);
    let actions = fresh();
    // Run the suffix first so dropping the family check would reuse its names without a suffix.
    for (suffix, stem) in [(Some("web"), "IMG_0001_web"), (None, "IMG_0001")] {
        let names = [
            format!("{stem}.jpg"),
            format!("{stem} (Day2).jpg"),
            format!("{stem} (Day2) 2.jpg"),
        ];
        let plan = || {
            let photos = snap.file_photos().rev().chain(snap.file_photos());
            prepare_export(
                tree.publications.select(&snap, photos),
                root_recipe(suffix),
                ExportDestination::Root,
            )
            .unwrap()
        };
        let first = plan();
        assert_eq!(
            first.numbers(),
            ExportNumbers {
                deliverables: 3,
                ..Default::default()
            }
        );
        assert_eq!(
            first.folders().collect::<Vec<_>>(),
            [(out.as_path(), first.numbers())]
        );
        let result = run(
            &actions,
            first.scan_cloud(WebCollide::NotAsked).unwrap(),
            ExportCloud::Skip,
        );
        assert_eq!(result.totals.exported, 3);
        assert_eq!(result.destinations, std::slice::from_ref(&out));
        let take_in = if suffix.is_some() {
            ExportTakeIn::Folders(vec![out.clone()])
        } else {
            ExportTakeIn::Walk
        };
        assert_eq!(result.take_in_for(&snap), take_in);
        assert!(result
            .folders
            .values()
            .all(|report| report.destination == out && !report.manifest_failed));
        let record = read_export_manifest(&out).unwrap();
        for (name, dir) in names
            .iter()
            .zip([&tree.dirs[0], &tree.dirs[2], &tree.dirs[1]])
        {
            assert_eq!(
                record.sources[name],
                dir.strip_prefix(&tree.root).unwrap().join("IMG_0001.jpg")
            );
            assert!(out.join(name).is_file());
        }
        assert!(tree
            .dirs
            .iter()
            .all(|dir| !dir.join(EXPORT_SUBFOLDER).exists()));
        let bytes: Vec<_> = names
            .iter()
            .map(|name| fs::read(out.join(name)).unwrap())
            .collect();
        let manifest_before_skip = fs::read(out.join(support::EXPORT_MANIFEST_FILE)).unwrap();
        let repeat = plan();
        assert_eq!(repeat.numbers().collisions, 3);
        let skipped = run(
            &actions,
            repeat.scan_cloud(WebCollide::Skip).unwrap(),
            ExportCloud::Skip,
        );
        assert_eq!(
            skipped.totals,
            ExportCounts {
                skipped_existing: 3,
                ..Default::default()
            }
        );
        assert!(skipped.destinations.is_empty());
        assert_eq!(
            fs::read(out.join(support::EXPORT_MANIFEST_FILE)).unwrap(),
            manifest_before_skip
        );
        for (name, old) in names.iter().zip(&bytes) {
            assert_eq!(&fs::read(out.join(name)).unwrap(), old);
            fs::write(out.join(name), b"replace this earlier export").unwrap();
        }
        let ready = plan().scan_cloud(WebCollide::Overwrite).unwrap();
        assert_eq!(ready.numbers().collisions, 3);
        assert_eq!(run(&actions, ready, ExportCloud::Skip).totals.exported, 3);
        for (name, old) in names.iter().zip(&bytes) {
            assert_eq!(&fs::read(out.join(name)).unwrap(), old);
        }
        assert_eq!(read_export_manifest(&out).unwrap().sources, record.sources);
        assert_eq!(
            fs::read_dir(&out).unwrap().count(),
            record.sources.len() + 1
        );
    }
}

#[test]
fn library_root_export_keeps_unowned_files_even_with_overwrite() {
    let tree = Tree::new(&[&["IMG_0001"], &["IMG_0001"]]);
    let out = tree.root.join(EXPORT_SUBFOLDER);
    fs::create_dir(&out).unwrap();
    let hand = out.join("IMG_0001_web.jpg");
    let old = out.join("IMG_0001_web (shoot-0).jpg");
    fs::write(&hand, b"placed by hand").unwrap();
    fs::write(&old, b"older export without provenance").unwrap();
    assert!(support::save_export_manifest(
        &out,
        BTreeMap::from([(
            "IMG_0001_web (shoot-0).jpg".into(),
            support::stat_rec(&old).unwrap()
        )]),
        BTreeMap::new(),
    ));
    let plan = prepare_export(
        tree.pin(&tree.snapshot()),
        root_recipe(Some("web")),
        ExportDestination::Root,
    )
    .unwrap();
    assert_eq!(
        plan.numbers(),
        ExportNumbers {
            deliverables: 2,
            ..Default::default()
        }
    );
    let result = run(
        &fresh(),
        plan.scan_cloud(WebCollide::Overwrite).unwrap(),
        ExportCloud::Skip,
    );
    assert_eq!(result.totals.exported, 2);
    assert_eq!(fs::read(hand).unwrap(), b"placed by hand");
    assert_eq!(fs::read(old).unwrap(), b"older export without provenance");
    let record = read_export_manifest(&out).unwrap();
    assert_eq!(record.files.len(), 3);
    assert_eq!(
        record.sources,
        BTreeMap::from([
            (
                "IMG_0001_web (shoot-0) 2.jpg".into(),
                PathBuf::from("shoot-0").join("IMG_0001.jpg")
            ),
            (
                "IMG_0001_web (shoot-1).jpg".into(),
                PathBuf::from("shoot-1").join("IMG_0001.jpg")
            ),
        ])
    );
}

#[test]
fn library_root_export_writes_the_finished_pair_and_turns_then_flushes_on_cancel() {
    let tree = Tree::new(&[&["pair"], &["pair"], &["third"], &["fourth"]]);
    fs::write(
        tree.dirs[0].join("pair.dng"),
        b"generated undecodable RAW partner",
    )
    .unwrap();
    assert!(falcon_decode::scan_folder(&tree.dirs[0])
        .unwrap()
        .iter()
        .any(|s| s.has_jpg && s.has_raw));
    let snap = tree.snapshot();
    let plan = prepare_export(tree.pin(&snap), recipe(), ExportDestination::Root).unwrap();
    let ready = plan.scan_cloud(WebCollide::NotAsked).unwrap();
    let dirs = tree.dirs.clone();
    let out = tree.root.join(EXPORT_SUBFOLDER);
    let destination = out.clone();
    let mut actions = fresh();
    actions.writer_ready = Arc::new(move |scope| {
        assert_eq!(scope.len(), dirs.len() + 1);
        assert!(scope.contains(&destination));
        assert!(dirs.iter().all(|dir| scope.contains(dir)));
        saved_turn(&dirs[1], "pair", 1);
        true
    });
    let record_path = out.join(support::EXPORT_MANIFEST_FILE);
    let before_flush = record_path.clone();
    let stamp = actions
        .start_export(
            ready,
            ExportCloud::Skip,
            move |shot, keep, source, progress| {
                assert_eq!(progress.total.load(Ordering::Relaxed), 4);
                assert_eq!(source, WebPixelSource::Finished);
                if progress.done.load(Ordering::Relaxed) == 2 {
                    assert!(
                        !before_flush.exists(),
                        "the shared record is flushed once, when the run stops"
                    );
                    progress.cancel.store(true, Ordering::Relaxed);
                }
                raw_export::decode_web_pixels(shot, keep, source, progress)
            },
        )
        .unwrap();
    let result = wait(&actions, stamp);
    assert!(result.interrupted);
    assert_eq!(result.destinations, std::slice::from_ref(&out));
    assert_eq!(
        result.totals,
        ExportCounts {
            exported: 2,
            cancelled: 2,
            ..Default::default()
        }
    );
    assert_eq!(actions.export_progress().done.load(Ordering::Relaxed), 2);
    let record = read_export_manifest(&out).unwrap();
    assert_eq!(record.files.len(), 2);
    assert_eq!(
        record.sources,
        BTreeMap::from([
            (
                "pair_proof.png".into(),
                PathBuf::from("shoot-0").join("pair.jpg")
            ),
            (
                "pair_proof (shoot-1).png".into(),
                PathBuf::from("shoot-1").join("pair.jpg")
            ),
        ])
    );
    for (name, wide, high) in [("pair_proof.png", 6, 4), ("pair_proof (shoot-1).png", 4, 6)] {
        let image = png::Decoder::new(fs::File::open(out.join(name)).unwrap())
            .read_info()
            .unwrap();
        assert_eq!((image.info().width, image.info().height), (wide, high));
    }
    assert_eq!(fs::read_dir(&out).unwrap().count(), 3);
    assert_eq!(result.take_in_for(&tree.snapshot()), ExportTakeIn::Unchanged);
    assert_eq!(result.take_in_for(&snap), ExportTakeIn::Folders(vec![out.clone()]));
    use crate::{
        roll_layout::CellSize,
        roll_model::{Category, Progress, RollModel},
    };
    let mut model = RollModel::start(
        Arc::new(DiskLister),
        tree.root.clone(),
        crate::roll_view::app_walk_config(),
        960.0,
        CellSize::MEDIUM,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        model.install_ready(16);
        if let Some(live) = model
            .snapshot()
            .filter(|s| s.progress == Progress::Finished)
        {
            let export = live
                .folders
                .values()
                .find(|folder| folder.path.as_path() == out)
                .unwrap();
            assert!(export.record.tags.contains(Tags::EXPORT));
            assert_eq!(export.parent, Some(0));
            let group = live
                .order
                .slices
                .iter()
                .find(|slice| slice.folders.contains(&export.ix))
                .unwrap();
            assert_eq!(group.category, Category::Exports);
            assert_eq!(
                group.holder.as_deref(),
                tree.root.file_name().and_then(|n| n.to_str())
            );
            assert_eq!(group.ranks.len(), 2);
            break;
        }
        assert!(Instant::now() < deadline, "export folder walk timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn library_root_export_does_not_expand_overwrite_to_a_name_that_changes_after_the_scan() {
    let tree = Tree::new(&[&["a"], &["b"]]);
    let snap = tree.snapshot();
    let actions = fresh();
    let plan = prepare_export(
        tree.publications.select(&snap, snap.file_photos().take(1)),
        recipe(),
        ExportDestination::Root,
    )
    .unwrap();
    assert_eq!(
        run(
            &actions,
            plan.scan_cloud(WebCollide::NotAsked).unwrap(),
            ExportCloud::Skip
        )
        .totals
        .exported,
        1
    );
    let out = tree.root.join(EXPORT_SUBFOLDER);
    let targets = out.clone();
    let plan = prepare_export(tree.pin(&snap), recipe(), ExportDestination::Root).unwrap();
    assert_eq!(plan.numbers().collisions, 1);
    let ready = plan.scan_cloud(WebCollide::Overwrite).unwrap();
    let stamp = actions
        .start_export(
            ready,
            ExportCloud::Skip,
            move |shot, keep, source, progress| {
                fs::write(
                    targets.join(format!("{}_proof.png", shot.name)),
                    b"arrived during export",
                )
                .unwrap();
                raw_export::decode_web_pixels(shot, keep, source, progress)
            },
        )
        .unwrap();
    let result = wait(&actions, stamp);
    assert_eq!(
        result.totals,
        ExportCounts {
            failed: 2,
            ..Default::default()
        }
    );
    for (dir, name) in tree.dirs.iter().zip(["a_proof.png", "b_proof.png"]) {
        assert_eq!(fs::read(out.join(name)).unwrap(), b"arrived during export");
        assert_eq!(
            result.folders[dir].item_failures[&WebItemFailure::DestinationChanged],
            1
        );
    }
    assert_eq!(read_export_manifest(&out).unwrap().sources.len(), 1);
    assert_eq!(fs::read_dir(out).unwrap().count(), 3);
}

#[test]
fn library_root_export_counts_downloads_using_the_renamed_output() {
    let tree = Tree::new(&[&["same"], &["same"]]);
    let snap = tree.snapshot();
    let actions = fresh();
    let plan = prepare_export(
        tree.publications.select(&snap, snap.file_photos().take(1)),
        recipe(),
        ExportDestination::Root,
    )
    .unwrap();
    assert_eq!(
        run(
            &actions,
            plan.scan_cloud(WebCollide::NotAsked).unwrap(),
            ExportCloud::Skip
        )
        .totals
        .exported,
        1
    );
    for dir in &tree.dirs {
        mark_cloud(&dir.join("same.jpg"));
    }
    let ready = prepare_export_with_cloud(
        tree.pin(&snap),
        recipe(),
        ExportDestination::Root,
        cloud_marker,
    )
    .unwrap()
    .scan_cloud(WebCollide::Skip)
    .unwrap();
    assert_eq!(
        ready.numbers(),
        ExportNumbers {
            collisions: 1,
            deliverables: 2,
            cloud_only: 1,
            downloads: 1
        }
    );
    assert_eq!(
        run(&actions, ready, ExportCloud::Download).totals,
        ExportCounts {
            exported: 1,
            skipped_existing: 1,
            ..Default::default()
        }
    );

    // Make the photos local. Ignoring the blocked record would now export both of them.
    for dir in &tree.dirs {
        fs::remove_file(dir.join("same.online-only")).unwrap();
    }
    // A valid stand-in record marked online-only supplies no ownership during the count.
    let out = tree.root.join(EXPORT_SUBFOLDER);
    let record = out.join(support::EXPORT_MANIFEST_FILE);
    mark_cloud(&record);
    let before = fs::read(&record).unwrap();
    let ready = prepare_export_with_cloud(
        tree.pin(&snap),
        recipe(),
        ExportDestination::Root,
        cloud_marker,
    )
    .unwrap()
    .scan_cloud(WebCollide::NotAsked)
    .unwrap();
    assert_eq!(
        ready.numbers(),
        ExportNumbers {
            collisions: 0,
            deliverables: 2,
            cloud_only: 2,
            downloads: 2
        }
    );
    assert_eq!(
        run(&actions, ready, ExportCloud::Skip).totals,
        ExportCounts {
            skipped_cloud: 2,
            ..Default::default()
        }
    );
    assert_eq!(fs::read(&record).unwrap(), before);
}

#[test]
fn failure_reasons_and_raw_only_skips_account_for_every_photo() {
    let tree = Tree::new(&[
        &["not-writable"],
        &["a-empty", "b-fail", "c-ok"],
        &["unreadable-review"],
    ]);
    fs::write(tree.dirs[1].join("raw-only.dng"), b"generated RAW").unwrap();
    fs::create_dir_all(tree.dest(0).join(support::EXPORT_MANIFEST_FILE)).unwrap();
    fs::create_dir(tree.dest(1)).unwrap();
    fs::write(tree.output(1, "a-empty"), []).unwrap();
    fs::write(
        tree.dirs[2].join(SELECTION_FILE),
        b"malformed generated review data",
    )
    .unwrap();
    let actions = fresh();
    let ready = tree.readiness(WebCollide::NotAsked);
    let stamp = actions
        .start_export(ready, ExportCloud::Skip, |shot, keep, source, progress| {
            if shot.name == "b-fail" {
                Err(raw_export::WebPixelError::Failed(
                    "generated decode refusal".into(),
                ))
            } else {
                raw_export::decode_web_pixels(shot, keep, source, progress)
            }
        })
        .unwrap();
    let done = wait(&actions, stamp);
    assert!(!done.interrupted);
    assert_eq!(
        done.totals,
        ExportCounts {
            exported: 1,
            failed: 4,
            skipped_raw_only: 1,
            ..Default::default()
        }
    );
    assert_eq!(done.totals.total(), 6);
    assert_eq!(actions.export_progress().done.load(Ordering::Relaxed), 6);
    assert!(matches!(
        done.folders[&tree.dirs[0]].folder_failure,
        Some(ExportFolderFailure::Destination(
            WebFolderFailure::UnsafeRecord
        ))
    ));
    assert_eq!(
        done.folders[&tree.dirs[1]].item_failures,
        BTreeMap::from([
            (WebItemFailure::EmptyDestination, 1),
            (
                WebItemFailure::DecodeOrEncode("generated decode refusal".into()),
                1
            ),
        ]),
    );
    assert!(matches!(
        done.folders[&tree.dirs[2]].folder_failure,
        Some(ExportFolderFailure::SavedTurns(PeekWhy::Damaged))
    ));
}

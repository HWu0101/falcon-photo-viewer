use super::*;
#[path = "publication_selection.rs"]
mod publication_selection;
#[path = "tests_take_in.rs"]
mod tests_take_in;
use crate::{identity::Folders, library_record::FileFacts};
use falcon_decode::{
    dir_class::Platform,
    walk::{RootFacts, WalkLimits},
    FolderScan, Shot, SrcKind, SubDir, WalkListing,
};
use std::{
    io,
    path::Path,
    time::{Instant, UNIX_EPOCH},
};

fn shot(dir: &Path, i: usize) -> Shot {
    Shot {
        id: i,
        name: format!("p{i:06}"),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(dir.join(format!("p{i:06}.jpg"))),
        kind: SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: None,
    }
}

#[test]
fn walk_lends_primary_paths_to_date_lookup_and_moves_them_into_capture() {
    use crate::support::{date_cache_capture::Capture, date_cache_format::{self, Cache, ReadRow},
        date_cache_placement::Limits, date_cache_read::Reader, date_cache_write};
    use crate::library_record::SHOT_BUILDS;
    use crate::read_scheduler::DriveScheduler;
    use crate::support::volume::VolumeKind;
    for inherited in [false, true] {
        let top = std::env::temp_dir().join(format!("falcon-listed-primaries-{}-{inherited}", std::process::id()));
        let dir = top.join("listed");
        std::fs::create_dir(&top).unwrap();
        std::fs::create_dir(&dir).unwrap();
        let mut pair = shot(&dir, 0);
        pair.raw = Some(dir.join("paired.raw"));
        pair.has_raw = true;
        let mut raw = shot(&dir, 1);
        raw.raw = raw.jpg.take(); raw.has_raw = true; raw.has_jpg = false;
        let mut unsupported = shot(&dir, 2);
        unsupported.has_jpg = false;
        let outside = shot(&top, 3);
        let primary = pair.jpg.as_ref().unwrap().clone();
        std::fs::write(&primary, []).unwrap();
        let meta = std::fs::metadata(&primary).unwrap();
        let modified = meta.modified().unwrap();
        let source_ptr = |p: &PathBuf| p.as_os_str().as_encoded_bytes().as_ptr() as usize;
        let moved = [source_ptr(pair.jpg.as_ref().unwrap()), source_ptr(raw.raw.as_ref().unwrap())];
        let expected = vec![primary.clone(), raw.raw.as_ref().unwrap().clone(),
            dir.join(outside.jpg.as_ref().unwrap().file_name().unwrap())];
        let shots = vec![pair, raw, unsupported, outside];
        let metadata = shots.iter().flat_map(|s| s.jpg.iter().chain(&s.raw)).map(|p| (p.clone(), meta.clone())).collect();
        let scan = FolderScan { shots, metadata, appledouble: 0, enumerate_ms: 0, headers_ms: 0,
            finish_ms: 0, header_reads: 0, readers: 1, changed_sources: HashSet::new() };
        let result = FolderResult { ix: 0, parent: None, path: dir.clone(), depth: 0, tags: Tags::NONE,
            state: walk::FolderState::Complete(Box::new(walk::CompleteFolder { scan, online_only: 0, subfolders: 0,
                facts: RootFacts::default(), listing_started: Instant::now(), directory_stamp: None })) };
        let mut reader = Reader::new(DriveScheduler::new(VolumeKind::InternalSsd, 1, 1));
        let capture = Capture::new(Limits::new(0, 100));
        if inherited {
            let row = ReadRow::from_read(primary.strip_prefix(&top).unwrap(), modified, Some(9), 147).unwrap();
            assert!(date_cache_format::write(&top, &Cache { flags: date_cache_format::TREE, rows: vec![row] }));
            reader.ancestors(&dir, &|| false);
            capture.above(Some(top.clone()));
        }
        SHOT_BUILDS.with(|n| n.set(0));
        let (mut prepared, paths) = Prepared::from_walk(result, true);
        reader.folder_paths(&dir, &mut prepared.record, &paths, &|| false);
        assert_eq!(prepared.record.date(0), if inherited { DateSlot::Known(9) } else { DateSlot::Unread });
        if inherited { assert_eq!(prepared.record.aspect(0), 147); }
        capture.folder_paths(0, None, dir.clone(), 0, &prepared.record, false, paths);
        assert_eq!(SHOT_BUILDS.with(|n| n.get()), 0);
        assert_eq!(&capture.listed_storage(0)[..2], &moved);
        assert!(!capture.status().0);
        capture.walk_ended();
        assert!(capture.status().0);
        for row in [0, 1, 3] {
            capture.accepted(PhotoKey { folder: 0, row }, DateSlot::KnownAbsent, 147, true);
        }
        let batch = capture.batch().unwrap();
        assert!(batch.request.folders[0].listed.as_ref().unwrap() == &expected);
        assert_eq!(batch.request.reads.len(), if inherited { 2 } else { 3 });
        let receipt = date_cache_write::submit(batch.request).recv().unwrap();
        assert!(receipt.success);
        assert_eq!(receipt.saved_reads.len(), if inherited { 2 } else { 3 });
        capture.acknowledge(batch.mark, &receipt);
        assert!(capture.batch().is_none());
        std::fs::remove_dir_all(top).unwrap();
    }
}
fn node(ix: u32, parent: Option<u32>, path: &str, n: usize, children: usize, tags: Tags) -> Node {
    let dir = Path::new(path);
    let shots: Vec<_> = (0..n).map(|i| shot(dir, i)).collect();
    let record = FolderRecord::from_shots(FolderIx::of(path), tags, &shots, |_| {
        Some(FileFacts {
            len: 1,
            modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + ix as u64 * 100)),
            cloud: false,
            hidden_system: false,
        })
    });
    Node {
        ix,
        parent,
        path: Arc::new(dir.to_path_buf()),
        children,
        record: Arc::new(record), number_plan: Arc::default(),
        fallback: Arc::from([]),
        month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true,
    }
}

/// Folder keeps Picks and exports in their respective groups while settling each run's capture
/// dates at once and anchoring the same photo through a reorder.
#[test]
fn b3_order_groups_exports_and_reorders_dates_once_with_photo_anchor() {
    let mut c = Core::new(400.0, CellSize::MEDIUM);
    c.apply(Command::FolderSort((crate::support::SortMethod::Taken, false)));
    c.install(node(0, None, "R", 1, 4, Tags::NONE));
    c.install(node(1, Some(0), "R/b", 1, 2, Tags::NONE));
    c.install(node(2, Some(0), "R/a", 2, 0, Tags::NONE));
    c.install(node(3, Some(1), "R/b/camera", 2, 0, Tags::NONE));
    c.install(node(4, Some(1), "R/b/edited", 1, 0, Tags::NONE)); // third-party edits MIX
    c.install(node(5, Some(0), "R/Picks", 2, 0, Tags::FALCON_OWN.with(Tags::PICKS)));
    c.install(node(
        6,
        Some(0),
        "R/output",
        2,
        0,
        Tags::EXPORT.with(Tags::FALCON_OWN),
    ));
    let first = c.build();
    assert_eq!(
        first
            .order
            .slices
            .iter()
            .map(|s| (s.name.as_ref(), s.category == Category::Exports))
            .collect::<Vec<_>>(),
        [("R", false), ("a", false), ("b", false), ("output", true), ("Picks", false)]
    );
    assert_eq!(first.order.photos.iter().filter(|k| k.folder == 5).count(), 2);
    let key = PhotoKey { folder: 3, row: 0 };
    let rank = first.order.ranks[&key];
    let scroll = first.layout.tile_rect(rank).unwrap().y + 0.25;
    let anchor = first.anchor(scroll, 50.0).unwrap();
    let unchanged = first.order.photos.clone();
    c.apply(Command::Dates(vec![(key, DateSlot::Known(10), 147)]));
    let partial = c.build();
    assert_eq!(partial.order.photos, unchanged, "no partial-date jump");
    c.apply(Command::Dates(vec![
        (PhotoKey { folder: 1, row: 0 }, DateSlot::Known(30), 147),
        (PhotoKey { folder: 3, row: 1 }, DateSlot::Known(20), 147),
        (PhotoKey { folder: 4, row: 0 }, DateSlot::Known(0), 147),
    ]));
    let ready = c.build();
    let s = ready.order.slices.iter().find(|s| s.root == 1).unwrap();
    assert_eq!(
        &ready.order.photos[s.ranks.clone()],
        &[
            PhotoKey { folder: 4, row: 0 },
            key,
            PhotoKey { folder: 3, row: 1 },
            PhotoKey { folder: 1, row: 0 }
        ]
    );
    assert!(s.dates_settled);
    assert_eq!(ready.date_reorders, 1);
    let restored = ready.restore(anchor, 50.0).unwrap();
    assert_eq!(
        ready
            .layout
            .tile_rect(ready.order.ranks[&anchor.photo])
            .unwrap()
            .y
            - restored,
        anchor.offset
    );
    assert_eq!(c.build().date_reorders, 1);
    assert_eq!(
        first.folders[&3].record.date(0),
        DateSlot::Unread,
        "published snapshot stays immutable"
    );
    assert_eq!(ready.folders[&3].record.date(0), DateSlot::Known(10));
}

/// Falsifier: filter via disk reads or hide a failed folder as if it were an empty successful one.
#[test]
fn b3_filter_and_failed_folder_state_come_only_from_records() {
    let mut c = Core::new(960.0, CellSize::MEDIUM);
    c.install(node(0, None, "R", 1, 3, Tags::NONE));
    c.install(node(1, Some(0), "R/hidden", 1, 0, Tags::HIDDEN));
    let mut failed = node(2, Some(0), "R/refused", 0, 0, Tags::NONE);
    Arc::make_mut(&mut failed.record).state = FolderState::Failed(io::ErrorKind::PermissionDenied);
    c.install(failed);
    c.install(node(
        3,
        Some(0),
        "R/export",
        1,
        0,
        Tags::EXPORT.with(Tags::FALCON_OWN),
    ));
    assert_eq!(c.build().order.photos.len(), 3);
    c.apply(Command::Filter(true));
    let snap = c.build();
    assert_eq!(snap.order.photos.len(), 2);
    assert!(snap
        .order
        .slices
        .iter()
        .flat_map(|s| &s.states)
        .any(|v| *v == (2, FolderState::Failed(io::ErrorKind::PermissionDenied))));

    // The owner's manifest rule goes through the real walker, not a hand-set EXPORT tag. A folder
    // called export with no manifest mixes normally. A differently named folder with a record
    // gets an export group, and Picks gets its own group by name.
    struct ExportCases;
    impl Lister for ExportCases {
        fn root(&self, _: &Path) -> RootFacts {
            RootFacts::default()
        }
        fn list(
            &self,
            path: &Path,
            markers: &[&str],
            _: &(dyn Fn() -> bool + Sync),
        ) -> io::Result<WalkListing> {
            if path.ends_with("refused") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let root = path == Path::new("R");
            let subdirs = if root {
                ["Picks", "export", "delivered", "refused"]
                    .iter()
                    .map(|n| SubDir {
                        name: (*n).into(),
                        link: false,
                        attrs: 0,
                        st_flags: 0,
                        dev: None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            Ok(WalkListing {
                scan: FolderScan {
                    shots: if root { vec![] } else { vec![shot(path, 0)] },
                    metadata: BTreeMap::new(),
                    appledouble: 0,
                    enumerate_ms: 0,
                    headers_ms: 0,
                    finish_ms: 0,
                    header_reads: 0,
                    readers: 1,
                    changed_sources: HashSet::new(),
                },
                subdirs,
                markers: markers
                    .iter()
                    .map(|_| path.ends_with("delivered"))
                    .collect(),
            })
        }
    }
    let mut model = RollModel::start(
        Arc::new(ExportCases),
        PathBuf::from("R"),
        config(),
        960.0,
        CellSize::MEDIUM,
    )
    .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until);
        model.install_ready(4);
        if let Some(s) = model.snapshot() {
            if s.progress == Progress::Finished {
                assert_eq!(s.order.photos.len(), 3);
                assert!(s.order.slices.iter().any(|s| s.name.as_ref() == "Picks" && s.category != Category::Exports));
                assert!(s
                    .order
                    .slices
                    .iter()
                    .any(|s| s.name.as_ref() == "export" && s.category != Category::Exports));
                assert!(s
                    .order
                    .slices
                    .iter()
                    .any(|s| s.name.as_ref() == "delivered" && s.category == Category::Exports));
                assert!(s
                    .order
                    .slices
                    .iter()
                    .flat_map(|s| &s.states)
                    .any(|(_, s)| *s == FolderState::Failed(io::ErrorKind::PermissionDenied)));
                break;
            }
        }
        thread::yield_now();
    }
}

struct Generated {
    count: usize,
    deep: bool,
}
impl Lister for Generated {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(
        &self,
        path: &Path,
        _: &[&str],
        _: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        let level = path.components().count() - 1;
        let mut subs = Vec::new();
        if self.deep && level < self.count {
            subs.push(SubDir {
                name: "next".into(),
                link: false,
                attrs: 0,
                st_flags: 0,
                dev: None,
            });
        }
        if !self.deep && level == 0 {
            for i in 0..self.count {
                subs.push(SubDir {
                    name: format!("shoot{i:04}").into(),
                    link: false,
                    attrs: 0,
                    st_flags: 0,
                    dev: None,
                });
            }
        }
        let count = if self.deep {
            1
        } else if level == 0 {
            0
        } else {
            150
        };
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..count).map(|i| shot(path, i)).collect(),
                appledouble: 0,
                metadata: BTreeMap::new(),
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: subs,
            markers: vec![false],
        })
    }
}
fn config() -> WalkConfig {
    WalkConfig {
        limits: WalkLimits {
            folders: 9,
            depth: 4,
            ..WalkLimits::default()
        },
        platform: Platform::Windows,
        home: None,
        own_names: vec!["Picks".into(), "export".into(), "Rejected".into()],
        export_manifest: "falcon_export.json".into(),
    }
}

/// Falsifiers: don't resume a budget-ended walk; install more than the per-frame bound; build the
/// order inside install_ready; use f32 positions or lose the reverse lookup. Generated files only.
#[test]
fn b3_injected_deep_and_three_hundred_thousand_photo_walks_install_bounded_pieces() {
    for (count, deep, want) in [(20, true, 21), (2000, false, 300000)] {
        let began = Instant::now();
        let mut model = RollModel::start(
            Arc::new(Generated { count, deep }),
            PathBuf::from("R"),
            config(),
            960.0,
            CellSize::LARGE,
        )
        .unwrap();
        let until = Instant::now() + Duration::from_secs(180);
        loop {
            assert!(Instant::now() < until, "model worker answered");
            let n = model.install_ready(INSTALL_PER_FRAME);
            assert!(n <= INSTALL_PER_FRAME);
            if let Some(s) = model.snapshot() {
                if s.progress != Progress::Walking {
                    assert_eq!(s.progress, Progress::Finished);
                    assert_eq!(s.order.photos.len(), want);
                    for (rank, k) in s.order.photos.iter().enumerate() {
                        assert_eq!(s.order.ranks[k], rank);
                        assert_eq!(s.order.owners[rank], s.folders[&k.folder].record.folder);
                    }
                    break;
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(model.installed, count + 1);
        eprintln!(
            "roll model: {want} generated photos, {} folders, {:.3}s",
            model.installed,
            began.elapsed().as_secs_f64()
        );
        model.cancel();
        assert_eq!(model.install_ready(4), 0);
    }
    // Adoption itself: the same buffers, regardless of the number of photos. No per-row work.
    for n in [1, 20000] {
        let dir = Path::new("R");
        let shots: Vec<_> = (0..n).map(|i| shot(dir, i)).collect();
        let record = FolderRecord::from_shots((), Tags::NONE, &shots, |_| None);
        let before = record.bytes();
        let record = record.adopt(Folders::new().intern("R"));
        assert_eq!(
            record.bytes() - before,
            std::mem::size_of::<FolderRecord>() - std::mem::size_of::<FolderRecord<()>>()
        );
        assert_eq!(record.len(), n);
    }
}

/// The layout's own answers far down a long roll: the tile at a point inside tile 299990's rectangle is that tile.
/// (That no other roll module copies the arithmetic is the rule
/// `the_rolls_cell_arithmetic_is_written_only_in_its_layout` in `source_rules_tests.rs`.)
///
/// Falsifier: add one to `row` in `FixedCells::tile_at`: the point inside the rectangle maps to the next row's tile.
#[test]
fn b3_cell_arithmetic_stays_in_the_layout_seam() {
    let l = FixedCells::new(1600.0, CellSize::MEDIUM, std::slice::from_ref(&(0..300000)));
    let r = l.tile_rect(299990).unwrap();
    assert_eq!(l.tile_at(r.x + 1.0, r.y + 1.0), Some(299990));
}

/// Falsifiers: bound arrivals to eight; sort roots by raw path; sort ties by walk number;
/// rebuild ranks on a partial date batch; accept a zero layout width.
#[test]
fn b3_review_order_reuses_ranks_and_handles_minimised_layout() {
    let mut c = Core::new(960.0, CellSize::SMALL);
    c.apply(Command::FolderSort((crate::support::SortMethod::Taken, false)));
    c.install(node(0, None, "R", 0, 4, Tags::NONE));
    for (ix, name) in [(1, "10"), (2, "2"), (3, "b"), (4, "B")] {
        c.install(node(ix, Some(0), &format!("R/{name}"), 2, 0, Tags::NONE));
    }
    let first = c.build();
    assert_eq!(first.order.slices.iter().map(|s| s.name.as_ref()).collect::<Vec<_>>(), ["2", "10", "B", "b"]);
    c.apply(Command::Dates(vec![(PhotoKey { folder: 1, row: 0 }, DateSlot::Known(7), 128)]));
    let partial = c.build();
    assert_eq!(partial.order_builds, first.order_builds);
    assert!(Arc::ptr_eq(&partial.order.ranks, &first.order.ranks));
    assert!(Arc::ptr_eq(&partial.folders[&1].fallback, &first.folders[&1].fallback));
    assert_eq!(partial.order.slices.iter().find(|s| s.root == 1).unwrap().date_span, Some((7, 7)));
    for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(!c.apply(Command::Layout(width.into(), CellSize::LARGE)));
    }
    assert_eq!(c.width.width, 960.0);
    c.apply(Command::Dates(vec![(PhotoKey { folder: 1, row: 1 }, DateSlot::Known(4), 128)]));
    let settled = c.build();
    assert_eq!(settled.order_builds, first.order_builds + 1);
    assert_eq!(settled.order.photos[settled.order.slices.iter().find(|s| s.root == 1).unwrap().ranks.start].row, 1);

    let mut c = Core::new(960.0, CellSize::SMALL);
    c.install(node(0, None, "R", 0, 1, Tags::NONE));
    c.install(node(1, Some(0), "R/shoot", 0, 2, Tags::NONE));
    c.install(node(2, Some(1), "R/shoot/camera10", 1, 0, Tags::NONE));
    c.install(node(3, Some(1), "R/shoot/camera2", 1, 0, Tags::NONE));
    c.apply(Command::Dates(vec![
        (PhotoKey { folder: 2, row: 0 }, DateSlot::Known(7), 128),
        (PhotoKey { folder: 3, row: 0 }, DateSlot::Known(7), 128),
    ]));
    assert_eq!(c.build().order.photos.iter().map(|p| p.folder).collect::<Vec<_>>(), [3, 2]);
}

fn first_finished_snapshot(model: &mut RollModel) -> Arc<RollSnapshot> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < until, "walk did not finish");
        model.install_ready(4);
        if let Some(s) = model.snapshot() {
            if s.progress != Progress::Walking {
                assert_eq!(s.progress, Progress::Finished);
                return s.clone();
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
}

/// Falsifier: use sync_channel(8) and wait in send_arrival. The walker then cannot finish
/// before the installer starts. A 100 ms listing deadline also tested OS scheduling under load.
#[test]
fn b3_review_paused_installer_never_times_out_healthy_folders() {
    let mut cfg = config();
    cfg.limits.folders = 1000;
    cfg.limits.listing_allowed = Duration::from_secs(60);
    let lister = Arc::new(Generated { count: 40, deep: false });
    let mut m = RollModel::start(lister, PathBuf::from("R"), cfg, 960.0, CellSize::SMALL).unwrap();
    // Wait for the final arrival to be queued without draining even one earlier arrival.
    let queued = &m.take_ins.as_ref().unwrap().initial_queued;
    let until = Instant::now() + Duration::from_secs(30);
    while !queued.load(std::sync::atomic::Ordering::Acquire) {
        assert!(Instant::now() < until, "walk blocked behind the paused installer");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(m.installed, 0);
    let s = first_finished_snapshot(&mut m);
    assert_eq!(s.order.photos.len(), 6000);
    assert_eq!(s.folders.len(), 41);
    assert!(s.folders.values().all(|n| n.record.state == FolderState::Complete));
}

/// Hold the root's answer until after its deadline. It supplies neither photos nor child
/// folders, so a finished walk contains its single unanswered record until a fresh walk.
#[test]
fn a_root_listing_that_misses_its_deadline_finishes_with_its_unanswered_record() {
    struct HeldRoot(Mutex<mpsc::Receiver<()>>);
    impl Lister for HeldRoot {
        fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
        fn list(&self, path: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
            let _ = self.0.lock().unwrap().recv();
            Generated { count: 40, deep: false }.list(path, markers, cancelled)
        }
    }
    let (release, wait) = mpsc::channel();
    let mut cfg = config();
    cfg.limits.listing_allowed = Duration::from_millis(100);
    let mut m = RollModel::start(Arc::new(HeldRoot(Mutex::new(wait))), PathBuf::from("R"), cfg, 960.0, CellSize::SMALL).unwrap();
    let s = first_finished_snapshot(&mut m);
    drop(release);
    assert_eq!(s.failed_folders, 1);
    assert_eq!(s.folders.len(), 1);
    assert_eq!(s.folders[&0].record.state, FolderState::NotAnswering);
    assert!(s.order.photos.is_empty());
}

/// Falsifier: compute the order or file-time keys in install_ready instead of the worker.
/// Count real model row visits on this thread, not time, with one and twenty thousand photos.
#[test]
fn b3_review_installer_does_no_per_photo_model_work() {
    for count in [1, 20000] {
        let (tx, arrivals) = mpsc::channel();
        let (commands, rx) = mpsc::channel();
        let record = FolderRecord::from_shots((), Tags::NONE, &(0..count).map(|i| shot(Path::new("R"), i)).collect::<Vec<_>>(), |_| None);
        tx.send(Arrival::Folder(Prepared { ix: 0, parent: None, path: Arc::new(PathBuf::from("R")), children: 0, record, number_plan: Arc::default() })).unwrap();
        let mut m = RollModel { volume_feed: None, new_marks: Default::default(), control: WalkControl::new(), arrivals, take_ins: None, commands: Some(Arc::new(commands)), latest: Default::default(), current: None, manager_sink: None, local_sequence: 0, worker_picture_revision: 0, close_count_work: Default::default(), viewport: 960.0.into(), target_size: CellSize::SMALL, layout_changed: false, review_folders: Default::default(), review_arrivals: Default::default(), review_waiting: Default::default(), installed: 0, drive: None };
        MODEL_ROWS.with(|v| v.set(0));
        assert_eq!(m.install_ready(1), 1);
        assert_eq!(MODEL_ROWS.with(|v| v.get()), 0);
        let Command::Install(n) = rx.try_recv().unwrap() else { panic!("prepared install") };
        let mut c = Core::new(960.0, CellSize::SMALL);
        c.install(n);
        c.build();
        assert!(MODEL_ROWS.with(|v| v.get()) >= count);
    }
}

#[test]
fn close_rotations59_current_during_worker_updates_without_a_display_frame() {
    fn status(model: &RollModel, photos: usize, state: CountState, unavailable: usize) {
        let expected = CloseRotations::Counted {
            pending_photos: photos,
            state,
            unavailable_folders: unavailable,
        };
        let limit = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let count = model.close_rotations();
            if count == expected {
                assert_eq!(count.needs_reminder(), photos != 0 || state != CountState::Exact);
                break;
            }
            assert!(std::time::Instant::now() < limit, "{count:?} != {expected:?}");
            std::thread::yield_now();
        }
    }

    let model = RollModel::start(
        Arc::new(Generated { count: 0, deep: false }),
        PathBuf::from(0.to_string()),
        config(),
        960.0,
        CellSize::SMALL,
    ).unwrap();
    assert!(model.close_rotations().needs_reminder());
    // The generated walk's arrivals are never installed here. Feed two records and their
    // normal review pages directly to the worker, while the display remains parked.
    let a = super::tests_helper_exclusions::node(0, None, &0.to_string(), 1, Tags::NONE, &[false, true]);
    let b = super::tests_helper_exclusions::node(1, Some(0), &1.to_string(), 0, Tags::NONE, &[false]);
    let page = |node: &Node, rows| ReviewPage {
        folder: node.ix,
        listing: node.record.listing_read,
        revision: 0,
        rows,
    };
    model.send(Command::Install(a.clone()));
    model.send(Command::Install(b.clone()));
    model.send(Command::Progress(Progress::Finished));
    model.review_page(page(&a, Some(vec![(0, 2 << 5), (1, 1 << 5)])));
    status(&model, 2, CountState::Counting, 0);
    model.review_page(page(&b, None));
    status(&model, 2, CountState::Partial, 1);
    model.review_page(page(&b, Some(vec![(0, 3 << 5)])));
    status(&model, 3, CountState::Exact, 0);
    model.filter(true);
    model.cut(Cut::Timeline(TimelineLevel::Months));
    status(&model, 2, CountState::Exact, 0);

    let journal_a = managed_turns::TurnJournal::default();
    journal_a.manage(a.record.folder);
    let journal_b = managed_turns::TurnJournal::default();
    journal_b.manage(b.record.folder);
    let name_a = a.record.name(0).to_owned();
    let name_b = b.record.name(0).to_owned();
    journal_a.install([(name_a.clone(), 2)].into());
    journal_b.install([(name_b.clone(), 3)].into());
    journal_a.borrow_mut().remove(&name_a);
    status(&model, 1, CountState::Exact, 0);
    journal_b.borrow_mut().clear();
    status(&model, 0, CountState::Exact, 0);

    // Hold a real count-affecting command before it reaches the worker. The old exact zero
    // is still published, with no lock contention to mask a missing freshness check.
    let (hold, delayed) = mpsc::channel();
    model.close_count_work.send(&hold, Command::ManagerTurn(a.record.folder, name_a.clone(), 1));
    assert_eq!(model.close_rotations(), CloseRotations::Checking);
    model.commands.as_ref().unwrap().send(delayed.recv().unwrap()).unwrap();
    status(&model, 1, CountState::Exact, 0);
    journal_a.install([(name_a.clone(), 1)].into());
    journal_a.borrow_mut().remove(&name_a);
    status(&model, 0, CountState::Exact, 0);
    journal_a.borrow_mut().insert(name_a, 1);
    status(&model, 1, CountState::Exact, 0);
}


fn timeline(c: &mut Core, level: TimelineLevel) -> RollSnapshot {
    c.apply(Command::Cut(Cut::Timeline(level)));
    c.build()
}

/// Different listing and capture dates across years, months, days and within a day. A burst
/// spans two folders. Switching file-date bases must not discard the capture slots.
#[test]
fn timeline_sort_file_methods_calendar_levels_and_burst_ties() {
    use crate::support::SortMethod::{Created, Modified, Taken};
    use crate::wall_clock::{calendar_date, wall_clock_secs};
    let mut core = Core::new(960.0, CellSize::MEDIUM);
    let day = 86_400;
    let base = 1_700_000_000;
    let stamp = |offset: u64| UNIX_EPOCH + Duration::from_secs(base + offset);
    let modified = [500*day, 0, 300, 500*day, 90*day, 600];
    let created = [90*day, 500*day, 300, 90*day, 0, 600];
    let taken = [0, 500*day, 90*day, 0, 600, 300];
    let mut keys = Vec::new();
    for folder in 0..2 {
        let path = format!("{folder}");
        let mut n = node(folder, (folder != 0).then_some(0), &path, 3, 0, Tags::NONE);
        let shots: Vec<_> = (0..3).map(|row| shot(&n.path, row)).collect();
        let mut record = FolderRecord::from_listing(n.record.folder, Tags::NONE, &shots, |p| {
            let row = shots.iter().position(|s| s.jpg.as_deref() == Some(p)).unwrap();
            let ix = folder as usize * 3 + row;
            Some((FileFacts { len: 1, modified: Some(stamp(modified[ix])), cloud: false, hidden_system: false },
                Some(stamp(created[ix]))))
        });
        for row in 0..3 {
            let ix = folder as usize * 3 + row;
            let slot = if ix == 5 { DateSlot::KnownAbsent } else { DateSlot::Known((base + taken[ix]) as i64) };
            record.set_date(row, slot);
            keys.push(PhotoKey { folder, row: row as u32 });
        }
        n.record = Arc::new(record);
        core.install(n);
    }
    core.apply(Command::Progress(Progress::Finished));
    for method in [Taken, Modified, Created, Taken] {
        let times: Vec<_> = (0..6).map(|ix| match method {
            Created => wall_clock_secs(stamp(created[ix])),
            Modified => wall_clock_secs(stamp(modified[ix])),
            _ if ix == 5 => wall_clock_secs(stamp(modified[ix])),
            _ => (base + taken[ix]) as i64,
        }).collect();
        for desc in [false, true] {
            core.set_timeline_sort((method, desc));
            let mut rows: Vec<_> = (0..6).collect();
            rows.sort_by_key(|&ix| {
                let second = match method {
                    Created => (base + created[ix]) as i64,
                    Modified => (base + modified[ix]) as i64,
                    _ => times[ix],
                };
                if desc { !second } else { second }
            });
            let expected: Vec<_> = rows.iter().map(|&ix| keys[ix]).collect();
            for level in [TimelineLevel::AllPhotos, TimelineLevel::Days, TimelineLevel::Months, TimelineLevel::Years] {
                let s = timeline(&mut core, level);
                assert_eq!(&*s.order.photos, &expected);
                assert_eq!(s.reads_timeline_dates(), method == Taken);
                assert_eq!(s.tile_date_state(keys[5]), Some(if method == Taken { TileDateState::FileDate } else { TileDateState::Photo }));
                assert!(s.date_progress.complete && !s.date_progress.putting_in_order);
                let index = s.order.timeline.as_ref().unwrap();
                assert_eq!(index.sort(), (method, desc));
                let groups = index.at_level(level);
                for (rank, &ix) in rows.iter().enumerate() {
                    let date = calendar_date(times[ix]);
                    let group = &groups.groups[groups.group_at(rank).unwrap()];
                    assert!(group.ranks.contains(&rank));
                    assert_eq!(s.order.ranks[&keys[ix]], rank);
                    assert_eq!(s.order.owners[rank], s.folders[&keys[ix].folder].record.folder);
                    assert!(group.span.0 <= times[ix] && times[ix] <= group.span.1);
                    assert_eq!(group.calendar, match level {
                        TimelineLevel::Months => CalendarGroup::Month(date.year, date.month),
                        TimelineLevel::Years => CalendarGroup::Year(date.year),
                        _ => CalendarGroup::Day(date),
                    });
                }
            }
            // A fresh-worker open and a cached direction flip must have identical covers/order.
            let cached = core.build();
            core.timeline_dirty = true;
            let fresh = core.build();
            assert_eq!(fresh.order.photos, cached.order.photos);
            let pictures = |s: &RollSnapshot| s.card_groups().unwrap().groups.iter()
                .map(|g| g.covers.clone()).collect::<Vec<_>>();
            assert_eq!(pictures(&fresh), pictures(&cached));
            let retained: HashMap<_, _> = keys.iter().copied().enumerate()
                .filter(|(i, _)| i % 2 == 0).map(|(i, key)| (key, i)).collect();
            let list = retained_timeline_order(&fresh.folders, &retained, (method, desc), TimelineLevel::Days);
            assert_eq!(*list.photos, expected.iter().copied().filter(|p| retained.contains_key(p)).collect::<Vec<_>>());
        }
    }
}

/// Falsifiers: leave Folder's progress empty; use remembered captures for cloud photos on the Timeline;
/// count cached dates as unread, or count hidden photos after filtering.
#[test]
fn b42_date_counts_in_folder_and_timeline_include_cached_dates_and_cloud_file_dates() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    let mut n = node(0, None, "R", 0, 0, Tags::NONE);
    let shots: Vec<_> = (0..5).map(|i| shot(&n.path, i)).collect();
    let mut record = FolderRecord::from_shots(n.record.folder, Tags::NONE, &shots, |p| Some(FileFacts {
        len: 1, modified: Some(UNIX_EPOCH + Duration::from_secs(1_339_500_000)),
        cloud: p.ends_with("p000003.jpg") || p.ends_with("p000004.jpg"),
        hidden_system: p.ends_with("p000001.jpg"),
    }));
    record.set_date(0, DateSlot::Known(12));
    record.set_date(1, DateSlot::KnownAbsent);
    record.set_date(3, DateSlot::Known(1_700_000_000));
    n.month_fallback = Arc::new(HashMap::from([(1, 1_600_000_000)]));
    n.record = Arc::new(record); c.install(n);
    let folder = c.build();
    assert_eq!(folder.date_progress.read, 2, "cached known and known absent count as read");
    assert_eq!(folder.date_progress.unread, 1);
    assert_eq!(folder.date_progress.cloud, 2);
    let dated = timeline(&mut c, TimelineLevel::AllPhotos);
    assert_eq!(dated.date_progress.read, folder.date_progress.read);
    assert_eq!(dated.date_progress.cloud, 2);
    // The cached capture is in 2023; both cloud rows have the same file time and must share that date.
    let groups = &dated.order.timeline.as_ref().unwrap().days;
    for row in [1, 3, 4] {
        let key = PhotoKey { folder: 0, row };
        let day = &groups.groups[groups.group_at(dated.order.ranks[&key]).unwrap()];
        let file_date = dated.folders[&0].fallback[row as usize];
        assert_eq!(day.span, (file_date, file_date), "use the nonzero listed file date");
        assert_eq!(dated.tile_date_state(key), Some(if row == 1 { TileDateState::FileDate } else { TileDateState::Cloud }));
    }
    assert_eq!(dated.order.photos.iter().position(|k| k.row == 3).unwrap() + 1,
        dated.order.photos.iter().position(|k| k.row == 4).unwrap(), "both cloud rows use file time, tied by name");
    c.apply(Command::Filter(true));
    let filtered = c.build();
    assert_eq!(filtered.date_progress.read, 1);
    assert_eq!(filtered.date_progress.total, 4);
}

/// Falsifier: reverse the timeline's integer sort. Calendar boundaries and natural ties must match.
#[test]
fn b4_timeline_calendar_boundaries_ties_and_filters() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.install(node(0, None, "R", 0, 6, Tags::NONE));
    c.install(node(1, Some(0), "R/camera10", 6, 0, Tags::NONE));
    c.install(node(2, Some(0), "R/camera2", 1, 0, Tags::NONE));
    c.install(node(3, Some(0), "R/Picks", 1, 0, Tags::FALCON_OWN.with(Tags::PICKS)));
    c.install(node(4, Some(0), "R/Rejected", 1, 0, Tags::FALCON_OWN.with(Tags::REJECTED)));
    c.install(node(5, Some(0), "R/delivered", 1, 0, Tags::FALCON_OWN.with(Tags::EXPORT)));
    c.install(node(6, Some(0), "R/helper", 1, 0, Tags::HELPER));
    let dates = ["2023:12:31 23:59:59", "2024:01:01 00:00:00", "2024:02:28 23:59:59",
        "2024:02:29 00:00:00", "2024:02:29 23:59:59", "2024:03:01 00:00:00"];
    let key = |f, r| PhotoKey { folder: f, row: r };
    let stamp = |t| crate::support::exif_datetime_epoch(t).unwrap();
    c.apply(Command::Dates(dates.iter().enumerate().map(|(i,t)| (key(1,i as u32),DateSlot::Known(stamp(t)),0))
        .chain([2,5,6].map(|f| (key(f,0),DateSlot::Known(stamp(dates[3])),0))).collect()));
    let days = timeline(&mut c, TimelineLevel::Days);
    assert_eq!(&days.order.photos[..], &[key(1,0),key(1,1),key(1,2),key(2,0),key(1,3),key(5,0),key(6,0),key(1,4),key(1,5)]);
    let index = days.order.timeline.as_ref().unwrap();
    assert_eq!(index.days.groups.iter().map(|g| g.ranks.clone()).collect::<Vec<_>>(), [0..1,1..2,2..3,3..8,8..9]);
    assert_eq!(index.months.groups.iter().map(|g| g.ranks.clone()).collect::<Vec<_>>(), [0..1,1..2,2..8,8..9]);
    assert_eq!(index.years.groups.iter().map(|g| g.ranks.clone()).collect::<Vec<_>>(), [0..1,1..9]);
    assert!(matches!(index.days.groups[3].calendar, CalendarGroup::Day(d) if d.day == 29 && d.month == 2));
    let all = timeline(&mut c, TimelineLevel::AllPhotos);
    assert!(Arc::ptr_eq(&days.order.photos, &all.order.photos), "one sort across levels");
    assert_eq!(all.order_builds, days.order_builds);
    assert!(all.layout.headings_in(0.0..all.layout.height()).is_empty());
    assert_eq!(all.layout.tile_rect(0).unwrap().y, 12.0, "no headings: the first row 12 px down (`BARE_TOP`), 18 px under the title bar");
    let months = timeline(&mut c, TimelineLevel::Months);
    assert_eq!(months.group_for(key(1,3)), Some(2));
    assert!(matches!(months.layout, CutLayout::Months(_)));
    let years = timeline(&mut c, TimelineLevel::Years);
    assert_eq!(years.group_for(key(1,3)), Some(1));
    assert_eq!(years.order_builds, days.order_builds);
    c.apply(Command::Filter(true));
    assert_eq!(timeline(&mut c, TimelineLevel::AllPhotos).order.photos.len(), 8);
    c.apply(Command::Filter(false));
    assert_eq!(timeline(&mut c, TimelineLevel::AllPhotos).order.photos.len(), 9);

    // Deliberately unsorted injected rows pin name ties independently of walk row numbering.
    let mut n = node(7, Some(0), "R/names", 0, 0, Tags::NONE);
    let mut a = shot(&n.path, 0); a.name = "photo10".into();
    let mut b = shot(&n.path, 1); b.name = "photo2".into();
    n.record = Arc::new(FolderRecord::from_shots(n.record.folder, Tags::NONE, &[a,b], |_| None));
    c.install(n);
    let s = timeline(&mut c, TimelineLevel::AllPhotos);
    assert!(s.order.ranks[&key(7,1)] < s.order.ranks[&key(7,0)]);
}

/// Falsifier: restore at rank zero instead of looking up the anchor photo in the new cut.
#[test]
fn b4_timeline_three_hundred_thousand_reverse_maps_and_photo_anchors() {
    let mut c = Core::new(960.0, CellSize::MEDIUM);
    c.install(node(0, None, "R", 0, 100, Tags::NONE));
    for f in 1..=100 {
        let mut n = node(f, Some(0), &format!("R/f{f}"), 3000, 0, Tags::NONE);
        let r = Arc::make_mut(&mut n.record);
        for row in 0..3000 { r.set_date(row, DateSlot::Known(1_700_000_000 + row as i64 * 86400 + (101-f) as i64)); }
        c.install(n);
    }
    let folder = c.build();
    let first_rank = 15_000;
    let scroll = folder.layout.tile_rect(first_rank).unwrap().y;
    let anchor = folder.anchor(scroll, 600.0).unwrap();
    let start = Instant::now();
    let dated = timeline(&mut c, TimelineLevel::Days);
    eprintln!("timeline300k: sort, groups, layout {:?}", start.elapsed());
    assert_eq!(dated.order.photos.len(), 300_000);
    for (&photo, &rank) in dated.order.ranks.iter() {
        assert_eq!(dated.order.photos[rank], photo);
        assert_eq!(folder.order.photos[folder.order.ranks[&photo]], photo);
        let day = dated.group_for(photo).unwrap();
        assert!(dated.order.timeline.as_ref().unwrap().days.groups[day].ranks.contains(&rank));
    }
    let timeline_scroll = dated.restore(anchor, 600.0).unwrap();
    assert_eq!(dated.layout.tile_rect(dated.order.ranks[&anchor.photo]).unwrap().y - timeline_scroll, anchor.offset);
    for level in [TimelineLevel::Months, TimelineLevel::Years] {
        let cards = timeline(&mut c, level);
        assert!(cards.cards());
        let group = cards.group_for(anchor.photo).unwrap();
        assert_eq!(cards.item_for(anchor.photo), Some(group));
        let rect = cards.photo_rect(anchor.photo).unwrap();
        assert_eq!(cards.layout.tile_rect(group), Some(rect));
        let scroll = cards.restore(anchor, 200.0).unwrap();
        let held = cards.anchor_for(scroll, 200.0, Some(anchor.photo), None).unwrap();
        assert_eq!(held.photo, anchor.photo, "the photo, rather than its group's first photo, survives");
        assert_eq!(held.offset, rect.y - scroll);
        assert_eq!(cards.photo_range(group..group + 1), cards.card_groups().unwrap().groups[group].ranks);
        let first = cards.photo_for_item(group).unwrap();
        assert_eq!(first, cards.order.photos[cards.card_groups().unwrap().groups[group].ranks.start]);
        let all = timeline(&mut c, TimelineLevel::AllPhotos);
        let restored = all.restore(anchor, 200.0).unwrap();
        assert_eq!(all.photo_rect(anchor.photo).unwrap().y - restored, anchor.offset);
        let days = timeline(&mut c, TimelineLevel::Days);
        let restored = days.restore(anchor, 200.0).unwrap();
        assert_eq!(days.photo_rect(anchor.photo).unwrap().y - restored, anchor.offset);
    }
    c.apply(Command::Cut(Cut::Folder));
    let back = c.build();
    assert_eq!(back.restore(anchor, 600.0), Some(scroll));
    assert!(Arc::ptr_eq(&folder.order.photos, &back.order.photos));
    let outlined = folder.order.photos[first_rank+7];
    assert_eq!(folder.anchor_for(scroll,600.0,Some(outlined),None).unwrap().photo, outlined);
    let pointer_photo = folder.order.photos[first_rank+8];
    let rect = folder.layout.tile_rect(first_rank+8).unwrap();
    let pointer = folder.anchor_for(scroll,600.0,Some(outlined),Some((rect.x+1.0,rect.y-scroll+1.0))).unwrap();
    assert_eq!(pointer.photo,pointer_photo);
    c.apply(Command::Layout(1200.0.into(), CellSize::LARGE));
    let resized = c.build();
    let restored = resized.restore(pointer,600.0).unwrap();
    assert_eq!(resized.layout.tile_rect(resized.order.ranks[&pointer.photo]).unwrap().y-restored,pointer.offset);
}


/// Falsifiers: rebuild Timeline whenever the record generation changes; compare visible rank
/// numbers instead of photo identities after its own reorder. Neither may rearm the same rest.
#[test]
fn b4_timeline_settles_the_resting_view_once_then_the_whole_tree() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    let mut n = node(0,None,"R",5,0,Tags::NONE);
    let shots: Vec<_> = (0..5).map(|i| shot(&n.path,i)).collect();
    let mut r = FolderRecord::from_shots(n.record.folder,Tags::NONE,&shots,|p| Some(FileFacts {
        len:1, modified:Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        cloud:p.ends_with("p000004.jpg"),hidden_system:false }));
    for (row,time) in [0,10,86400,86410,172800].into_iter().enumerate() { r.set_estimate(row,time,row==1); }
    n.record = Arc::new(r); c.install(n);
    c.apply(Command::Progress(Progress::Finished));
    let key = |row| PhotoKey { folder:0,row };
    let first = timeline(&mut c,TimelineLevel::Days);
    assert_eq!(first.date_progress.unread,4);
    assert_eq!(first.date_progress.cloud,1);
    assert!(first.date_progress.putting_in_order);
    assert_eq!(first.tile_date_state(key(4)),Some(TileDateState::Cloud));
    assert_eq!(first.group_detail(0),None);
    c.apply(Command::View(first.view_update(0..1,false))); // expands to BOTH photos of the first day
    c.apply(Command::Dates(vec![(key(2),DateSlot::Known(-100),0)])); // quiet result
    let quiet = c.build();
    assert!(Arc::ptr_eq(&first.order.photos,&quiet.order.photos));
    assert_eq!(quiet.order_builds,first.order_builds);
    c.apply(Command::Dates(vec![(key(0),DateSlot::Known(100000),0)]));
    assert_eq!(c.build().order_builds,first.order_builds,"whole visible day, not only visible tile");
    c.apply(Command::View(quiet.view_update(0..1,true)));
    assert_eq!(c.build().order_builds,first.order_builds,"still waiting for the other visible-day date");
    c.apply(Command::Dates(vec![(key(1),DateSlot::KnownAbsent,0)]));
    let resting = c.build();
    assert_eq!(resting.order_builds,first.order_builds+1);
    assert_eq!(resting.date_reorders,1);
    assert_eq!(resting.order.photos[0],key(2),"takes the quiet date already known too");
    assert!(!resting.date_progress.putting_in_order);
    assert_eq!(resting.tile_date_state(key(1)),Some(TileDateState::FileDate));
    assert_eq!(resting.group_detail(0),None,"headings wait for the whole tree");
    assert_eq!(c.build().order_builds,resting.order_builds,"one rebuild for the resting view");
    let moved = resting.order.ranks[&key(0)];
    assert!(!c.apply(Command::View(resting.view_update(moved..moved+1,true))), "same photo after own reorder is not another rest");
    assert!(!c.apply(Command::View(first.view_update(2..3,true))), "superseded order is refused");
    assert_eq!(c.build().order_builds,resting.order_builds);
    c.apply(Command::Dates(vec![(key(3),DateSlot::Known(50),0)]));
    let finished = c.build();
    assert!(finished.date_progress.complete,"cloud photos never hold the read open");
    assert_eq!(finished.date_progress.read,4);
    assert_eq!(finished.date_reorders,2);
    assert_eq!(finished.order_builds,resting.order_builds+1);
    assert!(finished.group_detail(0).is_some());
    let cloud = &finished.folders[&0];
    assert_eq!(cloud.record.date_key(4,cloud.fallback[4]),cloud.fallback[4]);
    assert_eq!(c.build().order_builds,finished.order_builds);

    let mut ready = Core::new(400.0,CellSize::SMALL);
    let mut n = node(0,None,"known",3,0,Tags::NONE);
    for row in 0..3 { Arc::make_mut(&mut n.record).set_date(row,DateSlot::Known(row as i64)); }
    ready.install(n); ready.apply(Command::Progress(Progress::Finished));
    let remembered = timeline(&mut ready,TimelineLevel::Days);
    ready.apply(Command::View(remembered.view_update(0..1,true)));
    let settled = ready.build();
    assert_eq!(settled.date_reorders,0,"no read-driven reorder for already known dates");
    assert_eq!(settled.order_builds,remembered.order_builds);
    assert!(!settled.date_progress.putting_in_order);
}

#[test]
fn timeline_flip_preserves_unsettled_seconds_and_coalesces_with_final_settlement() {
    use crate::support::SortMethod::Taken;
    let mut core = Core::new(400.0, CellSize::SMALL);
    let mut n = node(0, None, "0", 3, 0, Tags::NONE);
    for row in 0..3 { Arc::make_mut(&mut n.record).set_estimate(row, 10 + row as i64, false); }
    core.install(n);
    core.apply(Command::Progress(Progress::Finished));
    let key = |row| PhotoKey { folder: 0, row };
    let first = timeline(&mut core, TimelineLevel::Days);
    core.apply(Command::Dates(vec![(key(0), DateSlot::Known(99), 0)]));
    assert!(Arc::ptr_eq(&first.order.photos, &core.build().order.photos));
    core.set_timeline_sort((Taken, true));
    let before = DAY_SUMMARY_ROWS.with(|n| n.get());
    let flipped = core.build();
    assert_eq!(*flipped.order.photos, [key(2), key(1), key(0)]);
    assert_eq!(before, DAY_SUMMARY_ROWS.with(|n| n.get()), "one quiet result cannot trigger fresh calendar grouping");
    core.apply(Command::Dates(vec![(key(1), DateSlot::Known(11), 0), (key(2), DateSlot::Known(12), 0)]));
    core.set_timeline_sort((Taken, false));
    let settled = core.build();
    assert_eq!(*settled.order.photos, [key(1), key(2), key(0)]);
    assert!(settled.date_progress.complete);
    assert_eq!(settled.order_builds, flipped.order_builds + 1, "one rebuild handles completion and direction together");
}

#[test]
fn timeline_file_sort_distinguishes_the_repeated_local_hour_in_both_directions() {
    use crate::support::SortMethod::{Created, Modified};
    let mut core = Core::new(400.0, CellSize::SMALL);
    let transition: i64 = 20_000 * 86_400;
    let mut n = node(0, None, "0", 4, 0, Tags::NONE);
    let shots: Vec<_> = (0..4).map(|row| shot(&n.path, row)).collect();
    // Local clock goes from 02:00 to 01:00. Rows zero and two have the same local
    // time but differ by a real hour. Rows one and three are an actual equal-second burst.
    let offsets = [900, -900, -2700, -900];
    n.record = Arc::new(FolderRecord::from_listing(n.record.folder, Tags::NONE, &shots, |p| {
        let row = shots.iter().position(|s| s.jpg.as_deref() == Some(p)).unwrap();
        let time = UNIX_EPOCH + Duration::from_secs((transition + offsets[row]) as u64);
        Some((FileFacts { len: 1, modified: Some(time), cloud: false, hidden_system: false }, Some(time)))
    }));
    core.clock.seed_day_offset(transition - 1, 7200);
    core.clock.seed_day_offset(transition, 3600);
    core.install(n);
    for method in [Modified, Created] {
        for (desc, expected) in [(false, [2, 1, 3, 0]), (true, [0, 1, 3, 2])] {
            core.set_timeline_sort((method, desc));
            let snapshot = timeline(&mut core, TimelineLevel::Days);
            assert_eq!(*snapshot.order.photos, expected.map(|row| PhotoKey { folder: 0, row }));
            let days = &snapshot.order.timeline.as_ref().unwrap().days.groups;
            assert_eq!(days.len(), 1);
            assert_eq!(days[0].calendar, CalendarGroup::Day(crate::wall_clock::calendar_date(transition)));
            assert_eq!(days[0].span, (transition + 4500, transition + 6300));
        }
    }
}

/// Falsifier: globally sort Timeline's folder paths after collecting Folder's slices.
#[test]
fn b4_timeline_equal_dates_follow_folder_sections_including_exports() {
    let mut c = Core::new(400.0,CellSize::SMALL);
    c.install(node(0,None,"R",0,1,Tags::NONE));
    c.install(node(1,Some(0),"R/shoot",0,2,Tags::NONE));
    c.install(node(2,Some(1),"R/shoot/camera",1,0,Tags::NONE));
    c.install(node(3,Some(1),"R/shoot/000export",1,0,Tags::FALCON_OWN.with(Tags::EXPORT)));
    let key = |folder| PhotoKey {folder,row:0};
    c.apply(Command::Dates(vec![(key(2),DateSlot::Known(10),0),(key(3),DateSlot::Known(10),0)]));
    let folder = c.build();
    let dated = timeline(&mut c,TimelineLevel::AllPhotos);
    assert_eq!(&dated.order.photos[..],&[key(2),key(3)]);
    assert_eq!(folder.order.photos,dated.order.photos);
    c.apply(Command::Dates(vec![(key(3),DateSlot::Known(0),0)]));
    c.apply(Command::Cut(Cut::Timeline(TimelineLevel::Days))); // a changed cut takes everything known
    assert_eq!(c.build().order.photos[0],key(3),"date still precedes the tie rule");
}


/// Falsifier: identify a settled view by equal rank numbers rather than equal visible photos.
#[test]
fn b4_review_same_ranks_after_arrival_follow_new_photos() {
    let mut c=Core::new(400.0,CellSize::SMALL);
    let mut n=node(0,None,"R",2,1,Tags::NONE);
    let r=Arc::make_mut(&mut n.record);r.set_date(0,DateSlot::Known(86400));r.set_estimate(1,172800,false);
    c.install(n);
    let first=timeline(&mut c,TimelineLevel::Days);
    assert!(c.apply(Command::View(first.view_update(0..1,true))));
    c.build();
    let mut arrived=node(1,Some(0),"R/new",1,0,Tags::NONE);
    Arc::make_mut(&mut arrived.record).set_estimate(0,0,false);c.install(arrived);
    let newer=c.build();
    assert_eq!(newer.order.photos[0],PhotoKey {folder:1,row:0});
    assert!(c.apply(Command::View(newer.view_update(0..1,true))),"same ranks now show a different photo");
    let pending=c.build();
    c.apply(Command::Dates(vec![(PhotoKey {folder:1,row:0},DateSlot::Known(200000),0)]));
    let settled=c.build();
    assert_eq!(settled.order_builds,pending.order_builds+1,"newly visible day gets its own settle");
}

/// Falsifier: skip the source cut/order validation in set_date_view.
#[test]
fn b4_review_views_of_another_cut_or_replaced_order_are_refused() {
    let mut c=Core::new(400.0,CellSize::SMALL);c.install(node(0,None,"R",3,0,Tags::NONE));
    let days=timeline(&mut c,TimelineLevel::Days);
    let all=timeline(&mut c,TimelineLevel::AllPhotos);
    assert!(Arc::ptr_eq(&days.order.photos,&all.order.photos));
    assert!(!c.apply(Command::View(days.view_update(0..1,true))),"rank coordinates carry their cut");
    c.install(node(1,Some(0),"R/new",1,0,Tags::NONE));c.build();
    assert!(!c.apply(Command::View(all.view_update(0..1,true))),"replaced order is not current coordinates");
}

/// Falsifier: return dirty unconditionally after handling Command::View.
#[test]
fn b4_review_unchanged_and_folder_views_do_not_publish() {
    let mut c=Core::new(400.0,CellSize::SMALL);c.install(node(0,None,"R",3,0,Tags::NONE));
    let folder=c.build();
    assert!(!c.apply(Command::View(folder.view_update(0..1,true))),"worker must not build Folder for a view");
    let dated=timeline(&mut c,TimelineLevel::Days);
    assert!(c.apply(Command::View(dated.view_update(0..1,false))));
    let current=c.build();let revision=current.revision;
    assert!(!c.apply(Command::View(current.view_update(0..1,false))),"unchanged input must not wake the publisher");
    assert_eq!(c.revision,revision);
}

/// Falsifier: set timeline_dirty in Command::Layout.
#[test]
fn b4_review_layout_changes_reuse_the_published_order() {
    let mut c=Core::new(400.0,CellSize::SMALL);c.install(node(0,None,"R",3,0,Tags::NONE));
    let first=timeline(&mut c,TimelineLevel::Days);
    c.apply(Command::Dates(vec![(PhotoKey {folder:0,row:2},DateSlot::Known(-10),0)]));
    for (width,size) in [(700.0,CellSize::SMALL),(700.0,CellSize::LARGE)] {
        c.apply(Command::Layout(width.into(),size));let resized=c.build();
        assert_eq!(resized.order_builds,first.order_builds,"geometry never spends a sort, even with quiet dates pending");
        assert!(Arc::ptr_eq(&first.order.photos,&resized.order.photos));
    }
}

/// Falsifier: drop the new_dates generation check before a resting-view reorder.
#[test]
fn b4_review_completed_tree_rests_do_not_sort() {
    let mut c=Core::new(400.0,CellSize::SMALL);c.install(node(0,None,"R",3,0,Tags::NONE));
    c.apply(Command::Progress(Progress::Finished));timeline(&mut c,TimelineLevel::Days);
    c.apply(Command::Dates((0..3).map(|row|(PhotoKey {folder:0,row},DateSlot::Known(i64::from(row)*86400),0)).collect()));
    let complete=c.build();assert!(complete.date_progress.complete);
    for row in 0..3 {
        c.apply(Command::View(complete.view_update(row..row+1,true)));let rest=c.build();
        assert_eq!(rest.order_builds,complete.order_builds);
        assert_eq!(rest.date_reorders,complete.date_reorders);
    }
}

/// Falsifier: obtain each sort name through record.shot(...).name again.
#[test]
fn b4_review_name_pass_borrows_compact_names() {
    let mut c=Core::new(400.0,CellSize::SMALL);c.install(node(0,None,"R",3000,0,Tags::NONE));
    crate::library_record::SHOT_BUILDS.with(|n|n.set(0));
    let snapshot=timeline(&mut c,TimelineLevel::Days);
    assert_eq!(snapshot.order.photos.len(),3000);
    assert_eq!(crate::library_record::SHOT_BUILDS.with(|n|n.get()),0,"sorting names never reconstructs a Shot");
}

/// Falsifiers: count every photo as a folder, keep the first day's folder set across midnight,
/// treat a month-named ancestor as the photo folder, or rebuild summaries for a level/size change.
#[test]
fn b4_timeline_day_folder_summaries_are_distinct_and_built_with_the_order() {
    DAY_SUMMARY_ROWS.with(|n| n.set(0));
    let mut c = Core::new(800.0, CellSize::SMALL);
    c.install(node(0, None, "R", 0, 4, Tags::NONE));
    for (ix, path, count) in [(1,"R/Harbour",4),(2,"R/202610__",3),(3,"R/2026-10 (1)",2),(4,"R/202610__/Camera",1)] {
        let mut n = node(ix, Some(0), path, count, 0, Tags::NONE);
        for row in 0..count {
            let day = match (ix,row) { (1,0..=1) => 0, (1,_) | (2,0) | (4,_) => 1, _ => 2 };
            Arc::make_mut(&mut n.record).set_date(row, DateSlot::Known(day * 86400));
        }
        c.install(n);
    }
    let days = timeline(&mut c, TimelineLevel::Days);
    assert_eq!(DAY_SUMMARY_ROWS.with(|n| n.get()), 10, "one summary visit per photo on the worker");
    let index = days.order.timeline.as_ref().unwrap();
    let summaries: Vec<_> = index.day_folders.iter().map(|s| (s.count,s.single,s.all_phone)).collect();
    assert_eq!(summaries, [(1,Some(1),false),(3,None,false),(2,None,true)]);
    assert_eq!(index.days.groups.iter().map(|g| g.ranks.len()).collect::<Vec<_>>(), [2,4,4]);
    let all = timeline(&mut c, TimelineLevel::AllPhotos);
    assert!(Arc::ptr_eq(index, all.order.timeline.as_ref().unwrap()));
    c.apply(Command::Layout(1200.0.into(), CellSize::LARGE));
    let resized = c.build();
    assert_eq!(resized.order_builds, days.order_builds);
    assert_eq!(DAY_SUMMARY_ROWS.with(|n| n.get()), 10, "level and size changes reuse summaries");
    assert!(Arc::ptr_eq(index, resized.order.timeline.as_ref().unwrap()));
}

/// THE FIRST PHOTO OF A MERGED GROUP WAITS ON THE DATES OF EVERY PART OF THE GROUP, ITS PICKS' TOO: a merged group's
/// first part is in its real order only when the whole group's dates are read (`folder.rs`, `build_folder`), so those
/// are the dates a "Show all in photo view" by date taken waits on (`RollSnapshot::dates_the_first_photo_waits_on`;
/// Codex review 130: only the first part's own folders were named, so the Picks' dates stayed narrowed with hands on
/// the app).
///
/// FALSIFIER (seen red): only the first part's folders named (`first.folders`): `{1}` instead of `{1, 2}`.
#[test]
fn the_first_photo_of_a_merged_group_waits_on_the_dates_of_every_part_of_the_group() {
    let mut c = Core::new(400.0, CellSize::MEDIUM);
    c.apply(Command::FolderSort((crate::support::SortMethod::Taken, false)));
    c.install(node(0, None, "R", 0, 2, Tags::NONE));
    c.install(node(1, Some(0), "R/a", 2, 1, Tags::NONE));
    c.install(node(2, Some(1), "R/a/Picks", 2, 0, Tags::FALCON_OWN.with(Tags::PICKS)));
    c.install(node(3, Some(0), "R/b", 2, 0, Tags::NONE));
    let key = |folder, row| PhotoKey { folder, row };
    let first = |s: &RollSnapshot| s.order.slices.iter().find(|part| part.ranks.contains(&0)).unwrap().clone();
    let all = DatesAwaited::Folders([1, 2].into());
    let s = c.build();
    let part = first(&s);
    assert!(part.merged && part.root == 1 && part.folders == [1], "the first part is a's own photos: {part:?}");
    assert_eq!(s.dates_the_first_photo_waits_on(), all);
    // a's own dates are read: its part still waits on the Picks' dates, and so does the first photo.
    c.apply(Command::Dates(vec![(key(1, 0), DateSlot::Known(20), 147), (key(1, 1), DateSlot::Known(10), 147)]));
    let s = c.build();
    assert!(!first(&s).dates_settled, "a merged group's part is settled with the whole group");
    assert_eq!(s.dates_the_first_photo_waits_on(), all);
    c.apply(Command::Dates(vec![(key(2, 0), DateSlot::Known(40), 147), (key(2, 1), DateSlot::Known(30), 147)]));
    let s = c.build();
    assert!(first(&s).dates_settled);
    assert_eq!(s.dates_the_first_photo_waits_on(), DatesAwaited::Nothing);
}

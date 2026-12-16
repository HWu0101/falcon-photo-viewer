use super::*;
use crate::{
    roll_headings::name_words,
    support::{DATE_CACHE_NAME, EXPORT_MANIFEST_FILE, SortMethod, date_cache_placement},
};
use std::{
    fs,
    num::NonZeroU8,
    sync::atomic::{AtomicUsize, Ordering},
    time::UNIX_EPOCH,
};

struct Tree(PathBuf);

impl Tree {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "falcon-take-in-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn make(&self, folder: &str, photos: &[&str], export: bool) -> PathBuf {
        let path = self.0.join(folder);
        fs::create_dir_all(&path).unwrap();
        for photo in photos {
            fs::write(path.join(photo), b"generated listing only").unwrap();
        }
        if export {
            fs::write(path.join(EXPORT_MANIFEST_FILE), b"{}").unwrap();
        }
        path
    }

    fn start(&self, lister: Arc<impl Lister>) -> RollModel {
        RollModel::start(lister, self.0.clone(), config(), 960.0, CellSize::SMALL).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Gate = (PathBuf, mpsc::Sender<()>, Mutex<mpsc::Receiver<()>>);

#[derive(Default)]
struct CountedDisk {
    listed: Mutex<Vec<PathBuf>>,
    before_listing: Option<Gate>,
    after_listing: Option<Gate>,
}

fn wait_at(gate: &Option<Gate>, path: &Path) -> io::Result<()> {
    if let Some((held, entered, release)) = gate {
        if path == held {
            entered.send(()).unwrap();
            release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .map_err(io::Error::other)?;
        }
    }
    Ok(())
}

impl Lister for CountedDisk {
    fn entries(&self, dir: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        self.listed.lock().unwrap().push(dir.to_owned());
        walk::DiskLister.entries(dir, markers, cancelled)
    }

    fn stamp(&self, dir: &Path) -> io::Result<Option<std::time::SystemTime>> {
        walk::DiskLister.stamp(dir)
    }

    fn root(&self, path: &Path) -> RootFacts {
        walk::DiskLister.root(path)
    }

    fn entry(
        &self,
        parent: &Path,
        name: &std::ffi::OsStr,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<Option<SubDir>> {
        walk::DiskLister.entry(parent, name, cancelled)
    }

    fn list(
        &self,
        path: &Path,
        markers: &[&str],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        self.listed.lock().unwrap().push(path.to_owned());
        wait_at(&self.before_listing, path)?;
        let result = walk::DiskLister.list(path, markers, cancelled);
        wait_at(&self.after_listing, path)?;
        result
    }
}

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "worker did not reach the requested state"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn shown(model: &mut RollModel, ready: impl Fn(&RollSnapshot) -> bool) -> Arc<RollSnapshot> {
    let mut result = None;
    wait(|| {
        model.install_ready(16);
        result = model.snapshot().filter(|s| ready(s)).cloned();
        result.is_some()
    });
    result.unwrap()
}

fn groups(s: &RollSnapshot) -> Vec<(String, Vec<String>)> {
    s.order
        .slices
        .iter()
        .map(|slice| {
            let photos = s.order.photos[slice.ranks.clone()]
                .iter()
                .map(|key| {
                    s.folders[&key.folder]
                        .record
                        .name(key.row as usize)
                        .to_owned()
                })
                .collect();
            (name_words(slice), photos)
        })
        .collect()
}

fn unchanged_photos(before: &RollSnapshot, after: &RollSnapshot) {
    for (ix, old) in &before.folders {
        assert_eq!(old.path, after.folders[ix].path);
        assert!(Arc::ptr_eq(&old.record, &after.folders[ix].record));
    }
    let old_order: Vec<_> = after
        .order
        .photos
        .iter()
        .copied()
        .filter(|key| before.folders.contains_key(&key.folder))
        .collect();
    assert_eq!(old_order.as_slice(), before.order.photos.as_slice());
}

fn write_times(folder: &Path, times: &[(&str, u64)]) {
    for &(name, seconds) in times {
        fs::File::options()
            .write(true)
            .open(folder.join(name))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds))
            .unwrap();
    }
}

fn date_answers(snapshot: &RollSnapshot, samples: &[(&str, i64)]) -> Vec<(PhotoKey, DateSlot, u8)> {
    samples
        .iter()
        .map(|&(name, date)| {
            let key = snapshot
                .order
                .photos
                .iter()
                .find(|key| snapshot.folders[&key.folder].record.name(key.row as usize) == name)
                .expect("generated photo in the roll");
            (*key, DateSlot::Known(date), 147)
        })
        .collect()
}

fn send_dates(
    model: &mut RollModel,
    shown_before: &RollSnapshot,
    samples: &[(&str, i64)],
) -> Arc<RollSnapshot> {
    let answers = date_answers(shown_before, samples);
    model.dates(answers.clone());
    shown(model, |s| {
        answers
            .iter()
            .all(|&(key, date, _)| s.folders[&key.folder].record.date(key.row as usize) == date)
    })
}

fn folder_names(s: &RollSnapshot) -> Vec<&str> {
    s.order
        .slices
        .iter()
        .map(|slice| slice.name.as_ref())
        .collect()
}

fn take_in_date_order(remembered: bool) {
    use FolderOrderMethod::{Earliest, Latest};
    for (method, descending, old, final_order, new_dates) in [
        (
            Earliest,
            false,
            ["shoot", "first", "last", "other"],
            ["shoot", "export", "first", "last", "other"],
            [50, 550],
        ),
        (
            Latest,
            true,
            ["other", "shoot", "last", "first"],
            ["other", "shoot", "export", "last", "first"],
            [450, 800],
        ),
    ] {
        let tree = Tree::new();
        for (folder, name, timestamp) in [
            ("shoot", "base.jpg", 400),
            ("shoot/first", "early.jpg", 350),
            ("shoot/last", "late.jpg", 150),
            ("other", "separate.jpg", 100),
        ] {
            write_times(&tree.make(folder, &[name], false), &[(name, timestamp)]);
        }
        let old_dates = [
            ("base", 100),
            ("early", 300),
            ("late", 700),
            ("separate", 900),
        ];
        let order = FolderOrder { method, descending };
        let open = |cached| {
            let mut model = if cached {
                RollModel::start_cached(
                    Arc::new(walk::DiskLister),
                    tree.0.clone(),
                    config(),
                    960.0,
                    CellSize::SMALL,
                )
                .unwrap()
            } else {
                tree.start(Arc::new(walk::DiskLister))
            };
            model.folder_order(order);
            model.merge_layer(MergeLayer(None));
            let initial = first_finished_snapshot(&mut model);
            (model, initial)
        };
        let old_limits = date_cache_placement::limits();
        if remembered {
            date_cache_placement::set_limits(date_cache_placement::Limits::new(1, 100));
            let (mut seed, initial) = open(true);
            let capture = seed.drive.as_ref().unwrap().capture().unwrap().clone();
            for (key, date, shape) in date_answers(&initial, &old_dates) {
                capture.accepted(key, date, shape, true);
            }
            seed.cancel();
            wait(|| capture.status() == (false, 0, 0, false));
        }
        let (mut model, initial) = open(remembered);
        let before = if remembered {
            assert!(initial.folders.values().all(|node| node.dates_at_listing));
            initial
        } else {
            assert_ne!(
                folder_names(&initial),
                old,
                "file times sort the old tree differently"
            );
            send_dates(&mut model, &initial, &old_dates)
        };
        assert_eq!(folder_names(&before), old);

        // A later export write must not make the shoot the newest sibling.
        let export = tree.make("shoot/export", &["a.jpg", "b.jpg"], true);
        write_times(&export, &[("a.jpg", 1_000), ("b.jpg", 1_001)]);
        assert_eq!(model.take_in(&before, &[export]), TakeIn::Taking);
        let adopted = shown(&mut model, |s| s.folders.len() == before.folders.len() + 1);
        unchanged_photos(&before, &adopted);
        let mut provisional = old.to_vec();
        let after_children = provisional
            .iter()
            .position(|name| *name == "shoot")
            .unwrap()
            + 3;
        provisional.insert(after_children, "export");
        assert_eq!(folder_names(&adopted), provisional);

        let partial = send_dates(&mut model, &adopted, &[("a", new_dates[0])]);
        assert!(Arc::ptr_eq(&adopted.order.photos, &partial.order.photos));
        let settled = send_dates(&mut model, &partial, &[("b", new_dates[1])]);
        unchanged_photos(&before, &settled);
        assert_eq!(folder_names(&settled), final_order);
        assert_eq!(settled.order_builds, adopted.order_builds + 1);

        let (mut fresh, initial) = open(false);
        let dates: Vec<_> = old_dates
            .into_iter()
            .chain([("a", new_dates[0]), ("b", new_dates[1])])
            .collect();
        let reference = send_dates(&mut fresh, &initial, &dates);
        assert_eq!(groups(&settled), groups(&reference));
        let capture = model
            .drive
            .as_ref()
            .and_then(|drive| drive.capture())
            .cloned();
        model.cancel();
        if let Some(capture) = capture {
            wait(|| capture.status() == (false, 0, 0, false));
        }
        date_cache_placement::set_limits(old_limits);
    }
}

#[test]
fn take_in_date_order_keeps_existing_folders_settled_after_a_cold_listing() {
    take_in_date_order(false);
}

#[test]
fn take_in_date_order_keeps_existing_folders_settled_with_a_remembered_cache() {
    take_in_date_order(true);
}

#[test]
fn take_in_date_order_keeps_existing_places_when_the_fresh_sort_would_change_them() {
    let mut core = Core::new(960.0, CellSize::SMALL);
    let modified = 1_700_000_100;
    core.clock.seed_day_offset(modified, 3_600);
    core.install(node(0, None, "R", 0, 2, Tags::NONE));
    core.install(node(1, Some(0), "R/shoot", 2, 0, Tags::NONE));
    core.install(node(2, Some(0), "R/other", 1, 0, Tags::NONE));
    core.apply(Command::FolderSort((SortMethod::Taken, false)));
    let order = FolderOrder {
        method: FolderOrderMethod::Latest,
        descending: true,
    };
    core.apply(Command::FolderOrder(order));
    core.apply(Command::Progress(Progress::Finished));
    core.apply(Command::Dates(vec![
        (
            PhotoKey { folder: 1, row: 0 },
            DateSlot::Known(modified + 1_800),
            0,
        ),
        (PhotoKey { folder: 1, row: 1 }, DateSlot::KnownAbsent, 0),
        (
            PhotoKey { folder: 2, row: 0 },
            DateSlot::Known(modified + 4_000),
            0,
        ),
    ]));
    let before = core.build();
    assert_eq!(folder_names(&before), ["other", "shoot"]);
    assert_eq!(
        before.order.photos[1].row, 1,
        "the singleton's file time comes first"
    );

    assert!(core.apply(Command::Adopt(node(
        3,
        Some(1),
        "R/shoot/export",
        1,
        0,
        Tags::EXPORT
    ))));
    let unread = core.build();
    unchanged_photos(&before, &unread);
    let rebuilt_photos = |shown: &RollSnapshot| {
        retained_order(
            &shown.folders,
            |key| shown.order.ranks.contains_key(&key),
            shown.merge_layer,
            shown.folder_sort,
            shown.folder_order,
            RetainedFolderOrder {
                snapshot: shown,
                expanded: &shown.expanded,
                adoptions: shown.retained_adoptions.as_ref(),
                previous: Some(&shown.order),
            },
        )
        .photos
    };
    assert_eq!(rebuilt_photos(&unread), unread.order.photos);
    core.apply(Command::Dates(vec![(
        PhotoKey { folder: 3, row: 0 },
        DateSlot::Known(modified + 5_000),
        0,
    )]));
    let after = core.build();
    unchanged_photos(&before, &after);
    assert_eq!(folder_names(&after), ["other", "shoot", "shoot"]);
    assert_eq!(rebuilt_photos(&after), after.order.photos);
    // The explicit folder-order pick uses the updated parent date.
    core.apply(Command::FolderOrder(FolderOrder {
        descending: false,
        ..order
    }));
    assert_eq!(folder_names(&core.build()), ["other", "shoot", "shoot"]);
    core.apply(Command::FolderOrder(order));
    assert_eq!(folder_names(&core.build()), ["shoot", "shoot", "other"]);
}

#[test]
fn take_in_date_order_resorts_new_photos_in_a_settled_merged_run() {
    for layer in [MergeLayer::default(), MergeLayer(NonZeroU8::new(1))] {
        let tree = Tree::new();
        tree.make("Picks", &["copy.jpg"], false);
        tree.make("other", &["original.jpg"], false);
        let open = || {
            let mut model = tree.start(Arc::new(walk::DiskLister));
            model.folder_sort((SortMethod::Taken, false));
            model.merge_layer(layer);
            let initial = first_finished_snapshot(&mut model);
            (model, initial)
        };
        let (mut model, initial) = open();
        let old_dates = [("copy", 100), ("original", 200)];
        let before = send_dates(&mut model, &initial, &old_dates);
        let export = tree.make("Picks/export", &["a.jpg", "b.jpg"], true);
        write_times(&export, &[("a.jpg", 300), ("b.jpg", 400)]);
        assert_eq!(model.take_in(&before, &[export]), TakeIn::Taking);
        let adopted = shown(&mut model, |s| s.folders.len() == before.folders.len() + 1);
        unchanged_photos(&before, &adopted);
        let partial = send_dates(&mut model, &adopted, &[("a", 400)]);
        assert!(Arc::ptr_eq(&adopted.order.photos, &partial.order.photos));
        let settled = send_dates(&mut model, &partial, &[("b", 300)]);
        let (mut fresh, initial) = open();
        let dates: Vec<_> = old_dates
            .into_iter()
            .chain([("a", 400), ("b", 300)])
            .collect();
        let reference = send_dates(&mut fresh, &initial, &dates);
        unchanged_photos(&before, &settled);
        assert_eq!(groups(&settled), groups(&reference));
        assert_eq!(settled.order_builds, adopted.order_builds + 1);
    }
}

#[test]
fn take_in_core_extends_the_settled_expanded_exports_group() {
    let mut core = Core::new(960.0, CellSize::SMALL);
    core.merge_layer = MergeLayer(NonZeroU8::new(2));
    core.install(node(0, None, "R", 0, 1, Tags::NONE));
    core.install(node(1, Some(0), "R/S", 1, 1, Tags::NONE));
    core.install(node(
        2,
        Some(1),
        "R/S/Picks",
        1,
        1,
        Tags::PICKS.with(Tags::FALCON_OWN),
    ));
    core.install(node(
        3,
        Some(2),
        "R/S/Picks/export",
        1,
        0,
        Tags::EXPORT.with(Tags::FALCON_OWN),
    ));
    core.apply(Command::Progress(Progress::Finished));
    core.folder_sort = (crate::support::SortMethod::Taken, false);
    core.apply(Command::Dates(
        (1..=3)
            .map(|folder| {
                (
                    PhotoKey { folder, row: 0 },
                    DateSlot::Known(i64::from(folder)),
                    0,
                )
            })
            .collect(),
    ));
    let mut expanded = Expanded::default();
    expanded.toggle(Path::new("R/S"), Category::Exports);
    core.apply(Command::Expanded(Arc::new(expanded)));
    let before = core.build();
    assert!(
        before.date_reorders > 0,
        "the shoot has reached the date reorder"
    );

    let new = node(
        4,
        Some(1),
        "R/S/export",
        1,
        0,
        Tags::EXPORT.with(Tags::HIDDEN),
    );
    let listing = new.record.listing_read;
    let command = Command::Adopt(new);
    assert!(close_rotations::CountWork::affects(&command));
    assert!(core.apply(command));
    let after = core.build();
    assert_eq!(
        after.folders[&1].children, 2,
        "the merged run still accounts for every child"
    );
    unchanged_photos(&before, &after);
    assert!(Arc::ptr_eq(&before.expanded, &after.expanded));
    assert_eq!(after.date_reorders, before.date_reorders);
    assert_eq!(
        after.helper_exclusions.photos,
        before.helper_exclusions.photos + 1
    );
    let exports: Vec<_> = after
        .order
        .slices
        .iter()
        .filter(|s| s.category == Category::Exports)
        .collect();
    assert_eq!(exports.len(), 3);
    assert_eq!(exports[0].holder.as_deref(), Some("S"));
    assert_eq!(exports[0].shape, Shape::Open { photos: 2 });
    assert_eq!(after.order.photos[exports[1].ranks.clone()][0].folder, 4);
    assert_eq!(after.order.photos[exports[2].ranks.clone()][0].folder, 3);
    core.apply(Command::ReviewPage(ReviewPage {
        folder: 4,
        listing,
        revision: 1,
        rows: Some(vec![(0, 8)]),
    }));
    assert_eq!(core.review_counts().picks, 1);
}

#[test]
fn take_in_finished_walk_lists_only_the_export_and_preserves_the_old_order() {
    let tree = Tree::new();
    tree.make("shoot", &["original.jpg"], false);
    tree.make("shoot/day", &["another.jpg"], false);
    tree.make("shoot/Picks", &["copy.jpg"], false);
    tree.make("shoot/Picks/export", &["z-picks.jpg"], true);
    tree.make("other", &["second.jpg"], false);
    let lister = Arc::new(CountedDisk::default());
    let mut model = tree.start(lister.clone());
    let before = first_finished_snapshot(&mut model);
    lister.listed.lock().unwrap().clear();
    let export = tree.make("shoot/export", &["a-export.jpg", "b-export.jpg"], true);
    assert_eq!(
        model.take_in(&before, &[export.clone(), export.clone()]),
        TakeIn::Taking
    );
    let after = shown(&mut model, |s| s.folders.len() == before.folders.len() + 1);
    let next = before.folders.last_key_value().unwrap().0 + 1;
    let adopted = &after.folders[&next];
    assert_eq!(*adopted.path, export);
    assert_eq!(
        *after.folders[&adopted.parent.unwrap()].path,
        tree.0.join("shoot")
    );
    assert!(adopted.record.tags.contains(Tags::EXPORT));
    assert_eq!(*lister.listed.lock().unwrap(), [export]);
    assert_eq!(after.progress, Progress::Finished);
    unchanged_photos(&before, &after);
    let mut fresh = tree.start(Arc::new(walk::DiskLister));
    assert_eq!(groups(&after), groups(&first_finished_snapshot(&mut fresh)));
    let exports: Vec<_> = after
        .order
        .slices
        .iter()
        .filter(|s| s.category == Category::Exports)
        .collect();
    assert_eq!(exports.len(), 1);
    assert_eq!(exports[0].holder.as_deref(), Some("shoot"));
    assert_eq!(exports[0].ranks.len(), 3);
}

#[test]
fn take_in_picks_uses_its_name_and_stays_out_of_timeline() {
    let tree = Tree::new();
    tree.make("CaptureOne", &["original.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = first_finished_snapshot(&mut model);
    let picks = tree.make("CaptureOne/Picks", &["copy.jpg"], false);
    assert_eq!(model.take_in(&before, &[picks]), TakeIn::Taking);
    let after = shown(&mut model, |s| s.folders.len() == 3);
    let picked = &after.folders[&2];
    assert!(picked.record.tags.contains(Tags::PICKS));
    assert!(
        picked.record.tags.contains(Tags::HELPER),
        "the new folder inherits the parent's helper tag"
    );
    assert!(
        after
            .order
            .slices
            .iter()
            .any(|s| s.category == Category::Picks && s.ranks.len() == 1)
    );
    model.cut(Cut::Timeline(TimelineLevel::AllPhotos));
    let timeline = shown(&mut model, |s| matches!(s.cut, Cut::Timeline(_)));
    assert!(!timeline.included_folders.contains(&picked.ix));
    assert_eq!(timeline.order.photos.len(), 1);
}

#[test]
fn take_in_restarts_without_a_change_for_held_unknown_outside_or_cancelled_paths() {
    let tree = Tree::new();
    let shoot = tree.make("shoot", &["old.jpg"], false);
    let lister = Arc::new(CountedDisk::default());
    let mut model = tree.start(lister.clone());
    let before = first_finished_snapshot(&mut model);
    lister.listed.lock().unwrap().clear();
    let new = tree.make("shoot/export", &["new.jpg"], true);
    for folders in [
        vec![shoot],
        vec![tree.0.join("SHOOT")],
        vec![new.clone(), tree.0.join("unseen/Picks")],
        vec![tree.0.with_extension("sibling").join("Picks")],
        vec![tree.0.join("shoot/../Picks")],
        vec![],
    ] {
        assert_eq!(model.take_in(&before, &folders), TakeIn::Restart);
    }
    assert_eq!(model.install_ready(16), 0);
    assert!(Arc::ptr_eq(&before, model.snapshot().unwrap()));
    assert!(lister.listed.lock().unwrap().is_empty());
    model.cancel();
    assert_eq!(model.take_in(&before, &[new]), TakeIn::Restart);
    assert_eq!(model.install_ready(16), 0);
}

#[test]
fn take_in_worker_refusal_requests_restart_without_publishing_a_partial_batch() {
    let tree = Tree::new();
    tree.make("shoot", &["old.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = first_finished_snapshot(&mut model);
    let export = tree.make("shoot/export", &["new.jpg"], true);
    assert_eq!(
        model.take_in(&before, &[export.clone(), tree.0.join("shoot/Picks")]),
        TakeIn::Taking
    );
    wait(|| model.take_in_needs_restart());
    assert_eq!(model.install_ready(16), 0);
    assert!(Arc::ptr_eq(&before, model.snapshot().unwrap()));
    assert_eq!(model.take_in(&before, &[export]), TakeIn::Restart);
}

#[test]
fn take_in_during_discovery_waits_and_deduplicates_what_the_walk_found() {
    let tree = Tree::new();
    tree.make("ready", &["old.jpg"], false);
    let slow = tree.make("slow", &["other.jpg"], false);
    let (entered, waiting) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let lister = Arc::new(CountedDisk {
        before_listing: Some((slow, entered, Mutex::new(held))),
        ..Default::default()
    });
    let mut model = tree.start(lister.clone());
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    let before = shown(&mut model, |s| s.folders.len() == 2);
    assert_eq!(before.progress, Progress::Walking);
    let export = tree.make("ready/export", &["new.jpg"], true);
    let picks = tree.make("slow/Picks", &["found.jpg"], false);
    assert_eq!(
        model.take_in(&before, &[export.clone(), picks.clone()]),
        TakeIn::Taking
    );
    assert_eq!(
        model.take_in(&before, std::slice::from_ref(&export)),
        TakeIn::Taking
    );
    assert!(!lister.listed.lock().unwrap().contains(&export));
    release.send(()).unwrap();
    let after = shown(&mut model, |s| {
        s.progress == Progress::Finished && s.folders.len() == 5
    });
    assert_eq!(*after.folders[&3].path, picks);
    assert_eq!(*after.folders[&4].path, export);
    assert_eq!(after.folders[&1].children, 1);
    assert_eq!(after.folders[&2].children, 1);
    let listed = lister.listed.lock().unwrap();
    for path in [picks, export] {
        assert_eq!(listed.iter().filter(|p| **p == path).count(), 1);
    }
}

#[test]
fn take_in_restarts_if_discovery_listed_the_destination_before_the_job_finished() {
    let tree = Tree::new();
    tree.make("shoot", &["old.jpg"], false);
    let export = tree.make("shoot/export", &["first.jpg"], true);
    let (entered, waiting) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let lister = Arc::new(CountedDisk {
        after_listing: Some((export.clone(), entered, Mutex::new(held))),
        ..Default::default()
    });
    let mut model = tree.start(lister.clone());
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    let before = shown(&mut model, |s| s.folders.len() == 2);
    tree.make("shoot/export", &["last.jpg"], true);
    assert_eq!(
        model.take_in(&before, std::slice::from_ref(&export)),
        TakeIn::Taking
    );
    release.send(()).unwrap();
    let after = first_finished_snapshot(&mut model);
    assert_eq!(*after.folders[&2].path, export);
    assert_eq!(
        after.folders[&2].record.len(),
        1,
        "discovery missed the job's last photo"
    );
    wait(|| model.take_in_needs_restart());
    assert_eq!(
        model.install_ready(16),
        0,
        "the stale path was not listed a second time"
    );
    assert_eq!(
        lister
            .listed
            .lock()
            .unwrap()
            .iter()
            .filter(|path| **path == export)
            .count(),
        1
    );
}

#[test]
fn take_in_capture_covers_the_new_tree_and_a_fresh_open_uses_its_cache() {
    let tree = Tree::new();
    tree.make("shoot", &["old.jpg"], false);
    let previous = date_cache_placement::limits();
    date_cache_placement::set_limits(date_cache_placement::Limits::new(1, 100));
    let open = || {
        RollModel::start_cached(
            Arc::new(walk::DiskLister),
            tree.0.clone(),
            config(),
            960.0,
            CellSize::SMALL,
        )
        .unwrap()
    };
    let mut model = open();
    let before = first_finished_snapshot(&mut model);
    let capture = model.drive.as_ref().unwrap().capture().unwrap().clone();
    let export = tree.make("shoot/export", &["new.jpg"], true);
    assert_eq!(
        model.take_in(&before, std::slice::from_ref(&export)),
        TakeIn::Taking
    );
    let after = shown(&mut model, |s| s.folders.len() == 3);
    let batch = capture.batch().unwrap().request;
    assert_eq!(batch.folders.len(), after.folders.len());
    assert_eq!(batch.folders[2].dir, export);
    assert_eq!(batch.folders[2].count.parent, Some(1));
    assert_eq!(
        batch.complete_subtrees.as_slice(),
        std::slice::from_ref(&tree.0)
    );
    capture.read_pass_ended(before.folders.len());
    assert!(!capture.observation().1);
    capture.read_pass_ended(after.folders.len());
    assert!(capture.observation().1);
    for folder in [1, 2] {
        capture.accepted(
            PhotoKey { folder, row: 0 },
            DateSlot::Known(100 + i64::from(folder)),
            147,
            true,
        );
    }
    model.cancel();
    wait(|| capture.status() == (false, 0, 0, false));
    assert!(tree.0.join(DATE_CACHE_NAME).is_file());
    let mut fresh = open();
    let reopened = first_finished_snapshot(&mut fresh);
    assert_eq!(reopened.folders[&2].record.date(0), DateSlot::Known(102));
    let capture = fresh.drive.as_ref().unwrap().capture().unwrap().clone();
    fresh.cancel();
    wait(|| capture.status() == (false, 0, 0, false));
    date_cache_placement::set_limits(previous);
}

#[test]
fn take_in_drop_and_cancel_end_the_walk_and_release_the_cache_producer() {
    for cancel in [false, true] {
        let tree = Tree::new();
        let lister = Arc::new(CountedDisk::default());
        let weak = Arc::downgrade(&lister);
        let mut model =
            RollModel::start_cached(lister, tree.0.clone(), config(), 960.0, CellSize::SMALL)
                .unwrap();
        let _ = first_finished_snapshot(&mut model);
        let capture = model.drive.as_ref().unwrap().capture().unwrap().clone();
        assert!(
            weak.upgrade().is_some(),
            "the finished walk can still take a request"
        );
        if cancel {
            model.cancel();
            wait(|| weak.upgrade().is_none() && capture.status() == (false, 0, 0, false));
        } else {
            drop(model);
            wait(|| weak.upgrade().is_none() && capture.status() == (false, 0, 0, false));
        }
    }
}

// A barrier on the walk coordinator makes zero and duplicate observations deterministic.
fn arrivals_check(model: &RollModel, path: &Path) -> usize {
    let port = model.new_photo_events().unwrap();
    port.changed(path.to_owned());
    model.arrivals_barrier();
    model.pending_photos()
}

#[test]
fn arrivals_in_front() {
    let tree = Tree::new();
    tree.make("day", &["before.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = shown(&mut model, |s| s.progress == Progress::Finished);
    let day = tree.make("day", &["added.jpg"], false);
    assert_eq!(arrivals_check(&model, &day.join("added.jpg")), 1);
    assert_eq!(model.pending_photos(), 1);
    assert!(Arc::ptr_eq(model.snapshot().unwrap(), &before));
    let timeline = Cut::Timeline(TimelineLevel::AllPhotos);
    model.cut(timeline);
    shown(&mut model, |s| s.cut == timeline);
    model.folder_sort((SortMethod::Name, true));
    model.cut(Cut::Folder);
    shown(&mut model, |s| s.cut == Cut::Folder && s.folder_sort.1);
    assert_eq!(model.pending_photos(), 1);
    model.cancel();
    let next = Tree::new();
    let mut model = next.start(Arc::new(walk::DiskLister));
    shown(&mut model, |s| s.progress == Progress::Finished);
    assert_eq!(model.pending_photos(), 0);
}

#[test]
fn arrivals_on_return_only_lists_changed_folders() {
    let tree = Tree::new();
    let untouched = tree.make("untouched", &["old.jpg"], false);
    let changed = tree.make("changed", &[], false);
    // Start with settled directory timestamps so the unchanged folders can be skipped.
    for dir in [&tree.0, &untouched, &changed] {
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
            options.access_mode(FILE_WRITE_ATTRIBUTES.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
        }
        options.open(dir).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
    }
    let disk = Arc::new(CountedDisk::default());
    let mut model = tree.start(disk.clone());
    shown(&mut model, |s| s.progress == Progress::Finished);
    disk.listed.lock().unwrap().clear();
    let dir = tree.make("changed", &["new.jpg"], false);
    model.window_returned();
    model.arrivals_barrier();
    assert_eq!(
        model.pending_photos(),
        0,
        "the return must consume even its own fresh finds"
    );
    shown(&mut model, |s| s.order.photos.len() == 2);
    assert_eq!(*disk.listed.lock().unwrap(), [dir.clone(), dir]); // entries, then the accepted walk pairing
}

#[test]
fn arrivals_duplicate() {
    let tree = Tree::new();
    let mut model = tree.start(Arc::new(walk::DiskLister));
    shown(&mut model, |s| s.progress == Progress::Finished);
    let file = tree.make("", &["new.jpg"], false).join("new.jpg");
    assert_eq!(arrivals_check(&model, &file), 1);
    assert_eq!(arrivals_check(&model, &file), 1);
}

#[test]
fn arrivals_removed() {
    let tree = Tree::new();
    let mut model = tree.start(Arc::new(walk::DiskLister));
    shown(&mut model, |s| s.progress == Progress::Finished);
    let file = tree.make("", &["new.jpg"], false).join("new.jpg");
    assert_eq!(arrivals_check(&model, &file), 1);
    fs::remove_file(&file).unwrap();
    assert_eq!(arrivals_check(&model, &file), 0);
}

#[test]
fn arrivals_pair_in_a_new_subtree() {
    let tree = Tree::new();
    let mut model = tree.start(Arc::new(walk::DiskLister));
    shown(&mut model, |s| s.progress == Progress::Finished);
    tree.make("day/inside", &["new.cr3", "new.jpg"], false);
    assert_eq!(arrivals_check(&model, &tree.0.join("day")), 1);
    assert!(model.add_pending_photos());
    let after = shown(&mut model, |s| s.order.photos.len() == 1);
    let key = after.order.photos[0];
    let node = &after.folders[&key.folder];
    let shot = node.record.shot(&node.path, key.row as usize);
    assert!(shot.has_raw && shot.has_jpg);
    assert!(model.new_marks.contains(&after, key));
    assert_eq!(model.pending_photos(), 0);
}

#[test]
fn arrivals_policy_on_return() {
    use super::arrivals::{Policy, When, NEW_PHOTO_POLICY};
    assert_eq!(NEW_PHOTO_POLICY, Policy::OnReturn);
    assert_eq!(
        (Policy::OnReturn.when(false), Policy::OnReturn.when(true)),
        (When::Wait, When::Add)
    );
}

#[test]
fn arrivals_cloud_entry_is_counted_without_opening_headers() {
    struct Cloud;
    impl Lister for Cloud {
        fn root(&self, dir: &Path) -> RootFacts {
            walk::DiskLister.root(dir)
        }
        fn list(
            &self,
            dir: &Path,
            markers: &[&str],
            cancel: &(dyn Fn() -> bool + Sync),
        ) -> io::Result<WalkListing> {
            assert!(
                !dir.join("added.png").exists(),
                "ordinary pairing would open the shared-stem files"
            );
            walk::DiskLister.list(dir, markers, cancel)
        }
        fn entries(
            &self,
            dir: &Path,
            markers: &[&str],
            cancel: &(dyn Fn() -> bool + Sync),
        ) -> io::Result<WalkListing> {
            let mut listing = walk::DiskLister.entries(dir, markers, cancel)?;
            assert_eq!(listing.scan.header_reads, 0);
            for shot in &mut listing.scan.shots {
                shot.cloud_placeholder = true;
            }
            Ok(listing)
        }
    }
    let tree = Tree::new();
    tree.make("", &["added.jpg"], false);
    let mut model = tree.start(Arc::new(Cloud));
    let before = shown(&mut model, |s| s.progress == Progress::Finished);
    tree.make("", &["added.png"], false);
    assert_eq!(arrivals_check(&model, &tree.0.join("added.png")), 1);
    assert!(Arc::ptr_eq(model.snapshot().unwrap(), &before));
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn arrivals_tree_watcher_reports_a_copy_in_front() {
    let tree = Tree::new();
    tree.make("", &["before.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = shown(&mut model, |s| s.progress == Progress::Finished);
    let watch = crate::roll_thumbs::watch::Watch::start(
        tree.0.clone(),
        Arc::new(|| {}),
        model.new_photo_events().unwrap().clone(),
    )
    .unwrap();
    wait(|| watch.drain().live);
    model.arrivals_barrier();
    fs::copy(tree.0.join("before.jpg"), tree.0.join("after.jpg")).unwrap();
    wait(|| model.pending_photos() == 1);
    assert!(Arc::ptr_eq(model.snapshot().unwrap(), &before));
}

#[test]
fn arrivals_date_taken_places_new_rows_after_the_ordinary_date_answers() {
    let tree = Tree::new();
    let dir = tree.make("day", &["a.jpg", "b.jpg"], false);
    write_times(&dir, &[("a.jpg", 100), ("b.jpg", 300)]);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    model.folder_sort((SortMethod::Taken, false));
    let initial = first_finished_snapshot(&mut model);
    let before = send_dates(&mut model, &initial, &[("a", 300), ("b", 100)]);
    let photos = |s: &RollSnapshot| groups(s).pop().unwrap().1;
    assert_eq!(photos(&before), ["b", "a"]);
    tree.make("day", &["x.jpg", "y.jpg"], false);
    write_times(&dir, &[("x.jpg", 400), ("y.jpg", 500)]);
    assert_eq!(arrivals_check(&model, &dir), 2);
    assert!(model.add_pending_photos());
    let added = shown(&mut model, |s| s.order.photos.len() == 4);
    // Clearing the run's settlement puts a before b by file time on this frame.
    assert_eq!(photos(&added), ["b", "a", "x", "y"]);
    let partial = send_dates(&mut model, &added, &[("x", 200)]);
    assert_eq!(photos(&partial), photos(&added));
    let settled = send_dates(&mut model, &partial, &[("y", 50)]);
    assert_eq!(photos(&settled), ["y", "b", "x", "a"]);
}

#[test]
fn arrivals_date_taken_preserves_the_order_kept_when_a_run_was_merged() {
    let tree = Tree::new();
    let root = tree.make("", &["a.jpg", "b.jpg"], false);
    write_times(&root, &[("a.jpg", 100), ("b.jpg", 400)]);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    model.folder_sort((SortMethod::Taken, false));
    model.merge_layer(MergeLayer(NonZeroU8::new(1)));
    let initial = first_finished_snapshot(&mut model);
    let a = date_answers(&initial, &[("a", 0)])[0].0;
    let base = 1_700_000_000;
    model.dates(vec![(a, DateSlot::KnownAbsent, 147)]);
    model.placements(vec![PlacementFolder {
        folder: a.folder,
        month_bounds: vec![(a.row, base + 300)],
        ..Default::default()
    }]);
    let before = send_dates(&mut model, &initial, &[("b", base + 200)]);
    let photos = |s: &RollSnapshot| groups(s).pop().unwrap().1;
    assert_eq!(photos(&before), ["a", "b"]);

    // With several members the month bound would sort A after B on a fresh build.
    // Taking in the child retains the order already on screen.
    tree.make("child", &["child.jpg"], false);
    model.window_returned();
    let adopted = shown(&mut model, |s| s.order.photos.len() == 3);
    let adopted = send_dates(&mut model, &adopted, &[("child", base + 900_000)]);
    assert_eq!(photos(&adopted), ["a", "b", "child"]);

    tree.make("", &["x.jpg", "y.jpg"], false);
    write_times(&root, &[("x.jpg", 200_000), ("y.jpg", 300_000)]);
    model.window_returned();
    let added = shown(&mut model, |s| s.order.photos.len() == 5);
    assert_eq!(photos(&added), ["a", "b", "x", "y", "child"]);
    let partial = send_dates(&mut model, &added, &[("x", base + 50)]);
    assert!(Arc::ptr_eq(&added.order.photos, &partial.order.photos));
    let settled = send_dates(&mut model, &partial, &[("y", base + 400)]);
    assert_eq!(photos(&settled), ["x", "a", "b", "y", "child"]);
    assert_eq!(settled.order_builds, added.order_builds + 1);
}

#[test]
fn arrivals_moved_files_and_folders_restart_with_only_outside_photos_marked() {
    for action in ["move", "rename", "folder"] {
        let tree = Tree::new();
        let source = tree.make("from", &["old.jpg"], false);
        let dest = tree.make("to", &[], false);
        let mut model = tree.start(Arc::new(walk::DiskLister));
        first_finished_snapshot(&mut model);
        // A deletion by itself keeps the displayed roll until a real addition needs a walk.
        let away = tree.0.join("holding.tmp");
        fs::rename(source.join("old.jpg"), &away).unwrap();
        assert_eq!(arrivals_check(&model, &source), 0);
        model.window_returned();
        model.arrivals_barrier();
        assert!(!model.take_in_needs_restart());
        fs::rename(&away, source.join("old.jpg")).unwrap();
        match action {
            "folder" => fs::rename(&source, tree.0.join("renamed")).unwrap(),
            "rename" => fs::rename(source.join("old.jpg"), source.join("renamed.jpg")).unwrap(),
            _ => fs::rename(source.join("old.jpg"), dest.join("old.jpg")).unwrap(),
        }
        // Same camera name as the moved photo, different listing facts.
        tree.make("elsewhere", &["old.jpg"], false);
        write_times(&tree.0.join("elsewhere"), &[("old.jpg", 40)]);
        model.window_returned();
        model.arrivals_barrier();
        // Partial adoption would publish a duplicate at the old address.
        assert!(model.take_in_needs_restart(), "{action}");
        assert_eq!(model.install_ready(16), 0);
        let marks = model.new_marks.clone();
        model.cancel();
        let mut fresh = tree.start(Arc::new(walk::DiskLister));
        fresh.new_marks = marks;
        let after = first_finished_snapshot(&mut fresh);
        assert_eq!(after.order.photos.len(), 2);
        for &key in after.order.photos.iter() {
            assert_eq!(fresh.new_marks.contains(&after, key),
                after.folders[&key.folder].path.ends_with("elsewhere"), "{action}");
        }
    }
}

#[test]
fn arrivals_late_half_attaches_without_another_arrival_and_carries_the_row() {
    for (first, half, already_new) in [("one.jpg", "one.cr3", false), ("one.cr3", "one.jpg", true)] {
        let tree = Tree::new();
        if !already_new { tree.make("", &[first], false); }
        let mut model = tree.start(Arc::new(walk::DiskLister));
        first_finished_snapshot(&mut model);
        if already_new {
            tree.make("", &[first], false);
            model.window_returned();
        }
        let before = shown(&mut model, |s| s.order.photos.len() == 1);
        let key = before.order.photos[0];
        before.folders[&key.folder].record.edit_marks("one", 4);
        send_dates(&mut model, &before, &[("one", 123)]);
        tree.make("", &[half], false);
        assert_eq!(arrivals_check(&model, &tree.0), 0);
        model.window_returned();
        model.arrivals_barrier();
        // Omitting pair-only updates leaves this worker with nothing to install.
        assert_eq!(model.install_ready(16), 1);
        let after = shown(&mut model, |s| {
            let node = &s.folders[&key.folder];
            let shot = node.record.shot(&node.path, key.row as usize);
            shot.has_jpg && shot.has_raw
        });
        assert_eq!(&*after.order.photos, &[key]);
        let record = &after.folders[&key.folder].record;
        assert_eq!(record.date(key.row as usize), DateSlot::Known(123));
        assert_eq!(record.aspect(key.row as usize), 147);
        assert_eq!(record.marks(key.row as usize) & 7, 4);
        assert_eq!(model.new_marks.contains(&after, key), already_new);
    }
}

#[test]
fn arrivals_late_half_restarts_a_stale_walk_and_keeps_its_new_mark() {
    let tree = Tree::new();
    tree.make("", &["removed.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    first_finished_snapshot(&mut model);
    tree.make("", &["pair.cr3"], false);
    assert_eq!(arrivals_check(&model, &tree.0), 1);
    model.window_returned();
    let before = shown(&mut model, |s| s.order.photos.len() == 2);
    assert_eq!(before.order.photos.iter().filter(|&&key| model.new_marks.contains(&before, key)).count(), 1);

    fs::remove_file(tree.0.join("removed.jpg")).unwrap();
    assert_eq!(arrivals_check(&model, &tree.0), 0);
    model.window_returned();
    model.arrivals_barrier();
    assert!(!model.take_in_needs_restart());

    tree.make("", &["pair.jpg"], false);
    assert_eq!(arrivals_check(&model, &tree.0), 0);
    model.window_returned();
    model.arrivals_barrier();
    assert!(model.take_in_needs_restart(), "pairing is pending even with zero new photos");
    assert_eq!(model.install_ready(16), 0);
    let marks = model.new_marks.clone();
    model.cancel();
    let mut fresh = tree.start(Arc::new(walk::DiskLister));
    fresh.new_marks = marks;
    let after = first_finished_snapshot(&mut fresh);
    assert_eq!(after.order.photos.len(), 1);
    let key = after.order.photos[0];
    let node = &after.folders[&key.folder];
    let shot = node.record.shot(&node.path, key.row as usize);
    assert!(shot.has_jpg && shot.has_raw);
    assert!(fresh.new_marks.contains(&after, key), "the earlier RAW arrival stays marked");
}

#[test]
fn arrivals_late_raw_preserves_the_other_raw_when_the_pair_changes() {
    let tree = Tree::new();
    tree.make("", &["pair.dng", "pair.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = first_finished_snapshot(&mut model);
    assert_eq!(before.order.photos.len(), 1);
    let old_pair = before.order.photos[0];

    tree.make("", &["pair.cr3"], false);
    assert_eq!(arrivals_check(&model, &tree.0), 0);
    model.window_returned();
    model.arrivals_barrier();
    assert_eq!(model.install_ready(16), 1);
    let after = shown(&mut model, |s| s.order.photos.len() == 2);
    let node = &after.folders[&old_pair.folder];
    let pair = node.record.shot(&node.path, old_pair.row as usize);
    assert_eq!(pair.jpg, Some(tree.0.join("pair.jpg")));
    assert_eq!(pair.raw, Some(tree.0.join("pair.cr3")));
    let split = after.order.photos.iter().copied().find(|&key| key != old_pair).unwrap();
    let shot = node.record.shot(&node.path, split.row as usize);
    assert_eq!(shot.raw, Some(tree.0.join("pair.dng")));
    assert!(shot.jpg.is_none());
    assert!(after.order.photos.iter().all(|&key| !model.new_marks.contains(&after, key)));
    assert_eq!(arrivals_check(&model, &tree.0), 0);
    model.window_returned();
    model.arrivals_barrier();
    assert_eq!(model.install_ready(16), 0);

    // The RAW that lost its JPEG is still known. Deletion alone does not request a walk.
    fs::remove_file(tree.0.join("pair.jpg")).unwrap();
    assert_eq!(arrivals_check(&model, &tree.0), 0);
    model.window_returned();
    model.arrivals_barrier();
    assert!(!model.take_in_needs_restart());
}

#[test]
fn arrivals_append_reuses_the_kept_picture_of_an_unchanged_row() {
    use crate::roll_thumbs::{kept, State};
    use falcon_gpu::roll::Tier;
    let tree = Tree::new();
    tree.make("", &["old.jpg", "pair.cr3"], false);
    let old_file = tree.0.join("old.jpg");
    let fixture = crate::fixture_paths::benchmark_jpeg();
    if crate::fixture_paths::require_available(crate::fixture_paths::local_file(fixture), "camera JPEG") {
        fs::copy(fixture, &old_file).expect("copy approved thumbnail fixture");
    } else {
        let file = fs::File::create(&old_file).unwrap();
        jpeg_encoder::Encoder::new(file, 90)
            .encode(&[120; 48], 4, 4, jpeg_encoder::ColorType::Rgb).unwrap();
    }
    write_times(&tree.0, &[("pair.cr3", 100)]);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    let before = first_finished_snapshot(&mut model);
    let old = before.order.photos[0];
    let pair = before.order.photos[1];
    let key = |s: &RollSnapshot, photo| kept::Key::new(s, photo, Tier::Medium, [4, 4],
        falcon_color::Gamut::Srgb, 0, &Default::default());
    let node = &before.folders[&old.folder];
    let photo = crate::shared_thumb::Sources::default()
        .get(&node.record.shot(&node.path, old.row as usize), 32)
        .expect("decode thumbnail from the generated test folder");
    let mut store = kept::Store::new(32 * 1024);
    store.insert(key(&before, old), State::Sharp, photo.display(falcon_color::Gamut::Srgb, 0), true, None, None);
    store.insert(key(&before, pair), State::Sharp, slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 4), true, None, None);
    let serial = store.shown(&key(&before, old)).unwrap().1.serial;
    tree.make("", &["added.jpg", "pair.jpg"], false);
    write_times(&tree.0, &[("pair.jpg", 100)]);
    model.window_returned();
    let after = shown(&mut model, |s| s.order.photos.len() == 3);
    assert_ne!(before.folders[&old.folder].record.listing_read, after.folders[&old.folder].record.listing_read);
    // Using listing_read for retained pixels misses this exact image.
    assert_eq!(store.best(&key(&after, old), [4, 4], false, true).map(|hit| hit.2.serial), Some(serial));
    assert!(key(&before, old).belongs_to(&after));
    // The new JPEG has the identical length and mtime as its RAW.
    assert_eq!(before.folders[&pair.folder].record.picture_stamp(pair.row as usize),
        after.folders[&pair.folder].record.picture_stamp(pair.row as usize));
    assert!(!key(&before, pair).belongs_to(&after));
    assert!(store.best(&key(&after, pair), [4, 4], false, true).is_none());
}

#[test]
fn arrivals_new_marks_accumulate_until_cleared() {
    let tree = Tree::new();
    tree.make("", &["old.jpg"], false);
    let mut model = tree.start(Arc::new(walk::DiskLister));
    shown(&mut model, |s| s.progress == Progress::Finished);
    for (i, name) in ["first.jpg", "second.jpg"].into_iter().enumerate() {
        let dir = tree.make("", &[name], false);
        assert_eq!(arrivals_check(&model, &dir.join(name)), 1);
        assert!(model.add_pending_photos());
        let shown = shown(&mut model, |s| s.order.photos.len() == i + 2);
        for &key in shown.order.photos.iter() {
            let name = shown.folders[&key.folder].record.name(key.row as usize);
            assert_eq!(model.new_marks.contains(&shown, key), name != "old");
        }
    }
    model.new_marks.clear();
    let shown = model.snapshot().unwrap().clone();
    assert!(shown
        .order
        .photos
        .iter()
        .all(|&key| !model.new_marks.contains(&shown, key)));
}

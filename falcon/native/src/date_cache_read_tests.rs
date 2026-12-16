//! Tests of `date_cache_read.rs`, mounted from it as `tests`: which cache a walk trusts, what each row means,
//! cloud and foreign caches, and the walk restoring dates before heads.
use super::*;
use crate::{library_record::FileFacts, roll_layout::CellSize, roll_model::{Cut, Progress, RollModel, TimelineLevel}};
use falcon_decode::{Shot, SrcKind, dir_class::Tags};
use std::{sync::{Mutex, atomic::{AtomicUsize, Ordering}}, time::{Instant, SystemTime, UNIX_EPOCH}};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("falcon-b4-cache-read-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&p).unwrap(); Self(p)
    }
    fn dir(&self, p: &str) -> PathBuf { let p = self.0.join(p); std::fs::create_dir_all(&p).unwrap(); p }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn stamp() -> SystemTime { UNIX_EPOCH + Duration::from_secs(1_700_000_000) }
fn drive() -> DriveScheduler { DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1) }
fn saved(path: &str, time: SystemTime, date: Option<i64>) -> ReadRow {
    ReadRow::from_read(Path::new(path), time, date, 147).unwrap()
}
fn cache(dir: &Path, tree: bool, rows: Vec<ReadRow>) {
    std::fs::write(dir.join(DATE_CACHE_NAME), date_cache_format::encode(&Cache {
        flags: if tree { date_cache_format::TREE } else { 0 }, rows }).unwrap()).unwrap();
}
fn record(dir: &Path, files: &[(&str, bool)]) -> FolderRecord<()> {
    let shots: Vec<_> = files.iter().enumerate().map(|(id, &(name, cloud))| Shot {
        id, name: name.trim_end_matches(".jpg").into(), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(dir.join(name)), kind: SrcKind::Jpeg, cloud_placeholder: cloud, sniffed: None,
    }).collect();
    FolderRecord::from_shots((), Tags::NONE, &shots, |path| Some(FileFacts {
        len: 1, modified: Some(stamp()), cloud: files.iter().any(|&(name, cloud)| cloud && path.ends_with(name)), hidden_system: false,
    }))
}
fn wait(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() { assert!(Instant::now() < deadline, "worker deadline"); std::thread::sleep(Duration::from_millis(2)); }
}

/// FALSIFIERS B4-read-ancestor: stop at the first non-tree; B4-read-deeper: select the
/// outermost tree; B4-read-local: let a local-only file serve its descendants.
#[test]
fn first_tree_above_and_every_walked_cache_obey_subtree_precedence() {
    let t = Temp::new(); let outer = t.dir("outer"); let above = t.dir("outer/tree");
    let between = t.dir("outer/tree/local"); let top = t.dir("outer/tree/local/top");
    let child = t.dir("outer/tree/local/top/child"); let leaf = t.dir("outer/tree/local/top/child/leaf");
    let branch = t.dir("outer/tree/local/top/child/branch");
    cache(&outer, true, vec![saved("tree/local/top/a.jpg", stamp(), Some(1))]);
    cache(&above, true, vec![saved("local/top/a.jpg", stamp(), Some(10)),
        saved("local/top/child/a.jpg", stamp(), Some(11)), saved("local/top/child/leaf/a.jpg", stamp(), Some(12)), saved("local/top/child/branch/a.jpg", stamp(), Some(13))]);
    cache(&between, false, vec![saved("top/a.jpg", stamp(), Some(2))]);
    cache(&top, false, vec![saved("a.jpg", stamp(), Some(20))]);
    cache(&child, true, vec![saved("a.jpg", stamp(), Some(30)), saved("leaf/a.jpg", stamp(), Some(31)), saved("branch/a.jpg", stamp(), Some(32))]);
    cache(&leaf, false, vec![saved("a.jpg", stamp(), Some(40)), saved("below/a.jpg", stamp(), Some(999))]);
    let below = t.dir("outer/tree/local/top/child/leaf/below");
    let probes = Arc::new(Mutex::new(Vec::new())); let seen = probes.clone();
    let mut r = Reader::with(drive(), move |p| { seen.lock().unwrap().push(p.clone()); load(p) });
    r.ancestors(&top, &|| false);
    assert_eq!(r.above.as_ref().unwrap().dir, above);
    assert_eq!(*probes.lock().unwrap(), vec![between.clone(), above.clone()], "stop at first tree, one probe per level");
    for (dir, expected) in [(&top, Some(20)), (&child, Some(30)), (&leaf, Some(40)), (&branch, Some(32)), (&below, None)] {
        let mut rows = record(dir, &[("a.jpg", false)]); r.folder(dir, &mut rows, &|| false);
        assert_eq!(rows.date(0), expected.map_or(DateSlot::Unread, DateSlot::Known));
    }
    let mut again = record(&leaf, &[("a.jpg", false)]); r.folder(&leaf, &mut again, &|| false);
    assert_eq!(probes.lock().unwrap().len(), 7, "every walked level once, repeat uses memory");
}

/// FALSIFIERS B4-read-exact: trust changed timestamps; B4-read-new: omit read_early for
/// missing rows; B4-read-shape: discard saved shape; B4-read-cloud-key: cloud overrides Known.
#[test]
fn exact_stale_new_and_cloud_rows_keep_their_distinct_meanings() {
    let t = Temp::new(); let child = t.dir("child");
    cache(&t.0, true, vec![saved("child/dated.jpg", stamp(), Some(40)), saved("child/absent.jpg", stamp(), None),
        saved("child/stale.jpg", stamp() - Duration::from_secs(1), Some(20)),
        saved("child/cloud.jpg", stamp(), Some(10)), saved("child/stale-cloud.jpg", stamp() - Duration::from_secs(1), Some(5)),
        saved("child/stale-absent.jpg", stamp() - Duration::from_secs(1), None)]);
    let mut r = Reader::new(drive()); r.ancestors(&child, &|| false);
    let mut rows = record(&child, &[("dated.jpg", false), ("absent.jpg", false), ("stale.jpg", false),
        ("new.jpg", false), ("cloud.jpg", true), ("stale-cloud.jpg", true), ("stale-absent.jpg", false)]);
    r.folder(&child, &mut rows, &|| false);
    assert_eq!(rows.date(0), DateSlot::Known(40)); assert_eq!(rows.aspect(0), 147);
    assert_eq!(rows.date(1), DateSlot::KnownAbsent);
    assert_eq!(rows.date(2), DateSlot::Unread); assert_eq!(rows.estimate(2), Some(20)); assert!(rows.unsure(2));
    assert_eq!(rows.estimate(3), None); assert!(rows.unsure(3), "new photo is read at once");
    assert_eq!(rows.date(4), DateSlot::Known(10)); assert_eq!(rows.date_key(4, 900), 10, "known cloud photo uses its capture date");
    assert!(rows.estimate(5).is_none()); assert!(!rows.unsure(5)); assert_eq!(rows.date_key(5, 900), 900);
    assert!(rows.unsure(6)); assert!(rows.estimate(6).is_none());
    let fresh = t.dir("fresh"); let mut no_rows = record(&fresh, &[("new.jpg", false)]);
    r.folder(&fresh, &mut no_rows, &|| false); assert!(!no_rows.unsure(0), "unremembered folder gets ordinary placement");
}

/// FALSIFIER B4-read-cloud-door: omit the shared-classifier guard in load_with. The reader
/// panics for a cloud/foreign file, including the paths used above and inside the opened tree.
#[test]
fn cloud_and_foreign_caches_above_and_inside_never_reach_the_body_reader() {
    let t = Temp::new(); let root = t.dir("root"); let inside = t.dir("root/inside");
    for dir in [&t.0, &inside] { cache(dir, true, vec![saved("a.jpg", stamp(), Some(1))]); }
    let bodies = Arc::new(AtomicUsize::new(0)); let seen = bodies.clone();
    let guarded = Arc::new(Mutex::new(Vec::new())); let paths = guarded.clone();
    let outer = t.0.clone(); let cloud_inside = inside.clone();
    let mut r = Reader::with(drive(), move |dir| {
        let cloud = dir == &outer || dir == &cloud_inside;
        if cloud { paths.lock().unwrap().push(dir.clone()); }
        load_with(dir, |_| cloud, |_| { seen.fetch_add(1, Ordering::SeqCst); panic!("cloud cache body opened") })
    });
    // Stop the test's climb at its owned top: it never probes an unrelated real folder.
    r.ancestors(&root, &|| guarded.lock().unwrap().contains(&t.0));
    r.folder(&inside, &mut record(&inside, &[("a.jpg", false)]), &|| false);
    assert_eq!(guarded.lock().unwrap().len(), 2); assert_eq!(bodies.load(Ordering::SeqCst), 0);
    std::fs::write(root.join(DATE_CACHE_NAME), b"a person's unrelated file with this name").unwrap();
    assert!(load_with(&root, |_| false, |_| panic!("foreign cache body opened")).is_none());
    assert_eq!(std::fs::read(root.join(DATE_CACHE_NAME)).unwrap(), b"a person's unrelated file with this name");
}

fn photo(dir: &Path, name: &str) -> SystemTime {
    let p = dir.join(name); std::fs::write(&p, b"generated listing fixture").unwrap();
    std::fs::metadata(p).unwrap().modified().unwrap()
}
fn model(root: &Path) -> RollModel {
    let mut m = RollModel::start_cached(Arc::new(falcon_decode::walk::DiskLister), root.to_path_buf(),
        crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    wait(|| { m.install_ready(4); m.snapshot().is_some_and(|s| s.progress == Progress::Finished) }); m
}

/// FALSIFIER B4-read-install: bypass cache.folder in the real walk. Exact remembered rows
/// must already be read when first published, with no head request and no file rewrite.
#[test]
fn actual_walk_restores_all_dates_before_heads_and_leaves_cache_bytes_unchanged() {
    let t = Temp::new(); let child = t.dir("opened"); let nested = t.dir("opened/nested");
    let a = photo(&child, "a.jpg"); let b = photo(&nested, "b.jpg");
    cache(&t.0, true, vec![saved("opened/a.jpg", a, Some(20)), saved("opened/nested/b.jpg", b, None)]);
    let before = std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap();
    let mut m = model(&child);
    assert_eq!(m.snapshot().unwrap().folders.values().map(|n| (0..n.record.len()).filter(|&i| matches!(n.record.date(i), DateSlot::Known(_) | DateSlot::KnownAbsent)).count()).sum::<usize>(), 2);
    let mut s = crate::roll_thumbs::ThumbService::with(m.drive.as_ref().unwrap().scheduler(), falcon_color::Gamut::Srgb, 0,
        Arc::new(|_, _| panic!("remembered photo reread")), Arc::new(|_| false), Arc::new(|_, _| Ok(())),
        Arc::new(|_| crate::review_peek::ReviewPeek::Absent));
    s.queue_dates(m.snapshot().unwrap(), 256);
    let slots = falcon_gpu::roll_pages::SlotAllocator::new(0);
    assert!(s.drain(&slots, |_| {}).dates.is_empty());
    m.cut(Cut::Timeline(TimelineLevel::Days));
    let mut placed = 0;
    wait(|| {
        let u = s.drain(&slots, |_| {}); assert!(u.dates.is_empty()); placed += u.placements.len(); m.placements(u.placements);
        let snap = m.snapshot().unwrap(); s.queue_dates(snap, 256);
        placed == 2 && snap.cut == Cut::Timeline(TimelineLevel::Days) && snap.date_progress.complete && snap.date_progress.read == 2
    });
    assert_eq!(std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap(), before);
    assert!(!child.join(DATE_CACHE_NAME).exists()); assert!(!nested.join(DATE_CACHE_NAME).exists());
    s.cancel(); m.cancel();
}

/// FALSIFIER B4-read-early: bypass queue_remembered_changes. The old and new photos must
/// complete before the placement samples from the fresh folder, through Date on the SAME drive.
#[test]
fn new_and_resaved_photos_precede_samples_on_the_shared_drive() {
    use falcon_decode::head::{HeadFacts, DateState};
    let t = Temp::new(); let opened = t.dir("opened"); let remembered = t.dir("opened/remembered");
    let known = photo(&remembered, "known.jpg"); let old = photo(&remembered, "old.jpg"); photo(&remembered, "new.jpg");
    for i in 0..32 { photo(&opened, &format!("p{i:03}.jpg")); }
    cache(&t.0, true, vec![saved("opened/remembered/known.jpg", known, Some(10)),
        saved("opened/remembered/old.jpg", old - Duration::from_secs(1), Some(20))]);
    let mut m = model(&opened); m.cut(Cut::Timeline(TimelineLevel::Days));
    wait(|| m.snapshot().unwrap().cut == Cut::Timeline(TimelineLevel::Days));
    let opens = Arc::new(Mutex::new(Vec::new())); let seen = opens.clone();
    let mut s = crate::roll_thumbs::ThumbService::with(m.drive.as_ref().unwrap().scheduler(), falcon_color::Gamut::Srgb, 0,
        Arc::new(move |path, _| {
            #[cfg(windows)] unsafe {
                use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
                if seen.lock().unwrap().len() < 2 { assert_eq!(GetThreadPriority(GetCurrentThread()), 0); }
            }
            seen.lock().unwrap().push(path.file_name().unwrap().to_string_lossy().into_owned());
            HeadFacts { date: DateState::KnownAbsent, ..HeadFacts::default() }
        }), Arc::new(|_| false), Arc::new(|_, _| Ok(())), Arc::new(|_| crate::review_peek::ReviewPeek::Absent));
    let slots = falcon_gpu::roll_pages::SlotAllocator::new(0); let mut placements = 0;
    wait(|| {
        let u = s.drain(&slots, |_| {}); m.dates(u.dates); placements += u.placements.len(); m.placements(u.placements);
        s.queue_dates(m.snapshot().unwrap(), 256); placements > 0
    });
    let paths = opens.lock().unwrap();
    assert!(paths.len() >= 2); assert!(paths[..2].contains(&"old.jpg".to_string()) && paths[..2].contains(&"new.jpg".to_string()), "first reads: {paths:?}");
    assert!(!paths.contains(&"known.jpg".to_string()));
    s.cancel(); m.cancel();
}

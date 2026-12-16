//! Tests of `date_cache_write.rs`, mounted from it as `tests`: the Library's cache writes, where rows go,
//! interrupted walks and consolidation.
use super::*;
use crate::support::{DATE_CACHE_NAME, write_date_cache, write_date_cache_with, write_atomic};
use std::{sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}, time::UNIX_EPOCH};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("falcon-b4-cache-write-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap(); Self(dir)
    }
    fn dir(&self, name: &str) -> PathBuf { let p = self.0.join(name); std::fs::create_dir_all(&p).unwrap(); p }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn time() -> SystemTime { UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000) }
fn row(path: &str, date: Option<i64>) -> ReadRow { ReadRow::from_read(Path::new(path), time(), date, 147).unwrap() }
fn saved(dir: &Path, flags: u32, paths: &[(&str, Option<i64>)]) {
    let cache = Cache { flags, rows: paths.iter().map(|(p, d)| row(p, *d)).collect() };
    assert!(format::write(dir, &cache));
}
fn bytes(dir: &Path) -> Vec<u8> { std::fs::read(dir.join(DATE_CACHE_NAME)).unwrap() }
fn read(dir: &Path) -> Cache { date_cache_read::load(dir).unwrap() }
fn folder(dir: &Path, parent: Option<usize>, photos: u64, names: &[&str]) -> Folder {
    Folder { dir: dir.into(), count: FolderCount { parent, photos }, listed: Some(names.iter().map(|p| dir.join(p)).collect()) }
}
fn fresh(dir: &Path, name: &str, date: Option<i64>) -> NewRead { NewRead { path: dir.join(name), modified: time(), date, shape: 147 } }
fn request(folders: Vec<Folder>, reads: Vec<NewRead>) -> Request {
    Request { folders, reads, files: vec![], above: None, limits: Limits::default(), complete_subtrees: vec![], gone: vec![] }
}
fn count(dirs: &[&Path]) -> usize { dirs.iter().filter(|d| d.join(DATE_CACHE_NAME).is_file()).count() }

#[test]
fn reads_share_their_folder_route_and_rows_keeping_their_home_keep_their_keys() {
    let t = Temp::new();
    let names: Vec<_> = (0..8).map(|i| i.to_string()).collect();
    let leaves: Vec<_> = names.iter().map(String::as_str).collect();
    let mut existing: Vec<_> = leaves.iter().map(|name| row(name, Some(1))).collect();
    existing.sort_by_key(|r| r.key);
    let home = Cache { flags: format::TREE, rows: existing };
    let current = HashMap::from([(t.0.clone(), home.clone())]);
    let reads = leaves[..4].iter().map(|name| fresh(&t.0, name, Some(2))).collect();
    let req = request(vec![folder(&t.0, None, 13_000, &leaves)], reads);
    let mut expected = home;
    for name in &leaves[..4] {
        let changed = row(name, Some(2));
        let slot = expected.rows.binary_search_by_key(&changed.key, |r| r.key).unwrap();
        expected.rows[slot] = changed;
    }

    REBASED_ROWS.with(|n| n.set(0));
    NEW_READ_FOLDERS.with(|n| n.set(0));
    let output = prepare(&req, &current).unwrap();
    assert_eq!(REBASED_ROWS.with(|n| n.get()), 0);
    assert_eq!(NEW_READ_FOLDERS.with(|n| n.get()), 1);
    assert_eq!(output.writes.len(), 1);
    assert_eq!(output.writes[0].dir, t.0);
    assert_eq!(output.writes[0].cache, expected);
    assert_eq!(output.reads[&t.0], vec![0, 1, 2, 3]);
    assert!(output.remove.is_empty());
}

/// FALSIFIERS B4-write-count: create at MAKE; B4-write-home: use a file per folder.
/// Population counts are injected; only a few generated numeric rows are written on disk.
#[test]
fn actual_files_follow_the_single_population_rule() {
    for total in [12_800, 12_801] {
        let t = Temp::new(); let child = t.dir("child");
        let req = request(vec![folder(&t.0, None, 6_400, &["a.jpg"]), folder(&child, Some(0), total - 6_400, &["b.jpg"])],
            vec![fresh(&t.0, "a.jpg", Some(1)), fresh(&child, "b.jpg", None)]);
        assert!(commit(req).success);
        assert_eq!(count(&[&t.0, &child]), usize::from(total > 12_800), "threshold file count");
        if total > 12_800 { assert!(read(&t.0).date_of(Path::new("child/b.jpg"), time()).unwrap().is_none()); }
    }
    for outside in [3_000, 13_000] {
        let t = Temp::new(); let mut dirs = vec![t.0.clone()]; let mut folders = vec![folder(&t.0, None, outside, &["a.jpg"])];
        let mut reads = vec![fresh(&t.0, "a.jpg", Some(1))];
        for year in 0..5 {
            let dir = t.dir(&format!("year{year}")); let yi = folders.len(); dirs.push(dir.clone());
            folders.push(folder(&dir, Some(0), 0, &[]));
            for event in 0..10 {
                let e = t.dir(&format!("year{year}/event{event}")); dirs.push(e.clone());
                folders.push(folder(&e, Some(yi), 4_500, &["a.jpg"])); reads.push(fresh(&e, "a.jpg", Some(10)));
            }
        }
        assert!(commit(request(folders, reads)).success);
        assert_eq!(count(&dirs.iter().map(PathBuf::as_path).collect::<Vec<_>>()), if outside == 3_000 { 5 } else { 6 }, "five years and outside");
    }
    for event_count in [15_000, 30_000] {
        let t = Temp::new(); let event = t.dir("event");
        assert!(commit(request(vec![folder(&t.0, None, 45_000-event_count, &["a.jpg"]), folder(&event, Some(0), event_count, &["b.jpg"])],
            vec![fresh(&t.0, "a.jpg", Some(1)), fresh(&event, "b.jpg", Some(2))])).success);
        assert_eq!(count(&[&t.0, &event]), if event_count == 30_000 { 2 } else { 1 }, "long burst");
    }
}

/// FALSIFIERS B4-write-rebase: copy source keys unchanged; B4-write-prune: retain missing
/// photos of fully listed folders; B4-write-opaque: discard unwalked destination rows.
#[test]
fn above_preserves_opaque_rows_and_merges_small_inner_tree_with_rebased_keys() {
    let t = Temp::new(); let child = t.dir("child");
    saved(&t.0, format::TREE | 8, &[("elsewhere/old.jpg", Some(8)), ("child/gone.jpg", Some(9))]);
    saved(&child, format::TREE, &[("a.jpg", Some(1)), ("gone.jpg", Some(2))]);
    let mut req = request(vec![folder(&child, None, 20_000, &["a.jpg", "new.jpg"])], vec![fresh(&child, "new.jpg", None)]);
    req.above = Some(t.0.clone()); req.files.push(child.clone());
    let result = commit(req);
    assert!(result.success); assert_eq!(result.removals_queued, vec![child.clone()]);
    assert_eq!(count(&[&t.0, &child]), 1);
    let got = read(&t.0); assert_eq!(got.flags, format::TREE | 8); assert_eq!(got.rows.len(), 3);
    assert_eq!(got.row(row("elsewhere/old.jpg", Some(8)).key), Some(&row("elsewhere/old.jpg", Some(8))));
    assert_eq!(got.date_of(Path::new("child/a.jpg"), time()), Some(Some(1)), "rebased date");
    assert_eq!(got.date_of(Path::new("child/new.jpg"), time()), Some(None));
    assert_eq!(got.date_of(Path::new("child/gone.jpg"), time()), None, "deleted walked photo");
    assert!(got.rows.iter().all(|r| r.shape == 147));

    // Opening 30,000 inside a remembered tree splits out its own file, and the upper file
    // keeps only its unwalked outside rows after the new lower destination succeeds.
    let t = Temp::new(); let child = t.dir("child");
    saved(&t.0, format::TREE, &[("child/a.jpg", Some(1)), ("outside/old.jpg", Some(9))]);
    let mut req = request(vec![folder(&child, None, 30_000, &["a.jpg", "new.jpg"])], vec![fresh(&child, "new.jpg", Some(2))]);
    req.above = Some(t.0.clone());
    assert!(commit(req).success); assert_eq!(count(&[&t.0, &child]), 2);
    assert_eq!(read(&child).rows.len(), 2); assert_eq!(read(&t.0).rows, vec![row("outside/old.jpg", Some(9))]);
}

/// FALSIFIERS B4-write-retain: ignore opaque-folder coverage; B4-write-retained-new: send
/// reads above a retained home; B4-write-retained-count: count that subtree above it.
/// The interrupted walk leaves exactly the same one file; completion consolidates to one at top.
#[test]
fn interrupted_walk_retains_whole_file_and_new_reads_until_covering_walk() {
    let t = Temp::new(); let child = t.dir("child"); let unseen = t.dir("child/unseen");
    saved(&child, format::TREE | 8, &[("a.jpg", Some(1)), ("unseen/old.jpg", Some(2))]);
    let original = read(&child).row(row("unseen/old.jpg", Some(2)).key).copied().unwrap();
    let make = || {
        let mut r = request(vec![folder(&t.0, None, 3_000, &["top.jpg"]), folder(&child, Some(0), 20_000, &["a.jpg", "new.jpg"])],
            vec![fresh(&t.0, "top.jpg", Some(4)), fresh(&child, "new.jpg", Some(3))]);
        r.files.push(child.clone()); r
    };
    let first = commit(make());
    assert!(first.success); assert_eq!(first.retained, vec![child.clone()]); assert!(first.removals_queued.is_empty());
    assert_eq!(count(&[&t.0, &child, &unseen]), 1, "retention creates no extra file");
    let kept = read(&child); assert_eq!(kept.flags, format::TREE | 8); assert_eq!(kept.rows.len(), 3);
    assert_eq!(kept.row(original.key), Some(&original));
    assert_eq!(kept.date_of(Path::new("new.jpg"), time()), Some(Some(3)), "new read remains in retained home");
    let mut second = make(); second.folders.push(folder(&unseen, Some(1), 0, &["old.jpg"]));
    second.complete_subtrees.push(t.0.clone());
    let result = commit(second); assert!(result.success); assert!(result.retained.is_empty());
    assert_eq!(count(&[&t.0, &child, &unseen]), 1, "completed planned count");
    assert!(!child.join(DATE_CACHE_NAME).exists());
    assert_eq!(read(&t.0).date_of(Path::new("child/unseen/old.jpg"), time()), Some(Some(2)));

    // With a remembered tree above, counting the retained subtree toward KEEP would wrongly
    // make a third file at the opened top. This distinguishes count exclusion from row routing.
    let t = Temp::new(); let top = t.dir("top"); let child = t.dir("top/child");
    saved(&t.0, format::TREE, &[("elsewhere/old.jpg", Some(8))]);
    saved(&child, format::TREE, &[("unseen/old.jpg", Some(1))]);
    let mut req = request(vec![folder(&top, None, 15_000, &["new.jpg"]), folder(&child, Some(0), 20_000, &["new.jpg"])],
        vec![fresh(&top, "new.jpg", Some(2)), fresh(&child, "new.jpg", Some(3))]);
    req.above = Some(t.0.clone()); req.files.push(child.clone());
    assert!(commit(req).success);
    assert_eq!(count(&[&t.0, &top, &child]), 2, "retention creates no extra file above an existing home");
    assert!(!top.join(DATE_CACHE_NAME).exists());
    assert_eq!(read(&t.0).date_of(Path::new("top/new.jpg"), time()), Some(Some(2)));

    // Complete coverage changes ownership even when ALL dates came from caches. The parent
    // already exists, so this catches a new-read-only guard that would delay consolidation.
    let t = Temp::new(); let child = t.dir("child"); let unseen = t.dir("child/unseen");
    saved(&t.0, format::TREE, &[("top.jpg", Some(1))]);
    saved(&child, format::TREE, &[("unseen/old.jpg", Some(2))]);
    let make = || {
        let mut req = request(vec![folder(&t.0, None, 15_000, &["top.jpg"]), folder(&child, Some(0), 20_000, &["new.jpg"])], vec![]);
        req.files = vec![t.0.clone(), child.clone()]; req
    };
    let parent_before = bytes(&t.0);
    let mut partial = make(); partial.reads.push(fresh(&child, "new.jpg", Some(3)));
    assert!(commit(partial).success); assert_eq!(count(&[&t.0, &child]), 2);
    assert_eq!(bytes(&t.0), parent_before, "retained child's new read does not rewrite parent");
    let mut complete = make(); complete.folders.push(folder(&unseen, Some(1), 0, &["old.jpg"]));
    complete.complete_subtrees.push(t.0.clone());
    assert!(complete.reads.is_empty());
    let result = commit(complete);
    assert!(result.success, "first complete walk consolidates into existing parent without new reads");
    assert_eq!(result.written, vec![t.0.clone()]); assert_eq!(count(&[&t.0, &child]), 1);
    assert_eq!(read(&t.0).rows.len(), 3);
    assert_eq!(read(&t.0).date_of(Path::new("child/unseen/old.jpg"), time()), Some(Some(2)));
    let mut unchanged = make(); unchanged.files = vec![t.0.clone()];
    unchanged.folders.push(folder(&unseen, Some(1), 0, &["old.jpg"])); unchanged.complete_subtrees.push(t.0.clone());
    assert!(commit_with(unchanged, date_cache_read::load, |_, _| panic!("unchanged visit rewritten"), |_| panic!("unchanged visit removed")).success);
}

/// FALSIFIER B4-write-gone: do not count a proved-gone folder as covered. A missing listing
/// alone is already exercised above; explicit proof and complete subtree proof both prune.
#[test]
fn proved_gone_folders_allow_consolidation_without_inventing_paths() {
    for entire in [false, true] {
        let t = Temp::new(); let child = t.dir("child");
        saved(&child, format::TREE, &[("gone/old.jpg", Some(1))]);
        let mut req = request(vec![folder(&t.0, None, 3_000, &["a.jpg"]), folder(&child, Some(0), 20_000, &[])], vec![fresh(&t.0, "a.jpg", Some(2))]);
        req.files.push(child.clone());
        if entire { req.complete_subtrees.push(t.0.clone()); } else { req.gone.push(child.join("gone")); }
        assert!(commit(req).success); assert_eq!(count(&[&t.0, &child]), 1);
        assert!(t.0.join(DATE_CACHE_NAME).exists(), "proved-gone coverage permits consolidation at top");
        assert_eq!(read(&t.0).rows.len(), 1); assert!(!child.join(DATE_CACHE_NAME).exists());

        // No surviving source row moves in this case. The eligible merge source itself
        // authorizes consolidation into an existing parent, even with no new photo read.
        let t = Temp::new(); let child = t.dir("child");
        saved(&t.0, format::TREE, &[("a.jpg", Some(2))]);
        saved(&child, format::TREE, &[("gone/old.jpg", Some(1))]);
        let mut req = request(vec![folder(&t.0, None, 3_000, &["a.jpg"]), folder(&child, Some(0), 20_000, &[])], vec![]);
        req.files = vec![t.0.clone(), child.clone()];
        if entire { req.complete_subtrees.push(t.0.clone()); } else { req.gone.push(child.join("gone")); }
        let result = commit(req); assert!(result.success);
        assert_eq!(result.written, vec![t.0.clone()], "all-gone source still receives destination commit acknowledgment");
        assert_eq!(count(&[&t.0, &child]), 1, "all-gone source consolidates without new reads");
        assert_eq!(read(&t.0).rows, vec![row("a.jpg", Some(2))]);
    }
}

/// FALSIFIERS B4-write-keeper: merge the 30k keeper; B4-write-local: merge an unflagged file.
#[test]
fn keeper_and_unflagged_inner_file_stay_and_moved_rows_leave_parent() {
    let t = Temp::new(); let keeper = t.dir("keeper"); let local = t.dir("local");
    saved(&t.0, format::TREE, &[("keeper/a.jpg", Some(1)), ("top.jpg", Some(2))]);
    saved(&local, 0, &[("own.jpg", Some(3))]); let local_before = bytes(&local);
    let mut req = request(vec![folder(&t.0, None, 15_000, &["top.jpg"]), folder(&keeper, Some(0), 30_000, &["a.jpg"]), folder(&local, Some(0), 100, &["own.jpg"])],
        vec![fresh(&keeper, "a.jpg", Some(4)), fresh(&t.0, "top.jpg", Some(2))]);
    req.files = vec![t.0.clone(), local.clone()];
    assert!(commit(req).success); assert_eq!(count(&[&t.0, &keeper, &local]), 3);
    assert_eq!(read(&keeper).date_of(Path::new("a.jpg"), time()), Some(Some(4)));
    assert!(read(&t.0).date_of(Path::new("keeper/a.jpg"), time()).is_none(), "moved row leaves parent");
    assert_eq!(bytes(&local), local_before, "unflagged stays byte-identical");
    let keeper_before = bytes(&keeper);
    let mut again = request(vec![folder(&t.0, None, 15_000, &["top.jpg"]), folder(&keeper, Some(0), 30_000, &["a.jpg"])], vec![fresh(&t.0, "top.jpg", Some(7))]);
    again.files = vec![t.0.clone(), keeper.clone()]; assert!(commit(again).success);
    assert_eq!(bytes(&keeper), keeper_before, "30k inner tree stays");
}

/// FALSIFIERS B4-write-ack: remove after a failed write; B4-write-foreign: bypass classifier;
/// B4-write-cloud: bypass cloud test. (That the writer deletes only through the removal queue is the rule
/// `the_date_cache_writer_removes_only_through_the_removal_queue` in `source_rules_tests.rs`.)
#[test]
fn failed_foreign_cloud_and_unsafe_destinations_never_remove_source_or_touch_other_files() {
    for mode in ["failed", "foreign", "cloud", "unsafe", "success"] {
        let t = Temp::new(); let child = t.dir("child");
        saved(&child, format::TREE, &[("a.jpg", Some(1))]); let original = bytes(&child);
        for name in ["photo.jpg", "falcon.jpg", "falcon.cache.bak", "falcon.json"] { std::fs::write(child.join(name), b"untouched").unwrap(); }
        if mode == "foreign" { std::fs::write(t.0.join(DATE_CACHE_NAME), b"someone else's file").unwrap(); }
        if mode == "cloud" { saved(&t.0, format::TREE, &[("old.jpg", Some(2))]); }
        let root = if mode == "unsafe" { t.0.join("missing") } else { t.0.clone() };
        let mut req = request(vec![folder(&root, None, 3_000, &["new.jpg"]), folder(&child, Some(0), 20_000, &["a.jpg"])], vec![fresh(&root, "new.jpg", Some(3))]);
        // An unsafe destination is tested by the same guard with a missing directory; the
        // transaction still has valid topology, so the write guard is what refuses it.
        if mode == "unsafe" { req.folders[0].dir = t.0.clone(); req.folders[0].listed = Some(vec![t.0.join("new.jpg")]); req.reads[0].path = t.0.join("new.jpg"); }
        req.files.push(child.clone());
        let called = Arc::new(Mutex::new(false)); let wrote = called.clone();
        let cloud_io = AtomicUsize::new(0);
        let result = commit_with(req, date_cache_read::load, |dir, data| {
            let result = match mode {
                "failed" => write_date_cache_with(dir, data, |_| false, |_, _| Err(std::io::Error::other("injected write failure"))),
                "cloud" => write_date_cache_with(dir, data, |_| true, |_, _| { cloud_io.fetch_add(1, Ordering::Relaxed); panic!("cloud writer reached"); }),
                "unsafe" => write_date_cache(&root, data),
                _ => write_date_cache(dir, data),
            };
            *wrote.lock().unwrap() = result; result
        }, |dirs| { assert!(*called.lock().unwrap(), "actual write success must precede removal"); crate::support::send_date_cache_removals(dirs); });
        assert_eq!(result.success, mode == "success", "{mode}");
        assert_eq!(cloud_io.load(Ordering::Relaxed), 0, "cloud writer must never be reached, even if its panic is caught");
        if mode != "success" { assert_eq!(bytes(&child), original, "failed transaction keeps source"); }
        if mode == "foreign" { assert_eq!(bytes(&t.0), b"someone else's file"); }
        for name in ["photo.jpg", "falcon.jpg", "falcon.cache.bak", "falcon.json"] { assert_eq!(std::fs::read(child.join(name)).unwrap(), b"untouched"); }
    }
}

/// FALSIFIERS B4-write-new-only: rewrite when no new read exists; B4-write-fifo: run queued
/// writes before the preceding merge's removals. The queue reloads the latest
/// current file and preserves a row another writer added after the walk's inventory was captured.
#[test]
fn unchanged_tree_and_settings_do_nothing_and_fifo_ack_means_written() {
    let t = Temp::new(); saved(&t.0, format::TREE, &[("a.jpg", Some(1)), ("unwalked/other.jpg", Some(8))]);
    let make = || { let mut r = request(vec![folder(&t.0, None, 20_000, &["a.jpg"])], vec![]); r.files.push(t.0.clone()); r };
    let mut unchanged = make(); unchanged.limits = Limits::new(10, 50_000);
    let result = commit_with(unchanged, date_cache_read::load, |_, _| panic!("unchanged file rewritten"), |_| panic!("settings removed file"));
    assert!(result.success); assert!(result.written.is_empty());
    let mut req = make(); req.reads.push(fresh(&t.0, "a.jpg", Some(2)));
    let (tx, rx) = mpsc::channel(); let (ack, done) = mpsc::channel();
    tx.send(WriteMsg::LibraryDateCache { request: req, ack }).unwrap();
    assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)), "enqueued is not acknowledged");
    saved(&t.0, format::TREE | 16, &[("a.jpg", Some(1)), ("unwalked/other.jpg", Some(8)), ("late/added.jpg", Some(9))]);
    drop(tx);
    crate::support::writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("cache failures never surface"), |d| d.into(), |_, _, _| {});
    let result = done.recv().unwrap(); assert!(result.success); assert_eq!(result.written, vec![t.0.clone()]);
    let current = read(&t.0); assert_eq!(current.flags, format::TREE | 16); assert_eq!(current.rows.len(), 3);
    assert_eq!(current.date_of(Path::new("late/added.jpg"), time()), Some(Some(9)), "latest untouched row retained");
    assert_eq!(current.date_of(Path::new("a.jpg"), time()), Some(Some(2)));

    let t = Temp::new(); let child = t.dir("child"); saved(&child, format::TREE, &[("a.jpg", Some(1))]);
    let mut req = request(vec![folder(&t.0, None, 3_000, &["top.jpg"]), folder(&child, Some(0), 20_000, &["a.jpg"])], vec![fresh(&t.0, "top.jpg", Some(2))]);
    req.files.push(child.clone());
    let (tx, rx) = mpsc::channel(); let (ack, done) = mpsc::channel();
    tx.send(WriteMsg::LibraryDateCache { request: req, ack }).unwrap();
    // A later request must not land between this merge's commit and its source removal.
    let late = Cache { flags: format::TREE, rows: vec![row("later.jpg", Some(9))] };
    tx.send(WriteMsg::DateCacheWrite { dir: child.clone(), data: format::encode(&late).unwrap() }).unwrap(); drop(tx);
    crate::support::writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("never surfaces"), |d| d.into(), |_, _, _| {});
    assert!(done.recv().unwrap().success);
    assert_eq!(read(&child), late, "later write survives the earlier merge's removal");
}

/// FALSIFIER B4-write-read-provenance: persist a row absent from the completed listing.
#[test]
fn invalid_read_provenance_or_over_capacity_keeps_sources_unchanged() {
    let t = Temp::new(); saved(&t.0, format::TREE, &[("a.jpg", Some(1))]); let original = bytes(&t.0);
    for count in [20_000, 1_000_001] {
        let mut req = request(vec![folder(&t.0, None, count, &["a.jpg"])], vec![fresh(&t.0, if count == 20_000 { "not-listed.jpg" } else { "a.jpg" }, Some(2))]);
        req.files.push(t.0.clone());
        assert!(!commit_with(req, date_cache_read::load, |_, _| panic!("invalid transaction wrote"), |_| panic!("invalid transaction removed")).success);
        assert_eq!(bytes(&t.0), original);
    }
    let mut req = request(vec![folder(&t.0, None, 20_000, &["a.jpg"])], vec![fresh(&t.0, "a.jpg", Some(2))]);
    req.files.push(t.0.clone()); req.complete_subtrees.push(t.0.parent().unwrap().to_path_buf());
    assert!(!commit_with(req, date_cache_read::load, |_, _| panic!("out-of-scope coverage wrote"), |_| panic!("out-of-scope coverage removed")).success);
    assert_eq!(bytes(&t.0), original);
}

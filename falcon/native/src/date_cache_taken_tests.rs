//! Tests of `date_cache_taken.rs`, mounted from it as `tests`: a real Date taken pass and the Library's
//! writes merging on the one writer FIFO, removal, and the pending-removal refusal.
use super::*;
use crate::support::{self as support, date_cache_write as library, date_cache_placement::{FolderCount, Limits}, DATE_CACHE_NAME};
use std::{path::PathBuf, sync::{Arc, Mutex, mpsc, atomic::{AtomicUsize, Ordering}}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("falcon-b4-taken-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&p).unwrap(); Self(p)
    }
    fn photo(&self, name: &str) {
        let file = std::fs::File::create(self.0.join(name)).unwrap(); file.set_modified(time()).unwrap();
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn time() -> SystemTime { UNIX_EPOCH + Duration::from_secs(1_700_000_000) }
fn row(name: &str, date: Option<i64>, shape: u8) -> format::ReadRow {
    format::ReadRow::from_read(Path::new(name), time(), date, shape).unwrap()
}
fn save(dir: &Path, cache: &format::Cache) { assert!(format::write(dir, cache)); }
fn bytes(dir: &Path) -> Vec<u8> { std::fs::read(dir.join(DATE_CACHE_NAME)).unwrap() }
fn cache(dir: &Path) -> format::Cache { format::decode(&bytes(dir)).unwrap() }
fn taken(dir: &Path, name: &str, date: Option<i64>) -> TakenRow {
    TakenRow { path: dir.join(name), modified: Some(time()), date }
}
fn writer(rx: mpsc::Receiver<WriteMsg>) {
    support::writer_loop(rx, support::write_atomic, |_, _| Ok(()), |_, _, _| panic!("cache failure surfaced"), |d| d.into(), |_, _, _| {});
}
fn pass(dir: &Path) -> (Vec<String>, Vec<TakenRow>) {
    let scan = falcon_decode::scan_folder_with_metadata(dir).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new())); let reads = seen.clone();
    let read = Arc::new(move |s: &falcon_decode::Shot, stamp| {
        reads.lock().unwrap().push(s.name.clone());
        Some(TakenRow { path: support::primary_file(s).unwrap().clone(), modified: stamp, date: Some(33) })
    });
    let input = support::PassInput { dir: dir.into(), shots: Arc::new(scan.shots), stamps: support::listing_stamps_of(&scan.metadata), order_desc: None, write_allowed: true };
    let handle = support::TakenPass::start_with(input, read, 1);
    let limit = Instant::now() + Duration::from_secs(5);
    while !handle.0.ended.load(Ordering::SeqCst) {
        assert!(Instant::now() < limit, "date pass finished"); std::thread::sleep(Duration::from_millis(1));
    }
    support::writer_barrier(Duration::from_secs(5));
    let rows = handle.0.finished.lock().unwrap().take().unwrap().rows;
    let seen = seen.lock().unwrap().clone(); (seen, rows)
}

/// FALSIFIERS B4-taken-read: route the loader through the legacy-only decoder;
/// B4-taken-submit: restore the old whole-v2 pass submission; B4-taken-flags: zero v3 flags;
/// B4-taken-opaque: clear all current rows before adding newly read dates.
#[test]
fn real_pass_reads_v3_and_preserves_every_unread_row_and_flag() {
    let t = Temp::new(); for name in ["a.png", "b.png", "c.png"] { t.photo(name); }
    let mut changed = row("c.png", Some(7), 3); changed.modified -= 100;
    let original = format::Cache { flags: format::TREE | 16, rows: vec![row("a.png", Some(11), 1), row("b.png", None, 2), changed,
        row("unlisted.png", Some(55), 4), row("other/a.png", Some(99), 5)] };
    save(&t.0, &original);
    let (read, rows) = pass(&t.0);
    assert_eq!(read, ["c"], "v3 dated and known-absent rows avoid reads");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().find(|r| r.path.ends_with("b.png")).unwrap().date, None);
    let current = cache(&t.0);
    assert_eq!(u32::from_le_bytes(bytes(&t.0)[16..20].try_into().unwrap()), 3, "shared file remains v3");
    assert_eq!(current.flags, original.flags, "all flags preserved");
    assert_eq!(current.rows.len(), 5, "unlisted and nested rows preserved");
    for old in original.rows.iter().filter(|r| r.key != changed.key) {
        assert_eq!(current.row(old.key), Some(old), "every unread row stays exact, including shape");
    }
    assert_eq!(current.date_of(Path::new("c.png"), time()), Some(Some(33)));
    let unchanged = bytes(&t.0); let modified = std::fs::metadata(t.0.join(DATE_CACHE_NAME)).unwrap().modified().unwrap();
    assert!(pass(&t.0).0.is_empty());
    assert_eq!(bytes(&t.0), unchanged, "unchanged v3 pass writes nothing");
    assert_eq!(std::fs::metadata(t.0.join(DATE_CACHE_NAME)).unwrap().modified().unwrap(), modified);
}

/// FALSIFIERS B4-taken-delta: replace rows from the pass's stale memory too;
/// B4-taken-fifo: skip the TakenDateCache writer arm. Two real queued writer transactions run
/// in both orders; neither can replace the other's untouched rows with its earlier snapshot.
#[test]
fn both_writers_merge_on_the_same_fifo_using_only_new_reads() {
    for library_first in [false, true] {
        let t = Temp::new();
        save(&t.0, &format::Cache { flags: format::TREE | 16, rows: vec![row("a.png", Some(11), 1), row("c.png", Some(7), 3), row("opaque/z.png", None, 4)] });
        let request = library::Request {
            folders: vec![library::Folder { dir: t.0.clone(), count: FolderCount { parent: None, photos: 30_000 }, listed: Some(vec![t.0.join("a.png"), t.0.join("c.png")]) }],
            files: vec![t.0.clone()], above: None, limits: Limits::default(), complete_subtrees: vec![], gone: vec![],
            reads: vec![library::NewRead { path: t.0.join("a.png"), modified: time(), date: Some(22), shape: 2 }],
        };
        let (ack, done) = mpsc::channel();
        let lib = WriteMsg::LibraryDateCache { request, ack };
        let photo = WriteMsg::TakenDateCache { dir: t.0.clone(), rows: vec![taken(&t.0, "a.png", Some(11)), taken(&t.0, "c.png", Some(33))], read_new: 1, photos: 2 };
        let (tx, rx) = mpsc::channel();
        for msg in if library_first { [lib, photo] } else { [photo, lib] } { tx.send(msg).unwrap(); }
        // Arrives after both snapshots but before either queued commit.
        let mut latest = cache(&t.0); latest.rows.push(row("late/photo.png", Some(44), 5)); save(&t.0, &latest);
        drop(tx); writer(rx); assert!(done.recv().unwrap().success);
        let current = cache(&t.0);
        assert_eq!(current.date_of(Path::new("a.png"), time()), Some(Some(22)), "the Library's newer row survives stale Date taken memory");
        assert_eq!(current.row(row("a.png", None, 0).key).unwrap().shape, 2);
        assert_eq!(current.date_of(Path::new("c.png"), time()), Some(Some(33)), "Date taken's new read reaches the FIFO");
        assert_eq!(current.row(row("late/photo.png", None, 0).key), Some(&row("late/photo.png", Some(44), 5)), "latest unread row stays exact");
        assert_eq!(current.rows.len(), 4); assert_eq!(current.flags, format::TREE | 16);
    }
}

/// FALSIFIERS B4-taken-removal: ignore preserve_tree in the writer arm;
/// B4-taken-due: send due Name requests as Library merges; B4-taken-close: send close requests
/// as merges; B4-taken-merge: protect every removal, including Library's successful merge.
#[test]
fn name_and_close_leave_tree_files_but_library_merge_can_remove_them() {
    let t = Temp::new(); save(&t.0, &format::Cache { flags: format::TREE, rows: vec![row("other/a.png", Some(1), 2)] });
    let original = bytes(&t.0);
    support::schedule_date_cache_removal(&t.0);
    support::send_due_date_cache_removals(Instant::now() + Duration::from_secs(21));
    support::writer_barrier(Duration::from_secs(5));
    assert_eq!(bytes(&t.0), original, "Name due removal preserves tree file");
    let mut pending = support::DateCachePending::default(); pending.schedule(&t.0, Instant::now());
    support::send_date_cache_removals_kind(pending.close(), None, true);
    support::writer_barrier(Duration::from_secs(5));
    assert_eq!(bytes(&t.0), original, "close removal preserves tree file");
    // The shared door still permits an intentional successful Library merge's source cleanup.
    support::send_date_cache_removals(vec![t.0.clone()]); support::writer_barrier(Duration::from_secs(5));
    assert!(!t.0.join(DATE_CACHE_NAME).exists(), "Library merge still reaches the same delete door");
    save(&t.0, &format::Cache { flags: 16, rows: vec![row("a.png", None, 2)] });
    support::schedule_date_cache_removal(&t.0); support::send_due_date_cache_removals(Instant::now() + Duration::from_secs(21));
    support::writer_barrier(Duration::from_secs(5));
    assert!(!t.0.join(DATE_CACHE_NAME).exists(), "unflagged v3 is removed after Name");
}

/// FALSIFIER B4-taken-removal: remove on the writer without reading the current tree flag.
/// Selection follows a queued Library upgrade, and does not rely on the state at the Name pick.
#[test]
fn removal_observes_the_flag_after_prior_queued_writes() {
    let t = Temp::new(); std::fs::write(t.0.join(DATE_CACHE_NAME), support::encode_date_cache(&[])).unwrap();
    let flagged = format::Cache { flags: format::TREE, rows: vec![row("child/a.png", Some(1), 2)] };
    let (tx, rx) = mpsc::channel();
    tx.send(WriteMsg::DateCacheWrite { dir: t.0.clone(), data: format::encode(&flagged).unwrap() }).unwrap();
    tx.send(WriteMsg::DateCacheRemove { dir: t.0.clone(), preserve_tree: true }).unwrap(); drop(tx); writer(rx);
    assert_eq!(cache(&t.0), flagged, "current tree flag wins over the earlier Name pick");
    let mut damaged = bytes(&t.0); damaged.push(99); std::fs::write(t.0.join(DATE_CACHE_NAME), &damaged).unwrap();
    assert!(!removal_wanted(&t.0), "tree flag protects even a damaged body");
    assert!(!removal_wanted_with(&t.0, |_| true), "cloud-only file is left alone");
}

/// FALSIFIER B4-taken-create: omit the writer-time creation guard after an earlier merge
/// removed the old home. Small Date taken passes must not recreate that merged source.
#[test]
fn queued_pass_cannot_recreate_a_small_source_after_library_merge() {
    let t = Temp::new();
    assert!(!commit(&t.0, &[taken(&t.0, "a.png", Some(1))], 1, 1));
    assert!(!t.0.join(DATE_CACHE_NAME).exists(), "no new small file after prior merge");
    assert!(commit(&t.0, &[taken(&t.0, "a.png", Some(1))], 1, 2_000));
    assert_eq!(u32::from_le_bytes(bytes(&t.0)[16..20].try_into().unwrap()), 2, "ordinary Date taken creation remains v2");
}


/// FALSIFIER B4-taken-pending: bypass the pending-removal refusal in the production submitter.
/// Cancelling the Name pick restores writes, using the same guard as shutdown acceptance.
#[test]
fn real_submit_refuses_pending_removal_then_accepts_a_repick() {
    let t = Temp::new(); save(&t.0, &format::Cache { flags: format::TREE, rows: vec![row("a.png", Some(1), 2)] });
    let old = bytes(&t.0);
    support::schedule_date_cache_removal(&t.0);
    let sent = submit(&t.0, vec![taken(&t.0, "a.png", Some(2))], 1, 1);
    support::cancel_date_cache_removal(&t.0);
    assert!(!sent, "production submit refuses a pending removal");
    support::writer_barrier(Duration::from_secs(5)); assert_eq!(bytes(&t.0), old);
    assert!(submit(&t.0, vec![taken(&t.0, "a.png", Some(2))], 1, 1));
    support::writer_barrier(Duration::from_secs(5));
    assert_eq!(cache(&t.0).date_of(Path::new("a.png"), time()), Some(Some(2)));
}

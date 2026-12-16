//! Tests of `date_cache_lifecycle.rs`, mounted from it as `tests`: the save timing, failed saves' waits and
//! the roll's end.
use super::*;
use super::super::{date_cache_placement::Limits, date_cache_format::{self as format, Cache, ReadRow}, DATE_CACHE_NAME};
use crate::{head_service::PhotoKey, library_record::{DateSlot, FileFacts, FolderRecord}, roll_layout::CellSize, roll_model::RollModel};
use falcon_decode::{dir_class::Tags, walk::{DiskLister, Lister, RootFacts}, Shot, SrcKind, WalkListing};
use std::{path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("falcon-b4-lifecycle-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap(); Self(dir)
    }
    fn dir(&self, name: &str) -> PathBuf { let d = self.0.join(name); std::fs::create_dir_all(&d).unwrap(); d }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn stamp() -> SystemTime { UNIX_EPOCH + Duration::new(1_700_000_000, 123_400) }
fn record(dir: &Path, names: &[&str]) -> FolderRecord<()> {
    let shots: Vec<_> = names.iter().enumerate().map(|(id, name)| Shot { id, name: (*name).into(),
        has_jpg: true, has_raw: false, jpg: Some(dir.join(name)), raw: None, kind: SrcKind::Jpeg,
        cloud_placeholder: false, sniffed: None }).collect();
    FolderRecord::from_shots((), Tags::NONE, &shots, |_| Some(FileFacts { len: 1, modified: Some(stamp()), cloud: false, hidden_system: false }))
}
fn wait(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() { assert!(Instant::now() < end, "lifecycle worker deadline"); std::thread::sleep(Duration::from_millis(2)); }
}
fn control() -> Arc<Control> {
    let (tx, _) = mpsc::channel();
    Arc::new(Control { tx, queued: AtomicBool::new(false), producers: AtomicUsize::new(0), finishing: AtomicBool::new(false),
        accepting: Mutex::new(true), submitted: Mutex::new(false), done: Condvar::new() })
}
fn answer(commit: Commit) -> mpsc::Receiver<Commit> { let (tx, rx) = mpsc::channel(); tx.send(commit).unwrap(); rx }
fn read(c: &Capture, row: u32) { c.accepted(PhotoKey { folder: 0, row }, DateSlot::Known(i64::from(row) + 10), 147, true); }

/// FALSIFIERS: shorten MINUTE; suppress the immediate end branch; trigger on retained read count.
/// The same tick as the real worker uses a clock handed in, and invokes actual guarded writes.
#[test]
fn minute_checkpoints_end_and_successful_noop_are_revision_driven() {
    let t = Temp::new(); let c = Capture::new(Limits::new(2, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]), false);
    let calls = Arc::new(AtomicUsize::new(0)); let seen = calls.clone();
    let top = t.0.clone();
    let submit: Submit = Arc::new(move |r| {
        let attempt = seen.fetch_add(1, Ordering::Relaxed);
        if (1..4).contains(&attempt) { assert!(r.files.contains(&top), "checkpoint keeps its actual new home in inventory"); }
        date_cache_write::submit(r)
    });
    let now = Instant::now(); let mut s = Schedule::new(now); let ctl = control(); let mut pending = None;
    read(&c, 0);
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(59));
    assert_eq!(calls.load(Ordering::Relaxed), 0, "no checkpoint before a minute");
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(60));
    read(&c, 1);
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(119));
    assert_eq!(calls.load(Ordering::Relaxed), 1, "one checkpoint per minute");
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(120));
    read(&c, 2);
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(180));
    c.walk_ended(); read(&c, 3);
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(181));
    assert_eq!(calls.load(Ordering::Relaxed), 4, "three checkpoints and immediate end");
    tick(&c, &ctl, &submit, &mut s, &mut pending, now + Duration::from_secs(182));
    let cache = super::super::date_cache_read::load(&t.0).unwrap();
    assert_eq!(cache.rows.len(), 4);

    let small = Capture::new(Limits::new(2, 100));
    small.folder(0, None, t.dir("small"), 0, &record(&t.0.join("small"), &["a.jpg", "b.jpg"]), false);
    read(&small, 0); read(&small, 1); small.walk_ended();
    let mut s = Schedule::new(now); let mut p = None;
    tick(&small, &ctl, &submit, &mut s, &mut p, now);
    tick(&small, &ctl, &submit, &mut s, &mut p, now + Duration::from_secs(1000));
    assert_eq!(small.status().2, 2, "unplaceable dates are retained");
    assert_eq!(calls.load(Ordering::Relaxed), 5, "retained dates do not repeat successful end");
}

/// FALSIFIERS: clear on failed/disconnected acknowledgment; reuse a later batch's marker.
#[test]
fn failed_and_disconnected_receipts_keep_reads_until_next_permitted_attempt() {
    for disconnect in [false, true] {
        let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
        c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg", "c.jpg"]), false); read(&c, 0);
        let sends = Arc::new(Mutex::new(Vec::new())); let out = sends.clone();
        let submit: Submit = Arc::new(move |_| { let (tx, rx) = mpsc::channel(); out.lock().unwrap().push(tx); rx });
        let ctl = control(); let now = Instant::now(); let mut s = Schedule::new(now); let mut p = None;
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE);
        read(&c, 1);
        let tx = sends.lock().unwrap().pop().unwrap();
        if !disconnect { tx.send(Commit::default()).unwrap(); } drop(tx);
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE + Duration::from_secs(1));
        assert_eq!(c.status().2, 2, "failed receipt loses no new read");
        assert!(s.retry);
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE * 2);
        assert!(sends.lock().unwrap().is_empty(), "failed receipt waits two minutes before retrying");
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE * 3);
        read(&c, 2);
        sends.lock().unwrap().pop().unwrap().send(Commit { success: true, saved_reads: vec![0, 1], ..Commit::default() }).unwrap();
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE * 3 + Duration::from_secs(1));
        assert_eq!(c.status().2, 1, "matching receipt preserves later read");
    }
}

/// FALSIFIERS: R32B_GROW holds failed intervals at MINUTE; R32B_CAP removes the 16-minute cap.
/// Every injected second drives the real tick, including new read-completion evidence during a wait.
#[test]
fn failed_save_attempts_double_and_stop_growing_at_sixteen_minutes() {
    for disconnect in [false, true] {
        let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
        c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg"]), false); read(&c, 0);
        let calls = Arc::new(AtomicUsize::new(0)); let seen = calls.clone();
        let submit: Submit = Arc::new(move |_| {
            seen.fetch_add(1, Ordering::Relaxed);
            if disconnect { let (_, rx) = mpsc::channel(); rx } else { answer(Commit::default()) }
        });
        let ctl = control(); let now = Instant::now(); let mut s = Schedule::new(now); let mut p = None;
        let mut attempts = Vec::new();
        for second in 0..=47 * 60 {
            if second == 16 * 60 { c.walk_ended(); }
            let before = calls.load(Ordering::Relaxed);
            let at = now + Duration::from_secs(second);
            tick(&c, &ctl, &submit, &mut s, &mut p, at);
            tick(&c, &ctl, &submit, &mut s, &mut p, at);
            if calls.load(Ordering::Relaxed) != before { attempts.push(second); }
        }
        assert_eq!(attempts, [60, 180, 420, 900, 1860, 2820], "failed/disconnected saves obey growing capped wait");
        assert_eq!(c.status().2, 1, "failed saves retain their date");
    }
}

/// FALSIFIER R32B_RESET: retain the grown interval after a successful receipt.
#[test]
fn successful_receipt_resets_failed_save_wait_to_one_minute() {
    let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg"]), false); read(&c, 0);
    let calls = Arc::new(AtomicUsize::new(0)); let seen = calls.clone();
    let submit: Submit = Arc::new(move |_| {
        let attempt = seen.fetch_add(1, Ordering::Relaxed);
        answer(if attempt == 2 { Commit { success: true, saved_reads: vec![0], ..Commit::default() } } else { Commit::default() })
    });
    let ctl = control(); let now = Instant::now(); let mut s = Schedule::new(now); let mut p = None;
    let mut attempts = Vec::new();
    for second in 0..=10 * 60 {
        if second == 7 * 60 + 1 { read(&c, 1); }
        let before = calls.load(Ordering::Relaxed);
        let at = now + Duration::from_secs(second);
        tick(&c, &ctl, &submit, &mut s, &mut p, at);
        tick(&c, &ctl, &submit, &mut s, &mut p, at);
        if calls.load(Ordering::Relaxed) != before { attempts.push(second); }
    }
    assert_eq!(attempts, [60, 180, 420, 480, 600], "success restores one-minute checkpoint and subsequent backoff");
    assert_eq!(c.status().2, 1, "success acknowledges only the saved date");
}

/// FALSIFIER R32B_FINAL: gate the final dispatch on the schedule's remaining wait.
/// The real worker loop receives the schedule advanced by its real tick with the injected clock.
#[test]
fn roll_end_attempts_once_during_a_failed_saves_remaining_wait() {
    let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg"]), false); read(&c, 0);
    let calls = Arc::new(AtomicUsize::new(0)); let seen = calls.clone();
    let submit: Submit = Arc::new(move |_| { seen.fetch_add(1, Ordering::Relaxed); answer(Commit::default()) });
    let ctl = control(); let now = Instant::now() - MINUTE * 31; let mut s = Schedule::new(now); let mut p = None;
    for minute in [1, 3, 7, 15, 31] {
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE * minute);
        tick(&c, &ctl, &submit, &mut s, &mut p, now + MINUTE * minute);
    }
    assert!(p.is_none());
    assert_eq!(calls.load(Ordering::Relaxed), 5);
    assert!(s.delay(Instant::now(), c.observation()).unwrap() > MINUTE * 15, "final attempt starts inside the wait");
    ctl.finish();
    let (_, events) = mpsc::channel();
    run_scheduled(c.clone(), ctl.clone(), events, submit, s);
    assert_eq!(calls.load(Ordering::Relaxed), 6, "exactly one final attempt ignores the wait");
    assert!(*ctl.submitted.lock().unwrap());
    assert_eq!(c.status(), (false, 0, 0, false), "worker retires even after failed final receipt");
}

/// FALSIFIER R32B_HEALTHY: grow the interval after successful receipts too.
#[test]
fn healthy_saves_keep_exact_sixty_second_checkpoints() {
    let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg", "c.jpg"]), false);
    let calls = Arc::new(AtomicUsize::new(0)); let seen = calls.clone();
    let submit: Submit = Arc::new(move |_| {
        seen.fetch_add(1, Ordering::Relaxed);
        answer(Commit { success: true, saved_reads: vec![0], ..Commit::default() })
    });
    let ctl = control(); let now = Instant::now(); let mut s = Schedule::new(now); let mut p = None;
    let mut attempts = Vec::new();
    for second in 0..=180 {
        if second % 60 == 1 { read(&c, (second / 60) as u32); }
        let before = calls.load(Ordering::Relaxed);
        let at = now + Duration::from_secs(second);
        tick(&c, &ctl, &submit, &mut s, &mut p, at);
        tick(&c, &ctl, &submit, &mut s, &mut p, at);
        if calls.load(Ordering::Relaxed) != before { attempts.push(second); }
    }
    assert_eq!(attempts, [60, 120, 180], "successful saves keep exact minute checkpoints");
    assert_eq!(c.status().2, 0);
}

/// FALSIFIERS: retire without producer guards; loop final flush while reads remain; skip worker retirement.
#[test]
fn leave_waits_for_producers_and_final_noop_is_bounded() {
    let t = Temp::new(); let c = Capture::new(Limits::new(2, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg"]), false);
    let (tx, rx) = mpsc::channel();
    let session = Session::start_with(c.clone(), Arc::new(move |r| { tx.send(r.reads.len()).unwrap(); answer(Commit { success: true, ..Commit::default() }) })).unwrap();
    let guard = session.producer(); session.finish();
    assert!(rx.recv_timeout(Duration::from_millis(30)).is_err(), "leave waits for real producer");
    read(&c, 0); drop(guard);
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), 1, "last accepted result reaches final batch");
    wait(|| c.batch().is_none());
    assert!(rx.try_recv().is_err(), "only one bounded final attempt below MAKE");
    // This still-live cheap UI handle no longer owns any heavy record/listing map.
    assert_eq!(c.status(), (false, 0, 0, false));
}

/// FALSIFIERS: wait for writer acknowledgment before signalling final submission; fail to fence
/// a late producer after the shared shutdown deadline. This test closes only its own session.
#[test]
fn close_waits_for_submission_not_io_and_fences_a_late_producer() {
    let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg"]), false); read(&c, 0);
    let (sent, receive) = mpsc::channel();
    let s = Session::start_with(c.clone(), Arc::new(move |_| { let (tx, rx) = mpsc::channel(); sent.send(tx).unwrap(); rx })).unwrap();
    finish_controls(vec![s.0.clone()], Instant::now() + Duration::from_secs(10));
    let ack = receive.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(*s.0.submitted.lock().unwrap(), "submission completes before closing acceptance");
    ack.send(Commit { success: true, saved_reads: vec![0], ..Commit::default() }).unwrap();
    wait(|| c.batch().is_none());
    let late = Capture::new(Limits::new(1, 100));
    late.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg"]), false); read(&late, 0);
    let (sent, receive) = mpsc::channel();
    let s = Session::start_with(late.clone(), Arc::new(move |_| { sent.send(()).unwrap(); answer(Commit::default()) })).unwrap();
    let producer = s.producer();
    finish_controls(vec![s.0.clone()], Instant::now());
    drop(producer); wait(|| late.batch().is_none());
    assert!(receive.try_recv().is_err(), "deadline fences every late submission");
}

struct Held { path: PathBuf, entered: AtomicBool }
impl Lister for Held {
    fn root(&self, path: &Path) -> RootFacts { DiskLister.root(path) }
    fn list(&self, path: &Path, own: &[&str], cancel: &(dyn Fn() -> bool + Sync)) -> std::io::Result<WalkListing> {
        if path == self.path {
            self.entered.store(true, Ordering::Release);
            while !cancel() { std::thread::sleep(Duration::from_millis(2)); }
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        DiskLister.list(path, own, cancel)
    }
}
fn saved(root: &Path, paths: &[&str]) {
    let rows = paths.iter().map(|p| ReadRow::from_read(Path::new(p), std::fs::metadata(root.join(p)).unwrap().modified().unwrap(), Some(10), 147).unwrap()).collect();
    std::fs::write(root.join(DATE_CACHE_NAME), format::encode(&Cache { flags: format::TREE, rows }).unwrap()).unwrap();
}
fn finish_model(model: &mut RollModel, capture: &Capture) { model.cancel(); wait(|| capture.status() == (false, 0, 0, false)); }

/// FALSIFIERS: omit model retirement; suppress end with empty NewRead; treat interruption as full
/// coverage. Real cached walk/cancel/scheduler/transaction caller, without any installed UI row.
#[test]
fn real_interrupted_then_complete_walk_consolidates_and_revisit_writes_nothing() {
    let t = Temp::new(); let inner = t.dir("inner"); let deep = t.dir("inner/deep");
    for p in [t.0.join("a.jpg"), inner.join("b.jpg"), deep.join("c.jpg")] { std::fs::write(p, b"generated listing only").unwrap(); }
    saved(&t.0, &["a.jpg"]); saved(&inner, &["b.jpg", "deep/c.jpg"]);
    let old = super::super::date_cache_placement::limits(); super::super::date_cache_placement::set_limits(Limits::new(1, 100));
    let held = Arc::new(Held { path: deep.clone(), entered: AtomicBool::new(false) });
    let mut partial = RollModel::start_cached(held.clone(), t.0.clone(), crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let c = partial.drive.as_ref().unwrap().capture().unwrap().clone(); wait(|| held.entered.load(Ordering::Acquire));
    finish_model(&mut partial, &c);
    assert!(t.0.join(DATE_CACHE_NAME).exists() && inner.join(DATE_CACHE_NAME).exists(), "interrupted walk keeps both existing files");
    let mut full = RollModel::start_cached(Arc::new(DiskLister), t.0.clone(), crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let c = full.drive.as_ref().unwrap().capture().unwrap().clone();
    wait(|| !inner.join(DATE_CACHE_NAME).exists());
    assert_eq!(full.installed, 0, "complete end writes without UI publication");
    assert_eq!(super::super::date_cache_read::load(&t.0).unwrap().rows.len(), 3);
    finish_model(&mut full, &c);
    let before = std::fs::metadata(t.0.join(DATE_CACHE_NAME)).unwrap().modified().unwrap();
    let bytes = std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap();
    let mut revisit = RollModel::start_cached(Arc::new(DiskLister), t.0.clone(), crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let c = revisit.drive.as_ref().unwrap().capture().unwrap().clone();
    wait(|| c.status().0 && c.batch().is_none()); finish_model(&mut revisit, &c);
    assert_eq!(std::fs::metadata(t.0.join(DATE_CACHE_NAME)).unwrap().modified().unwrap(), before, "unchanged visit never rewrites");
    assert_eq!(std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap(), bytes);
    assert!(!inner.join(DATE_CACHE_NAME).exists() && !deep.join(DATE_CACHE_NAME).exists());
    super::super::date_cache_placement::set_limits(old);
}

/// FALSIFIER: treat restored Known rows as new dates at lifecycle end/leave. The actual worker
/// and operation run with panic write/remove doors, so identical rewrites cannot hide in bytes.
#[test]
fn unchanged_end_and_leave_never_reach_the_writer() {
    let t = Temp::new();
    for name in ["a.jpg", "b.jpg"] { std::fs::write(t.0.join(name), b"generated").unwrap(); }
    saved(&t.0, &["a.jpg", "b.jpg"]);
    let c = Capture::new(Limits::new(1, 100));
    let mut r = record(&t.0, &["a.jpg", "b.jpg"]);
    for row in 0..r.len() { r.set_date(row, DateSlot::Known(10)); }
    c.folder(0, None, t.0.clone(), 0, &r, true);
    let (tx, rx) = mpsc::channel();
    let s = Session::start_with(c.clone(), Arc::new(move |request| {
        let result = date_cache_write::commit_without_writes(request);
        tx.send(result.success).unwrap(); answer(result)
    })).unwrap();
    c.walk_ended();
    assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    wait(|| c.batch().is_none()); s.finish();
    wait(|| !c.status().0);
    assert!(rx.try_recv().is_err(), "unchanged leave has no second request");
}

//! The real picture-worker stop path, with generated listings and no GPU/window.
use super::*;
use crate::{roll_model::RollModel, roll_layout::CellSize, support::{date_cache_placement::{self, Limits}, date_cache_format, DATE_CACHE_NAME}};
use falcon_decode::{walk::DiskLister, head::{HeadFacts, DateState}};
use std::{path::PathBuf, sync::atomic::AtomicUsize};
struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn wait(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() { assert!(Instant::now() < end, "picture cache deadline"); std::thread::sleep(Duration::from_millis(2)); }
}

/// FALSIFIERS: omit finish_dates before cancellation; use queued-only as idle. Stops with accepted-generation
/// answers waiting, without another UI tick.
#[test]
fn picture_stop_accepts_completed_heads_before_final_cache_submission() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let t = Temp(std::env::temp_dir().join(format!("falcon-b4-picture-cache-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir(&t.0).unwrap();
    for n in ["a.jpg", "b.jpg"] { std::fs::write(t.0.join(n), b"generated listing only").unwrap(); }
    let old = date_cache_placement::limits(); date_cache_placement::set_limits(Limits::new(1, 100));
    let mut model = RollModel::start_cached(Arc::new(DiskLister), t.0.clone(), crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let mut snapshot = None;
    wait(|| { model.install_ready(16); snapshot = model.snapshot().cloned(); snapshot.as_ref().is_some_and(|s| s.order.photos.len() == 2) });
    let snapshot = snapshot.unwrap();
    let drive = model.drive.as_ref().unwrap().clone();
    let capture = drive.capture().unwrap().clone();
    let guard = drive.cache().unwrap().producer();
    let (complete_tx, complete_rx) = mpsc::channel();
    let make: MakeService = Arc::new(move |drive, colour, key| {
        let mut service = ThumbService::with(drive.scheduler(), colour, key,
            Arc::new(|_, _| HeadFacts { date: DateState::KnownAbsent, stored_dims: Some((600, 400)), ..HeadFacts::default() }),
            Arc::new(|_| false), Arc::new(|_, _| panic!("no pixel request")), Arc::new(|_| panic!("no review request")));
        let (tx, rx) = mpsc::channel();
        service.on_ready(Arc::new(move || { let _ = tx.send(()); }));
        service.queue_dates(&snapshot, 0);
        assert!(!service.date_reads_idle(), "bounded scan is not yet exhausted");
        service.queue_dates(&snapshot, 256);
        // One synchronous scan-continuation wake, followed by two actual head completions.
        for _ in 0..3 { rx.recv_timeout(Duration::from_secs(10)).unwrap(); }
        assert!(!service.date_reads_idle(), "completed but undrained heads are not idle");
        complete_tx.send(()).unwrap();
        service
    });
    let (tx, rx) = mpsc::channel(); tx.send(Event::Stop).unwrap();
    let signal = WorkerWake { tx, queued: Arc::new(AtomicBool::new(false)) };
    let (dates, _facts_rx) = mpsc::sync_channel(1);
    let (reviews, _reviews_rx) = mpsc::sync_channel(1);
    let facts = FactSenders { dates, reviews };
    let worker = std::thread::spawn(move || {
        let _guard = guard;
        let picture = Arc::new(PictureWake::new(false, Arc::new(|| {})));
        work(drive, make, (Gamut::Srgb, 0), rx, signal, facts, Arc::new(Mutex::new(Inbox::default())),
            Arc::new(Mutex::new(kept::Store::new(0))), Arc::new(Err), picture);
    });
    complete_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    model.cancel(); worker.join().unwrap();
    wait(|| capture.status() == (false, 0, 0, false));
    assert!(t.0.join(DATE_CACHE_NAME).exists(), "Stop drains dates before final write");
    let cache = date_cache_format::decode(&std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap()).unwrap();
    assert_eq!(cache.rows.len(), 2, "both completed heads survive leave without UI facts");
    date_cache_placement::set_limits(old);
}

/// FALSIFIER: ignore displayed_folders in Capture::read_pass_ended. This calls the exact
/// picture-worker end-publication method with real cached-walk snapshots, first with a folder
/// still waiting for UI installation. The capture always keeps the complete walk independently.
#[test]
fn displayed_pass_end_does_not_overtake_walk_folders_waiting_for_installation() {
    let t = Temp(std::env::temp_dir().join(format!("falcon-b4-picture-backlog-{}", std::process::id())));
    std::fs::create_dir(&t.0).unwrap(); std::fs::create_dir(t.0.join("child")).unwrap();
    for n in ["a.jpg", "child/b.jpg"] { std::fs::write(t.0.join(n), b"generated listing only").unwrap(); }
    let row = date_cache_format::ReadRow::from_read(std::path::Path::new("a.jpg"),
        std::fs::metadata(t.0.join("a.jpg")).unwrap().modified().unwrap(), Some(10), 147).unwrap();
    std::fs::write(t.0.join(DATE_CACHE_NAME), date_cache_format::encode(&date_cache_format::Cache {
        flags: date_cache_format::TREE, rows: vec![row] }).unwrap()).unwrap();
    let old = date_cache_placement::limits(); date_cache_placement::set_limits(Limits::new(1, 100));
    let mut model = RollModel::start_cached(Arc::new(DiskLister), t.0.clone(), crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let drive = model.drive.as_ref().unwrap().clone(); let capture = drive.capture().unwrap().clone();
    wait(|| capture.status().0);
    assert_eq!(model.install_ready(1), 1);
    let mut partial = None;
    wait(|| { partial = model.snapshot().cloned(); partial.is_some() });
    let partial = partial.unwrap(); assert_eq!(partial.folders.len(), 1);
    assert_eq!(capture.batch().unwrap().request.folders.len(), 2, "full captured walk precedes UI installation");
    let mut service = ThumbService::with(drive.scheduler(), Gamut::Srgb, 0,
        Arc::new(|_, _| HeadFacts { date: DateState::KnownAbsent, ..HeadFacts::default() }), Arc::new(|_| false),
        Arc::new(|_, _| panic!("no pixels")), Arc::new(|_| panic!("no review")));
    service.remember_with(Some(capture.clone()));
    assert!(!service.queue_dates(&partial, 256));
    assert!(service.date_reads_idle());
    service.publish_date_end(Some(&capture), &partial);
    assert!(!capture.observation().1, "installation backlog cannot end the read pass");
    model.install_ready(16);
    let mut full = None;
    wait(|| { full = model.snapshot().cloned(); full.as_ref().is_some_and(|s| s.folders.len() == 2) });
    service.queue_dates(&full.unwrap(), 256);
    wait(|| { service.finish_dates(); capture.status().1 == 0 });
    wait(|| date_cache_format::decode(&std::fs::read(t.0.join(DATE_CACHE_NAME)).unwrap()).is_some_and(|c| c.rows.len() == 2));
    model.cancel(); wait(|| capture.status() == (false, 0, 0, false));
    date_cache_placement::set_limits(old);
}

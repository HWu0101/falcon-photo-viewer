//! Tests of `date_cache_capture.rs`, mounted from it as `tests`: what a walk's capture keeps, coverage, and
//! which reads become deltas.
use super::*;
use crate::{head_service::HeadService, identity::FolderIx, library_record::FileFacts,
    read_scheduler::{DriveScheduler, ReadClass, ReadWake}, roll_layout::CellSize, roll_model::RollModel};
use super::super::{date_cache_format::{self as format, Cache, ReadRow}, date_cache_write, DATE_CACHE_NAME};
use falcon_decode::{Shot, SrcKind, dir_class::Tags, head::{DateState, HeadFacts}};
use std::{path::Path, sync::{atomic::AtomicUsize, mpsc}, time::{Duration, Instant, UNIX_EPOCH}};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("falcon-b4-capture-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap(); Self(dir)
    }
    fn dir(&self, name: &str) -> PathBuf { let dir = self.0.join(name); std::fs::create_dir_all(&dir).unwrap(); dir }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn time() -> SystemTime { UNIX_EPOCH + Duration::new(1_700_000_000, 123_400) }
fn record(dir: &Path, names: &[&str]) -> FolderRecord<()> {
    let shots: Vec<_> = names.iter().enumerate().map(|(id, name)| Shot { id, name: (*name).into(),
        has_jpg: true, has_raw: false, jpg: Some(dir.join(name)), raw: None, kind: SrcKind::Jpeg,
        cloud_placeholder: name.starts_with("cloud"), sniffed: None }).collect();
    FolderRecord::from_shots((), Tags::NONE, &shots, |p| Some(FileFacts { len: 1,
        modified: Some(time()), cloud: p.file_name().unwrap().to_string_lossy().starts_with("cloud"), hidden_system: false }))
}
fn known(dir: &Path, names: &[&str]) -> FolderRecord<()> {
    let mut r = record(dir, names); for i in 0..r.len() { r.set_date(i, DateSlot::Known(10)); } r
}
fn key(folder: u32, row: u32) -> PhotoKey { PhotoKey { folder, row } }
fn wait(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !predicate() { assert!(Instant::now() < deadline, "worker deadline"); std::thread::sleep(Duration::from_millis(2)); }
}
fn saved(dir: &Path, paths: &[&str]) {
    let rows = paths.iter().map(|p| ReadRow::from_read(Path::new(p), time(), Some(10), 147).unwrap()).collect();
    std::fs::write(dir.join(DATE_CACHE_NAME), format::encode(&Cache { flags: format::TREE, rows }).unwrap()).unwrap();
}
fn success() -> Commit { Commit { success: true, saved_reads: (0..6).collect(), ..Commit::default() } }

/// FALSIFIERS B4-capture-walk: omit the real walk capture; B4-capture-limits: read worker TLS
/// instead of the UI-captured atomic value. This never installs a UI record to obtain evidence.
#[test]
fn real_walk_retains_inventory_and_all_listings_without_ui_installation() {
    let t = Temp::new(); let root = t.dir("root"); let inner = t.dir("root/inner");
    std::fs::write(root.join("a.jpg"), b"generated listing only").unwrap();
    std::fs::write(inner.join("b.jpg"), b"generated listing only").unwrap();
    saved(&t.0, &[]); saved(&inner, &[]);
    let old = super::super::date_cache_placement::limits();
    super::super::date_cache_placement::set_limits(Limits::new(7, 17));
    let mut model = RollModel::start_cached(Arc::new(falcon_decode::walk::DiskLister), root.clone(),
        crate::roll_view::app_walk_config(), 960.0, CellSize::SMALL).unwrap();
    let capture = model.drive.as_ref().unwrap().capture().unwrap().clone();
    wait(|| capture.status().0);
    assert_eq!(model.installed, 0);
    let worker = capture.clone();
    let batch = std::thread::spawn(move || worker.batch().unwrap()).join().unwrap();
    assert_eq!(batch.request.limits, Limits::new(7, 17), "UI limits survive worker TLS");
    assert_eq!(batch.request.above, Some(t.0.clone()));
    assert_eq!(batch.request.files, vec![inner.clone()]);
    assert_eq!(batch.request.folders.len(), 2, "walk inventory survives publication backlog");
    assert_eq!(batch.request.folders.iter().map(|f| f.listed.as_ref().unwrap().len()).sum::<usize>(), 2);
    assert_eq!(batch.request.complete_subtrees, vec![root.clone()]);
    assert!(batch.request.reads.is_empty());
    capture.acknowledge(batch.mark, &success());
    super::super::date_cache_placement::set_limits(Limits::new(9, 19));
    model.install_ready(0); // The actual frame entry copies current settings, without rows/IO.
    assert!(capture.batch().is_none(), "settings alone schedule nothing");
    capture.accepted(key(0, 0), DateSlot::KnownAbsent, 147, true);
    assert_eq!(capture.batch().unwrap().request.limits, Limits::new(9, 19));
    assert!(!root.join(DATE_CACHE_NAME).exists(), "capture performs no write");
    assert!(inner.join(DATE_CACHE_NAME).exists());
    model.cancel();
    super::super::date_cache_placement::set_limits(old);
}

/// FALSIFIERS B4-capture-coverage: equate walk-end with full coverage; B4-capture-child:
/// ignore the completed listing's child count; B4-capture-gone: infer gone from a listing error.
/// Failed/cloud/unentered branches stay opaque.
#[test]
fn coverage_requires_every_child_and_never_uses_a_presentation_subset() {
    let t = Temp::new(); let child = t.dir("child");
    let capture = Capture::new(Limits::new(1, 100));
    capture.folder(0, None, t.0.clone(), 2, &record(&t.0, &["shown.jpg", "cloud.jpg"]), false);
    capture.folder(1, Some(0), child.clone(), 0, &known(&child, &["hidden.jpg"]), false);
    capture.walk_ended();
    let b = capture.batch().unwrap();
    assert_eq!(b.request.complete_subtrees, vec![child.clone()], "unentered child blocks parent coverage");
    assert_eq!(b.request.folders[0].listed.as_ref().unwrap().len(), 2, "cloud photos are present");
    assert_eq!(b.request.folders[1].listed.as_ref().unwrap(), &vec![child.join("hidden.jpg")], "hidden photos are present");
    assert!(b.request.gone.is_empty(), "unseen is not gone");
    for state in [FolderState::InTheCloud, FolderState::NotLookedInto, FolderState::NotAnswering,
        FolderState::Failed(std::io::ErrorKind::PermissionDenied), FolderState::Failed(std::io::ErrorKind::NotFound)] {
        let c = Capture::new(Limits::new(1, 100));
        c.folder(0, None, t.0.clone(), 1, &known(&t.0, &[]), false);
        c.folder(1, Some(0), child.clone(), 0, &FolderRecord::empty((), Tags::NONE, state), false);
        c.walk_ended(); let b = c.batch().unwrap();
        assert!(b.request.complete_subtrees.is_empty(), "failed listing is not coverage");
        assert!(b.request.gone.is_empty(), "listing errors never prove a folder gone");
    }
}

/// FALSIFIERS B4-capture-actual: accept synthetic KnownAbsent; B4-capture-known: put restored
/// known rows into the new-read candidates; B4-capture-head: omit the accepted-read forwarding.
#[test]
fn only_new_actual_accepted_reads_become_deltas_before_any_ui_delivery() {
    let t = Temp::new(); let capture = Capture::new(Limits::new(1, 100));
    let mut r = record(&t.0, &["dated.jpg", "absent.jpg", "remembered.jpg", "cloud.jpg", "synthetic.jpg", "unavailable.jpg"]);
    r.set_date(2, DateSlot::Known(3));
    capture.folder(0, None, t.0.clone(), 0, &r, false);
    capture.accepted(key(0, 4), DateSlot::KnownAbsent, 0, false);
    let record = r.adopt(FolderIx::of(t.0.to_string_lossy().as_ref()));
    let mut heads = HeadService::on(DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), true,
        Arc::new(|p, _| HeadFacts { date: if p.ends_with("dated.jpg") { DateState::Known("2020:01:02 03:04:05".into()) }
            else if p.ends_with("unavailable.jpg") { DateState::Unavailable } else { DateState::KnownAbsent },
            stored_dims: Some((600, 400)), ..HeadFacts::default() }), Arc::new(|_| false));
    heads.remember_with(Some(capture.clone()));
    for row in [0, 1, 2, 3, 5] { heads.request(key(0, row), ReadClass::Date, &record, &t.0, 0); }
    let mut accepted = 0;
    wait(|| { accepted += heads.drain(&mut |_, _, _| {}); accepted == 5 });
    let b = capture.batch().unwrap();
    assert_eq!(b.request.reads.len(), 2, "only two NEW actual reads");
    assert_eq!(b.request.reads[0].path, t.0.join("dated.jpg"));
    assert!(b.request.reads[0].date.is_some());
    assert_eq!(b.request.reads[1].date, None);
    for read in &b.request.reads { assert_eq!(read.modified, time()); assert_ne!(read.shape, 0); }
    assert_eq!(capture.status().1, 0);
    // A duplicate accepted head result cannot rewrite an already acknowledged photo.
    capture.acknowledge(b.mark, &success());
    capture.accepted(key(0, 0), DateSlot::Known(999), 2, true);
    assert!(capture.batch().is_none());
}

/// FALSIFIER B4-capture-generation: forward head results before their generation check.
#[test]
fn cancelled_head_completions_never_enter_the_new_read_delta() {
    let t = Temp::new(); let r = record(&t.0, &["a.jpg"]); let capture = Capture::new(Limits::new(1, 100));
    capture.folder(0, None, t.0.clone(), 0, &r, false);
    let r = r.adopt(FolderIx::of(t.0.to_string_lossy().as_ref()));
    let mut heads = HeadService::on(DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), false,
        Arc::new(|_, _| HeadFacts { date: DateState::KnownAbsent, ..HeadFacts::default() }), Arc::new(|_| false));
    heads.remember_with(Some(capture.clone()));
    let (tx, rx) = mpsc::channel(); let wake = ReadWake::default();
    wake.bind(Arc::new(move || { let _ = tx.send(()); })); heads.wake_with(wake);
    heads.request(key(0, 0), ReadClass::Date, &r, &t.0, 0);
    rx.recv_timeout(Duration::from_secs(10)).unwrap();
    heads.cancel(); heads.drain(&mut |_, _, _| panic!("stale UI completion"));
    assert!(capture.batch().unwrap().request.reads.is_empty(), "stale read is not cached");
    assert_eq!(capture.status().1, 1);
}

#[test]
fn arrivals_late_jpeg_keeps_its_cache_candidate_when_the_old_raw_read_finishes() {
    let t = Temp::new();
    let raw = t.0.join("pair.cr3");
    let jpg = t.0.join("pair.jpg");
    let old_shot = Shot { id: 0, name: "pair".into(), has_jpg: false, has_raw: true,
        jpg: None, raw: Some(raw.clone()), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    let new_shot = Shot { jpg: Some(jpg.clone()), has_jpg: true, ..old_shot.clone() };
    let folder = FolderIx::of(t.0.to_string_lossy().as_ref());
    let facts = |_: &Path| Some(FileFacts { len: 1, modified: Some(time()), cloud: false, hidden_system: false });
    let old = FolderRecord::from_shots(folder, Tags::NONE, &[old_shot], facts);
    let new = FolderRecord::from_shots(folder, Tags::NONE, &[new_shot], facts);
    let key = key(0, 0);
    let capture = Capture::new(Limits::new(1, 100));
    capture.folder(0, None, t.0.clone(), 0, &old, false);
    let mut heads = HeadService::on(DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), false,
        Arc::new(|p, _| HeadFacts {
            date: if p.ends_with("pair.jpg") { DateState::Known("2020:01:02 03:04:05".into()) } else { DateState::KnownAbsent },
            stored_dims: Some((600, 400)), ..HeadFacts::default()
        }), Arc::new(|_| false));
    heads.remember_with(Some(capture.clone()));
    heads.request(key, ReadClass::Date, &old, &t.0, 0);
    capture.append(0, &new, Vec::new(), HashMap::from([(raw, (0, jpg.clone()))]));
    wait(|| heads.drain(&mut |_, _, _| {}) == 1);
    assert!(capture.batch().unwrap().request.reads.is_empty(), "the old RAW read cannot describe the JPEG");
    assert_eq!(capture.status().1, 1, "the JPEG candidate still waits for its own answer");

    heads.request(key, ReadClass::Date, &new, &t.0, 0);
    wait(|| heads.drain(&mut |_, _, _| {}) == 1);
    let batch = capture.batch().unwrap();
    assert_eq!(batch.request.reads.len(), 1);
    assert_eq!(batch.request.reads[0].path, jpg);
    assert!(batch.request.reads[0].date.is_some());
}

/// FALSIFIERS B4-capture-ack: acknowledge reads without a receipt; B4-capture-late: clear
/// reads newer than the submitted marker; B4-capture-empty: suppress evidence-only requests.
#[test]
fn failed_and_older_acknowledgments_preserve_the_correct_pending_delta() {
    let t = Temp::new(); let c = Capture::new(Limits::new(1, 100));
    c.folder(0, None, t.0.clone(), 0, &record(&t.0, &["a.jpg", "b.jpg"]), false);
    let structural = c.batch().expect("coverage with empty NewRead must be submitted");
    assert!(structural.request.reads.is_empty());
    c.accepted(key(0, 0), DateSlot::Known(1), 147, true);
    let a = c.batch().unwrap();
    assert_eq!(c.batch().unwrap().request.reads.len(), 1, "submission is not acknowledgment");
    c.acknowledge(a.mark.clone(), &Commit::default());
    assert_eq!(c.batch().unwrap().request.reads.len(), 1, "failed write keeps the delta");
    c.accepted(key(0, 1), DateSlot::KnownAbsent, 148, true);
    c.acknowledge(a.mark, &success());
    let b = c.batch().unwrap();
    assert_eq!(b.request.reads.len(), 1, "later read survives earlier ack");
    assert_eq!(b.request.reads[0].path, t.0.join("b.jpg"));
    c.acknowledge(b.mark, &success());
    c.acknowledge(structural.mark, &success());
    assert!(c.batch().is_none(), "unchanged acknowledged evidence is quiet");
}

/// FALSIFIER B4-capture-consolidate: suppress batch() without new reads. This tests the
/// capture/operation boundary; actual timer/leave/close dispatch is the next lifecycle phase.
#[test]
fn interrupted_then_covering_evidence_consolidates_without_new_reads() {
    let t = Temp::new(); let inner = t.dir("inner"); let leaf = t.dir("inner/leaf");
    saved(&inner, &["a.jpg", "leaf/b.jpg"]);
    let partial = Capture::new(Limits::new(1, 100));
    partial.folder(0, None, t.0.clone(), 1, &known(&t.0, &["top.jpg"]), false);
    partial.folder(1, Some(0), inner.clone(), 1, &record(&inner, &["a.jpg", "new.jpg"]), true);
    partial.accepted(key(1, 1), DateSlot::KnownAbsent, 147, true);
    partial.walk_ended();
    let b = partial.batch().unwrap(); let outcome = date_cache_write::commit(b.request);
    assert!(outcome.success); assert_eq!(outcome.retained, vec![inner.clone()]);
    assert!(!t.0.join(DATE_CACHE_NAME).exists()); assert!(inner.join(DATE_CACHE_NAME).exists());
    let full = Capture::new(Limits::new(1, 100));
    full.folder(0, None, t.0.clone(), 1, &known(&t.0, &["top.jpg"]), false);
    full.folder(1, Some(0), inner.clone(), 1, &known(&inner, &["a.jpg", "new.jpg"]), true);
    full.folder(2, Some(1), leaf.clone(), 0, &known(&leaf, &["b.jpg"]), false);
    full.walk_ended(); let b = full.batch().unwrap();
    assert!(b.request.reads.is_empty()); assert_eq!(b.request.complete_subtrees, vec![t.0.clone()]);
    let outcome = date_cache_write::commit(b.request); assert!(outcome.success);
    assert_eq!(outcome.written, vec![t.0.clone()], "empty delta still consolidates");
    assert!(t.0.join(DATE_CACHE_NAME).exists()); assert!(!inner.join(DATE_CACHE_NAME).exists());
    let again = Capture::new(Limits::new(1, 100));
    again.folder(0, None, t.0.clone(), 1, &known(&t.0, &["top.jpg"]), true);
    again.folder(1, Some(0), inner.clone(), 1, &known(&inner, &["a.jpg", "new.jpg"]), false);
    again.folder(2, Some(1), leaf, 0, &known(&inner.join("leaf"), &["b.jpg"]), false);
    let b = again.batch().unwrap(); let outcome = date_cache_write::commit(b.request);
    assert!(outcome.success); assert!(outcome.written.is_empty(), "unchanged revisit writes nothing");
}

/// FALSIFIER B4-capture-noop-receipt: acknowledge every submitted read on success. A long
/// walk's early below-MAKE checkpoint must not forget dates before its population grows.
#[test]
fn below_threshold_success_keeps_earlier_reads_for_a_growing_walk() {
    let t = Temp::new(); let child = t.dir("child"); let c = Capture::new(Limits::new(2, 10));
    c.folder(0, None, t.0.clone(), 1, &record(&t.0, &["a.jpg", "b.jpg"]), false);
    c.accepted(key(0, 0), DateSlot::Known(10), 147, true);
    c.accepted(key(0, 1), DateSlot::KnownAbsent, 147, true);
    let b = c.batch().unwrap(); let result = date_cache_write::commit(b.request);
    assert!(result.success); assert!(result.written.is_empty()); assert!(result.saved_reads.is_empty());
    c.acknowledge(b.mark, &result);
    assert_eq!(c.status().2, 2, "successful no-op retains unsaved reads");
    c.folder(1, Some(0), child.clone(), 0, &record(&child, &["c.jpg"]), false);
    c.accepted(key(1, 0), DateSlot::Known(20), 148, true); c.walk_ended();
    let b = c.batch().unwrap(); assert_eq!(b.request.reads.len(), 3);
    let result = date_cache_write::commit(b.request); assert!(result.success);
    assert_eq!(result.saved_reads.len(), 3); c.acknowledge(b.mark, &result);
    assert!(c.batch().is_none());
    let cache = super::super::date_cache_read::load(&t.0).unwrap();
    assert_eq!(cache.rows.len(), 3, "all early and later reads reached disk");
}

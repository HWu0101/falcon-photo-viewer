//! Tests of `date_cache_write.rs`'s receipts, mounted from it as `receipt_tests`: a receipt names exact
//! homes and survives a partial write failure.
use super::*;
use super::super::date_cache_capture::Capture;
use crate::{head_service::PhotoKey, library_record::{DateSlot, FileFacts, FolderRecord}};
use falcon_decode::{Shot, SrcKind, dir_class::Tags};
use std::{sync::atomic::{AtomicUsize, Ordering}, time::{Duration, UNIX_EPOCH}};

fn record(dir: &Path, count: usize) -> FolderRecord<()> {
    let shots: Vec<_> = (0..count).map(|id| Shot { id, name: format!("p{id}"), has_jpg: true, has_raw: false,
        jpg: Some(dir.join(format!("p{id}.jpg"))), raw: None, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }).collect();
    FolderRecord::from_shots((), Tags::NONE, &shots, |_| Some(FileFacts { len: 1,
        modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)), cloud: false, hidden_system: false }))
}
struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// FALSIFIERS B4-receipt-partial: publish receipts only on overall success; B4-receipt-target:
/// acknowledge by successful ancestor prefixes. The middle keeper has too few assigned rows
/// for its own file; the top commits but does not hold that middle folder's newly read photo.
#[test]
fn receipts_name_exact_homes_and_survive_partial_write_failure() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let t = Temp(std::env::temp_dir().join(format!("falcon-b4-receipt-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))));
    let middle = t.0.join("middle"); let deep = middle.join("deep"); std::fs::create_dir_all(&deep).unwrap();
    let c = Capture::new(Limits::new(2, 4));
    c.folder(0, None, t.0.clone(), 1, &record(&t.0, 3), false);
    c.folder(1, Some(0), middle.clone(), 1, &record(&middle, 1), false);
    c.folder(2, Some(1), deep.clone(), 0, &record(&deep, 5), false);
    for folder in 0..3 { c.accepted(PhotoKey { folder, row: 0 }, DateSlot::Known(10), 147, true); }
    let b = c.batch().unwrap();
    // Deeper destinations commit first; fail the later top write deliberately.
    let result = commit_with(b.request, date_cache_read::load,
        |dir, bytes| dir != t.0 && super::super::write_date_cache(dir, bytes), |_| panic!("no merge sources"));
    assert!(!result.success); assert_eq!(result.written, vec![deep.clone()]);
    assert_eq!(result.saved_reads, vec![2], "earlier successful home has a receipt on failure");
    c.acknowledge(b.mark, &result); assert_eq!(c.status().2, 2);
    let b = c.batch().unwrap(); let result = commit(b.request);
    assert!(result.success); assert_eq!(result.written, vec![t.0.clone()]);
    assert_eq!(result.saved_reads, vec![0], "ancestor does not acknowledge excluded middle photo");
    c.acknowledge(b.mark, &result);
    let b = c.batch().unwrap();
    assert_eq!(b.request.reads.len(), 1); assert_eq!(b.request.reads[0].path, middle.join("p0.jpg"));
    assert!(!middle.join(super::super::DATE_CACHE_NAME).exists());
    // A freshly read row identical to the already committed one also gets a receipt, without IO.
    let mut request = b.request;
    request.reads = vec![NewRead { path: t.0.join("p0.jpg"), modified: UNIX_EPOCH + Duration::from_secs(1_700_000_000), date: Some(10), shape: 147 }];
    let result = commit_with(request, date_cache_read::load, |_, _| panic!("identical home rewritten"), |_| panic!("no sources"));
    assert!(result.success); assert_eq!(result.saved_reads, vec![0]); assert!(result.written.is_empty());
}

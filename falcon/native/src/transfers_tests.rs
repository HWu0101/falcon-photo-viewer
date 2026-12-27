use super::*;
use std::fs;

/// A has a pair, B has an unrelated JPEG of the same name. Each worker has A's snapshot
/// when B lands. The move isn't folded until after both files have left A.
#[test]
fn late_transfer_shows_the_copy_and_can_undo_the_original_pair_after_returning() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    let root = std::env::temp_dir().join(format!("falcon-late-move-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let root = Scratch(root);
    let (a, b) = (root.0.join("A"), root.0.join("B"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    fs::write(a.join("ANT.JPG"), b"image A").unwrap();
    fs::write(a.join("ANT.CR3"), b"raw A").unwrap();
    fs::write(b.join("ANT.JPG"), b"image B").unwrap();
    let shots = falcon_decode::scan_folder(&a).unwrap();
    assert_eq!(shots.len(), 1);
    let (source, live) = (a.display().to_string(), b.display().to_string());
    let copied = export_marked(&a, &shots, &[1], 1, PICKS_SUBFOLDER, false,
        CopyContent::Both, &AtomicBool::new(false), true);
    assert_eq!(copied.0, 2);
    let result = ("Copied".into(), OpSeverity::from_err(false), 0, Some(source.clone()));
    let event = crate::operation_notices::op_result_notification(result, &live, false, None, Instant::now());
    let show = Path::new(&event.reveal_path);
    assert_eq!(show, a.join(PICKS_SUBFOLDER));
    assert_eq!(fs::read(show.join("ANT.JPG")).unwrap(), b"image A");
    assert_eq!(fs::read(show.join("ANT.CR3")).unwrap(), b"raw A");
    assert!(!b.join(PICKS_SUBFOLDER).exists());

    let pairs = export_marked(&a, &shots, &[MARK_REJECT], MARK_REJECT, "Rejected", true,
        CopyContent::Both, &AtomicBool::new(false), false).8;
    assert_eq!(pairs.len(), 2);
    let moved = MovedFiles::new(source.clone(), &shots, pairs);
    let mut history = support::FileHistory::default();
    let record = moved.record(&live, 7, |_, _| panic!("B's edits and reread must be left alone"));
    history.push_move(record);
    assert!(!history.move_live(7, &live));
    assert_eq!(history.move_arm(&source), Some((source.as_str(), 2, 7)));
    let record = history.take_move(7).unwrap();
    assert_eq!(record.subject, support::photo_subject(&shots[0]));
    assert!(record.steps.is_empty());
    assert_eq!(support::undo_moves(&record.pairs), (2, 0, 0, 0));
    assert_eq!(fs::read(a.join("ANT.JPG")).unwrap(), b"image A");
    assert_eq!(fs::read(a.join("ANT.CR3")).unwrap(), b"raw A");
    assert_eq!(fs::read(b.join("ANT.JPG")).unwrap(), b"image B");
}

use super::*;
use delete_disk::RestoreStatus;
use std::collections::HashSet;

#[path = "delete_receipt_tests.rs"]
mod receipt_outcome;

struct BeforeSend {
    target: PathBuf,
    replacement: Option<Vec<u8>>,
}

/// A filesystem-backed stand-in for the platform bin. Its receipts point only into this fixture.
struct TestBin {
    bin: PathBuf,
    for_good: Mutex<HashSet<PathBuf>>,
    refuse: Mutex<HashSet<PathBuf>>,
    receipts: Mutex<BTreeMap<PathBuf, PathBuf>>,
    before_send: Mutex<BTreeMap<PathBuf, BeforeSend>>,
    panic_after: AtomicU64,
    serial: AtomicU64,
}

impl TestBin {
    fn new(tree: &Tree) -> Arc<Self> {
        let bin = tree.dir.join("bin-double");
        fs::create_dir(&bin).unwrap();
        Arc::new(Self {
            bin,
            for_good: Default::default(),
            refuse: Default::default(),
            receipts: Default::default(),
            before_send: Default::default(),
            panic_after: Default::default(),
            serial: Default::default(),
        })
    }
}

impl DeleteIo for TestBin {
    fn drive_asks(&self, dir: &Path) -> bool {
        self.for_good.lock().unwrap().contains(dir)
    }

    fn recycle_each(
        &self,
        paths: &[PathBuf],
        verify: &(dyn Fn(&Path) -> bool + Sync),
        record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
    ) {
        for original in paths {
            assert!(original.starts_with(self.bin.parent().unwrap()));
            if let Some(BeforeSend {
                target,
                replacement,
            }) = self.before_send.lock().unwrap().remove(original)
            {
                assert!(target.starts_with(self.bin.parent().unwrap()));
                if let Some(bytes) = replacement {
                    fs::write(target, bytes).unwrap();
                } else {
                    fs::remove_file(target).unwrap();
                }
            }
            let refuse = self.refuse.lock().unwrap();
            if !verify(original)
                || refuse.contains(original)
                || refuse.contains(original.parent().unwrap())
            {
                continue;
            }
            drop(refuse);
            let index = self.serial.fetch_add(1, Ordering::Relaxed);
            let locator = self.bin.join(index.to_string());
            fs::rename(original, &locator).unwrap();
            self.receipts
                .lock()
                .unwrap()
                .insert(original.clone(), locator.clone());
            record(original.clone(), Some(locator));
            assert_ne!(
                self.panic_after.load(Ordering::Relaxed),
                index + 1,
                "injected interruption after a successful per-file receipt"
            );
        }
    }

    fn restore(&self, original: &Path, locator: &Path) -> RestoreStatus {
        assert_eq!(locator.parent(), Some(self.bin.as_path()));
        if original.exists() {
            return RestoreStatus::Occupied;
        }
        if !locator.exists() {
            return RestoreStatus::Missing;
        }
        fs::rename(locator, original).unwrap();
        RestoreStatus::Returned
    }
}

fn fixture(counts: &[usize], pairs: bool) -> (Tree, FileActions, Arc<TestBin>) {
    let tree = Tree::small(counts, pairs);
    let bin = TestBin::new(&tree);
    let mut actions = fresh();
    actions.delete_io = bin.clone();
    (tree, actions, bin)
}

fn preview(a: &FileActions, t: &Tree, keys: Vec<PhotoKey>) -> DeletePlan {
    a.prepare_delete(t.selection(&keys))
        .unwrap()
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
}

fn done(a: &FileActions) -> DeleteResult {
    let start = Instant::now();
    loop {
        if let Some(report) = a.take_delete_result() {
            return report;
        }
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "no Delete/Recover completion"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn changed_publication_refuses_an_already_counted_delete() {
    let (t, a, bin) = fixture(&[0, 1, 1], false);
    let plan = preview(&a, &t, t.keys.clone());
    assert!(plan.applies_to(&t.snapshot));
    let mut later = t.snapshot.clone();
    Arc::make_mut(&mut later).included_folders.remove(&2);
    t.publications.publish(&later);
    assert!(!plan.applies_to(&t.snapshot));
    assert!(!plan.applies_to(&later));
    assert_eq!(a.delete(plan), Err(SubmitError::ListChanged { selected: 2 }));
    assert!(a.queue.quiet());
    assert!(bin.receipts.lock().unwrap().is_empty());
    for owner in [1, 2] {
        assert!(fs::read(photo(&t, owner)).is_ok_and(|bytes| bytes == generated_bmp(owner as u8, false)));
    }
}

fn delete_all(a: &FileActions, t: &Tree) -> DeleteResult {
    a.delete(preview(a, t, t.keys.clone())).unwrap();
    done(a)
}

fn recover(a: &FileActions, t: &Tree, stamp: u64) -> DeleteResult {
    assert_eq!(a.recover_offer(&t.snapshot), Some(stamp));
    a.recover(t.snapshot.clone(), stamp).unwrap();
    done(a)
}

// Falsifier: keying by basename or row sends the other owner's same-named pair.
#[test]
fn one_selected_pair_leaves_and_comes_back_to_its_own_folder() {
    let (t, a, _bin) = fixture(&[0, 1, 1], true);
    let key = t.keys[1];
    let plan = preview(&a, &t, vec![key, key]);
    assert!(!plan.asks());
    let shown = &plan.folders[t.folder(2)].bin;
    assert_eq!((shown.photos, shown.files), (1, 4));
    assert_eq!(plan.folders.len(), 1);
    let mut before = Vec::new();
    for owner in 1..=2 {
        for name in ["00000.dng", "00000.xmp", "00000.bmp", "00000.bmp.xmp"] {
            let path = t.folder(owner).join(name);
            before.push((owner, path.clone(), fs::read(path).unwrap()));
        }
    }
    a.delete(plan).unwrap();
    let deleted = done(&a);
    assert_eq!(deleted.left_keys_for(&t.snapshot), vec![key]);
    assert_eq!(
        deleted.rereads_for(&t.snapshot),
        &[t.folder(2).to_path_buf()]
    );
    for (owner, path, bytes) in &before {
        if *owner == 1 {
            assert_eq!(fs::read(path).unwrap(), *bytes);
        } else {
            assert!(!path.exists());
        }
    }
    let back = recover(&a, &t, deleted.stamp.unwrap());
    assert_eq!(back.folders[t.folder(2)].returned, 4);
    assert_eq!(back.rereads_for(&t.snapshot), &[t.folder(2).to_path_buf()]);
    for (_, path, bytes) in before {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert!(a.recover_offer(&t.snapshot).is_none());
}

fn photo(tree: &Tree, owner: u32) -> PathBuf {
    tree.folder(owner).join("00000.bmp")
}

// Falsifier: the shell's refusal aborts later folders or falls through to permanent deletion.
#[test]
fn refusing_the_middle_bin_continues_without_changing_route() {
    let (t, a, bin) = fixture(&[0, 1, 1, 1], false);
    bin.refuse.lock().unwrap().insert(t.folder(2).to_owned());
    let result = delete_all(&a, &t);
    for owner in [1, 2, 3] {
        let f = &result.folders[t.folder(owner)];
        assert_eq!(f.refused, usize::from(owner == 2));
        assert_eq!(f.bin.files, usize::from(owner != 2));
        assert_eq!(f.for_good.files, 0);
        assert_eq!(photo(&t, owner).exists(), owner == 2);
    }
    let keys = result.left_keys_for(&t.snapshot);
    assert_eq!(keys.len(), 2);
    assert!(keys.contains(&t.keys[0]) && keys.contains(&t.keys[2]));
    let back = recover(&a, &t, result.stamp.unwrap());
    assert_eq!(back.rereads_for(&t.snapshot).len(), 2);
    for owner in 1..=3 {
        assert_eq!(
            fs::read(photo(&t, owner)).unwrap(),
            generated_bmp(owner as u8, false)
        );
    }
}

// Falsifier: applying one drive's route to both folders either loses the recoverable file
// or offers Recover for the file whose permanent removal was confirmed.
#[cfg(windows)]
#[test]
fn per_drive_routes_and_only_recycled_receipts_enter_history() {
    let (t, a, bin) = fixture(&[0, 1, 1], true);
    bin.for_good.lock().unwrap().insert(t.folder(2).to_owned());
    let plan = preview(&a, &t, t.keys.clone());
    let shown = &plan.folders[t.folder(1)];
    assert_eq!(
        (shown.bin.photos, shown.bin.files, shown.for_good.files),
        (1, 4, 0)
    );
    let shown = &plan.folders[t.folder(2)];
    assert_eq!(
        (shown.for_good.photos, shown.for_good.files, shown.bin.files),
        (1, 4, 0)
    );
    assert!(plan.asks());
    a.delete(plan.after_confirmation()).unwrap();
    let result = done(&a);
    assert_eq!(result.folders[t.folder(1)].bin.files, 4);
    assert_eq!(result.folders[t.folder(2)].for_good.files, 4);
    assert_eq!(fs::read_dir(t.folder(2)).unwrap().count(), 0);
    assert_eq!(bin.receipts.lock().unwrap().len(), 4);
    let back = recover(&a, &t, result.stamp.unwrap());
    assert_eq!(back.folders.len(), 1);
    assert_eq!(back.folders[t.folder(1)].returned, 4);
    assert_eq!(fs::read_dir(t.folder(2)).unwrap().count(), 0);
}

// Falsifier: a changed drive answer silently executes either the old or the new route.
#[test]
fn changed_drive_answer_refuses_the_entire_folder() {
    let (t, a, bin) = fixture(&[0, 2, 1], true);
    let plan = preview(&a, &t, t.keys.clone());
    bin.for_good.lock().unwrap().insert(t.folder(1).to_owned());
    a.delete(plan).unwrap();
    let result = done(&a);
    let refused = &result.folders[t.folder(1)];
    assert_eq!(
        (refused.refused, refused.bin.files, refused.for_good.files),
        (8, 0, 0)
    );
    assert_eq!(fs::read_dir(t.folder(1)).unwrap().count(), 8);
    assert_eq!(result.folders[t.folder(2)].bin.files, 4);
    assert_eq!(result.left_keys_for(&t.snapshot), vec![t.keys[2]]);
    recover(&a, &t, result.stamp.unwrap());
}

// Falsifier: a valid preview acts as permanent permission for a replacement at the same path.
#[test]
fn changed_after_preview_stays_and_is_reported() {
    let (t, a, bin) = fixture(&[0, 1], false);
    let plan = preview(&a, &t, t.keys.clone());
    assert_eq!(plan.folders[t.folder(1)].bin.files, 1);
    fs::write(photo(&t, 1), b"different content").unwrap();
    a.delete(plan).unwrap();
    let result = done(&a);
    assert_eq!(result.folders[t.folder(1)].refused, 1);
    assert!(result.left_keys_for(&t.snapshot).is_empty());
    assert!(result.stamp.is_none());
    assert!(bin.receipts.lock().unwrap().is_empty());
    assert_eq!(fs::read(photo(&t, 1)).unwrap(), b"different content");

    let (t, a, bin) = fixture(&[0, 1], false);
    let plan = preview(&a, &t, t.keys.clone());
    let side = falcon_decode::sidecar_path_for(&photo(&t, 1), false);
    fs::write(&side, b"queued after the dialog opened").unwrap();
    a.delete(plan).unwrap();
    let changed = done(&a);
    assert!(changed.folders[t.folder(1)].refused > 0);
    assert!(changed.stamp.is_none() && bin.receipts.lock().unwrap().is_empty());
    assert!(photo(&t, 1).exists() && side.exists());
}

// Falsifier: a read of photo content to choose a route fails on these read-denied handles.
// The Windows offline attribute of one partner sends the whole shown family for good.
#[cfg(windows)]
#[test]
fn read_denied_cloud_partner_is_counted_without_reading_either_image() {
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    }
    let (t, a, bin) = fixture(&[0, 1, 1], true);
    let raw = t.folder(1).join("00000.dng");
    let wide: Vec<_> = raw.as_os_str().encode_wide().chain(Some(0)).collect();
    assert_ne!(
        unsafe { SetFileAttributesW(wide.as_ptr(), falcon_decode::FILE_ATTRIBUTE_OFFLINE) },
        0
    );
    let jpg = photo(&t, 1);
    let held: Vec<_> = [&raw, &jpg]
        .into_iter()
        .map(|path| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .unwrap()
        })
        .collect();
    assert!(fs::File::open(&raw).is_err() && fs::File::open(&jpg).is_err());
    let plan = preview(&a, &t, t.keys.clone());
    let cloud = &plan.folders[t.folder(1)];
    assert_eq!(
        (cloud.for_good.photos, cloud.for_good.files, cloud.bin.files),
        (1, 4, 0)
    );
    assert_eq!(plan.folders[t.folder(2)].bin.files, 4);
    drop(held);
    assert!(!bin.drive_asks(t.folder(1)) && !bin.drive_asks(t.folder(2)));
    assert!(plan.asks());
    // A caller consulting only the drive would submit this mixed selection immediately.
    let immediate = a.delete(plan);
    if immediate.is_ok() {
        let _ = done(&a);
    }
    assert!(raw.exists() && jpg.exists(), "an unconfirmed delete reached the worker");
    assert_eq!(immediate, Err(SubmitError::ConfirmationRequired));
    assert!(a.queue.quiet() && a.take_delete_result().is_none());
    assert!(photo(&t, 2).exists() && bin.receipts.lock().unwrap().is_empty());
    let plan = preview(&a, &t, t.keys.clone());
    a.delete(plan.after_confirmation()).unwrap();
    let sent = done(&a);
    assert_eq!(sent.folders[t.folder(1)].for_good.files, 4);
    assert!(bin
        .receipts
        .lock()
        .unwrap()
        .keys()
        .all(|p| p.parent() == Some(t.folder(2))));
    let back = recover(&a, &t, sent.stamp.unwrap());
    assert_eq!(back.folders.len(), 1);
    assert_eq!(back.folders[t.folder(2)].returned, 4);
    assert!(!raw.exists() && !jpg.exists());
}

// Falsifier: whole-photo receipts include the refused sidecar. A basename-only restore
// would give the newer RAW the old rating sidecar.
#[test]
fn partial_pair_records_exact_members_and_never_gives_a_new_occupant_the_old_sidecar() {
    let (t, a, bin) = fixture(&[0, 1], true);
    let owner = t.folder(1);
    let raw = owner.join("00000.dng");
    let raw_side = falcon_decode::sidecar_path_for(&raw, true);
    let jpg = photo(&t, 1);
    let jpg_side = falcon_decode::sidecar_path_for(&jpg, false);
    bin.refuse.lock().unwrap().insert(jpg_side.clone());
    let sent = delete_all(&a, &t);
    assert_eq!(
        (sent.folders[owner].bin.files, sent.folders[owner].refused),
        (3, 1)
    );
    assert_eq!(bin.receipts.lock().unwrap().len(), 3);
    assert_eq!(fs::read(&jpg_side).unwrap(), [1, 19]);
    assert!(!raw.exists() && !jpg.exists() && !raw_side.exists());
    fs::write(&raw, b"new occupant").unwrap();
    let stamp = sent.stamp.unwrap();
    let back = recover(&a, &t, stamp);
    assert_eq!(back.folders[owner].returned, 1);
    assert!(back.folders[owner].occupied >= 1);
    assert_eq!(fs::read(&raw).unwrap(), b"new occupant");
    assert_eq!(fs::read(&jpg).unwrap(), generated_bmp(1, false));
    assert!(!raw_side.exists());
    fs::remove_file(&raw).unwrap();
    let retry = recover(&a, &t, stamp);
    assert_eq!(retry.folders[owner].returned, 2);
    assert_eq!(fs::read(raw).unwrap(), [1, 17]);
    assert_eq!(fs::read(raw_side).unwrap(), [1, 18]);
    assert!(a.recover_offer(&t.snapshot).is_none());

    // A second case leaves only the RAW's sidecar in the bin. Its image returned before
    // the blocked sidecar, and then left the folder again before the retry.
    let (t, a, _) = fixture(&[0, 1], true);
    let owner = t.folder(1);
    let raw = owner.join("00000.dng");
    let side = falcon_decode::sidecar_path_for(&raw, true);
    let parked = owner.join("returned-raw-away");
    let stamp = delete_all(&a, &t).stamp.unwrap();
    fs::write(&side, b"new sidecar").unwrap();
    let first = recover(&a, &t, stamp);
    assert_eq!(first.folders[owner].returned, 3);
    assert_eq!(fs::read(&side).unwrap(), b"new sidecar");
    fs::remove_file(&side).unwrap();
    fs::rename(&raw, &parked).unwrap();
    let no_owner = recover(&a, &t, stamp);
    assert_eq!(no_owner.folders[owner].returned, 0);
    assert_eq!(no_owner.stamp, Some(stamp));
    assert!(!side.exists());
    fs::write(&raw, b"new RAW").unwrap();
    let other_owner = recover(&a, &t, stamp);
    assert_eq!(other_owner.folders[owner].returned, 0);
    assert_eq!(other_owner.stamp, Some(stamp));
    assert!(!side.exists());
    fs::remove_file(&raw).unwrap();
    fs::rename(parked, raw).unwrap();
    let reunited = recover(&a, &t, stamp);
    assert_eq!(reunited.folders[owner].returned, 1);
    assert_eq!(fs::read(side).unwrap(), [1, 18]);
    assert!(a.recover_offer(&t.snapshot).is_none());
}

// Falsifier: the dialog counts a missing or replaced original among the files it will send.
#[test]
fn preview_reports_missing_and_changed_before_confirm() {
    let (t, a, _) = fixture(&[0, 1, 1, 1], false);
    fs::remove_file(photo(&t, 1)).unwrap();
    fs::write(photo(&t, 2), b"replacement").unwrap();
    let p = preview(&a, &t, t.keys.clone());
    assert_eq!(
        (
            p.folders[t.folder(1)].missing,
            p.folders[t.folder(1)].bin.files
        ),
        (1, 0)
    );
    assert_eq!(
        (
            p.folders[t.folder(2)].changed,
            p.folders[t.folder(2)].bin.files
        ),
        (1, 0)
    );
    assert_eq!(
        (
            p.folders[t.folder(3)].bin.photos,
            p.folders[t.folder(3)].bin.files
        ),
        (1, 1)
    );
    a.delete(p).unwrap();
    let result = done(&a);
    assert_eq!(result.left_keys_for(&t.snapshot), vec![t.keys[2]]);
    assert_eq!(fs::read(photo(&t, 2)).unwrap(), b"replacement");
    assert_eq!(recover(&a, &t, result.stamp.unwrap()).folders.len(), 1);
}

// Falsifier: recording the planned selection before execution offers the two unstarted groups.
#[test]
fn stop_after_first_folder_remembers_only_the_files_that_left() {
    let (t, mut a, bin) = fixture(&[0, 1, 1, 1], true);
    let cancel = a.cancel.clone();
    a.after_group = Arc::new(move |index| {
        if index == 0 {
            cancel.store(true, Ordering::SeqCst);
        }
    });
    let result = delete_all(&a, &t);
    assert_eq!(bin.receipts.lock().unwrap().len(), 4);
    assert_eq!(result.left_keys_for(&t.snapshot), vec![t.keys[0]]);
    for owner in [2, 3] {
        assert_eq!(result.folders[t.folder(owner)].cancelled, 4);
        assert_eq!(fs::read_dir(t.folder(owner)).unwrap().count(), 4);
    }
    let back = recover(&a, &t, result.stamp.unwrap());
    assert_eq!(back.folders.len(), 1);
    assert_eq!(back.folders[t.folder(1)].returned, 4);
    assert_eq!(fs::read_dir(t.folder(1)).unwrap().count(), 4);
}

// Falsifier: saving all receipts only after a folder returns from the platform loses the
// first completed member on an interruption inside that folder.
#[test]
fn interruption_inside_a_folder_publishes_the_first_receipt_for_recover() {
    let (t, a, bin) = fixture(&[0, 3], false);
    bin.panic_after.store(1, Ordering::Relaxed);
    let sent = delete_all(&a, &t);
    assert!(sent.interrupted);
    assert_eq!(sent.folders[t.folder(1)].bin.files, 1);
    assert_eq!(bin.receipts.lock().unwrap().len(), 1);
    assert_eq!(fs::read_dir(t.folder(1)).unwrap().count(), 2);
    assert_eq!(sent.left_keys_for(&t.snapshot).len(), 1);
    let back = recover(&a, &t, sent.stamp.unwrap());
    assert_eq!(back.folders[t.folder(1)].returned, 1);
    for row in 0..3 {
        assert_eq!(
            fs::read(t.folder(1).join(format!("{row:05}.bmp"))).unwrap(),
            generated_bmp(1, false)
        );
    }
}

// Falsifier: checking a family only before a platform batch, or treating an externally
// missing original as one we sent, lets its rating sidecar travel with the wrong photo.
#[test]
fn final_per_file_check_refuses_swapped_originals_and_their_sidecars() {
    for (hook_on_sidecar, replacement) in [
        (false, Some(b"swapped before send".to_vec())),
        (false, None),
        (true, Some(b"replacement after successful send".to_vec())),
    ] {
        let (t, a, bin) = fixture(&[0, 1], true);
        let raw = t.folder(1).join("00000.dng");
        let side = falcon_decode::sidecar_path_for(&raw, true);
        let trigger = if hook_on_sidecar {
            side.clone()
        } else {
            raw.clone()
        };
        bin.before_send.lock().unwrap().insert(
            trigger,
            BeforeSend {
                target: raw.clone(),
                replacement: replacement.clone(),
            },
        );
        let sent = delete_all(&a, &t);
        assert_eq!(fs::read(&side).unwrap(), [1, 18]);
        assert!(!bin.receipts.lock().unwrap().contains_key(&side));
        assert_eq!(
            bin.receipts.lock().unwrap().contains_key(&raw),
            hook_on_sidecar
        );
        assert_eq!(fs::read(&raw).ok(), replacement);
        if hook_on_sidecar {
            fs::remove_file(&raw).unwrap();
        }
        if let Some(stamp) = sent.stamp {
            recover(&a, &t, stamp);
        }
    }
}

// Falsifier: overwriting or dropping an occupied claim displaces the newer bytes or loses the retry.
#[test]
fn occupied_original_remains_identifiable_for_recover_retry() {
    let (t, a, _) = fixture(&[0, 1, 1], false);
    let stamp = delete_all(&a, &t).stamp.unwrap();
    fs::write(photo(&t, 1), b"new occupant").unwrap();
    let back = recover(&a, &t, stamp);
    assert_eq!(back.folders[t.folder(1)].occupied, 1);
    assert_eq!(back.folders[t.folder(2)].returned, 1);
    assert_eq!(fs::read(photo(&t, 1)).unwrap(), b"new occupant");
    assert_eq!(fs::read(photo(&t, 2)).unwrap(), generated_bmp(2, false));
    assert_eq!(back.stamp, Some(stamp));
    fs::remove_file(photo(&t, 1)).unwrap();
    let retry = recover(&a, &t, stamp);
    assert_eq!(retry.folders.len(), 1);
    assert_eq!(retry.folders[t.folder(1)].returned, 1);
    assert_eq!(fs::read(photo(&t, 1)).unwrap(), generated_bmp(1, false));
    assert!(a.recover_offer(&t.snapshot).is_none());
}

// Falsifier: a stale bin receipt blocks the rest or is counted as an occupied, retryable original.
#[test]
fn missing_bin_receipt_is_reported_per_folder_while_the_rest_return() {
    let (t, a, bin) = fixture(&[0, 1, 1], false);
    let stamp = delete_all(&a, &t).stamp.unwrap();
    let missing = bin.receipts.lock().unwrap()[&photo(&t, 1)].clone();
    fs::remove_file(missing).unwrap();
    let back = recover(&a, &t, stamp);
    assert_eq!(back.folders[t.folder(1)].not_in_bin, 1);
    assert_eq!(back.folders[t.folder(2)].returned, 1);
    assert!(!photo(&t, 1).exists());
    assert_eq!(fs::read(photo(&t, 2)).unwrap(), generated_bmp(2, false));
    assert!(back.stamp.is_none());
    assert!(a.recover_offer(&t.snapshot).is_none());
}

// Falsifier: comparing just the stamp, the root or numeric folder slots restores out of scope.
#[test]
fn unrelated_and_narrowed_library_can_neither_offer_nor_start_recover() {
    let (t, a, _) = fixture(&[0, 1, 1], false);
    let stamp = delete_all(&a, &t).stamp.unwrap();
    let other = Tree::small(&[0, 1, 1], false);
    let mut narrower = t.snapshot.clone();
    Arc::make_mut(&mut narrower).included_folders.remove(&2);
    for forbidden in [other.snapshot.clone(), narrower] {
        assert!(a.recover_offer(&forbidden).is_none());
        assert_eq!(a.recover(forbidden, stamp), Err(SubmitError::OutsideScope));
    }
    assert!(!photo(&t, 1).exists() && !photo(&t, 2).exists());
    assert_eq!(recover(&a, &t, stamp).folders.len(), 2);
}

// Falsifier: a newly launched process offers the previous session's Delete, or quit
// puts files back on disk. The child opens the same two generated owners and looks.
#[test]
fn restart_keeps_the_files_away_and_ends_the_recover_offer() {
    const FIXTURE: &str = "FALCON_DELETE52_RESTART_FIXTURE";
    if let Some(dir) = std::env::var_os(FIXTURE) {
        let dir = PathBuf::from(dir);
        assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
        assert!(dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("falcon-files-"));
        let mut snapshot = crate::library_open::tests::snapshot(vec![0, 0]);
        let live = Arc::make_mut(&mut snapshot);
        let base_history = support::FileHistory::default();
        for owner in 0..=2 {
            let path = if owner == 0 {
                dir.clone()
            } else {
                dir.join(format!("{owner:03}"))
            };
            let shots = falcon_decode::scan_folder(&path).unwrap();
            assert!(shots.is_empty());
            let mut node = Node::saving_fixture(owner, path.clone(), &shots);
            node.parent = (owner != 0).then_some(0);
            live.folders.insert(owner, node);
            live.included_folders.insert(owner);
            assert!(base_history.delete_arm(&path.to_string_lossy()).is_none());
        }
        let _installed = install(
            FileQueue::new(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Rc::new(|_, _| {}),
        );
        assert!(actions().unwrap().recover_offer(&snapshot).is_none());
        let mut saved: Vec<_> = fs::read_dir(dir.join("bin-double"))
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .collect();
        let mut expected = vec![generated_bmp(1, false), generated_bmp(2, false)];
        saved.sort();
        expected.sort();
        assert_eq!(saved, expected);
        return;
    }
    let (t, a, _bin) = fixture(&[0, 1, 1], false);
    let deleted = delete_all(&a, &t);
    assert_eq!(Some(deleted.stamp.unwrap()), a.recover_offer(&t.snapshot));
    drop(a);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "library_files::tests::delete_tests::restart_keeps_the_files_away_and_ends_the_recover_offer"])
        .env(FIXTURE, &t.dir)
        .output().unwrap();
    assert!(
        child.status.success(),
        "fresh process verifies bytes and offers"
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
}

#[cfg(windows)]
#[path = "delete_measure.rs"]
mod measure;

#[path = "empty_tests.rs"]
mod empty_tests;

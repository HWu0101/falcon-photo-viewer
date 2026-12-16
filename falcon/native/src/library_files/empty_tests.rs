use super::*;

fn preview(a: &FileActions, t: &Tree) -> empty::EmptyRejectedPlan {
    a.prepare_empty_rejected(t.publications.scope(&t.snapshot))
        .unwrap()
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
}

pub(super) fn finish(
    a: &FileActions,
    plan: empty::EmptyRejectedPlan,
) -> empty::EmptyRejectedResult {
    a.empty_rejected(plan).unwrap();
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = a.take_empty_rejected_result() {
            return result;
        }
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn empty_rejected_uses_the_shown_subset_and_retires_only_that_move_part() {
    let (t, mut a, _) = fixture(&[0, 1, 1], false);
    let retired = Rc::new(RefCell::new(Vec::new()));
    a.retire_photo_moves = {
        let retired = retired.clone();
        Rc::new(move |dir, through| retired.borrow_mut().push((dir.to_owned(), through)))
    };
    let stamp = t.moved(&a).stamp.unwrap();
    let plan = preview(&a, &t);
    assert!(plan.asks());
    assert_eq!(plan.folders().len(), 2);
    assert!(plan.not_counted().is_empty());
    let dir = t.folder(1);
    let shown = &plan.folders()[dir];
    assert_eq!(shown.files, 1);
    assert_eq!(shown.bin, 1);
    assert_eq!(shown.bytes, generated_bmp(1, false).len() as u64);
    let rejected = dir.join("Rejected");
    let late = rejected.join("later");
    fs::write(&late, [22]).unwrap();
    let plan = plan.after_confirmation(|folder, _| folder == dir);
    let result = finish(&a, plan);
    assert_eq!(result.folders.len(), 1);
    assert_eq!(result.folders[dir].bin, 1);
    assert_eq!(result.folders[dir].bin_without_receipt, 0);
    assert!(late.exists());
    assert_eq!(result.rereads_for(&t.snapshot), &[dir]);
    assert_eq!(&*retired.borrow(), &[(dir.to_owned(), stamp)]);
    assert_eq!(a.offer(&t.snapshot), Some(stamp));
    a.undo_move(t.snapshot.clone(), stamp).unwrap();
    let undo = wait(&a);
    assert_eq!(undo.folders.len(), 1);
    assert_eq!(undo.folders[t.folder(2)].completed, 1);
    assert_eq!(a.offer(&t.snapshot), None);
}

#[test]
fn addendum58_o6_move_after_count_keeps_both_views_undo_boundary() {
    let (t, mut a, _) = fixture(&[2], false);
    let retired = Rc::new(Cell::new(None));
    a.retire_photo_moves = {
        let retired = retired.clone();
        Rc::new(move |_, through| retired.set(Some(through)))
    };
    a.move_rejected(t.selection(&t.keys[..1])).unwrap();
    let counted = wait(&a).stamp.unwrap();
    let plan = preview(&a, &t);
    a.move_rejected(t.selection(&t.keys[1..])).unwrap();
    let later = wait(&a).stamp.unwrap();
    let report = finish(&a, plan.after_confirmation(|_, _| true));
    assert_eq!(report.folders[t.folder(0)].bin, 1);
    assert_eq!((retired.get(), a.offer(&t.snapshot)), (Some(counted), Some(later)));
    a.undo_move(t.snapshot.clone(), later).unwrap();
    assert_eq!(wait(&a).folders[t.folder(0)].completed, 1);
    assert_eq!(a.offer(&t.snapshot), None);
}

#[test]
fn empty_rejected_permanent_route_requires_the_counted_confirmation() {
    let (t, a, bin) = fixture(&[1], false);
    let dir = t.folder(0);
    t.moved(&a);
    bin.for_good.lock().unwrap().insert(dir.to_owned());
    let plan = preview(&a, &t);
    assert!(plan.asks() && plan.folders()[dir].drive_asks);
    assert_eq!(
        plan.folders()[dir].for_good,
        usize::from(support::HAS_FOR_GOOD_ROUTE)
    );
    assert_eq!(
        a.empty_rejected(plan),
        Err(SubmitError::ConfirmationRequired)
    );
    assert!(a.take_empty_rejected_result().is_none());
    let report = finish(&a, preview(&a, &t).after_confirmation(|_, _| true));
    assert_eq!(
        report.folders[dir].for_good,
        usize::from(support::HAS_FOR_GOOD_ROUTE)
    );
    assert_eq!(a.offer(&t.snapshot), None);
}

/// Only the metadata answer and the platform receipt are varied. File content is never
/// passed to the counter. A blocked attribute read stands in for a drive that does not answer.
struct ProbeBin {
    bin: Arc<TestBin>,
    cloud: PathBuf,
    unblock: Option<Arc<(Mutex<bool>, std::sync::Condvar)>>,
}
impl DeleteIo for ProbeBin {
    fn drive_asks(&self, dir: &Path) -> bool {
        self.bin.drive_asks(dir)
    }
    fn empty_identity(&self, p: &Path) -> Result<delete::Identity, delete::DeleteIssue> {
        let mut identity = self.bin.empty_identity(p)?;
        if p == self.cloud {
            if let Some(gate) = &self.unblock {
                let (lock, cv) = gate.as_ref();
                let _guard = cv.wait_while(lock.lock().unwrap(), |open| !*open).unwrap();
            }
            identity.cloud = true;
        }
        Ok(identity)
    }
    fn recycle_each(
        &self,
        paths: &[PathBuf],
        verify: &(dyn Fn(&Path) -> bool + Sync),
        record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
    ) {
        self.bin
            .recycle_each(paths, verify, &mut |p, _| record(p, None));
    }
}

#[test]
fn empty_rejected_cloud_and_timeout_are_reported_without_reading_content() {
    let (t, mut a, bin) = fixture(&[0, 0, 0], false);
    let dir = t.folder(1);
    let rejected = dir.join("Rejected");
    fs::create_dir(&rejected).unwrap();
    let path = rejected.join("item");
    fs::write(&path, [17; 37]).unwrap();
    fs::create_dir(t.folder(2).join("Rejected")).unwrap();
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    a.delete_io = Arc::new(ProbeBin {
        bin,
        cloud: path.clone(),
        unblock: Some(gate.clone()),
    });
    // Only the deliberately blocked folder is subject to the short test deadline.
    // A loaded full-suite run can delay even a healthy directory's metadata read.
    let mut blocked = t.snapshot.clone();
    Arc::make_mut(&mut blocked)
        .included_folders
        .retain(|&ix| ix == 1);
    let plan = a
        .count_empty(t.publications.scope(&blocked), Duration::from_millis(100))
        .unwrap()
        .recv_timeout(Duration::from_secs(30));
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    let plan = plan.unwrap();
    assert!(plan.folders().is_empty());
    assert_eq!(plan.not_counted(), &[dir]);
    let plan = preview(&a, &t);
    assert_eq!(plan.folders().len(), 1);
    let row = &plan.folders()[dir];
    assert_eq!((row.files, row.bytes, row.cloud), (1, 37, 1));
    assert_eq!(row.for_good, usize::from(support::HAS_FOR_GOOD_ROUTE));
    assert!(path.exists());
}

#[test]
fn empty_rejected_rechecks_at_send_and_counts_departures_without_receipts() {
    let (t, mut a, bin) = fixture(&[0], false);
    let dir = t.folder(0);
    let rejected = dir.join("Rejected");
    fs::create_dir(&rejected).unwrap();
    let paths: Vec<_> = (0..4).map(|i| rejected.join(i.to_string())).collect();
    for path in &paths {
        fs::write(path, [1]).unwrap();
    }
    fs::create_dir(rejected.join("nested")).unwrap();
    bin.before_send.lock().unwrap().insert(
        paths[0].clone(),
        BeforeSend {
            target: paths[0].clone(),
            replacement: Some(vec![3; 7]),
        },
    );
    bin.refuse.lock().unwrap().insert(paths[1].clone());
    a.delete_io = Arc::new(ProbeBin {
        bin,
        cloud: PathBuf::new(),
        unblock: None,
    });
    let plan = preview(&a, &t);
    assert_eq!(plan.folders()[dir].files, 4);
    fs::remove_file(&paths[2]).unwrap();
    let report = finish(&a, plan.after_confirmation(|_, _| true));
    let row = &report.folders[dir];
    assert_eq!(
        (row.changed, row.refused, row.bin, row.bin_without_receipt),
        (2, 1, 1, 1)
    );
    assert_eq!(fs::read(&paths[0]).unwrap().len(), 7);
    assert!(paths[1].exists());
    assert!(rejected.join("nested").is_dir());
    assert_eq!(a.recover_offer(&t.snapshot), None);
}

#[test]
fn empty_rejected_cancelled_files_keep_move_history_and_make_no_reread() {
    let (t, mut a, _) = fixture(&[1], false);
    let stamp = t.moved(&a).stamp.unwrap();
    let cancel = a.cancel.clone();
    a.writer_ready = Arc::new(move |_| {
        cancel.store(true, Ordering::SeqCst);
        true
    });
    let report = finish(&a, preview(&a, &t).after_confirmation(|_, _| true));
    assert_eq!(report.folders[t.folder(0)].cancelled, 1);
    assert!(report.rereads_for(&t.snapshot).is_empty());
    assert_eq!(a.offer(&t.snapshot), Some(stamp));
}

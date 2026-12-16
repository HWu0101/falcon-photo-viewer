use super::*;
use crate::{
    library_saving::rotations::{self, Action, FolderIssue, RotationResult},
    roll_model::{managed_turns, FixturePublications},
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Instant,
};
mod stamps;

mod photo_rebase;

struct Rig {
    tree: Tree,
    shown: Arc<crate::roll_model::RollSnapshot>,
    pubs: FixturePublications,
    manager: Rc<RefCell<LibrarySaving>>,
}

impl Rig {
    fn new() -> Self {
        let parent = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let tree = Tree::new(&parent, &[1, 2]);
        let manager = Rc::new(RefCell::new(saving()));
        manager.borrow_mut().rotation_recovery = Some(tree.root.join("checkpoints"));
        for (&ix, node) in &tree.folders {
            for row in 0..node.record.len() {
                let shot = node.record.shot(&node.path, row);
                fs::write(shot.jpg.unwrap(), []).unwrap();
                let mut s = manager.borrow_mut();
                let live = s.acquire(node).unwrap();
                live.session.set_turn(tree.name(ix, row), 1);
                s.dirty.insert(node.record.folder);
            }
        }
        manager
            .borrow_mut()
            .flush_dirty(support::enqueue_library_review);
        let shown = Arc::new(tree.shown.clone());
        Self {
            tree,
            shown,
            pubs: Default::default(),
            manager,
        }
    }

    fn plan(&self, cloud: Arc<dyn Fn(&Path) -> bool + Send + Sync>) -> rotations::RotationPlan {
        rotations::prepare_with(&self.manager.borrow(), self.pubs.scope(&self.shown), cloud)
            .unwrap()
            .recv()
            .unwrap()
    }

    fn side(&self, ix: u32, row: usize) -> PathBuf {
        falcon_decode::sidecar_path_for(
            self.shown.folders[&ix]
                .record
                .shot(self.tree.dir(ix), row)
                .jpg
                .as_ref()
                .unwrap(),
            false,
        )
    }

    fn reopen(&mut self) {
        let mut manager = saving();
        manager.rotation_recovery = Some(self.tree.root.join("checkpoints"));
        self.manager = Rc::new(RefCell::new(manager));
    }
}

fn finish(mut job: rotations::RotationJob) -> RotationResult {
    let until = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(result) = job.poll() {
            return result;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
}

fn local(_: &Path) -> bool {
    false
}
const LOCAL: Action = Action::Apply {
    download_counted: false,
};

fn quit_with_stalled_worker(finish_job: impl FnOnce(rotations::RotationJob) + Send + 'static) {
    let (release_worker, wait_for_release) = mpsc::channel::<()>();
    let (finished, outcome) = mpsc::channel();
    let quit = std::thread::spawn(move || {
        let rig = Rig::new();
        let (stalled, wait_for_stall) = mpsc::channel();
        let job = rig
            .plan(Arc::new(local))
            .start(&rig.manager, LOCAL, Arc::default(), Arc::new(local), move |_| {
                // This hook runs only after the worker has posted the completed write.
                let _ = stalled.send(());
                let _ = wait_for_release.recv();
            })
            .unwrap();
        wait_for_stall.recv_timeout(Duration::from_secs(5)).unwrap();

        let started = Instant::now();
        finish_job(job);
        let elapsed = started.elapsed();
        assert!(!rig.manager.borrow().rotation_running);
        assert!(rig.manager.borrow().rotation_folders.is_empty());
        assert!(rig.side(0, 0).is_file());
        assert!(rig.tree.saved(0).rotations.is_empty());
        assert_eq!(rig.tree.saved(1).rotations.len(), 2);
        drop(rig);
        let _ = finished.send(elapsed);
    });

    let observed = outcome.recv_timeout(Duration::from_secs(20));
    drop(release_worker);
    if observed == Err(mpsc::RecvTimeoutError::Timeout) {
        // Let the fixture clean up even on the old, unbounded implementation.
        let _ = outcome.recv_timeout(Duration::from_secs(5));
        panic!("Library rotation quit exceeded the 20-second test guard");
    }
    quit.join().unwrap();
    assert!(observed.unwrap() < Duration::from_secs(12));
}

#[test]
fn stalled_worker_cancel_and_finish_returns_partial_result() {
    quit_with_stalled_worker(|job| {
        let result = job.cancel_and_finish().unwrap();
        assert!(result.cancelled);
        assert!(result.worker_timed_out);
        assert_eq!(result.completed.len(), 1);
    });
}

#[test]
fn stalled_worker_drop_releases_its_folders() {
    quit_with_stalled_worker(drop);
}

#[test]
fn interrupted_apply_reopens_with_only_the_unwritten_identity_pending() {
    let mut rig = Rig::new();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let _journal = managed_turns::listen(move |folder, name, value| {
        captured.lock().unwrap().push((folder, name, value))
    });
    let plan = rig.plan(Arc::new(local));
    assert_eq!(plan.folders().map(|(_, n)| n.photos).sum::<usize>(), 3);
    assert_eq!(plan.folders().map(|(_, n)| n.sidecars).sum::<usize>(), 3);
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let written = AtomicUsize::new(0);
    let job = plan
        .start(&rig.manager, LOCAL, cancel, Arc::new(local), move |_| {
            if written.fetch_add(1, Ordering::Relaxed) + 1 == 2 {
                stop.store(true, Ordering::Release);
            }
        })
        .unwrap();
    let result = finish(job);
    assert!(result.cancelled && result.writer_confirmed);
    assert!(!result.worker_timed_out);
    assert!(result.save_failures.is_empty());
    assert_eq!(result.completed.len(), 2);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, _, t)| *t == 0)
            .count(),
        2
    );
    assert!(rig.tree.saved(0).rotations.is_empty());
    assert_eq!(rig.tree.saved(1).rotations.len(), 1);
    let first = fs::read(rig.side(0, 0)).unwrap();
    let second = fs::read(rig.side(1, 0)).unwrap();
    // Reopen both editing sessions from disk; only the unfinished photo runs.
    rig.reopen();
    let again = finish(
        rig.plan(Arc::new(local))
            .run(&rig.manager, LOCAL, Arc::default())
            .unwrap(),
    );
    assert_eq!(again.completed.len(), 1);
    assert!(rig.tree.saved(1).rotations.is_empty());
    assert!(
        fs::read(rig.side(0, 0)).unwrap() == first && fs::read(rig.side(1, 0)).unwrap() == second
    );
    assert_eq!(rig.plan(Arc::new(local)).folders().count(), 0);
}

#[test]
fn counted_cloud_files_need_agreement_and_a_new_placeholder_is_skipped() {
    let rig = Rig::new();
    let source = rig.shown.folders[&0]
        .record
        .shot(rig.tree.dir(0), 0)
        .jpg
        .unwrap();
    let cloud: Arc<dyn Fn(&Path) -> bool + Send + Sync> = Arc::new(move |p| p == source);
    let single = |plan: rotations::RotationPlan| plan.select(|dir, _| dir == rig.tree.dir(0));
    let plan = single(rig.plan(cloud.clone()));
    assert_eq!(plan.folders().next().unwrap().1.online_only, 1);
    let skipped = finish(
        plan.start(&rig.manager, LOCAL, Arc::default(), cloud.clone(), |_| {})
            .unwrap(),
    );
    assert_eq!(
        (skipped.skipped_cloud[0].1, skipped.completed.len()),
        (1, 0)
    );
    assert!(!rig.side(0, 0).exists());
    let yes = Action::Apply {
        download_counted: true,
    };
    let late = finish(
        single(rig.plan(Arc::new(local)))
            .start(&rig.manager, yes, Arc::default(), cloud.clone(), |_| {})
            .unwrap(),
    );
    assert_eq!((late.skipped_cloud[0].1, late.completed.len()), (1, 0));
    let agreed = finish(
        single(rig.plan(cloud.clone()))
            .start(&rig.manager, yes, Arc::default(), cloud, |_| {})
            .unwrap(),
    );
    assert_eq!(agreed.completed.len(), 1);
    assert!(rig.side(0, 0).is_file() && !rig.side(1, 0).exists());
}

#[test]
fn discard_only_the_counted_subset_and_report_waiting_folders() {
    let rig = Rig::new();
    let held = rig.tree.dir(1);
    support::note_review_load(
        held,
        support::ReviewLoad::Unresolved(support::ReviewUnreadable::ReadError),
    );
    let plan = rig.plan(Arc::new(local));
    assert!(plan.issues.get(held) == Some(&FolderIssue::Waiting));
    assert_eq!(plan.folders().count(), 1);
    let updates = Arc::new(AtomicUsize::new(0));
    let seen = updates.clone();
    let _journal = managed_turns::listen(move |_, _, turns| {
        if turns == 0 {
            seen.fetch_add(1, Ordering::Relaxed);
        }
    });
    let outcome = finish(
        plan.run(&rig.manager, Action::Discard, Arc::default())
            .unwrap(),
    );
    assert_eq!(outcome.completed.len(), 1);
    assert_eq!(updates.load(Ordering::Relaxed), 1);
    assert!(outcome.completed.iter().all(|(_, base)| base.is_none()));
    assert!(rig.tree.saved(0).rotations.is_empty());
    assert_eq!(rig.tree.saved(1).rotations.len(), 2);
    assert!(!rig.side(0, 0).exists());
    support::note_review_load(held, support::ReviewLoad::Loaded);
}

#[test]
fn counted_embedded_patch_and_paired_sidecar_survive_partner_failure_and_retry() {
    let mut rig = Rig::new();
    let node = &rig.shown.folders[&0];
    let mut shot = node.record.shot(&node.path, 0);
    let jpeg = shot.jpg.as_ref().unwrap().with_extension("jpg");
    let raw = jpeg.with_extension("dng");
    let mut original = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    // Generated TIFF header and a single IFD0 SHORT orientation (one clockwise turn).
    original.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    let value = original.len();
    original.extend_from_slice(&[6, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
    fs::write(&jpeg, &original).unwrap();
    fs::write(&raw, []).unwrap();
    let side = falcon_decode::sidecar_path_for(&raw, true);
    fs::write(&side, b"unrecognised").unwrap();
    shot.jpg = Some(jpeg.clone());
    shot.raw = Some(raw.clone());
    shot.has_raw = true;
    shot.kind = falcon_decode::SrcKind::Jpeg;
    let replacement = Node::saving_fixture(0, (*node.path).clone(), &[shot]);
    Arc::make_mut(&mut rig.shown).folders.insert(0, replacement);
    rig.reopen();
    let subset = |p: rotations::RotationPlan| p.select(|d, _| d == rig.tree.dir(0));
    let counted = subset(rig.plan(Arc::new(local)));
    let n = counted.folders().next().unwrap().1;
    assert_eq!((n.file_patches, n.sidecars, n.unknown_targets), (1, 1, 0));
    let failed = finish(counted.run(&rig.manager, LOCAL, Arc::default()).unwrap());
    assert_eq!((failed.failed.len(), failed.completed.len()), (1, 0));
    assert!(fs::read(&jpeg).unwrap() == original);
    assert_eq!(rig.tree.saved(0).rotations.len(), 1);
    fs::remove_file(&side).unwrap();
    let retried = finish(
        subset(rig.plan(Arc::new(local)))
            .run(&rig.manager, LOCAL, Arc::default())
            .unwrap(),
    );
    assert_eq!(retried.completed.len(), 1);
    original[value] = 3;
    assert!(fs::read(&jpeg).unwrap() == original);
    assert_eq!(falcon_decode::sidecar_orientation(&raw, true), Some(6));
    assert!(rig.tree.saved(0).rotations.is_empty());
}

#[test]
fn a_failed_checkpoint_retains_the_rebased_session_until_the_writer_can_retry() {
    let mut rig = Rig::new();
    let target = support::review_write_target(rig.tree.dir(0));
    let backup = target.with_extension("held");
    let disk = target.clone();
    let keep = backup.clone();
    let plan = rig
        .plan(Arc::new(local))
        .select(|d, _| d == rig.tree.dir(0));
    let job = plan
        .start(
            &rig.manager,
            LOCAL,
            Arc::default(),
            Arc::new(local),
            move |_| {
                fs::rename(&disk, &keep).unwrap();
                fs::create_dir(&disk).unwrap();
            },
        )
        .unwrap();
    // Let the real write finish and the generated review target become unreadable before drain.
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !target.is_dir() {
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    let result = finish(job);
    assert_eq!(result.completed.len(), 1);
    assert!(result.save_failures.contains(rig.tree.dir(0)));
    let once = fs::read(rig.side(0, 0)).unwrap();
    fs::remove_dir(&target).unwrap();
    fs::rename(&backup, &target).unwrap();
    let retained = rig.manager.clone();
    rig.reopen();
    // The old review file still owes this turn. A new manager must refuse the pending
    // identity based on the local checkpoint and leave its existing sidecar untouched.
    support::note_review_load(rig.tree.dir(0), support::ReviewLoad::Loaded);
    let reopened = rig
        .plan(Arc::new(local))
        .select(|d, _| d == rig.tree.dir(0));
    let blocked = finish(reopened.run(&rig.manager, LOCAL, Arc::default()).unwrap());
    assert!(blocked.completed.is_empty());
    assert_eq!(blocked.needs_inspection.len(), 1);
    assert!(fs::read(rig.side(0, 0)).unwrap() == once);
    rig.manager = retained;
    rig.manager
        .borrow_mut()
        .flush_dirty(support::enqueue_library_review);
    assert!(rig.tree.saved(0).rotations.is_empty());
    let retry = rig
        .plan(Arc::new(local))
        .select(|d, _| d == rig.tree.dir(0));
    assert_eq!(retry.folders().count(), 0);
    assert!(fs::read(rig.side(0, 0)).unwrap() == once);
}

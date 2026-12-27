use super::*;
use crate::support::WriteMsg;
use std::{io, sync::mpsc, time::Instant};

#[path = "library_marks_rating_journal_tests.rs"]
mod journal_tests;
#[path = "library_marks_rating_startup_tests.rs"]
mod startup_tests;

fn pair_members(tree: &mut Tree) {
    let mut sequence = 0;
    let nodes = tree
        .folders
        .values()
        .map(|node| {
            let mut shots = node.record.shots(&node.path);
            for shot in &mut shots {
                shot.jpg = Some(node.path.join(&shot.name).with_extension("jpg"));
                shot.kind = falcon_decode::SrcKind::Jpeg;
                if sequence % 100 != 99 {
                    shot.raw = Some(node.path.join(&shot.name).with_extension("dng"));
                    shot.has_raw = true;
                    shot.cloud_placeholder = sequence == 0;
                }
                sequence += 1;
                for member in shot.raw.iter().chain(&shot.jpg) {
                    fs::write(member, []).unwrap();
                }
            }
            (
                node.ix,
                Node::saving_fixture(node.ix, node.path.as_ref().clone(), &shots),
            )
        })
        .collect();
    tree.shown = crate::roll_model::RollSnapshot::mark_fixture(nodes);
}

fn recording(rig: &Rig, tree: &Tree, enabled: bool) -> (mpsc::Receiver<WriteMsg>, PathBuf) {
    let root = tree.root.join("journal");
    let journal = root.clone();
    let (tx, rx) = mpsc::channel();
    rig._saving.borrow_mut().sync_ratings(
        move || enabled,
        move |dir, bytes, changes| {
            support::submit_rated_via(Some(&tx), journal.clone(), dir, bytes, changes)
        },
    );
    (rx, root)
}

fn run(
    messages: impl IntoIterator<Item = WriteMsg>,
    sink: impl FnMut(&Path, u8) -> io::Result<()>,
) {
    let (tx, rx) = mpsc::channel();
    for msg in messages {
        tx.send(msg).unwrap();
    }
    drop(tx);
    support::writer_loop(
        rx,
        support::write_atomic,
        sink,
        |_, _, _| panic!("review write failed"),
        support::review_write_target,
        |_, _, _| {},
    );
}
fn write_sidecar(path: &Path, stars: u8) -> io::Result<()> {
    falcon_decode::write_xmp_rating_sidecar(path, stars)
        .map(|_| ())
        .map_err(|e| io::Error::other(e.to_string()))
}
fn check(tree: &Tree, stars: [u8; 2]) {
    for (ix, expected) in stars.into_iter().enumerate() {
        let node = &tree.folders[&(ix as u32)];
        let shot = node.record.shot(&node.path, 0);
        for (member, raw) in [(shot.raw.unwrap(), true), (shot.jpg.unwrap(), false)] {
            let side = falcon_decode::sidecar_path_for(&member, raw);
            assert_eq!(fs::metadata(&member).unwrap().len(), 0, "only the sidecar receives bytes");
            assert!(falcon_decode::sidecar_rating(&side).is_some_and(|s| s == expected.to_string()));
        }
    }
}

#[test]
fn handoff58_a1_recovered_journals_leave_an_ordinary_close_immediate() {
    // Close state is process-wide. Exercise a fresh photo-view process even in the full suite.
    const CHILD: &str = "FALCON_TEST_58_A1_RECOVERED_CLOSE";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("handoff58_a1_recovered_journals_leave_an_ordinary_close_immediate")
            .env(CHILD, "1")
            .output().unwrap();
        assert!(output.status.success(), "recovered journal changed the ordinary close");
        return;
    }
    let tree = Tree::new(&[1, 1]);
    let journals = tree.root.join("journal");
    fs::create_dir(&journals).unwrap();
    for ix in 0..2 {
        let dir = tree.dir(ix);
        let shot = tree.folders[&ix].record.shot(dir, 0);
        let member = shot.jpg.unwrap();
        fs::write(&member, []).unwrap();
        let changes = serde_json::json!({ (shot.name.clone()): {
            "stars": 3, "raw": null, "finished": member.file_name().unwrap().to_str().unwrap()
        } });
        fs::write(journals.join(format!("{ix}.pending")),
            serde_json::to_vec(&serde_json::json!({ "dir": dir, "changes": changes })).unwrap()).unwrap();
        let review = serde_json::json!({ "photos": { (shot.name): { "rating": 3 } } });
        fs::write(support::review_write_target(dir), serde_json::to_vec(&review).unwrap()).unwrap();
    }
    fs::rename(tree.dir(1), tree.root.join("relocated")).unwrap();
    let mut attempted = 0;
    run([WriteMsg::RecoverLibraryRatings(journals.clone())], |_, _| {
        attempted += 1;
        Err(io::Error::other("sidecar unavailable"))
    });
    assert!(attempted > 0);
    assert!(!crate::library_persistence::state(false).defer_close(&Cell::new(false)));
    assert_eq!(crate::library_persistence::state(true).outstanding(), 0);
    assert!(!crate::library_notices::failed_folders().iter().any(|d| d == tree.dir(0)));
    assert!(journals.join("0.pending").exists());
    assert!(!journals.join("1.pending").exists());
    super::handoff58_ratings_ordinary_recording();
}

#[test]
fn handoff58_ratings_group_undo_redo_and_same_name() {
    let mut tree = Tree::new(&[1, 1]);
    pair_members(&mut tree);
    let rig = Rig::new();
    let (rx, _) = recording(&rig, &tree, true);
    let keys = [key(0, 0), key(1, 0)];
    rig._saving
        .borrow_mut()
        .mark_one(tree.fixture_photo(keys[0]), LibraryMark::Rating(2))
        .unwrap()
        .unwrap();
    crate::library_persistence::flush_ratings(&[tree.dir(0).to_owned()]);
    run(rx.try_iter(), write_sidecar);
    rig.mark(&tree, &keys, &[LibraryMark::Rating(4)], "Rating");
    rig.save();
    run(rx.try_iter(), write_sidecar);
    check(&tree, [4, 4]);
    assert!(step(true, &tree, &tree.locate()).unwrap().group);
    rig.save();
    run(rx.try_iter(), write_sidecar);
    check(&tree, [2, 0]);
    assert!(step(false, &tree, &tree.locate()).unwrap().group);
    rig.save();
    run(rx.try_iter(), write_sidecar);
    check(&tree, [4, 4]);
    let (off, _) = recording(&rig, &tree, false);
    rig.mark(&tree, &keys, &[LibraryMark::Rating(1)], "Rating");
    rig.save();
    assert_eq!(off.try_iter().count(), 0);
    check(&tree, [4, 4]);
}

#[test]
fn handoff58_ratings_failed_folder_waits_then_retries_after_handover() {
    let tree = Tree::new(&[1, 1]);
    let rig = Rig::new();
    let (rx, _) = recording(&rig, &tree, true);
    rig.mark(
        &tree,
        &[key(0, 0), key(1, 0)],
        &[LibraryMark::Rating(4)],
        "Rating",
    );
    rig.save();
    let failed_dir = tree.dir(0);
    let member = tree.folders[&0].record.shot(failed_dir, 0).jpg.unwrap();
    fs::write(&member, []).unwrap();
    let messages: Vec<_> = rx.try_iter().collect();
    for ix in 0..2 {
        rig._saving
            .borrow_mut()
            .handover(tree.dir(ix), |d, b| rig.writer.enqueue(d, b))
            .unwrap();
    }
    assert!(crate::library_persistence::state(false).outstanding() > 0);
    let (tx, receiver) = mpsc::channel();
    for message in messages {
        tx.send(message).unwrap()
    }
    let (barrier, ack) = mpsc::channel();
    tx.send(WriteMsg::Barrier(barrier)).unwrap();
    let allow = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            support::writer_loop(
                receiver,
                support::write_atomic,
                |path, stars| {
                    if path.parent() == Some(failed_dir)
                        && !allow.load(std::sync::atomic::Ordering::Acquire)
                    {
                        return Err(io::Error::other("test write refusal"));
                    }
                    write_sidecar(path, stars)
                },
                |_, _, _| panic!("unexpected separate notice"),
                support::review_write_target,
                |_, _, _| {},
            )
        });
        ack.recv().unwrap();
        let failed = crate::library_notices::failed_folders();
        assert!(failed.iter().any(|d| d == failed_dir));
        assert!(!failed.iter().any(|d| d == tree.dir(1)));
        let close = Cell::new(false);
        assert!(crate::library_persistence::state(false).defer_close(&close));
        assert!(!crate::library_persistence::state(false).defer_close(&close));
        allow.store(true, std::sync::atomic::Ordering::Release);
        tx.send(WriteMsg::RetryLibraryRatings(failed_dir.into()))
            .unwrap();
        drop(tx);
    });
    assert!(!crate::library_ratings::outstanding()
        .iter()
        .any(|(d, _)| d == failed_dir));
    assert!(
        falcon_decode::sidecar_rating(&falcon_decode::sidecar_path_for(&member, false)).as_deref()
            == Some("4")
    );
}

#[test]
fn handoff58_ratings_restart_replays_only_still_saved_stars() {
    let tree = Tree::new(&[3]);
    let rig = Rig::new();
    let (rx, journal) = recording(&rig, &tree, true);
    let keys = [key(0, 0), key(0, 1), key(0, 2)];
    let node = &tree.folders[&0];
    for shot in node.record.shots(&node.path).iter().take(2) {
        fs::write(shot.jpg.as_ref().unwrap(), []).unwrap();
    }
    rig.mark(&tree, &keys, &[LibraryMark::Rating(3)], "Rating");
    rig.save();
    let stop = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(rx.try_iter(), |_, _| {
            panic!("simulated process stop after review save")
        })
    }));
    assert!(stop.is_err());
    assert_eq!(tree.saved(0).unwrap().photos.len(), 3);
    assert_eq!(fs::read_dir(&journal).unwrap().count(), 1);
    let sides: Vec<_> = node
        .record
        .shots(&node.path)
        .iter()
        .map(|s| falcon_decode::sidecar_path_for(s.jpg.as_ref().unwrap(), false))
        .collect();
    assert!(sides.iter().all(|p| !p.exists()));
    recording(&rig, &tree, false);
    rig.mark(&tree, &keys[1..2], &[LibraryMark::Rating(1)], "Rating");
    rig.save();
    run(
        [WriteMsg::RecoverLibraryRatings(journal.clone())],
        write_sidecar,
    );
    assert!(falcon_decode::sidecar_rating(&sides[0]).as_deref() == Some("3"));
    assert!(
        !sides[1].exists(),
        "a newer saved edit superseded the old intention"
    );
    assert_eq!(fs::read_dir(&journal).unwrap().count(), 0);
    assert!(
        !sides[2].exists(),
        "a departed member cannot gain an orphan sidecar"
    );
}

#[test]
fn handoff58_ratings_save_time_setting_and_net_change() {
    let tree = Tree::new(&[1]);
    let rig = Rig::new();
    let keys = [key(0, 0)];
    let (rx, _) = recording(&rig, &tree, true);
    rig.mark(&tree, &keys, &[LibraryMark::Rating(4)], "Rating");
    step(true, &tree, &tree.locate()).unwrap();
    rig.save();
    assert_eq!(
        rx.try_iter().count(),
        0,
        "Undo before the save returned to the baseline"
    );
    rig.mark(&tree, &keys, &[LibraryMark::Rating(3)], "Rating");
    let (off, _) = recording(&rig, &tree, false);
    rig.save();
    assert_eq!(off.try_iter().count(), 0);
    rig.mark(&tree, &keys, &[LibraryMark::Rating(1)], "Rating");
    let (on, _) = recording(&rig, &tree, true);
    rig.save();
    let messages: Vec<_> = on.try_iter().collect();
    assert_eq!(messages.len(), 1);
    run(messages, write_sidecar);
}

#[test]
fn handoff58_ratings_busy_writer_keeps_latest_until_a_barrier() {
    let tree = Tree::new(&[2, 2]);
    for node in tree.folders.values() {
        for shot in node.record.shots(&node.path) {
            fs::write(shot.jpg.unwrap(), []).unwrap();
        }
    }
    let rig = Rig::new();
    let (rx, _) = recording(&rig, &tree, true);
    let keys = [key(0, 0), key(0, 1), key(1, 0), key(1, 1)];
    for stars in [2, 4, 1] {
        rig.mark(&tree, &keys, &[LibraryMark::Rating(stars)], "Rating");
        rig.save();
    }
    crate::library_ratings::boundary(|| {});
    rig.mark(&tree, &keys, &[LibraryMark::Rating(5)], "Rating");
    rig.save();
    let messages: Vec<_> = rx.try_iter().collect();
    assert_eq!(
        messages.len(),
        4,
        "one packet per folder in each barrier interval"
    );
    let mut values = Vec::new();
    run(messages, |_, stars| {
        values.push(stars);
        Ok(())
    });
    // Both intervals reached the primary FIFO before the first sidecar turn. Only the
    // latest committed rating for each photo needs a sidecar write.
    assert_eq!(values, [5, 5, 5, 5]);
}

#[test]
#[ignore = "generated 45,000-photo rating writer measurement"]
fn handoff58_ratings_bulk() {
    let mut sizes = vec![500; 82];
    sizes[0] = 5000;
    sizes[81] = 0;
    sizes[1] -= 1;
    sizes[81] += 1;
    fn selection(tree: &Tree) -> crate::roll_model::MarkSelection {
        let mut choice = crate::roll_view::choice::Choice::default();
        assert_eq!(choice.select_all(tree), 45_000);
        tree.chosen_marks(&choice)
    }
    fn rate(selection: &crate::roll_model::MarkSelection, stars: i32) {
        let changed = apply(selection, &[LibraryMark::Rating(stars)]).unwrap();
        assert_eq!(changed.changed.len(), 45_000);
        assert!(record(&changed, "Rating", true).is_some());
    }
    fn submit(rig: &Rig) {
        rig._saving
            .borrow_mut()
            .flush_dirty(|d, b| rig.writer.enqueue(d, b));
    }
    let (base_mark, base_flush) = {
        let mut tree = Tree::new(&sizes);
        pair_members(&mut tree);
        let target = selection(&tree);
        let rig = Rig::new();
        let start = Instant::now();
        rate(&target, 3);
        let mark = start.elapsed();
        let start = Instant::now();
        submit(&rig);
        let flush = start.elapsed();
        rig.writer.run(0);
        (mark, flush)
    };
    let mut tree = Tree::new(&sizes);
    pair_members(&mut tree);
    let rig = Rig::new();
    let (rx, _) = recording(&rig, &tree, true);
    let target = selection(&tree);
    let start = Instant::now();
    rate(&target, 3);
    let mark = start.elapsed();
    let start = Instant::now();
    submit(&rig);
    let flush = start.elapsed();
    let start_repeat = Instant::now();
    for stars in [2, 5] {
        rate(&target, stars);
        submit(&rig);
    }
    let repeat = start_repeat.elapsed();
    let messages: Vec<_> = rx.try_iter().collect();
    let packets = messages.len();
    assert_eq!(packets, 82);
    let mut sides = 0;
    let start = Instant::now();
    run(messages, |_, stars| {
        assert_eq!(stars, 5);
        sides += 1;
        Ok(())
    });
    assert_eq!(sides, 89_550);
    println!("BENCH58 photos=45000 folders=82 packets={packets} sides={sides} base_mark_ms={:.3} base_flush_ms={:.3} mark_ms={:.3} flush_ms={:.3} two_rerates_ms={:.3} worker_ms={:.3}",
        base_mark.as_secs_f64()*1000., base_flush.as_secs_f64()*1000., mark.as_secs_f64()*1000., flush.as_secs_f64()*1000., repeat.as_secs_f64()*1000., start.elapsed().as_secs_f64()*1000.);
}

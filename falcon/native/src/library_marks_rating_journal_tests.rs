use super::*;
use std::time::Duration;

#[test]
fn handoff58_a1_journal_failure_keeps_marks_and_retries_after_an_ordinary_save() {
    let tree = Tree::new(&[1]);
    let rig = Rig::new();
    let (packets, journal) = recording(&rig, &tree, true);
    let dir = tree.dir(0);
    let member = tree.folders[&0].record.shot(dir, 0).jpg.unwrap();
    fs::write(&member, []).unwrap();
    fs::write(&journal, []).unwrap(); // A regular file cannot contain a journal.
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Rating(4)], "Rating");
    rig.save();
    let (tx, rx) = mpsc::channel();
    fn barrier(tx: &mpsc::Sender<WriteMsg>) {
        let (ack, wait) = mpsc::channel();
        tx.send(WriteMsg::Barrier(ack)).unwrap();
        wait.recv().unwrap();
    }
    std::thread::scope(|scope| {
        scope.spawn(move || {
            support::writer_loop(
                rx,
                support::write_atomic,
                write_sidecar,
                |_, _, _| {},
                support::review_write_target,
                |_, _, _| {},
            )
        });
        tx.send(packets.recv().unwrap()).unwrap();
        barrier(&tx);
        let name = tree.name(0, 0);
        let confirmed = support::confirm_folder_writer_channel(&tx, vec![dir.to_owned()], Duration::from_secs(10));
        assert!(tree.saved(0).is_some_and(|s| s.photos[&name].rating == 4));
        assert!(crate::library_ratings::outstanding()
            .iter()
            .any(|(d, failed)| d == dir && *failed));
        let bytes = serde_json::to_vec(&serde_json::json!({
            "photos": { (name.clone()): { "rating": 4, "flag": true } }
        }))
        .unwrap();
        tx.send(WriteMsg::ReviewData {
            dir: dir.to_owned(),
            data: bytes.into(),
            ticket: 0,
            library: false,
        })
        .unwrap();
        barrier(&tx);
        assert!(tree.saved(0).unwrap().photos[&name].flag);
        fs::remove_file(&journal).unwrap();
        tx.send(WriteMsg::RetryLibraryRatings(dir.to_owned()))
            .unwrap();
        barrier(&tx);
        assert!(!crate::library_ratings::outstanding()
            .iter()
            .any(|(d, _)| d == dir));
        assert!(
            falcon_decode::sidecar_rating(&falcon_decode::sidecar_path_for(&member, false))
                .as_deref()
                == Some("4")
        );
        drop(tx);
        assert!(confirmed, "a missing journal has no runnable sidecar pass");
    });
}

#[test]
fn handoff58_a1_without_a_rating_writer_the_review_still_saves() {
    let tree = Tree::new(&[1]);
    let rig = Rig::new();
    let journal = tree.root.join("journal");
    rig._saving.borrow_mut().sync_ratings(
        || true,
        move |dir, bytes, changes| {
            support::submit_rated_via(None, journal.clone(), dir, bytes, changes)
        },
    );
    let dir = tree.dir(0);
    let member = tree.folders[&0].record.shot(dir, 0).jpg.unwrap();
    fs::write(&member, []).unwrap();
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Rating(3)], "Rating");
    rig.save();
    assert!(support::writer_confirmed_for(vec![dir.to_owned()], Duration::from_secs(10)),
        "the inline review finished and there is no writer pass to wait for");
    assert!(tree
        .saved(0)
        .is_some_and(|s| s.photos[&tree.name(0, 0)].rating == 3));
    assert!(crate::library_ratings::outstanding()
        .iter()
        .any(|(d, failed)| d == dir && *failed));
    run(
        [WriteMsg::RetryLibraryRatings(dir.to_owned())],
        write_sidecar,
    );
    assert!(
        falcon_decode::sidecar_rating(&falcon_decode::sidecar_path_for(&member, false)).as_deref()
            == Some("3")
    );
}

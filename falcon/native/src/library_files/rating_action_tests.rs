use super::*;
use crate::library_ratings::{Changes, Writer};
use std::{os::windows::fs::OpenOptionsExt, sync::mpsc};

fn actions_with_blocked_rating(recovered: bool) {
    let tree = Tree::small(&[0, 3, 1], false);
    let journals = tree.dir.join("journals");
    let side = |folder, row| {
        let node = &tree.snapshot.folders[&folder];
        let member = node.record.shot(&node.path, row).jpg.unwrap();
        falcon_decode::sidecar_path_for(&member, false)
    };
    let offline = side(1, 0);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(falcon_decode::FILE_ATTRIBUTE_OFFLINE)
        .open(&offline)
        .unwrap();
    assert!(falcon_decode::metadata_is_cloud_placeholder(
        &fs::metadata(&offline).unwrap()
    ));
    let old = side(1, 1);
    falcon_decode::write_xmp_rating_sidecar(&old, 1).unwrap();

    let (tx, rx) = mpsc::channel();
    // Stop the earlier writer after its durable review and journal, before any sidecar turn.
    let mut earlier = Writer::default();
    for ix in [1, 2] {
        let node = &tree.snapshot.folders[&ix];
        let mut changes = serde_json::Map::new();
        let mut photos = serde_json::Map::new();
        for shot in node.record.shots(&node.path) {
            let member = shot.jpg.unwrap();
            changes.insert(shot.name.clone(), serde_json::json!({
                "stars": 4, "raw": null, "finished": member.file_name().unwrap().to_str().unwrap()
            }));
            photos.insert(shot.name, serde_json::json!({ "rating": 4 }));
        }
        let changes: Changes = serde_json::from_value(changes.into()).unwrap();
        let review = serde_json::to_vec(&serde_json::json!({ "photos": photos })).unwrap();
        if recovered {
            earlier.stage(Some(journals.clone()), (*node.path).clone(), changes, None);
            fs::write(support::review_write_target(&node.path), review).unwrap();
        } else {
            support::submit_rated_via(
                Some(&tx),
                journals.clone(),
                &node.path,
                review,
                Arc::new(changes),
            )
            .unwrap();
        }
    }
    drop(earlier);
    if recovered {
        tx.send(support::WriteMsg::RecoverLibraryRatings(journals.clone()))
            .unwrap();
    }
    let blocked = Arc::new(AtomicBool::new(true));
    let writer_blocked = blocked.clone();
    let unwritable = old.clone();
    let writer = std::thread::spawn(move || {
        support::writer_loop(
            rx,
            support::write_atomic,
            move |path, stars| {
                if path == unwritable && writer_blocked.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                falcon_decode::write_xmp_rating_sidecar(path, stars)
                    .map(|_| ())
                    .map_err(|e| io::Error::other(e.to_string()))
            },
            |_, _, _| {},
            support::review_write_target,
            |_, _, _| {},
        );
    });
    let mut actions = fresh();
    let request = tx.clone();
    actions.writer_ready = Arc::new(move |dirs| {
        support::confirm_folder_writer_channel(&request, dirs, Duration::from_secs(10))
    });
    let check = |result: &FileResult, clouds| {
        assert!(!result.barrier_refused);
        assert_eq!(sum(result, |r| r.completed), 4);
        assert_eq!(sum(result, |r| r.side_completed), 3);
        assert_eq!(sum(result, |r| r.side_cloud), clouds);
        for (source, dest) in result.folders.values().flat_map(|r| &r.pairs) {
            if dest.extension().is_some_and(|ext| ext == "xmp") {
                let expected = if source == &old || dest == &old {
                    "1"
                } else {
                    "4"
                };
                assert_eq!(
                    falcon_decode::sidecar_rating(dest).as_deref(),
                    Some(expected)
                );
            }
        }
    };
    let copied = tree.copy(
        &actions,
        tree.keys.clone(),
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    check(&copied, 1);
    assert_eq!(fs::read_dir(&journals).unwrap().count(), 1);
    assert_eq!(
        crate::library_ratings::outstanding()
            .iter()
            .any(|(d, failed)| d == tree.folder(1) && *failed),
        !recovered
    );
    let moved = tree.moved(&actions);
    check(&moved, 1);
    actions
        .undo_move(tree.snapshot.clone(), moved.stamp.unwrap())
        .unwrap();
    check(&wait(&actions), 0);
    assert!(falcon_decode::metadata_is_cloud_placeholder(
        &fs::metadata(&offline).unwrap()
    ));

    // Leave process-wide retry state clean, and prove the blocked journal survived the actions.
    fs::remove_file(offline).unwrap();
    blocked.store(false, Ordering::Relaxed);
    tx.send(support::WriteMsg::RetryLibraryRatings(
        tree.folder(1).to_owned(),
    ))
    .unwrap();
    drop(actions);
    drop(tx);
    writer.join().unwrap();
    assert_eq!(fs::read_dir(&journals).unwrap().count(), 0);
}

#[test]
fn handoff58_a2_file_actions_with_a_blocked_current_rating() {
    actions_with_blocked_rating(false);
}

#[test]
fn handoff58_a2_file_actions_with_a_blocked_recovered_rating() {
    actions_with_blocked_rating(true);
}

use super::*;

fn interrupt_next_file(actions: &mut FileActions) {
    let armed = AtomicBool::new(true);
    actions.after_moved_file = Arc::new(move || {
        if armed.swap(false, Ordering::Relaxed) {
            panic!("injected worker interruption");
        }
    });
}

#[test]
fn interrupted_move_reports_the_first_file_and_undo_returns_only_that_file() {
    let tree = Tree::small(&[0, 1], true);
    let mut actions = fresh();
    interrupt_next_file(&mut actions);
    let partial = tree.moved(&actions);
    assert!(partial.interrupted);
    let folder = &partial.folders[tree.folder(1)];
    assert_eq!(
        (folder.completed, folder.side_completed, folder.pairs.len()),
        (1, 0, 1)
    );
    assert!(partial.rereads_for(&tree.snapshot) == [tree.folder(1)]);
    let (original, moved) = &folder.pairs[0];
    assert!(!original.exists() && moved.is_file());
    let stamp = partial.stamp.unwrap();
    assert_eq!(actions.offer(&tree.snapshot), Some(stamp));
    actions.undo_move(tree.snapshot.clone(), stamp).unwrap();
    let undo = wait(&actions);
    assert!(!undo.interrupted);
    let returned = &undo.folders[tree.folder(1)];
    assert_eq!(
        (
            returned.completed,
            returned.side_completed,
            returned.pairs.len()
        ),
        (1, 0, 1)
    );
    assert!(returned.pairs[0].0 == *moved && returned.pairs[0].1 == *original);
    assert!(original.is_file() && !moved.exists());
    assert_eq!(fs::read_dir(moved.parent().unwrap()).unwrap().count(), 0);
    assert_eq!(actions.offer(&tree.snapshot), None);
}

#[test]
fn interrupted_undo_reports_the_first_return_and_retries_the_remainder() {
    let tree = Tree::small(&[0, 1], true);
    let mut actions = fresh();
    let moved = tree.moved(&actions);
    let stamp = moved.stamp.unwrap();
    let all = &moved.folders[tree.folder(1)].pairs;
    assert_eq!(all.len(), 4);
    interrupt_next_file(&mut actions);
    actions.undo_move(tree.snapshot.clone(), stamp).unwrap();
    let partial = wait(&actions);
    assert!(partial.interrupted);
    let first = &partial.folders[tree.folder(1)];
    assert_eq!(
        (first.completed, first.side_completed, first.pairs.len()),
        (1, 0, 1)
    );
    assert!(partial.rereads_for(&tree.snapshot) == [tree.folder(1)]);
    assert_eq!(partial.stamp, Some(stamp));
    assert_eq!(actions.offer(&tree.snapshot), Some(stamp));
    for (original, rejected) in all {
        let back = *original == first.pairs[0].1;
        assert!(original.exists() == back && rejected.exists() != back);
    }
    assert!(actions.queue.take_results().is_empty());
    actions.undo_move(tree.snapshot.clone(), stamp).unwrap();
    let retry = wait(&actions);
    assert!(!retry.interrupted);
    let rest = &retry.folders[tree.folder(1)];
    assert_eq!(
        (rest.completed, rest.side_completed, rest.pairs.len()),
        (1, 2, 3)
    );
    assert_eq!((rest.refused, rest.side_refused), (0, 0));
    assert!(rest.pairs.iter().all(|(_, to)| *to != first.pairs[0].1));
    assert!(all
        .iter()
        .all(|(original, rejected)| original.is_file() && !rejected.exists()));
    assert_eq!(actions.offer(&tree.snapshot), None);
}

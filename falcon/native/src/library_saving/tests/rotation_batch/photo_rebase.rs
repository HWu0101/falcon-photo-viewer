use super::*;
use crate::{library_persistence, meta::PerShotMeta, support::RotState};

#[test]
fn addendum1_library_apply_returns_the_written_photo_base_and_history() {
    let mut rig = Rig::new();
    let node = &rig.shown.folders[&0];
    let mut shot = node.record.shot(&node.path, 0);
    let jpeg = shot.jpg.as_ref().unwrap().with_extension("jpg");
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    bytes.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    let orientation = bytes.len();
    bytes.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
    fs::write(&jpeg, bytes).unwrap();
    shot.jpg = Some(jpeg.clone());
    shot.kind = falcon_decode::SrcKind::Jpeg;
    let node = Node::saving_fixture(0, (*node.path).clone(), &[shot]);
    let parked = Bound::new(&node, 1);
    rig.manager = parked.saving.clone();
    rig.manager.borrow_mut().rotation_recovery = Some(rig.tree.root.join("checkpoints"));
    Arc::make_mut(&mut rig.shown).folders.insert(0, node);

    let rot = Rc::new(RotState::in_table(true, parked.table.clone()));
    library_persistence::track_photo_turns(&rot);
    let shot = &parked.shots[0];
    let key = rot.key(&shot.name);
    rot.note_base(0, 0);
    rot.set_delta(&key, 0, 1);
    let undo = RefCell::new(support::UndoRedo::default());
    let id = parked.store.id_at(0).unwrap();
    support::push_undo_rot(&undo, 1, &shot.name, id, 0);
    // A second turn has just been undone. Both history branches contain this photo.
    undo.borrow_mut().redo.push(support::Act {
        seq: 2,
        entry: support::UndoEntry::Rot { name: shot.name.clone(), id, delta: 2 },
    });
    let meta = PerShotMeta::new(1);
    support::cached_base_jpg(&meta.orient_cache, 0, 0, shot);
    assert!(!meta.orient_cache.lock().unwrap().all_unknown_for_test());
    meta.exif_cache.borrow_mut().insert(0, Vec::new());
    meta.exif_requested.borrow_mut().insert(0);
    meta.exif_retry.borrow_mut().insert(0, crate::photo_details::ExifRetry {
        attempts: 1, next_at: std::time::Instant::now(),
    });
    meta.exif_built.set(Some((0, false, 0)));

    let plan = rig.plan(Arc::new(local)).select(|dir, _| dir == rig.tree.dir(0));
    let result = finish(plan.run(&rig.manager, LOCAL, Arc::default()).unwrap());
    assert!(result.writer_confirmed && result.completed.len() == 1);
    assert!(result.completed[0].0 == key && result.completed[0].1 == Some(1));
    assert_eq!(fs::read(&jpeg).unwrap()[orientation], 6);
    let mut invalidated = Vec::new();
    result.rebase_photo_view(
        &parked.shots, &parked.store.index(), &rot, &meta, &undo, |idx| invalidated.push(idx),
    );
    assert_eq!(invalidated, [0]);
    library_persistence::resume_photo(&parked.table.row(), &parked.shots, &parked.store);
    assert_eq!(rot.delta_of(0), 0);
    assert_eq!(rot.effective(0), 1, "the returned photo shows the written turn");
    assert_eq!(rot.base.borrow().get(&0), Some(&1));
    assert!(meta.orient_cache.lock().unwrap().all_unknown_for_test());
    assert!(meta.exif_cache.borrow().is_empty() && meta.exif_requested.borrow().is_empty());
    assert!(meta.exif_retry.borrow().is_empty() && meta.exif_built.get().is_none());
    assert!(undo.borrow().undo.is_empty() && undo.borrow().redo.is_empty());

    rot.set_delta(&key, 0, 1);
    let plans = support::rotation_apply_plans(&rot, &parked.shots);
    assert_eq!(plans.len(), 1);
    let (idx, name, plan) = &plans[0];
    let applied = falcon_decode::apply_rotation(plan);
    assert!(applied.ok);
    support::rebase_only(&rot, &undo, &[(*idx, name.clone(), applied.new_base_turns, plan.delta)]);
    assert_eq!(rot.effective(0), 2);
    assert_eq!(fs::read(&jpeg).unwrap()[orientation], 3);
    assert!(falcon_decode::sidecar_orientation(&jpeg, false).is_none());
}

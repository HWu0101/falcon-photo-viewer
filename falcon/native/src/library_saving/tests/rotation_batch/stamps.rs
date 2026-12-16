use super::*;
use falcon_decode::{dir_class::Tags, RotApplyPlan};

/// Use the same real size and filesystem timestamp as a walk. An unstamped synthetic row
/// would skip the identity comparison responsible for refusing the second Apply.
fn listed_jpeg(pair: bool) -> (Rig, RotApplyPlan) {
    let mut rig = Rig::new();
    let node = &rig.shown.folders[&0];
    let mut shot = node.record.shot(&node.path, 0);
    let jpeg = shot.jpg.as_ref().unwrap().with_extension("jpg");
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    bytes.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    bytes.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
    fs::write(&jpeg, bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(&jpeg)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000))
        .unwrap();
    shot.jpg = Some(jpeg.clone());
    shot.kind = falcon_decode::SrcKind::Jpeg;
    if pair {
        let raw = jpeg.with_extension("dng");
        fs::write(&raw, [0]).unwrap();
        shot.raw = Some(raw);
        shot.has_raw = true;
    }
    let plan = RotApplyPlan {
        finished: shot.jpg.clone(),
        finished_is_jpeg: true,
        raw: shot.raw.clone(),
        base_turns: 0,
        delta: 1,
    };
    let mut listed = Node::saving_fixture(0, (*node.path).clone(), std::slice::from_ref(&shot));
    listed.record = Arc::new(FolderRecord::from_shots(
        node.record.folder,
        Tags::NONE,
        &[shot],
        |p| {
            fs::metadata(p)
                .ok()
                .map(|m| crate::library_record::FileFacts::of(&m))
        },
    ));
    assert!(listed.record.file_stamps(0).0.is_some());
    Arc::make_mut(&mut rig.shown).folders.insert(0, listed);
    rig.reopen();
    (rig, plan)
}

fn question(rig: &Rig) -> rotations::RotationPlan {
    rig.plan(Arc::new(local))
        .select(|dir, _| dir == rig.tree.dir(0))
}

fn library_apply(rig: &Rig) {
    let plan = question(rig);
    let n = plan.folders().next().unwrap().1;
    assert_eq!(n.missing, 0, "Falcon's previous JPEG patch was refused");
    let result = finish(plan.run(&rig.manager, LOCAL, Arc::default()).unwrap());
    assert_eq!(result.completed.len(), 1);
    assert!(rig.tree.saved(0).rotations.is_empty());
}

fn turn_again(rig: &Rig) {
    let node = &rig.shown.folders[&0];
    let mut manager = rig.manager.borrow_mut();
    let live = manager.acquire(node).unwrap();
    live.session.set_turn(node.record.name(0), 1);
    manager.dirty.insert(node.record.folder);
    manager.flush_dirty(support::enqueue_library_review);
}

fn photo_apply(rig: &Rig, plan: &RotApplyPlan) {
    let result = rig.manager.borrow().jpeg_writes.apply_photo(plan);
    assert!(result.ok);
    let node = &rig.shown.folders[&0];
    let mut manager = rig.manager.borrow_mut();
    let live = manager.acquire(node).unwrap();
    live.session.set_turn(node.record.name(0), 0);
    manager.dirty.insert(node.record.folder);
    manager.flush_dirty(support::enqueue_library_review);
}

fn orientation(plan: &RotApplyPlan, expected: u8) {
    let data = fs::read(plan.finished.as_ref().unwrap()).unwrap();
    assert_eq!(data[data.len() - 10], expected);
    if let Some(raw) = &plan.raw {
        assert_eq!(
            falcon_decode::sidecar_orientation(raw, true),
            Some(expected)
        );
    }
}

#[test]
fn repeated_library_patch_matches_the_original_listing() {
    for pair in [false, true] {
        let (rig, plan) = listed_jpeg(pair);
        library_apply(&rig);
        orientation(&plan, 6);
        turn_again(&rig);
        library_apply(&rig);
        orientation(&plan, 3);
    }
}

#[test]
fn photo_patch_then_library_patch_matches_the_original_listing() {
    for pair in [false, true] {
        let (rig, plan) = listed_jpeg(pair);
        photo_apply(&rig, &plan);
        orientation(&plan, 6);
        turn_again(&rig);
        library_apply(&rig);
        orientation(&plan, 3);
    }
}

#[test]
fn library_patch_then_photo_patch_matches_the_original_listing() {
    for pair in [false, true] {
        let (rig, mut plan) = listed_jpeg(pair);
        library_apply(&rig);
        turn_again(&rig);
        plan.base_turns = 1;
        photo_apply(&rig, &plan);
        orientation(&plan, 3);
        turn_again(&rig);
        library_apply(&rig);
        orientation(&plan, 8);
    }
}

#[test]
fn foreign_change_after_either_patch_is_refused() {
    use std::io::{Seek, SeekFrom, Write};
    for from_photo in [false, true] {
        for change_partner in [false, true] {
            let (rig, plan) = listed_jpeg(true);
            if from_photo {
                photo_apply(&rig, &plan);
            } else {
                library_apply(&rig);
            }
            let changed = if change_partner {
                &plan.raw
            } else {
                &plan.finished
            };
            let mut file = fs::OpenOptions::new()
                .write(true)
                .open(changed.as_ref().unwrap())
                .unwrap();
            file.seek(SeekFrom::End(-1)).unwrap();
            file.write_all(&[7]).unwrap();
            // For the JPEG, even restoring the obsolete walk time must not bypass
            // the newer identity from Falcon's own patch. Size stays the same.
            file.set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000))
                .unwrap();
            drop(file);
            turn_again(&rig);
            let next = question(&rig);
            assert_eq!(next.folders().next().unwrap().1.missing, 1);
            let result = finish(next.run(&rig.manager, LOCAL, Arc::default()).unwrap());
            assert_eq!(result.changed.len(), 1);
            assert!(result.completed.is_empty());
            assert_eq!(rig.tree.saved(0).rotations.len(), 1);
        }
    }
}

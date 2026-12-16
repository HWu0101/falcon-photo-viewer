//! Each candidate is chosen in the first listing. Rereads below rearrange real generated
//! folder records, retaining each survivor's name and primary path.
use super::*;
use crate::roll_model::{FixturePublications, RollSnapshot};

fn shown(tree: &Tree) -> Arc<RollSnapshot> {
    Arc::new(tree.shown.clone())
}

#[test]
fn turns59_one_bound_pair_writes_the_one_folder_bytes_and_only_its_owner() {
    use support::{RotState, RowSaved, RowView, SaveReason};
    let tree = Tree::new(&[1, 1]);
    let node = &tree.folders[&0];
    let mut shots = node.record.shots(&node.path);
    shots[0].raw = Some(node.path.join(&shots[0].name).with_extension("dng"));
    shots[0].jpg = Some(node.path.join(&shots[0].name).with_extension("jpg"));
    shots[0].has_raw = true;
    shots[0].kind = falcon_decode::SrcKind::Jpeg;
    let paired = Node::saving_fixture(0, node.path.as_ref().clone(), &shots);
    let shown = RollSnapshot::mark_fixture([(0, paired), (1, tree.folders[&1].clone())].into());
    let table = Rc::new(FolderTable::new());
    table.land_open(node.path.to_str().unwrap(), false);
    let ordinary = RotState::in_table(true, table);
    ordinary.rotate(&ordinary.key(&shots[0].name), 0, -1);
    let row = ordinary.row();
    let view = RowView { row: &row, shots: &shots, folders: crate::identity::ListFolders::One(row.folder),
        ratings: &[0], marks: &[0], xmp_sync: false };
    let file = support::review_write_target(&node.path);
    assert_eq!(support::save_row(SaveReason::Quitting, &view, |_, bytes| fs::write(&file, bytes)), RowSaved::Written);
    let reference = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap(); // identical starting folder for the Library write
    let rig = Rig::new();
    let receipt = turn(&shown.fixture_marks(&[key(0, 0)]), -1, false).unwrap();
    assert_eq!(receipt.turned.len(), 1);
    assert_eq!((receipt.turned[0].1.before, receipt.turned[0].1.after), (0, 3));
    rig.save();
    assert!(reference == fs::read(&file).unwrap());
    assert!(tree.name(0, 0) == tree.name(1, 0));
    assert!(tree.saved(1).is_none());
    let saved = tree.saved(0).unwrap();
    assert_eq!(saved.rotations.len(), 1);
    assert_eq!(saved.rotations.get(&shots[0].name), Some(&3));
    ordinary.load_rotations(&saved.rotations, &shots);
    let plans = support::rotation_apply_plans(&ordinary, &shots);
    assert_eq!(plans.len(), 1);
    assert!(plans[0].2.finished == shots[0].jpg && plans[0].2.raw == shots[0].raw);
}

#[test]
fn turns59_group_reread_refusal_undo_and_redo_share_the_mark_history() {
    let tree = Tree::new(&[3, 2, 1]);
    let rig = Rig::new();
    let shown = shown(&tree);
    rig.mark(&tree, &[key(0, 1)], &[LibraryMark::Flag(true)], "Flag");
    assert!(turn(&shown.fixture_marks(&[key(0, 1)]), 1, false).is_some());
    let bound = shown.fixture_marks(&[key(0, 1), key(1, 1), key(2, 0)]);
    let newer = reread(&shown, shown.revision + 1, &[&[1, 2, 0], &[1, 0], &[0]]);
    for folder in [0, 1] {
        let tile = newer.file_photos().find(|p| p.key().folder == folder).unwrap();
        rig._saving.borrow_mut().resolve(tile).unwrap();
    }
    let protected = tree.dir(2).join(SELECTION_FILE);
    fs::write(&protected, b"{").unwrap();
    let group = turn(&bound, -1, true).unwrap();
    assert_eq!(group.turned.len(), 2);
    assert!(group.refused == [tree.folders[&2].path.clone()]);
    assert_eq!(group.missing, 0);
    assert_eq!(undo_top(), Some(3));
    let check = |first, second| {
        rig.save();
        for (folder, expected) in [(0, first), (1, second)] {
            let turns = tree.saved(folder).map(|s| s.rotations).unwrap_or_default();
            assert_eq!(turns.get(&tree.name(folder, 1)).copied().unwrap_or(0), expected);
            assert_eq!(turns.len(), usize::from(expected != 0));
        }
        assert!(tree.saved(0).unwrap().photos[&tree.name(0, 1)].flag);
    };
    check(0, 3);
    assert_eq!(step(true, &newer, &tree.locate()).unwrap().total, 2);
    assert_eq!((undo_top(), redo_top()), (Some(2), Some(3)));
    check(1, 0);
    assert_eq!(step(false, &newer, &tree.locate()).unwrap().total, 2);
    check(0, 3);
    assert_eq!(rig.act_seq.get(), 3);
    assert!(fs::read(protected).unwrap() == b"{");
    // A written member retires its whole turn group. Its independent mark survives.
    forget_turns(tree.folders[&1].record.folder, &[tree.name(1, 1)].into());
    assert_eq!(undo_top(), Some(2));
    forget_turns(tree.folders[&0].record.folder, &[tree.name(0, 1)].into());
    assert_eq!(undo_top(), Some(1));
}

/// Each entry is a row in the original record, ordered as the reread now returns it.
fn reread(original: &RollSnapshot, revision: u64, layout: &[&[usize]]) -> Arc<RollSnapshot> {
    let folders = layout.iter().enumerate().map(|(folder, rows)| {
        let node = &original.folders[&(folder as u32)];
        let shots: Vec<_> = rows.iter().map(|&i| node.record.shot(&node.path, i)).collect();
        (node.ix, Node::saving_fixture(node.ix, node.path.as_ref().clone(), &shots))
    }).collect();
    let mut snapshot = RollSnapshot::mark_fixture(folders);
    snapshot.revision = revision;
    Arc::new(snapshot)
}

/// Inspect the writer's actual output by identity; assertions show only counts and booleans.
fn check_flags(rig: &Rig, tree: &Tree, expected: &[&[bool]]) {
    rig.save();
    for (ix, flags) in expected.iter().enumerate() {
        let saved = tree.saved(ix as u32);
        for (row, &flag) in flags.iter().enumerate() {
            let name = tree.name(ix as u32, row);
            let actual = saved.as_ref().and_then(|s| s.photos.get(&name)).is_some_and(|s| s.flag);
            assert_eq!(actual, flag, "wrong durable flag at original folder {ix}, row {row}");
        }
    }
}

fn check_history(
    rig: &Rig, tree: &Tree, later: &Arc<RollSnapshot>, expected: &[&[bool]], group: bool,
) {
    let count = expected.iter().flat_map(|x| x.iter()).filter(|&&flag| flag).count();
    let locate = |folder| later.folders.iter().find(|(_, n)| n.record.folder == folder).map(|(&ix, _)| ix);
    assert_eq!(undo_top(), Some(1));
    assert_eq!(newest().unwrap().edits.len(), count);
    let undo = step(true, later, &locate).unwrap();
    assert_eq!((undo.seq, undo.total, undo.gone, undo.refused_photos, undo.group), (1, count, 0, 0, group));
    assert_eq!(undo_top(), None);
    assert_eq!(redo_top(), Some(1));
    let clear: Vec<_> = expected.iter().map(|f| vec![false; f.len()]).collect();
    let clear: Vec<_> = clear.iter().map(Vec::as_slice).collect();
    check_flags(rig, tree, &clear);
    let redo = step(false, later, &locate).unwrap();
    assert_eq!((redo.seq, redo.total, redo.gone, redo.refused_photos, redo.group), (1, count, 0, 0, group));
    assert_eq!(undo_top(), Some(1));
    assert_eq!(redo_top(), None);
    check_flags(rig, tree, expected);
}

/// BASE falsifier: resolving a key from the shown tile against the newer node gives another
/// existing photo a flag. Both photos remain in the folder, so no disk check can detect it.
#[test]
fn mark_one_follows_the_tile_through_shifted_rows() {
    let tree = Tree::new(&[3]);
    let rig = Rig::new();
    let shown = shown(&tree);
    let tile = shown.file_photos().nth(1).unwrap();
    let newer = reread(&shown, shown.revision + 1, &[&[2, 0, 1]]);
    rig._saving.borrow_mut().resolve(newer.file_photos().next().unwrap()).unwrap();
    rig._saving.borrow_mut().mark_one(tile, LibraryMark::Flag(true)).unwrap();
    check_flags(&rig, &tree, &[&[false, true, false]]);
}

/// BASE falsifier for mark_many (through apply): group members are read in the shown order,
/// then one folder loses a member and its other rows move. A name shared across folders
/// still belongs to its owner. Undo and Redo run after both folders have moved rows again.
#[test]
fn mark_many_follows_survivors_and_counts_the_gone_member() {
    let tree = Tree::new(&[4, 2]);
    let rig = Rig::new();
    let shown = shown(&tree);
    let mut choice = crate::roll_view::choice::Choice::default();
    for rank in [1, 2, 4] {
        assert!(choice.toggle(&shown, shown.file_photos().nth(rank).unwrap().key()));
    }
    let selected = shown.chosen_marks(&choice);
    let newer = reread(&shown, shown.revision + 1, &[&[3, 0, 1], &[0, 1]]);
    // The edited folder has already acquired its newer live record.
    rig._saving.borrow_mut().resolve(newer.file_photos().next().unwrap()).unwrap();
    let marked = apply(&selected, &[LibraryMark::Flag(true)]).unwrap();
    let expected: &[&[bool]] = &[&[false, true, false, false], &[true, false]];
    check_flags(&rig, &tree, expected);
    assert_eq!((marked.changed.len(), marked.missing, marked.refused.len()), (2, 1, 0));
    assert_eq!(record(&marked, "flag", true), Some(1));
    let later = reread(&shown, newer.revision + 1, &[&[1, 3, 0], &[1, 0]]);
    check_history(&rig, &tree, &later, expected, true);

    // Undo again from the still-shown listing after one recorded member has left its
    // editing session. Only the other folder's survivor is restored and can be redone.
    let newest = reread(&shown, later.revision + 1, &[&[3, 0], &[1, 0]]);
    rig._saving.borrow_mut().resolve(newest.file_photos().next().unwrap()).unwrap();
    let undone = step(true, &later, &tree.locate()).unwrap();
    assert_eq!((undone.total, undone.gone, undone.marked.missing, undone.marked.changed.len()), (2, 1, 1, 1));
    let redone = step(false, &newest, &tree.locate()).unwrap();
    assert_eq!((redone.total, redone.gone, redone.marked.changed.len()), (1, 0, 1));
}

/// Matched-origin control: the worker slot holds a newer publication, but the key press still
/// belongs to what is displayed. Pin the badge receipt and the one Undo across a further reread.
#[test]
fn shown_tile_still_supplies_the_badge_and_one_undo_after_publication() {
    let tree = Tree::new(&[3]);
    let rig = Rig::new();
    let shown = shown(&tree);
    let tile = shown.file_photos().nth(1).unwrap();
    let key = tile.key();
    let publications = FixturePublications::default();
    let selected = tile.for_mark();
    let old = publications.select(&shown, [tile]);
    let newer = reread(&shown, shown.revision + 1, &[&[2, 0, 1]]);
    publications.publish(&newer);
    assert!(!old.publication().is_current());
    rig._saving.borrow_mut().resolve(newer.file_photos().next().unwrap()).unwrap();
    let marked = apply(&selected, &[LibraryMark::Flag(true)]).unwrap();
    assert_eq!((marked.changed.len(), marked.missing, marked.refused.len()), (1, 0, 0));
    let (receipt_key, before, after, _) = marked.changed[0];
    assert_eq!((receipt_key, badge_bits(before), badge_bits(after)), (key, 0, 8));
    assert_eq!(record(&marked, "flag", false), Some(1));
    let expected: &[&[bool]] = &[&[false, true, false]];
    check_flags(&rig, &tree, expected);
    let later = reread(&shown, newer.revision + 1, &[&[1, 2, 0]]);
    publications.publish(&later);
    check_history(&rig, &tree, &later, expected, false);
}

/// Origin alone is insufficient when its photo has already left the live editing session.
/// Reinstalling the origin would reintroduce a vanished photo and persist a phantom flag.
#[test]
fn shown_tile_missing_from_the_editing_session_counts_as_missing() {
    let tree = Tree::new(&[3]);
    let rig = Rig::new();
    let shown = shown(&tree);
    let selected = shown.file_photos().nth(1).unwrap().for_mark();
    let newer = reread(&shown, shown.revision + 1, &[&[2, 0]]);
    rig._saving.borrow_mut().resolve(newer.file_photos().next().unwrap()).unwrap();
    let marked = apply(&selected, &[LibraryMark::Flag(true)]).unwrap();
    assert_eq!((marked.changed.len(), marked.missing, marked.refused.len()), (0, 1, 0));
    assert!(record(&marked, "flag", false).is_none());
    check_flags(&rig, &tree, &[&[false, false, false]]);
}

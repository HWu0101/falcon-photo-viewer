//! Rows for `library_marks.rs` (stage 5): an action over many keys through the real manager, its record in the one
//! line of history, Undo and Redo, a refused folder and the words. Generated folders in the temp folder; every
//! folder holds photos of the same names. Each row names the edit that makes it fail.
use super::*;
use crate::roll_model::Node;
use crate::{
    folder_table::FolderTable,
    identity::{LiveList, ShotIndex},
    review_peek::ReviewSnapshot,
    review_store::ReviewStore,
    support::{self, TestWriter, SELECTION_FILE},
};
use falcon_decode::Shot;
use std::{fs, path::Path, sync::Mutex};

struct Tree {
    root: PathBuf,
    shown: crate::roll_model::RollSnapshot,
}
impl std::ops::Deref for Tree {
    type Target = crate::roll_model::RollSnapshot;
    fn deref(&self) -> &Self::Target { &self.shown }
}
impl Tree {
    fn new(counts: &[usize]) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("falcon-b5-{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        let folders = counts.iter().enumerate().map(|(ix, &count)| {
            let path = root.join(format!("{ix:05}"));
            fs::create_dir(&path).unwrap();
            let shots: Vec<Shot> = (0..count).map(|id| {
                let name = format!("{id:06}");
                Shot { id, jpg: Some(path.join(&name).with_extension("bmp")), name, has_jpg: true, has_raw: false, raw: None,
                    cloud_placeholder: false, kind: falcon_decode::SrcKind::Bmp, sniffed: None }
            }).collect();
            (ix as u32, Node::saving_fixture(ix as u32, path, &shots))
        }).collect();
        Self { root, shown: crate::roll_model::RollSnapshot::mark_fixture(folders) }
    }
    fn dir(&self, ix: u32) -> &Path {
        self.folders[&ix].path.as_path()
    }
    fn name(&self, ix: u32, row: usize) -> String {
        self.folders[&ix].record.name(row).to_owned()
    }
    /// The folder's own review file, as the writer left it (`None`: no file).
    fn saved(&self, ix: u32) -> Option<ReviewSnapshot> {
        let bytes = fs::read(support::review_write_target(self.dir(ix))).ok()?;
        Some(support::parse_selection(&bytes).unwrap().into())
    }
    fn locate(&self) -> impl Fn(FolderIx) -> Option<u32> + '_ {
        move |folder| self.folders.iter().find(|(_, n)| n.record.folder == folder).map(|(&ix, _)| ix)
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn key(folder: u32, row: u32) -> PhotoKey {
    PhotoKey { folder, row }
}

/// The window's pieces the Library's marking needs: the manager (with no photo view list of these folders), the act
/// counter and the photo view's history.
struct Rig {
    _saving: Rc<RefCell<crate::library_saving::LibrarySaving>>,
    act_seq: Rc<Cell<u64>>,
    photo: Rc<RefCell<UndoRedo>>,
    writer: TestWriter,
}
impl Rig {
    fn new() -> Self {
        let table = Rc::new(FolderTable::new());
        table.land_open("X:/elsewhere", false);
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(Arc::new(ShotIndex::first(0)), Vec::new(), Vec::new());
        let list = Arc::new(Mutex::new(LiveList::new(Arc::new(Vec::new()), Arc::new(ShotIndex::first(0)))));
        let saving = crate::library_persistence::bind(Rc::new(Cell::new(0)), table, list, store, Rc::new(|| {}));
        let (act_seq, photo) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(UndoRedo::default())));
        bind(&act_seq, &photo);
        Self { _saving: saving, act_seq, photo, writer: TestWriter::new() }
    }
    /// Every dirty folder written through the test writer, as the quiet-period save does.
    fn save(&self) {
        crate::library_persistence::sessions().unwrap().borrow_mut().flush_all(|dir, bytes| self.writer.enqueue(dir, bytes));
        self.writer.run(0);
    }
    fn mark(&self, tree: &Tree, keys: &[PhotoKey], marks: &[LibraryMark], verb: &'static str) -> (Marked, Option<u64>) {
        let marked = apply(&tree.fixture_marks(keys), marks).expect("the manager is bound");
        let seq = record(&marked, verb, keys.len() > 1);
        (marked, seq)
    }
}

/// TWO FOLDERS, A PHOTO OF THE SAME NAME IN EACH: a mark on one reaches that folder's review file only; a group over
/// three photos in two folders is ONE record and ONE Undo takes all three back (LQ11 A), the older single mark stays;
/// the next Undo takes that back; Redo re-applies; the stamps come off the app's one counter.
///
/// FALSIFIERS: `record`: key each edit by name alone (`folder: FolderIx::of("")`): Undo finds no photo; `apply`: hand
/// `mark_many` the keys of the first folder only; `step`: push the mirror onto the same side (Redo finds nothing);
/// `step`: restore `after` instead of `restore` (Undo changes nothing).
#[test]
fn a_mark_reaches_its_own_folder_and_one_undo_takes_back_a_many_folder_action() {
    let tree = Tree::new(&[2, 2]);
    let rig = Rig::new();
    assert_eq!(tree.name(0, 0), tree.name(1, 0), "the same name in both folders");
    let (_, first) = rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Flag(true)], "Flag");
    assert_eq!(first, Some(1), "the first act of the session takes stamp 1 off the shared counter");
    rig.save();
    let a = tree.saved(0).expect("folder 0 saved");
    assert!(a.photos[&tree.name(0, 0)].flag, "the flag is in the photo's own folder");
    assert!(tree.saved(1).is_none(), "the same-named photo of the other folder is untouched (no file written)");

    let (group, seq) = rig.mark(&tree, &[key(0, 1), key(1, 0), key(1, 1)], &[LibraryMark::Rating(3)], "Rating");
    assert_eq!((group.changed.len(), seq), (3, Some(2)));
    assert_eq!(undo_top(), Some(2));
    rig.save();
    assert_eq!(tree.saved(1).unwrap().photos[&tree.name(1, 0)].rating, 3);

    let stepped = step(true, &tree.shown, &tree.locate()).expect("an Undo");
    assert_eq!((stepped.seq, stepped.total, stepped.gone, stepped.refused_photos, stepped.group), (2, 3, 0, 0, true));
    rig.save();
    let (a, b) = (tree.saved(0).unwrap(), tree.saved(1).unwrap());
    assert!(a.photos.get(&tree.name(0, 1)).is_none_or(|s| s.rating == 0), "folder 0's second photo back to no stars");
    assert!(b.photos.get(&tree.name(1, 0)).is_none_or(|s| s.rating == 0) && b.photos.get(&tree.name(1, 1)).is_none_or(|s| s.rating == 0),
        "both photos of folder 1 back: one Undo across folders");
    assert!(a.photos[&tree.name(0, 0)].flag, "the older single mark stays");
    assert_eq!(undo_top(), Some(1));
    assert_eq!(redo_top(), Some(2), "the undone group waits on the redo side under its own stamp");

    let single = step(true, &tree.shown, &tree.locate()).expect("the next Undo");
    assert_eq!((single.group, single.first), (false, Some(key(0, 0))), "one photo: its key for the outline (P4)");
    rig.save();
    assert!(!tree.saved(0).unwrap().photos.get(&tree.name(0, 0)).is_some_and(|s| s.flag), "the flag taken back");

    let redone = step(false, &tree.shown, &tree.locate()).expect("Redo");
    assert_eq!(redone.seq, 1, "Redo re-applies the act undone last");
    rig.save();
    assert!(tree.saved(0).unwrap().photos[&tree.name(0, 0)].flag, "re-applied");
    assert_eq!(rig.act_seq.get(), 2, "Undo and Redo take no new stamps");
}

/// UNMARK IS ONE ACTION WITH ONE UNDO (the main session's addition 1): a flagged photo, Unmark (`Flag(false)` then
/// `Reject(false)`, as the roll's U key asks), one Undo: flagged again; a rejected photo likewise.
///
/// FALSIFIERS: `Marked::merge`: push a second receipt for a photo already changed (two edits, the Undo restores the
/// middle state); `roll_marks.rs`, `Ask::marks`: Unmark as `Flag(false)` alone (the rejected photo stays rejected).
#[test]
fn unmark_is_one_action_and_one_undo_puts_the_flag_or_the_reject_back() {
    let tree = Tree::new(&[2]);
    let rig = Rig::new();
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Flag(true)], "Flag");
    rig.mark(&tree, &[key(0, 1)], &[LibraryMark::Reject(true)], "Reject");
    for (row, set) in [(0u32, MARK_FLAG), (1, MARK_REJECT)] {
        let bits = badge_bits(Review { rating: 0, mark: set });
        let (marks, verb) = crate::roll_view::MarkAsk::Unmark.marks(bits, false);
        let (marked, seq) = rig.mark(&tree, &[key(0, row)], &marks, verb);
        assert!(seq.is_some(), "row {row}: unmarked");
        assert_eq!(marked.changed.len(), 1, "row {row}: one receipt for the photo");
        assert_eq!(marked.changed[0].2.mark, 0, "row {row}: no mark left");
        assert_eq!(newest().unwrap().edits.len(), 1, "row {row}: one edit in the record");
        let back = step(true, &tree.shown, &tree.locate()).expect("one Undo");
        assert_eq!(back.marked.changed[0].2.mark, set, "row {row}: the mark is back after ONE Undo");
    }
}

/// A REFUSED FOLDER (its review file damaged): a group over two folders marks the readable one, refuses the other once
/// and says P6's words; the record holds only what changed. With two refused folders the counted words.
///
/// FALSIFIERS: `apply`: drop `refused` (no words); `refused_words`: the one-folder words for several.
#[test]
fn a_refused_folder_is_said_and_the_other_folders_of_the_action_are_marked() {
    let tree = Tree::new(&[1, 1, 1]);
    let rig = Rig::new();
    fs::write(tree.dir(0).join(SELECTION_FILE), b"{").unwrap();
    let (marked, _) = rig.mark(&tree, &[key(0, 0), key(1, 0)], &[LibraryMark::Rating(2)], "Rating");
    assert_eq!(marked.changed.iter().map(|c| c.0).collect::<Vec<_>>(), [key(1, 0)], "the readable folder is marked");
    assert_eq!(marked.refused, [tree.folders[&0].path.clone()]);
    assert_eq!(refused_words(&marked.refused).unwrap(), "Not marked — 00000's review data couldn't be read");
    fs::write(tree.dir(2).join(SELECTION_FILE), b"{").unwrap();
    let (both, seq) = rig.mark(&tree, &[key(0, 0), key(2, 0)], &[LibraryMark::Rating(4)], "Rating");
    assert!(seq.is_none(), "nothing changed, nothing recorded");
    assert_eq!(refused_words(&both.refused).unwrap(), "Not marked in 2 folders — their review data couldn't be read");
    assert_eq!(fs::read(tree.dir(0).join(SELECTION_FILE)).unwrap(), b"{", "the damaged file is left untouched");
}

/// ONE LINE OF HISTORY (P5): a Library action clears the photo view's redo side, as a new act does there; a new act
/// anywhere (a stamp off the counter) ends the Library's redo side; a step with no roll left drops the act.
///
/// FALSIFIERS: `record`: drop `photo.borrow_mut().redo.clear()`; `redo_top`: drop the counter comparison.
#[test]
fn library_actions_and_the_photo_views_history_are_one_line() {
    let tree = Tree::new(&[1]);
    let rig = Rig::new();
    let id = crate::identity::ShotId::fresh();
    rig.photo.borrow_mut().redo.push(support::Act { seq: 0, entry: UndoEntry::Cull { id, rating: 1, mark: 0 } });
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Rating(5)], "Rating");
    assert!(rig.photo.borrow().redo.is_empty(), "a Library action ends the photo view's redo side");
    step(true, &tree.shown, &tree.locate()).unwrap();
    assert!(redo_top().is_some());
    crate::next_act_seq(&rig.act_seq); // a new act of the photo view
    assert_eq!(redo_top(), None, "a new act anywhere ends the Library's redo side");
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Rating(2)], "Rating");
    assert!(drop_newest(true).is_some() && undo_top().is_none(), "dropped when no roll is left to find it in");
}

/// R57 R10 (Codex's review 57): A REDO BRANCH MADE STALE BY A NEW EDIT IS NEVER REPLAYED. Two Library marks, the second
/// undone (it waits on the redo side); a fresh ordinary mark (a stamp off the shared counter); then the next Undo comes
/// BEFORE anything asked `redo_top` (the history publication tick that usually masks this): it takes the first Library
/// mark back. Redo then re-applies that one only; the abandoned second mark is never replayed.
///
/// FALSIFIER: `step`: write the mirror without first dropping a redo branch a new act made stale (BASE: the second Redo
/// replays the abandoned mark).
#[test]
fn a_redo_branch_made_stale_by_a_new_edit_is_never_replayed() {
    let tree = Tree::new(&[2]);
    let rig = Rig::new();
    let (_, first) = rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Flag(true)], "Flag");
    rig.mark(&tree, &[key(0, 1)], &[LibraryMark::Flag(true)], "Flag");
    step(true, &tree.shown, &tree.locate()).expect("the second mark undone");
    crate::next_act_seq(&rig.act_seq); // a fresh ordinary mark of the photo view
    let undone = step(true, &tree.shown, &tree.locate()).expect("the first Library mark undone");
    assert_eq!(Some(undone.seq), first);
    let redone = step(false, &tree.shown, &tree.locate()).expect("Redo re-applies the mark undone last");
    assert_eq!(Some(redone.seq), first);
    assert_eq!(step(false, &tree.shown, &tree.locate()).err(), Some(StepUnavailable::Empty), "the abandoned second mark is never replayed");
    rig.save();
    let saved = tree.saved(0).unwrap();
    assert!(saved.photos[&tree.name(0, 0)].flag, "the first mark re-applied");
    assert!(!saved.photos.get(&tree.name(0, 1)).is_some_and(|s| s.flag), "the second stays undone");
}

/// THE COUNTED SENTENCES (P11): the reference's own words while every photo was reached; with photos no longer in the
/// Library, "(N no longer in the Library)".
///
/// FALSIFIER: `group_sentence`: always the reference's sentence ("no longer in this folder").
#[test]
fn group_undo_says_no_longer_in_the_library() {
    assert_eq!(group_sentence("Flag", "reverted", 3, 3), support::bulk_edit_sentence("Flag", "reverted", 3, 3));
    let english = "Flag reverted on 2 of 3 photos (1 no longer in the Library)";
    assert_eq!(group_sentence("Flag", "reverted", 2, 3), english);
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    assert_eq!(group_sentence("Flag", "reverted", 2, 3), "已撤销 3 张照片中 2 张的标记（1 张已不在图库）");
    assert_eq!(group_sentence_english("Flag", "reverted", 2, 3), english);
    assert_eq!(group_sentence_english("Flag", "reverted", 3, 3), "Flag reverted on 3 photos");
    crate::i18n::use_english();
}

#[path = "library_marks_origin_tests.rs"]
mod origin;

#[test]
fn handoff58_ratings_ordinary_recording() {
    use crate::support::{RowView, RowSaved, SaveReason};
    let tree = Tree::new(&[1]);
    let node = &tree.folders[&0];
    let mut shot = node.record.shot(&node.path, 0);
    shot.raw = Some(node.path.join(&shot.name).with_extension("dng"));
    shot.has_raw = true;
    let sides = [falcon_decode::sidecar_path_for(shot.raw.as_ref().unwrap(), true),
        falcon_decode::sidecar_path_for(shot.jpg.as_ref().unwrap(), false)];
    let shots = vec![shot];
    let table = FolderTable::new();
    table.land_open(node.path.to_str().unwrap(), false);
    let row = table.row();
    support::reseed_xmp_journal(&shots, &[0], &row.xmp_journal);
    let mut digest = 0xcbf29ce484222325_u64;
    let mut nbytes = 0;
    for (rating, reason, at_review, after_sync) in [
        (4, SaveReason::Leaving, 4, 4),
        (2, SaveReason::ApplyFinished, 4, 2),
        (3, SaveReason::Rescue, 2, 2),
        (1, SaveReason::Quitting, 1, 1),
    ] {
        let view = RowView { row: &row, shots: &shots, folders: crate::identity::ListFolders::One(row.folder),
            ratings: &[rating], marks: &[0], xmp_sync: true };
        assert_eq!(support::save_row(reason, &view, |dir, bytes| {
            assert!(sides.iter().all(|p| falcon_decode::sidecar_rating(p).as_deref() == Some(&at_review.to_string())));
            support::write_atomic(&support::review_write_target(dir), &bytes)
        }), RowSaved::Written);
        assert!(sides.iter().all(|p| falcon_decode::sidecar_rating(p).as_deref() == Some(&after_sync.to_string())));
        let paths = [&sides[0], &sides[1], &support::review_write_target(&node.path)];
        for path in paths {
            let bytes = fs::read(path).unwrap();
            nbytes += bytes.len();
            for b in bytes { digest = (digest ^ u64::from(b)).wrapping_mul(0x100000001b3); }
        }
    }
    println!("BENCH58 ordinary_bytes={nbytes} ordinary_digest={digest} ordinary_review_events=4");
}

#[path = "library_marks_rating_tests.rs"]
mod rating_tests;

#[path = "library_marks_rating_schedule_tests.rs"]
mod rating_schedule;

#[test]
fn handoff58a1_rescue_keeps_ratings_for_the_next_regular_save() {
    let tree = Tree::new(&[1]);
    let rig = Rig::new();
    let batches = Rc::new(Cell::new(0));
    let counted = batches.clone();
    rig._saving.borrow_mut().sync_ratings(|| true, move |_, _, changes| {
        counted.set(counted.get() + changes.len());
        Ok(())
    });
    rig.mark(&tree, &[key(0, 0)], &[LibraryMark::Rating(4)], "Rated");
    rig._saving.borrow_mut().rescue_dirty(|d, b| rig.writer.enqueue(d, b));
    rig.writer.run(0);
    assert_eq!(batches.get(), 0);
    assert_eq!(tree.saved(0).unwrap().photos[&tree.name(0, 0)].rating, 4);
    // The rescue pass also revisits failed folders. That retry uses the same review-only rule.
    assert!(rig._saving.borrow_mut().flush_failed(tree.dir(0), support::SaveReason::Rescue,
        |d, b| rig.writer.enqueue(d, b)));
    rig.writer.run(0);
    assert_eq!(batches.get(), 0);
    rig.save();
    assert_eq!(batches.get(), 1);
    rig.save();
    assert_eq!(batches.get(), 1);
}

#[test]
fn handoff58a1_recovery_cleans_only_unlocked_journal_debris() {
    let tree = Tree::new(&[]);
    let active = tree.root.join("active.creating");
    let abandoned = tree.root.join("abandoned.creating");
    let invalid = tree.root.join("invalid.pending");
    let held = fs::File::create_new(&active).unwrap();
    held.try_lock().unwrap();
    fs::write(&abandoned, []).unwrap();
    fs::write(&invalid, b"{").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(support::WriteMsg::RecoverLibraryRatings(tree.root.clone())).unwrap();
    drop(tx);
    support::writer_loop(rx, support::write_atomic, |_, _| panic!("unexpected sidecar"),
        |_, _, _| panic!("unexpected save"), support::review_write_target, |_, _, _| {});
    assert!(active.is_file());
    assert!(!abandoned.exists());
    assert!(!invalid.exists());
}

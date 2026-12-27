use super::*;
mod rotation_batch;
mod rotation_handover;
use crate::support::{FolderAttrs, Sel, TestWriter, LEGACY_SELECTION_FILE, SELECTION_FILE};
use std::{
    cell::RefCell,
    fs,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Tree {
    root: PathBuf,
    shown: crate::roll_model::RollSnapshot,
}
impl std::ops::Deref for Tree {
    type Target = crate::roll_model::RollSnapshot;
    fn deref(&self) -> &Self::Target { &self.shown }
}
impl Tree {
    fn new(parent: &Path, counts: &[usize]) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = parent.join(format!(
            "falcon-mark-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let folders = counts
            .iter()
            .enumerate()
            .map(|(ix, &count)| {
                let path = root.join(format!("{ix:05}"));
                fs::create_dir(&path).unwrap();
                let shots: Vec<_> = (0..count)
                    .map(|id| {
                        let name = format!("{id:06}");
                        Shot {
                            id,
                            jpg: Some(path.join(&name).with_extension("bmp")),
                            name,
                            has_jpg: true,
                            has_raw: false,
                            raw: None,
                            cloud_placeholder: false,
                            kind: falcon_decode::SrcKind::Bmp,
                            sniffed: None,
                        }
                    })
                    .collect();
                (ix as u32, Node::saving_fixture(ix as u32, path, &shots))
            })
            .collect();
        Self { root, shown: crate::roll_model::RollSnapshot::mark_fixture(folders) }
    }
    fn node(&self, ix: u32) -> &Node {
        &self.folders[&ix]
    }
    fn dir(&self, ix: u32) -> &Path {
        self.node(ix).path.as_path()
    }
    fn name(&self, ix: u32, row: usize) -> &str {
        self.node(ix).record.name(row)
    }
    fn saved(&self, ix: u32) -> ReviewSnapshot {
        let bytes = fs::read(support::review_write_target(self.dir(ix))).unwrap();
        support::parse_selection(&bytes).unwrap().into()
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
fn saving() -> LibrarySaving {
    LibrarySaving::new(Rc::new(Cell::new(0)), |_| {}, |_, _, _| {})
}

struct Bound {
    table: Rc<FolderTable>,
    store: Rc<ReviewStore>,
    shots: Arc<Vec<Shot>>,
    saving: Rc<RefCell<LibrarySaving>>,
}
impl Bound {
    fn new(node: &Node, visible: usize) -> Self {
        let table = Rc::new(FolderTable::new());
        table.land_open(node.path.to_str().unwrap(), false);
        let shots = Arc::new(
            (0..visible)
                .map(|i| node.record.shot(&node.path, i))
                .collect::<Vec<_>>(),
        );
        let ids = Arc::new(ShotIndex::first(visible).owned_by(node.record.folder));
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(ids.clone(), vec![0; visible], vec![0; visible]);
        let list = Arc::new(Mutex::new(identity::LiveList::new(shots.clone(), ids)));
        let saving = crate::library_persistence::bind(
            Rc::new(Cell::new(0)),
            table.clone(),
            list,
            store.clone(),
            Rc::new(|| {}),
        );
        Self {
            table,
            store,
            shots,
            saving,
        }
    }
}

#[test]
fn ordinary_edit_before_tick_gets_the_rolls_complete_folder_and_keeps_the_later_edit() {
    let tree = Tree::new(&std::env::temp_dir(), &[2, 1]);
    let parked = Bound::new(tree.node(0), 1);
    let keys = [key(0, 0), key(1, 0), key(0, 1)];
    let batch = parked
        .saving
        .borrow_mut()
        .mark_many(&tree.fixture_marks(&keys), LibraryMark::Flag(true));
    assert!(batch.changed.iter().map(|v| v.0).eq(keys));
    let row = parked.table.row();
    assert!(row.leftovers.borrow()[tree.name(0, 1)].flag);
    let id = parked.store.id_at(0).unwrap();
    parked
        .store
        .edit(id, &|_| Review {
            rating: 5,
            mark: MARK_REJECT,
        })
        .unwrap();
    assert!(!parked.saving.borrow().contains(tree.dir(0)));
    assert!(parked.saving.borrow().contains(tree.dir(1)));
    let writer = TestWriter::new();
    let index = parked.store.index();
    let view = support::RowView {
        row: &row,
        shots: &parked.shots,
        folders: index.folders(),
        ratings: &parked.store.ratings(),
        marks: &parked.store.marks(),
        xmp_sync: false,
    };
    assert_eq!(
        support::save_row(SaveReason::Quitting, &view, |d, b| writer.enqueue(d, b)),
        RowSaved::Written
    );
    parked
        .saving
        .borrow_mut()
        .flush_all(|d, b| writer.enqueue(d, b));
    support::writer_barrier(Duration::from_secs(10));
    writer.run(0);
    let saved = tree.saved(0);
    assert!(saved.photos[tree.name(0, 1)].flag);
    assert_eq!(
        saved.photos[tree.name(0, 0)],
        Sel {
            rating: 5,
            flag: false,
            reject: true
        }
    );
    assert!(tree.saved(1).photos[tree.name(1, 0)].flag);
}

#[test]
fn immediate_quit_saves_the_right_same_named_photo_and_leaves_clean_sessions_alone() {
    let tree = Tree::new(&std::env::temp_dir(), &[2, 2, 1]);
    let writer = TestWriter::new();
    let mut s = saving();
    let first = s
        .mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Flag(true))
        .unwrap()
        .unwrap();
    let id = s.resolve(tree.fixture_photo(key(1, 0))).unwrap();
    assert_ne!(first.id, id);
    assert!(s
        .mark_id(tree.node(1), first.id, LibraryMark::Rating(4))
        .is_err());
    s.mark_id(tree.node(1), id, LibraryMark::Reject(true))
        .unwrap();
    let result = s.mark_many(
        &tree.fixture_marks(&[key(1, 0), key(0, 1)]),
        LibraryMark::Rating(4),
    );
    assert_eq!(result.changed.len(), 2);
    assert!(s
        .mark_one(tree.fixture_photo(key(2, 0)), LibraryMark::Rating(0))
        .unwrap()
        .is_none());
    s.flush_all(|dir, bytes| writer.enqueue(dir, bytes));
    assert_eq!(writer.queued.get(), 2);
    writer.run(0);
    let (a, b) = (tree.saved(0), tree.saved(1));
    assert!(a.photos[tree.name(0, 0)].flag && !a.photos[tree.name(0, 0)].reject);
    assert_eq!(a.photos[tree.name(0, 0)].rating, 0);
    assert_eq!(a.photos[tree.name(0, 1)].rating, 4);
    assert!(b.photos[tree.name(1, 0)].reject && !b.photos[tree.name(1, 0)].flag);
    assert_eq!(b.photos.len(), 1);
    assert!(!support::review_data_exists(tree.dir(2)));
    s.flush_all(|_, _| panic!("settled clean session was written again"));
}

#[test]
fn damaged_folder_refuses_its_selection_while_the_other_folders_save() {
    let tree = Tree::new(&std::env::temp_dir(), &[2, 1]);
    let target = tree.dir(0).join(SELECTION_FILE);
    fs::write(&target, b"{").unwrap();
    // Even with a usable old-name file beside it, the damaged actual write target is protected.
    fs::write(tree.dir(0).join(LEGACY_SELECTION_FILE), b"{}").unwrap();
    let writer = TestWriter::new();
    let mut s = saving();
    let result = s.mark_many(
        &tree.fixture_marks(&[key(0, 0), key(1, 0), key(0, 1)]),
        LibraryMark::Flag(true),
    );
    assert_eq!(result.refused, BTreeMap::from([(0, PeekWhy::Damaged)]));
    assert_eq!(result.changed.len(), 1);
    assert!(!s.contains(tree.dir(0)));
    assert_eq!(s.failed_dirs().count(), 0);
    s.flush_dirty(|dir, bytes| writer.enqueue(dir, bytes));
    writer.run(0);
    assert!(tree.saved(1).photos[tree.name(1, 0)].flag);
    assert_eq!(fs::read(target).unwrap(), b"{");
    assert_eq!(fs::read_dir(tree.dir(0)).unwrap().count(), 2);
}

#[test]
fn refusal_before_quit_keeps_edits_until_a_safe_read_and_handover() {
    let tree = Tree::new(&std::env::temp_dir(), &[1]);
    let dir = tree.dir(0);
    let target = dir.join(LEGACY_SELECTION_FILE);
    let name = tree.name(0, 0).to_string();
    let extra = format!("extra-{}", 7);
    let external = serde_json::json!({ "photos": {name.clone(): {"flag":true}, extra.clone(): {"rating":2}},
        "rotations": {extra.clone():1}, "sort":"name.asc" });
    let writer = TestWriter::new();
    let mut s = saving();
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(5))
        .unwrap();
    fs::write(&target, b"{").unwrap();
    assert!(s
        .handover(dir, |_, _| panic!("write to unreadable target"))
        .is_none());
    assert_eq!(s.failed_dirs().count(), 1);
    assert_eq!(s.dirty_dirs().count(), 1);
    assert!(s.contains(dir));
    fs::write(&target, serde_json::to_vec(&external).unwrap()).unwrap();
    assert!(s.flush_failed(dir, SaveReason::Leaving, |d, b| writer.enqueue(d, b)));
    writer.run(0);
    assert_eq!((s.failed_dirs().count(), s.dirty_dirs().count()), (0, 0));
    let snap = s
        .handover(dir, |_, _| panic!("clean handover queued another write"))
        .unwrap();
    assert!(!s.contains(dir));
    assert!(snap == tree.saved(0));
    assert_eq!(
        snap.photos[&name],
        Sel {
            rating: 5,
            flag: true,
            reject: false
        }
    );
    assert_eq!(snap.photos[&extra].rating, 2);
    assert_eq!(snap.rotations[&extra], 1);
    assert_eq!(
        snap.attrs,
        FolderAttrs {
            sort: Some("name.asc".into()),
            ..Default::default()
        }
    );
    assert!(!dir.join(SELECTION_FILE).exists());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn newer_ledger_snapshot_preserves_other_fields_on_the_edited_photo() {
    let tree = Tree::new(&std::env::temp_dir(), &[1]);
    let name = tree.name(0, 0);
    let dir = tree.dir(0);
    let writer = TestWriter::new();
    let mut s = saving();
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(3))
        .unwrap();
    let newer = serde_json::json!({ "photos": {name: {"reject":true}} });
    writer
        .enqueue(dir, serde_json::to_vec(&newer).unwrap())
        .unwrap();
    s.flush_dirty(|d, b| writer.enqueue(d, b));
    writer.run(0);
    assert_eq!(
        tree.saved(0).photos[name],
        Sel {
            rating: 3,
            flag: false,
            reject: true
        }
    );
}

#[test]
fn a_retained_id_follows_its_primary_path_through_a_changed_library_listing() {
    let tree = Tree::new(&std::env::temp_dir(), &[2]);
    let node = tree.node(0);
    let mut s = saving();
    let id = s
        .mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(3))
        .unwrap()
        .unwrap()
        .id;
    let mut list = node.record.shots(&node.path);
    list.reverse();
    let new = Node::saving_fixture(0, node.path.as_ref().clone(), &list);
    let edit = s
        .mark_id(&new, id, LibraryMark::Flag(true))
        .unwrap()
        .unwrap();
    assert_eq!((edit.position, edit.before.rating), (1, 3));
    let writer = TestWriter::new();
    s.flush_dirty(|d, b| writer.enqueue(d, b));
    writer.run(0);
    let saved = tree.saved(0);
    assert_eq!(saved.photos.len(), 1);
    assert_eq!(
        saved.photos[tree.name(0, 0)],
        Sel {
            rating: 3,
            flag: true,
            reject: false
        }
    );
}

#[test]
fn rescue_forces_a_dirty_folder_even_back_at_baseline_and_skips_the_clean_one() {
    let tree = Tree::new(&std::env::temp_dir(), &[1, 1]);
    let dir = tree.dir(0);
    let name = tree.name(0, 0);
    let initial = serde_json::json!({ "photos": {name: {"rating":2}}, "rotations": {name:2} });
    fs::write(
        dir.join(SELECTION_FILE),
        serde_json::to_vec(&initial).unwrap(),
    )
    .unwrap();
    let writer = TestWriter::new();
    let mut s = saving();
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(4))
        .unwrap();
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(2))
        .unwrap();
    s.resolve(tree.fixture_photo(key(1, 0))).unwrap();
    s.rescue_dirty(|d, b| writer.enqueue(d, b));
    assert_eq!(writer.queued.get(), 1);
    writer.run(0);
    let saved = tree.saved(0);
    assert_eq!((saved.photos[name].rating, saved.rotations[name]), (2, 2));
    assert!(!support::review_data_exists(tree.dir(1)));
}

#[test]
fn clearing_an_earlier_save_survives_an_external_change_to_the_same_photos_flag() {
    let tree = Tree::new(&std::env::temp_dir(), &[1]);
    let writer = TestWriter::new();
    let mut s = saving();
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(4))
        .unwrap();
    s.flush_dirty(|d, b| writer.enqueue(d, b));
    writer.run(0);
    s.mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Rating(0))
        .unwrap();
    let name = tree.name(0, 0);
    let external = serde_json::json!({ "photos":{name:{"rating":4,"flag":true}} });
    fs::write(
        tree.dir(0).join(SELECTION_FILE),
        serde_json::to_vec(&external).unwrap(),
    )
    .unwrap();
    s.flush_dirty(|d, b| writer.enqueue(d, b));
    writer.run(0);
    assert_eq!(
        tree.saved(0).photos[name],
        Sel {
            rating: 0,
            flag: true,
            reject: false
        }
    );
}

/// Resolving a tile or clearing an unset flag can own a clean session. The ordinary edit
/// arriving before the next tick still has to acquire that folder first.
#[test]
fn resolving_without_changing_a_mark_hands_back_before_a_photo_edit() {
    let tree = Tree::new(&std::env::temp_dir(), &[1]);
    let node = &tree.folders[&0];
    let parked = Bound::new(node, 1);
    assert!(parked
        .saving
        .borrow_mut()
        .mark_one(tree.fixture_photo(key(0, 0)), LibraryMark::Flag(false))
        .unwrap()
        .is_none());
    let id = parked.store.id_at(0).unwrap();
    assert!(
        parked
            .store
            .edit(id, &|r| Review { rating: 3, ..r })
            .unwrap()
            .changed
    );
    assert!(!parked.saving.borrow().contains(tree.dir(0)));
    assert_eq!(parked.store.rating_at(0), 3);
}

/// F20.2. Filtering the writer's records to Library tickets misses the open
/// photo folder's failed save and allows the first close to lose the rating.
#[test]
fn photo_close_waits_for_the_open_folders_failed_save() {
    // Exact counts need an isolated process. Writer records outlive their tests.
    const CHILD: &str = "FALCON_TEST_PHOTO_CLOSE";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("photo_close_waits_for_the_open_folders_failed_save")
            .env(CHILD, "1").output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
        return;
    }
    let tree = Tree::new(&std::env::temp_dir(), &[1, 1]);
    let photo = Bound::new(tree.node(0), 1);
    let row = photo.table.row();
    let index = photo.store.index();
    let poll = |dirty| crate::library_persistence::state(false).with_photo(&row, &photo.store, dirty);
    let writer = TestWriter::new();
    writer.enqueue(tree.dir(1), b"{}".to_vec()).unwrap();
    writer.run(usize::MAX);
    assert_eq!(support::review_final_status(tree.dir(1)), Some(ReviewSaveStatus::Failed));
    assert!(!poll(false).defer_close(&Cell::new(false)), "no wait on an old photo folder");
    let empty = ReviewStore::new(photo.table.clone());
    assert_eq!(crate::library_persistence::state(false).with_photo(&row, &empty, true).outstanding(), 0);
    support::note_review_load(tree.dir(0), support::ReviewLoad::Unresolved(support::ReviewUnreadable::ReadError));
    assert_eq!(poll(true).outstanding(), 0, "no local marks in the unreadable folder");
    support::note_review_load(tree.dir(0), support::ReviewLoad::Absent);
    let id = photo.store.id_at(0).unwrap();
    photo.store.edit(id, &|r| Review { rating: 4, ..r }).unwrap();
    let save = || {
        let view = support::RowView {
            row: &row,
            shots: &photo.shots,
            folders: index.folders(),
            ratings: &photo.store.ratings(),
            marks: &photo.store.marks(),
            xmp_sync: false,
        };
        support::save_row(SaveReason::Quitting, &view, |d, b| writer.enqueue(d, b))
    };
    assert!(poll(true).defer_close(&Cell::new(false)), "the edit predates its first flush");
    assert_eq!(save(), RowSaved::Written);
    assert!(poll(false).defer_close(&Cell::new(false)), "queued is not saved");
    writer.run(usize::MAX);
    assert_eq!(support::review_final_status(tree.dir(0)), Some(ReviewSaveStatus::Failed));
    let close = Cell::new(false);
    let saves = poll(false);
    assert!(saves.defer_close(&close), "first close must wait for the failed photo save");
    assert!(!poll(false).defer_close(&close));
    assert_eq!(saves.outstanding(), 1);
    assert_eq!(crate::library_notices::close_words(saves.outstanding(), &saves.failed),
        "Marks in 00000 could not be saved. Close again to close anyway");
    assert!(crate::library_notices::failed_folders().is_empty(), "no duplicate Library error");
    let both = crate::library_persistence::state(true).with_photo(&row, &photo.store, false);
    assert_eq!((both.outstanding(), both.failed.len()), (2, 2), "count each complete path once");
    photo.store.edit(id, &|r| Review { rating: 5, ..r }).unwrap();
    assert_eq!(save(), RowSaved::Written);
    let retry = poll(false);
    assert_eq!(retry.outstanding(), 1);
    assert!(retry.failed.is_empty());
    writer.run(0);
    assert_eq!(poll(false).outstanding(), 0, "acknowledgement releases the close");
    assert_eq!(tree.saved(0).photos[tree.name(0, 0)].rating, 5);
}

#[test]
fn close_waits_for_dirty_and_queued_folders_and_accepts_an_explicit_repeat() {
    let _lock = support::SAVE_STATE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tree = Tree::new(&std::env::temp_dir(), &[1, 1]);
    let bound = Bound::new(&tree.folders[&0], 1);
    let latch = Cell::new(false);
    let mut state = bound.saving.borrow_mut();
    state.mark_many(
        &tree.fixture_marks(&[key(0, 0), key(1, 0)]),
        LibraryMark::Rating(3),
    );
    drop(state);
    assert!(crate::library_persistence::state(true).defer_close(&latch));
    assert!(!crate::library_persistence::state(true).defer_close(&latch));
    let writer = TestWriter::new();
    bound
        .saving
        .borrow_mut()
        .flush_all(|d, b| writer.enqueue(d, b));
    for dir in [tree.dir(0), tree.dir(1)] {
        assert_eq!(
            support::review_final_status(dir),
            Some(ReviewSaveStatus::Pending)
        );
    }
    assert!(crate::library_persistence::state(true).outstanding() >= 2);
    writer.run(usize::MAX);
    assert!(crate::library_persistence::state(true).failed.len() >= 2);
    bound
        .saving
        .borrow_mut()
        .flush_all(|d, b| writer.enqueue(d, b));
    writer.run(0);
    for dir in [tree.dir(0), tree.dir(1)] {
        assert_eq!(
            support::review_final_status(dir),
            Some(ReviewSaveStatus::Saved)
        );
    }
}

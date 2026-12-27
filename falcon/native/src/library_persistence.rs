//! The window owns the Library's writable sessions. Ordinary photo commands and saves keep
//! their current row. Handover uses complete review data even when a worker started its read
//! before the last roll edit.
use crate::{
    folder_table::FolderTable,
    identity::{FolderIx, LiveList, ShotId, ShotIndex},
    library_saving::LibrarySaving,
    review_peek::ReviewSnapshot,
    review_store::{Review, ReviewStore},
    roll_model::Node,
    support::{self, ReviewSaveStatus},
    *,
};
use std::rc::Weak;

struct ParkedReview {
    folder: Weak<crate::folder_table::FolderRow>,
    photos: std::sync::Weak<Vec<Shot>>,
    index: std::sync::Weak<ShotIndex>,
    store: Weak<ReviewStore>,
    attrs: FolderAttrs,
    turns: BTreeMap<String, u8>,
}

thread_local! {
    static PARKED: RefCell<Option<ParkedReview>> = const { RefCell::new(None) };
    static ROTATIONS: RefCell<Weak<RotState>> = const { RefCell::new(Weak::new()) };
    static SAVING: RefCell<Weak<RefCell<LibrarySaving>>> = const { RefCell::new(Weak::new()) };
}

/// Access for Library commands on the window thread. The caller captures the displayed
/// snapshot before borrowing the sessions, and releases both borrows before updating the view.
pub(crate) fn sessions() -> Option<Rc<RefCell<LibrarySaving>>> {
    SAVING.with(|slot| slot.borrow().upgrade())
}

type Places = HashMap<FolderIx, HashMap<String, ShotId>>;

pub(crate) fn track_photo_turns(rot: &Rc<RotState>) {
    ROTATIONS.with(|slot| *slot.borrow_mut() = Rc::downgrade(rot));
}

/// Include a photo-window turn that has not reached its review writer yet.
pub(crate) fn photo_turns() -> Option<(FolderIx, BTreeMap<String, u8>)> {
    ROTATIONS.with(|slot| {
        let row = slot.borrow().upgrade()?.row();
        Some((row.folder, row.turns_snapshot()))
    })
}

/// The ordinary store can receive a key before the next tick. Install this at the ownership
/// boundary, including clean resolutions and a new list whose handover is still refused.
pub(crate) fn arm_photo(
    row: Rc<crate::folder_table::FolderRow>,
    photos: Arc<Vec<Shot>>,
    index: Arc<ShotIndex>,
    review: &Rc<ReviewStore>,
    attrs: FolderAttrs,
    turns: BTreeMap<String, u8>,
) {
    PARKED.with(|slot| {
        *slot.borrow_mut() = Some(ParkedReview {
            folder: Rc::downgrade(&row),
            photos: Arc::downgrade(&photos),
            index: Arc::downgrade(&index),
            store: Rc::downgrade(review),
            attrs,
            turns,
        });
    });
    review.before_next_photo_edit(move |store| {
        if Arc::ptr_eq(&store.index(), &index) {
            resume_photo(&row, &photos, store);
            !owns(Path::new(&row.spelling))
        } else {
            true
        }
    });
}

/// A turn or Apply in the one-folder view must wait until its own folder has been handed back.
pub(crate) fn photo_rotation_held() -> bool {
    let folder = ROTATIONS.with(|slot| slot.borrow().upgrade().map(|rot| rot.row().folder));
    folder.is_some_and(|folder| sessions().is_some_and(|s| s.borrow().rotation_holds(folder)))
}

/// The final drain releases all its folders together. Only the row whose one-folder list is
/// still installed gets the ordinary writer back; a later landing reads its own saved snapshot.
pub(crate) fn return_released_photo(manager: &Rc<RefCell<LibrarySaving>>, released: &HashSet<FolderIx>) {
    if !crate::library_open::recording_allowed()
        || !sessions().is_some_and(|bound| Rc::ptr_eq(manager, &bound))
    {
        return;
    }
    let photo = PARKED.with(|slot| {
        let slot = slot.borrow();
        let parked = slot.as_ref()?;
        let row = parked.folder.upgrade()?;
        let store = parked.store.upgrade()?;
        if !released.contains(&row.folder) || !parked.index.ptr_eq(&Arc::downgrade(&store.index())) {
            return None;
        }
        Some((row, parked.photos.upgrade()?, store))
    });
    if let Some((row, photos, store)) = photo {
        resume_photo(&row, &photos, &store);
    }
}

pub(crate) fn bind(
    generation: Rc<Cell<u64>>,
    folders: Rc<FolderTable>,
    live: Arc<Mutex<LiveList>>,
    review: Rc<ReviewStore>,
    flush_photo: Rc<dyn Fn()>,
) -> Rc<RefCell<LibrarySaving>> {
    let photo_folders = folders.clone();
    let photo_live = live.clone();
    let photo_store = review.clone();
    let before = move |dir: &Path| {
        if Path::new(&photo_folders.row().spelling) == dir
            && crate::review_peek::writable_peek(dir).is_ok()
        {
            flush_photo();
            let row = photo_folders.row();
            let (photos, index) = photo_live
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .snapshot();
            arm_photo(row.clone(), photos, index, &photo_store, row.attrs.borrow().clone(), row.turns_snapshot());
        }
    };
    let mut_cache = RefCell::new((std::sync::Weak::<ShotIndex>::new(), Places::new()));
    let mirror = move |node: &Node, place: usize, value: Review| {
        let folder = node.record.folder;
        let Some(row) = folders.row_of(folder) else {
            return;
        };
        let name = node.record.name(place);
        let id = {
            let list = live.lock().unwrap_or_else(|e| e.into_inner());
            let index = list.index();
            let mut cache = mut_cache.borrow_mut();
            if !cache.0.ptr_eq(&Arc::downgrade(index)) {
                cache.0 = Arc::downgrade(index);
                cache.1.clear();
                for (i, shot) in list.iter().enumerate() {
                    if let (Some(folder), Some(id)) = (index.folder_at(i), index.id_at(i)) {
                        cache
                            .1
                            .entry(folder)
                            .or_default()
                            .insert(shot.name.clone(), id);
                    }
                }
            }
            cache
                .1
                .get(&folder)
                .and_then(|names| names.get(name))
                .copied()
        };
        if let Some(id) = id {
            review.reflect(id, value);
            row.xmp_journal
                .borrow_mut()
                .insert(name.to_owned(), value.rating.clamp(0, 5) as u8);
        } else {
            let saved = Sel {
                rating: value.rating.clamp(0, 5) as u8,
                flag: value.mark & MARK_FLAG != 0,
                reject: value.mark & MARK_REJECT != 0,
            };
            if saved == Sel::default() {
                row.leftovers.borrow_mut().remove(name);
            } else {
                row.leftovers.borrow_mut().insert(name.to_owned(), saved);
            }
        }
    };
    let saving = Rc::new(RefCell::new(LibrarySaving::new(generation, before, mirror)));
    SAVING.with(|slot| *slot.borrow_mut() = Rc::downgrade(&saving));
    saving
}

/// Submit dirty rating changes for the folders covered by the file worker's barrier.
pub(crate) fn flush_ratings(dirs: &[PathBuf]) {
    if let Some(saving) = sessions() { saving.borrow_mut().flush_ratings(dirs); }
}

pub(crate) fn owns(dir: &Path) -> bool {
    sessions().is_some_and(|s| s.borrow().contains(dir))
}

fn handover(dir: &Path) -> Option<ReviewSnapshot> {
    sessions()?
        .borrow_mut()
        .handover(dir, support::enqueue_library_review)
}

/// A failed write can leave the departing session as the only complete, authoritative copy.
/// Carry its values into the view while retaining the session for retry.
pub(crate) fn landing_review(
    dir: &Path,
) -> Option<(ReviewSnapshot, support::ReviewLoad, bool, bool)> {
    let state = sessions()?;
    let mut state = state.borrow_mut();
    if !state.contains(dir) {
        return None;
    }
    let snapshot = state
        .handover(dir, support::enqueue_library_review)
        .or_else(|| state.retained_snapshot(dir))?;
    let pending = support::unsaved_review_bytes(dir).is_some();
    let present = pending || support::review_write_target(dir).is_file();
    let load = if support::review_data_unresolved(dir) {
        support::ReviewLoad::Unresolved(support::ReviewUnreadable::ReadError)
    } else if present {
        support::ReviewLoad::Loaded
    } else {
        support::ReviewLoad::Absent
    };
    Some((snapshot, load, present, pending))
}

/// A scan may have read before the roll's last mark. Its complete folder data replaces that
/// early read at the actual landing, before sorting and assigning ids.
pub(crate) fn refresh_scan(done: &mut support::ScanDone) {
    let Some((snapshot, load, present, pending)) = landing_review(&done.dir) else {
        return;
    };
    (done.ratings, done.marks) = support::apply_selection(&snapshot.photos, &done.shots);
    done.extra = support::selection_leftover(snapshot.photos, &done.shots);
    done.attrs = snapshot.attrs;
    done.rotations = snapshot.rotations;
    done.from_ledger = pending;
    done.had_file = present;
    done.review_load = load;
}

#[derive(Clone, Copy)]
pub(crate) enum Flush {
    Tick,
    Rescue,
    Quit,
}

/// A pass always gives the ordinary view its original save when it owns the row. Library
/// edits have their own complete folder snapshot, including records outside the photo list.
pub(crate) fn flush(
    reason: Flush,
    library: bool,
    photo_dir: &Path,
    photo_writable: bool,
    ordinary: impl FnOnce(),
) {
    let Some(state) = sessions() else {
        ordinary();
        return;
    };
    let mut saving = state.borrow_mut();
    let owns_photo = saving.contains(photo_dir);
    if !owns_photo {
        ordinary();
    }
    let outstanding = support::outstanding_reviews(library);
    // A retry submitted after the regular pass belongs to the same multi-folder save.
    let _submission = crate::library_ratings::SubmissionGuard::begin(!outstanding.is_empty());
    if !matches!(reason, Flush::Rescue) { support::retry_library_sidecars(); }
    match reason {
        Flush::Quit => {
            saving.flush_all(support::enqueue_library_review);
        }
        Flush::Rescue => {
            saving.rescue_dirty(support::enqueue_library_review);
        }
        Flush::Tick => {
            saving.flush_dirty(support::enqueue_library_review);
        }
    }
    for (dir, status, ticket) in outstanding {
        if status != ReviewSaveStatus::Failed || (!owns_photo && photo_writable && dir == photo_dir)
        {
            continue;
        }
        if support::review_final_status(&dir) != Some(ReviewSaveStatus::Failed) {
            continue;
        }
        let retry_reason = if matches!(reason, Flush::Rescue) { support::SaveReason::Rescue } else { support::SaveReason::Leaving };
        if !saving.flush_failed(&dir, retry_reason, support::enqueue_library_review) {
            support::retry_library_ticket(&dir, ticket);
        }
    }
}

/// One poll for the close decision and its words. Count each complete folder path once,
/// including a refused re-read of a dirty row and bytes whose writer failed after handover.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct SaveState {
    outstanding: HashSet<PathBuf>,
    pub(crate) failed: Vec<PathBuf>,
}

pub(crate) enum PhotoSave<'a> {
    Writable(&'a Path),
    BlockedEdits(&'a Path),
}

/// Close and folder replacement must agree on whether this window holds the
/// only copy. An unresolved visit starts with no marks or turns. Ask what
/// remains after edits, Undo and any refused flush. The edit counter also
/// tracks panel layout and resume position.
pub(crate) fn photo_save<'a>(row: &'a crate::folder_table::FolderRow, review: &ReviewStore) -> Option<PhotoSave<'a>> {
    let index = review.index();
    let dir = Path::new(row.save_target(index.len())?);
    if !crate::library_open::recording_allowed() || index.folder_at(0) != Some(row.folder) || owns(dir) {
        return None;
    }
    if !support::review_data_unresolved(dir) { return Some(PhotoSave::Writable(dir)); }
    let edited = review.ratings().iter().any(|&r| r > 0) || review.marks().iter().any(|&m| m != 0)
        || !row.leftovers.borrow().is_empty() || row.rotations.borrow().values().any(|t| t & 3 != 0);
    edited.then_some(PhotoSave::BlockedEdits(dir))
}

impl SaveState {
    /// Only the loaded photo row joins the Library's obligations. A refused
    /// save has no writer ticket, but its edits need the same close warning.
    /// The first close can arrive before the edit's first tick or during a return read.
    pub(crate) fn with_photo(mut self, row: &crate::folder_table::FolderRow, review: &ReviewStore, unflushed: bool) -> Self {
        let (dir, status) = match photo_save(row, review) {
            None => return self,
            Some(PhotoSave::BlockedEdits(dir)) => (dir, Some(ReviewSaveStatus::Failed)),
            Some(PhotoSave::Writable(dir)) => (dir, support::review_final_status(dir)),
        };
        if unflushed || matches!(status, Some(ReviewSaveStatus::Pending | ReviewSaveStatus::Failed)) {
            self.outstanding.insert(dir.to_owned());
        }
        if status == Some(ReviewSaveStatus::Failed) && !self.failed.iter().any(|d| d == dir) {
            self.failed.push(dir.to_owned());
        }
        self
    }

    pub(crate) fn outstanding(&self) -> usize { self.outstanding.len() }

    /// All user-initiated close routes share the same latch. A repeat proceeds to shutdown.
    pub(crate) fn defer_close(&self, quit_when_idle: &Cell<bool>) -> bool {
        if quit_when_idle.get() || self.outstanding.is_empty() { return false; }
        quit_when_idle.set(true);
        true
    }
}

pub(crate) fn state(library: bool) -> SaveState {
    use std::collections::HashSet;
    let mut owing = HashSet::new();
    let mut failed = HashSet::new();
    for (dir, status, _) in support::outstanding_reviews(library) {
        if status == ReviewSaveStatus::Failed {
            failed.insert(dir.clone());
        }
        owing.insert(dir);
    }
    for (dir, sidecar_failed) in crate::library_ratings::outstanding() {
        if sidecar_failed { failed.insert(dir.clone()); }
        owing.insert(dir);
    }
    if let Some(saving) = sessions() {
        let saving = saving.borrow();
        owing.extend(saving.dirty_dirs().map(Path::to_owned));
        failed.extend(saving.failed_dirs().map(Path::to_owned));
    }
    owing.extend(failed.iter().cloned());
    SaveState {
        outstanding: owing,
        failed: failed.into_iter().collect(),
    }
}

/// The Library has just been left for the photo view (the window's tick, on the edge, whatever the
/// way: the title bar's switch, a photo opened from the roll). The parked folder is handed back
/// (`resume_photo`) while recording is allowed, and the photo's stars, flag and reject show what
/// its store holds now (a mark made on it in the roll), as a navigation publishes them; in compare
/// the focused half's feed owns those controls.
pub(crate) fn returned_to_photo(
    app: &crate::ui::MainWindow,
    row: &crate::folder_table::FolderRow,
    shots: &[Shot],
    store: &ReviewStore,
    cur: usize,
) {
    if crate::library_open::recording_allowed() {
        resume_photo(row, shots, store);
    }
    if !app.get_compare() && cur < store.marks().len() {
        support::sync_cull_ui(app, store.rating_at(cur), store.marks_at(cur));
    }
}

/// Returning to the parked ordinary list can happen without installing a new list. Hand its
/// folder back before another ordinary save. If a read is refused the session keeps its edits.
pub(crate) fn resume_photo(
    row: &crate::folder_table::FolderRow,
    shots: &[Shot],
    store: &ReviewStore,
) {
    let dir = Path::new(&row.spelling);
    if !owns(dir) { return; }
    let stamp = crate::review_peek::return_stamp(dir).ok();
    let Some(snapshot) = handover(dir) else {
        return;
    };
    let index = store.index();
    let (mut ratings, mut marks) = (store.ratings().to_vec(), store.marks().to_vec());
    support::apply_selection_of(
        row.folder,
        &snapshot.photos,
        shots,
        &index.folders(),
        &mut ratings,
        &mut marks,
    );
    support::reseed_xmp_journal(shots, &ratings, &row.xmp_journal);
    *row.baseline.borrow_mut() =
        support::selection_dirty_json_on_ui(&snapshot.photos, &snapshot.rotations, &snapshot.attrs).into();
    PARKED.with(|slot| {
        let Some(base) = slot.take() else { return };
        if !std::ptr::eq(base.folder.as_ptr(), row) {
            return;
        }
        let mut attrs = row.attrs.borrow_mut();
        if attrs.sort == base.attrs.sort {
            attrs.sort.clone_from(&snapshot.attrs.sort);
        }
        if attrs.resume_shot == base.attrs.resume_shot {
            attrs.resume_shot.clone_from(&snapshot.attrs.resume_shot);
        }
        if attrs.panel_min == base.attrs.panel_min {
            attrs.panel_min = snapshot.attrs.panel_min;
        }
        let mut turns = row.rotations.borrow_mut();
        for name in base.turns.keys().chain(snapshot.rotations.keys()) {
            if turns.get(name) == base.turns.get(name) {
                if let Some(delta) = snapshot.rotations.get(name) {
                    turns.insert(name.clone(), *delta);
                } else {
                    turns.remove(name);
                }
            }
        }
        ROTATIONS.with(|slot| {
            if let Some(rot) = slot.borrow().upgrade() {
                *rot.delta_idx.borrow_mut() = shots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, shot)| turns.get(&shot.name).map(|delta| (i, *delta)))
                    .collect();
            }
        });
    });
    *row.leftovers.borrow_mut() =
        support::selection_leftover_of(row.folder, snapshot.photos.clone(), shots, &index.folders());
    row.photo_review.borrow_mut().opened(snapshot, stamp, support::unsaved_review_bytes(dir).is_some());
    row.had_file.set(
        support::unsaved_review_bytes(dir).is_some() || support::review_write_target(dir).is_file(),
    );
    store.install(index, ratings, marks);
}

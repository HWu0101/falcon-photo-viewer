//! Mark a photo using its originating roll record. A private table owns complete folder sessions
//! independently of the photo window. Only edited folders enter the regular persistence walk.
//! The interface keeps the returned identities and previous values for a grouped Undo.

use crate::{
    folder_table::FolderTable,
    head_service::PhotoKey,
    identity::{self, FolderIx, ShotId, ShotIndex},
    library_record::FolderRecord,
    review_peek::{PeekWhy, ReviewSnapshot},
    review_session::FolderSession,
    review_store::{Edited, Review, ReviewStore},
    roll_model::{FilePhoto, MarkSelection, Node},
    support::{self, ReviewSaveStatus, RowSaved, SaveReason},
    MARK_FLAG, MARK_REJECT,
};
use falcon_decode::Shot;
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryMark {
    Rating(i32),
    Flag(bool),
    Reject(bool),
}

impl LibraryMark {
    fn apply(self, was: Review) -> Review {
        match self {
            Self::Rating(rating) => Review {
                rating: rating.clamp(0, 5),
                ..was
            },
            Self::Flag(true) => Review {
                mark: MARK_FLAG,
                ..was
            },
            Self::Reject(true) => Review {
                mark: MARK_REJECT,
                ..was
            },
            Self::Flag(false) => Review {
                mark: was.mark & !MARK_FLAG,
                ..was
            },
            Self::Reject(false) => Review {
                mark: was.mark & !MARK_REJECT,
                ..was
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkRefusal {
    UnknownPhoto,
    ReviewFile(PeekWhy),
}

pub(crate) struct MarkBatch<E = Edited> {
    pub(crate) changed: Vec<(PhotoKey, E)>,
    /// Each protected folder appears once, even when the selection includes many of its photos.
    pub(crate) refused: BTreeMap<u32, PeekWhy>,
    pub(crate) missing: Vec<PhotoKey>,
}

/// The old and new pending quarter turns of one resolved photo.
#[derive(Clone, Copy)]
pub(crate) struct Turned {
    pub(crate) id: ShotId,
    pub(crate) before: u8,
    /// Read by the photo view's copy of a Library turn (`roll_turns.rs`).
    pub(crate) after: u8,
}

#[derive(Clone, Copy)]
pub(crate) enum Turn {
    By(i32),
    To(u8),
}

struct Live {
    dir: Arc<PathBuf>,
    session: FolderSession,
    store: ReviewStore,
    shots: Vec<Shot>,
    record: Arc<FolderRecord>,
    /// The read installed in `shots`. A later read can be known before any requested row needs a relist.
    installed_read: u64,
    gone: HashMap<PathBuf, ShotId>,
    ratings: crate::library_ratings::Deltas,
}

impl Live {
    fn open(table: &Rc<FolderTable>, node: &Node) -> Result<Self, PeekWhy> {
        let shots = node.record.shots(&node.path);
        let ids = ShotIndex::first(shots.len()).owned_by(node.record.folder);
        let store = ReviewStore::new(table.clone());
        store.install(Arc::new(ids), vec![0; shots.len()], vec![0; shots.len()]);
        let session = FolderSession::begin_library(table, &node.path, &shots, &store)?;
        Ok(Self {
            dir: node.path.clone(),
            session,
            store,
            shots,
            record: node.record.clone(),
            installed_read: node.record.listing_read,
            gone: HashMap::new(),
            ratings: Default::default(),
        })
    }

    /// Use the newest folder read this editing session has seen. An older display still
    /// supplies the name, never a position in that newer read. Keep the cheap same-row
    /// path until a requested photo actually needs the session's positions reassigned.
    fn resolve(&mut self, node: &Node, row: usize) -> Option<ShotId> {
        let row = if node.record.listing_read < self.record.listing_read {
            self.record.named_row(node.record.name(row))? as usize
        } else {
            if node.record.listing_read > self.record.listing_read {
                self.record = node.record.clone();
            }
            row
        };
        if self.installed_read != self.record.listing_read {
            let candidate = self.record.shot(&self.dir, row);
            if !self.shots.get(row).is_some_and(|old| {
                old.name == candidate.name
                    && identity::primary_path(old) == identity::primary_path(&candidate)
            }) {
                let shots = self.record.shots(&self.dir);
                let index =
                    ShotIndex::next(&mut self.gone, (&self.shots, &self.store.index()), &shots)
                        .owned_by(self.record.folder);
                self.session
                    .relist_library(&self.shots, &shots, Arc::new(index), &self.store);
                self.shots = shots;
                self.installed_read = self.record.listing_read;
            }
        }
        self.store.id_at(row)
    }

    /// [`Live::resolve`] that changes nothing: the photo's place in the session as it is installed now, by its row when
    /// the session holds the same listing, else by its name in the listing the session holds. `None` when the session
    /// holds a newer listing it has not installed yet, or the photo is not in it.
    #[cfg(any(target_os = "macos", test))]
    fn place_held(&self, node: &Node, row: usize) -> Option<usize> {
        let row = if node.record.listing_read == self.installed_read {
            row
        } else if self.record.listing_read == self.installed_read {
            self.record.named_row(node.record.name(row))? as usize
        } else {
            return None;
        };
        self.store.position_of(self.store.id_at(row)?)
    }
}

type SubmitRatings = dyn Fn(&Path, Vec<u8>, Arc<crate::library_ratings::Changes>) -> io::Result<()>;
type RatingSync = (Box<dyn Fn() -> bool>, Box<SubmitRatings>);
type OnEdit = dyn Fn(&Node, usize, Review);

/// A selection's keys as contiguous runs (one range for a normal folder view) by folder, in original first-appearance
/// order: one acquisition of each folder's editing session, also for a Timeline selection whose folders interleave.
fn by_folder(keys: &[PhotoKey]) -> Vec<(u32, Vec<std::ops::Range<usize>>)> {
    let mut groups: Vec<(u32, Vec<std::ops::Range<usize>>)> = Vec::new();
    let mut positions = HashMap::new();
    let mut start = 0;
    for run in keys.chunk_by(|a, b| a.folder == b.folder) {
        let folder = run[0].folder;
        let group = *positions.entry(folder).or_insert_with(|| {
            groups.push((folder, Vec::new()));
            groups.len() - 1
        });
        groups[group].1.push(start..start + run.len());
        start += run.len();
    }
    groups
}

pub(crate) struct LibrarySaving {
    table: Rc<FolderTable>,
    live: HashMap<FolderIx, Live>,
    by_path: HashMap<PathBuf, FolderIx>,
    dirty: HashSet<FolderIx>,
    failed: HashSet<FolderIx>,
    /// Keep each writable session until its background Apply receipts have been drained.
    rotation_folders: HashSet<FolderIx>,
    rotation_running: bool,
    pub(crate) jpeg_writes: rotations::JpegWrites,
    rotation_recovery: Option<PathBuf>,
    rotation_releases: std::cell::RefCell<HashMap<PathBuf, HashMap<String, u8>>>,
    generation: Rc<Cell<u64>>,
    before_first: Box<dyn Fn(&Path)>,
    on_edit: Box<OnEdit>,
    xmp: Option<RatingSync>,
}

impl LibrarySaving {
    pub(crate) fn new(
        generation: Rc<Cell<u64>>,
        before_first: impl Fn(&Path) + 'static,
        on_edit: impl Fn(&Node, usize, Review) + 'static,
    ) -> Self {
        Self {
            table: Rc::new(FolderTable::new()),
            live: HashMap::new(),
            by_path: HashMap::new(),
            dirty: HashSet::new(),
            failed: HashSet::new(),
            rotation_folders: HashSet::new(),
            rotation_running: false,
            jpeg_writes: Default::default(),
            rotation_recovery: support::config_dir().map(|p| p.join("rotation-checkpoints-v1")),
            rotation_releases: Default::default(),
            generation,
            before_first: Box::new(before_first),
            on_edit: Box::new(on_edit),
            xmp: None,
        }
    }

    pub(crate) fn sync_ratings(
        &mut self, enabled: impl Fn() -> bool + 'static,
        submit: impl Fn(&Path, Vec<u8>, Arc<crate::library_ratings::Changes>) -> io::Result<()> + 'static,
    ) {
        self.xmp = Some((Box::new(enabled), Box::new(submit)));
    }

    #[cfg(test)]
    pub(crate) fn held_turn_row(&self, folder: FolderIx) -> Option<Rc<crate::folder_table::FolderRow>> {
        self.table.row_of(folder)
    }

    pub(crate) fn pending_turns(&self, folder: FolderIx) -> Option<Arc<crate::roll_model::managed_turns::TurnChanges>> {
        self.live.get(&folder)?.session.pending_turns()
    }

    /// The pending quarter turns the editing session of `folder` holds for a photo now (`None`: no session open for
    /// that folder): the journal the photo view's copy reads after a Library Apply or Discard (`library_rotations.rs`).
    pub(crate) fn turn_of(&self, folder: FolderIx, name: &str) -> Option<u8> {
        Some(self.live.get(&folder)?.session.turn(name))
    }

    pub(crate) fn contains(&self, dir: &Path) -> bool {
        self.by_path.contains_key(dir)
    }
    pub(crate) fn rotation_holds(&self, folder: FolderIx) -> bool {
        self.rotation_folders.contains(&folder)
    }
    /// A failed handover still owns all of this folder's marks, turns and attrs in memory.
    pub(crate) fn retained_snapshot(&self, dir: &Path) -> Option<ReviewSnapshot> {
        let live = self.live.get(self.by_path.get(dir)?)?;
        Some(live.session.library_snapshot(&live.shots, &live.store))
    }
    pub(crate) fn failed_dirs(&self) -> impl Iterator<Item = &Path> {
        self.failed.iter().map(|ix| self.live[ix].dir.as_path())
    }
    pub(crate) fn dirty_dirs(&self) -> impl Iterator<Item = &Path> {
        self.dirty.iter().map(|ix| self.live[ix].dir.as_path())
    }
    /// How many folders have an editing session open (the measuring row).
    #[cfg(test)]
    pub(crate) fn open_sessions(&self) -> usize {
        self.live.len()
    }

    fn acquire(&mut self, node: &Node) -> Result<&mut Live, PeekWhy> {
        use std::collections::hash_map::Entry;
        let dir = node.path.as_path();
        match self.live.entry(node.record.folder) {
            Entry::Vacant(slot) => {
                (self.before_first)(dir);
                let live = Live::open(&self.table, node)?;
                self.by_path.insert(dir.to_owned(), node.record.folder);
                Ok(slot.insert(live))
            }
            Entry::Occupied(slot) => {
                let live = slot.into_mut();
                if support::review_data_unresolved(dir) {
                    live.session.refresh_library(&live.shots, &live.store)?;
                }
                Ok(live)
            }
        }
    }

    /// Resolve a tile in its own listing. A retained
    /// ShotId belongs to this session and becomes invalid when the session is handed over.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's single-photo and retained-ID marking calls consume it (header of library_saving.rs)"))]
    pub(crate) fn resolve(&mut self, photo: FilePhoto<'_>) -> Result<ShotId, MarkRefusal> {
        let node = photo.node();
        let row = photo.key().row as usize;
        let live = self.acquire(node).map_err(MarkRefusal::ReviewFile)?;
        live.resolve(node, row).ok_or(MarkRefusal::UnknownPhoto)
    }

    fn bump(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    /// Edit the tile's photo, even if another roll listing has since been published.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's single-photo and retained-ID marking calls consume it (header of library_saving.rs)"))]
    pub(crate) fn mark_one(
        &mut self,
        photo: FilePhoto<'_>,
        mark: LibraryMark,
    ) -> Result<Option<Edited>, MarkRefusal> {
        self.mark_at(photo.node(), photo.key().row as usize, None, mark)
    }

    fn mark_at(
        &mut self,
        node: &Node,
        row: usize,
        required: Option<ShotId>,
        mark: LibraryMark,
    ) -> Result<Option<Edited>, MarkRefusal> {
        let sync = matches!(mark, LibraryMark::Rating(_)) && self.xmp.is_some();
        let live = self.acquire(node).map_err(MarkRefusal::ReviewFile)?;
        let id = live.resolve(node, row).ok_or(MarkRefusal::UnknownPhoto)?;
        if required.is_some_and(|wanted| wanted != id) {
            return Err(MarkRefusal::UnknownPhoto);
        }
        let changed = live
            .store
            .edit(id, &|was| mark.apply(was))
            .filter(|e| e.changed);
        if let Some(edit) = changed {
            if sync {
                live.ratings.record(edit);
            }
            self.dirty.insert(node.record.folder);
            (self.on_edit)(node, row, edit.after);
            self.bump();
        }
        Ok(changed)
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's single-photo and retained-ID marking calls consume it (header of library_saving.rs)"))]
    pub(crate) fn mark_id(
        &mut self,
        node: &Node,
        id: ShotId,
        mark: LibraryMark,
    ) -> Result<Option<Edited>, MarkRefusal> {
        let live = self
            .live
            .get(&node.record.folder)
            .ok_or(MarkRefusal::UnknownPhoto)?;
        let place = live
            .store
            .position_of(id)
            .ok_or(MarkRefusal::UnknownPhoto)?;
        let row = node
            .record
            .named_row(&live.shots[place].name)
            .ok_or(MarkRefusal::UnknownPhoto)?;
        self.mark_at(node, row as usize, Some(id), mark)
    }

    /// The values the editing sessions hold now for the photos of `selection`, in its order (R57 R5, R61 A1: a group's
    /// direction, its "nothing to change" answer and its rating question read each folder's own review data, the
    /// values the mark itself changes, never what a tile shows). Each folder's session is acquired once, as
    /// [`LibrarySaving::mark_many`] acquires it (its whole local review data, never a photo); nothing is edited.
    /// `None`: its folder refused, or its session knows the photo has gone.
    pub(crate) fn values_many(&mut self, selection: &MarkSelection) -> Vec<Option<Review>> {
        let keys = selection.keys();
        let folders = selection.source().folders();
        let mut out = vec![None; keys.len()];
        for (folder, runs) in by_folder(keys) {
            let Some(node) = folders.get(&folder) else { continue };
            let Ok(live) = self.acquire(node) else { continue };
            for i in runs.into_iter().flatten() {
                let Some(id) = live.resolve(node, keys[i].row as usize) else { continue };
                if let Some(p) = live.store.position_of(id) {
                    out[i] = Some(Review { rating: live.store.rating_at(p), mark: live.store.marks_at(p) });
                }
            }
        }
        out
    }

    /// What the editing sessions OPEN NOW hold for the photos of `selection`, in its order, changing nothing (no
    /// session is opened, refreshed or relisted, no file is read): `None` for a photo whose folder has no session open
    /// (its saved values are on disk: `roll_menubar.rs` reads them off the window's thread), `Some(None)` for one its
    /// session cannot place now (the caller reads what its tile shows), `Some(Some(_))` its values. The macOS menu bar
    /// reads it each time the Library's selection or a mark changes (`roll_menubar.rs`).
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn values_held(&self, selection: &MarkSelection) -> Vec<Option<Option<Review>>> {
        let keys = selection.keys();
        let folders = selection.source().folders();
        let mut out = vec![None; keys.len()];
        for (folder, runs) in by_folder(keys) {
            let Some(node) = folders.get(&folder) else { continue };
            let Some(live) = self.live.get(&node.record.folder) else { continue };
            for i in runs.into_iter().flatten() {
                out[i] = Some(live.place_held(node, keys[i].row as usize)
                    .map(|p| Review { rating: live.store.rating_at(p), mark: live.store.marks_at(p) }));
            }
        }
        out
    }

    /// The stars the editing session OPEN NOW for `folder` holds, by photo name (`None`: no session open, its saved
    /// values are on disk): its complete snapshot, what a save of it would write (`library_snapshot`), so a photo that
    /// is not in the listing the session holds now (a listing that moved before the session relisted) keeps its stars,
    /// and a name it does not hold is unrated. Nothing is opened, refreshed or read: the sidecar catch-up
    /// (`xmp_catch_up.rs`) counts and writes from these, and reads the other folders' saved review data off the
    /// window's thread.
    pub(crate) fn ratings_held(&self, folder: FolderIx) -> Option<HashMap<String, u8>> {
        let live = self.live.get(&folder)?;
        let snapshot = live.session.library_snapshot(&live.shots, &live.store);
        Some(snapshot.photos.into_iter().map(|(name, sel)| (name, sel.rating.min(5))).collect())
    }

    /// Steps with every mark the editing sessions take in (and, in the window, with every edit the photo view makes:
    /// the two share it, `main.rs`): the sidecar catch-up counts again when it stepped since its count
    /// (`xmp_catch_up.rs`).
    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }

    /// Edit a selection in its origin order, acquiring each editing session once.
    /// Returned keys and mirror callbacks keep their positions in that original listing.
    pub(crate) fn mark_many(
        &mut self,
        selection: &MarkSelection,
        mark: LibraryMark,
    ) -> MarkBatch {
        let sync = matches!(mark, LibraryMark::Rating(_)) && self.xmp.is_some();
        let batch = self.edit_many(selection, |live, id, _| {
            let edit = live.store.edit(id, &|was| mark.apply(was)).filter(|e| e.changed)?;
            if sync { live.ratings.record(edit); }
            Some(edit)
        });
        for (key, edit) in &batch.changed {
            (self.on_edit)(&selection.source().folders()[&key.folder], key.row as usize, edit.after);
        }
        batch
    }

    /// A paired photo is one review name, just as it is for RotState::rotate.
    pub(crate) fn turn_many(&mut self, selection: &MarkSelection, turn: Turn) -> MarkBatch<Turned> {
        let mut seen = HashSet::new();
        self.edit_many(selection, |live, id, name| {
            if !seen.insert(id) { return None; }
            let before = live.session.turn(name);
            let after = match turn {
                Turn::By(n) => (before + n.rem_euclid(4) as u8) & 3,
                Turn::To(n) => n & 3,
            };
            if before == after { return None; }
            live.session.set_turn(name, after);
            Some(Turned { id, before, after })
        })
    }

    fn edit_many<E>(&mut self, selection: &MarkSelection, mut edit: impl FnMut(&mut Live, ShotId, &str) -> Option<E>) -> MarkBatch<E> {
        let keys = selection.keys();
        let folders = selection.source().folders();
        let mut batch = MarkBatch { changed: Vec::new(), refused: BTreeMap::new(), missing: Vec::new() };
        let mut changes: Vec<_> = (0..keys.len()).map(|_| None).collect();
        let mut missing = vec![false; keys.len()];
        for (folder, runs) in by_folder(keys) {
            let node = &folders[&folder];
            let live = match self.acquire(node) {
                Ok(live) => live,
                Err(why) => {
                    batch.refused.insert(folder, why);
                    continue;
                }
            };
            let mut any = false;
            for i in runs.into_iter().flatten() {
                let row = keys[i].row as usize;
                if let Some(id) = live.resolve(node, row) {
                    if let Some(e) = edit(live, id, node.record.name(row)) {
                        any = true;
                        changes[i] = Some(e);
                    }
                } else {
                    missing[i] = true;
                }
            }
            if any {
                self.dirty.insert(node.record.folder);
            }
        }
        for ((&key, change), missing) in keys.iter().zip(changes).zip(missing) {
            if let Some(edit) = change {
                batch.changed.push((key, edit));
            }
            if missing {
                batch.missing.push(key);
            }
        }
        if !batch.changed.is_empty() {
            self.bump();
        }
        batch
    }

    fn flush(
        &mut self,
        folder: FolderIx,
        reason: SaveReason<'_>,
        enqueue: &impl Fn(&Path, Vec<u8>) -> io::Result<()>,
    ) -> bool {
        let Some(live) = self.live.get_mut(&folder) else { return false };
        let rescue = matches!(reason, SaveReason::Rescue);
        let rating_writer = self.xmp.as_ref().filter(|(enabled, _)| {
            !rescue && !live.ratings.is_empty() && enabled()
        });
        let result = live.session.save_library(&live.shots, &live.store, reason, rating_writer.is_some(), |dir, bytes| {
            if let Some((_, submit)) = rating_writer {
                let changes = live.ratings.targets(&live.shots, &live.store.index());
                if !changes.is_empty() { return submit(dir, bytes, Arc::new(changes)); }
            }
            enqueue(dir, bytes)
        });
        match result {
            Ok(RowSaved::Written | RowSaved::Unchanged) => {
                if !rescue { live.ratings = Default::default(); }
                if live.ratings.is_empty() { self.dirty.remove(&folder); }
                self.failed.remove(&folder);
                true
            }
            _ => {
                self.dirty.insert(folder);
                self.failed.insert(folder);
                false
            }
        }
    }

    pub(crate) fn flush_ratings(&mut self, dirs: &[PathBuf]) {
        if !self.xmp.as_ref().is_some_and(|(enabled, _)| enabled()) { return; }
        let _submission = crate::library_ratings::SubmissionGuard::begin(dirs.len() > 1);
        for dir in dirs {
            let Some(&folder) = self.by_path.get(dir) else { continue };
            if self.dirty.contains(&folder) && !self.live[&folder].ratings.is_empty() {
                self.flush(folder, SaveReason::Leaving, &support::enqueue_library_review);
            }
        }
    }

    pub(crate) fn flush_dirty(&mut self, enqueue: impl Fn(&Path, Vec<u8>) -> io::Result<()>) {
        let _submission = crate::library_ratings::SubmissionGuard::begin(self.dirty.len() > 1);
        for folder in self.dirty.iter().copied().collect::<Vec<_>>() {
            self.flush(folder, SaveReason::Leaving, &enqueue);
        }
        self.release_saved_rotations();
    }

    pub(crate) fn rescue_dirty(&mut self, enqueue: impl Fn(&Path, Vec<u8>) -> io::Result<()>) {
        for folder in self.dirty.iter().copied().collect::<Vec<_>>() {
            self.flush(folder, SaveReason::Rescue, &enqueue);
        }
    }

    pub(crate) fn flush_failed(
        &mut self,
        dir: &Path,
        reason: SaveReason<'_>,
        enqueue: impl Fn(&Path, Vec<u8>) -> io::Result<()>,
    ) -> bool {
        let Some(&folder) = self.by_path.get(dir) else {
            return false;
        };
        if self.dirty.contains(&folder)
            || support::review_final_status(dir) == Some(ReviewSaveStatus::Failed)
        {
            self.flush(folder, reason, &enqueue);
        }
        true
    }

    pub(crate) fn flush_all(&mut self, enqueue: impl Fn(&Path, Vec<u8>) -> io::Result<()>) {
        let owed: Vec<_> = self
            .live
            .iter()
            .filter_map(|(&folder, live)| {
                (self.dirty.contains(&folder)
                    || matches!(
                        support::review_final_status(&live.dir),
                        Some(ReviewSaveStatus::Pending | ReviewSaveStatus::Failed)
                    ))
                .then_some(folder)
            })
            .collect();
        let _submission = crate::library_ratings::SubmissionGuard::begin(owed.len() > 1);
        for folder in owed {
            self.flush(folder, SaveReason::Quitting, &enqueue);
        }
    }

    /// The incoming ordinary listing may have been read before a roll mark. Return the latest
    /// snapshot and release ownership together. A dirty folder that cannot save stays live.
    pub(crate) fn handover(
        &mut self,
        dir: &Path,
        enqueue: impl Fn(&Path, Vec<u8>) -> io::Result<()>,
    ) -> Option<ReviewSnapshot> {
        let &folder = self.by_path.get(dir)?;
        if self.rotation_holds(folder) { return None; }
        let owed = self.dirty.contains(&folder)
            || support::review_final_status(dir) == Some(ReviewSaveStatus::Failed);
        let snapshot = if owed {
            if !self.flush(folder, SaveReason::Leaving, &enqueue) {
                return None;
            }
            let live = &self.live[&folder];
            live.session.library_snapshot(&live.shots, &live.store)
        } else {
            FolderSession::read_library_snapshot(dir).ok()?
        };
        self.by_path.remove(dir);
        let live = self.live.remove(&folder)?;
        self.table.end_beside(live.session.folder());
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests;

pub(crate) mod rotations;

//! The stars and marks of the photos on screen: one store, changed through two doors.
//!
//! They were two loose vectors parallel to the list's positions, cloned into a dozen closures, and
//! every one of those closures wrote "the photo at position 37". A photo is not its position: the
//! order changes under a re-sort, and a list of several folders has more than one order. So:
//!
//! - **Door 1, [`ReviewStore::install`]:** a landing. The values of the list that just went live,
//!   together with that list's ids. It is not an edit: no Undo step, no row touched, no save owed.
//! - **Door 2, [`ReviewStore::edit`]:** every change to a photo's stars or marks, addressed by the
//!   photo's id. The store finds where that photo stands now.
//!
//! The fields are private and nothing else writes them, so no write takes a position: that is a
//! fact of the compiler, not a habit. Inside, the values stay parallel to the list (the tick and
//! the tile models read them by position every frame, as cheaply as before), and readers get them
//! by position or as the two slices.
//!
//! The commands a person gives (set a rating, set or clear a mark, a bulk edit, Undo, Redo) are
//! [`ReviewCommands`]: one body each, outside the Slint callbacks, so the Undo record, the edit and
//! the generation bump are made in one place and a test can drive them. A callback keeps what is
//! its own: which photo is meant, and what the screen says afterwards.
use crate::folder_table::FolderTable;
use crate::identity::{ShotId, ShotIndex};
use crate::*;
use std::cell::Ref;

/// One photo's stars and marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Review {
    /// 0 to 5 stars.
    pub(crate) rating: i32,
    /// `MARK_FLAG`, `MARK_REJECT` or 0.
    pub(crate) mark: u8,
}

/// What an edit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edited {
    pub(crate) id: ShotId,
    /// Where the photo stands in the list the store's values are parallel to.
    pub(crate) position: usize,
    pub(crate) before: Review,
    pub(crate) after: Review,
    /// False for a press that asked for what the photo already had: no Undo step, no bump.
    pub(crate) changed: bool,
}

type PhotoEditBoundary = dyn Fn(&ReviewStore) -> bool;

/// THE LIST'S MARKED PHOTOS BY NAME, KEPT ([`ReviewStore::marked_of`]): what a save of the folder writes for the
/// photos in its list, so that a save does not look at the whole list again.
#[derive(Default)]
struct Marked {
    /// `None` until it is first asked for after a landing; made then by one pass over the list.
    map: Option<BTreeMap<String, support::Sel>>,
    /// The places whose stars or marks changed since `map` was last brought up to date.
    changed: std::collections::BTreeSet<usize>,
}

/// A whole list's values of one kind, by position, for the steps that draw or save every photo.
/// The store is one; a plain cell of a vector is another, so a unit can stand in for the store
/// with the vectors it builds.
pub(crate) trait Values<T> {
    fn read(&self) -> Ref<'_, [T]>;
    /// A reentrant reader may retain its previous view while an edit holds the values.
    fn try_read(&self) -> Result<Ref<'_, [T]>, std::cell::BorrowError>;
}

impl<T> Values<T> for RefCell<Vec<T>> {
    fn read(&self) -> Ref<'_, [T]> {
        Ref::map(self.borrow(), |values| values.as_slice())
    }

    fn try_read(&self) -> Result<Ref<'_, [T]>, std::cell::BorrowError> {
        self.try_borrow().map(|values| Ref::map(values, |v| v.as_slice()))
    }
}

impl Values<i32> for ReviewStore {
    fn read(&self) -> Ref<'_, [i32]> {
        self.ratings()
    }

    fn try_read(&self) -> Result<Ref<'_, [i32]>, std::cell::BorrowError> {
        self.ratings.try_borrow().map(|values| Ref::map(values, |v| v.as_slice()))
    }
}

impl Values<u8> for ReviewStore {
    fn read(&self) -> Ref<'_, [u8]> {
        self.marks()
    }

    fn try_read(&self) -> Result<Ref<'_, [u8]>, std::cell::BorrowError> {
        self.marks.try_borrow().map(|values| Ref::map(values, |v| v.as_slice()))
    }
}

/// The stars and marks of the list on screen. Interface thread only.
///
/// `ratings`, `marks` and `index` are three cells, as the two vectors were two: a reader holding
/// the marks never blocks a change of a rating, exactly as before. They are replaced together
/// ([`ReviewStore::install`]), in the landing's one stretch, and `index` is the ids of the very
/// list the values are parallel to, so an edit needs no lock and cannot land on another list's
/// position.
pub(crate) struct ReviewStore {
    pub(crate) mark_revision: std::cell::Cell<u64>,
    ratings: RefCell<Vec<i32>>,
    marks: RefCell<Vec<u8>>,
    index: RefCell<Arc<ShotIndex>>,
    /// The per-folder table: an edit notes the row that owns the photo as touched.
    folders: Rc<FolderTable>,
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    on_change: RefCell<Option<Box<dyn Fn(crate::identity::FolderIx, usize, Review)>>>,
    // A roll mark can overlap the parked photo list. Return ownership before its next edit,
    // even if the key arrives ahead of the first tick after leaving the roll.
    before_photo_edit: RefCell<Option<Box<PhotoEditBoundary>>>,
    /// The marked photos by name, for the saves ([`ReviewStore::marked_of`]). Dropped by every install; every
    /// change of a value notes its place here.
    marked: RefCell<Marked>,
}

impl ReviewStore {
    /// An empty store: no list has landed.
    pub(crate) fn new(folders: Rc<FolderTable>) -> ReviewStore {
        ReviewStore { mark_revision: Default::default(), ratings: RefCell::new(Vec::new()), marks: RefCell::new(Vec::new()), index: RefCell::new(Arc::new(ShotIndex::default())), folders, on_change: RefCell::default(), before_photo_edit: RefCell::default(), marked: RefCell::default() }
    }

    pub(crate) fn on_change(&self, callback: impl Fn(crate::identity::FolderIx, usize, Review) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(callback));
    }

    /// DOOR 1, a landing: the values of the list that just went live, and that list's ids. One
    /// call, so the values and the ids they are parallel to cannot disagree. Nothing here is a
    /// person's edit: it makes no Undo step, touches no row and bumps nothing. The caller is the
    /// landing's one stretch (`apply_scan`), and the re-order of a re-sort is this same call with
    /// the values carried by name.
    pub(crate) fn install(&self, index: Arc<ShotIndex>, ratings: Vec<i32>, marks: Vec<u8>) {
        debug_assert!(index.len() == ratings.len() && index.len() == marks.len(), "a value for every photo of the list");
        // An ownership handover can refresh this same index. Its displayed marks can change
        // independently of the list identity, without recording an edit or arming a save.
        if Arc::ptr_eq(&self.index.borrow(), &index) && *self.marks.borrow() != marks {
            self.mark_revision.set(self.mark_revision.get().wrapping_add(1));
        }
        *self.ratings.borrow_mut() = ratings;
        *self.marks.borrow_mut() = marks;
        *self.index.borrow_mut() = index;
        // Another list, or other values for this one: the kept map of marked photos is of neither.
        *self.marked.borrow_mut() = Marked::default();
    }

    /// The photos of `folder` in the list that have a star or a mark, by name: `support::selection_map_of`, as
    /// every save of the folder writes them. `shots` is the list these values are parallel to.
    ///
    /// For a list that is this one folder's listing the map is KEPT: made by one pass over the list when it is first
    /// asked for after a landing (the landing itself asks, for its baseline), then brought up to date from the
    /// places whose values changed since ([`ReviewStore::edit`] and [`ReviewStore::reflect`] note them;
    /// [`ReviewStore::install`] drops the map). So the save after one flag looks at one photo, however long the
    /// list is. What makes a place's change one entry's: a photo's name is its key in the review file and is one
    /// photo's in a folder's listing (the folder scan names them so). A list of several folders is read whole each
    /// time, as it always was.
    pub(crate) fn marked_of(&self, folder: crate::identity::FolderIx, shots: &[Shot]) -> BTreeMap<String, support::Sel> {
        let index = self.index.borrow();
        let (ratings, marks) = (self.ratings.borrow(), self.marks.borrow());
        let folders = index.folders();
        let own_listing = matches!(&folders, crate::identity::ListFolders::One(only) if *only == folder) && shots.len() == ratings.len();
        if !own_listing {
            return support::selection_map_of(folder, shots, &folders, &ratings, &marks);
        }
        let mut kept = self.marked.borrow_mut();
        let Marked { map, changed } = &mut *kept;
        match map {
            Some(map) => {
                for place in std::mem::take(changed) {
                    let Some(shot) = shots.get(place) else { continue };
                    let sel = support::sel_of(ratings.get(place).copied().unwrap_or(0), marks.get(place).copied().unwrap_or(0));
                    if sel == support::Sel::default() {
                        map.remove(&shot.name);
                    } else {
                        map.insert(shot.name.clone(), sel);
                    }
                }
            }
            None => *map = Some(support::selection_map(shots, &ratings, &marks)),
        }
        map.clone().unwrap_or_default()
    }

    /// DOOR 2, an edit: `patch` is given the photo's stars and marks and answers what they become.
    /// `None` when the id is not in the list (the photo left). Only a field that really changes is
    /// written, and a real change notes the photo's row as touched.
    pub(crate) fn edit(&self, id: ShotId, patch: &dyn Fn(Review) -> Review) -> Option<Edited> {
        let hook = self.before_photo_edit.take();
        if let Some(hook) = hook {
            if !hook(self) {
                self.before_photo_edit.replace(Some(hook));
                return None;
            }
        }
        self.edit_value(id, patch, true)
    }

    pub(crate) fn before_next_photo_edit(&self, hook: impl Fn(&Self) -> bool + 'static) {
        self.before_photo_edit.replace(Some(Box::new(hook)));
    }

    /// Reflect a roll edit into the parked photo list. The owning Library session already
    /// recorded the edit and updated the roll, so do not echo it back through its callback.
    pub(crate) fn reflect(&self, id: ShotId, value: Review) {
        self.edit_value(id, &|_| value, false);
    }

    fn edit_value(&self, id: ShotId, patch: &dyn Fn(Review) -> Review, notify: bool) -> Option<Edited> {
        let position = self.position_of(id)?;
        let before = self.at(position)?;
        let after = patch(before);
        if after.rating != before.rating {
            self.ratings.borrow_mut()[position] = after.rating;
        }
        if after.mark != before.mark {
            self.marks.borrow_mut()[position] = after.mark;
            self.mark_revision.set(self.mark_revision.get().wrapping_add(1));
        }
        let changed = after != before;
        if changed {
            // For the saves' kept map ([`ReviewStore::marked_of`]): every change, a reflected one too. With no map
            // kept there is nothing to bring up to date; the pass that makes it reads this value.
            let mut marked = self.marked.borrow_mut();
            if marked.map.is_some() {
                marked.changed.insert(position);
            }
        }
        if changed && notify {
            // The row of THIS photo's folder (the list says whose each photo is), not "the open
            // row": in a list of several folders an edit touches the folder the photo is in. A
            // photo of no folder (a unit's list that landed in no row) touches none.
            if let Some(folder) = self.index.borrow().folder_at(position) {
                if let Some(row) = self.folders.row_of(folder) { row.touched.set(true); }
                if let Some(change) = self.on_change.borrow().as_ref() { change(folder, position, after); }
            }
        }
        Some(Edited { id, position, before, after, changed })
    }

    /// The id of the photo at `position` of the list on screen.
    pub(crate) fn id_at(&self, position: usize) -> Option<ShotId> {
        self.index.borrow().id_at(position)
    }

    /// Where the photo with this id stands, `None` if it is not in the list.
    pub(crate) fn position_of(&self, id: ShotId) -> Option<usize> {
        self.index.borrow().position_of(id)
    }

    /// Where the photo with this id stands, and whose it is: its place in the list and the folder
    /// its list holds for it. `None` if it is not in the list, or the list is no folder's.
    pub(crate) fn place_of(&self, id: ShotId) -> Option<(usize, crate::identity::FolderIx)> {
        let index = self.index.borrow();
        let position = index.position_of(id)?;
        Some((position, index.folder_at(position)?))
    }

    /// The ids of the list these values are parallel to, with each photo's folder: what a save of
    /// these values reads to know whose each one is (`support::RowView`), and what a debug build
    /// holds against the live list's own.
    pub(crate) fn index(&self) -> Arc<ShotIndex> {
        self.index.borrow().clone()
    }

    /// The stars and marks of the photo at `position`, `None` past the end of the list.
    pub(crate) fn at(&self, position: usize) -> Option<Review> {
        Some(Review { rating: *self.ratings.borrow().get(position)?, mark: *self.marks.borrow().get(position)? })
    }

    /// The stars of the photo at `position`: 0 past the end, as an unrated photo.
    pub(crate) fn rating_at(&self, position: usize) -> i32 {
        self.ratings.borrow().get(position).copied().unwrap_or(0)
    }

    /// The marks of the photo at `position`: 0 past the end, as an unmarked photo.
    pub(crate) fn marks_at(&self, position: usize) -> u8 {
        self.marks.borrow().get(position).copied().unwrap_or(0)
    }

    /// Every photo's stars, by position.
    pub(crate) fn ratings(&self) -> Ref<'_, [i32]> {
        Ref::map(self.ratings.borrow(), |values| values.as_slice())
    }

    /// Every photo's marks, by position.
    pub(crate) fn marks(&self) -> Ref<'_, [u8]> {
        Ref::map(self.marks.borrow(), |values| values.as_slice())
    }
}

/// What a step back or forward in the history did, for the callback to show.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stepped {
    /// One photo's stars and marks are `now` what the step restored.
    Cull { position: usize, now: Review },
    /// One photo's manual turn went back.
    Rot { name: String, position: usize },
    /// A grouped edit: `applied` of the `total` photos it named were still there to restore.
    Bulk { verb: &'static str, applied: usize, total: usize, touched_current: bool },
    /// A grouped turn.
    BulkRot { applied: usize, total: usize },
}

/// The commands that change stars and marks, each with its Undo record and its generation bump.
///
/// The Slint callbacks call these and nothing else writes the store on a person's behalf. What a
/// callback keeps: WHICH photo (the cull gate and the focused Compare half, the tile or menu's own
/// photo, the delete confirm's verified one), and the feedback (the on-image controls, the chip,
/// the sentence). What is here: that an edit that changes nothing leaves no trace, that one edit
/// is one Undo step and a group is one too, and that a step back mirrors itself onto the other
/// stack before it writes.
pub(crate) struct ReviewCommands {
    pub(crate) store: Rc<ReviewStore>,
    history: Rc<RefCell<UndoRedo>>,
    act_seq: Rc<Cell<u64>>,
    sel_gen: Rc<Cell<u64>>,
}

impl ReviewCommands {
    pub(crate) fn new(store: Rc<ReviewStore>, history: Rc<RefCell<UndoRedo>>, act_seq: Rc<Cell<u64>>, sel_gen: Rc<Cell<u64>>) -> ReviewCommands {
        ReviewCommands { store, history, act_seq, sel_gen }
    }

    fn bump(&self) {
        self.sel_gen.set(self.sel_gen.get().wrapping_add(1));
    }

    /// Publish the existing review revision after rotation updates its photo state.
    pub(crate) fn note_rotation_change(&self) {
        self.bump();
    }

    /// One photo's stars or marks change. A real change is one Undo step (the photo's values as
    /// they were) and one bump; a press that changes nothing is neither. `None`: no such photo.
    pub(crate) fn edit(&self, id: ShotId, patch: &dyn Fn(Review) -> Review) -> Option<Edited> {
        if !crate::library_open::permit_index(&self.store.index(), crate::library_open::WriteAction::Review) { return None; }
        let edited = self.store.edit(id, patch)?;
        if edited.changed {
            push_undo(&self.history, crate::next_act_seq(&self.act_seq), edited.id, edited.before.rating, edited.before.mark);
            self.bump();
        }
        Some(edited)
    }

    /// Set a photo's stars.
    pub(crate) fn set_rating(&self, id: ShotId, rating: i32) -> Option<Edited> {
        self.edit(id, &|was| Review { rating, ..was })
    }

    /// Set or clear a photo's marks: `mark_of` answers the new marks from the old.
    pub(crate) fn set_mark(&self, id: ShotId, mark_of: &dyn Fn(u8) -> u8) -> Option<Edited> {
        self.edit(id, &|was| Review { mark: mark_of(was.mark), ..was })
    }

    /// A bulk edit over `targets`: ONE Undo step for the whole group, holding the photos that
    /// really changed, and ONE bump. A group in which nothing changed leaves no trace. Returns the
    /// photos that changed.
    pub(crate) fn bulk(&self, targets: &[ShotId], patch: &dyn Fn(Review) -> Review, verb: &'static str) -> Vec<Edited> {
        if !crate::library_open::permit_index(&self.store.index(), crate::library_open::WriteAction::Review) { return Vec::new(); }
        let changed: Vec<Edited> = targets.iter().filter_map(|&id| self.store.edit(id, patch)).filter(|edited| edited.changed).collect();
        if !changed.is_empty() {
            let edits = changed.iter().map(|e| (e.id, e.before.rating, e.before.mark)).collect();
            push_undo_bulk(&self.history, crate::next_act_seq(&self.act_seq), edits, verb);
            self.bump();
        }
        changed
    }

    /// Undo: take the newest step off the stack and put things back as it recorded them. The step
    /// goes onto the redo side as its own mirror (the values as they were just BEFORE this ran),
    /// under the stamp it was born with. `rot` and `invalidate` serve the two kinds of step that
    /// are turns; `current` is the photo on screen, for a group to say whether it touched it.
    ///
    /// A step names its photo by id, so it finds the photo where it stands now, whatever order
    /// the list has taken since the edit. A single step whose photo is not in the list is dropped
    /// with no trace (`None`): it cannot happen while every landing prunes the stack
    /// (`photo_open::prune_history`) or wipes it, and nothing is written for a photo that is not
    /// there.
    pub(crate) fn undo(&self, rot: &RotState, invalidate: &dyn Fn(usize), current: usize) -> Option<(u64, Stepped)> {
        self.step(true, rot, invalidate, current)
    }

    /// Redo: the same step, the other way.
    pub(crate) fn redo(&self, rot: &RotState, invalidate: &dyn Fn(usize), current: usize) -> Option<(u64, Stepped)> {
        self.step(false, rot, invalidate, current)
    }

    fn step(&self, back: bool, rot: &RotState, invalidate: &dyn Fn(usize), current: usize) -> Option<(u64, Stepped)> {
        if !crate::library_open::permit_index(&self.store.index(), crate::library_open::WriteAction::History) { return None; }
        let Act { seq, entry } = {
            let mut history = self.history.borrow_mut();
            if back { history.undo.pop() } else { history.redo.pop() }
        }?;
        let mirror = |entry: UndoEntry| {
            let mut history = self.history.borrow_mut();
            if back { history.redo.push(Act { seq, entry }) } else { history.undo.push(Act { seq, entry }) }
        };
        let stepped = match entry {
            UndoEntry::Cull { id, rating, mark } => {
                let position = self.store.position_of(id)?;
                mirror(UndoEntry::Cull { id, rating: self.store.rating_at(position), mark: self.store.marks_at(position) });
                let now = Review { rating, mark };
                self.store.edit(id, &|_| now);
                Stepped::Cull { position, now }
            }
            // v0.8.0: restore the prior delta by name, and drop what was baked with the old turn
            // where the photo stands now (its id says where).
            UndoEntry::Rot { name, id, delta } => {
                // The step's name is a name in the folder of ITS photo: the folder the list holds
                // for that id, not the folder on screen. The turn goes back into that folder's
                // journal.
                let (position, folder) = self.store.place_of(id)?;
                let key = crate::identity::ReviewKey::new(folder, &name);
                mirror(UndoEntry::Rot { name: name.clone(), id, delta: rot.delta_named(&key) });
                rot.set_delta(&key, position, delta);
                invalidate(position);
                Stepped::Rot { name, position }
            }
            // v0.8.129 (W1-0), v0.8.131 (J16): THE GROUPED WALK, once for both directions. The
            // mirror is built from each photo's values as they were BEFORE this walk wrote them, so
            // the other stack can take this step back. A photo that is no longer in the list is
            // SKIPPED, never clamped (clamping would write one photograph's history onto another),
            // and drops out of the mirror, which is how the counted sentence stays honest about
            // what it could not restore. An EMPTY mirror is not a step (J18).
            UndoEntry::Bulk { edits, verb } => {
                let total = edits.len();
                let (mut mirrored, mut touched_current) = (Vec::with_capacity(total), false);
                for (id, rating, mark) in edits {
                    let Some(edited) = self.store.edit(id, &|_| Review { rating, mark }) else { continue };
                    mirrored.push((id, edited.before.rating, edited.before.mark));
                    touched_current |= edited.position == current;
                }
                let applied = mirrored.len();
                if !mirrored.is_empty() {
                    mirror(UndoEntry::Bulk { edits: mirrored, verb });
                }
                Stepped::Bulk { verb, applied, total, touched_current }
            }
            UndoEntry::BulkRot { turns } => {
                let total = turns.len();
                let mirrored = crate::apply_bulk_rot(&turns, rot, invalidate, &|id| self.store.place_of(id));
                let applied = mirrored.len();
                if !mirrored.is_empty() {
                    mirror(UndoEntry::BulkRot { turns: mirrored });
                }
                Stepped::BulkRot { applied, total }
            }
        };
        self.bump();
        Some((seq, stepped))
    }

    /// The step of an ordinary star or mark entry (`Cull`, `Bulk`) while the list on screen spans several folders
    /// (R57 R9): its photos are found by their ids where they stand now, `write` puts each one's recorded values back
    /// through the Library's manager (each photo in its own folder; `roll_view::photo_view_write`), and the mirror (the
    /// photos whose folder took the write, with their values from just before) goes to the other side under the entry's
    /// own stamp, as [`ReviewCommands::undo`] does. `None`: the newest entry on that side is not a star or mark entry
    /// (a turn stays held, and stays on the stack), or nothing of a one-photo entry could be written (a refused folder:
    /// the entry is used up, as a Library step's refused photos are, and P6's notice says why).
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub(crate) fn step_marks_through(&self, back: bool, current: usize, write: &dyn Fn(&[(usize, Review)])) -> Option<(u64, Stepped)> {
        let mark = {
            let history = self.history.borrow();
            let side = if back { &history.undo } else { &history.redo };
            matches!(side.last().map(|act| &act.entry), Some(UndoEntry::Cull { .. } | UndoEntry::Bulk { .. }))
        };
        if !mark {
            return None;
        }
        let Act { seq, entry } = {
            let mut history = self.history.borrow_mut();
            if back { history.undo.pop() } else { history.redo.pop() }
        }?;
        let (members, verb, group) = match entry {
            UndoEntry::Cull { id, rating, mark } => (vec![(id, Review { rating, mark })], "", false),
            UndoEntry::Bulk { edits, verb } => (edits.into_iter().map(|(id, rating, mark)| (id, Review { rating, mark })).collect(), verb, true),
            UndoEntry::Rot { .. } | UndoEntry::BulkRot { .. } => unreachable!("checked above"),
        };
        let total = members.len();
        let now = |p: usize| Review { rating: self.store.rating_at(p), mark: self.store.marks_at(p) };
        let placed: Vec<(ShotId, usize, Review, Review)> = members.into_iter()
            .filter_map(|(id, to)| { let p = self.store.position_of(id)?; Some((id, p, now(p), to)) })
            .collect();
        write(&placed.iter().map(|&(_, p, _, to)| (p, to)).collect::<Vec<_>>());
        let landed: Vec<(ShotId, usize, Review, Review)> = placed.into_iter().filter(|&(_, p, _, to)| now(p) == to).collect();
        let mirror = |entry: UndoEntry| {
            let mut history = self.history.borrow_mut();
            if back { history.redo.push(Act { seq, entry }) } else { history.undo.push(Act { seq, entry }) }
        };
        let stepped = if group {
            let touched_current = landed.iter().any(|&(_, p, ..)| p == current);
            if !landed.is_empty() {
                mirror(UndoEntry::Bulk { edits: landed.iter().map(|&(id, _, was, _)| (id, was.rating, was.mark)).collect(), verb });
            }
            Stepped::Bulk { verb, applied: landed.len(), total, touched_current }
        } else {
            let &(id, position, was, now) = landed.first()?;
            mirror(UndoEntry::Cull { id, rating: was.rating, mark: was.mark });
            Stepped::Cull { position, now }
        };
        self.bump();
        Some((seq, stepped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_table::FolderRow;

    fn photo(name: &str) -> Shot {
        Shot {
            id: 0,
            name: name.into(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(PathBuf::from(format!("X:/generated/{name}.jpg"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// The pieces the app wires together, without a window: the table and its open row, the store,
    /// the history, the stamp and the generation, and the commands over them.
    struct Rig {
        table: Rc<FolderTable>,
        row: Rc<FolderRow>,
        commands: ReviewCommands,
        history: Rc<RefCell<UndoRedo>>,
        sel_gen: Rc<Cell<u64>>,
        rot: RotState,
        list: Vec<Shot>,
    }

    /// A folder of `names` landed as a row's first list, every photo unrated and unmarked.
    fn rig(names: &[&str]) -> Rig {
        let table = Rc::new(FolderTable::new());
        let row = table.land_open("A", false);
        let list: Vec<Shot> = names.iter().map(|n| photo(n)).collect();
        let landing = row.land_list((&[], &ShotIndex::default()), &list);
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(landing.index, vec![0; list.len()], vec![0; list.len()]);
        let (history, sel_gen) = (Rc::new(RefCell::new(UndoRedo::default())), Rc::new(Cell::new(0)));
        let commands = ReviewCommands::new(store, history.clone(), Rc::new(Cell::new(0)), sel_gen.clone());
        // The turns are kept in the same table's rows, as the app wires them: a turn step finds
        // its photo's folder there.
        let rot = RotState::in_table(false, table.clone());
        Rig { table, row, commands, history, sel_gen, rot, list }
    }

    impl Rig {
        fn id(&self, name: &str) -> ShotId {
            let at = self.list.iter().position(|s| s.name == name).unwrap_or_else(|| panic!("{name} is in the list"));
            self.commands.store.id_at(at).expect("an id at every position")
        }
        fn values(&self) -> (Vec<i32>, Vec<u8>) {
            (self.commands.store.ratings().to_vec(), self.commands.store.marks().to_vec())
        }
        /// A re-sort as the app makes it: the list in a new order, the values carried by name, the
        /// ids kept by file, and all of it through the landing's install.
        fn re_sort(&mut self, order: &[&str]) {
            let new: Vec<Shot> = order.iter().map(|n| photo(n)).collect();
            let (ratings, marks) = self.values();
            let carried = selection_map(&self.list, &ratings, &marks);
            let (ratings, marks) = apply_selection(&carried, &new);
            let landing = self.row.land_list((&self.list, &self.commands.store.index()), &new);
            self.commands.store.install(landing.index, ratings, marks);
            self.list = new;
        }
        fn steps(&self) -> (usize, usize) {
            (self.history.borrow().undo.len(), self.history.borrow().redo.len())
        }
    }

    /// An edit names a photo, not a place: after a re-sort through the landing's install, an edit
    /// by the id the photo had before lands on that photo where it stands now, and the values
    /// installed with the list are each photo's own.
    ///
    /// FALSIFIER: let `ReviewStore::edit` take or remember a position (resolve the id once and
    /// keep it), or install the values without the list's ids (keep the old index in `install`).
    #[test]
    fn an_edit_by_id_lands_on_its_photo_after_a_re_sort() {
        let mut rig = rig(&["a", "b", "c"]);
        let (a, b, c) = (rig.id("a"), rig.id("b"), rig.id("c"));
        rig.commands.set_rating(b, 3);
        rig.commands.set_mark(c, &|_| MARK_FLAG);
        assert_eq!(rig.values(), (vec![0, 3, 0], vec![0, 0, MARK_FLAG]));
        rig.re_sort(&["c", "a", "b"]);
        assert_eq!(rig.values(), (vec![0, 0, 3], vec![MARK_FLAG, 0, 0]), "the re-sort carried each photo's own values");
        assert_eq!((rig.id("a"), rig.id("b"), rig.id("c")), (a, b, c), "and each photo kept its id");
        let edited = rig.commands.set_rating(a, 5).expect("a is in the list");
        assert_eq!((edited.position, edited.before.rating, edited.after.rating), (1, 0, 5), "a stands second now");
        rig.commands.set_mark(b, &|_| MARK_REJECT);
        assert_eq!(rig.values(), (vec![0, 5, 3], vec![MARK_FLAG, 0, MARK_REJECT]), "each edit on the photo it named");
        // A photo that left the list: its id finds nothing, and nothing is written or recorded.
        let steps = rig.steps();
        rig.re_sort(&["c", "a"]);
        assert_eq!(rig.commands.set_rating(b, 1), None, "b is not in the list");
        assert_eq!((rig.values(), rig.steps()), ((vec![0, 5], vec![MARK_FLAG, 0]), steps));
    }

    /// An install is a landing, not a person's edit: no Undo step, no generation bump, no row
    /// noted as touched, however many photos arrive rated and marked.
    ///
    /// FALSIFIER: route `install` through `edit` (an Undo step and a touched row for every loaded
    /// photo), or note the row in `install`.
    #[test]
    fn an_install_is_not_an_edit() {
        let rig = rig(&["a", "b", "c"]);
        let index = rig.commands.store.index();
        rig.commands.store.install(index, vec![5, 4, 3], vec![MARK_FLAG, 0, MARK_REJECT]);
        assert_eq!(rig.values(), (vec![5, 4, 3], vec![MARK_FLAG, 0, MARK_REJECT]));
        assert_eq!(rig.steps(), (0, 0), "no Undo step for values a landing brought");
        assert_eq!(rig.sel_gen.get(), 0, "no bump: the landing makes its own, once");
        assert!(!rig.row.touched.get(), "the folder was loaded, not edited");
        assert_eq!((rig.commands.store.rating_at(1), rig.commands.store.marks_at(2)), (4, MARK_REJECT));
        assert_eq!((rig.commands.store.rating_at(9), rig.commands.store.marks_at(9), rig.commands.store.at(9)), (0, 0, None), "past the end: unrated, unmarked, no photo");
    }

    /// A press that asks for what the photo already has changes nothing and leaves no trace: no
    /// Undo step (so the redo side survives it), no bump, no touched row. A real change is one
    /// step, one bump, and the row is noted.
    ///
    /// FALSIFIER: push the Undo step or bump in `ReviewCommands::edit` without asking `changed`.
    #[test]
    fn a_press_that_changes_nothing_leaves_no_trace() {
        let rig = rig(&["a", "b"]);
        let a = rig.id("a");
        let same = rig.commands.set_rating(a, 0).expect("a is there");
        assert!(!same.changed);
        assert_eq!((rig.steps(), rig.sel_gen.get(), rig.row.touched.get()), ((0, 0), 0, false));
        assert!(!rig.commands.set_mark(a, &|old| old).expect("a is there").changed);
        assert_eq!((rig.steps(), rig.sel_gen.get(), rig.row.touched.get()), ((0, 0), 0, false));
        let real = rig.commands.set_rating(a, 4).expect("a is there");
        assert!(real.changed && real.before == Review::default() && real.after == Review { rating: 4, mark: 0 });
        assert_eq!((rig.steps(), rig.sel_gen.get(), rig.row.touched.get()), ((1, 0), 1, true));
        assert!(matches!(rig.history.borrow().undo[0].entry, UndoEntry::Cull { id, rating: 0, mark: 0 } if id == a), "the step holds the photo's id and what the photo had");
        // Undo it, then press the same value again: the redo side is still there.
        rig.commands.undo(&rig.rot, &|_| {}, 0);
        rig.commands.set_rating(a, 0);
        assert_eq!(rig.steps(), (0, 1), "a press that changed nothing did not clear what could be redone");
        // The other row of the table is not this photo's: only the open row was noted.
        assert!(Rc::ptr_eq(&rig.table.row(), &rig.row));
    }

    /// A bulk edit is ONE Undo step and ONE bump for the whole group, and the step holds only the
    /// photos that really changed; a group in which nothing changes leaves no trace.
    ///
    /// FALSIFIER: call `ReviewCommands::edit` per photo from `bulk` (a step and a bump each), or
    /// record the photos that did not change.
    #[test]
    fn a_bulk_edit_is_one_step_and_one_bump() {
        let rig = rig(&["a", "b", "c", "d"]);
        let (a, b, c, d) = (rig.id("a"), rig.id("b"), rig.id("c"), rig.id("d"));
        rig.commands.set_mark(b, &|_| MARK_FLAG);
        let (steps, gen) = (rig.steps().0, rig.sel_gen.get());
        let flag = |was: Review| Review { mark: MARK_FLAG, ..was };
        let changed = rig.commands.bulk(&[a, b, c], &flag, "Flag");
        assert_eq!(changed.iter().map(|e| e.position).collect::<Vec<_>>(), [0, 2], "b already had it");
        assert_eq!((rig.steps().0, rig.sel_gen.get()), (steps + 1, gen + 1), "one step, one bump");
        assert!(matches!(&rig.history.borrow().undo.last().unwrap().entry, UndoEntry::Bulk { edits, verb: "Flag" } if edits == &vec![(a, 0, 0), (c, 0, 0)]));
        assert_eq!(rig.values().1, vec![MARK_FLAG, MARK_FLAG, MARK_FLAG, 0]);
        assert!(rig.commands.bulk(&[a, b, c], &flag, "Flag").is_empty());
        assert_eq!((rig.steps().0, rig.sel_gen.get()), (steps + 1, gen + 1), "nothing changed: no step, no bump");
        let _ = d;
    }

    /// An Undo step names its photo by id, so a re-sort moves nothing in it: after the list has
    /// taken a new order through the landing's install, with the history left exactly as it was,
    /// Ctrl+Z reverts the photo the edit was made on, where it stands now, and Ctrl+Y re-applies
    /// it there; and again after a second re-sort. A group reverts each of its photos the same way.
    ///
    /// FALSIFIER: record the photo's position in the step (`edited.position` resolved once, at the
    /// edit) and resolve the step by it: the first Ctrl+Z writes onto whichever photo stands at
    /// the old place.
    #[test]
    fn an_undo_step_reverts_its_photo_after_a_re_sort_with_no_remap() {
        let mut rig = rig(&["a", "b", "c"]);
        let (a, b, c) = (rig.id("a"), rig.id("b"), rig.id("c"));
        rig.commands.store.install(rig.commands.store.index(), vec![1, 2, 3], vec![0, 0, 0]);
        rig.commands.set_rating(b, 5);
        let stamp = rig.history.borrow().top_seq().expect("the star's step");
        rig.re_sort(&["c", "a", "b"]);
        assert_eq!(rig.values().0, [3, 1, 5], "premise: b stands third now, with its star");
        assert!(matches!(rig.history.borrow().undo[..], [Act { seq, entry: UndoEntry::Cull { id, rating: 2, mark: 0 } }] if seq == stamp && id == b), "the step is as it was pushed");
        assert_eq!(rig.commands.undo(&rig.rot, &|_| {}, 0), Some((stamp, Stepped::Cull { position: 2, now: Review { rating: 2, mark: 0 } })));
        assert_eq!(rig.values().0, [3, 1, 2], "b's star came off b; c, at b's old place, is untouched");
        rig.re_sort(&["b", "c", "a"]);
        assert_eq!(rig.commands.redo(&rig.rot, &|_| {}, 0), Some((stamp, Stepped::Cull { position: 0, now: Review { rating: 5, mark: 0 } })));
        assert_eq!(rig.values().0, [5, 3, 1], "and went back on b, first now");
        // A group, made in one order and taken back in another.
        rig.commands.bulk(&[a, c], &|was| Review { mark: MARK_FLAG, ..was }, "Flag");
        assert_eq!(rig.values().1, [0, MARK_FLAG, MARK_FLAG]);
        rig.re_sort(&["a", "b", "c"]);
        assert_eq!(rig.values().1, [MARK_FLAG, 0, MARK_FLAG], "premise: the flags followed a and c");
        let (_, stepped) = rig.commands.undo(&rig.rot, &|_| {}, 2).expect("the group's step");
        assert_eq!(stepped, Stepped::Bulk { verb: "Flag", applied: 2, total: 2, touched_current: true }, "c, on screen at place 2, was one of them");
        assert_eq!(rig.values(), (vec![1, 5, 3], vec![0, 0, 0]), "both flags off, b's star untouched");
    }

    /// Undo and Redo, through the one body: a step back mirrors itself onto the other side from
    /// the values as they were BEFORE it wrote, under its own stamp; a group whose photo is no
    /// longer in the list skips that photo, never writes another in its place, and says so by a
    /// shorter mirror; and the body says whether the photo on screen was one of them.
    /// (v0.8.131, J16: the grouped walk's three properties, held here since the walk moved.)
    ///
    /// FALSIFIER: build the mirror after the write (redo would restore the state it is already
    /// in); clamp a place past the end onto the last photo; report `touched_current` always; give
    /// the mirror a new stamp.
    #[test]
    fn a_step_back_mirrors_itself_before_it_writes() {
        let mut rig = rig(&["a", "b", "c"]);
        let ids = [rig.id("a"), rig.id("b"), rig.id("c")];
        rig.commands.store.install(rig.commands.store.index(), vec![1, 2, 3], vec![0, MARK_FLAG, MARK_REJECT]);
        // One photo.
        rig.commands.set_rating(ids[0], 5);
        let stamp = rig.history.borrow().top_seq().expect("a step");
        assert_eq!(rig.commands.undo(&rig.rot, &|_| {}, 2), Some((stamp, Stepped::Cull { position: 0, now: Review { rating: 1, mark: 0 } })));
        assert_eq!((rig.values().0, rig.steps(), rig.history.borrow().redo_top_seq()), (vec![1, 2, 3], (0, 1), Some(stamp)));
        assert_eq!(rig.commands.redo(&rig.rot, &|_| {}, 2), Some((stamp, Stepped::Cull { position: 0, now: Review { rating: 5, mark: 0 } })));
        assert_eq!((rig.values().0, rig.steps()), (vec![5, 2, 3], (1, 0)));
        rig.commands.undo(&rig.rot, &|_| {}, 2);
        // A group: every photo to (0, 0); the mirror must carry what they held a moment ago.
        let clear = |_: Review| Review::default();
        rig.commands.bulk(&ids, &clear, "Clear");
        assert_eq!(rig.values(), (vec![0, 0, 0], vec![0, 0, 0]));
        let gen = rig.sel_gen.get();
        let (stamp, stepped) = rig.commands.undo(&rig.rot, &|_| {}, 1).expect("the group's step");
        assert_eq!(stepped, Stepped::Bulk { verb: "Clear", applied: 3, total: 3, touched_current: true }, "the photo on screen (place 1) was one of them");
        assert_eq!(rig.values(), (vec![1, 2, 3], vec![0, MARK_FLAG, MARK_REJECT]), "back as they were");
        assert_eq!(rig.sel_gen.get(), gen + 1, "one bump for the group");
        assert!(matches!(&rig.history.borrow().redo.last().unwrap(), Act { seq, entry: UndoEntry::Bulk { edits, .. } } if *seq == stamp && edits == &vec![(ids[0], 0, 0), (ids[1], 0, 0), (ids[2], 0, 0)]), "the mirror is the state BEFORE the step back");
        let (_, again) = rig.commands.redo(&rig.rot, &|_| {}, 9).expect("the mirror");
        assert_eq!(again, Stepped::Bulk { verb: "Clear", applied: 3, total: 3, touched_current: false });
        assert_eq!(rig.values(), (vec![0, 0, 0], vec![0, 0, 0]), "redo, from the mirror alone");
        // A photo of the group leaves the list: the step back skips it and writes the others.
        rig.re_sort(&["a", "b"]);
        let stepped = rig.commands.undo(&rig.rot, &|_| {}, 9).expect("the group's step").1;
        assert_eq!(stepped, Stepped::Bulk { verb: "Clear", applied: 2, total: 3, touched_current: false }, "two of three, and said so");
        assert_eq!(rig.values(), (vec![1, 2], vec![0, MARK_FLAG]), "the last photo was not written in the absent one's place");
        assert!(matches!(&rig.history.borrow().redo.last().unwrap().entry, UndoEntry::Bulk { edits, .. } if edits.len() == 2), "a shorter mirror");
        // A turn goes back by name, and what was drawn with it is dropped.
        rig.rot.set_delta("a", 0, 1);
        push_undo_rot(&rig.history, 99, "a", ids[0], 0);
        let dropped = Cell::new(None);
        assert_eq!(rig.commands.undo(&rig.rot, &|place| dropped.set(Some(place)), 0), Some((99, Stepped::Rot { name: "a".into(), position: 0 })));
        assert_eq!((rig.rot.delta_named("a"), dropped.get()), (0, Some(0)));
        assert_eq!(rig.commands.redo(&rig.rot, &|_| {}, 0).map(|(stamp, _)| stamp), Some(99));
        assert_eq!(rig.rot.delta_named("a"), 1);
        // Nothing left to step: nothing happens, and nothing is bumped.
        let rig = self::rig(&["a"]);
        assert_eq!((rig.commands.undo(&rig.rot, &|_| {}, 0), rig.commands.redo(&rig.rot, &|_| {}, 0), rig.sel_gen.get()), (None, None, 0));
    }

    // ── carried by name, never across folders ──

    fn photo_in(dir: &str, name: &str) -> Shot {
        Shot { jpg: Some(PathBuf::from(format!("X:/{dir}/{name}.jpg"))), ..photo(name) }
    }

    /// Two folders that hold the same file names, in one list. Nothing carried by a photo's name
    /// reaches the other folder's photo of that name: a carried selection, a pinned panel, a
    /// resume position, an Undo step waiting for its photo. Inside one folder each rule is what it
    /// was (a selected pair that lost its JPG is still selected).
    ///
    /// FALSIFIER: drop the folder from the match in `support::carried_places`,
    /// `support::return_parked_steps` or `support::resume_index_in`; let a pinned panel keep its
    /// files but not its folder.
    #[test]
    fn equal_names_in_two_folders_never_reach_each_other() {
        use crate::identity::{FolderIx, ListFolders, ReviewKey};
        let (a, b) = (FolderIx::of("X:/A"), FolderIx::of("X:/B"));
        let list = vec![photo_in("A", "one"), photo_in("A", "two"), photo_in("B", "one"), photo_in("B", "two")];
        let owners = [a, a, b, b];
        let folders = ListFolders::Each(&owners);
        // The selection: A's `one` and B's `two`.
        let mut selected = support::SelectSet::default();
        selected.toggle(0);
        selected.toggle(3);
        let carried = selected.keys_in(&list, &folders);
        assert_eq!(carried.iter().map(|k| (k.folder, k.files.as_slice())).collect::<Vec<_>>(), [(a, &["one.jpg".to_string()][..]), (b, &["two.jpg".to_string()][..])]);
        // The list comes back in another order: each selected photo is found, and no namesake.
        let resorted = vec![list[2].clone(), list[3].clone(), list[1].clone(), list[0].clone()];
        let owners_resorted = [b, b, a, a];
        assert_eq!(selected.restore_keys_in(&carried, &resorted, &ListFolders::Each(&owners_resorted)), 2);
        assert!(selected.contains(3) && selected.contains(1) && !selected.contains(0) && !selected.contains(2), "A's one and B's two, not B's one or A's two");
        assert_eq!(support::carried_places(&carried, &resorted, &ListFolders::Each(&owners_resorted)), [1, 3], "the dry run counts the same photos");
        // In one folder the rule is the old one: any carried basename, so a pair that lost its JPG stays.
        let pair = Shot { raw: Some(PathBuf::from("X:/A/duo.cr3")), has_raw: true, ..photo_in("A", "duo") };
        let mut one_folder = support::SelectSet::default();
        one_folder.toggle(0);
        let keys = one_folder.keys_in(std::slice::from_ref(&pair), &ListFolders::One(a));
        let raw_only = Shot { jpg: None, has_jpg: false, ..pair.clone() };
        assert_eq!(one_folder.restore_keys_in(&keys, &[raw_only], &ListFolders::One(a)), 1, "the same photograph");
        assert_eq!(one_folder.restore_keys_in(&keys, &[pair], &ListFolders::One(b)), 0, "but not its namesake's files in another folder");

        // A panel pinned to B's `one` follows it through the re-sort and never lands on A's `one`.
        let pinned = |folder| support::FloatExifEntry { key: vec!["one.jpg".into()], folder, idx: 2, pinned: true, x: 0.0, y: 0.0 };
        let mut panels = vec![pinned(b)];
        assert_eq!(support::float_exif_reresolve_in(&mut panels, &resorted, &ListFolders::Each(&owners_resorted), 0), 0);
        assert_eq!(panels[0].idx, 0, "B's one, where it stands now");
        // B's photos leave the list: the panel closes; A's `one` is still there and is not its photo.
        assert_eq!(support::float_exif_reresolve_in(&mut panels, &list[..2], &ListFolders::One(a), 0), 1, "closed");
        // An unpinned panel takes the folder of the photo it follows, with its files.
        let mut following = vec![support::FloatExifEntry { pinned: false, ..pinned(b) }];
        support::float_exif_reresolve_in(&mut following, &list, &folders, 1);
        assert_eq!((following[0].idx, following[0].folder, following[0].key.as_slice()), (1, a, &["two.jpg".to_string()][..]));

        // The resume position: B's `two`, not the first `two` in the list.
        assert_eq!(support::resume_index_in(&list, &folders, &ReviewKey::new(b, "two")), Some(3));
        assert_eq!(support::resume_index_in(&list[..2], &ListFolders::One(a), &ReviewKey::new(b, "two")), None, "its folder is not in the list");

        // An Undo step parked with B's `one` returns to B's `one` only.
        let history = RefCell::new(UndoRedo::default());
        let list_ids = crate::identity::test_ids(list.len());
        push_undo(&history, 7, list_ids.id_at(2).expect("B's one"), 0, 0); // a star on B's one, the third of `list`
        let parked = support::park_steps(&mut history.borrow_mut(), b, &list_ids, &[(2, "one")]);
        assert_eq!((parked.len(), &parked[0].key), (1, &ReviewKey::new(b, "one")));
        // A's two photos alone, as a list of their own with its own ids.
        support::return_parked_steps(&mut history.borrow_mut(), parked, &list[..2], &crate::identity::test_ids(2), &ListFolders::One(a));
        assert!(history.borrow().undo.is_empty(), "A's one is another photo: the step does not land on it");
        let parked = vec![support::ParkedStep { seq: 7, key: ReviewKey::new(b, "one"), entry: support::ParkedEntry::Cull { rating: 0, mark: 0 } }];
        let resorted_ids = crate::identity::test_ids(resorted.len());
        support::return_parked_steps(&mut history.borrow_mut(), parked, &resorted, &resorted_ids, &ListFolders::Each(&owners_resorted));
        assert!(matches!(history.borrow().undo[..], [Act { seq: 7, entry: UndoEntry::Cull { id, rating: 0, mark: 0 } }] if resorted_ids.position_of(id) == Some(0)), "B's one, by the id it has where it stands now");
    }

    /// The return-to-folder row: star a photo in A, delete it, open B, come back to A, Recover it,
    /// Ctrl+Z. The star comes off. The step waited in the delete's record through two folder
    /// changes, keyed by the photo's name in A; its folder's row and every id were new by then. On
    /// both ways a parked step comes back: at the landing that lists the photo again, and at a
    /// listing that found nothing changed. In B meanwhile, a photo of the same name gets nothing.
    ///
    /// FALSIFIER: key a parked step by an id or a position (it dies with A's first row); give a
    /// folder a new index at each visit (`FolderIx::of` per row); return steps at a landing or at
    /// `file_queue::no_landing` without the list's folder.
    #[test]
    fn a_star_parked_with_a_deleted_photo_comes_off_after_leaving_and_returning() {
        use crate::identity::{FolderIx, ListFolders};
        for by_landing in [true, false] {
            let mut rig = rig(&["ant", "bee"]); // folder "A"
            let files = RefCell::new(support::FileHistory::default());
            rig.commands.set_rating(rig.id("ant"), 4);
            assert_eq!(rig.values().0, [4, 0]);
            // Del on ant: its star's step leaves the stack with it, into the delete's record.
            let press = crate::file_queue::TakeOut { dir: "A".into(), gen: 1, name: "ant".into(), photos: 0, targets: vec![(0, photo("ant"))], route: support::DeleteRoute::Bin { asks: false } };
            let _job = crate::file_queue::press_delete(&files, &rig.history, 50, press, &rig.commands.store.index(), Vec::new());
            assert_eq!((rig.steps().0, files.borrow().deletes[0].steps.len()), (0, 1), "parked with its photo");
            rig.re_sort(&["bee"]); // the take-out's landing; the star waits in the moved-out entries
            // Open B, which has an `ant` of its own, then come back to A: a new row, new ids.
            let first_visit = rig.row.clone();
            let row_b = rig.table.land_open("B", false);
            *rig.history.borrow_mut() = UndoRedo::default(); // as every folder change does
            let in_b = vec![photo_in("B", "ant")];
            let returned = std::mem::take(&mut files.borrow_mut().returning);
            let in_b_ids = row_b.land_list((&rig.list, &rig.commands.store.index()), &in_b).index;
            support::return_parked_steps(&mut rig.history.borrow_mut(), returned, &in_b, &in_b_ids, &ListFolders::One(row_b.folder));
            assert_eq!(rig.steps(), (0, 0), "nothing of A's reaches B's ant");
            rig.row = rig.table.land_open("A", false);
            assert!(!Rc::ptr_eq(&rig.row, &first_visit) && rig.row.folder == first_visit.folder && rig.row.folder == FolderIx::of("A"), "a new visit of the same folder");
            *rig.history.borrow_mut() = UndoRedo::default();
            rig.list = vec![photo("bee")];
            let landing = rig.row.land_list((&in_b, &in_b_ids), &rig.list);
            rig.commands.store.install(landing.index, vec![0], vec![0]);
            // Recover: the record's steps set off, and arrive when its job has finished.
            let record = files.borrow_mut().take_delete(50).expect("the delete's record is the session's");
            files.borrow_mut().start_return(50, record.steps);
            files.borrow_mut().send_back(50);
            // ant is listed again, with the star it left with (carried by name, as the moved-out entries do).
            let back = vec![photo("ant"), photo("bee")];
            let landing = rig.row.land_list((&rig.list, &rig.commands.store.index()), &back);
            rig.commands.store.install(landing.index, vec![4, 0], vec![0, 0]);
            rig.list = back;
            if by_landing {
                // The landing's own return, as `apply_scan` makes it.
                let returned = std::mem::take(&mut files.borrow_mut().returning);
                support::return_parked_steps(&mut rig.history.borrow_mut(), returned, &rig.list, &rig.commands.store.index(), &ListFolders::One(rig.row.folder));
            } else {
                // A listing that found nothing changed: the steps go back on the list on screen.
                crate::file_queue::no_landing(&files, &rig.history, &RefCell::new(None), Some((&rig.list, &rig.commands.store.index(), rig.row.folder)));
            }
            assert_eq!(rig.steps().0, 1, "the star's step is back (by landing: {by_landing})");
            let stepped = rig.commands.undo(&rig.rot, &|_| {}, 0).expect("Ctrl+Z reaches it").1;
            assert_eq!(stepped, Stepped::Cull { position: 0, now: Review { rating: 0, mark: 0 } });
            assert_eq!(rig.values().0, [0, 0], "the star came off ant");
        }
    }

    /// Two real folders on disk for a unit that saves, and their spellings.
    fn two_folders(tag: &str) -> [(PathBuf, String); 2] {
        ["A", "B"].map(|which| {
            let dir = std::env::temp_dir().join(format!("falcon-two-rows-{tag}-{which}-{}-{}", std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir_all(&dir).unwrap();
            let spelling = dir.display().to_string();
            (dir, spelling)
        })
    }

    /// What a folder's review file holds: each photo's (stars, flagged, rejected), by name.
    fn review_file(dir: &Path) -> Option<BTreeMap<String, (u64, bool, bool)>> {
        let bytes = std::fs::read(support::review_write_target(dir)).ok()?;
        let file: serde_json::Value = serde_json::from_slice(&bytes).expect("a review file");
        Some(file["photos"].as_object().expect("its photos").iter().map(|(name, sel)| {
            (name.clone(), (sel["rating"].as_u64().unwrap_or(0), sel["flag"].as_bool().unwrap_or(false), sel["reject"].as_bool().unwrap_or(false)))
        }).collect())
    }

    /// A photo names its row by the folder its list holds for it. In a list of two folders with
    /// the same file names, an edit touches the row of the folder THAT photo is in (not the open
    /// row), and each row's save takes its own photos of the list and no other's, into its own
    /// folder's file. A folder with no photo in the list is not saved at all.
    ///
    /// FALSIFIER (run): in `ReviewStore::edit`, note the open row (`self.folders.row()`) as
    /// touched: B's edit touches A. Or let `ShotIndex::folders` answer a several-folder list with
    /// its first photo's folder for every photo: A's file gets B's flag and B's gets nothing.
    #[test]
    fn a_photo_names_its_row_by_its_folder_for_an_edit_and_for_a_save() {
        let [(dir_a, spelling_a), (dir_b, spelling_b)] = two_folders("owners");
        let table = Rc::new(FolderTable::new());
        let row_a = table.land_open(&spelling_a, false); // the open folder
        let row_b = table.keep_beside(&spelling_b);
        let (a, b) = (row_a.folder, row_b.folder);
        let list = vec![photo_in("A", "one"), photo_in("A", "two"), photo_in("B", "one"), photo_in("B", "two")];
        let index = Arc::new(ShotIndex::first(list.len()).owned_each(vec![a, a, b, b]));
        assert_eq!(((0..5).map(|p| index.folder_at(p)).collect::<Vec<_>>(), ShotIndex::first(2).folder_at(0)), (vec![Some(a), Some(a), Some(b), Some(b), None], None));
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(index.clone(), vec![0; 4], vec![0; 4]);
        let commands = ReviewCommands::new(store.clone(), Default::default(), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let id = |place: usize| index.id_at(place).expect("an id for every photo");

        // An edit of B's `one`: B's row, though A is the open one.
        commands.set_mark(id(2), &|_| MARK_FLAG);
        assert_eq!((row_a.touched.get(), row_b.touched.get()), (false, true), "the photo's own folder's row");
        commands.set_rating(id(0), 4);
        assert_eq!((row_a.touched.get(), row_b.touched.get()), (true, true));

        // Each row's save, through the one shared save: its own photos, its own file.
        let save = |row: &FolderRow| {
            let ids = store.index();
            support::save_row(
                support::SaveReason::Leaving,
                &support::RowView { row, shots: &list, folders: ids.folders(), ratings: &store.ratings(), marks: &store.marks(), xmp_sync: false },
                support::enqueue_review_data,
            )
        };
        assert_eq!((save(&row_a), save(&row_b)), (support::RowSaved::Written, support::RowSaved::Written));
        assert_eq!(review_file(&dir_a), Some(BTreeMap::from([("one".to_string(), (4, false, false))])), "A's file: A's star, and nothing of B's");
        assert_eq!(review_file(&dir_b), Some(BTreeMap::from([("one".to_string(), (0, true, false))])), "B's file: B's flag, and nothing of A's");
        // A third folder with a row and no photo in the list: nothing of it is loaded.
        let [(dir_c, spelling_c), _] = two_folders("owners-c");
        let row_c = table.keep_beside(&spelling_c);
        assert_eq!((save(&row_c), review_file(&dir_c)), (support::RowSaved::NothingLoaded, None));

        for dir in [dir_a, dir_b, dir_c] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A turn step finds its folder from its photo's id. In a list of two folders with the same
    /// file names, taking back a turn of B's `one` restores B's journal and leaves A's `one`
    /// alone, though A is the folder on screen; the mirror re-applies it to B's; and a grouped
    /// turn puts each photo's turn back into that photo's own folder's journal.
    ///
    /// FALSIFIER (run): in `ReviewCommands::step`, key the turn by the open folder
    /// (`rot.key(&name)`): the single step rewrites A's `one`. In `apply_bulk_rot`, the same
    /// (`rot.key(name)`): the grouped step writes both turns into A's journal.
    #[test]
    fn a_turn_step_goes_back_into_its_own_photos_folder() {
        use crate::identity::ReviewKey;
        let table = Rc::new(FolderTable::new());
        let row_a = table.land_open("A", false); // on screen
        let row_b = table.keep_beside("B");
        let (a, b) = (row_a.folder, row_b.folder);
        let list = [photo_in("A", "one"), photo_in("A", "two"), photo_in("B", "one"), photo_in("B", "two")];
        let index = Arc::new(ShotIndex::first(list.len()).owned_each(vec![a, a, b, b]));
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(index.clone(), vec![0; 4], vec![0; 4]);
        let history = Rc::new(RefCell::new(UndoRedo::default()));
        let commands = ReviewCommands::new(store.clone(), history.clone(), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let rot = RotState::in_table(false, table.clone());
        let id = |place: usize| index.id_at(place).expect("an id for every photo");
        let turns = |row: &FolderRow| -> BTreeMap<String, u8> { row.turns_snapshot() };
        let dropped = RefCell::new(Vec::new());
        let invalidate = |place: usize| dropped.borrow_mut().push(place);
        assert_eq!(store.place_of(id(2)), Some((2, b)));

        // A's `one` is turned once and stays; B's `one` is turned, and that turn is taken back.
        rot.set_delta(&ReviewKey::new(a, "one"), 0, 1);
        let (was, now) = rot.rotate(&ReviewKey::new(b, "one"), 2, 1);
        assert_eq!((was, now), (0, 1));
        push_undo_rot(&history, 7, "one", id(2), was);
        assert_eq!(commands.undo(&rot, &invalidate, 0), Some((7, Stepped::Rot { name: "one".into(), position: 2 })));
        assert_eq!((turns(&row_a), turns(&row_b)), (BTreeMap::from([("one".to_string(), 1)]), BTreeMap::new()), "B's turn came off; A's `one` is untouched");
        assert_eq!(commands.redo(&rot, &invalidate, 0).map(|(stamp, _)| stamp), Some(7));
        assert_eq!((turns(&row_a), turns(&row_b)), (BTreeMap::from([("one".to_string(), 1)]), BTreeMap::from([("one".to_string(), 1)])), "and went back on B's");
        assert_eq!(*dropped.borrow(), [2, 2], "what was drawn with it is dropped where B's `one` stands");

        // A grouped turn over A's `two` and B's `two`: each back into its own folder's journal.
        let mut batch = Vec::new();
        for (folder, place) in [(a, 1), (b, 3)] {
            let (was, _) = rot.rotate(&ReviewKey::new(folder, "two"), place, 1);
            batch.push(("two".to_string(), id(place), was));
        }
        support::push_undo_bulk_rot(&history, 8, batch);
        assert_eq!((turns(&row_a).get("two"), turns(&row_b).get("two")), (Some(&1), Some(&1)), "premise: both turned");
        assert_eq!(commands.undo(&rot, &invalidate, 0), Some((8, Stepped::BulkRot { applied: 2, total: 2 })));
        assert_eq!((turns(&row_a), turns(&row_b)), (BTreeMap::from([("one".to_string(), 1)]), BTreeMap::from([("one".to_string(), 1)])), "each `two` went back in its own folder; the two `one`s are as they were");
        commands.redo(&rot, &invalidate, 0);
        assert_eq!((turns(&row_a).get("two"), turns(&row_b).get("two")), (Some(&1), Some(&1)), "and the mirror puts each back");
    }
}

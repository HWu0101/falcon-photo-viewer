//! A folder that is not the open one, edited and saved without being opened in the photo view.
//!
//! Everything about saving the open folder hangs off the landing that opened it: the read of its
//! review file through today's door, the guard against writing over a file that could not be
//! read, the baseline its saves compare with. A list that holds several folders' photos lets a
//! person star or flag a photo of a folder that was never opened. This is what makes such a
//! folder writable: a SESSION, one for a folder, on a row beside the open one
//! (`FolderTable::keep_beside`). The Library keeps a private table so a photo-window landing
//! cannot evict an unsaved session. Its acquisition and write checks live in `library`.
//!
//! The Library reads and rechecks through its side-effect-free review-file reader. It refuses
//! an unreadable target before editing, merges later changes by field, and never syncs sidecars.
//! The session foundation also supports the ordinary folder-opening reader described below.
//! - **It starts from a peek** (`review_peek::review_peek`): what the folder's file held when the
//!   folder was looked at, read with no side effect, with the file's stamp and where it came
//!   from. Until the first edit nothing of it is in the row, and nothing is ever saved.
//! - **The first edit loads the row** ([`FolderSession::before_edit`]). The peeked snapshot is
//!   adopted only on positive evidence that the file is still the file that was peeked
//!   ([`adoptable`]). Everything else goes through today's door, exactly as an open goes through
//!   it, and only now: in a folder the person has just edited.
//! - **It saves through the one shared save** (`support::save_row`), under the reason of a folder
//!   being left ([`FolderSession::save`] says why that one).
//! - **Before each write it looks at the file.** Its own earlier write is recognised and never
//!   read back into the row; a file somebody else wrote is never overwritten unread: it becomes
//!   the base, and this window's patches go on top ([`Patches`]).
//! - **It is never the window's visit.** `support::begin_review_visit` clears every folder's
//!   save status and belongs to the photo view's landings: a session never calls it. For its own
//!   folder the door calls what a landing calls for one folder (`support::note_review_load`,
//!   `support::forget_review_attempts`); an adopted peek calls neither.
//! - **It shows nothing.** What the door would have told the person is handed back to the caller
//!   ([`DoorNotices`]).
//! - **The open folder is not a session's.** The open folder is saved by its own callers, each
//!   under its own rule, and a session changes nothing they read. A session ends before the
//!   photo view opens its folder ([`FolderSession::end`]); one that was not ended is over from
//!   that landing on, and neither loads nor writes.

mod library;

use crate::folder_table::{FolderRow, FolderTable};
use crate::identity::FolderIx;
use crate::review_peek::{FileStamp, ReviewPeek, ReviewSnapshot, ReviewSource};
#[cfg(test)]
use crate::review_peek::review_stamp;
use crate::review_store::ReviewStore;
use crate::support::{ReviewLoad, RowSaved, RowView, SaveReason};
#[cfg(test)]
use crate::support::{OpSeverity, ReviewSaveStatus};
use crate::*;

/// What today's door would have told the person while a session read a folder through it, each
/// sentence with the severity an open gives it: the amber "couldn't be read, nothing will be
/// saved" (`support::note_review_load`), and the notice the read itself raises (a conversion
/// that was refused, a damaged file that was set aside). The session shows none of it.
#[cfg(test)]
pub(crate) type DoorNotices = Vec<(String, OpSeverity)>;

/// One folder's review entries by file name, as its row holds and saves them: its photos' stars
/// and marks (the photos in the list and the files that are not in it) and its turns. Every name
/// is a name in the session's own folder (the folder half of `identity::ReviewKey`), so only the
/// name is kept, as in the folder's file.
#[derive(Clone, Debug, Default, PartialEq)]
struct Entries {
    photos: BTreeMap<String, Sel>,
    turns: BTreeMap<String, u8>,
}

#[cfg(test)]
impl Entries {
    /// Where these entries differ from `base`.
    fn since(&self, base: &Entries) -> Patches {
        Patches { photos: changed(&self.photos, &base.photos), turns: changed(&self.turns, &base.turns) }
    }
}

/// Replay only the fields this session changed. For example, a star set here and a flag
/// set by a different writer on the same photo can both survive the next save.
fn review_patches(now: &Entries, base_photos: &BTreeMap<String, Sel>, base_turns: &BTreeMap<String, u8>, disk: &ReviewSnapshot) -> Patches {
    let mut patches = Patches { photos: changed(&now.photos, base_photos), turns: changed(&now.turns, base_turns) };
    for (name, value) in &mut patches.photos {
        let before = base_photos.get(name).copied().unwrap_or_default();
        let local = value.unwrap_or_default();
        let mut merged = disk.photos.get(name).copied().unwrap_or_default();
        if local.rating != before.rating {
            merged.rating = local.rating;
        }
        if (local.flag, local.reject) != (before.flag, before.reject) {
            (merged.flag, merged.reject) = (local.flag, local.reject);
        }
        *value = (merged != Sel::default()).then_some(merged);
    }
    patches
}

/// Apply the Library's field-level review patches to a returned photo folder.
pub(crate) fn merge_returned_review(local: ReviewSnapshot, base: &ReviewSnapshot, disk: &ReviewSnapshot) -> ReviewSnapshot {
    let now = Entries { photos: local.photos, turns: local.rotations };
    let patches = review_patches(&now, &base.photos, &base.rotations, disk);
    let mut merged = Entries { photos: disk.photos.clone(), turns: disk.rotations.clone() };
    patches.put_on(&mut merged);
    // These attributes belong to the ordinary photo view. Each remembers a separate choice.
    let mut attrs = disk.attrs.clone();
    if local.attrs.sort != base.attrs.sort { attrs.sort = local.attrs.sort; }
    if local.attrs.resume_shot != base.attrs.resume_shot { attrs.resume_shot = local.attrs.resume_shot; }
    if local.attrs.panel_min != base.attrs.panel_min { attrs.panel_min = local.attrs.panel_min; }
    ReviewSnapshot { photos: merged.photos, rotations: merged.turns, attrs }
}

/// THIS WINDOW'S PATCHES: every entry of the folder that this window holds differently from the
/// base (the file as the session last took it from outside itself), with the value this window
/// holds; `None` for an entry the base has and this window has cleared.
///
/// They are not recorded as the edits happen: they are worked out from the state, when another
/// writer's file is found before a write. An edit costs nothing to keep, an Undo or a Redo needs
/// no telling, and a photo that was changed and changed back is not a patch. What a session
/// keeps for it is the base, one copy of the folder's entries.
#[derive(Debug, Default, PartialEq)]
struct Patches {
    photos: Vec<(String, Option<Sel>)>,
    turns: Vec<(String, Option<u8>)>,
}

impl Patches {
    /// Put the patches on top of `entries`: this window's value wins for every entry it names.
    fn put_on(&self, entries: &mut Entries) {
        put(&self.photos, &mut entries.photos);
        put(&self.turns, &mut entries.turns);
    }
}

fn changed<V: Copy + PartialEq>(now: &BTreeMap<String, V>, base: &BTreeMap<String, V>) -> Vec<(String, Option<V>)> {
    let held = now.iter().filter(|(name, value)| base.get(*name) != Some(*value)).map(|(name, value)| (name.clone(), Some(*value)));
    let cleared = base.keys().filter(|name| !now.contains_key(*name)).map(|name| (name.clone(), None));
    held.chain(cleared).collect()
}

fn put<V: Copy>(patches: &[(String, Option<V>)], map: &mut BTreeMap<String, V>) {
    for (name, value) in patches {
        match value {
            Some(value) => map.insert(name.clone(), *value),
            None => map.remove(name),
        };
    }
}

/// A read of the folder's review file, from whichever reader gave it: the adopted peek, today's
/// door, or the peek that found another writer's file before a write.
struct FileRead {
    snapshot: ReviewSnapshot,
    /// The file's stamp as it was BEFORE the read, when the read is known to be of that file.
    /// `None`: no such knowledge (no file, two names, this process's own unsaved bytes, a file
    /// that could not be read).
    stamp: Option<FileStamp>,
    load: ReviewLoad,
    had_file: bool,
    /// The snapshot is this process's own unsaved save: newer than the file, and owed to it.
    from_ledger: bool,
}

/// What a session holds of its folder.
enum Held {
    /// No edit yet: what the peek found. Nothing of it is in the row.
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    Peeked(ReviewPeek),
    /// Edited: the row holds the folder's review state, and the folder can be saved.
    Writable(Writable),
}

struct Writable {
    /// The folder's entries as the session last took them from OUTSIDE itself (the adopted peek,
    /// a read through the door, another writer's file), as the row held them at that moment.
    /// The session's own writes never move it: the patches are everything this window changed
    /// since, whether already written or not.
    base: Entries,
    /// The stamp of the file while the session knows the file to be what it last read or
    /// recognised as its own write. `None` after every write of its own (the writer thread
    /// changes the file later) and whenever a read had no stamp.
    stamp: Option<FileStamp>,
    /// The snapshot this session last handed to the writer, as the reader reads those very bytes
    /// back: how the session knows its own write when it finds the file changed.
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    sent: Option<ReviewSnapshot>,
}

/// ADOPT ONLY ON POSITIVE EVIDENCE: the peek read a file under the new name and has its stamp,
/// the file's stamp is that same stamp now, and nothing has marked the folder unreadable since.
/// A stamp that is missing on either side is not evidence (`review_stamp` answers `None` where
/// metadata cannot say which file would be read), so `None == None` never adopts. No file, an
/// unknown read, this process's own queued bytes and a file under the old name are never
/// adopted either: the door reads the queued bytes itself, converts the old name as an open
/// does, and brings the guard up to date.
#[cfg(test)]
fn adoptable(peek: &ReviewPeek, dir: &Path) -> bool {
    match peek {
        ReviewPeek::Known { source: ReviewSource::New, stamp: Some(peeked), .. } => {
            review_stamp(dir) == Some(*peeked) && !support::review_data_unresolved(dir)
        }
        _ => false,
    }
}

#[cfg(test)]
thread_local! {
    /// What this thread's sessions did: how often one peeked at a file, and how often one took a
    /// read into its row. Counted in units only, as the door's own runs are
    /// (`support::review_ladder_runs`).
    static PEEKS: Cell<usize> = const { Cell::new(0) };
    static TAKEN: Cell<usize> = const { Cell::new(0) };
}

/// (peeks, reads taken into a row) by this thread's sessions.
#[cfg(test)]
pub(crate) fn session_counts() -> (usize, usize) {
    (PEEKS.with(|c| c.get()), TAKEN.with(|c| c.get()))
}

/// A session's own peek at the file, before a write.
#[cfg(test)]
fn peek(dir: &Path) -> ReviewPeek {
    #[cfg(test)]
    PEEKS.with(|c| c.set(c.get() + 1));
    crate::review_peek::review_peek(dir)
}

/// One folder that is not the open one, for as long as this window may edit it. Interface thread
/// only, as the row and the store are.
///
/// Every call takes the session's list and the store whose values are parallel to it: the
/// folder's photos are found in them by the folder each photo is held for
/// (`identity::ShotIndex::folder_at`), and no other folder's photo is read or written.
pub(crate) struct FolderSession {
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    table: Rc<FolderTable>,
    row: Rc<FolderRow>,
    held: RefCell<Held>,
}

impl FolderSession {
    /// A session for the folder spelled `spelling`, starting from `peek`, the caller's peek at
    /// its review file (`review_peek::review_peek`; any thread may have made it). The folder gets
    /// a row beside the open one, or keeps the one it has there. `None` for the open folder and
    /// for no folder: the open folder is saved by its own callers.
    ///
    /// One session for a folder at a time: two would each load the one row.
    pub(crate) fn begin(table: &Rc<FolderTable>, spelling: &str, peek: ReviewPeek) -> Option<FolderSession> {
        if spelling.is_empty() || table.row().folder == FolderIx::of(spelling) {
            return None;
        }
        let row = table.keep_beside(spelling);
        Some(FolderSession { table: table.clone(), row, held: RefCell::new(Held::Peeked(peek)) })
    }

    /// The session's folder.
    pub(crate) fn folder(&self) -> FolderIx {
        self.row.folder
    }

    /// The folder itself: the row's spelling, the one string every save and every map of the
    /// save state names this folder by.
    fn dir(&self) -> &Path {
        Path::new(&self.row.spelling)
    }

    /// Has the folder been edited, so that its row is loaded and it can be saved?
    #[cfg(test)]
    pub(crate) fn writable(&self) -> bool {
        matches!(*self.held.borrow(), Held::Writable(_))
    }

    /// Is the session's row still its folder's row? A folder has one row. When the photo view
    /// opens this folder, its landing puts a row of its own in the table (`FolderTable::open`),
    /// and from then on the folder is the open folder's callers' to load and to save: a session
    /// that was not ended first ([`FolderSession::end`]) is over, and neither loads nor writes.
    #[cfg(test)]
    fn has_the_folders_row(&self) -> bool {
        self.table.row_of(self.row.folder).is_some_and(|row| Rc::ptr_eq(&row, &self.row))
    }

    fn with_view<R>(&self, list: &[Shot], store: &ReviewStore, xmp_sync: bool, read: impl FnOnce(&RowView<'_>) -> R) -> R {
        let index = store.index();
        debug_assert_eq!(index.len(), list.len(), "the list the store's values are parallel to");
        let (ratings, marks) = (store.ratings(), store.marks());
        read(&RowView { row: &self.row, shots: list, folders: index.folders(), ratings: &ratings, marks: &marks, xmp_sync })
    }

    /// The folder as this window holds it now: what a save would write of it.
    fn entries(&self, list: &[Shot], store: &ReviewStore) -> Entries {
        let (photos, turns) = self.with_view(list, store, false, |view| view.entries());
        Entries { photos, turns }
    }

    /// THE FIRST EDIT. Call it before every edit of one of this folder's photos reaches the
    /// store: the first call loads the row, and every later one does nothing. It comes BEFORE
    /// the edit so that the row is loaded from the file and the edit lands on top of that.
    ///
    /// Adopt, or the door: [`adoptable`]. Either way the read is taken into the row and onto this
    /// folder's photos of the list ([`FolderSession::take`]), so what the list shows for them is
    /// what was read whatever it showed before. Returns what the door said, if the folder went
    /// through it. A folder whose file could not be read is loaded empty, as an open loads it:
    /// its edits stay in memory and every save of it is refused until the file reads.
    #[cfg(test)]
    pub(crate) fn before_edit(&self, list: &[Shot], store: &ReviewStore) -> DoorNotices {
        if !self.has_the_folders_row() {
            return DoorNotices::new();
        }
        let mut held = self.held.borrow_mut();
        let Held::Peeked(peeked) = &mut *held else {
            return DoorNotices::new();
        };
        let adopt = adoptable(peeked, self.dir());
        let (read, notices) = match std::mem::replace(peeked, ReviewPeek::Absent) {
            // Nothing global is written on this path: no save status, no guard, no visit.
            ReviewPeek::Known { snapshot, stamp, .. } if adopt => {
                (FileRead { snapshot, stamp, load: ReviewLoad::Loaded, had_file: true, from_ledger: false }, DoorNotices::new())
            }
            _ => self.through_the_door(),
        };
        let stamp = read.stamp;
        let base = self.take(list, store, read, &Patches::default(), true);
        *held = Held::Writable(Writable { base, stamp, sent: None });
        notices
    }

    /// TODAY'S DOOR for a folder's review file, as an open goes through it: the one resolver
    /// with its conversion of an old-name file, the read that prefers this process's unsaved
    /// bytes and sets a damaged file aside, then, for this folder alone, what a landing does
    /// with the outcome: the guard is brought up to date (`support::note_review_load`), and a
    /// settled earlier attempt no longer says anything about a state just read
    /// (`support::forget_review_attempts`). The notices are collected, never shown.
    #[cfg(test)]
    fn through_the_door(&self) -> (FileRead, DoorNotices) {
        let dir = self.dir();
        // The stamp BEFORE the read. If the file changes between the two, the session holds an
        // older stamp than its content and looks again before its next write; taken after the
        // read, such a change would pass for the content that was read.
        let stamp = review_stamp(dir);
        let state = support::review_data_state(dir);
        let had_file = support::review_data_present(state, dir);
        let slot = Mutex::new(None);
        let (photos, rotations, attrs, from_ledger, load) = support::load_selection_through_ledger(state, dir, &slot);
        let mut notices = DoorNotices::new();
        if let Some((sentence, severity, _, _)) = slot.into_inner().unwrap_or_else(|e| e.into_inner()) {
            notices.push((sentence, severity));
        }
        if let Some(unreadable) = support::note_review_load(dir, load) {
            notices.push((unreadable, OpSeverity::Warn));
        }
        support::forget_review_attempts(dir);
        // Unsaved bytes are not on disk, and a file that could not be read was not read: neither
        // has a stamp to hold.
        let stamp = if from_ledger || matches!(load, ReviewLoad::Unresolved(_)) { None } else { stamp };
        (FileRead { snapshot: ReviewSnapshot { photos, rotations, attrs }, stamp, load, had_file, from_ledger }, notices)
    }

    /// Take a read of the folder's file into the row and onto this folder's photos of the list,
    /// as a landing takes an open's read, with `patches` on top. Returns the read as the row
    /// holds it WITHOUT the patches: the base they are measured against from here on.
    ///
    /// What a landing sets for a folder it opens is set here for this one: the values of its
    /// photos (through the store's install: a read is not a person's edit, so no Undo step and
    /// no touched row), the entries of its files that are not in the list, its turns, its attrs,
    /// whether it has a file, what the read found, the XMP journal, and the baseline. The other
    /// folders' values in the list are installed back as they were.
    fn take(&self, list: &[Shot], store: &ReviewStore, read: FileRead, patches: &Patches, seed_xmp: bool) -> Entries {
        #[cfg(test)]
        TAKEN.with(|c| c.set(c.get() + 1));
        let row = &self.row;
        let FileRead { snapshot: ReviewSnapshot { photos: read_photos, rotations, attrs }, stamp: _, load, had_file, from_ledger } = read;
        let index = store.index();
        debug_assert_eq!(index.len(), list.len(), "the list the store's values are parallel to");
        let folders = index.folders();
        let (mut ratings, mut marks) = (store.ratings().to_vec(), store.marks().to_vec());
        support::apply_selection_of(row.folder, &read_photos, list, &folders, &mut ratings, &mut marks);
        // The XMP journal starts from the ratings as read, as at a landing
        // (`support::reseed_xmp_journal`): the ratings a folder already had never write sidecars,
        // only what this window changes on top of them.
        if seed_xmp {
            let own: Vec<usize> = (0..list.len()).filter(|&place| folders.at(place) == Some(row.folder)).collect();
            let own_shots: Vec<Shot> = own.iter().map(|&place| list[place].clone()).collect();
            let own_ratings: Vec<i32> = own.iter().map(|&place| ratings[place]).collect();
            support::reseed_xmp_journal(&own_shots, &own_ratings, &row.xmp_journal);
        }
        // The read AS THE ROW HOLDS IT: its photos of the list through the list's own values
        // (which clamp a hand-edited file as an open does), the rest as the file has them. The
        // base is taken in this form, so that a difference from it is a change a person made.
        let mut photos = support::selection_map_of(row.folder, list, &folders, &ratings, &marks);
        support::merge_selection_extra(&mut photos, &support::selection_leftover_of(row.folder, read_photos, list, &folders));
        let turns = rotations.iter().filter(|(_, &turn)| turn & 3 != 0).map(|(name, &turn)| (name.clone(), turn & 3)).collect();
        let base = Entries { photos, turns };
        // The baseline is the read itself, so a save is owed exactly where this window's state
        // differs from the file. A read of this process's own unsaved bytes starts dirty, as at
        // a landing (`support::adopted_baseline_stays_dirty`): they are newer than the file and
        // are written again whatever became of their save.
        *row.baseline.borrow_mut() = if from_ledger { Default::default() } else { selection_dirty_json_on_ui(&base.photos, &base.turns, &attrs).into() };
        let mut now = base.clone();
        patches.put_on(&mut now);
        if !patches.photos.is_empty() {
            support::apply_selection_of(row.folder, &now.photos, list, &folders, &mut ratings, &mut marks);
        }
        *row.leftovers.borrow_mut() = support::selection_leftover_of(row.folder, now.photos, list, &folders);
        row.rotations.install(now.turns.into_iter().collect());
        // A session changes no attr (the sort, the photo to resume on and the panels are the
        // photo view's): the file's own are kept and written back as they were read.
        *row.attrs.borrow_mut() = attrs;
        row.had_file.set(had_file);
        row.review_load.set(load);
        store.install(index.clone(), ratings, marks);
        base
    }

    /// Another writer's file, or a read through the door, becomes the base: this window's
    /// patches are worked out against the base it replaces and put on top of it.
    #[cfg(test)]
    fn take_as_base(&self, writable: &mut Writable, list: &[Shot], store: &ReviewStore, read: FileRead) {
        let patches = self.entries(list, store).since(&writable.base);
        writable.stamp = read.stamp;
        writable.base = self.take(list, store, read, &patches, true);
    }

    /// Save the folder, if a save is owed. Through the one shared save, under the reason of a
    /// folder being LEFT (`SaveReason::Leaving`): its rule is the one a folder beside needs. It
    /// writes when the snapshot differs from the baseline or the folder's newest attempt is
    /// pending or failed, so a session that changed nothing since its last save never writes
    /// over what another program saved; it syncs the XMP ratings first; it moves nothing out of
    /// the settings' remembered lists and raises no notice (both are the tick's alone). A folder
    /// that was never edited is never saved (`RowSaved::NothingLoaded`): its row holds nothing
    /// of its file.
    ///
    /// BEFORE A WRITE the session looks at the file, and only before a write: with nothing owed
    /// it neither reads nor writes.
    /// - The file's stamp is the stamp the session holds, both known: the write goes ahead.
    /// - Otherwise it peeks ([`FolderSession::look_before_writing`]).
    ///
    /// The gap between this look and the writer thread's write stays: there is no lock between
    /// windows, and the last writer wins.
    ///
    /// `enqueue` is `support::enqueue_review_data` in the app. Returns what the shared save
    /// did, and what the door said if the folder went through it.
    #[cfg(test)]
    pub(crate) fn save(
        &self,
        list: &[Shot],
        store: &ReviewStore,
        xmp_sync: bool,
        enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
    ) -> (RowSaved, DoorNotices) {
        // The folder has been opened since: it is the open folder's callers' to save.
        if !self.has_the_folders_row() {
            return (RowSaved::NothingLoaded, DoorNotices::new());
        }
        let mut held = self.held.borrow_mut();
        let Held::Writable(writable) = &mut *held else {
            debug_assert!(!self.row.touched.get(), "a photo of this folder was edited before `before_edit`");
            return (RowSaved::NothingLoaded, DoorNotices::new());
        };
        let dir = self.dir();
        let mut notices = DoorNotices::new();
        let unchanged = !support::review_data_unresolved(dir) && matches!((writable.stamp, review_stamp(dir)), (Some(held), Some(now)) if held == now);
        let mut looked = unchanged;
        if !unchanged && self.with_view(list, store, xmp_sync, support::final_save_owed) {
            self.look_before_writing(writable, list, store, &mut notices);
            looked = true;
        }
        let mut handed = None;
        let saved = self.with_view(list, store, xmp_sync, |view| {
            support::save_row(SaveReason::Leaving, view, |dir, bytes| {
                // Never expected: the shared save writes only what `final_save_owed` said is
                // owed, and that was looked at. Refused rather than written unlooked.
                if !looked {
                    return Err(std::io::Error::other("the review file was not looked at before this write"));
                }
                // The very bytes the writer gets, as the reader will read them back.
                handed = Some(support::parse_selection(&bytes).ok().map(ReviewSnapshot::from));
                enqueue(dir, bytes)
            })
        });
        if let Some(sent) = handed {
            writable.sent = sent;
            writable.stamp = None; // the writer thread changes the file from here on
        }
        if matches!(saved, RowSaved::Written | RowSaved::Unchanged) {
            self.row.touched.set(false);
        }
        (saved, notices)
    }

    /// The look at the file before a write, when its stamp is not the one the session holds.
    /// Decided by content:
    /// - this process's own bytes for the folder, still queued or kept after a failed write: the
    ///   session's own (nobody else in this process saves a folder that is not open). The write
    ///   goes ahead behind them; nothing is read into the row.
    /// - a snapshot equal to what this session last handed to the writer: its own write, landed.
    ///   Its stamp is taken; nothing is read into the row.
    /// - any other file under the new name was written by SOMEBODY ELSE: it becomes the base,
    ///   this window's patches go on top, and then the write.
    /// - everything else goes through today's door, as at the first edit: no file, a read that
    ///   knows nothing, a file under the old name, a folder marked unreadable. A door that
    ///   cannot read the file leaves the row as this window holds it, and the shared save
    ///   refuses the write (`support::save_selection_via`).
    #[cfg(test)]
    fn look_before_writing(&self, writable: &mut Writable, list: &[Shot], store: &ReviewStore, notices: &mut DoorNotices) {
        let dir = self.dir();
        if !support::review_data_unresolved(dir) {
            match peek(dir) {
                ReviewPeek::Known { source: ReviewSource::Ledger, .. } => {
                    writable.stamp = None;
                    return;
                }
                ReviewPeek::Known { snapshot, stamp, .. } if writable.sent.as_ref() == Some(&snapshot) => {
                    writable.stamp = stamp;
                    return;
                }
                ReviewPeek::Known { snapshot, source: ReviewSource::New, stamp: stamp @ Some(_) } => {
                    let read = FileRead { snapshot, stamp, load: ReviewLoad::Loaded, had_file: true, from_ledger: false };
                    self.take_as_base(writable, list, store, read);
                    return;
                }
                _ => {}
            }
        }
        let (read, said) = self.through_the_door();
        notices.extend(said);
        if matches!(read.load, ReviewLoad::Unresolved(_)) {
            writable.stamp = None;
            return;
        }
        self.take_as_base(writable, list, store, read);
    }

    /// Does the walk over the folders beside ([`save_touched`]) stop at this one? A folder a
    /// person has edited since its last save, or one whose newest save failed on disk (nothing
    /// in memory changes then, so no edit would bring the walk back to it).
    #[cfg(test)]
    fn asks_for_a_save(&self) -> bool {
        let edited_or_failed = self.row.touched.get() || support::review_final_status(self.dir()) == Some(ReviewSaveStatus::Failed);
        self.writable() && self.has_the_folders_row() && edited_or_failed
    }

    /// End the session: its last save, and its row beside ends with it. Before the photo view
    /// opens this folder, the session ends: the landing reads the file again (or the bytes of a
    /// save still on its way), into a row of its own.
    #[cfg(test)]
    pub(crate) fn end(
        self,
        list: &[Shot],
        store: &ReviewStore,
        xmp_sync: bool,
        enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
    ) -> (RowSaved, DoorNotices) {
        let done = self.save(list, store, xmp_sync, enqueue);
        self.table.end_beside(self.row.folder);
        done
    }
}

/// THE WALK over the folders that are not the open one: each session whose folder a person has
/// edited since its last save (the row's `touched` note, set by `ReviewStore::edit`), or whose
/// newest save failed on disk, is saved; no other is looked at. For each folder it stopped at:
/// what its save did, and what the door said. The open folder is not walked: its callers save
/// it by their own rules, whatever its row's note says.
#[cfg(test)]
pub(crate) fn save_touched<'a>(
    sessions: impl IntoIterator<Item = &'a FolderSession>,
    list: &[Shot],
    store: &ReviewStore,
    xmp_sync: bool,
    enqueue: impl Fn(&Path, Vec<u8>) -> std::io::Result<()>,
) -> Vec<(FolderIx, RowSaved, DoorNotices)> {
    sessions
        .into_iter()
        .filter(|session| session.asks_for_a_save())
        .map(|session| {
            let (saved, notices) = session.save(list, store, xmp_sync, &enqueue);
            (session.folder(), saved, notices)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::ShotId;
    use crate::review_peek::{review_peek, PeekWhy};
    use crate::review_store::{Review, ReviewCommands, Stepped};
    use crate::support::{TestWriter, LEGACY_SELECTION_FILE, SELECTION_FILE, SELECTION_MAX_BYTES};

    /// A spelling for the open folder of a unit that never saves it.
    const OPEN: &str = "X:/generated/open";

    /// A folder on disk made for one unit, and its spelling.
    fn folder(tag: &str) -> (PathBuf, String) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("falcon-session-{tag}-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let spelling = dir.display().to_string();
        (dir, spelling)
    }

    fn photo(dir: &Path, name: &str) -> Shot {
        Shot { id: 0, name: name.into(), has_raw: false, has_jpg: true, raw: None, jpg: Some(dir.join(format!("{name}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
    }

    fn sel(rating: u8, flag: bool, reject: bool) -> Sel {
        Sel { rating, flag, reject }
    }

    fn entries<const N: usize>(photos: [(&str, Sel); N]) -> BTreeMap<String, Sel> {
        photos.into_iter().map(|(name, sel)| (name.to_string(), sel)).collect()
    }

    /// A review file as another program, or an earlier run, left it.
    fn put(dir: &Path, name: &str, json: &str) {
        std::fs::write(dir.join(name), json).unwrap();
    }

    /// What the folder's review file holds on disk, read as the reader reads it.
    fn file(dir: &Path) -> Option<ReviewSnapshot> {
        let bytes = std::fs::read(support::review_write_target(dir)).ok()?;
        Some(support::parse_selection(&bytes).expect("a review file").into())
    }

    /// A window's pieces without a window: the table with its open folder, a list of several
    /// folders' photos with the store and the shared commands over it, and a writer's queue that
    /// the real writer loop drains.
    struct Rig {
        table: Rc<FolderTable>,
        list: Vec<Shot>,
        owners: Vec<FolderIx>,
        store: Rc<ReviewStore>,
        commands: ReviewCommands,
        history: Rc<RefCell<UndoRedo>>,
        writer: TestWriter,
    }

    impl Rig {
        fn new(open: &str) -> Rig {
            let table = Rc::new(FolderTable::new());
            table.land_open(open, false);
            let store = Rc::new(ReviewStore::new(table.clone()));
            let history = Rc::new(RefCell::new(UndoRedo::default()));
            let commands = ReviewCommands::new(store.clone(), history.clone(), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
            Rig { table, list: Vec::new(), owners: Vec::new(), store, commands, history, writer: TestWriter::new() }
        }

        /// A list lands: `photos` are (the folder, a file name in it), every folder with a row.
        /// Through the table's landing of a list of several folders and the store's install,
        /// the values carried by each photo's name in its folder. The landing's verdict.
        fn land(&mut self, photos: &[(&Path, &str)]) -> crate::identity::LandingVerdict {
            let list: Vec<Shot> = photos.iter().map(|(dir, name)| photo(dir, name)).collect();
            let owners: Vec<FolderIx> = photos.iter().map(|(dir, _)| FolderIx::of(&dir.display().to_string())).collect();
            let before = self.store.index();
            let landing = self.table.land_list((&self.list, &before), &list, &owners);
            let (ratings, marks) = support::carry_review_by_key((&self.list, &before.folders(), &self.store.ratings(), &self.store.marks()), (&list, &landing.index.folders()));
            self.store.install(landing.index, ratings, marks);
            (self.list, self.owners) = (list, owners);
            landing.verdict
        }

        fn place(&self, dir: &Path, name: &str) -> usize {
            let folder = FolderIx::of(&dir.display().to_string());
            (0..self.list.len()).find(|&at| self.owners[at] == folder && self.list[at].name == name).expect("a photo of the list")
        }

        fn id(&self, dir: &Path, name: &str) -> ShotId {
            self.store.id_at(self.place(dir, name)).expect("an id for every photo")
        }

        /// The photo's (stars, marks) in the list.
        fn at(&self, dir: &Path, name: &str) -> (i32, u8) {
            let place = self.place(dir, name);
            (self.store.rating_at(place), self.store.marks_at(place))
        }

        /// A person stars a photo of a session's folder, as a callback will: the session first,
        /// then the shared command. What the session's door said.
        fn star(&self, session: &FolderSession, dir: &Path, name: &str, rating: i32) -> DoorNotices {
            let said = session.before_edit(&self.list, &self.store);
            self.commands.set_rating(self.id(dir, name), rating).expect("the photo is in the list");
            said
        }

        /// The same for a mark.
        fn mark(&self, session: &FolderSession, dir: &Path, name: &str, mark: u8) -> DoorNotices {
            let said = session.before_edit(&self.list, &self.store);
            self.commands.set_mark(self.id(dir, name), &|_| mark).expect("the photo is in the list");
            said
        }

        /// The session's save, into the writer's queue.
        fn save(&self, session: &FolderSession) -> (RowSaved, DoorNotices) {
            session.save(&self.list, &self.store, false, |dir, bytes| self.writer.enqueue(dir, bytes))
        }
    }

    /// An unchanged stamp adopts the peeked snapshot, and the file is not read a second time.
    /// The folder's file is peeked; then other bytes are put under the SAME stamp (the same
    /// length, the modified time put back), so that any second read would bring those. The first
    /// edit takes the snapshot in hand: no door, no peek, nothing global written. The row holds
    /// what an open would have loaded (the stars on its photos of the list, the entry of a file
    /// that is not in the list, the turns, the attrs), the open folder's photo of the same name
    /// keeps its own value, and the save writes the adopted state with the edit on top.
    ///
    /// FALSIFIER (run): let `adoptable` answer `false` for every peek: the door runs (its count
    /// moves) and the row holds the bytes that were put under the same stamp.
    #[test]
    fn an_unchanged_stamp_adopts_the_peeked_snapshot_and_the_file_is_not_read_again() {
        let (dir, spelling) = folder("adopt");
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3},"away":{"rating":2,"flag":true}},"rotations":{"p1":1,"away":2},"sort":"name.desc"}"#);
        let peeked = review_peek(&dir);
        let ReviewPeek::Known { source: ReviewSource::New, stamp: Some(stamp), .. } = &peeked else { panic!("premise: the file reads") };
        let stamp = *stamp;
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":5},"away":{"rating":4,"flag":true}},"rotations":{"p1":3,"away":2},"sort":"name.desc"}"#);
        std::fs::File::options().write(true).open(dir.join(SELECTION_FILE)).unwrap().set_modified(stamp.modified).unwrap();
        assert_eq!(review_stamp(&dir), Some(stamp), "premise: other bytes, the peeked stamp");
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, peeked).expect("a folder beside the open one");
        let open = Path::new(OPEN);
        rig.land(&[(open, "p1"), (&dir, "p1"), (&dir, "p2")]);
        rig.commands.set_rating(rig.id(open, "p1"), 1); // the open folder's own photo of the same name
        let (door_runs, (peeks, taken)) = (support::review_ladder_runs(), session_counts());
        assert!(!session.writable());
        assert_eq!(session.before_edit(&rig.list, &rig.store), DoorNotices::new());
        assert!(session.writable());
        assert_eq!((support::review_ladder_runs(), session_counts()), (door_runs, (peeks, taken + 1)), "no door and no peek: the snapshot in hand is taken");
        let row = rig.table.row_of(session.folder()).expect("the row beside");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2"), rig.at(open, "p1")), ((3, 0), (0, 0), (1, 0)), "the peeked stars on this folder's photos; the open folder's namesake keeps its own");
        assert_eq!(*row.leftovers.borrow(), entries([("away", sel(2, true, false))]), "the entry of a file that is not in the list waits in the row");
        assert_eq!(row.turns_snapshot(), BTreeMap::from([("away".to_string(), 2u8), ("p1".to_string(), 1)]));
        assert_eq!((row.attrs.borrow().sort.as_deref(), row.had_file.get(), row.review_load.get()), (Some("name.desc"), true, ReviewLoad::Loaded), "as an open loads it");
        assert_eq!((row.touched.get(), rig.history.borrow().undo.len()), (false, 1), "a read is not an edit: no row noted, and no Undo step beside the open folder's one");
        assert!(!support::review_data_unresolved(&dir) && support::review_final_status(&dir).is_none(), "nothing global was written");
        // The edit lands on top, and the save writes the adopted state with it.
        assert_eq!(rig.star(&session, &dir, "p2", 4), DoorNotices::new());
        assert!(row.touched.get(), "the edit notes the photo's own row");
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        assert_eq!((support::review_ladder_runs(), session_counts()), (door_runs, (peeks, taken + 1)), "the stamp is the one held: no look before this write");
        rig.writer.run(0);
        let saved = file(&dir).expect("the review file");
        assert_eq!(saved.photos, entries([("away", sel(2, true, false)), ("p1", sel(3, false, false)), ("p2", sel(4, false, false))]));
        assert_eq!((saved.rotations, saved.attrs.sort.as_deref()), (BTreeMap::from([("away".to_string(), 2u8), ("p1".to_string(), 1)]), Some("name.desc")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A changed stamp reads the file again, through today's door: another program saved the
    /// folder after the peek, and the first edit loads what the file holds now, never the peek.
    ///
    /// FALSIFIER (run): drop the stamp's comparison from `adoptable` (`review_stamp(dir).is_some()`
    /// in place of the equality): the stale peek is adopted, and the other program's flag and
    /// star are gone from the list and from the file.
    #[test]
    fn a_changed_stamp_reads_the_file_again_through_todays_door() {
        let (dir, spelling) = folder("changed");
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3}}}"#);
        let peeked = review_peek(&dir);
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3,"flag":true},"p2":{"rating":1}}}"#);
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, peeked).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir, "p2")]);
        let (door_runs, (peeks, taken)) = (support::review_ladder_runs(), session_counts());
        assert_eq!(rig.mark(&session, &dir, "p2", MARK_REJECT), DoorNotices::new(), "the file reads: the door has nothing to say");
        assert_eq!((support::review_ladder_runs(), session_counts()), (door_runs + 1, (peeks, taken + 1)), "through the door, once");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2")), ((3, MARK_FLAG), (1, MARK_REJECT)), "the file as it is now, and the edit on top");
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        rig.writer.run(0);
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(3, true, false)), ("p2", sel(1, false, true))]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One case of [`every_case_without_positive_evidence_goes_through_the_door`]: the folder's
    /// files, what is queued for it in this process, whether an earlier open marked it
    /// unreadable, and the peek handed to the session (`None`: the reader's own, made last).
    struct Case {
        name: &'static str,
        files: &'static [(&'static str, &'static str)],
        queued: Option<&'static str>,
        marked: bool,
        handed: Option<ReviewPeek>,
    }

    /// The case set up and brought to its first edit's read. The door ran exactly once for it
    /// and its read was taken; the session peeked at nothing itself.
    fn first_edit(case: Case) -> (PathBuf, Rig, FolderSession) {
        let (dir, spelling) = folder("door");
        for (name, json) in case.files {
            put(&dir, name, json);
        }
        let mut rig = Rig::new(OPEN);
        if let Some(bytes) = case.queued {
            rig.writer.enqueue(&dir, bytes.as_bytes().to_vec()).expect("queued");
        }
        if case.marked {
            let _ = support::note_review_load(&dir, ReviewLoad::Unresolved(support::ReviewUnreadable::ReadError));
        }
        let peeked = case.handed.unwrap_or_else(|| review_peek(&dir));
        let session = FolderSession::begin(&rig.table, &spelling, peeked).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir, "p2")]);
        let (door_runs, (peeks, taken)) = (support::review_ladder_runs(), session_counts());
        assert_eq!(session.before_edit(&rig.list, &rig.store), DoorNotices::new(), "{}: nothing to say", case.name);
        assert_eq!((support::review_ladder_runs(), session_counts()), (door_runs + 1, (peeks, taken + 1)), "{}: through the door, once, and not adopted", case.name);
        (dir, rig, session)
    }

    /// Every case without positive evidence goes through today's door and is not adopted: no
    /// file; a peek that knew nothing; this process's own queued bytes; a file under the old
    /// name, which the door converts as an open does, so the folder holds the new name only; both
    /// names present, where the file's stamp cannot be known; no stamp on either side; and a
    /// folder that an earlier open marked unreadable, whose mark the door's read ends.
    ///
    /// FALSIFIER (run): in `adoptable`, accept every `Known` peek whatever its source, stamp or
    /// the folder's mark (`ReviewPeek::Known { .. } => true`): the queued-bytes, old-name,
    /// two-names, no-stamp and marked rows redden. In `before_edit`, send only `Known` peeks to
    /// the door and take `Absent` and `Unknown` as an empty read: the first two rows redden.
    #[test]
    fn every_case_without_positive_evidence_goes_through_the_door() {
        const THREE: &str = r#"{"photos":{"p1":{"rating":3}}}"#;
        const ONE: &str = r#"{"photos":{"p1":{"rating":1},"p2":{"rating":1}}}"#;
        let stale = || ReviewSnapshot { photos: entries([("p1", sel(5, false, false))]), rotations: BTreeMap::new(), attrs: FolderAttrs::default() };

        // No file: the folder starts empty, and its first save makes the file, under the new name.
        let (dir, rig, session) = first_edit(Case { name: "no file", files: &[], queued: None, marked: false, handed: None });
        let row = rig.table.row_of(session.folder()).expect("the row beside");
        assert_eq!((rig.at(&dir, "p1"), row.had_file.get(), row.review_load.get()), ((0, 0), false, ReviewLoad::Absent));
        rig.star(&session, &dir, "p1", 2);
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        rig.writer.run(0);
        assert_eq!(std::fs::read(dir.join(SELECTION_FILE)).ok().map(|bytes| ReviewSnapshot::from(support::parse_selection(&bytes).unwrap()).photos), Some(entries([("p1", sel(2, false, false))])));
        let _ = std::fs::remove_dir_all(dir);

        // A peek that knew nothing (the read failed when the folder was looked at): the file is read now.
        let (dir, rig, _session) = first_edit(Case { name: "a peek that knew nothing", files: &[(SELECTION_FILE, THREE)], queued: None, marked: false, handed: Some(ReviewPeek::Unknown(PeekWhy::ReadError)) });
        assert_eq!(rig.at(&dir, "p1"), (3, 0));
        let _ = std::fs::remove_dir_all(dir);

        // This process's own queued bytes: the door reads them, and they stay owed to the disk.
        let (dir, rig, session) = first_edit(Case { name: "queued bytes", files: &[(SELECTION_FILE, THREE)], queued: Some(ONE), marked: false, handed: None });
        let row = rig.table.row_of(session.folder()).expect("the row beside");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2"), row.baseline.borrow().is_empty()), ((1, 0), (1, 0), true), "the queued state, with a baseline that owes it to the disk");
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()), "written again with no edit made");
        rig.writer.run(0);
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(1, false, false)), ("p2", sel(1, false, false))]));
        let _ = std::fs::remove_dir_all(dir);

        // A file under the old name: converted exactly as an open converts it.
        let (dir, rig, session) = first_edit(Case { name: "the old name", files: &[(LEGACY_SELECTION_FILE, THREE)], queued: None, marked: false, handed: None });
        assert_eq!(rig.at(&dir, "p1"), (3, 0));
        assert!(dir.join(SELECTION_FILE).exists() && !dir.join(LEGACY_SELECTION_FILE).exists(), "the folder holds the new name only, as after an open");
        rig.star(&session, &dir, "p2", 4);
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        rig.writer.run(0);
        assert!(dir.join(SELECTION_FILE).exists() && !dir.join(LEGACY_SELECTION_FILE).exists(), "and a write leaves no old-name file beside it");
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(3, false, false)), ("p2", sel(4, false, false))]));
        let _ = std::fs::remove_dir_all(dir);

        // Both names present: the peek has the new file's stamp, and the folder's cannot be known.
        let both: &[(&str, &str)] = &[(SELECTION_FILE, THREE), (LEGACY_SELECTION_FILE, ONE)];
        let (dir, rig, _session) = first_edit(Case { name: "both names", files: both, queued: None, marked: false, handed: None });
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2")), ((3, 0), (0, 0)), "the new name's file, as the door chooses");
        let _ = std::fs::remove_dir_all(dir);

        // No stamp on either side is not an equal stamp: the snapshot in hand is not taken.
        let handed = ReviewPeek::Known { snapshot: stale(), source: ReviewSource::New, stamp: None };
        let (dir, rig, _session) = first_edit(Case { name: "no stamp on either side", files: both, queued: None, marked: false, handed: Some(handed) });
        assert_eq!(review_stamp(&dir), None, "premise: two names, no stamp");
        assert_eq!(rig.at(&dir, "p1"), (3, 0), "what the file holds, not what was in hand");
        let _ = std::fs::remove_dir_all(dir);

        // A folder marked unreadable by an earlier open: its file and its stamp are as peeked, and still the door reads it.
        let (dir, rig, _session) = first_edit(Case { name: "marked unreadable", files: &[(SELECTION_FILE, THREE)], queued: None, marked: true, handed: None });
        assert_eq!(rig.at(&dir, "p1"), (3, 0));
        assert!(!support::review_data_unresolved(&dir), "the read ends the mark, as a reopen does");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A load that comes back unreadable gives no write. The folder's file is over the size an
    /// open reads: the first edit's door hands back the sentence an open shows, the edit stays in
    /// memory, the save is refused (and the sentence handed back again), nothing reaches the
    /// writer, and the file is byte for byte what it was. When the file reads again, the next
    /// save takes it as the base through the door and puts this window's edit on top.
    ///
    /// FALSIFIER (run): in `through_the_door`, leave the guard as it was (drop the
    /// `support::note_review_load` call): no sentence comes back, and the save writes over the
    /// file that was never read.
    #[test]
    fn a_folder_whose_file_cannot_be_read_is_never_written_and_the_warning_comes_back() {
        let (dir, spelling) = folder("unreadable");
        let target = dir.join(SELECTION_FILE);
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3}}}"#);
        std::fs::File::options().write(true).open(&target).unwrap().set_len(SELECTION_MAX_BYTES + 1).unwrap();
        let (bytes, modified) = (std::fs::read(&target).unwrap(), std::fs::metadata(&target).unwrap().modified().unwrap());
        let peeked = review_peek(&dir);
        assert_eq!(peeked, ReviewPeek::Unknown(PeekWhy::TooLarge), "premise");
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, peeked).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir, "p2")]);
        let warning: DoorNotices = vec![(support::review_unreadable_warning(support::ReviewUnreadable::TooLarge), OpSeverity::Warn)];
        assert_eq!(rig.star(&session, &dir, "p2", 4), warning, "the door's sentence, handed back");
        assert!(support::review_data_unresolved(&dir), "the guard is up, as after an open");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2")), ((0, 0), (4, 0)), "loaded empty, as an open loads it; the edit stays in memory");
        assert_eq!(rig.save(&session), (RowSaved::NotWritten, warning.clone()), "refused, and said again");
        rig.writer.run(0);
        assert_eq!(rig.writer.queued.get(), 0, "nothing reached the writer");
        assert!(std::fs::read(&target).unwrap() == bytes && std::fs::metadata(&target).unwrap().modified().unwrap() == modified, "the file is byte for byte what it was");
        // The file reads again.
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":2},"p2":{"rating":1,"flag":true}}}"#);
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        assert!(!support::review_data_unresolved(&dir), "the read ends the mark");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2")), ((2, 0), (4, 0)), "the list shows what was read, with this window's edit on top");
        rig.writer.run(0);
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(2, false, false)), ("p2", sel(4, false, false))]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The session's own write is never taken for another program's. Before a write: with the
    /// stamp it holds, no look at all; with its earlier write still queued, a look that finds
    /// this process's own bytes; with that write landed, a look that finds its own snapshot and
    /// takes the new stamp; after a write that failed on disk, its own kept bytes. In none of
    /// them is anything read into the row. With nothing owed it does not even look. And because
    /// its own writes never become the base, every edit of the session stays this window's: an
    /// older copy of the file written back over it loses none of them.
    ///
    /// FALSIFIER (run): in `look_before_writing`, drop the arm that knows the session's own
    /// snapshot (the `writable.sent` comparison): its landed write is read back into the row as
    /// another writer's (the count of reads taken moves).
    #[test]
    fn a_sessions_own_write_is_never_taken_for_another_programs() {
        let (dir, spelling) = folder("own-write");
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3}}}"#);
        let older = std::fs::read(dir.join(SELECTION_FILE)).unwrap();
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, review_peek(&dir)).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir, "p2"), (&dir, "p3")]);
        rig.star(&session, &dir, "p2", 4);
        let (door_runs, (peeks, taken)) = (support::review_ladder_runs(), session_counts());
        // The stamp is the one it holds.
        assert_eq!((rig.save(&session).0, session_counts()), (RowSaved::Written, (peeks, taken)), "no look");
        // Its first write is still queued.
        rig.star(&session, &dir, "p3", 5);
        assert_eq!((rig.save(&session).0, session_counts()), (RowSaved::Written, (peeks + 1, taken)), "a look: this process's own queued bytes");
        rig.writer.run(0);
        // Its write has landed: the file is not the file it read, and it is its own.
        rig.mark(&session, &dir, "p1", MARK_FLAG);
        assert_eq!((rig.save(&session).0, session_counts()), (RowSaved::Written, (peeks + 2, taken)), "a look: its own snapshot, nothing read into the row");
        rig.writer.run(0);
        // Nothing changed since.
        let queued = rig.writer.queued.get();
        assert_eq!((rig.save(&session).0, session_counts(), rig.writer.queued.get()), (RowSaved::Unchanged, (peeks + 2, taken), queued), "nothing owed: not looked at, not written");
        // A write that fails on disk: its bytes are kept, and they are its own.
        rig.star(&session, &dir, "p3", 1);
        assert_eq!(rig.save(&session).0, RowSaved::Written);
        rig.writer.run(usize::MAX);
        assert_eq!(support::review_final_status(&dir), Some(ReviewSaveStatus::Failed), "premise: it failed on disk");
        assert_eq!((rig.save(&session).0, session_counts().1), (RowSaved::Written, taken), "the failed attempt forces the write, behind its own kept bytes");
        rig.writer.run(0);
        let all = entries([("p1", sel(3, true, false)), ("p2", sel(4, false, false)), ("p3", sel(1, false, false))]);
        assert_eq!((file(&dir).expect("the review file").photos, support::review_ladder_runs()), (all, door_runs), "every edit is on disk, and the door was never needed");
        // An older copy of the file comes back over it (a program that read it before this
        // window's edits): the base is still the file the session first read, so all of them
        // are patches and go on top.
        std::fs::write(dir.join(SELECTION_FILE), &older).unwrap();
        rig.star(&session, &dir, "p2", 5);
        assert_eq!((rig.save(&session).0, session_counts().1), (RowSaved::Written, taken + 1), "another writer's file: taken as the base");
        rig.writer.run(0);
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(3, true, false)), ("p2", sel(5, false, false)), ("p3", sel(1, false, false))]), "no edit of this window is lost");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Another program's file is never overwritten unread. Between two writes of the session
    /// another program saves the folder: it stars a photo this window never touched, re-stars
    /// one this window rejected, adds a turn and a sort, and holds neither of this window's
    /// edits. While this window owes nothing it neither reads nor writes, and the other
    /// program's file stands. At its next edit the file becomes the base and this window's
    /// patches go on top: the other program's star, turn and sort survive, and this window's
    /// value wins for the photo both touched.
    ///
    /// FALSIFIER (run): in `look_before_writing`, take every file that reads for the session's
    /// own (drop the `if writable.sent...` guard from the arm above the "somebody else" arm):
    /// the write goes out with the other program's star, turn and sort lost.
    #[test]
    fn another_programs_file_becomes_the_base_and_this_windows_patches_go_on_top() {
        let (dir, spelling) = folder("other-writer");
        put(&dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":3},"away":{"rating":2}},"rotations":{"p1":1}}"#);
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, review_peek(&dir)).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir, "p2"), (&dir, "p3")]);
        rig.mark(&session, &dir, "p1", MARK_REJECT);
        rig.star(&session, &dir, "p2", 4);
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        rig.writer.run(0);
        const THEIRS: &str = r#"{"photos":{"p1":{"rating":5},"p3":{"rating":1},"away":{"rating":2}},"rotations":{"p1":1,"p3":2},"sort":"name.desc"}"#;
        put(&dir, SELECTION_FILE, THEIRS);
        // This window has changed nothing since its own save.
        let (door_runs, (peeks, taken), queued) = (support::review_ladder_runs(), session_counts(), rig.writer.queued.get());
        assert_eq!((rig.save(&session), session_counts(), rig.writer.queued.get()), ((RowSaved::Unchanged, DoorNotices::new()), (peeks, taken), queued), "nothing owed: neither read nor written");
        assert_eq!(std::fs::read_to_string(dir.join(SELECTION_FILE)).unwrap(), THEIRS, "the other program's file stands");
        // An edit: a write is owed, and the file is not this session's.
        rig.star(&session, &dir, "p2", 5);
        assert_eq!(rig.save(&session), (RowSaved::Written, DoorNotices::new()));
        assert_eq!((support::review_ladder_runs(), session_counts()), (door_runs, (peeks + 1, taken + 1)), "peeked once, and taken as the base");
        assert_eq!((rig.at(&dir, "p1"), rig.at(&dir, "p2"), rig.at(&dir, "p3")), ((3, MARK_REJECT), (5, 0), (1, 0)), "the list shows their star, and this window's own values");
        rig.writer.run(0);
        let saved = file(&dir).expect("the review file");
        assert_eq!(saved.photos, entries([("away", sel(2, false, false)), ("p1", sel(3, false, true)), ("p2", sel(5, false, false)), ("p3", sel(1, false, false))]), "their star for another photo survives; this window's edit wins for the photo both touched");
        assert_eq!((saved.rotations, saved.attrs.sort.as_deref()), (BTreeMap::from([("p1".to_string(), 1u8), ("p3".to_string(), 2)]), Some("name.desc")), "their turn and their sort are kept");
        // And the session knows that write as its own.
        rig.star(&session, &dir, "p3", 2);
        assert_eq!((rig.save(&session).0, session_counts()), (RowSaved::Written, (peeks + 2, taken + 1)), "its own write: nothing read into the row");
        rig.writer.run(0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The walk over the folders that are not the open one stops at the folders a person edited
    /// since their last save, and at no other: not at one that was edited and saved, not at one
    /// that was never edited. A folder's note is cleared by its save. A save that then fails on
    /// disk changes nothing in memory, and the walk comes back to it. A session that ends saves
    /// once more, and its row beside ends with it.
    ///
    /// FALSIFIER (run): in `save_touched`, walk every session (drop the filter): the folder that
    /// was saved earlier is stopped at too. In `FolderSession::save`, keep the row's note after
    /// a save: the second walk stops again. In `asks_for_a_save`, drop the failed-save term: the
    /// failed write is never retried.
    #[test]
    fn the_walk_saves_the_folders_a_person_edited_and_looks_at_no_other() {
        let [(dir_b, spelling_b), (dir_c, spelling_c), (dir_d, spelling_d)] = [folder("walk-b"), folder("walk-c"), folder("walk-d")];
        for dir in [&dir_b, &dir_c, &dir_d] {
            put(dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":1}}}"#);
        }
        let mut rig = Rig::new(OPEN);
        let [b, c, d] = [(&dir_b, &spelling_b), (&dir_c, &spelling_c), (&dir_d, &spelling_d)].map(|(dir, spelling)| FolderSession::begin(&rig.table, spelling, review_peek(dir)).expect("a folder beside the open one"));
        rig.land(&[(&dir_b, "p1"), (&dir_c, "p1"), (&dir_d, "p1")]);
        let walk = |rig: &Rig| save_touched([&b, &c, &d], &rig.list, &rig.store, false, |dir, bytes| rig.writer.enqueue(dir, bytes));
        // C was edited and saved earlier; D was never edited; B is edited now.
        rig.star(&c, &dir_c, "p1", 2);
        assert_eq!(walk(&rig), vec![(c.folder(), RowSaved::Written, DoorNotices::new())]);
        rig.writer.run(0);
        rig.star(&b, &dir_b, "p1", 5);
        let (reads, queued) = ((support::review_ladder_runs(), session_counts()), rig.writer.queued.get());
        assert_eq!(walk(&rig), vec![(b.folder(), RowSaved::Written, DoorNotices::new())], "the folder that was edited, and no other");
        assert_eq!(((support::review_ladder_runs(), session_counts()), rig.writer.queued.get()), (reads, queued + 1), "one write, and no other folder's file looked at");
        assert_eq!(walk(&rig), vec![], "its note is cleared by its save");
        // The write fails on disk.
        rig.writer.run(usize::MAX);
        assert_eq!(walk(&rig), vec![(b.folder(), RowSaved::Written, DoorNotices::new())], "a save that failed on disk is written again, with no edit made");
        rig.writer.run(0);
        assert_eq!(walk(&rig), vec![]);
        let stars = |dir: &Path| file(dir).expect("the review file").photos.get("p1").map(|sel| sel.rating);
        assert_eq!((stars(&dir_b), stars(&dir_c), stars(&dir_d), d.writable()), (Some(5), Some(2), Some(1), false));
        // The sessions end: a last save each, and no row beside is left.
        let folders = [b.folder(), d.folder()];
        rig.star(&b, &dir_b, "p1", 3);
        assert_eq!(b.end(&rig.list, &rig.store, false, |dir, bytes| rig.writer.enqueue(dir, bytes)).0, RowSaved::Written);
        assert_eq!(d.end(&rig.list, &rig.store, false, |dir, bytes| rig.writer.enqueue(dir, bytes)).0, RowSaved::NothingLoaded, "a folder that was never edited is never saved");
        rig.writer.run(0);
        assert!(folders.iter().all(|folder| rig.table.row_of(*folder).is_none()) && rig.table.row_of(c.folder()).is_some());
        assert_eq!((stars(&dir_b), stars(&dir_d)), (Some(3), Some(1)));
        for dir in [dir_b, dir_c, dir_d] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A folder has one row. When the photo view opens a folder whose session was not ended
    /// first, the landing's row takes the folder, and the session is over: it loads nothing and
    /// writes nothing, whatever it holds, and the walk does not stop at it. The folder is the
    /// open folder's callers' to save.
    ///
    /// FALSIFIER (run): drop the `has_the_folders_row` test from `FolderSession::save`: the
    /// session's state goes to the writer, into the file of the folder that is open now.
    #[test]
    fn a_session_whose_folder_has_been_opened_is_over() {
        let [(dir, spelling), (dir_fresh, spelling_fresh)] = [folder("opened"), folder("opened-unedited")];
        for dir in [&dir, &dir_fresh] {
            put(dir, SELECTION_FILE, r#"{"photos":{"p1":{"rating":1}}}"#);
        }
        let mut rig = Rig::new(OPEN);
        let session = FolderSession::begin(&rig.table, &spelling, review_peek(&dir)).expect("a folder beside the open one");
        let fresh = FolderSession::begin(&rig.table, &spelling_fresh, review_peek(&dir_fresh)).expect("a folder beside the open one");
        rig.land(&[(&dir, "p1"), (&dir_fresh, "p1")]);
        rig.star(&session, &dir, "p1", 4);
        // The photo view opens each folder in turn: a row of its own, as every open makes.
        let opened = rig.table.land_open(&spelling_fresh, false);
        assert!(rig.table.row_of(fresh.folder()).is_some_and(|row| Rc::ptr_eq(&row, &opened)), "premise: the landing's row is the folder's row now");
        rig.table.land_open(&spelling, false);
        let counts = (support::review_ladder_runs(), session_counts(), rig.writer.queued.get());
        assert_eq!(rig.save(&session), (RowSaved::NothingLoaded, DoorNotices::new()), "its edit is not its to write any more");
        assert_eq!((fresh.before_edit(&rig.list, &rig.store), fresh.writable()), (DoorNotices::new(), false), "and a session that had not loaded loads nothing");
        assert!(save_touched([&session, &fresh], &rig.list, &rig.store, false, |dir, bytes| rig.writer.enqueue(dir, bytes)).is_empty(), "the walk stops at neither");
        assert_eq!((support::review_ladder_runs(), session_counts(), rig.writer.queued.get()), counts, "nothing read, nothing handed to the writer");
        assert_eq!(file(&dir).expect("the review file").photos, entries([("p1", sel(1, false, false))]), "the file is what it was");
        for dir in [dir, dir_fresh] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// THE PROOF: two folders that hold the same two file names, as two rows in one list, keep
    /// their own edits, their own Undo and their own saves.
    ///
    /// A is the open folder; B and C are beside it, each with a session that starts from the
    /// real reader's peek. The list lands through the table's landing of a list of several
    /// folders and the store's install. Through the shared command bodies: A's first photo is
    /// flagged; B's first is rejected, then starred. The list is regrouped by a landing whose new
    /// order interleaves the two folders, through the same production landing and install, the
    /// values carried by each photo's name in its folder and the Undo stack pruned by the
    /// landing's verdict; nothing is read from disk. Undo, once, through the shared Undo body:
    /// B's star comes off, and nothing else changes. Every row is flushed through the shared
    /// save with the leaving reason (the open folder's as its callers do, the others through
    /// their sessions) into the real writer loop. A's file holds exactly A's flag; B's exactly
    /// B's reject and no rating; neither holds the other's entry; C, with no marks, gets no
    /// file; and peeking both returns those snapshots.
    ///
    /// The unit makes no Undo record of its own, applies no inverse patch of its own and
    /// permutes no array of its own. It proves the routing of identity, edits, Undo and saves.
    /// It is not evidence for Delete, Recover or Export across folders, for a drawn list of
    /// several folders or for two windows: none of those is built or tested here.
    ///
    /// FALSIFIER (run): let `support::carry_review_by_key` carry by the bare name (one
    /// `selection_map` of the old list onto one `apply_selection` of the new): after the regroup
    /// B's reject and star stand on A's photo of the same name too. Or let `RowView::entries`
    /// take every photo of the list (`selection_map` in place of `selection_map_of`): A's file
    /// holds B's reject.
    #[test]
    fn two_folders_with_the_same_file_names_keep_their_own_edits_undo_and_saves() {
        let [(dir_a, spelling_a), (dir_b, spelling_b), (dir_c, spelling_c)] = [folder("proof-a"), folder("proof-b"), folder("proof-c")];
        let mut rig = Rig::new(&spelling_a);
        let row_a = rig.table.row();
        let session_b = FolderSession::begin(&rig.table, &spelling_b, review_peek(&dir_b)).expect("B is beside the open folder");
        let session_c = FolderSession::begin(&rig.table, &spelling_c, review_peek(&dir_c)).expect("C is beside the open folder");
        assert!(FolderSession::begin(&rig.table, &spelling_a, review_peek(&dir_a)).is_none(), "the open folder is not a session's");
        rig.land(&[(&dir_a, "one"), (&dir_a, "two"), (&dir_b, "one"), (&dir_b, "two"), (&dir_c, "solo")]);
        let ids: Vec<ShotId> = (0..5).map(|place| rig.store.id_at(place).expect("an id for every photo")).collect();

        // The edits, through the shared command bodies.
        rig.commands.set_mark(rig.id(&dir_a, "one"), &|_| MARK_FLAG).expect("A's first photo");
        assert_eq!(rig.mark(&session_b, &dir_b, "one", MARK_REJECT), DoorNotices::new());
        assert_eq!(rig.star(&session_b, &dir_b, "one", 4), DoorNotices::new());
        assert_eq!((rig.store.ratings().to_vec(), rig.store.marks().to_vec()), (vec![0, 0, 4, 0, 0], vec![MARK_FLAG, 0, MARK_REJECT, 0, 0]));
        assert_eq!(rig.history.borrow().undo.len(), 3, "three edits, three steps, each made by its command");

        // The regroup: a landing with a new order that interleaves the two folders.
        let reads = (support::review_ladder_runs(), session_counts());
        let verdict = rig.land(&[(&dir_b, "two"), (&dir_a, "one"), (&dir_c, "solo"), (&dir_b, "one"), (&dir_a, "two")]);
        crate::photo_open::prune_history(&mut rig.history.borrow_mut(), &verdict);
        assert_eq!((support::review_ladder_runs(), session_counts()), reads, "nothing is read from disk");
        assert_eq!((rig.store.ratings().to_vec(), rig.store.marks().to_vec()), (vec![0, 0, 0, 4, 0], vec![0, MARK_FLAG, 0, MARK_REJECT, 0]), "each photo's values followed it");
        assert_eq!((0..5).map(|place| rig.store.id_at(place).expect("an id")).collect::<Vec<_>>(), [ids[3], ids[0], ids[4], ids[2], ids[1]], "and each photo kept its id");

        // Undo, once, through the shared Undo body.
        let rot = RotState::in_table(false, rig.table.clone());
        let stepped = rig.commands.undo(&rot, &|_| {}, 0).expect("the star's step").1;
        assert_eq!(stepped, Stepped::Cull { position: 3, now: Review { rating: 0, mark: MARK_REJECT } }, "B's first photo, where it stands now");
        assert_eq!((rig.store.ratings().to_vec(), rig.store.marks().to_vec()), (vec![0; 5], vec![0, MARK_FLAG, 0, MARK_REJECT, 0]), "B's star came off, and nothing else changed");

        // Every row is flushed, through the shared save with the leaving reason.
        let index = rig.store.index();
        let saved_a = support::save_row(
            SaveReason::Leaving,
            &RowView { row: &row_a, shots: &rig.list, folders: index.folders(), ratings: &rig.store.ratings(), marks: &rig.store.marks(), xmp_sync: false },
            |dir, bytes| rig.writer.enqueue(dir, bytes),
        );
        assert_eq!((saved_a, rig.save(&session_b), rig.save(&session_c)), (RowSaved::Written, (RowSaved::Written, DoorNotices::new()), (RowSaved::NothingLoaded, DoorNotices::new())));
        rig.writer.run(0);

        let (flag, reject) = (entries([("one", sel(0, true, false))]), entries([("one", sel(0, false, true))]));
        assert_eq!(file(&dir_a).map(|saved| saved.photos), Some(flag.clone()), "A's file: exactly A's flag");
        assert_eq!(file(&dir_b).map(|saved| saved.photos), Some(reject.clone()), "B's file: exactly B's reject, and no rating");
        assert!(!support::review_data_exists(&dir_c), "a folder with no marks gets no file");
        // Peeking both returns those snapshots.
        for (dir, photos) in [(&dir_a, flag), (&dir_b, reject)] {
            let ReviewPeek::Known { snapshot, source, stamp } = review_peek(dir) else { panic!("the folder's file reads") };
            assert_eq!((snapshot, source, stamp.is_some()), (ReviewSnapshot { photos, rotations: BTreeMap::new(), attrs: FolderAttrs::default() }, ReviewSource::New, true));
        }
        assert_eq!(review_peek(&dir_c), ReviewPeek::Absent);
        for dir in [dir_a, dir_b, dir_c] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

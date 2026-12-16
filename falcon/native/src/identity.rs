//! Who a photo is, and whose review data it belongs to.
//!
//! Until now a photo was "number 37 in the one open folder": every store was keyed by its position
//! in the list, and stars, marks and turns by the bare file name, which is unique only inside one
//! folder. A list that holds several folders, or shows them in an order that changes, needs both
//! said outright:
//!
//! - [`FolderIx`]: a folder, interned by the exact spelling it was opened under ([`Folders`]).
//! - [`ShotId`]: a photo, wherever it stands in the list. A handle, never a number to compute with.
//! - [`ReviewKey`]: the key of anything saved or carried by name: the name AND its folder.
//! - [`Landed`]: what a landing found of a photo that was already on screen. The id says "this is
//!   that file"; whether work prepared for it is still good is this separate answer.
//!
//! The stores move to these keys one at a time, so part of this is not called yet.
use crate::support::FolderId;
use falcon_decode::Shot;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// A folder of this session, by the exact spelling it was opened under.
///
/// The index is the position in [`Folders`], so it means nothing outside the registry that made it
/// and is never saved. Ordered only so a map keyed by [`ReviewKey`] has a stable order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct FolderIx(u32);

/// The folders seen this session, interned by spelling.
///
/// **By spelling, exactly.** Every same-folder question the app asks today is string equality on
/// the spelling a scan landed with (`support::LastScannedDir`, the review-save records, the offers'
/// folder tags). So two spellings of one physical folder are two folders here, as they are there.
/// The physical identity (`support::folder_identity`) is kept beside the spelling as evidence
/// only: nothing compares by it.
///
/// It only grows: one string per folder visited. An index handed out stays valid for the session,
/// which is what lets a key that names a folder ([`ReviewKey`]) outlive that folder's visit.
#[derive(Debug, Default)]
pub(crate) struct Folders {
    by_spelling: HashMap<Arc<str>, FolderIx>,
    entries: Vec<FolderEntry>,
}

#[derive(Debug)]
struct FolderEntry {
    spelling: Arc<str>,
    physical: Option<FolderId>,
}

impl Folders {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The index of `spelling`, made on first sight. The same string always gives the same index.
    pub(crate) fn intern(&mut self, spelling: &str) -> FolderIx {
        if let Some(&ix) = self.by_spelling.get(spelling) {
            return ix;
        }
        let ix = FolderIx(u32::try_from(self.entries.len()).expect("fewer than 2^32 folders in a session"));
        let spelling: Arc<str> = Arc::from(spelling);
        self.entries.push(FolderEntry { spelling: spelling.clone(), physical: None });
        self.by_spelling.insert(spelling, ix);
        ix
    }

    /// The index of a spelling already seen. Never interns: a question is not a visit.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn find(&self, spelling: &str) -> Option<FolderIx> {
        self.by_spelling.get(spelling).copied()
    }

    /// The spelling `ix` was interned under.
    pub(crate) fn spelling(&self, ix: FolderIx) -> &Arc<str> {
        &self.entries[ix.0 as usize].spelling
    }

    /// Record the physical identity a scan read for this spelling. `None` (the scan read none)
    /// keeps what an earlier scan found: the note is evidence, and a rescan that didn't look says
    /// nothing against it.
    pub(crate) fn note_physical(&mut self, ix: FolderIx, physical: Option<FolderId>) {
        if physical.is_some() {
            self.entries[ix.0 as usize].physical = physical;
        }
    }

    /// The physical identity last read for this spelling, if any. Evidence only (see the type).
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn physical(&self, ix: FolderIx) -> Option<FolderId> {
        self.entries[ix.0 as usize].physical
    }

    /// How many folders this session has seen.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

thread_local! {
    /// The session's folders. One registry for the interface thread, so any code that holds a
    /// folder's spelling (a delete's record, a landing) names the same folder by the same index.
    static SESSION_FOLDERS: Arc<Mutex<Folders>> = Arc::new(Mutex::new(Folders::new()));
}

#[cfg(test)]
pub(crate) fn measure_folders(m: &mut crate::roll_measure::Memory) {
    SESSION_FOLDERS.with(|f| {
        let f = f.lock().unwrap(); m.vec("model.registry", &f.entries); m.map("model.registry", &f.by_spelling);
        for e in &f.entries { if m.once(&e.spelling) { m.add("model.registry", e.spelling.len()); } }
        m.count("registry_folders", f.entries.len());
    });
}

impl FolderIx {
    /// A reveal discovers descendant spellings on its worker. Give it the opening session's
    /// registry so marks and photo identities use the same owner on both threads.
    pub(crate) fn registry() -> Arc<Mutex<Folders>> { SESSION_FOLDERS.with(Arc::clone) }

    /// The session's index of the folder opened under `spelling`, made on first sight.
    pub(crate) fn of(spelling: &str) -> FolderIx {
        SESSION_FOLDERS.with(|folders| folders.lock().unwrap().intern(spelling))
    }

    /// Record the physical identity a scan read for this folder: evidence only (see [`Folders`]).
    pub(crate) fn note_physical(self, physical: Option<FolderId>) {
        SESSION_FOLDERS.with(|folders| folders.lock().unwrap().note_physical(self, physical));
    }

    /// The folder's own name ([`folder_own_name`] of the spelling it was opened under): the photo view's Review panel
    /// writes it after a tile's number over a list of several folders (the owner's 3B).
    pub(crate) fn own_name(self) -> String {
        SESSION_FOLDERS.with(|folders| folder_own_name(std::path::Path::new(&**folders.lock().unwrap().spelling(self))).into_owned())
    }
}

/// Which folder each photo of a list is in. Today every list is one folder's; a list of several
/// folders says it photo by photo. Everything that carries a photo by its NAME (a selection, a
/// pinned panel, an Undo step waiting for its photo, a resume position) asks this, so a name is
/// never matched outside its own folder.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ListFolders<'a> {
    One(FolderIx),
    Each(&'a [FolderIx]),
}

impl ListFolders<'_> {
    /// The folder of the photo at `position`.
    pub(crate) fn at(&self, position: usize) -> Option<FolderIx> {
        match self {
            ListFolders::One(folder) => Some(*folder),
            ListFolders::Each(folders) => folders.get(position).copied(),
        }
    }

    /// Whether the list holds photos of more than one folder (a list that says each photo's folder but whose photos are
    /// all one folder's is ONE folder). One walk; the photo view's Review panel asks it once per list (the owner's 3B).
    pub(crate) fn several(&self) -> bool {
        match self {
            ListFolders::One(_) => false,
            ListFolders::Each(folders) => folders.split_first().is_some_and(|(first, rest)| rest.iter().any(|f| f != first)),
        }
    }
}

/// A folder's own name as the Review panel's caption writes it (the owner's LB3 and 3B): the path's last part (the
/// path itself where it has none, as a drive's root).
pub(crate) fn folder_own_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()
}

/// One counter for the whole session, shared by every list. It never rewinds, so a number is never
/// handed out twice: an id that has outlived its folder's visit can only fail to resolve, it can
/// never name another photo.
static NEXT_SHOT_ID: AtomicU32 = AtomicU32::new(0);

/// A photo, wherever it stands.
///
/// **A handle, not a number.** There is deliberately no way to read the integer, no conversion from
/// one, and no ordering: nothing may sort, rank or measure distance by an id. The order of photos is
/// the list's, and "how far from the photo on screen" is asked of positions, after resolving the id
/// in the list that is live now.
///
/// **It says which file, not what state the file is in.** A photo keeps its id while its folder's
/// visit lasts, also when its cloud flag flips, its kind is corrected or its bytes are replaced.
/// Whether anything prepared for it survived a landing is [`Landed`]'s answer, never "the id is
/// still there".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShotId(u32);

impl ShotId {
    /// The next id of the session. The only way to make one.
    pub(crate) fn fresh() -> ShotId {
        let taken = NEXT_SHOT_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |next| next.checked_add(1))
            .expect("fewer than 2^32 photos listed in a session");
        ShotId(taken)
    }

    /// `count` ids in a row, in one step of the counter: the number of the first. For a whole list
    /// at once ([`ShotIndex::first`]), where the ids need no table to be found again.
    fn fresh_run(count: u32) -> u32 {
        NEXT_SHOT_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |next| next.checked_add(count))
            .expect("fewer than 2^32 photos listed in a session")
    }
}

/// The key of everything kept by a photo's name: its stars and marks, its manual turn, a carried
/// selection, a resume position, an Undo step waiting for its photo to come back.
///
/// A name is unique only inside one folder (`falcon_decode` suffixes ` (2)` per listing), and the
/// review file on disk is keyed by the bare name. So the bare name is spoken only by code that is
/// already inside one folder's row; everywhere else the folder travels with it, and two folders
/// that both hold `IMG_0001` can never reach each other's entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ReviewKey {
    pub(crate) folder: FolderIx,
    pub(crate) name: Arc<str>,
}

impl ReviewKey {
    pub(crate) fn new(folder: FolderIx, name: &str) -> Self {
        Self { folder, name: Arc::from(name) }
    }
}

/// What a landing found of a photo that was in the list just before it and is in the new list too.
///
/// The app has always asked "is this the same photo?" with `photo_open::same_photo`: the name, both
/// paths, the kind, the pair's shape and the cloud flag. An id is looser on purpose (see
/// [`ShotId`]), so every rule that used to read "the identity survived" reads this verdict instead,
/// beside its own conditions (the file stamps, the files a promotion saw change, the landings that
/// carry nothing at all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landed {
    /// `same_photo` holds: the photo the app has always called the same.
    Same,
    /// The same file by its id, but `same_photo` fails: its kind, its pair's shape or its cloud flag
    /// differs. Work prepared for it is not carried, exactly as when its identity was lost.
    Changed,
}

/// The file a photo is known by: the finished file, else the RAW. The path `photo_open::identity_map`
/// has always matched by; a pair that loses its finished file is known by another path from then on.
pub(crate) fn primary_path(shot: &Shot) -> Option<&PathBuf> {
    shot.jpg.as_ref().or(shot.raw.as_ref())
}

/// The ids of one list: each position's id, and the way back from an id to its position.
///
/// Built once for a list and never changed: a landing builds the next list's own. One id sits at
/// one position, so `position_of(id_at(p)) == p` for every position of the list.
///
/// Two shapes, because the commonest list costs nothing to index. A folder's first list takes one
/// run of fresh ids ([`ShotIndex::first`]): no table, the way back is a subtraction. A later list
/// ([`ShotIndex::next`]) keeps the ids its files had, so it holds them, with a table for the way
/// back that is a plain array over the ids' range (a folder's ids come from a few runs of one
/// counter, so the range is about the number of files it has shown).
///
/// **Each photo's FOLDER is here too** ([`ShotIndex::folder_at`]): the folder whose row the photo
/// belongs to, which is how a photo names its row. It rides with the ids because the ids are what
/// every holder of "the list" already has, installed in one stretch (the list behind its lock,
/// the review store, the interface thread's stores). A list of one folder says it once for the
/// whole list and costs nothing per photo; a list of several folders holds one `FolderIx` (four
/// bytes) per photo.
#[derive(Debug)]
pub(crate) struct ShotIndex(Ids, Owners);

/// Whose each photo of a list is.
#[derive(Debug)]
enum Owners {
    /// No folder: the empty list before any folder is open, and a unit's list that lands in no row.
    Unowned,
    /// Every photo is this folder's: every list the app lands today.
    One(FolderIx),
    /// A list of several folders: each position's folder.
    Each(Vec<FolderIx>),
}

#[derive(Debug)]
enum Ids {
    /// `len` ids in a row, starting at `first`: position `p` has id `first + p`.
    Run { first: u32, len: u32 },
    /// Each position's id, and each id's position: `back[id - base]`, [`NO_PLACE`] where the id is
    /// not in the list. `sparse` takes over when the ids are spread too thin for an array.
    Listed { ids: Vec<ShotId>, base: u32, back: Vec<u32>, sparse: HashMap<ShotId, u32> },
}

const NO_PLACE: u32 = u32::MAX;

impl Default for ShotIndex {
    /// The ids of a list with no photos.
    fn default() -> Self {
        ShotIndex(Ids::Run { first: 0, len: 0 }, Owners::Unowned)
    }
}

impl ShotIndex {
    /// The ids of the first list of a folder's row: `shots` fresh ids in one step of the counter.
    /// No path is hashed or copied, so a folder that is opened and only looked at pays nothing.
    pub(crate) fn first(shots: usize) -> ShotIndex {
        let len = u32::try_from(shots).expect("fewer than 2^32 photos in a list");
        ShotIndex(Ids::Run { first: ShotId::fresh_run(len), len }, Owners::Unowned)
    }

    /// The ids of a later list of the same row. A file keeps the id it has: the key is the photo's
    /// [`primary_path`] and nothing else, so neither a re-sort, a changed stamp, a corrected kind
    /// nor a flipped cloud flag gives a file another id. `before` is the row's list that is live
    /// until this one lands, with its ids; `gone` is the row's memory of files that LEFT its lists
    /// (path to id), so a file that comes back within the visit is the file it was.
    ///
    /// Most landings change little, and say so by position: a delete takes photos out, a reread
    /// finds the same list, the photo-first open grows its one photo into the folder. So the lists
    /// are first compared where they stand (equal bytes of the path, which is the cheap half of
    /// path equality): the common head and tail keep their ids outright, and so does a stretch
    /// that stayed whole between arrivals or between departures. Only what is left is matched by
    /// hashing its paths, as `photo_open::identity_map` matches them. No path is copied except
    /// for a file that leaves, into `gone`.
    ///
    /// A photo with no file to be known by gets a fresh id each time. A file named twice in one
    /// list (no listing does that) is outside the rule: the debug checks skip such lists.
    pub(crate) fn next(gone: &mut HashMap<PathBuf, ShotId>, before: (&[Shot], &ShotIndex), new: &[Shot]) -> ShotIndex {
        let (old, old_ids) = before;
        debug_assert_eq!(old.len(), old_ids.len(), "the list before comes with its own ids");
        let same_file = |a: &Shot, b: &Shot| matches!((primary_path(a), primary_path(b)), (Some(x), Some(y)) if x.as_os_str() == y.as_os_str());
        let shorter = old.len().min(new.len());
        let head = (0..shorter).take_while(|&i| same_file(&old[i], &new[i])).count();
        let tail = (0..shorter - head).take_while(|&i| same_file(&old[old.len() - 1 - i], &new[new.len() - 1 - i])).count();
        let (left, came) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
        let left_id = |i: usize| old_ids.id_at(head + i).expect("an id for every position of the list before");
        let leave = |gone: &mut HashMap<PathBuf, ShotId>, i: usize| {
            if let Some(path) = primary_path(&left[i]) {
                gone.insert(path.clone(), left_id(i));
            }
        };
        // Where the shorter stretch sits whole inside the longer one, if it does.
        let whole_inside = |short: &[Shot], long: &[Shot]| -> Option<usize> {
            let Some(first) = short.first() else { return Some(0) };
            let at = long.iter().position(|s| same_file(first, s))?;
            (at + short.len() <= long.len() && short.iter().zip(&long[at..]).all(|(a, b)| same_file(a, b))).then_some(at)
        };
        let mut middle: Vec<ShotId> = Vec::with_capacity(came.len());
        if came.is_empty() {
            // Photos left, none arrived.
            (0..left.len()).for_each(|i| leave(gone, i));
        } else if let Some(at) = whole_inside(came, left).filter(|_| came.len() < left.len()) {
            // Photos left on both sides of a stretch that stayed.
            (0..left.len()).filter(|i| !(at..at + came.len()).contains(i)).for_each(|i| leave(gone, i));
            middle.extend((at..at + came.len()).map(left_id));
        } else if let Some(at) = whole_inside(left, came).filter(|_| gone.is_empty()) {
            // Photos arrived around a stretch that stayed, and no file of this visit is away.
            let arrived = came.len() - left.len();
            let fresh = ShotId::fresh_run(arrived as u32);
            middle.extend((0..at as u32).map(|i| ShotId(fresh + i)));
            middle.extend((0..left.len()).map(left_id));
            middle.extend((at as u32..arrived as u32).map(|i| ShotId(fresh + i)));
        } else {
            // Anything else (a re-sort, a replaced file): by the paths. From the end, so a path
            // named twice resolves to its last place, as `identity_map`'s own map does.
            let mut staying: HashMap<&std::path::Path, ShotId> = HashMap::with_capacity(left.len());
            for (i, shot) in left.iter().enumerate() {
                if let Some(path) = primary_path(shot) {
                    staying.insert(path.as_path(), left_id(i));
                }
            }
            for shot in came.iter().rev() {
                let known = primary_path(shot).and_then(|path| staying.remove(path.as_path()).or_else(|| gone.remove(path)));
                middle.push(known.unwrap_or_else(ShotId::fresh));
            }
            middle.reverse();
            for (path, id) in staying {
                gone.insert(path.to_path_buf(), id);
            }
        }
        let ids: Vec<ShotId> = (0..head).map(|i| old_ids.id_at(i).expect("an id for every position"))
            .chain(middle)
            .chain((old.len() - tail..old.len()).map(|i| old_ids.id_at(i).expect("an id for every position")))
            .collect();
        ShotIndex::listed(ids)
    }

    /// The index of a list from each position's id, as a landing worked them out. No folder yet:
    /// the lander says whose the photos are ([`ShotIndex::owned_by`], [`ShotIndex::owned_each`]).
    pub(crate) fn listed(ids: Vec<ShotId>) -> ShotIndex {
        let (Some(low), Some(high)) = (ids.iter().map(|id| id.0).min(), ids.iter().map(|id| id.0).max()) else {
            return ShotIndex::default();
        };
        let range = (high - low) as usize + 1;
        if range <= ids.len() * 4 + 1024 {
            let mut back = vec![NO_PLACE; range];
            for (position, id) in ids.iter().enumerate() {
                back[(id.0 - low) as usize] = position as u32;
            }
            ShotIndex(Ids::Listed { ids, base: low, back, sparse: HashMap::new() }, Owners::Unowned)
        } else {
            let sparse = ids.iter().enumerate().map(|(position, &id)| (id, position as u32)).collect();
            ShotIndex(Ids::Listed { ids, base: low, back: Vec::new(), sparse }, Owners::Unowned)
        }
    }

    /// The id of the photo at `position`.
    pub(crate) fn id_at(&self, position: usize) -> Option<ShotId> {
        match &self.0 {
            Ids::Run { first, len } => (position < *len as usize).then(|| ShotId(first + position as u32)),
            Ids::Listed { ids, .. } => ids.get(position).copied(),
        }
    }

    /// Where the photo with this id stands in this list, `None` if it is not in it.
    pub(crate) fn position_of(&self, id: ShotId) -> Option<usize> {
        match &self.0 {
            Ids::Run { first, len } => id.0.checked_sub(*first).filter(|at| at < len).map(|at| at as usize),
            Ids::Listed { back, sparse, .. } if back.is_empty() => sparse.get(&id).map(|&at| at as usize),
            Ids::Listed { base, back, .. } => {
                let at = *back.get(id.0.checked_sub(*base)? as usize)?;
                (at != NO_PLACE).then_some(at as usize)
            }
        }
    }

    /// Every position's id, in the list's order.
    pub(crate) fn ids(&self) -> impl Iterator<Item = ShotId> + '_ {
        (0..self.len()).map(|position| self.id_at(position).expect("an id for every position"))
    }

    pub(crate) fn len(&self) -> usize {
        match &self.0 {
            Ids::Run { len, .. } => *len as usize,
            Ids::Listed { ids, .. } => ids.len(),
        }
    }

    /// These ids, for a list whose every photo is `folder`'s: what a folder's row lands
    /// (`folder_table::FolderRow::land_list`).
    pub(crate) fn owned_by(mut self, folder: FolderIx) -> ShotIndex {
        self.1 = Owners::One(folder);
        self
    }

    /// These ids, for a list of several folders: `folders[p]` is the folder of the photo at `p`
    /// (`folder_table::FolderTable::land_list`).
    pub(crate) fn owned_each(mut self, folders: Vec<FolderIx>) -> ShotIndex {
        debug_assert_eq!(folders.len(), self.len(), "a folder for every photo of the list");
        self.1 = Owners::Each(folders);
        self
    }

    /// The folder of the photo at `position`: the folder whose row that photo belongs to. `None`
    /// past the end of the list, and for a list that is no folder's.
    pub(crate) fn folder_at(&self, position: usize) -> Option<FolderIx> {
        match &self.1 {
            Owners::Unowned => None,
            Owners::One(folder) => (position < self.len()).then_some(*folder),
            Owners::Each(folders) => folders.get(position).copied(),
        }
    }

    /// Whose each photo of the list is, for the code that walks the list by name
    /// ([`ListFolders`]). A list that is no folder's has no photo of any folder.
    pub(crate) fn folders(&self) -> ListFolders<'_> {
        match &self.1 {
            Owners::Unowned => ListFolders::Each(&[]),
            Owners::One(folder) => ListFolders::One(*folder),
            Owners::Each(folders) => ListFolders::Each(folders),
        }
    }

    /// The ids of the first `places` places, as a list of its own (the same photos' folders).
    #[cfg(test)]
    fn prefix(&self, places: usize) -> ShotIndex {
        assert!(places <= self.len(), "the list has {} places, not {places}", self.len());
        let ids = match &self.0 {
            Ids::Run { first, .. } => ShotIndex(Ids::Run { first: *first, len: places as u32 }, Owners::Unowned),
            Ids::Listed { ids, .. } => ShotIndex::listed(ids[..places].to_vec()),
        };
        match &self.1 {
            Owners::Unowned => ids,
            Owners::One(folder) => ids.owned_by(*folder),
            Owners::Each(folders) => ids.owned_each(folders[..places].to_vec()),
        }
    }
}

// What one landing made of each photo of the list that was live just before it.
///
/// Asked of the two lists as the app compares them (both corrected from what readers learned of the
/// bytes), never of a folder's id map: a file the map remembers from earlier in the visit, which was
/// not in the list just before, has no entry here. That is "no predecessor", not `Same`.
#[derive(Debug)]
pub(crate) struct LandingVerdict {
    /// By position in the list before: where that photo stands now and how it landed, `None` if it
    /// is not in the new list.
    was: Vec<Option<(u32, Landed)>>,
    /// The ids of the list that landed, so the verdict can be asked by a photo's id.
    now: Arc<ShotIndex>,
    /// [`LandingVerdict::same`], worked out when it is first asked for.
    same: std::cell::OnceCell<Vec<Option<usize>>>,
    /// By position in the list that landed: is the photo here one that landed [`Landed::Same`].
    same_now: std::cell::OnceCell<Vec<bool>>,
}

/// Two verdicts are equal when they say the same of every photo of the list before.
impl PartialEq for LandingVerdict {
    fn eq(&self, other: &Self) -> bool {
        self.was == other.was
    }
}

impl LandingVerdict {
    fn new(was: Vec<Option<(u32, Landed)>>, now: Arc<ShotIndex>) -> LandingVerdict {
        LandingVerdict { was, now, same: std::cell::OnceCell::new(), same_now: std::cell::OnceCell::new() }
    }

    /// The verdict of a landing from `before` to `new`, each with its own ids.
    pub(crate) fn of(before: (&[Shot], &ShotIndex), new: (&[Shot], &Arc<ShotIndex>)) -> LandingVerdict {
        let ((old, old_ids), (new, new_ids)) = (before, new);
        debug_assert!(old.len() == old_ids.len() && new.len() == new_ids.len(), "each list comes with its own ids");
        let was = old.iter().zip(old_ids.ids()).map(|(shot, id)| {
            let now = new_ids.position_of(id)?;
            let landed = if crate::photo_open::same_photo(shot, new.get(now)?) { Landed::Same } else { Landed::Changed };
            Some((now as u32, landed))
        }).collect();
        LandingVerdict::new(was, new_ids.clone())
    }

    /// The verdict of a landing that can share no photo with the list before it: the first list of
    /// a folder's row. Ids are never shared between rows, so there is nothing to look up.
    pub(crate) fn nothing_from(before: usize) -> LandingVerdict {
        LandingVerdict::new(vec![None; before], Arc::new(ShotIndex::default()))
    }

    /// Where the photo that stood at `position` before the landing stands now, and how it landed.
    pub(crate) fn of_position(&self, position: usize) -> Option<(usize, Landed)> {
        self.was.get(position).copied().flatten().map(|(now, landed)| (now as usize, landed))
    }


    /// `photo_open::identity_map`'s own answer, from the verdict: where each photo of the list
    /// before stands now, for the photos that landed [`Landed::Same`] and no others. Worked out
    /// once per landing, whoever asks.
    pub(crate) fn same(&self) -> &[Option<usize>] {
        self.same.get_or_init(|| {
            self.was.iter().map(|was| was.and_then(|(now, landed)| (landed == Landed::Same).then_some(now as usize))).collect()
        })
    }

    /// Did the photo with this id land [`Landed::Same`]: it was in the list before, it is in the
    /// list now, and it is the photo the app has always called the same. What is kept BY ID across
    /// a landing (such as an Undo step) asks this, never "is the id still in the list": an
    /// id outlives a change of its photo's kind, pair or cloud flag, and what was made for the
    /// photo as it was does not.
    pub(crate) fn landed_same(&self, id: ShotId) -> bool {
        let same_now = self.same_now.get_or_init(|| {
            let mut same_now = vec![false; self.now.len()];
            for (now, _) in self.was.iter().flatten().filter(|(_, landed)| *landed == Landed::Same) {
                if let Some(slot) = same_now.get_mut(*now as usize) {
                    *slot = true;
                }
            }
            same_now
        });
        self.now.position_of(id).is_some_and(|now| same_now.get(now).copied().unwrap_or(false))
    }

    /// The ids of the list that landed.
    pub(crate) fn now(&self) -> &Arc<ShotIndex> {
        &self.now
    }
}

/// A unit's list of `shots` photos goes on screen: fresh ids, as a folder's first list gets them,
/// which are from now on the ids the thread's stores read by place ([`live_id`]). For a unit that
/// makes its list before it fills any store. The thread's ids run on past the list's end, as they
/// do before any list ([`no_list_yet`]): a unit may fill a store at any place it names.
#[cfg(test)]
pub(crate) fn test_ids(shots: usize) -> Arc<ShotIndex> {
    let width = shots.max(TEST_PLACES);
    let first = ShotId::fresh_run(width as u32);
    land_live(Arc::new(ShotIndex(Ids::Run { first, len: width as u32 }, Owners::Unowned)));
    Arc::new(ShotIndex(Ids::Run { first, len: shots as u32 }, Owners::Unowned))
}

/// The ids of a unit's list of `shots` photos that is on screen already: the first `shots` places
/// of the ids its thread's stores read by. For a unit that filled its stores by place first.
#[cfg(test)]
pub(crate) fn test_live(shots: usize) -> Arc<ShotIndex> {
    Arc::new(live_ids().prefix(shots))
}

/// A unit's landing from `before` (with its ids) to `new`: the new list's ids, as a later list of
/// one folder's row gets them, and the verdict. `ids` is left holding the new list's, and they are
/// the ids of the list on screen from here on, as [`LiveList::install`] leaves them.
///
/// One thing differs from the app, for the units' sake: past the new list's end the thread's ids
/// run on, as wide as they were, over places that hold no photo. A unit written against stores
/// that took any position can so still fill a store at a place past its list, and a unit that
/// starts over with a longer list finds ids for it ([`test_live`]).
#[cfg(test)]
pub(crate) fn test_landing(before: &[Shot], ids: &mut Arc<ShotIndex>, new: &[Shot]) -> LandingVerdict {
    // A list of one folder stays that folder's, as a row's later list does.
    let new_ids = ShotIndex::next(&mut HashMap::new(), (before, ids), new);
    let new_ids = Arc::new(match &ids.1 {
        Owners::One(folder) => new_ids.owned_by(*folder),
        _ => new_ids,
    });
    let verdict = LandingVerdict::of((before, ids), (new, &new_ids));
    *ids = new_ids.clone();
    let width = live_ids().len().max(new.len());
    let past_the_end = ShotId::fresh_run((width - new.len()) as u32);
    let wide: Vec<ShotId> = new_ids.ids().chain((0..(width - new.len()) as u32).map(|i| ShotId(past_the_end + i))).collect();
    land_live(Arc::new(ShotIndex::listed(wide)));
    verdict
}

/// Whether each file is named once in `shots`: what every listing gives. Hand-built lists that name
/// a file twice are outside the rule the debug checks below hold (see [`ShotIndex::next`]).
#[cfg(any(test, debug_assertions))]
fn names_each_file_once(shots: &[Shot]) -> bool {
    let mut seen = std::collections::HashSet::with_capacity(shots.len());
    shots.iter().filter_map(primary_path).all(|path| seen.insert(path))
}

/// Debug builds, at every landing: the verdict's whole relation is `identity_map`'s. Which photo of
/// the list before is which photo now, and which has none, by the ids the lists really carry.
#[cfg(debug_assertions)]
pub(crate) fn debug_check_landing(verdict: &LandingVerdict, before: &[Shot], new: &[Shot]) {
    if names_each_file_once(before) && names_each_file_once(new) {
        assert_eq!(verdict.same(), crate::photo_open::identity_map(before, new), "the landing's verdict and identity_map disagree");
    }
}

/// Under test, at every call of `photo_open::identity_map`: the id rule gives the same relation.
/// The two lists get ids as two landings in one folder's row would give them (the list before as
/// the row's first, the new one after it), and the verdict's `Same` photos must be exactly `identity`. Every row that asks
/// `identity_map` anything, the carry rows above all, so also proves the ids agree with it.
#[cfg(test)]
pub(crate) fn check_id_rule_agrees(before: &[Shot], new: &[Shot], identity: &[Option<usize>]) {
    if !(names_each_file_once(before) && names_each_file_once(new)) {
        return;
    }
    let before_ids = ShotIndex::first(before.len());
    let new_ids = Arc::new(ShotIndex::next(&mut HashMap::new(), (before, &before_ids), new));
    let verdict = LandingVerdict::of((before, &before_ids), (new, &new_ids));
    assert_eq!(verdict.same(), identity, "ids by primary path plus the verdict must give identity_map's relation");
}

/// The list on screen and its ids: one unit, behind the one lock the workers read it through.
///
/// They change only together ([`LiveList::install`], at a landing), in the same critical section
/// that bumps the folder generation, so a worker that reads the list, its ids and the generation
/// under the lock has three things that belong together. The same statement hands the ids to the
/// interface thread's own stores ([`live_id`]), which read them without the lock.
///
/// It dereferences to the list, and is deliberately NOT `Clone`: `guard.clone()` on the lock's
/// guard therefore still means what it always did, "a snapshot of the list" (the `Arc`), and every
/// reader written that way is untouched. There is no mutable deref either: nothing can replace the
/// list and leave the old ids behind it.
pub(crate) struct LiveList {
    shots: Arc<Vec<Shot>>,
    index: Arc<ShotIndex>,
}

impl LiveList {
    /// The first list (the boot list). Made on the interface thread: its ids are the ones that
    /// thread's stores read by from here on.
    pub(crate) fn new(shots: Arc<Vec<Shot>>, index: Arc<ShotIndex>) -> LiveList {
        debug_assert_eq!(shots.len(), index.len(), "a list lands with its own ids");
        land_live(index.clone());
        LiveList { shots, index }
    }

    /// A landing: the new list and its ids, together, and the same ids for the interface thread's
    /// own stores. Called on the interface thread, under the list's lock.
    pub(crate) fn install(&mut self, shots: Arc<Vec<Shot>>, index: Arc<ShotIndex>) {
        debug_assert_eq!(shots.len(), index.len(), "a list lands with its own ids");
        land_live(index.clone());
        self.shots = shots;
        self.index = index;
    }

    /// The list and its ids, as they belong together.
    pub(crate) fn snapshot(&self) -> (Arc<Vec<Shot>>, Arc<ShotIndex>) {
        (self.shots.clone(), self.index.clone())
    }

    /// The list's ids.
    pub(crate) fn index(&self) -> &Arc<ShotIndex> {
        &self.index
    }

    /// Correct FACTS of photos in place: a kind learned from the bytes, a cloud flag that cleared.
    /// Copy-on-write, as before (a snapshot a worker holds is not touched). The photos, their files
    /// and their order stay what they are, so the ids stay theirs: never replace a photo by
    /// another, change a path or reorder through this. `correct` gets a slice, so the length
    /// cannot change, and a debug build checks afterwards that every position still holds the
    /// photo it held (its name and the file it is known by): a "correction" that moved a file
    /// under another position's id fails every test that reaches it.
    pub(crate) fn amend<R>(&mut self, correct: impl FnOnce(&mut [Shot]) -> R) -> R {
        #[cfg(debug_assertions)]
        let held: Vec<(String, Option<PathBuf>)> = self.shots.iter().map(|s| (s.name.clone(), primary_path(s).cloned())).collect();
        let result = correct(Arc::make_mut(&mut self.shots).as_mut_slice());
        #[cfg(debug_assertions)]
        assert!(
            self.shots.iter().zip(&held).all(|(s, (name, path))| &s.name == name && primary_path(s) == path.as_ref()),
            "a correction in place changed which photo a position holds"
        );
        result
    }

    /// A list for a unit that needs the shared cell but lands nothing. Its ids are the ones the
    /// unit's thread reads its stores by ([`test_live`]), so what a worker keeps under an id of
    /// this list is found at the same place by the unit; the thread's ids are left as wide as they
    /// were, so a unit may still fill a store at a place past this list's end. A list longer than
    /// the thread's ids goes on screen with fresh ones.
    #[cfg(test)]
    pub(crate) fn unlanded(shots: impl Into<Arc<Vec<Shot>>>) -> LiveList {
        let shots = shots.into();
        if shots.len() <= live_ids().len() {
            let index = test_live(shots.len());
            LiveList { shots, index }
        } else {
            let index = Arc::new(ShotIndex::first(shots.len()));
            LiveList::new(shots, index)
        }
    }
}

impl std::ops::Deref for LiveList {
    type Target = Arc<Vec<Shot>>;
    fn deref(&self) -> &Arc<Vec<Shot>> {
        &self.shots
    }
}

thread_local! {
    /// THE PHOTO VIEW'S ORDER, on the interface thread: the ids of the one list the existing
    /// steps draw and rank by place, as that thread's own stores read them ([`live_id`],
    /// [`ByShot`]). Set by the list itself ([`LiveList::new`], [`LiveList::install`]), in the very
    /// statement that replaces the list, so the two cannot disagree.
    ///
    /// It is one order and no more. A worker never reads it (a worker's thread has none; the maps
    /// workers share are plain maps by id, so they cannot be reached by place there). A second
    /// order of the same photos (the Library's roll) does not go through it either: it reads these
    /// stores BY ID (`get_id`, `kept`), which is why they are keyed that way.
    static LIVE_IDS: std::cell::RefCell<Arc<ShotIndex>> = std::cell::RefCell::new(Arc::new(no_list_yet()));
}

/// Before any list has landed there is no photo, so no place has an id.
#[cfg(not(test))]
fn no_list_yet() -> ShotIndex {
    ShotIndex::default()
}

/// A unit fills its stores by place without landing a list: its thread starts with a run of ids
/// wide enough for any place a unit names.
#[cfg(test)]
fn no_list_yet() -> ShotIndex {
    ShotIndex::first(TEST_PLACES)
}

/// How many places a unit's thread has ids for, whatever the length of its list.
#[cfg(test)]
const TEST_PLACES: usize = 1 << 18;

fn land_live(index: Arc<ShotIndex>) {
    LIVE_IDS.with(|live| *live.borrow_mut() = index);
}

/// The id of the photo at `position` of the list on screen. Interface thread only: a worker reads
/// the list, its ids and the generation together, under the list's lock ([`LiveList::index`]).
pub(crate) fn live_id(position: usize) -> Option<ShotId> {
    LIVE_IDS.with(|live| live.borrow().id_at(position))
}

/// Where the photo with this id stands in the list on screen, `None` if it is not in it. Interface
/// thread only. Everything that ranks photos by distance asks this first: an id has no order.
pub(crate) fn live_position(id: ShotId) -> Option<usize> {
    LIVE_IDS.with(|live| live.borrow().position_of(id))
}

/// The ids of the list on screen, to resolve many places or ids in one go. Interface thread only.
pub(crate) fn live_ids() -> Arc<ShotIndex> {
    LIVE_IDS.with(|live| live.borrow().clone())
}

/// A per-photo store of the interface thread: what is kept for a photo, keyed by the photo's id.
///
/// The key is the photo, so nothing here moves when the list changes order, and a landing carries
/// an entry by keeping it ([`ByShot::kept`]), never by re-keying it. The code that draws reads by
/// PLACE (`get(&position)`, as it read the map by position before): the place is resolved to the
/// photo standing there now through the ids of the list on screen ([`live_id`]), which is one array
/// read. So an entry can never be read as another photo's, in whatever order the list is.
///
/// A place past the end of the list is no photo: nothing is found there and nothing can be put
/// there. An entry whose photo has left the list is found by no place; the landing's clears and
/// its carry decide what stays (an id being present never means "unchanged").
#[derive(Debug)]
pub(crate) struct ByShot<V> {
    map: HashMap<ShotId, V>,
}

impl<V> Default for ByShot<V> {
    fn default() -> Self {
        ByShot { map: HashMap::new() }
    }
}

impl<V> ByShot<V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    // ── by place in the list on screen ──────────────────────────────────────────────────────────

    pub(crate) fn get(&self, position: &usize) -> Option<&V> {
        self.map.get(&live_id(*position)?)
    }

    pub(crate) fn get_mut(&mut self, position: &usize) -> Option<&mut V> {
        self.map.get_mut(&live_id(*position)?)
    }

    pub(crate) fn contains_key(&self, position: &usize) -> bool {
        live_id(*position).is_some_and(|id| self.map.contains_key(&id))
    }

    /// Keep `value` for the photo at `position`; what was kept for it before comes back. A place
    /// past the end of the list holds no photo: the value is dropped and `None` comes back.
    pub(crate) fn insert(&mut self, position: usize, value: V) -> Option<V> {
        self.map.insert(live_id(position)?, value)
    }

    pub(crate) fn remove(&mut self, position: &usize) -> Option<V> {
        self.map.remove(&live_id(*position)?)
    }

    /// The places, in the list on screen, of the photos that have an entry. In no order.
    pub(crate) fn keys(&self) -> impl Iterator<Item = usize> + '_ {
        let ids = live_ids();
        self.map.keys().filter_map(move |id| ids.position_of(*id))
    }

    /// Every entry with the place its photo has in the list on screen. In no order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (usize, &V)> + '_ {
        let ids = live_ids();
        self.map.iter().filter_map(move |(id, value)| Some((ids.position_of(*id)?, value)))
    }

    /// Keep the entries `keep` says yes to, asked with each photo's place in the list on screen.
    /// An entry whose photo is not in the list goes.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&usize, &mut V) -> bool) {
        let ids = live_ids();
        self.map.retain(|id, value| ids.position_of(*id).is_some_and(|position| keep(&position, value)));
    }

    // ── by the photo's id ───────────────────────────────────────────────────────────────────────

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn get_id(&self, id: ShotId) -> Option<&V> {
        self.map.get(&id)
    }

    pub(crate) fn insert_id(&mut self, id: ShotId, value: V) -> Option<V> {
        self.map.insert(id, value)
    }

    #[expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it")]
    pub(crate) fn remove_id(&mut self, id: ShotId) -> Option<V> {
        self.map.remove(&id)
    }

    /// Every entry with its photo's id. In no order.
    #[expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it")]
    pub(crate) fn iter_ids(&self) -> impl Iterator<Item = (ShotId, &V)> + '_ {
        self.map.iter().map(|(id, value)| (*id, value))
    }

    /// A landing's carry: a copy of the entries of the photos `keep` says yes to, each under its
    /// photo's id. Nothing is re-keyed: the photo keeps its id, so its entry goes back in as it is
    /// ([`ByShot::extend_ids`]) after the landing's clears.
    pub(crate) fn kept(&self, keep: &dyn Fn(ShotId) -> bool) -> Vec<(ShotId, V)>
    where
        V: Clone,
    {
        self.map.iter().filter(|(id, _)| keep(**id)).map(|(id, value)| (*id, value.clone())).collect()
    }

    pub(crate) fn extend_ids(&mut self, entries: impl IntoIterator<Item = (ShotId, V)>) {
        self.map.extend(entries);
    }

    // ── the whole store ─────────────────────────────────────────────────────────────────────────

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> + '_ {
        self.map.values()
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> + '_ {
        self.map.values_mut()
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    /// The whole store's values, the store taken: for a hand-over (`let_go::later_counted`).
    pub(crate) fn into_values(self) -> Vec<V> {
        self.map.into_values().collect()
    }
}

/// `store[&position]`: the entry of the photo at that place, which must be there.
impl<V> std::ops::Index<&usize> for ByShot<V> {
    type Output = V;
    fn index(&self, position: &usize) -> &V {
        self.get(position).expect("an entry for the photo at this place")
    }
}

/// Entries by place, as a unit writes them down: `[(0, a), (2, c)].into_iter().collect()`.
impl<V> FromIterator<(usize, V)> for ByShot<V> {
    fn from_iter<I: IntoIterator<Item = (usize, V)>>(entries: I) -> Self {
        let mut store = ByShot::new();
        for (position, value) in entries {
            store.insert(position, value);
        }
        store
    }
}

/// A per-photo map that WORKERS share (behind its own lock): a plain map by the photo's id, so a
/// worker can only reach it with an id, which it reads with the list under the list's lock
/// ([`LiveList::index`]). The interface thread also reads such a map by PLACE, through the ids of
/// the list on screen, with the `_at` calls below. They are for the interface thread only: a
/// worker's thread has no list on screen.
pub(crate) trait AtPlace<V> {
    fn get_at(&self, position: usize) -> Option<&V>;
    fn contains_at(&self, position: usize) -> bool;
    /// Keep `value` for the photo at `position`. A place past the end of the list holds no photo:
    /// the value is dropped.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    fn insert_at(&mut self, position: usize, value: V) -> Option<V>;
    fn remove_at(&mut self, position: usize) -> Option<V>;
    /// The places, in the list on screen, of the photos that have an entry. In no order.
    fn places(&self) -> Vec<usize>;
}

impl<V> AtPlace<V> for HashMap<ShotId, V> {
    fn get_at(&self, position: usize) -> Option<&V> {
        self.get(&live_id(position)?)
    }
    fn contains_at(&self, position: usize) -> bool {
        live_id(position).is_some_and(|id| self.contains_key(&id))
    }
    fn insert_at(&mut self, position: usize, value: V) -> Option<V> {
        self.insert(live_id(position)?, value)
    }
    fn remove_at(&mut self, position: usize) -> Option<V> {
        self.remove(&live_id(position)?)
    }
    fn places(&self) -> Vec<usize> {
        let ids = live_ids();
        self.keys().filter_map(|id| ids.position_of(*id)).collect()
    }
}

/// Photos in an ORDER OF THEIR OWN (the order they arrived in, for a cache that evicts the oldest),
/// each by its id, for the interface thread. The order is the queue's: it is never the order of
/// the ids, and it does not change when the list does. What is asked of a photo in it (is it on
/// screen, is it this one) is asked with the place the photo has in the list on screen. A photo
/// that is not in the list has no place: it is passed over when the queue is read by place.
#[derive(Debug, Default)]
pub(crate) struct ShotQueue {
    queue: std::collections::VecDeque<ShotId>,
}

impl ShotQueue {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Add the photo at `position` at the back. A place past the end of the list is no photo.
    pub(crate) fn push_back(&mut self, position: usize) {
        if let Some(id) = live_id(position) {
            self.queue.push_back(id);
        }
    }

    /// The place of the photo at the front. A photo at the front that is no longer in the list is
    /// dropped first: nothing can be asked of it, and nothing is kept for it.
    pub(crate) fn front(&mut self) -> Option<usize> {
        while let Some(&id) = self.queue.front() {
            match live_position(id) {
                Some(position) => return Some(position),
                None => self.queue.pop_front(),
            };
        }
        None
    }

    pub(crate) fn pop_front(&mut self) -> Option<usize> {
        let front = self.front();
        self.queue.pop_front();
        front
    }

    /// Remove the oldest matching photo, preserving the arrival order of all others.
    pub(crate) fn remove_first_matching(&mut self, mut matches: impl FnMut(usize) -> bool) -> Option<usize> {
        let ids = live_ids();
        let (at, photo) = self.queue.iter().enumerate().find_map(|(at, id)| {
            let photo = ids.position_of(*id)?;
            matches(photo).then_some((at, photo))
        })?;
        self.queue.remove(at);
        Some(photo)
    }

    /// Move the photo at the front to the back.
    pub(crate) fn rotate_front_to_back(&mut self) {
        if let Some(id) = self.queue.pop_front() {
            self.queue.push_back(id);
        }
    }

    /// The places of the photos in the queue, front first.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn places(&self) -> Vec<usize> {
        let ids = live_ids();
        self.queue.iter().filter_map(|id| ids.position_of(*id)).collect()
    }

    /// How many photos in the queue `test` says yes to, asked with each photo's place in the list on
    /// screen. Walks the queue once and keeps nothing (a cache's eviction loop asks it every pass).
    pub(crate) fn count_places(&self, mut test: impl FnMut(usize) -> bool) -> usize {
        let ids = live_ids();
        self.queue.iter().filter_map(|id| ids.position_of(*id)).filter(|&position| test(position)).count()
    }

    /// Keep the photos `keep` says yes to, asked with each photo's place in the list on screen.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&usize) -> bool) {
        let ids = live_ids();
        self.queue.retain(|id| ids.position_of(*id).is_some_and(|position| keep(&position)));
    }

    /// Put photos at the back by id, in the order given: a landing's carry (see [`ByShot::extend_ids`]).
    pub(crate) fn extend_ids(&mut self, ids: impl IntoIterator<Item = ShotId>) {
        self.queue.extend(ids);
    }

    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.queue.clear();
    }
}

/// The queue a unit writes down by place: `[3, 4].into_iter().collect()`.
impl FromIterator<usize> for ShotQueue {
    fn from_iter<I: IntoIterator<Item = usize>>(places: I) -> Self {
        let mut queue = ShotQueue::new();
        for position in places {
            queue.push_back(position);
        }
        queue
    }
}

/// A set of photos of the interface thread, by id: [`ByShot`] with nothing kept but membership.
#[derive(Debug, Default)]
pub(crate) struct ShotSet {
    set: std::collections::HashSet<ShotId>,
}

impl ShotSet {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Add the photo at `position`. `false` if it was in the set already, or the place is past
    /// the end of the list (no photo).
    pub(crate) fn insert(&mut self, position: usize) -> bool {
        live_id(position).is_some_and(|id| self.set.insert(id))
    }

    pub(crate) fn remove(&mut self, position: &usize) -> bool {
        live_id(*position).is_some_and(|id| self.set.remove(&id))
    }

    pub(crate) fn contains(&self, position: &usize) -> bool {
        live_id(*position).is_some_and(|id| self.set.contains(&id))
    }

    /// The places, in the list on screen, of the photos in the set. In no order.
    #[expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it")]
    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let ids = live_ids();
        self.set.iter().filter_map(move |id| ids.position_of(*id))
    }

    /// Keep the photos `keep` says yes to, asked with each photo's place in the list on screen.
    #[expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it")]
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&usize) -> bool) {
        let ids = live_ids();
        self.set.retain(|id| ids.position_of(*id).is_some_and(|position| keep(&position)));
    }

    /// A landing's carry: the photos `keep` says yes to, by id (see [`ByShot::kept`]).
    pub(crate) fn kept(&self, keep: &dyn Fn(ShotId) -> bool) -> Vec<ShotId> {
        self.set.iter().copied().filter(|id| keep(*id)).collect()
    }

    pub(crate) fn extend_ids(&mut self, ids: impl IntoIterator<Item = ShotId>) {
        self.set.extend(ids);
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn len(&self) -> usize {
        self.set.len()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's several-folder lists and controls consume it"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.set.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashSet};

    /// One spelling is one folder for the session, however often it is asked for.
    ///
    /// FALSIFIER: make `intern` push a new entry without looking the spelling up first.
    #[test]
    fn one_spelling_is_one_folder() {
        let mut folders = Folders::new();
        let a = folders.intern(r"D:\shoot\day1");
        let b = folders.intern(r"D:\shoot\day2");
        assert_ne!(a, b, "two folders, two indices");
        assert_eq!(folders.intern(r"D:\shoot\day1"), a, "asked again: the same index");
        assert_eq!(folders.len(), 2, "and no third entry");
        assert_eq!(&**folders.spelling(a), r"D:\shoot\day1");
        assert_eq!(&**folders.spelling(b), r"D:\shoot\day2");
        assert_eq!(folders.find(r"D:\shoot\day2"), Some(b));
        assert_eq!(folders.find(r"D:\shoot\day3"), None, "a question is not a visit");
        assert_eq!(folders.len(), 2);
    }

    /// Two spellings of one physical folder stay two folders: today's string comparisons, written
    /// down. The physical identity is recorded and decides nothing.
    ///
    /// FALSIFIER: normalise the spelling in `intern` (lower-case it, trim the separator), or look a
    /// folder up by its physical identity.
    #[test]
    fn two_spellings_of_one_folder_stay_two() {
        let dir = std::env::temp_dir();
        let plain = dir.display().to_string();
        let trailing = format!("{plain}{}", std::path::MAIN_SEPARATOR);
        let upper = plain.to_uppercase();
        let mut folders = Folders::new();
        let (a, b) = (folders.intern(&plain), folders.intern(&trailing));
        assert_ne!(a, b, "a trailing separator is another spelling");
        if upper != plain {
            assert_ne!(folders.intern(&upper), a, "and so is another case");
        }
        let physical = crate::support::folder_identity(&dir);
        folders.note_physical(a, physical);
        folders.note_physical(b, physical);
        assert_eq!(folders.physical(a), folders.physical(b), "one folder on disk");
        assert_ne!(folders.intern(&plain), folders.intern(&trailing), "still two here");
        folders.note_physical(a, None);
        assert_eq!(folders.physical(a), physical, "a scan that read no identity says nothing against the last one");
    }

    /// A review key is the name AND the folder: equal names in two folders are two keys, in a hash
    /// map and in an ordered one.
    ///
    /// FALSIFIER: derive the key's equality, hash or order from `name` alone.
    #[test]
    fn a_review_key_is_the_name_in_its_folder() {
        let mut folders = Folders::new();
        let (a, b) = (folders.intern("A"), folders.intern("B"));
        let in_a = ReviewKey::new(a, "IMG_0001");
        let in_b = ReviewKey::new(b, "IMG_0001");
        assert_eq!(in_a, ReviewKey::new(a, "IMG_0001"), "the same name in the same folder");
        assert_ne!(in_a, in_b, "the same name in another folder");
        assert_ne!(in_a, ReviewKey::new(a, "IMG_0002"));
        let hashed: HashSet<ReviewKey> = [in_a.clone(), in_b.clone(), ReviewKey::new(a, "IMG_0001")].into_iter().collect();
        assert_eq!(hashed.len(), 2, "two entries, never one");
        let mut ordered = BTreeMap::new();
        ordered.insert(in_b.clone(), 2);
        ordered.insert(in_a.clone(), 1);
        ordered.insert(ReviewKey::new(a, "IMG_0000"), 0);
        assert_eq!(ordered.into_values().collect::<Vec<_>>(), [0, 1, 2], "a folder's names stay together, in name order");
    }

    /// The counter never hands a number out twice, whoever asks and from which thread.
    ///
    /// FALSIFIER: give `fresh` a counter of its own per call site or per list, or let it wrap.
    #[test]
    fn an_id_is_never_handed_out_twice() {
        let from_threads: Vec<ShotId> = (0..4)
            .map(|_| std::thread::spawn(|| (0..500).map(|_| ShotId::fresh()).collect::<Vec<_>>()))
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|t| t.join().expect("the thread ends"))
            .collect();
        let distinct: HashSet<ShotId> = from_threads.iter().copied().collect();
        assert_eq!(distinct.len(), from_threads.len(), "2,000 ids, 2,000 different ones");
        assert!(!distinct.contains(&ShotId::fresh()), "and the next is new again");
    }

    fn file(name: &str) -> Shot {
        Shot {
            id: 0,
            name: name.into(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(PathBuf::from(format!("X:/generated/{name}.jpg"))),
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    fn files(names: &[&str]) -> Vec<Shot> {
        names.iter().map(|n| file(n)).collect()
    }

    /// The ids of a later list, checked against what must hold: one id per position and back, the
    /// same file the same id as ever, another file another id.
    fn land_next(gone: &mut HashMap<PathBuf, ShotId>, ever: &mut HashMap<PathBuf, ShotId>, before: (&[Shot], &ShotIndex), new: &[Shot]) -> ShotIndex {
        let index = ShotIndex::next(gone, before, new);
        assert_eq!(index.len(), new.len());
        for (at, shot) in new.iter().enumerate() {
            let id = index.id_at(at).expect("an id at every position");
            assert_eq!(index.position_of(id), Some(at), "the id of position {at} points back at it");
            let path = primary_path(shot).expect("a file").clone();
            assert_eq!(*ever.entry(path).or_insert(id), id, "{} has the id it always had", shot.name);
        }
        assert_eq!(ever.values().collect::<HashSet<_>>().len(), ever.len(), "no two files share an id");
        index
    }

    /// A folder's first list costs one step of the counter: a run of ids with no table, whatever
    /// its size, and the way back is arithmetic. A list with no photos has no ids.
    ///
    /// FALSIFIER: build the first list's ids one by one into a table (`ShotIndex::listed`), or hash
    /// its paths.
    #[test]
    fn a_first_list_is_one_run_of_ids_with_no_table() {
        let index = ShotIndex::first(5);
        assert!(matches!(index.0, Ids::Run { len: 5, .. }), "a run, not a table");
        let ids: Vec<ShotId> = index.ids().collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 5);
        for (at, id) in ids.iter().enumerate() {
            assert_eq!((index.id_at(at), index.position_of(*id)), (Some(*id), Some(at)));
        }
        assert_eq!(index.id_at(5), None);
        assert_eq!(index.position_of(ShotId::fresh()), None, "an id from elsewhere is not in it");
        let other = ShotIndex::first(5);
        assert!(other.ids().all(|id| index.position_of(id).is_none()), "two runs never overlap");
        assert_eq!((ShotIndex::default().len(), ShotIndex::first(0).len()), (0, 0));
    }

    /// The landings a person causes, each by the cheapest way that is still right: photos taken out
    /// (one, or several apart), the same list again, a photo that comes back, the one photo of a
    /// photo-first open growing into its folder, a re-sort. A file keeps its id through all of
    /// them, and only a file that leaves is copied into the row's memory.
    ///
    /// FALSIFIER: in `ShotIndex::next`, keep ids by position without comparing the files (drop
    /// `same_file` from the head or the tail), forget a file that leaves (skip `leave`), or hand
    /// fresh ids to arrivals while a file of the visit is away (drop the `gone.is_empty()` test).
    #[test]
    fn a_later_list_keeps_each_files_id_by_the_cheapest_right_way() {
        let (mut gone, mut ever) = (HashMap::new(), HashMap::new());
        let first = files(&["a", "b", "c", "d", "e", "f"]);
        let first_ids = ShotIndex::first(first.len());
        for (at, shot) in first.iter().enumerate() {
            ever.insert(primary_path(shot).unwrap().clone(), first_ids.id_at(at).unwrap());
        }
        // The same list again (a reread that found nothing new): nothing is remembered or copied.
        let same = land_next(&mut gone, &mut ever, (&first, &first_ids), &first);
        assert!(gone.is_empty());
        // One photo out of the middle: only that file goes into the memory.
        let one_out = files(&["a", "b", "d", "e", "f"]);
        let ids = land_next(&mut gone, &mut ever, (&first, &same), &one_out);
        assert_eq!(gone.len(), 1, "c is away");
        // Two more, apart from each other: the stretch between them stays whole.
        let three_out = files(&["a", "d", "f"]);
        let ids = land_next(&mut gone, &mut ever, (&one_out, &ids), &three_out);
        assert_eq!(gone.len(), 3, "b, c and e are away");
        // c comes back (a Recover) beside a file never seen: c is the file it was, the other is new.
        let back = files(&["a", "c", "d", "f", "new"]);
        let ids = land_next(&mut gone, &mut ever, (&three_out, &ids), &back);
        assert_eq!(gone.len(), 2, "c is no longer away");
        // A re-sort.
        let resorted = files(&["new", "f", "d", "c", "a"]);
        let ids = land_next(&mut gone, &mut ever, (&back, &ids), &resorted);
        assert_eq!(gone.len(), 2, "a re-sort sends nothing away");
        // Everything leaves, then the folder fills again with old and new files.
        let ids = land_next(&mut gone, &mut ever, (&resorted, &ids), &[]);
        assert_eq!(gone.len(), 7, "every file this visit showed is remembered");
        let refilled = files(&["b", "x", "a"]);
        land_next(&mut gone, &mut ever, (&[], &ids), &refilled);

        // The photo-first open: one photo, then its neighbours around it, then the whole folder.
        let (mut gone, mut ever) = (HashMap::new(), HashMap::new());
        let one = files(&["m"]);
        let one_ids = ShotIndex::first(1);
        ever.insert(primary_path(&one[0]).unwrap().clone(), one_ids.id_at(0).unwrap());
        let near = files(&["k", "l", "m", "n"]);
        let near_ids = land_next(&mut gone, &mut ever, (&one, &one_ids), &near);
        let whole = files(&["a", "k", "l", "m", "n", "z"]);
        land_next(&mut gone, &mut ever, (&near, &near_ids), &whole);
        assert!(gone.is_empty(), "a folder that only grew copied no path");
    }

    /// Any run of landings in one row: lists shuffled, thinned, refilled with files that were away
    /// and files never seen, emptied. The rule holds after every one of them.
    ///
    /// FALSIFIER: any slip in `ShotIndex::next`'s four ways (an off-by-one in the head, the tail or
    /// a stretch; a file matched to another's id) reddens this within a few landings.
    #[test]
    fn any_run_of_landings_keeps_one_id_per_file() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below.max(1) as u64) as usize
        };
        let names: Vec<String> = (0..40).map(|i| format!("p{i:02}")).collect();
        for _ in 0..40 {
            let (mut gone, mut ever) = (HashMap::new(), HashMap::new());
            let mut live: Vec<Shot> = names.iter().take(6 + next(20)).map(|n| file(n)).collect();
            let mut ids = ShotIndex::first(live.len());
            for (at, shot) in live.iter().enumerate() {
                ever.insert(primary_path(shot).unwrap().clone(), ids.id_at(at).unwrap());
            }
            for _ in 0..30 {
                let mut new = live.clone();
                match next(6) {
                    0 => {} // the same list again
                    1 => { for _ in 0..1 + next(3) { if !new.is_empty() { new.remove(next(new.len())); } } }
                    2 => { for i in (1..new.len()).rev() { new.swap(i, next(i + 1)); } }
                    3 => {
                        for _ in 0..1 + next(4) {
                            let name = &names[next(names.len())];
                            if !new.iter().any(|s| &s.name == name) { new.insert(next(new.len() + 1), file(name)); }
                        }
                    }
                    4 => { let keep = next(new.len() + 1); new.truncate(keep); }
                    _ => { let from = next(new.len() + 1); new.drain(..from); }
                }
                ids = land_next(&mut gone, &mut ever, (&live, &ids), &new);
                live = new;
            }
        }
    }

    /// A store by photo is read by place and follows the photo: after the list on screen takes a
    /// new order (a landing: `LiveList::install`), every entry is found at its photo's new place
    /// with nothing moved in the store, an entry of a photo that left is found at no place, and a
    /// place past the end of the list holds nothing and takes nothing. A landing's carry keeps
    /// entries under the ids they have.
    ///
    /// FALSIFIER: key `ByShot` by the place it was written at (`insert` keeps `position`), or have
    /// `LiveList::install` leave the interface thread's ids as they were (drop its `land_live`).
    #[test]
    fn a_store_by_photo_is_read_by_place_and_follows_the_photo() {
        let first = files(&["a", "b", "c"]);
        let ids = Arc::new(ShotIndex::first(first.len()));
        let mut live = LiveList::new(Arc::new(first.clone()), ids.clone());
        let mut store: ByShot<&str> = ByShot::new();
        let mut marked = ShotSet::new();
        for (place, kept) in ["for a", "for b", "for c"].into_iter().enumerate() {
            assert_eq!(store.insert(place, kept), None);
        }
        assert!(marked.insert(1) && !marked.insert(1), "b, once");
        assert_eq!((store.insert(3, "no photo"), store.len()), (None, 3), "a place past the end takes nothing");
        assert!(!marked.insert(3) && marked.len() == 1);
        assert_eq!((store.get(&1), store[&2], store.contains_key(&3)), (Some(&"for b"), "for c", false));
        // The list is re-sorted and loses a: c, b.
        let new = files(&["c", "b"]);
        let new_ids = Arc::new(ShotIndex::next(&mut HashMap::new(), (&first, &ids), &new));
        live.install(Arc::new(new), new_ids.clone());
        assert_eq!((store.get(&0), store.get(&1), store.get(&2)), (Some(&"for c"), Some(&"for b"), None), "each entry at its photo's place now");
        assert!(marked.contains(&1) && !marked.contains(&0), "b is second still");
        assert_eq!(store.len(), 3, "nothing moved, and nothing left the store by itself");
        let mut places: Vec<usize> = store.keys().collect();
        places.sort_unstable();
        assert_eq!(places, [0, 1], "a's entry is at no place");
        assert_eq!(store.get_id(ids.id_at(0).expect("a's id")), Some(&"for a"), "it is still under a's id, for the landing to decide");
        // The landing's carry: what `keep` says yes to, under the same ids, back in after the clear.
        let (b, c) = (new_ids.id_at(1).expect("b"), new_ids.id_at(0).expect("c"));
        let kept = store.kept(&|id| id == b);
        assert_eq!(kept, [(b, "for b")]);
        store.clear();
        store.extend_ids(kept);
        assert_eq!((store.get(&0), store.get(&1), store.len()), (None, Some(&"for b"), 1));
        assert_eq!((marked.kept(&|id| id == c), marked.kept(&|id| id == b)), (vec![], vec![b]));
        // By place again: remove and retain ask with the place the photo has now.
        store.insert(0, "for c again");
        store.retain(|place, _| *place == 0);
        assert_eq!(store.get(&0).copied(), Some("for c again"));
        assert_eq!((store.remove(&0), store.is_empty()), (Some("for c again"), true));
        assert_eq!((live_id(0), live_id(1), live_id(2)), (Some(c), Some(b), None), "the interface thread's ids are the list's own");
        assert_eq!((live_position(b), live_position(ids.id_at(0).expect("a"))), (Some(1), None));
    }
}

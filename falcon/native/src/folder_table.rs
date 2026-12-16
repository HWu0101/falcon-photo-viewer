//! What belongs to one folder, kept in that folder's row.
//!
//! Falcon has always had exactly one folder open, so everything that belongs to "the folder" (the
//! entries of photos that were moved out, the review file's attrs and baseline, the journals) was a
//! loose cell in `main`, replaced by hand when another folder landed. A list that holds several
//! folders needs each folder's share kept apart and reached from the folder, never from "the one
//! that is open". Ordinary views hold one row; Library windows retain each represented owner.
//!
//! THE RULES
//! - **A row lives for one visit of a folder.** A landing on another folder, or a fresh visit of
//!   this one, drops the row and makes a new one ([`FolderTable::land`]): nothing a row holds
//!   outlives the visit, as nothing the loose cells held did. (One answer is handed on by
//!   `apply_scan` itself, and said there: the drive's "does a delete ask", which always stood
//!   until a listing brought a new one.) Whatever must outlive a visit is keyed by
//!   `identity::ReviewKey`, which names the folder by its session-long index.
//! - **A row is asked for where it is used, never kept.** `table.row()` is the open folder's row
//!   NOW. A handle kept across a landing would go on reading the folder that was left.
//! - **Being in the row is not being kept across a landing.** Each field keeps the reset or reseed
//!   it always had at a same-folder landing (`apply_scan` writes them, in its own order): the
//!   leftovers are replaced, the attrs merged live over disk, and so on. The row only says whose
//!   they are.
//! - **Each field is its own cell**, as it was when loose, so the borrow rules between them are
//!   unchanged: a flush may read the attrs while it advances the baseline.
use crate::identity::{FolderIx, LandingVerdict, ShotId, ShotIndex};
use crate::*;

/// One folder's share of the session, for one visit of it.
pub(crate) struct FolderRow {
    /// The folder, by its session-long index.
    pub(crate) folder: FolderIx,
    /// The spelling this visit landed with: the string `support::LastScannedDir` compares.
    pub(crate) spelling: String,
    /// N8: the review entries of files that are NOT in the list (moved to `Rejected`, deleted with
    /// a way back), by name. Every flush merges them back in, so an Undo move finds the stars and
    /// marks it left with. Replaced at every landing by what that landing's map left over.
    pub(crate) leftovers: RefCell<BTreeMap<String, Sel>>,
    /// v0.8.49: the folder's json-resident attrs, live: its sort, the photo to resume on, the
    /// floating panels' layout. Every review save writes them; a landing sets them
    /// ([`landed_attrs`], then the settings memory a json folder takes over).
    pub(crate) attrs: RefCell<FolderAttrs>,
    /// Whether the folder has a review file: the routing flag between the file's attrs and the
    /// capped settings memory (owner rule 3: a json folder uses no memory slot). Set at every
    /// landing from what the scan found, and by the save that creates the file.
    pub(crate) had_file: Cell<bool>,
    /// The review file's baseline: the state this visit last loaded or handed to the writer
    /// (`support::Baseline`: the snapshot itself after a save, a comparison text after a read).
    /// Every flush compares against it, and every review write advances it. A comparison point,
    /// never proof of a write on disk (`support::save_row`). Set at every landing: from the list
    /// as loaded, or empty where the baseline must start dirty
    /// (`support::adopted_baseline_stays_dirty`).
    pub(crate) baseline: RefCell<support::Baseline>,
    pub(crate) photo_review: RefCell<crate::review_return::PhotoReview>,
    /// v0.8.69: the XMP rating sync's journal: each photo's last synced rating, by name. Names
    /// repeat across folders, so it is cleared and reseeded to the list's ratings at every landing
    /// (`support::reseed_xmp_journal`): a folder's existing ratings never mass-write sidecars, only
    /// later changes do, while the toggle is on.
    pub(crate) xmp_journal: RefCell<HashMap<String, u8>>,
    /// v0.8.130: the folder's `falcon_export.json` records, or `None` when it is not a folder
    /// Falcon exported into. Rides the scan and is replaced at every landing; a delete's take-out
    /// takes it out and its own landing puts it back.
    pub(crate) export_manifest: RefCell<Option<BTreeMap<String, support::ManifestRec>>>,
    /// v0.8.85, owner ruling Q14: the number badges' plan, decided when the folder is opened and
    /// kept for the visit. A reread of this folder (a delete, a re-sort) keeps it, so deleting one
    /// photo never relabels the badges of the others; an open replaces it (`apply_scan`).
    pub(crate) tile_plan: RefCell<falcon_decode::TileNumberPlan>,
    /// R21: does a delete in this folder ask first? The answer of the thread that listed the
    /// folder, never saved. It asks until a listing has said, and a landing that brings no answer
    /// leaves the last one standing.
    pub(crate) drive_asks: Cell<bool>,
    /// Keeping prepared work (2 November): the file stamps of the listing that last landed, by
    /// path (so they have no position to keep correct). Replaced at EVERY landing (L43: a partial stage or an unreadable folder clears them,
    /// and the next landing sets them), so one writer; a same-folder reread compares against them
    /// to tell which files changed, and a date read takes a copy.
    pub(crate) listing_stamps: RefCell<Option<support::ListingStamps>>,
    /// Date taken sort: the date read of this folder, while one runs. A landing keeps it only in
    /// this folder and only while the list stays on Date taken or a pick waits for it
    /// (`support::pass_survives_landing`); dropping it stops the read and keeps what was read.
    pub(crate) taken_pass: RefCell<Option<support::ActivePass>>,
    /// What this visit's read of the review file found (R6). Written at every landing; a delete's
    /// take-out, which reads nothing, lands with it again so the folder's verdict stands.
    pub(crate) review_load: Cell<support::ReviewLoad>,
    /// v0.8.0: the manual turns not yet applied to the files, by name: the folder's rotation
    /// journal, in-folder and moved-out names alike (every save writes them all). REPLACED at every
    /// landing by what that landing read or carried (`support::RotState::on_folder_swap`), so one
    /// folder's turns never reach another's. `RotState` keeps the same turns by position beside it.
    pub(crate) rotations: crate::roll_model::managed_turns::TurnJournal,
    /// The close reminder's ack: the rotations snapshot the person last applied or acknowledged.
    /// The reminder speaks only while the live snapshot differs from it. CLEARED at every landing
    /// (`RotState::on_folder_swap`, finding #7), a same-folder one included.
    pub(crate) rot_acked: RefCell<BTreeMap<String, u8>>,
    /// What the row remembers of its photos' ids between its lists: whether a list has landed in it
    /// at all, and the id of every file that LEFT its lists, by the path the file is known by
    /// (`identity::primary_path`). The files in the live list carry their ids in the list's own
    /// index. It lives and dies with the row: a file keeps its id through every landing of the
    /// visit, also while it is away, and a new visit of the folder hands out new ids. So nothing
    /// that must outlive the visit may hold an id; it holds an `identity::ReviewKey`. Only
    /// [`FolderRow::land_list`] writes it.
    ids: RefCell<RowIds>,
    /// A photo of this folder had its stars or marks changed by a person this visit
    /// (`review_store::ReviewStore::edit` notes it; a landing's install never does). NOT a save
    /// gate: the open folder is saved by its callers' own rules, whatever this says. It is for the
    /// per-folder session walk. Library marks also record the dirty owner for the next flush.
    pub(crate) touched: Cell<bool>,
}

#[derive(Default)]
struct RowIds {
    landed: bool,
    gone: HashMap<PathBuf, ShotId>,
}

/// The identity half of a landing, worked out before the list swaps: the new list's ids, and what
/// became of each photo of the list that was live until now.
pub(crate) struct Landing {
    /// The new list's ids, to install with the list (`identity::LiveList::install`).
    pub(crate) index: Arc<ShotIndex>,
    /// By position in the list before: where that photo is now and whether it is the same photo as
    /// the app has always meant it. The landing's two carries read it (`photo_open::Promotion`,
    /// `photo_open::RescanCarry`): the photos that landed `Same` keep their undo steps and, with
    /// each carry's own further test, their prepared work.
    pub(crate) verdict: LandingVerdict,
}

impl FolderRow {
    /// N1: where a review save of this folder goes, if it may be saved at all: into the folder
    /// itself, under the spelling it landed with, and only while `photos` of it are loaded. A
    /// folder showing no photos has nothing to say; saving its empty map would create or rewrite a
    /// file for nothing. And the target is never another folder's: not the one remembered for the
    /// next launch (`cur_dir` in `main`), which a landing without photos leaves on the folder before.
    pub(crate) fn save_target(&self, photos: usize) -> Option<&str> {
        (photos > 0 && !self.spelling.is_empty()).then_some(self.spelling.as_str())
    }

    /// This folder's turns as they are saved: every recorded manual turn, in-folder and moved-out
    /// names alike, 0-turns omitted, by file name. Ordered (a `BTreeMap`), so the comparison string
    /// of a save is stable. Both what a save writes and what its dirty check serializes.
    pub(crate) fn turns_snapshot(&self) -> BTreeMap<String, u8> {
        self.rotations.borrow().iter().filter(|(_, &t)| t & 3 != 0).map(|(n, &t)| (n.clone(), t & 3)).collect()
    }

    fn new(folder: FolderIx, spelling: &str) -> Self {
        Self {
            folder,
            spelling: spelling.to_owned(),
            leftovers: RefCell::new(BTreeMap::new()),
            attrs: RefCell::new(FolderAttrs::default()),
            had_file: Cell::new(false),
            baseline: RefCell::default(),
            photo_review: Default::default(),
            xmp_journal: RefCell::new(HashMap::new()),
            export_manifest: RefCell::new(None),
            tile_plan: RefCell::new(support::plan_from_shots(&[])),
            drive_asks: Cell::new(true),
            listing_stamps: RefCell::new(None),
            taken_pass: RefCell::new(None),
            review_load: Cell::new(support::ReviewLoad::Absent),
            rotations: Default::default(),
            rot_acked: RefCell::new(BTreeMap::new()),
            ids: RefCell::new(RowIds::default()),
            touched: Cell::new(false),
        }
    }

    /// A list lands in this row: hand out its ids, and give the verdict on the list before it.
    ///
    /// `before` is the list that was live just before this landing, with its ids; `new` is the list
    /// about to go live, in its final order. Both as the app compares them, after what readers
    /// learned from the bytes went onto both. Called on the interface thread, outside the list's
    /// lock: the hashing is not for a worker to wait on.
    ///
    /// The first list of a row has no predecessor by construction: ids are never shared between
    /// rows. That is a folder change, and equally a fresh visit of the same folder, where the same
    /// files stand in both lists and still nothing is carried, as nothing was. It costs one step of
    /// the id counter (`ShotIndex::first`): no path is hashed or copied. Every later list of the
    /// row is the list `before` it changed (`ShotIndex::next`); after it, in debug builds, the
    /// verdict's whole relation must be `photo_open::identity_map`'s own.
    pub(crate) fn land_list(&self, before: (&[Shot], &ShotIndex), new: &[Shot]) -> Landing {
        let mut ids = self.ids.borrow_mut();
        let first_list = !std::mem::replace(&mut ids.landed, true);
        if first_list {
            return Landing { index: Arc::new(ShotIndex::first(new.len()).owned_by(self.folder)), verdict: LandingVerdict::nothing_from(before.0.len()) };
        }
        let index = Arc::new(ShotIndex::next(&mut ids.gone, before, new).owned_by(self.folder));
        let verdict = LandingVerdict::of(before, (new, &index));
        #[cfg(debug_assertions)]
        identity::debug_check_landing(&verdict, before.0, new);
        Landing { index, verdict }
    }

    /// [`FolderRow::land_list`] for a list that is the row's list `before` in another order
    /// (`support::Reorder`): `from` gives, for each place of `new`, its photo's place in `before`, so
    /// each photo keeps its id with no path looked up, and no file leaves. Only for a row that has
    /// landed a list; in debug builds the verdict is checked against `photo_open::identity_map`
    /// as every landing's is.
    pub(crate) fn land_reordered(&self, before: (&[Shot], &ShotIndex), new: &[Shot], from: &[u32]) -> Landing {
        let (old, old_ids) = before;
        assert!(self.ids.borrow().landed && from.len() == old.len() && new.len() == old.len(), "a reorder of the row's own list");
        let ids = from.iter().map(|&at| old_ids.id_at(at as usize).expect("an id for every position of the list before")).collect();
        let index = Arc::new(ShotIndex::listed(ids).owned_by(self.folder));
        let verdict = LandingVerdict::of(before, (new, &index));
        #[cfg(debug_assertions)]
        identity::debug_check_landing(&verdict, old, new);
        Landing { index, verdict }
    }

    /// How many files that left this row's lists it still knows the id of.
    #[cfg(test)]
    pub(crate) fn ids_of_files_away(&self) -> usize {
        self.ids.borrow().gone.len()
    }
}

/// The attrs a landing leaves live, before the settings memory is folded in.
///
/// Another folder: what its review file holds (`disk`), alone. Its row is new, so there is no live
/// state that belongs to it. The same folder: each LIVE field where one is set, the file's
/// otherwise. The flush before the swap rides the writer thread, so the file can lag a sort pick,
/// a settled photo or a panel toggle by a beat, and none of them may fall back to the older value.
pub(crate) fn landed_attrs(same_folder: bool, live: FolderAttrs, disk: FolderAttrs) -> FolderAttrs {
    if !same_folder {
        return disk;
    }
    FolderAttrs {
        sort: live.sort.or(disk.sort),
        resume_shot: live.resume_shot.or(disk.resume_shot),
        panel_min: live.panel_min.or(disk.panel_min),
    }
}

/// The folders that have a row, and which of them is on screen.
///
/// One row is the OPEN one: the folder of the photo view, replaced at every folder change. Other
/// rows may be kept BESIDE it ([`FolderTable::keep_beside`]). Library windows keep their represented
/// owners and end rows that leave the window; ordinary folder changes keep their existing one-row rule.
pub(crate) struct FolderTable {
    rows: RefCell<HashMap<FolderIx, Rc<FolderRow>>>,
    current: RefCell<Rc<FolderRow>>,
    window_owners: RefCell<Option<HashSet<FolderIx>>>,
}

impl FolderTable {
    /// The table at launch: one row for "no folder open", under the empty spelling. That is the
    /// spelling `support::LastScannedDir` starts on, so the first real open is a folder change.
    pub(crate) fn new() -> Self {
        let nothing_open = FolderIx::of("");
        let row = Rc::new(FolderRow::new(nothing_open, ""));
        Self {
            rows: RefCell::new(HashMap::from([(nothing_open, row.clone())])),
            current: RefCell::new(row),
            window_owners: RefCell::new(None),
        }
    }

    /// The row of the folder on screen, now. Ask again after anything that may land a list.
    pub(crate) fn row(&self) -> Rc<FolderRow> {
        self.current.borrow().clone()
    }

    /// A landing on `spelling`, phase one: the row the landing fills. `same_folder` is
    /// `apply_scan`'s one answer for the whole landing (the scan domain's memory, less a retry that
    /// starts afresh): a same-folder landing gets the open row, with everything live in it, and
    /// anything else a NEW row for a new visit. The new row is NOT the open one yet: `row()` goes
    /// on answering with the row that was open until [`FolderTable::open`], which the landing
    /// calls in the same stretch that swaps the list. So whatever asks the table "the open folder's
    /// row" always gets the row of the list that is live.
    ///
    /// Called after the outgoing folder's last flush has read its row and before the landing
    /// writes anything of its own, so the order "flush the old, then swap" holds for every field.
    /// `physical` is the identity the scan read, if it read one: kept as evidence, compared by
    /// nothing.
    pub(crate) fn land(&self, spelling: &str, same_folder: bool, physical: Option<support::FolderId>) -> Rc<FolderRow> {
        if same_folder {
            let row = self.row();
            debug_assert_eq!(row.spelling, spelling, "a same-folder landing lands on the open row's own spelling");
            row.folder.note_physical(physical);
            return row;
        }
        // The folder's index is the session's (`FolderIx::of`): the same for every visit of this
        // spelling, and the same one a delete's record or a parked Undo step named it by.
        let folder = FolderIx::of(spelling);
        folder.note_physical(physical);
        Rc::new(FolderRow::new(folder, spelling))
    }

    /// A landing, phase two: `row` (what [`FolderTable::land`] gave this landing) is the open row
    /// from here on, and the row it replaces, the one that WAS open, is dropped from the table:
    /// a folder change ends its visit. For a same-folder landing nothing changes. It cannot fail:
    /// it is one of the adjacent statements that make a landing's list, row and values change
    /// together.
    ///
    /// The rows beside stay. A folder has one row: if the folder being opened had a row beside,
    /// the landing's new row takes its place (what a session beside does when its folder is
    /// opened is that session's to settle first). A Library window instead calls prepare_window
    /// before this phase, retaining exactly its represented rows and ending departed visits.
    pub(crate) fn open(&self, row: &Rc<FolderRow>) {
        if let Some(keep) = self.window_owners.borrow_mut().take() {
            self.rows.borrow_mut().retain(|owner, _| keep.contains(owner));
            *self.current.borrow_mut() = row.clone();
            return;
        }
        if Rc::ptr_eq(&self.current.borrow(), row) {
            return;
        }
        let mut rows = self.rows.borrow_mut();
        let was_open = self.current.replace(row.clone());
        rows.remove(&was_open.folder);
        rows.insert(row.folder, row.clone());
    }

    /// Library installation: every represented owner remains live, including the old current
    /// row when its photos stayed. Rows outside this window end after land_list remembered exits.
    pub(crate) fn prepare_window(&self, owners: &[FolderIx]) {
        *self.window_owners.borrow_mut() = Some(owners.iter().copied().collect());
    }

    /// The identity half of a landing for a list of SEVERAL folders' photos: `owners[p]` is the
    /// folder of `new[p]`, and each of those folders has a row here (the open one, or one beside).
    ///
    /// The rule is a row's own ([`FolderRow::land_list`]), folder by folder. A file that is in the
    /// list that is live (`before`) keeps the id it has there. A file that was away gets back the
    /// id its OWN folder's row remembers. Any other file gets a fresh id. And a file that leaves is
    /// remembered by its own folder's row, so each row's memory holds its own files and ends with
    /// that row. Ids are the session's, never shared between files, so one index holds them all;
    /// it says whose each photo is (`identity::ShotIndex::folder_at`), and the verdict is the
    /// usual one, on the two lists as they stand.
    ///
    /// Every file is matched by its path here, with none of a single row's shortcuts by position.
    /// The Library arm of apply_scan uses this same identity verdict for every carried picture.
    pub(crate) fn land_list(&self, before: (&[Shot], &ShotIndex), new: &[Shot], owners: &[FolderIx]) -> Landing {
        assert_eq!(new.len(), owners.len(), "a folder for every photo of the list");
        let (old, old_ids) = before;
        let mut staying: HashMap<&std::path::Path, ShotId> = HashMap::with_capacity(old.len());
        for (place, shot) in old.iter().enumerate() {
            if let (Some(path), Some(id)) = (identity::primary_path(shot), old_ids.id_at(place)) {
                staying.insert(path.as_path(), id);
            }
        }
        let mut ids = Vec::with_capacity(new.len());
        for (shot, folder) in new.iter().zip(owners) {
            let row = self.row_of(*folder).expect("a list lands only photos of folders that have a row");
            let mut memory = row.ids.borrow_mut();
            memory.landed = true;
            let known = identity::primary_path(shot).and_then(|path| staying.remove(path.as_path()).or_else(|| memory.gone.remove(path)));
            ids.push(known.unwrap_or_else(ShotId::fresh));
        }
        // What left the list: remembered by its own folder's row, for as long as that row lives.
        for (place, shot) in old.iter().enumerate() {
            let Some(path) = identity::primary_path(shot) else { continue };
            let Some(id) = staying.remove(path.as_path()) else { continue };
            if let Some(row) = old_ids.folder_at(place).and_then(|folder| self.row_of(folder)) {
                row.ids.borrow_mut().gone.insert(path.clone(), id);
            }
        }
        let index = Arc::new(ShotIndex::listed(ids).owned_each(owners.to_vec()));
        let verdict = LandingVerdict::of(before, (new, &index));
        #[cfg(debug_assertions)]
        identity::debug_check_landing(&verdict, old, new);
        Landing { index, verdict }
    }

    /// A row BESIDE the open one, for the folder spelled `spelling`: made if the folder has no
    /// row, and the row it has otherwise (the open one included: a folder has one row). It lives
    /// until [`FolderTable::end_beside`]; a folder change of the photo view does not end it.
    /// The Library landing establishes each represented owner here before assigning list IDs.
    pub(crate) fn keep_beside(&self, spelling: &str) -> Rc<FolderRow> {
        let folder = FolderIx::of(spelling);
        self.rows.borrow_mut().entry(folder).or_insert_with(|| Rc::new(FolderRow::new(folder, spelling))).clone()
    }

    /// The rows beside the open one, in no order.
    #[cfg(test)]
    pub(crate) fn beside(&self) -> Vec<Rc<FolderRow>> {
        let open = self.row();
        self.rows.borrow().values().filter(|row| !Rc::ptr_eq(row, &open)).cloned().collect()
    }

    /// End the row a folder has BESIDE the open one, and hand it back. The open row is not ended
    /// this way (`None`): only a landing ends it.
    pub(crate) fn end_beside(&self, folder: FolderIx) -> Option<Rc<FolderRow>> {
        if self.row().folder == folder {
            return None;
        }
        self.rows.borrow_mut().remove(&folder)
    }

    /// Both phases at once, for the units that land rows without a list.
    #[cfg(test)]
    pub(crate) fn land_open(&self, spelling: &str, same_folder: bool) -> Rc<FolderRow> {
        let row = self.land(spelling, same_folder, None);
        self.open(&row);
        row
    }

    /// The row a folder has now, if it has one.
    pub(crate) fn row_of(&self, folder: FolderIx) -> Option<Rc<FolderRow>> {
        self.rows.borrow().get(&folder).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Put something in every field of a row. The destructure has no `..`: a field added to the row
    /// does not compile here until it is filled, and so is covered by the rows below.
    fn fill(row: &FolderRow) {
        let FolderRow { folder: _, spelling: _, leftovers, attrs, had_file, baseline, photo_review: _, xmp_journal, export_manifest, tile_plan, drive_asks, listing_stamps, taken_pass, review_load, rotations, rot_acked, ids, touched } = row;
        leftovers.borrow_mut().insert("moved_out".into(), Sel { rating: 4, flag: true, reject: false });
        *attrs.borrow_mut() = FolderAttrs { sort: Some("live sort".into()), resume_shot: Some("live photo".into()), panel_min: Some((true, false, 2)) };
        had_file.set(true);
        *baseline.borrow_mut() = "another visit's snapshot".into();
        xmp_journal.borrow_mut().insert("synced".into(), 5);
        *export_manifest.borrow_mut() = Some(BTreeMap::from([("exported.jpg".to_owned(), support::ManifestRec { size: 1, mtime: None })]));
        *tile_plan.borrow_mut() = falcon_decode::tile_number_plan(&["10001_v1_2048", "10002_v1_2048"]);
        assert!(!tile_plan.borrow().is_empty(), "a plan that differs from a new row's");
        drive_asks.set(false);
        *listing_stamps.borrow_mut() = Some(support::ListingStamps::from([(PathBuf::from("listed.jpg"), (1, std::time::UNIX_EPOCH))]));
        *taken_pass.borrow_mut() = Some(support::ActivePass::picked(
            support::TakenPass::start(support::PassInput { dir: PathBuf::new(), shots: Arc::new(Vec::new()), stamps: support::ListingStamps::new(), order_desc: None, write_allowed: false }),
            false,
        ));
        review_load.set(support::ReviewLoad::Loaded);
        rotations.borrow_mut().insert("turned".into(), 1);
        rot_acked.borrow_mut().insert("turned".into(), 1);
        *ids.borrow_mut() = RowIds { landed: true, gone: HashMap::from([(PathBuf::from("left.jpg"), ShotId::fresh())]) };
        touched.set(true);
    }

    /// Every field as a new visit starts it. No `..` here either.
    fn assert_fresh(row: &FolderRow, spelling: &str) {
        let FolderRow { folder: _, spelling: landed, leftovers, attrs, had_file, baseline, photo_review: _, xmp_journal, export_manifest, tile_plan, drive_asks, listing_stamps, taken_pass, review_load, rotations, rot_acked, ids, touched } = row;
        assert_eq!(landed, spelling);
        assert!(leftovers.borrow().is_empty(), "no leftovers of another visit");
        assert_eq!(*attrs.borrow(), FolderAttrs::default(), "no attrs of another visit");
        assert!(!had_file.get(), "no file until a landing finds one");
        assert!(baseline.borrow().is_empty(), "no baseline of another visit");
        assert!(xmp_journal.borrow().is_empty(), "no synced ratings of another folder's names");
        assert!(export_manifest.borrow().is_none(), "no export record of another folder");
        assert!(tile_plan.borrow().is_empty(), "no badge plan of another folder");
        assert!(drive_asks.get(), "a delete asks until a listing has said");
        assert!(listing_stamps.borrow().is_none(), "no listing of another folder to compare with");
        assert!(taken_pass.borrow().is_none(), "no date read of another folder");
        assert_eq!(review_load.get(), support::ReviewLoad::Absent, "no review read of another folder");
        assert!(rotations.borrow().is_empty(), "no turns of another folder's names");
        assert!(rot_acked.borrow().is_empty(), "no acknowledged turns of another folder");
        assert!(!ids.borrow().landed && ids.borrow().gone.is_empty(), "no list landed here yet, and no id of another visit's files");
        assert!(!touched.get(), "nobody has edited a photo of this visit");
    }

    /// A folder change replaces the row, and no field survives it: not into the new folder's row,
    /// and not back into the first folder's when it is opened again.
    ///
    /// FALSIFIER: in `FolderTable::land`, keep the old row for a new spelling (return `self.row()`
    /// unconditionally), build the new row from the old one's fields, or look an earlier visit's
    /// row up by its folder index and bring it back.
    #[test]
    fn a_folder_change_replaces_the_row_and_no_field_survives() {
        let table = FolderTable::new();
        assert_fresh(&table.row(), "");
        let a = table.land_open("A", false);
        assert_fresh(&a, "A");
        fill(&a);
        let b = table.land_open("B", false);
        assert!(!Rc::ptr_eq(&a, &b) && Rc::ptr_eq(&b, &table.row()), "B's row is the open one");
        assert_ne!(a.folder, b.folder);
        assert_fresh(&b, "B");
        assert!(table.row_of(a.folder).is_none(), "A's row went with its visit");
        assert!(table.row_of(b.folder).is_some_and(|row| Rc::ptr_eq(&row, &b)));
        fill(&b);
        let again = table.land_open("A", false);
        assert_eq!(again.folder, a.folder, "the same folder for the session");
        assert!(!Rc::ptr_eq(&again, &a), "and a new visit of it");
        assert_fresh(&again, "A");
        // A reopen that starts afresh (its review file reads now) is a new visit of the same spelling.
        fill(&again);
        let afresh = table.land_open("A", false);
        assert!(!Rc::ptr_eq(&afresh, &again));
        assert_fresh(&afresh, "A");
    }

    /// A same-folder landing keeps the row and what is live in it. What each field then does (the
    /// leftovers replaced, the attrs merged) is `apply_scan`'s, as before.
    ///
    /// FALSIFIER: make `FolderTable::land` start a new row whenever it is called.
    #[test]
    fn a_same_folder_landing_keeps_the_row() {
        let table = FolderTable::new();
        let a = table.land_open("A", false);
        fill(&a);
        let landed = table.land_open("A", true);
        assert!(Rc::ptr_eq(&a, &landed) && Rc::ptr_eq(&a, &table.row()));
        assert_eq!(landed.leftovers.borrow().get("moved_out"), Some(&Sel { rating: 4, flag: true, reject: false }));
        // The row of "no folder open" is a row like any other: a landing with no spelling keeps it.
        let nothing = FolderTable::new();
        let boot = nothing.row();
        assert!(Rc::ptr_eq(&boot, &nothing.land_open("", true)));
    }

    /// A same-folder landing keeps the live attrs over the disk's, field by field; another folder
    /// takes its file's attrs alone, whatever was live for the folder before it.
    ///
    /// FALSIFIER: in `landed_attrs`, return `disk` for a same-folder landing (a sort picked just
    /// before a delete's reread falls back to the file's older one), prefer `disk` in any one field,
    /// or merge `live` into another folder's attrs.
    #[test]
    fn a_same_folder_landing_keeps_the_live_attrs_over_the_disks() {
        let live = FolderAttrs { sort: Some("live sort".into()), resume_shot: None, panel_min: Some((true, true, 1)) };
        let disk = FolderAttrs { sort: Some("disk sort".into()), resume_shot: Some("disk photo".into()), panel_min: Some((false, false, 0)) };
        assert_eq!(
            landed_attrs(true, live.clone(), disk.clone()),
            FolderAttrs { sort: Some("live sort".into()), resume_shot: Some("disk photo".into()), panel_min: Some((true, true, 1)) },
            "live where set, the file's where not"
        );
        assert_eq!(landed_attrs(true, FolderAttrs::default(), disk.clone()), disk, "nothing live: the file's");
        assert_eq!(landed_attrs(true, live.clone(), FolderAttrs::default()), live, "nothing on disk: the live ones stay");
        assert_eq!(landed_attrs(false, live, disk.clone()), disk, "another folder: its file's alone");
    }

    /// N1, the sequence: a folder with photos, then a folder with none, then quit. Nothing is saved
    /// while the empty folder is open (not into it, and never again into the one before it), and the
    /// folder remembered for the next launch is still the one that had photos.
    ///
    /// FALSIFIER: let `save_target` answer for an empty list, or keep the row of the folder that was
    /// left beside the one that opened.
    #[test]
    fn an_empty_folder_after_one_with_photos_is_never_saved_and_the_first_stays_remembered() {
        let table = FolderTable::new();
        assert_eq!(table.row().save_target(0), None, "no folder open");
        assert_eq!(table.row().save_target(3), None, "and no folder to save into, whatever the list");
        let a = table.land_open("A", false);
        assert_eq!(a.save_target(2), Some("A"), "A's review file is A's own");
        let empty = table.land_open("E", false);
        assert_eq!(empty.save_target(0), None, "an empty folder is not saved into");
        assert_eq!(table.row().save_target(0), None, "at the quit");
        assert!(table.row_of(a.folder).is_none(), "and no row of A is left for a save to reach");
    }

    // ── ids at every landing ──

    /// A RAW+JPG pair named `name` in the folder `dir`: known by its JPG.
    fn pair(dir: &str, name: &str) -> Shot {
        Shot {
            id: 0,
            name: name.into(),
            has_raw: true,
            has_jpg: true,
            raw: Some(PathBuf::from(format!("X:/{dir}/{name}.cr3"))),
            jpg: Some(PathBuf::from(format!("X:/{dir}/{name}.jpg"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    fn folder_of(dir: &str, names: &[&str]) -> Vec<Shot> {
        names.iter().map(|name| pair(dir, name)).collect()
    }

    /// A landing as `apply_scan` makes it: the row lands, the list gets its ids against the list
    /// that was live, and both are installed together. Returns the verdict on the list before.
    fn land(table: &FolderTable, live: &mut identity::LiveList, spelling: &str, same_folder: bool, new: Vec<Shot>) -> LandingVerdict {
        let row = table.land(spelling, same_folder, None);
        let (before, before_ids) = live.snapshot();
        let landing = row.land_list((&before, &before_ids), &new);
        live.install(Arc::new(new), landing.index);
        table.open(&row);
        landing.verdict
    }

    /// The id of the photo named `name` in the live list.
    fn id_of(live: &identity::LiveList, name: &str) -> ShotId {
        let at = live.iter().position(|s| s.name == name).unwrap_or_else(|| panic!("{name} is in the list"));
        live.index().id_at(at).expect("every position has an id")
    }

    fn boot() -> (FolderTable, identity::LiveList) {
        let table = FolderTable::new();
        let landing = table.row().land_list((&[], &ShotIndex::default()), &[]);
        (table, identity::LiveList::new(Arc::new(Vec::new()), landing.index))
    }

    /// One file, one id, for the whole visit of its folder: through a re-sort, a take-out, a reread
    /// that finds the file again, a flipped cloud flag, a corrected kind and a changed stamp. And
    /// the list and its ids always agree, position by position.
    ///
    /// FALSIFIER: in `ShotIndex::assign`, key the map by position or by name, add the cloud flag or
    /// the kind to the key, hand out a fresh id whenever `same_photo` fails, or forget a file when
    /// it leaves the list (clear `known` at a landing). In `FolderRow::land_list`, build the ids
    /// from a map of its own.
    #[test]
    fn a_file_keeps_its_id_through_its_folders_visit() {
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["a", "b", "c", "d"]));
        let first: Vec<ShotId> = live.index().ids().collect();
        let (a, b, c, d) = (first[0], first[1], first[2], first[3]);
        assert_eq!(first.iter().collect::<HashSet<_>>().len(), 4, "four files, four ids");
        let agree = |live: &identity::LiveList| {
            for at in 0..live.len() {
                assert_eq!(live.index().position_of(live.index().id_at(at).unwrap()), Some(at), "position {at} and its id point at each other");
            }
            assert_eq!(live.index().len(), live.len());
        };
        agree(&live);

        // A re-sort: the same files in another order.
        let verdict = land(&table, &mut live, "A", true, folder_of("A", &["d", "c", "b", "a"]));
        assert_eq!([id_of(&live, "a"), id_of(&live, "b"), id_of(&live, "c"), id_of(&live, "d")], [a, b, c, d], "no id moved to another file");
        assert_eq!(live.index().position_of(a), Some(3), "and each id finds its file's new place");
        assert_eq!(verdict.of_position(0), Some((3, identity::Landed::Same)), "a, first before, is last now");
        agree(&live);

        // A delete's take-out: b leaves the list. The others keep their ids; b's finds nothing.
        land(&table, &mut live, "A", true, folder_of("A", &["d", "c", "a"]));
        assert_eq!([id_of(&live, "a"), id_of(&live, "c"), id_of(&live, "d")], [a, c, d]);
        assert_eq!(live.index().position_of(b), None, "an id whose file left resolves to nothing");
        assert_eq!(table.row().ids_of_files_away(), 1, "and the row remembers it for the file's return");
        agree(&live);

        // A reread that finds b again (a Recover): its old id, and the verdict knows it was away.
        let verdict = land(&table, &mut live, "A", true, folder_of("A", &["a", "b", "c", "d"]));
        assert_eq!(id_of(&live, "b"), b, "a file that came back within the visit is the file it was");
        assert_eq!(verdict.same(), [Some(3), Some(2), Some(0)], "the three that stayed (d, c, a), by the list before: b had no place in it");
        assert_eq!(table.row().ids_of_files_away(), 0, "nothing is away any more");
        agree(&live);

        // The cloud flag of c flips (a download finished): the same id, and the verdict says Changed,
        // which is exactly where `identity_map` has no answer.
        let mut flipped = folder_of("A", &["a", "b", "c", "d"]);
        flipped[2].cloud_placeholder = true;
        let before = live.snapshot().0;
        let verdict = land(&table, &mut live, "A", true, flipped);
        assert_eq!(id_of(&live, "c"), c, "a file's state is not its identity");
        assert_eq!(verdict.of_position(2), Some((2, identity::Landed::Changed)));
        assert_eq!(photo_open::identity_map(&before, &live)[2], None, "the photo the app calls not the same");
        assert_eq!(verdict.of_position(1), Some((1, identity::Landed::Same)), "its neighbour is untouched");

        // A kind corrected in place, on the live list: the ids are not asked again and stay.
        live.amend(|list| list[0].kind = SrcKind::Png);
        assert_eq!([id_of(&live, "a"), id_of(&live, "c")], [a, c]);
        agree(&live);

        // A changed stamp (the file was saved by another program): stamps are no part of the id.
        // The pixel carry's own test still drops the photo; the id and the verdict do not move.
        let before = live.snapshot().0;
        let verdict = land(&table, &mut live, "A", true, before.to_vec());
        let stamp = |seconds: u64| (1u64, std::time::UNIX_EPOCH + Duration::from_secs(seconds));
        let stamps = |d_jpg: u64| -> support::ListingStamps {
            before.iter().flat_map(|s| s.jpg.iter().chain(s.raw.iter()).cloned())
                .map(|p| { let t = if p.ends_with("d.jpg") { d_jpg } else { 1 }; (p, stamp(t)) }).collect()
        };
        let identity = photo_open::identity_map(&before, &live);
        let unchanged = photo_open::unchanged_map(&before, &identity, &stamps(1), &stamps(2));
        assert_eq!(id_of(&live, "d"), d, "the same file");
        assert_eq!(verdict.of_position(3), Some((3, identity::Landed::Same)), "the same photo");
        assert_eq!((identity[3], unchanged[3]), (Some(3), None), "and its prepared pixels still go, by the stamps");
    }

    /// A pair that lost its finished file is known by another file from then on: a new id, and the
    /// old one resolves to nothing, as `identity_map` has no answer for it. A pair that lost only
    /// its RAW is still known by its JPG: the same id, landed `Changed`.
    ///
    /// FALSIFIER: key the id by the photo's name, or by the RAW when there is one.
    #[test]
    fn a_pair_that_lost_its_finished_file_has_a_new_id() {
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["a", "b", "c"]));
        let (a, b, c) = (id_of(&live, "a"), id_of(&live, "b"), id_of(&live, "c"));
        let before = live.snapshot().0;
        let mut after = before.to_vec();
        (after[0].jpg, after[0].has_jpg) = (None, false); // a: its JPG was deleted
        (after[1].raw, after[1].has_raw) = (None, false); // b: its RAW was deleted
        let verdict = land(&table, &mut live, "A", true, after);
        assert_ne!(id_of(&live, "a"), a, "known by its RAW now: another file, another id");
        assert_eq!(live.index().position_of(a), None);
        assert_eq!(verdict.of_position(0), None, "no successor, as today");
        assert_eq!(id_of(&live, "b"), b, "still known by its JPG");
        assert_eq!(verdict.of_position(1), Some((1, identity::Landed::Changed)), "but no longer the same photo");
        assert_eq!((id_of(&live, "c"), verdict.of_position(2)), (c, Some((2, identity::Landed::Same))));
        assert_eq!(verdict.same(), photo_open::identity_map(&before, &live), "identity_map's relation: only c");
    }

    /// A folder change gives every photo a new id, two rows never share one, and coming back to an
    /// earlier folder gives new ids again: the counter never rewinds, so an id of an earlier visit
    /// can only fail to resolve. The landing into a new row has no predecessor at all, also when it
    /// is a fresh visit of the very same files.
    ///
    /// FALSIFIER: keep the id map outside the row (in the table, by folder index), carry it into the
    /// new row in `FolderTable::land`, or restart `ShotId`'s counter for a new row.
    #[test]
    fn a_folder_change_gives_new_ids_and_two_rows_never_share_one() {
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["one", "two"]));
        let in_a: HashSet<ShotId> = live.index().ids().collect();
        let verdict = land(&table, &mut live, "B", false, folder_of("B", &["one", "two"]));
        let in_b: HashSet<ShotId> = live.index().ids().collect();
        assert!(in_a.is_disjoint(&in_b), "equal names in another folder are other photos");
        assert_eq!(verdict, LandingVerdict::nothing_from(2), "nothing of A is in B");
        let verdict = land(&table, &mut live, "A", false, folder_of("A", &["one", "two"]));
        let again: HashSet<ShotId> = live.index().ids().collect();
        assert!(again.is_disjoint(&in_a) && again.is_disjoint(&in_b), "a new visit of A: new ids, never an old number again");
        assert_eq!(verdict, LandingVerdict::nothing_from(2));
        // A reopen that starts afresh: the same folder, the same files, a new row. Nothing is
        // carried into it today, and the verdict says so although every file is in both lists.
        let verdict = land(&table, &mut live, "A", false, folder_of("A", &["one", "two"]));
        assert_eq!(verdict, LandingVerdict::nothing_from(2), "a fresh visit has no predecessor");
        assert!(live.index().ids().all(|id| !again.contains(&id)));
    }

    /// On a landing that moves, removes, adds and changes photos at once, the verdict's `Same`
    /// photos are `identity_map`'s answer, position for position, and the debug check that holds
    /// this at every landing has teeth.
    ///
    /// FALSIFIER: in `LandingVerdict::of`, drop the `same_photo` test (every survivor `Same`), look
    /// the photo up by its old position, or answer from the row's map (b, away for one landing,
    /// would count as carried). Take the check out of `land_list` and the second half still passes,
    /// so `landings_are_checked_against_identity_map_in_debug_builds` pins the call.
    #[test]
    fn the_verdicts_relation_is_identity_maps() {
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["a", "b", "c", "d", "e"]));
        land(&table, &mut live, "A", true, folder_of("A", &["a", "c", "d", "e"])); // b leaves
        let before = live.snapshot().0;
        let mut new = folder_of("A", &["new", "e", "b", "d", "a"]); // b is back, c left, a file arrived
        new[3].cloud_placeholder = true; // and d's cloud flag flipped
        let verdict = land(&table, &mut live, "A", true, new);
        let identity = photo_open::identity_map(&before, &live);
        assert_eq!(identity, [Some(4), None, None, Some(1)], "a moved, c left, d changed, e moved");
        assert_eq!(verdict.same(), identity);
        assert_eq!(verdict.of_position(2), Some((3, identity::Landed::Changed)), "d is there, and not the same photo");
        assert_eq!(verdict.of_position(1), None, "c is gone");
        // b was known to the row but not in the list before: no entry, so nothing of it is "carried".
        assert_eq!(verdict.same().len(), before.len(), "one answer per photo of the list before, none for b");
    }

    /// The list and its ids are one unit behind the lock: `clone()` on the guard is still the list,
    /// a correction in place is copy-on-write and leaves the ids alone, and only `install` replaces
    /// the list, together with its ids.
    ///
    /// FALSIFIER: derive `Clone` for `LiveList` (every `lock().clone()` in the app would stop being
    /// a list and this stops compiling), give it a `DerefMut`, or let `amend` hand out the `Vec`.
    #[test]
    fn the_list_and_its_ids_are_one_unit_behind_the_lock() {
        let shared = Mutex::new(identity::LiveList::unlanded(folder_of("A", &["a", "b"])));
        let snapshot: Arc<Vec<Shot>> = shared.lock().unwrap().clone();
        let ids: Vec<ShotId> = shared.lock().unwrap().index().ids().collect();
        shared.lock().unwrap().amend(|list| list[1].cloud_placeholder = true);
        assert!(!snapshot[1].cloud_placeholder, "a snapshot a worker holds is not touched");
        assert!(shared.lock().unwrap()[1].cloud_placeholder);
        assert_eq!(shared.lock().unwrap().index().ids().collect::<Vec<_>>(), ids, "the same photos, the same ids");
        let (list, index) = shared.lock().unwrap().snapshot();
        assert_eq!((list.len(), index.len()), (2, 2));
    }

    /// A landing on another folder has two phases: the new row exists and is filled, while the open
    /// row is still the one whose list is live; then it opens, in the stretch that swaps the list.
    /// So a landing that dies in between leaves the old list with the old row, and a save can never
    /// write one folder's list into another folder's file.
    ///
    /// FALSIFIER: make `FolderTable::land` open the row it makes (as it did).
    #[test]
    fn a_new_row_opens_only_with_its_list() {
        let table = FolderTable::new();
        let a = table.land_open("A", false);
        a.leftovers.borrow_mut().insert("of_a".into(), Sel::default());
        let b = table.land("B", false, None);
        assert!(Rc::ptr_eq(&table.row(), &a), "until its list is live, B's row is not the open one");
        assert_eq!(table.row().save_target(3), Some("A"), "a save in between still goes to A, with A's list");
        b.leftovers.borrow_mut().insert("of_b".into(), Sel::default());
        assert!(table.row().leftovers.borrow().contains_key("of_a") && !table.row().leftovers.borrow().contains_key("of_b"));
        drop(b); // the landing died before the stretch: nothing of B is left anywhere
        assert!(Rc::ptr_eq(&table.row(), &a) && table.row_of(a.folder).is_some());
        let b = table.land("B", false, None);
        table.open(&b);
        assert!(Rc::ptr_eq(&table.row(), &b) && table.row_of(a.folder).is_none(), "opened: B's row, and A's is gone");
        table.open(&b);
        assert!(Rc::ptr_eq(&table.row(), &b), "opening the open row changes nothing");
    }

    /// The undo steps a carrying reread keeps are read from the landing's verdict, and they are the
    /// steps `identity_map` kept: a step names its photo by id, so it is untouched by a re-sort and
    /// still finds its photo; the step of a photo that left drops; the step of a photo that is
    /// still there but landed `Changed` (its cloud flag flipped) drops exactly as it did when its
    /// identity was "lost", although its id is still in the list; a group keeps its other members.
    ///
    /// FALSIFIER: in `photo_open::prune_history`, keep every step whose id is still in the list
    /// (`verdict.now().position_of(id).is_some()` in place of `verdict.landed_same(id)`): c's
    /// step survives and this reddens.
    #[test]
    fn a_reread_keeps_the_undo_steps_of_the_photos_that_landed_the_same() {
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["a", "b", "c", "d"]));
        let (old, old_ids) = live.snapshot();
        let id = |at: usize| old_ids.id_at(at).expect("an id for every photo of the list");
        // Each step by where its photo stood when it was made: (stamp, the places it names).
        let made: [(u64, Vec<usize>); 4] = [(1, vec![0]), (2, vec![1]), (3, vec![2]), (4, vec![1, 3])];
        let steps = || {
            let undo = RefCell::new(UndoRedo::default());
            support::push_undo(&undo, 1, id(0), 3, 0); // a
            support::push_undo(&undo, 2, id(1), 3, 0); // b
            support::push_undo(&undo, 3, id(2), 3, 0); // c
            support::push_undo_bulk(&undo, 4, vec![(id(1), 0, 0), (id(3), 0, 0)], "Flag"); // b and d
            undo
        };
        // The reread: b is gone, the rest re-sorted, and c's download finished meanwhile.
        let mut new = folder_of("A", &["d", "c", "a"]);
        new[1].cloud_placeholder = true;
        let row = table.land("A", true, None);
        let (before, before_ids) = live.snapshot();
        let landing = row.land_list((&before, &before_ids), &new);
        assert_eq!(landing.verdict.of_position(2), Some((1, identity::Landed::Changed)), "c is in the list, by its id, and not the same photo");
        let (fast, detail, film, roi) = (FastTier::new(), DetailTier::new(), Film::new(), RoiZoom::new());
        let (rot, meta) = (RotState::new(true), crate::meta::PerShotMeta::new(old.len()));
        let l2 = RefCell::new(L2Store::new(1 << 30, 16 << 30));
        let stamps = support::ListingStamps::new();
        let undo = steps();
        let carry = photo_open::RescanCarry::take_with(&landing.verdict, (&old, &new), (&stamps, &stamps), 0, (&fast, &detail, &film, &roi), &l2, &rot, &undo, (&meta, 1));
        carry.restore((&fast, &detail, &film, &roi), &l2, &rot, &undo, (&meta, 1));
        // Where each step's photo stands in the list that landed, by the step's own id.
        let now = |id: &identity::ShotId| landing.index.position_of(*id).expect("a kept step's photo is in the list");
        let shape = |undo: &RefCell<UndoRedo>| -> Vec<(u64, Vec<usize>)> {
            undo.borrow().undo.iter().map(|act| (act.seq, match &act.entry {
                UndoEntry::Cull { id, .. } | UndoEntry::Rot { id, .. } => vec![now(id)],
                UndoEntry::Bulk { edits, .. } => edits.iter().map(|e| now(&e.0)).collect(),
                UndoEntry::BulkRot { turns } => turns.iter().map(|t| now(&t.1)).collect(),
            })).collect()
        };
        assert_eq!(shape(&undo), [(1, vec![2]), (4, vec![0])], "a's step finds a at its new place; b's and c's gone; the group down to d");
        // The entries themselves were not touched: a's is the entry that was pushed, id and all.
        assert!(matches!(undo.borrow().undo[0].entry, UndoEntry::Cull { id: kept, rating: 3, mark: 0 } if kept == id(0)), "no remap: the step still holds a's id");
        // …which is today's rule, asked of `identity_map` itself: a step is kept for exactly the
        // photos it maps, and its photo stands where it maps them.
        let identity = photo_open::identity_map(&old, &new);
        let by_identity: Vec<(u64, Vec<usize>)> = made.iter()
            .map(|(seq, places)| (*seq, places.iter().filter_map(|&at| identity[at]).collect::<Vec<usize>>()))
            .filter(|(_, places)| !places.is_empty())
            .collect();
        assert_eq!(shape(&undo), by_identity);
        // A landing the rules refuse to carry keeps no step, whatever the ids say: the stack is
        // wiped at every landing and only a carry puts steps back.
        assert!(!photo_open::rescan_carries(0, true, true, false) && !photo_open::rescan_carries(0, false, false, false) && !photo_open::rescan_carries(7, false, true, false) && !photo_open::rescan_carries(0, false, true, true), "an explicit reopen, another folder, an open, a Recover during Apply");
    }

    /// What a carrying reread keeps of the work prepared for each photo, in the stores that are
    /// keyed by the photo's id: the thumbnail, its blur source and its trimmed-mip note, the two
    /// gamuts and the source size; the fast preview, the sharp frame and its place in that tier's
    /// order, the RAM frame, the two rotation bases, and (with the kept view) the zoom tile.
    /// Through the landing's real pieces: a row's ids and verdict, the list's install, the swap's
    /// own clears, the carry.
    ///
    /// The landing re-sorts the list, loses b, finds c's cloud flag flipped and finds that another
    /// program saved d. So: a and e keep everything, and each entry is found at its photo's NEW
    /// place while it still sits under the id the photo had before (nothing was re-keyed); b's is
    /// gone with b; c's is gone although c's id is still in the list (the verdict says `Changed`);
    /// d's is gone although d landed `Same` (its stamp changed). And a landing that carries nothing
    /// keeps nothing, with every id still in the list.
    ///
    /// FALSIFIER: in `photo_open::kept_by_id`, answer "the id is in the new list"
    /// (`now.position_of(id).is_some()`): c's and d's work stays. Or drop a store's `extend_ids`
    /// from `PreparedWork::restore`, or one of the swap's clears before it.
    #[test]
    fn a_reread_keeps_prepared_work_under_the_ids_of_the_photos_that_stayed_unchanged() {
        use crate::identity::AtPlace;
        use falcon_color::Gamut;
        let (table, mut live) = boot();
        land(&table, &mut live, "A", false, folder_of("A", &["a", "b", "c", "d", "e"]));
        let (old, old_ids) = live.snapshot();
        let (fast, detail, film, roi) = (FastTier::new(), DetailTier::new(), Film::new(), RoiZoom::new());
        let (rot, meta) = (RotState::new(true), crate::meta::PerShotMeta::new(old.len()));
        let l2 = RefCell::new(L2Store::new(1 << 30, 16 << 30));
        let undo = RefCell::new(UndoRedo::default());
        let caches = (&fast, &detail, &film, &roi);
        // Each photo's work is marked with the place it had when it was made (a = 0 … e = 4).
        let gamut_of = |p: usize| [Gamut::Srgb, Gamut::DisplayP3, Gamut::AdobeRgb, Gamut::Rec2020, Gamut::Custom][p];
        let fill = |gen: u64, photos: usize| {
            for p in 0..photos {
                film.thumbs.borrow_mut().insert(p, (slint::Image::default(), p as u64));
                film.frost.lock().unwrap().insert_at(p, (Arc::from([p as u8; 4]), 1, 1, gamut_of(p)));
                film.mipless.borrow_mut().insert(p);
                meta.shot_gamut.borrow_mut().insert(p, gamut_of(p));
                meta.file_gamuts.note_at(gen, p, gamut_of(p));
                roi.src.borrow_mut().insert(p, (p as u32 + 1, 1));
                fast.cache.borrow_mut().insert(p, tick::FastEntry { rendition: Default::default(), img: slint::Image::default(), w: 1, h: 1, blur: Arc::from([p as u8; 4]), bw: 1, bh: 1, dim: 2048, turns: p as u8 });
                detail.cache.borrow_mut().insert(p, (slint::Image::default(), p as u32 + 1, 1));
                detail.order.borrow_mut().push_back(p);
                l2.borrow_mut().insert(p, L2Entry { rendition: Default::default(), rgba: Arc::from([p as u8; 4]), w: 1, h: 1, blur: Arc::from([]), bw: 0, bh: 0, dim: 2048, gamut: gamut_of(p), master: false, epoch: 0 }, p, &|_| false);
                rot.base.borrow_mut().insert(p, p as u8);
                rot.base_raw.borrow_mut().insert(p, p as u8 + 1);
                roi.tiles.borrow_mut().push(RoiTile { format: Default::default(), timing: None, id: identity::live_id(p).expect("a photo at this place"), u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: p as u32 + 1, img: slint::Image::default(), bytes: 4, turns: 0 });
            }
        };
        fill(1, old.len());
        // What is kept for the photo at `place` now, by the mark each store holds: `None` if a
        // store holds nothing there. All six stores must agree.
        let kept_at = |gen: u64, place: usize| -> Option<usize> {
            let thumb = film.thumbs.borrow().get(&place).map(|(_, mark)| *mark as usize);
            let frost = film.frost.lock().unwrap().get_at(place).map(|mip| usize::from(mip.0[0]));
            let note = film.mipless.borrow().contains(&place).then_some(());
            let frame = meta.shot_gamut.borrow().get(&place).copied();
            let file = meta.file_gamuts.get_at(gen, place);
            let size = roi.src.borrow().get(&place).map(|(w, _)| *w as usize - 1);
            assert_eq!((thumb, frost, size), (thumb, thumb, thumb), "place {place}: the pictures and the size are the same photo's");
            assert_eq!((note.is_some(), frame, file), (thumb.is_some(), thumb.map(gamut_of), thumb.map(gamut_of)), "place {place}: and so are the note and the gamuts");
            // The pixel tiers.
            let preview = fast.cache.borrow().get(&place).map(|e| usize::from(e.turns));
            let sharp = detail.cache.borrow().get(&place).map(|(_, w, _)| *w as usize - 1);
            let ram = l2.borrow().get(place, 0).map(|e| usize::from(e.rgba[0]));
            let base = rot.base.borrow().get(&place).map(|b| usize::from(*b));
            assert_eq!((preview, sharp, ram, base), (thumb, thumb, thumb, thumb), "place {place}: preview, sharp frame, RAM and finished rotation base");
            thumb
        };
        assert_eq!((0..5).map(|p| kept_at(1, p)).collect::<Vec<_>>(), [Some(0), Some(1), Some(2), Some(3), Some(4)], "premise: every photo has its work");

        // The reread.
        let mut new = folder_of("A", &["e", "d", "c", "a"]);
        new[2].cloud_placeholder = true;
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        let stamps = |list: &[Shot]| -> support::ListingStamps {
            list.iter().flat_map(|s| s.jpg.iter().chain(s.raw.iter())).map(|file| (file.clone(), (4u64, t0))).collect()
        };
        let (previous, mut listed) = (stamps(&old), stamps(&new));
        listed.insert(new[1].jpg.clone().expect("d's JPG"), (5, t0 + std::time::Duration::from_secs(60)));
        let row = table.land("A", true, None);
        let landing = row.land_list((&old, &old_ids), &new);
        assert_eq!(landing.verdict.of_position(2), Some((2, identity::Landed::Changed)), "premise: c is listed, by its id, and is not the same photo");
        assert_eq!(landing.verdict.of_position(3), Some((1, identity::Landed::Same)), "premise: d is the same photo, with a newer file");
        // The person is on a, which lands fourth: the landing is the photo on screen, so the view is kept.
        let carry = photo_open::RescanCarry::take_with(&landing.verdict, (&old, &new), (&previous, &listed), 3, caches, &l2, &rot, &undo, (&meta, 1));
        let kept_view = carry.keep_view(2.0, (0.0, 0.0), 0, photo_open::CompareLanding::Off, &roi.tiles.borrow()).expect("the photo on screen stayed");
        let swap = |new: &[Shot], index: &Arc<ShotIndex>, live: &mut identity::LiveList, gen: u64| {
            live.install(Arc::new(new.to_vec()), index.clone());
            meta.on_folder_swap(gen, new.len(), new);
            crate::drop_developed_caches(&fast.cache, &detail, &roi, &l2);
            fast.on_folder_swap();
            detail.on_folder_swap();
            roi.on_folder_swap();
            film.on_folder_swap();
            rot.clear_indexed();
        };
        swap(&new, &landing.index, &mut live, 2);
        assert_eq!((0..4).map(|p| kept_at(2, p)).collect::<Vec<_>>(), [None; 4], "the swap's clears empty every store, whatever ids are still listed");
        carry.restore(caches, &l2, &rot, &undo, (&meta, 2));
        kept_view.restore_tiles_for_test(&roi);
        assert_eq!(rot.base_raw.borrow().get(&1), Some(&4), "d's RAW kept its own orientation when only its finished file changed");
        assert_eq!((0..4).map(|p| kept_at(2, p)).collect::<Vec<_>>(), [Some(4), None, None, Some(0)], "e and a keep theirs, at their new places; d (saved elsewhere) and c (no longer the same photo) do not");
        assert_eq!((fast.cache.borrow().len(), detail.cache.borrow().len(), detail.order.borrow().len(), l2.borrow().len(), rot.base.borrow().len(), rot.base_raw.borrow().len()), (2, 2, 2, 2, 2, 3));
        assert_eq!(detail.order.borrow().places(), [0, 3], "the sharp frames' order: farthest from the landing (a, fourth) first, by place");
        // The zoom tiles come back with the kept view: a's and e's, each still its own photo's.
        let mut tiles: Vec<(Option<usize>, u32)> = roi.kept_tiles.borrow().iter().map(|t| (identity::live_position(t.id), t.src_long)).collect();
        tiles.sort_unstable();
        assert_eq!(tiles, [(Some(0), 5), (Some(3), 1)], "e's tile (made at place 4) and a's (made at place 0), found at their photos' new places");
        assert_eq!((film.thumbs.borrow().len(), film.frost.lock().unwrap().len(), film.mipless.borrow().len(), meta.shot_gamut.borrow().len(), meta.file_gamuts.snapshot(2).len(), roi.src.borrow().len()), (2, 2, 2, 2, 2, 2), "and nothing else is left in any store");
        // Nothing was re-keyed: a's and e's entries sit under the ids those photos had before.
        let (a, c, e) = (old_ids.id_at(0).expect("a"), old_ids.id_at(2).expect("c"), old_ids.id_at(4).expect("e"));
        assert_eq!((film.thumbs.borrow().get_id(a).map(|t| t.1), film.thumbs.borrow().get_id(e).map(|t| t.1)), (Some(0), Some(4)));
        assert!(film.frost.lock().unwrap().contains_key(&a) && roi.src.borrow().get_id(e).is_some() && meta.shot_gamut.borrow().get_id(a).is_some());
        assert!(rot.base.borrow().get_id(a).is_some() && rot.base_raw.borrow().get_id(e).is_some() && roi.kept_tiles.borrow().iter().any(|t| t.id == a));
        assert_eq!((landing.index.position_of(c), film.thumbs.borrow().get_id(c).is_some()), (Some(2), false), "c's id is in the list, and nothing is kept for it");

        // A landing that carries nothing (a reopen, another folder, Apply running): the same list
        // again, every id still listed, and the swap's clears are all there is.
        fill(2, new.len());
        let again = table.land("A", true, None).land_list((&new, &landing.index), &new);
        assert!((0..4).all(|p| again.index.id_at(p) == landing.index.id_at(p)), "premise: every photo keeps its id");
        swap(&new, &again.index, &mut live, 3);
        assert_eq!((0..4).map(|p| kept_at(3, p)).collect::<Vec<_>>(), [None; 4], "no carry was taken, so nothing stays");
        assert!(roi.tiles.borrow().is_empty() && roi.kept_tiles.borrow().is_empty(), "nor a tile");
    }

    /// Rows beside the open one. With none, the table is what it was: one row, and a folder change
    /// ends the row that was open. A row kept beside lives through folder changes of the photo
    /// view, which still end the open row and only it; a folder has one row, whoever asks; and a
    /// row beside ends only when it is ended.
    ///
    /// FALSIFIER (run): let `open` clear every row, as it did (`rows.clear();`): B's row is gone
    /// after the first folder change. Or let `open` leave the row that was open in the table
    /// (drop its `rows.remove`): A's row is still found after A was left.
    #[test]
    fn rows_beside_the_open_one_outlive_a_folder_change_and_the_open_row_still_ends() {
        // No row beside: exactly the one-row table.
        let table = FolderTable::new();
        let a = table.land_open("A", false);
        assert!(table.beside().is_empty());
        let c = table.land_open("C", false);
        assert!(table.row_of(a.folder).is_none() && Rc::ptr_eq(&table.row(), &c) && table.beside().is_empty(), "A's visit ended with its row");

        // B is kept beside while the photo view goes from C to D and back to C.
        let b = table.keep_beside("B");
        b.touched.set(true);
        assert!(Rc::ptr_eq(&table.keep_beside("B"), &b), "asked again: the row B has");
        assert!(Rc::ptr_eq(&table.keep_beside("C"), &c), "the open folder's row is its one row");
        assert_eq!(table.beside().len(), 1);
        let d = table.land_open("D", false);
        assert!(table.row_of(c.folder).is_none(), "the row that was open ended");
        assert!(table.row_of(b.folder).is_some_and(|row| Rc::ptr_eq(&row, &b)) && b.touched.get(), "B's row is the row it was, with what was in it");
        let c_again = table.land_open("C", false);
        assert!(!Rc::ptr_eq(&c_again, &c) && table.row_of(d.folder).is_none(), "a new visit of C: a new row, and D's ended");
        assert!(table.beside().len() == 1 && Rc::ptr_eq(&table.beside()[0], &b));
        // A same-folder landing changes nothing.
        let same = table.land("C", true, None);
        table.open(&same);
        assert!(Rc::ptr_eq(&same, &c_again) && table.beside().len() == 1);

        // Ended only when it is ended; the open row never this way.
        assert!(table.end_beside(c_again.folder).is_none() && Rc::ptr_eq(&table.row(), &c_again), "the open row is ended by a landing alone");
        assert!(table.end_beside(b.folder).is_some_and(|row| Rc::ptr_eq(&row, &b)));
        assert!(table.row_of(b.folder).is_none() && table.beside().is_empty() && table.end_beside(b.folder).is_none());
        // A folder with a row beside is opened in the photo view: the landing's new row is its row.
        let e_beside = table.keep_beside("E");
        let e = table.land_open("E", false);
        assert!(!Rc::ptr_eq(&e, &e_beside) && table.row_of(e.folder).is_some_and(|row| Rc::ptr_eq(&row, &e)) && table.beside().is_empty());
    }

    /// The table lands a list of two folders' photos (the same file names in both). Each photo
    /// gets one id and keeps it through a regroup that interleaves the folders; the list says
    /// whose each photo is; the stars and marks follow each photo by its name IN ITS FOLDER. A
    /// file that leaves is remembered by its own folder's row and gets its id back from there, and
    /// when a row beside ends, its memory ends with it and the other row's does not.
    ///
    /// FALSIFIER (run): in `FolderTable::land_list`, remember what left in the open row
    /// (`Some(self.row())` in place of the photo's own folder's row): B's row remembers nothing.
    /// Or take a returning file's id from the open row's memory: B's photo comes back with a new
    /// id. Or let `support::carry_review_by_key` map names without their folder
    /// (`selection_map` and `apply_selection` over the whole list): A's values land on B's photos.
    #[test]
    fn the_table_lands_a_list_of_two_folders_and_each_row_remembers_its_own_files() {
        use crate::identity::{Landed, ListFolders};
        let (table, mut live) = boot();
        let row_a = table.land_open("A", false);
        let row_b = table.keep_beside("B");
        let (a, b) = (row_a.folder, row_b.folder);
        let named = |list: &[(&str, &str)]| -> (Vec<Shot>, Vec<FolderIx>) {
            (list.iter().map(|(dir, name)| pair(dir, name)).collect(), list.iter().map(|(dir, _)| if *dir == "A" { a } else { b }).collect())
        };
        let land = |live: &mut identity::LiveList, list: &[(&str, &str)]| -> (Landing, Vec<Shot>) {
            let (new, owners) = named(list);
            let (before, before_ids) = live.snapshot();
            let landing = table.land_list((&before, &before_ids), &new, &owners);
            live.install(Arc::new(new.clone()), landing.index.clone());
            (landing, new)
        };
        // The first list: A's two, then B's two.
        let (first, first_list) = land(&mut live, &[("A", "one"), ("A", "two"), ("B", "one"), ("B", "two")]);
        let id = |index: &ShotIndex, place: usize| index.id_at(place).expect("an id for every photo");
        let (a_one, a_two, b_one, b_two) = (id(&first.index, 0), id(&first.index, 1), id(&first.index, 2), id(&first.index, 3));
        assert_eq!(HashSet::from([a_one, a_two, b_one, b_two]).len(), 4, "four files, four ids, though two names");
        assert_eq!((0..4).map(|p| first.index.folder_at(p)).collect::<Vec<_>>(), [Some(a), Some(a), Some(b), Some(b)]);
        // A regroup that interleaves the two folders: nothing is re-read, every photo is itself.
        let (regrouped, regrouped_list) = land(&mut live, &[("B", "one"), ("A", "one"), ("B", "two"), ("A", "two")]);
        assert_eq!((0..4).map(|p| id(&regrouped.index, p)).collect::<Vec<_>>(), [b_one, a_one, b_two, a_two], "each photo keeps its id");
        assert_eq!((0..4).map(|p| regrouped.index.folder_at(p)).collect::<Vec<_>>(), [Some(b), Some(a), Some(b), Some(a)], "and its folder");
        assert_eq!((0..4).map(|p| regrouped.verdict.of_position(p)).collect::<Vec<_>>(),
            [Some((1, Landed::Same)), Some((3, Landed::Same)), Some((0, Landed::Same)), Some((2, Landed::Same))], "the verdict, by the list before");
        assert_eq!((row_a.ids_of_files_away(), row_b.ids_of_files_away()), (0, 0));
        // The stars and marks of the first list, carried onto the regrouped one by name in folder.
        let (ratings, marks) = support::carry_review_by_key(
            (&first_list, &first.index.folders(), &[1, 2, 3, 4], &[MARK_FLAG, 0, MARK_REJECT, 0]),
            (&regrouped_list, &regrouped.index.folders()),
        );
        assert_eq!((ratings, marks), (vec![3, 1, 4, 2], vec![MARK_REJECT, MARK_FLAG, 0, 0]), "B's one and A's one each keep their own");
        // One list's own folders, for the code that walks it by name.
        assert!(matches!(regrouped.index.folders(), ListFolders::Each(folders) if folders == [b, a, b, a]));

        // A's two and B's two leave: each is remembered by its own folder's row.
        let (fewer, _) = land(&mut live, &[("B", "one"), ("A", "one")]);
        assert_eq!((id(&fewer.index, 0), id(&fewer.index, 1)), (b_one, a_one));
        assert_eq!((row_a.ids_of_files_away(), row_b.ids_of_files_away()), (1, 1), "one file away in each row's own memory");
        // They come back: the ids they had, from those memories.
        let (back, _) = land(&mut live, &[("A", "one"), ("A", "two"), ("B", "one"), ("B", "two")]);
        assert_eq!((0..4).map(|p| id(&back.index, p)).collect::<Vec<_>>(), [a_one, a_two, b_one, b_two], "within its row's visit a file is the file it was");
        assert_eq!((row_a.ids_of_files_away(), row_b.ids_of_files_away()), (0, 0));

        // Both leave again, and B's row ends while its file is away: B's memory ends with it.
        land(&mut live, &[("B", "one"), ("A", "one")]);
        land(&mut live, &[("A", "one")]);
        assert!(table.end_beside(b).is_some_and(|ended| ended.ids_of_files_away() == 2), "B's row took what it remembered with it");
        let row_b_again = table.keep_beside("B");
        let (later, _) = land(&mut live, &[("A", "one"), ("A", "two"), ("B", "one"), ("B", "two")]);
        assert_eq!((id(&later.index, 0), id(&later.index, 1)), (a_one, a_two), "A's row lived on: its files are the files they were");
        assert!(![a_one, a_two, b_one, b_two].contains(&id(&later.index, 2)) && ![a_one, a_two, b_one, b_two].contains(&id(&later.index, 3)), "a new row for B: new ids");
        assert!(!Rc::ptr_eq(&row_b_again, &row_b) && later.index.folder_at(3) == Some(row_b_again.folder));
    }
}

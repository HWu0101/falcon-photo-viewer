//! The folder's review file: `SelectionFile` and `Sel`, reading it (the conversion ladder from the legacy name, the
//! `.part` protocol, the size cap), applying it to the shots and carrying review across a rescan. Also the small file
//! helpers `is_safe_dir` and `claim_new`, and the names of the Picks and Export folders.
use super::*;

pub(crate) const SELECTION_FILE: &str = "falcon_review_data.json";
/// v0.8.130 (W2-5, design section 11A): the PRE-RENAME name. Read by the one-shot silent
/// conversion below and by nothing else -- a folder culled by v0.8.129 or earlier carries this,
/// and the first open under this build renames it. NEVER written.
pub(crate) const LEGACY_SELECTION_FILE: &str = "falcon_selection.json";
/// The copy destination and the Library walk share the Picks folder's spelling.
pub(crate) use falcon_decode::dir_class::PICKS_SUBFOLDER;
/// Destination for newly encoded exports; historical paths remain stored in manifests/events.
pub(crate) const EXPORT_SUBFOLDER: &str = "export";

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}
pub(crate) fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Sel {
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub(crate) rating: u8, // 0..=5 stars
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) flag: bool, // "pick" — copied to the editing subfolder
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) reject: bool, // marked for culling — moved to the reject subfolder
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct SelectionFile {
    #[serde(rename = "_comment", default, skip_serializing_if = "String::is_empty")]
    pub(crate) comment: String,
    #[serde(default = "sel_version")]
    pub(crate) version: u32,
    // (v0.3.61: the resume-at-last-shot memory moved OUT of the folder JSON into Falcon's own
    // settings — see Settings.last_viewed — so a folder stays clean until actually culled. An old
    // selection JSON's leftover `last_viewed` key is silently ignored on load.)
    #[serde(default)]
    pub(crate) photos: BTreeMap<String, Sel>,
    // v0.8.0 (1b): manual DISPLAY-rotation deltas, keyed by file name → clockwise quarter-turns
    // (1..=3; 0 is never stored). Separate from `photos` (a rotation isn't a cull decision) and
    // hand-editable. Missing on old JSONs ⇒ empty (serde default) so they load clean.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) rotations: BTreeMap<String, u8>,
    // v0.8.49: OPTIONAL folder attributes — the per-folder sort spec ("taken.desc") + resume shot
    // name, for folders that ALREADY carry this file (owner rule 3: such folders keep these HERE and
    // consume no settings-MRU cap slot; the file is NEVER created for attrs alone — save_selection's
    // skip rule is unchanged). Absent on old files ⇒ None (serde default). FORWARD-COMPAT NOTE: an
    // OLDER Falcon rewriting this file DROPS these keys (serde ignores unknown fields on load and
    // rebuilds the whole struct on save) — acceptable loss: sort/resume degrade to the settings
    // defaults; cull state is untouched. NOTE `resume_shot` is a NEW key — deliberately NOT the
    // legacy `last_viewed` key that v0.3.61 retired (old builds ignore both identically).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resume_shot: Option<String>,
    // v0.8.89: OPTIONAL per-folder floating-panel min-state (owner feature) — whether the EXIF/info
    // panel and the RAW/develop panel were left MINIMIZED. Same forward/backward-compat contract as
    // `sort`/`resume_shot` above: absent on old files ⇒ None (serde default → default un-minimized);
    // skip-when-None keeps a folder that never recorded them BYTE-IDENTICAL; an OLDER Falcon rewriting
    // this file drops the keys (no `deny_unknown_fields` — see the note above), degrading to the app's
    // default state (harmless, cull state untouched). Hand-editable booleans (readable on purpose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) info_min: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) raw_min: Option<bool>,
    // v0.8.138 (X3): OPTIONAL per-folder INFO-PANEL VIEW — 0 simple / 1 standard / 2 full, so a
    // folder reopens in the exact view it was left in rather than merely un-minimised.
    //
    // A NEW KEY, WHICH IS THE ENTIRE BACKWARD-COMPATIBILITY ARGUMENT ON THIS SIDE. `info_min` and
    // `raw_min` keep their names, their types and their meanings untouched; a file written by any
    // Falcon from v0.8.89 to v0.8.137 simply lacks this key, reads None, and resolves to STANDARD —
    // which is the view those releases were actually in whenever the panel was up, because the old
    // `exif-expanded` bool was born false and was never persisted at all. So an old record keeps its
    // old meaning by construction, with no migration and no byte rewritten. Same skip-when-None and
    // same older-Falcon-drops-it contract as the two keys above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) info_view: Option<i32>,
}

/// v0.8.49: the CURRENT folder's json-resident attributes, live in memory (the folder's row: `folder_table::FolderRow::attrs`).
/// Written into falcon_review_data.json by every selection save; read at folder open. For folders
/// WITHOUT the json these stay None and the capped settings MRUs carry the memory instead.
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct FolderAttrs {
    pub(crate) sort: Option<String>,        // encoded sort spec (encode_sort_spec)
    pub(crate) resume_shot: Option<String>, // last-viewed shot NAME (the resume ask's target)
    // v0.8.89: the two floating-panel minimized states (info-min, raw-min). None = never recorded for
    // this folder → the live (session-carried) min-state is left untouched on open. Journal folders keep
    // it here (→ SelectionFile.info_min/raw_min); other folders carry it in Settings.panel_folders.
    // v0.8.138 (X3): + the INFO VIEW as a third element (0 simple / 1 standard / 2 full →
    // SelectionFile.info_view, or char 2 of the settings-MRU token). The tuple is widened rather
    // than a fourth field added because these three ARE one remembered layout: they are resolved
    // together, applied together at a folder open, and compared as a unit by the recorder — a
    // separate field would be a second thing to keep in step for no gain.
    pub(crate) panel_min: Option<(bool, bool, i32)>,
}
// The work a review save does on the thread that asks for it, for the rows that count it: how many photos of the
// list it looked at, and how many bytes of text it made there.
#[cfg(test)]
thread_local! { static SAVE_WORK: Cell<(usize, usize)> = const { Cell::new((0, 0)) }; }
#[cfg(test)]
pub(crate) fn save_work() -> (usize, usize) { SAVE_WORK.with(|w| w.get()) }
#[cfg(test)]
pub(crate) fn save_work_reset() { SAVE_WORK.with(|w| w.set((0, 0))) }
/// Count `photos` looked at and `text` bytes made by a save, on this thread (the units' counters; nothing in the app).
#[inline]
pub(crate) fn note_save_work(photos: usize, text: usize) {
    #[cfg(test)]
    SAVE_WORK.with(|w| w.set((w.get().0 + photos, w.get().1 + text)));
    #[cfg(not(test))]
    let _ = (photos, text);
}
pub(crate) fn sel_version() -> u32 {
    1
}
/// [`selection_dirty_json`] where the interface thread builds it today, to compare with the last save or to set the
/// point of comparison: one of the tripwire's exceptions (`ui_thread::allowed`), named by its caller's line.
#[track_caller]
pub(crate) fn selection_dirty_json_on_ui(photos: &BTreeMap<String, Sel>, rotations: &BTreeMap<String, u8>, attrs: &FolderAttrs) -> String {
    crate::ui_thread::allowed("the review file's text is built on the interface thread to compare with the last save", 8, || selection_dirty_json(photos, rotations, attrs))
}

/// A folder's review state as one comparison TEXT: the cull map, the rotation deltas and the folder's attrs
/// serialized together, so a change of any of them reads as a change. It is the form a baseline has when it came from
/// a read ([`Baseline::Text`]: a landing at boot, a session's first edit, a return check); a save compares its
/// snapshot against it once ([`Baseline::holds`]) and keeps the snapshot from then on, so the saves that run while a
/// person works make no text. Serialized BY REFERENCE (no map clone).
#[track_caller] // the tripwire names the line that asked (`ui_thread::forbid`)
pub(crate) fn selection_dirty_json(
    photos: &BTreeMap<String, Sel>,
    rotations: &BTreeMap<String, u8>,
    attrs: &FolderAttrs, // v0.8.49: sort/resume attrs ride the same dirty subject → attr edits flush too
) -> String {
    let _on_ui = crate::ui_thread::forbid("building a review file's text");
    #[derive(serde::Serialize)]
    struct Dirty<'a> {
        photos: &'a BTreeMap<String, Sel>,
        rotations: &'a BTreeMap<String, u8>,
        sort: &'a Option<String>,
        resume_shot: &'a Option<String>,
        // v0.8.89: the panel min-state rides the SAME dirty subject, so once a flush RUNS the string
        // diff sees a journal folder's panel toggle. v0.8.90 (audit fix): the diff alone never TRIGGERS
        // a flush — the quiescence/periodic gates fire on `sel_gen`, which the panel-min recorder now
        // bumps itself (record_panel_min_toggle); pre-v0.8.90 a panel-only toggle waited for the ~15 s
        // backstop despite this comment's old claim that the existing cadence covered it.
        // v0.8.138 (X3): the tuple carries the info VIEW too, so a view-only change (standard →
        // simple, nothing else touched) trips this diff exactly like a min-only one always has.
        panel_min: Option<(bool, bool, i32)>,
    }
    let text = serde_json::to_string_pretty(&Dirty {
        photos,
        rotations,
        sort: &attrs.sort,
        resume_shot: &attrs.resume_shot,
        panel_min: attrs.panel_min,
    })
    .unwrap_or_default();
    note_save_work(0, text.len());
    text
}
/// WHAT A FOLDER'S NEXT SAVE IS COMPARED WITH (`folder_table::FolderRow::baseline`): the state this visit last loaded
/// or handed to the writer. A comparison point, never proof of a write on disk.
///
/// Two forms of the same thing. A save that the writer accepts leaves the SNAPSHOT itself, so the next save compares
/// data with data and makes no text. A landing or a session that only read a state may leave its comparison TEXT
/// ([`selection_dirty_json`]); a save compares against that by making the text once, and keeps the snapshot from
/// then on. The empty text is "nothing is known to be saved": it equals no snapshot, so every save is owed
/// ([`adopted_baseline_stays_dirty`]).
#[derive(Clone, Debug)]
pub(crate) enum Baseline {
    Text(String),
    Snapshot(Arc<crate::review_peek::ReviewSnapshot>),
}

impl Default for Baseline {
    fn default() -> Self {
        Baseline::Text(String::new())
    }
}

impl From<String> for Baseline {
    fn from(text: String) -> Self {
        Baseline::Text(text)
    }
}

impl From<&str> for Baseline {
    fn from(text: &str) -> Self {
        Baseline::Text(text.to_owned())
    }
}

impl From<Arc<crate::review_peek::ReviewSnapshot>> for Baseline {
    fn from(snapshot: Arc<crate::review_peek::ReviewSnapshot>) -> Self {
        Baseline::Snapshot(snapshot)
    }
}

impl Baseline {
    /// Nothing is known to be saved: every save is owed.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Baseline::Text(text) if text.is_empty())
    }

    /// Back to "nothing is known to be saved".
    pub(crate) fn clear(&mut self) {
        *self = Baseline::default();
    }

    /// Is `snapshot` the state this baseline stands for? Data against data for a kept snapshot (two snapshots are
    /// equal exactly when their comparison texts are: the text writes every field of each); for a text, the
    /// snapshot's text against it. That text is made here, on the interface thread, once after each baseline that
    /// came from a read: the tripwire's exception for the comparison text ([`selection_dirty_json_on_ui`]).
    pub(crate) fn holds(&self, snapshot: &crate::review_peek::ReviewSnapshot) -> bool {
        match self {
            Baseline::Snapshot(kept) => **kept == *snapshot,
            Baseline::Text(text) => !text.is_empty() && *text == selection_dirty_json_on_ui(&snapshot.photos, &snapshot.rotations, &snapshot.attrs),
        }
    }

    /// The comparison text of this baseline, made if it is a snapshot (the units' comparisons).
    fn text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Baseline::Text(text) => text.as_str().into(),
            Baseline::Snapshot(kept) => selection_dirty_json(&kept.photos, &kept.rotations, &kept.attrs).into(),
        }
    }
}

impl PartialEq for Baseline {
    fn eq(&self, other: &Baseline) -> bool {
        match (self, other) {
            (Baseline::Snapshot(a), Baseline::Snapshot(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => self.text() == other.text(),
        }
    }
}

impl PartialEq<String> for Baseline {
    fn eq(&self, text: &String) -> bool {
        self.text() == text.as_str()
    }
}

pub(crate) fn sel_comment() -> String {
    // v0.8.130 (W2-5, spec R-F): rewritten WHOLE, not pattern-replaced -- the old body was a
    // raw-string continuation and the word "selections" in it meant the cull state, which in the
    // new vocabulary is what "review data" means; "selection" now belongs to the transient set.
    "Falcon review data. rating = 0-5 stars; flag = picked for editing (copied to ./Picks); \
     reject = marked for cull (moved to ./Rejected). Keyed by file name; safe to view/edit by hand."
        .to_string()
}

/// One photo's entry of the review file from its stars and marks in memory: the stars held to 0..=5, the two marks.
/// All-default (`Sel::default()`) for a photo the file does not list.
pub(crate) fn sel_of(rating: i32, mark: u8) -> Sel {
    Sel { rating: rating.clamp(0, 5) as u8, flag: mark & MARK_FLAG != 0, reject: mark & MARK_REJECT != 0 }
}

/// Build the on-disk selection map from the in-memory rating + mark vectors, omitting any
/// photo whose state is all-default (so the file lists only photos the user actually touched).
///
/// THE BARE NAME IS ONE FOLDER'S. This map is a folder's review file as it is in memory, keyed by
/// file name alone, exactly as on disk. So it is only ever built for ONE folder's photos: this form
/// for a list that is one folder's listing (a scan's own, in the open worker and the sort), and
/// [`selection_map_of`] for the photos of one folder inside the list on screen. Nothing merges two
/// folders' names into one map.
pub(crate) fn selection_map(shots: &[Shot], rv: &[i32], mv: &[u8]) -> BTreeMap<String, Sel> {
    selection_map_where(shots, rv, mv, |_| true)
}

/// [`selection_map`] for the photos of `folder` in a list that may hold other folders' too:
/// `folders` says which folder each photo is in, and only this folder's go into its map. The key of
/// an entry is the name IN that folder (`identity::ReviewKey`'s two halves, the folder being the
/// map's own); the folder part is dropped only here, where the entries are already one row's.
pub(crate) fn selection_map_of(folder: crate::identity::FolderIx, shots: &[Shot], folders: &crate::identity::ListFolders, rv: &[i32], mv: &[u8]) -> BTreeMap<String, Sel> {
    selection_map_where(shots, rv, mv, |i| folders.at(i) == Some(folder))
}

fn selection_map_where(shots: &[Shot], rv: &[i32], mv: &[u8], mine: impl Fn(usize) -> bool) -> BTreeMap<String, Sel> {
    note_save_work(shots.len(), 0);
    let mut m = BTreeMap::new();
    for (i, s) in shots.iter().enumerate().filter(|(i, _)| mine(*i)) {
        let sel = sel_of(rv.get(i).copied().unwrap_or(0), mv.get(i).copied().unwrap_or(0));
        if sel != Sel::default() {
            m.insert(s.name.clone(), sel);
        }
    }
    m
}

/// N8: what is LEFT of a loaded selection map after removing every entry that matched a current
/// shot — cull state for files not in the folder right now (moved to ./Rejected, renamed or removed
/// externally). The caller keeps it in memory and re-merges it into every save, so a moved-out
/// photo's rating/flag/reject is never dropped by the shots-only rebuild and re-applies when the
/// file returns (undo-move restores the FILES; this restores their STATE).
pub(crate) fn selection_leftover(mut map: BTreeMap<String, Sel>, shots: &[Shot]) -> BTreeMap<String, Sel> {
    for s in shots {
        map.remove(&s.name);
    }
    map
}

/// [`selection_leftover`] for one folder's map against a list that may hold other folders' photos:
/// only a photo of `folder` uses up its entry. Another folder's photo of the same name does not.
/// (No caller until a list holds two folders: every listing is one folder's today.)
pub(crate) fn selection_leftover_of(folder: crate::identity::FolderIx, mut map: BTreeMap<String, Sel>, shots: &[Shot], folders: &crate::identity::ListFolders) -> BTreeMap<String, Sel> {
    for (_, s) in shots.iter().enumerate().filter(|(i, _)| folders.at(*i) == Some(folder)) {
        map.remove(&s.name);
    }
    map
}

/// Project one folder's map onto ITS photos in a list that may hold other folders' too, into the
/// list's parallel vectors. The other folders' positions are not touched: their values come from
/// their own maps. (No caller until a list holds two folders.)
pub(crate) fn apply_selection_of(folder: crate::identity::FolderIx, map: &BTreeMap<String, Sel>, shots: &[Shot], folders: &crate::identity::ListFolders, rv: &mut [i32], mv: &mut [u8]) {
    let (ratings, marks) = apply_selection(map, shots);
    for i in (0..shots.len()).filter(|&i| folders.at(i) == Some(folder)) {
        if let (Some(r), Some(m)) = (rv.get_mut(i), mv.get_mut(i)) {
            (*r, *m) = (ratings[i], marks[i]);
        }
    }
}

/// Carry every photo's stars and marks from one list to another BY KEY, the photo's name in its
/// folder: the values of a list of several folders through a change of its order, as a landing
/// installs them (`review_store::ReviewStore::install`). Each folder's values go through its own
/// map ([`selection_map_of`]) onto its own photos of the new list ([`apply_selection_of`]), so
/// equal names in two folders never reach each other. A photo that is new in the list starts
/// unrated and unmarked. The values of a photo that is NOT in the new list are not kept here:
/// what a landing that loses photos keeps for them is its rows' leftovers, as the one-folder
/// landing does ([`carry_live_review_of`]). (No caller until a list holds two folders.)
#[cfg(test)]
pub(crate) fn carry_review_by_key(
    old: (&[Shot], &crate::identity::ListFolders, &[i32], &[u8]),
    new: (&[Shot], &crate::identity::ListFolders),
) -> (Vec<i32>, Vec<u8>) {
    let ((old_shots, old_folders, rv, mv), (new_shots, new_folders)) = (old, new);
    let mut folders: Vec<crate::identity::FolderIx> = (0..old_shots.len()).filter_map(|i| old_folders.at(i)).collect();
    folders.sort_unstable();
    folders.dedup();
    let (mut ratings, mut marks) = (vec![0i32; new_shots.len()], vec![0u8; new_shots.len()]);
    for folder in folders {
        let map = selection_map_of(folder, old_shots, old_folders, rv, mv);
        apply_selection_of(folder, &map, new_shots, new_folders, &mut ratings, &mut marks);
    }
    (ratings, marks)
}

/// N8: merge the preserved leftover entries into a map about to be saved. Leftover names matched no
/// current shot by construction, so this only ADDS absent names — a current shot's (possibly
/// cleared-to-default) state always wins.
pub(crate) fn merge_selection_extra(map: &mut BTreeMap<String, Sel>, extra: &BTreeMap<String, Sel>) {
    for (k, v) in extra {
        map.entry(k.clone()).or_insert(*v);
    }
}

/// Project a loaded selection map onto a folder's shots → parallel (ratings, marks) vectors.
pub(crate) fn apply_selection(map: &BTreeMap<String, Sel>, shots: &[Shot]) -> (Vec<i32>, Vec<u8>) {
    let mut rv = vec![0i32; shots.len()];
    let mut mv = vec![0u8; shots.len()];
    for (i, s) in shots.iter().enumerate() {
        if let Some(sel) = map.get(&s.name) {
            rv[i] = (sel.rating.min(5)) as i32;
            // reject wins if a hand-edited file marks both, so the UI never shows a
            // contradictory pick+reject.
            mv[i] = if sel.reject {
                MARK_REJECT
            } else if sel.flag {
                MARK_FLAG
            } else {
                0
            };
        }
    }
    (rv, mv)
}

/// A same-folder rescan must carry the live journal, not the file a queued writer may not have
/// reached yet. Call AFTER the final outgoing apply-result drain and BEFORE replacing any live
/// vectors. Projection is by the same durable names as persistence, including moved-out entries;
/// rebuilding from scratch also preserves an explicit clear instead of resurrecting stale disk state.
/// The synchronous reload sorts with this live selection map before it constructs `scan`, so this
/// function preserves that order and its requested-file / post-operation landing.
///
/// `scan` is ONE folder's listing; `live` says which folder that is and which photos of the list on
/// screen are its own (`None`: the whole list, for the units, whose lists are one folder's). Only
/// those photos' live values are carried onto it.
#[cfg(test)]
pub(crate) fn carry_live_review_on_rescan(
    scan: &mut ScanDone,
    old_shots: &[Shot],
    live_ratings: &[i32],
    live_marks: &[u8],
    live_extra: &BTreeMap<String, Sel>,
    live_rotations: BTreeMap<String, u8>,
) {
    carry_live_review_of(None, scan, old_shots, live_ratings, live_marks, live_extra, live_rotations);
}

/// [`carry_live_review_on_rescan`], with the folder the scan is of.
pub(crate) fn carry_live_review_of(
    live: Option<(crate::identity::FolderIx, &crate::identity::ListFolders)>,
    scan: &mut ScanDone,
    old_shots: &[Shot],
    live_ratings: &[i32],
    live_marks: &[u8],
    live_extra: &BTreeMap<String, Sel>,
    live_rotations: BTreeMap<String, u8>,
) {
    let mut map = match live {
        Some((folder, folders)) => selection_map_of(folder, old_shots, folders, live_ratings, live_marks),
        None => selection_map(old_shots, live_ratings, live_marks),
    };
    merge_selection_extra(&mut map, live_extra);
    let (ratings, marks) = apply_selection(&map, &scan.shots);
    // The worker has already sorted these stars. Only a real rating edit while it
    // was reading needs the ordinary acceptance path to settle the order again.
    if scan.sort.0 == SortMethod::Rating && scan.ratings == ratings { scan.source_order.clear(); }
    (scan.ratings, scan.marks) = (ratings, marks);
    scan.extra = selection_leftover(map, &scan.shots);
    scan.rotations = live_rotations;
}


/// Rename a corrupt selection file aside to a NON-colliding `.corrupt[N]` sibling BEFORE anything can
/// overwrite it, so a hand-mistyped / truncated JSON is preserved for recovery instead of being
/// silently clobbered on the next edit (N14). Returns the preserved path on success.
///
/// v0.8.131 (F-P3 rule 5 / JV3): a ZERO-LENGTH file is NEVER preserved. Zero bytes is debris — an
/// abandoned conversion claim, a create that died before its first write — and never history, so
/// moving it aside manufactures a `.corrupt` recovery artefact out of nothing AND burns a suffix
/// the real one may later need. (This also closes the pre-existing spurious `.corrupt` that any
/// 0-byte settings.json or review file produced.)
pub(crate) fn preserve_corrupt_file(path: &Path) -> Option<PathBuf> {
    if std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false) {
        return None;
    }
    for n in 0..1000u32 {
        let mut name = path.as_os_str().to_owned();
        name.push(if n == 0 { ".corrupt".to_string() } else { format!(".corrupt{n}") });
        let bak = PathBuf::from(name);
        if !bak.exists() {
            // On a rename ERROR (a TOCTOU race created the dest, or a transient lock) actually try the
            // NEXT suffix rather than giving up — a collision race becomes a retry, not a lost preserve.
            match std::fs::rename(path, &bak) {
                Ok(_) => return Some(bak),
                Err(_) => continue,
            }
        }
    }
    None
}

/// Byte cap for a folder's `falcon_review_data.json`. A real selection file is a few KB even for a folder
/// of thousands of photos; anything past this is corrupt or hostile, and `read_to_string` sizes its
/// buffer from the file length, so reading it would risk a huge allocation. Over the cap the file is
/// not read — it is NEVER renamed, preserved-aside, or overwritten, so the on-disk bytes stay
/// exactly as the user left them for manual recovery. 16 MB.
/// R6 (1 November safety round): "never overwritten" is now enforced: the read is
/// [`ReviewLoad::Unresolved`] and [`save_selection_via`] refuses every save to the folder.
pub(crate) const SELECTION_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Pure predicate: is a selection file of `len` bytes over the cap? `None` (stat failed / missing) reads
/// as under-cap so the normal read path runs and reports the real IO error. Unit-tested.
fn over_selection_cap(len: Option<u64>) -> bool {
    len.is_some_and(|n| n > SELECTION_MAX_BYTES)
}
/// True when `path`'s on-disk size exceeds [`SELECTION_MAX_BYTES`] (one cheap metadata stat, no read).
fn selection_file_over_cap(path: &Path) -> bool {
    over_selection_cap(std::fs::metadata(path).map(|m| m.len()).ok())
}

/// v0.8.130 (W2-5) -- what the one-shot rename of a folder's review-data file did.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum ReviewDataRename {
    /// No legacy file: the ordinary case, and every folder after its first open under this build.
    Nothing,
    /// Legacy only -> renamed to the new name. The JSON KEYS are untouched (hand-edit compat).
    Renamed,
    /// Both names on disk -> the NEW one wins and the old is left exactly as the user left it.
    /// Never merged: two files mean two histories, and guessing which is current would be a
    /// silent data decision made on the user's behalf.
    BothPresent,
    /// The OS refused every rung of the ladder (a locked or read-only card, a delete-locked
    /// source). The old file stands AND this session reads THROUGH it — see [`ReviewDataState`].
    Failed,
}

/// v0.8.131 (F-P3): the conversion's full outcome — what happened to the two names, and which one
/// this SESSION must therefore read. The second half is the fix for the audit's lossy fifth state:
/// v0.8.130 returned `Failed`, logged "nothing lost", and then read only the new name, so a folder
/// whose legacy file was locked lost every rating, flag, reject, rotation and sort attr from the UI
/// — and the first edit minted a fresh file beside the orphaned original.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) struct ReviewDataState {
    pub(crate) outcome: ReviewDataRename,
    /// Read (and, through the writer's resolver, WRITE) the LEGACY name this session: the
    /// conversion could not complete and the legacy bytes are the folder's only readable history.
    pub(crate) read_legacy: bool,
}

// v0.8.131 (F-P3): `review_rename_plan` is GONE, with its four-way table test. It decided the
// outcome from an `exists()` PAIR — which is precisely the TOCTOU the ladder replaces — so keeping
// it would have left a pure function, and a passing test, describing a decision nothing makes any
// more (the "test that pins nothing shipped" class this round is fighting). The four ways are now
// asserted against the ladder itself, through the injected IO, along with the refusal branches the
// old table could not reach.

// ─── v0.8.131 (F-P3): THE CONVERSION LADDER ────────────────────────────────────────────────────
// v0.8.130 shipped this as `exists()` + `exists()` + `std::fs::rename`, and the selection audit
// found two holes in it:
//   (a) TOCTOU over a REPLACING primitive. `std::fs::rename` replaces on both platforms (file_transfer.rs
//       documents that itself at the `.part` protocol). A `falcon_review_data.json` materialising
//       between the probe and the rename — a second instance, a OneDrive sync landing a peer's
//       file, and this very repo is OneDrive-hosted — was silently overwritten by the OLDER file.
//   (b) A LOSSY FIFTH STATE. On refusal the arm logged "nothing lost" while nothing downstream
//       read the legacy name, so the folder's ratings/flags/rejects/rotations/sort attrs all
//       vanished from the UI and the first edit minted a fresh file beside the orphaned original.
//
// The ladder, each rung tried only because the one above refused:
//   1. `claim_new(new)` — an O_EXCL create IS the race-free probe, and it replaces the exists()
//      pair outright. `AlreadyExists` means someone else owns that name (the BothPresent arm);
//      any other error is a folder we cannot write into at all.
//   2. `rename(old, new)`, with a short retry beat. The only thing this rename can ever land on is
//      the 0-byte file WE claimed one rung above, so the replacing primitive is sound here — the
//      same argument the copy path's `.part` protocol makes.
//   3. The source is delete-locked (a rename must unlink it): copy the bytes through `<new>.part`
//      onto our claim instead, then best-effort remove the source. A source we cannot remove
//      SELF-HEALS — the next open reads two byte-identical files and finishes the job (rule 5b).
//   4. Abandon: remove OUR claim FIRST, so a refused conversion never leaves a 0-byte
//      falcon_review_data.json where a folder's history used to be, and read through the old name.
//
// Conversion moves RAW BYTES only. It never parses-and-re-serialises: the JSON keys are a
// documented hand-edit surface and the file must survive the rename byte-identical.

/// How many times the ladder's rung 2 asks the OS to rename before it drops to the copy rung. The
/// pause DOUBLES each time (50 + 100 + 200 ms ≈ 350 ms total) — the Defender / OneDrive
/// scan-then-release beat. It sleeps ONLY on the failing branch of a folder open, never on the
/// ordinary path (where rung 2 succeeds on its first attempt) and never on the 60 Hz path.
pub(crate) const REVIEW_RENAME_TRIES: u32 = 4;
pub(crate) const REVIEW_RENAME_PAUSE_MS: u64 = 50;

/// The filesystem the ladder runs on, behind a trait for exactly one reason: every branch below
/// rung 2 is a REFUSAL branch, and a real filesystem cannot be asked to refuse on demand. v0.8.130's
/// `Failed` arm was untestable for that reason and shipped a data-loss bug inside it. Production
/// passes [`RealReviewIo`]; the tests pass a map-backed double that refuses on command.
pub(crate) trait ReviewIo {
    fn exists(&self, p: &Path) -> bool;
    /// The file's byte length, or `None` if it cannot be stat'd (missing / refused).
    fn len(&self, p: &Path) -> Option<u64>;
    /// O_EXCL / `CREATE_NEW`: `Ok` = we now own a 0-byte file at `p`; `AlreadyExists` = someone else does.
    fn claim_new(&self, p: &Path) -> std::io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn read(&self, p: &Path) -> std::io::Result<Vec<u8>>;
    /// Write `data` to `<to>.part`, fsync it, then rename it onto `to` — which we have already
    /// claimed, so the final name is only ever 0-byte or COMPLETE, never half a history.
    fn copy_via_part(&self, to: &Path, data: &[u8]) -> std::io::Result<()>;
    fn remove(&self, p: &Path) -> std::io::Result<()>;
    /// The retry beat. The test double returns immediately — a unit test never sleeps.
    fn pause(&self, ms: u64);
}

/// The production filesystem.
pub(crate) struct RealReviewIo;
impl ReviewIo for RealReviewIo {
    fn exists(&self, p: &Path) -> bool {
        p.exists()
    }
    fn len(&self, p: &Path) -> Option<u64> {
        std::fs::metadata(p).map(|m| m.len()).ok()
    }
    fn claim_new(&self, p: &Path) -> std::io::Result<()> {
        claim_new(p).map(|_| ()) // the handle is dropped immediately: the RESERVATION is the point
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
    fn read(&self, p: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(p)
    }
    fn copy_via_part(&self, to: &Path, data: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        let part = part_marker(to);
        // v0.8.134 (F-3): the cleanup covers EVERY error exit, not just the rename's. The open /
        // write_all / sync_all trio used to `?`-exit straight out of this fn, leaving a
        // `falcon_review_data.json.part` — a partial copy of the folder's whole history — beside
        // the abandoned claim. Nothing reaps it: `reap_stale_temps` only knows `.falcontmp`, and
        // `dest_verdict`'s marker-presence protocol is the EXPORT path's, which never looks at a
        // review file. So the litter was permanent and, being a `.part` of a name the ladder
        // itself claims, it is exactly the debris class rule 5 exists to prevent.
        let written = (|| -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&part)?;
            f.write_all(data)?;
            // 1.0.15: through the shared durable flush, which on macOS falls back to an ordinary
            // fsync only where a network share (SMB) refuses the full one (errno 45, issue #6).
            falcon_decode::file_io::sync_file(&f)?; // the bytes are on the platter BEFORE the name flips
            Ok(())
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&part, to) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        Ok(())
    }
    fn remove(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_file(p)
    }
    fn pause(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// Read a review file only if it is under the byte cap (4b): `None` = absent, unreadable, or
/// over-cap. Over-cap files are never read (the huge-allocation guard) and never touched.
fn read_review_capped(io: &dyn ReviewIo, p: &Path) -> Option<Vec<u8>> {
    if over_selection_cap(io.len(p)) {
        return None;
    }
    io.read(p).ok()
}

/// Do these bytes parse as a review file? The reader-tolerance rungs need "is this readable
/// HISTORY", which is a stronger question than "does this file exist".
fn review_bytes_parse(b: &[u8]) -> bool {
    parse_selection(b).is_ok()
}

/// v0.8.130 (W2-5) / v0.8.131 (F-P3): convert `falcon_selection.json` → `falcon_review_data.json`
/// in `dir`, once. Idempotent and cheap (one `exists()` when there is nothing to do), so every door
/// into a folder can call it without coordinating.
pub(crate) fn convert_with(io: &dyn ReviewIo, dir: &Path) -> ReviewDataState {
    convert_ladder(io, dir, true)
}

fn done(outcome: ReviewDataRename, read_legacy: bool) -> ReviewDataState {
    ReviewDataState { outcome, read_legacy }
}

/// v0.8.132 (J16 (d) / ledger L30): the conversion's OS-VISIBLE outcome as a VALUE.
///
/// L30 says a success log asserts what the filesystem shows, not what the call returned -- and
/// v0.8.131 did re-read, but only into a `format!`, where no test could ever look at it. This is
/// that same re-read, named: `(new_present, old_present)`, through the injected IO, so the unit
/// double answers it exactly as a real folder does and the ladder's headline claim ("converted")
/// is checked rather than printed.
fn review_files_on_disk(io: &dyn ReviewIo, dir: &Path) -> (bool, bool) {
    (io.exists(&dir.join(SELECTION_FILE)), io.exists(&dir.join(LEGACY_SELECTION_FILE)))
}

fn convert_ladder(io: &dyn ReviewIo, dir: &Path, may_retry: bool) -> ReviewDataState {
    if dir.as_os_str().is_empty() {
        return done(ReviewDataRename::Nothing, false);
    }
    let old = dir.join(LEGACY_SELECTION_FILE);
    let new = dir.join(SELECTION_FILE);
    if !io.exists(&old) {
        // No legacy file: the ordinary case, and every folder after its first open under this
        // build. Nothing is claimed, nothing is probed twice.
        return done(ReviewDataRename::Nothing, false);
    }
    // RUNG 1 — the claim IS the probe.
    match io.claim_new(&new) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return both_present(io, dir, &old, &new, may_retry),
        Err(e) => {
            log_event(&format!(
                "review-data: cannot claim {SELECTION_FILE} in {} ({e}) — reading {LEGACY_SELECTION_FILE} in place",
                dir.display()
            ));
            return done(ReviewDataRename::Failed, true);
        }
    }
    // RUNG 2 — rename onto our own claim.
    let mut last = String::new();
    for attempt in 0..REVIEW_RENAME_TRIES {
        match io.rename(&old, &new) {
            Ok(()) => {
                // Ledger L30: a success line asserts the OS-VISIBLE outcome, not the return value of
                // the call that claimed it — on a synced folder (OneDrive/iCloud) a rename that
                // returns Ok can still leave a placeholder behind, and this is the line a field
                // report would quote. (v0.8.131: the re-read is `exists` on the two names rather
                // than a `read_dir` sweep, so it runs through the injected IO and is testable.)
                let (new_on_disk, old_on_disk) = review_files_on_disk(io, dir);
                log_event(&format!(
                    "review-data: converted {LEGACY_SELECTION_FILE} -> {SELECTION_FILE} in {} (attempt {}) - re-read says new={new_on_disk} old={old_on_disk}",
                    dir.display(),
                    attempt + 1
                ));
                return done(ReviewDataRename::Renamed, false);
            }
            Err(e) => {
                last = e.to_string();
                if attempt + 1 < REVIEW_RENAME_TRIES {
                    io.pause(REVIEW_RENAME_PAUSE_MS << attempt);
                }
            }
        }
    }
    // RUNG 3 — the source is delete-locked. We hold the claim, so the bytes can still land.
    let Some(bytes) = read_review_capped(io, &old) else {
        return abandon_claim(io, dir, &old, &new, &format!("rename refused ({last}) and the legacy file is unreadable/over-cap"));
    };
    if let Err(e) = io.copy_via_part(&new, &bytes) {
        return abandon_claim(io, dir, &old, &new, &format!("rename refused ({last}) and the copy failed ({e})"));
    }
    match io.remove(&old) {
        Ok(()) => {
            let (new_on_disk, old_on_disk) = review_files_on_disk(io, dir);
            log_event(&format!(
                "review-data: converted {LEGACY_SELECTION_FILE} -> {SELECTION_FILE} in {} by COPY (rename refused: {last}) - re-read says new={new_on_disk} old={old_on_disk}",
                dir.display()
            ))
        }
        Err(e) => log_event(&format!(
            "review-data: copied {LEGACY_SELECTION_FILE} -> {SELECTION_FILE} in {} but could NOT remove the source ({e}) - both names now hold the SAME bytes; the next open completes the conversion",
            dir.display()
        )),
    }
    done(ReviewDataRename::Renamed, false)
}

/// Remove a `<new>.part` left by a run that died inside [`ReviewIo::copy_via_part`]. Best-effort,
/// and it answers "was there litter" so the log can say so. v0.8.134 (F-3): nothing else in the app
/// reaps this name — `reap_stale_temps` only knows `.falcontmp` and the export path's
/// marker-presence protocol never looks at a review file — so the ladder owns its own debris.
fn clear_review_part(io: &dyn ReviewIo, new: &Path) -> bool {
    io.remove(&part_marker(new)).is_ok()
}

/// RUNG 4. Rule 4: our own 0-byte claim goes BEFORE we return, or a refused conversion leaves the
/// truncated-new shape — a 0-byte `falcon_review_data.json` standing where the folder's history is.
///
/// v0.8.134 (ORANGE-1) — AND IT MAY REMOVE NOTHING ELSE. Two conversions of one legacy folder can
/// run concurrently in a single process (the sync reload racing an async open worker; nothing
/// serialises them), and the interleaving that follows deleted a COMPLETED history:
///
///   A claims `new` (0 bytes) → B's claim answers `AlreadyExists` → B's `both_present` sees a
///   0-byte new file, removes it as debris, retries, and CONVERTS (old → new, full history) →
///   A's rung-2 rename now fails `NotFound` on every retry, `read_review_capped(old)` is `None`
///   (B moved it), and rung 4 removed `new` — B's converted file. Neither name survived, and the
///   line the user got said "reading it in place this session".
///
/// So this arm now asks two questions before it touches anything. (1) Is the LEGACY name still
/// there? If it is gone, somebody else finished the conversion while we were retrying: `new` is
/// THEIR history and the honest outcome is `Renamed` — the folder really does hold exactly one
/// file, under the new name, and this session must read it. (2) Is `new` still the 0-byte
/// reservation we made? Only a 0-byte file is ever OUR claim; anything with bytes in it is someone
/// else's and goes back through the both-names doctrine rather than into `remove`.
fn abandon_claim(io: &dyn ReviewIo, dir: &Path, old: &Path, new: &Path, why: &str) -> ReviewDataState {
    if !io.exists(old) {
        // A peer converted underneath us. `new` is not ours to clear — it is the folder's history.
        let littered = clear_review_part(io, new);
        log_event(&format!(
            "review-data: abandoning the conversion in {} ({why}) — but {LEGACY_SELECTION_FILE} is GONE, so another run converted it: {SELECTION_FILE} is left exactly as it stands (stray .part cleared={littered})",
            dir.display()
        ));
        return done(ReviewDataRename::Renamed, false);
    }
    match io.len(new) {
        // OUR 0-byte reservation — the only file this arm may ever remove.
        Some(0) => {
            let cleared = io.remove(new).is_ok();
            let littered = clear_review_part(io, new);
            log_event(&format!(
                "review-data: could NOT convert {LEGACY_SELECTION_FILE} in {} ({why}) — reading it in place this session (claim cleared={cleared}, stray .part cleared={littered})",
                dir.display()
            ));
            done(ReviewDataRename::Failed, true)
        }
        // The claim is already gone (a peer consumed it): nothing to clear, same read-through.
        None => {
            let littered = clear_review_part(io, new);
            log_event(&format!(
                "review-data: could NOT convert {LEGACY_SELECTION_FILE} in {} ({why}) — our claim is already gone; reading the legacy file in place this session (stray .part cleared={littered})",
                dir.display()
            ));
            done(ReviewDataRename::Failed, true)
        }
        // Someone else's BYTES are standing at that name. Never removed — re-resolve by the
        // both-names doctrine (single-shot: `may_retry` false, so this cannot re-enter the ladder).
        Some(_) => {
            log_event(&format!(
                "review-data: abandoning the conversion in {} ({why}) — {SELECTION_FILE} now holds bytes we did not write, so it is NOT our claim: re-resolving under the both-names doctrine",
                dir.display()
            ));
            both_present(io, dir, old, new, false)
        }
    }
}

/// BOTH names on disk. The doctrine stands — two files mean two histories and the NEW one wins —
/// but three shapes are not two histories at all, and v0.8.130 read the new name in all of them:
///   (a) a 0-byte new file is OUR debris (an abandoned claim, a dead run), never history;
///   (b) two byte-identical files are one history mid-conversion (rung 3 could not delete its
///       source) — finishing the job is the only outcome that leaves the folder in a stable state;
///   (c) an unreadable/over-cap new file beside a legacy file that PARSES: reading the new one
///       shows the user an empty folder while their whole history sits beside it.
fn both_present(io: &dyn ReviewIo, dir: &Path, old: &Path, new: &Path, may_retry: bool) -> ReviewDataState {
    // (a) — the removal must SUCCEED before we re-run, and the re-run is single-shot, so this can
    // never loop against a file we cannot delete.
    if io.len(new) == Some(0) && may_retry && io.remove(new).is_ok() {
        // v0.8.134 (F-3): a dead run that died INSIDE the copy rung leaves a `<new>.part` beside
        // its 0-byte claim. Both are that run's debris and both go here, so the recovering open
        // leaves the folder with exactly one file rather than one file and a partial history.
        let littered = clear_review_part(io, new);
        log_event(&format!(
            "review-data: a 0-byte {SELECTION_FILE} in {} was debris (an abandoned claim) - removed, retrying the conversion (stray .part cleared={littered})",
            dir.display()
        ));
        return convert_ladder(io, dir, false);
    }
    let nb = read_review_capped(io, new);
    let ob = read_review_capped(io, old);
    // (b)
    if let (Some(n), Some(o)) = (&nb, &ob) {
        if n == o {
            let removed = io.remove(old).is_ok();
            log_event(&format!(
                "review-data: both names in {} hold IDENTICAL bytes (an interrupted conversion) - completed, old removed={removed}",
                dir.display()
            ));
            return done(if removed { ReviewDataRename::Renamed } else { ReviewDataRename::BothPresent }, false);
        }
    }
    // (c)
    let new_parses = nb.as_deref().is_some_and(review_bytes_parse);
    let old_parses = ob.as_deref().is_some_and(review_bytes_parse);
    if !new_parses && old_parses {
        log_event(&format!(
            "review-data: {SELECTION_FILE} in {} is unreadable/over-cap while {LEGACY_SELECTION_FILE} parses — reading the legacy file in place this session",
            dir.display()
        ));
        return done(ReviewDataRename::BothPresent, true);
    }
    log_event(&format!(
        "review-data: both names present in {} - {SELECTION_FILE} wins, {LEGACY_SELECTION_FILE} left untouched",
        dir.display()
    ));
    done(ReviewDataRename::BothPresent, false)
}

/// v0.8.131 (F-P3 rule 7): THE ONE RESOLVER. Every read-side probe in the app goes through this —
/// `review_data_present`, `load_selection`, `peek_selection`, the byte-cap join, the `had_file` /
/// leftovers path and the row's `had_file` mirror it feeds — so a folder whose conversion was
/// refused reads THROUGH the legacy name everywhere rather than in some places and not others.
pub(crate) fn review_data_state(dir: &Path) -> ReviewDataState {
    #[cfg(test)]
    LADDER_RUNS.with(|c| c.set(c.get() + 1));
    convert_with(&RealReviewIo, dir)
}

// v0.8.143 (D1): how many times THIS THREAD has ENTERED the ladder. The ladder is not a pure
// question — it claims a name with O_EXCL, renames, and on the refusal path sleeps 50 + 100 + 200 ms
// before giving up — so "how many times did we ask?" is the number that matters, and counting is
// the only way to state "once per open" as a fact rather than as an intention.
//
// PER-THREAD, for two reasons that agree: an open belongs to one thread (boot on the UI
// thread, an open or a reread on its worker), so the thread IS the unit of the claim; and
// a process-wide counter could not be read by a test under a parallel harness where sibling tests
// are running the ladder on their own folders.
//
// TEST-ONLY, so the shipped binary carries neither the cell nor the increment. What is being proven
// is a CALL SHAPE — who resolves, and who is handed the verdict — and that shape is the same code in
// both profiles; a counter left in release would be an instrument nothing reads.
#[cfg(test)]
thread_local! {
    static LADDER_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The counter above, for the row that makes a claim about it.
#[cfg(test)]
pub(crate) fn review_ladder_runs() -> usize {
    LADDER_RUNS.with(|c| c.get())
}

// v0.8.143 (D1): `review_read_path(dir)` — the resolve-and-answer form — is DELETED, not left
// unused. `peek_selection` was its only caller and now takes a state resolved by its caller, so
// keeping it would leave a door standing open onto exactly the pattern this item closes: a helper
// that quietly enters the ladder for anyone who calls it. `review_read_path_of` below is the form
// every consumer wants, and it takes the verdict rather than earning one.

/// v0.8.134 (F-4): the same answer from a state ALREADY RESOLVED. See [`review_data_present`].
pub(crate) fn review_read_path_of(st: ReviewDataState, dir: &Path) -> PathBuf {
    dir.join(if st.read_legacy { LEGACY_SELECTION_FILE } else { SELECTION_FILE })
}

/// Does `dir` hold a review-data file under EITHER name? No conversion, no side effects — the
/// question `save_selection`'s never-create-a-file-for-a-clean-folder guard asks, and the question
/// the writer's target resolver asks. (A conversion here would run the ladder on the writer thread.)
pub(crate) fn review_data_exists(dir: &Path) -> bool {
    dir.join(SELECTION_FILE).exists() || dir.join(LEGACY_SELECTION_FILE).exists()
}

/// v0.8.131 (F-P3 rule 6): resolve a folder's review-data WRITE target from on-disk facts — the
/// pure decision, so the writer thread's resolver is testable without a filesystem.
///
/// new-if-exists → old-if-exists → new. Preferring the new name when both exist IS the BothPresent
/// doctrine, and resolving at WRITE time (on the writer thread, not at enqueue time on the UI
/// thread) is what makes the save path immune to the enqueue/convert reorder: whatever the ladder
/// did to the folder in between, the bytes land on the file the folder actually has.
pub(crate) fn review_write_name(new_exists: bool, old_exists: bool) -> &'static str {
    if new_exists || !old_exists {
        SELECTION_FILE
    } else {
        LEGACY_SELECTION_FILE
    }
}

/// [`review_write_name`] against the real filesystem.
pub(crate) fn review_write_target(dir: &Path) -> PathBuf {
    dir.join(review_write_name(dir.join(SELECTION_FILE).exists(), dir.join(LEGACY_SELECTION_FILE).exists()))
}

/// The N8 "did this folder carry a review-data file?" probe, WITH the conversion in front of it.
/// Every `had_file` site goes through here so a legacy folder answers `true` on its first open
/// (probing before the rename would have read as "no file" and discarded its moved-out leftovers)
/// — and so does a folder whose conversion was REFUSED, which v0.8.130 answered `false` for,
/// discarding exactly the same leftovers it was written to protect.
///
/// v0.8.134 (F-4): IT TAKES THE RESOLVED STATE. Every folder-open path ran the ladder TWICE — once
/// here for the `had_file` verdict, then again inside `load_selection` for the bytes — and each run
/// is an O_EXCL claim, a rename attempt and, on the refusal path, up to `50 + 100 + 200 ms` of
/// retry sleeping. Two runs meant two helpings of that on exactly the folders (a locked card, a
/// syncing OneDrive folder) where the open is already slow, and the second run's verdict could
/// differ from the first's for no reason the caller could see. The state is a PARAMETER rather than
/// a second `_with` door so there is nowhere left to resolve it twice by accident.
///
/// The WRITER thread deliberately does NOT take one: `review_write_target` must probe at write time
/// (F-P3 rule 6), because whatever the ladder did between the enqueue and the write is precisely
/// what it exists to survive.
pub(crate) fn review_data_present(st: ReviewDataState, dir: &Path) -> bool {
    // An empty dir would `join` into a RELATIVE name and probe the process's working directory.
    !dir.as_os_str().is_empty() && review_read_path_of(st, dir).exists()
}

/// Load the folder's selection JSON. On a PARSE FAILURE the file is not silently discarded: it's moved
/// aside to `<file>.corrupt[N]` (so the first edit's flush can't overwrite the recoverable data) and a
/// warning is queued to `warn_slot` (the events-centre bridge) — never a silent reset (N14). `warn_slot`
/// is the same `Mutex` the op-results use; a corruption sets `err=true` (a red entry) but the message
/// makes clear the file was PRESERVED.
/// Returns `(cull map, rotation deltas, folder attrs, what the read found)` — the rotations + v0.8.49
/// sort/resume attrs ride the SAME file; every fallback opens empty (no ratings, no rotations) with
/// default attrs.
///
/// R6 (1 November safety round): the fourth value says which fallback it was ([`ReviewLoad`]). No
/// file, 0-byte debris and a damaged file that was set aside are `Absent`: the folder starts clean.
/// A file that is there but can't be used (a read error, over the cap, or damaged and NOT set aside)
/// is `Unresolved`: `apply_scan` marks the folder ([`note_review_load`]) and nothing is saved over
/// the file. Text that isn't UTF-8 is a damaged file, not a missing one.
///
/// v0.8.131 (F-P3 rule 7/8): the conversion's outcome decides WHICH file this reads, and a refusal
/// raises ONE events-centre line for the folder open — load_selection is the single per-open door,
/// so the warning cannot repeat with the peek/present probes around it.
/// v0.8.134 (F-4): `st` is that outcome, resolved ONCE by the caller and shared with the `had_file`
/// probe beside it — see [`review_data_present`].
/// R1 (1 November safety round): the folder opens call [`load_selection_through_ledger`], which
/// calls this when the process holds no unsaved bytes for the folder.
pub(crate) fn load_selection(
    st: ReviewDataState,
    dir: &Path,
    warn_slot: &Mutex<Option<OpResult>>,
) -> (BTreeMap<String, Sel>, BTreeMap<String, u8>, FolderAttrs, ReviewLoad) {
    let path = review_read_path_of(st, dir);
    warn_if_conversion_refused(st, warn_slot);
    let empty = |load| (BTreeMap::new(), BTreeMap::new(), FolderAttrs::default(), load);
    // 4b byte cap: a selection JSON past SELECTION_MAX_BYTES is corrupt/hostile — it is not read, and
    // (unlike the parse-failure arm, which renames it) never preserved-aside or overwritten. Log one
    // honest line; the user's bytes are left untouched.
    if selection_file_over_cap(&path) {
        log_event(&format!(
            "review-data: {} exceeds the {SELECTION_MAX_BYTES}-byte cap — not read, and nothing is saved over it (file left untouched)",
            path.display()
        ));
        return empty(ReviewLoad::Unresolved(ReviewUnreadable::TooLarge));
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return empty(ReviewLoad::Absent),
        Err(e) => {
            log_event(&format!(
                "review-data: couldn't read {} ({e}) — nothing is saved over it until it reads (file left untouched)",
                path.display()
            ));
            return empty(ReviewLoad::Unresolved(ReviewUnreadable::ReadError));
        }
    };
    let parsed = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())
        .and_then(|txt| parse_selection(txt.as_bytes()).map_err(|e| e.to_string()));
    match parsed {
        Ok(f) => {
            log_event(&format!(
                "review-data: loaded {} entries ({} rotations) from {}",
                f.photos.len(),
                f.rotations.len(),
                path.display()
            ));
            (f.photos, f.rotations, FolderAttrs { sort: f.sort, resume_shot: f.resume_shot, panel_min: pack_panel_min(f.info_min, f.raw_min, f.info_view) }, ReviewLoad::Loaded)
        }
        Err(e) => {
            // v0.8.131 (F-P3 rule 5): a ZERO-LENGTH file is debris, not a corruption — an
            // abandoned conversion claim or a create that died before its first write. It gets
            // no `.corrupt` sibling and no red events-centre entry: there is nothing to
            // recover and nothing was lost. It reads exactly as an absent file.
            if bytes.is_empty() {
                log_event(&format!("review-data: {} is 0 bytes (debris) — read as absent, left alone", path.display()));
                return empty(ReviewLoad::Absent);
            }
            // R6: a damaged file that can't be set aside stays where it is, and nothing is saved over
            // it; `apply_scan` gives the amber warning (`review_unreadable_warning`).
            let Some(bak) = preserve_corrupt_file(&path) else {
                log_event(&format!(
                    "review-data: PARSE FAILED for {} ({e}) and it couldn't be set aside — nothing is saved over it until it reads (file left untouched)",
                    path.display()
                ));
                return empty(ReviewLoad::Unresolved(ReviewUnreadable::Damaged));
            };
            let name = bak.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Language packs (round 2): the events centre gets the marked sentence, the log the English.
            let msg = tr_format!("Review data was unreadable — kept as {name} and starting fresh", name = name);
            log_event(&format!(
                "review-data: PARSE FAILED for {} ({e}) — Review data was unreadable — kept as {name} and starting fresh",
                path.display()
            ));
            // The parse-failure arm stays RED (v0.8.134 / F-2): a file was moved aside.
            *warn_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some((msg, OpSeverity::Error, -1, None));
            empty(ReviewLoad::Absent)
        }
    }
}

/// Shared, side-effect-free decoding for a folder open, unsaved save and Library peek.
pub(crate) fn parse_selection(bytes: &[u8]) -> Result<SelectionFile, serde_json::Error> {
    serde_json::from_slice::<SelectionFile>(bytes)
}

/// The refused-conversion warning, raised once per folder open by whichever read serves it
/// ([`load_selection`] or [`load_selection_through_ledger`]).
fn warn_if_conversion_refused(st: ReviewDataState, warn_slot: &Mutex<Option<OpResult>>) {
    if st.outcome == ReviewDataRename::Failed {
        // v0.8.134 (F-2): WARN, not success. This slot's second field used to be `err: bool` and
        // the drain mapped it `err ? error : SUCCESS`, so this line — "nothing was lost, and
        // nothing was converted either" — reached the events centre in success green.
        *warn_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some((
            i18n::tr("This folder's review data is locked by another program — Falcon is reading it in place and will rename it when the folder is free.")
                .to_string(),
            OpSeverity::Warn,
            -1,
            None,
        ));
    }
}

/// R1 (1 November safety round): THE folder-open read of review data. Both loaders (the open's
/// scan worker and the reread's) call this, never [`load_selection`] directly.
///
/// A folder left while its last save was still queued, or after that save failed, has newer state
/// in this process than on disk: the save record's unsaved bytes ([`LatestReview`]). They win over
/// the file and are parsed exactly as the file would be. Without this, a quick A → B → A return read
/// the older file, and the next save (a rating, or just the resume position) wrote it back over the
/// newer one; a failed save's bytes were gone once the folder was left.
///
/// The fourth value is `true` when the bytes were used (`ScanDone::from_ledger`). `apply_scan` then
/// starts the visit with a dirty baseline ([`adopted_baseline_stays_dirty`]), so the backstop and
/// the final flush write them again whatever happens to the attempt they belong to. Nothing waits
/// for the writer, and the record's lock is never held while parsing.
///
/// R6 (1 November safety round): the fifth value is what the read found ([`ReviewLoad`]). Unsaved
/// bytes are `Loaded` and still win without touching the file; only the file's own read can be
/// `Unresolved`, so a folder whose file couldn't be read never gets the dirty baseline above.
pub(crate) fn load_selection_through_ledger(
    st: ReviewDataState,
    dir: &Path,
    warn_slot: &Mutex<Option<OpResult>>,
) -> (BTreeMap<String, Sel>, BTreeMap<String, u8>, FolderAttrs, bool, ReviewLoad) {
    if let Some(bytes) = unsaved_review_bytes(dir) {
        match parse_selection(&bytes) {
            Ok(f) => {
                warn_if_conversion_refused(st, warn_slot);
                log_event(&format!(
                    "review-data: read {} entries ({} rotations) from this session's unsaved save for {}",
                    f.photos.len(),
                    f.rotations.len(),
                    dir.display()
                ));
                let attrs = FolderAttrs { sort: f.sort, resume_shot: f.resume_shot, panel_min: pack_panel_min(f.info_min, f.raw_min, f.info_view) };
                return (f.photos, f.rotations, attrs, true, ReviewLoad::Loaded);
            }
            // Never expected (Falcon serialized them); the file is the only other answer.
            Err(e) => log_event(&format!("review-data: unsaved save for {} did not parse ({e}) — reading the file", dir.display())),
        }
    }
    let (map, rotations, attrs, load) = load_selection(st, dir, warn_slot);
    (map, rotations, attrs, false, load)
}

/// R1 (1 November safety round): does this landing's review baseline start DIRTY? Only when its map
/// came from unsaved bytes ([`load_selection_through_ledger`]) and photos landed (an empty landing
/// leaves `cur_dir` on the previous folder, whose file must not receive this one's entries). A fresh
/// visit forces it. A same-folder landing never forces one, because its live state is carried and was
/// just flushed, but keeps one it inherited: a photo-first open's later batches land as same-folder
/// rescans of the visit the first batch started (`baseline` is still empty until a save advances it).
#[must_use]
pub(crate) fn adopted_baseline_stays_dirty(from_ledger: bool, has_photos: bool, same_folder: bool, baseline: &Baseline) -> bool {
    from_ledger && has_photos && (!same_folder || baseline.is_empty())
}

/// v0.8.49: read-only PEEK at a folder's selection JSON for the boot-path sort (the photos map feeds
/// the Rating method; the `sort` attr feeds resolve_sort_spec) plus whether the file is present. NO
/// corrupt-preserve / warn side-effects — boot's real load_selection (later) owns those; a bad or
/// absent file here just means the sort falls back to the settings memory / global default.
///
/// v0.8.131 (J12) — NOT side-effect free, and the old wording said it was. The one-shot legacy
/// CONVERSION ran inside (through the shared resolver), so this call could rename a file, remove an
/// abandoned 0-byte claim, or complete an interrupted copy.
///
/// v0.8.143 (D1) — …AND THAT IS WHY IT NOW TAKES THE VERDICT INSTEAD OF EARNING ONE. The `dir`-only
/// form is deleted, for the same reason `review_read_path` above it is: the boot sort was its only
/// caller, and a helper that quietly enters the ladder for whoever calls it is the door this item
/// closes. THE BOOT PATH ENTERED THE LADDER TWICE — here for the sort, whose verdict was then
/// dropped on the floor, and ~2500 lines later as `boot_review` for the `had_file` probe and the
/// load. v0.8.134 (F-4) removed exactly this duplication between the probe and the load; it could
/// not reach the sort peek, because the peek's own resolve was hidden INSIDE it and looked from the
/// outside like a read. On a legacy folder whose conversion is REFUSED — a locked card, a folder
/// mid-OneDrive-sync, the cases where the open is already slow — each entry pays the
/// 50 + 100 + 200 ms retry beat, so the second one cost up to ~700 ms of pre-window time for an
/// answer already in hand. `st` is that answer, and this is now the same shape
/// [`review_data_present`] and [`load_selection`] already take. (What it did was exactly
/// `peek_selection_of(review_data_state(dir), dir)` — which is how the D1 row spells the OLD boot
/// shape when it measures what that shape cost.)
// The unified asynchronous boot uses load_selection once; keep the old peek
// only for the legacy-conversion regression that compares both call shapes.
#[cfg(test)]
pub(crate) fn peek_selection_of(
    st: ReviewDataState,
    dir: &Path,
) -> (BTreeMap<String, Sel>, FolderAttrs, bool) {
    // v0.8.130 (W2-5): the boot sort peeks BEFORE any had_file probe.
    // v0.8.131 (F-P3 rule 7): through the ONE resolver, so a refused conversion peeks at the file
    // the session will actually read — otherwise the boot sort silently disagreed with the load.
    let path = review_read_path_of(st, dir);
    let present = path.exists();
    // 4b byte cap: an over-cap file is treated as absent here too (avoids the huge read_to_string alloc);
    // `present` still reflects that a file exists on disk (matches the unparseable-file arm below).
    if selection_file_over_cap(&path) {
        return (BTreeMap::new(), FolderAttrs::default(), present);
    }
    match std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<SelectionFile>(&t).ok()) {
        Some(f) => (f.photos, FolderAttrs { sort: f.sort, resume_shot: f.resume_shot, panel_min: pack_panel_min(f.info_min, f.raw_min, f.info_view) }, present),
        None => (BTreeMap::new(), FolderAttrs::default(), present),
    }
}
/// True if `dir` is a REAL directory we can safely write into — not a symlink/junction (reparse
/// point), which could silently redirect our copies/moves outside the photo folder. `symlink_metadata`
/// does NOT follow the link, so a junction reads as `is_symlink()` (and not `is_dir()`).
pub(crate) fn is_safe_dir(dir: &Path) -> bool {
    match std::fs::symlink_metadata(dir) {
        Ok(m) => m.is_dir() && !m.file_type().is_symlink(),
        Err(_) => false,
    }
}

/// Atomically claim a NEW destination (O_EXCL / Windows CREATE_NEW): returns the open handle, or
/// `AlreadyExists` if it's already there (caller skips) — no `exists()`-then-write TOCTOU window.
pub(crate) fn claim_new(to: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(to)
}

#[cfg(test)]
#[path = "review_file_tests.rs"]
mod tests;

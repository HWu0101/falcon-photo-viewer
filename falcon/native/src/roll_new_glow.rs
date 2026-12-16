//! THE BLUE GLOW ON NEW PHOTOS: its clock. A photo added while Falcon was away is marked NEW (`NewMarks`, handoff
//! 97). The owner, 30 November 2026, asked how a new photo should differ from the current photo's blue outline and when
//! its mark goes away: "have a blue glow (similar to select, but blue) breath and fade in like 3 seconds".
//!
//! - **The look** is `roll_frames.rs` [`super::frames::with_new`]: the selected tile's rim and glow in `Theme.glow-new`.
//! - **The motion** ([`strength`]): the glow breathes (it swells from nothing and eases back, once a second) while the
//!   whole look fades away; [`LIFE`] after it began it is gone and the tile is an ordinary tile.
//! - **When it begins**: when the tile is first drawn in the roll's picture WITH its picture (its thumbnail shown), or,
//!   for a photo that gets none (its file online-only, or its read failed), when that last empty tile is drawn (the
//!   owner, 30 November 2026, the review's O2: the 3 seconds must not play round an empty tile). A NEW photo off the
//!   picture, or in it but still waiting, keeps its mark and plays its glow when it is first drawn so (seen or not
//!   after that, it ends on time). A waiting tile asks for no frame: the arrival of its thumbnail draws one.
//! - **It runs once**: its start is kept beside the marks (`NewMarks::begin`, by the photo's `glow_name`), so a running
//!   glow goes on, never from the beginning, when the roll's picture is made again or a RAW-only photo's mark is renamed
//!   to its JPG's, and an ended one never comes back (the review's O3).
//! - **When the mark ends**: when its glow has ended (`NewMarks::remove`); all marks still go with their Library's top
//!   folder (`RollView`'s `kept_new_marks`).
//!
//! Cost: with no marks a frame is one atomic load and a compare. With marks, the NEW photos of the snapshot are found
//! once per (snapshot content, marks revision), as `Choice::sync` does, a folder's rows again only when its record or
//! its names changed; a frame then looks the tiles in the picture up in that set (no lock, no path). The frame where
//! glows end drops their photos from what was found (`NewGlows::drop_ended`): its work is the number of glows that
//! ended, not the size of their folder. The picture asks for frames only while a glow is alive in it
//! ([`NewGlows::alive`]); a settled Library draws nothing.
use crate::{head_service::PhotoKey, roll_model::{arrivals::{glow_name, MarkedFolder, NewMarks}, RollSnapshot}};
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    path::PathBuf,
    sync::Arc,
};

/// A glow's whole life, in milliseconds ("fade in like 3 seconds").
pub(crate) const LIFE: u64 = 3000;
/// One breath, in milliseconds ("breath": about one a second).
pub(crate) const BREATH: u64 = 1000;

/// The glow `t` milliseconds after it began (`None`: it has ended): the rim fades away over [`LIFE`] (an ease, from
/// full to nothing), and the glow breathes inside that fade, from nothing at the start, full at each half breath.
pub(crate) fn strength(t: u64) -> Option<super::frames::Glow> {
    if t >= LIFE {
        return None;
    }
    let fade = 0.5 * (1.0 + (std::f32::consts::PI * t as f32 / LIFE as f32).cos());
    let breath = 0.5 * (1.0 - (std::f32::consts::TAU * t as f32 / BREATH as f32).cos());
    Some(super::frames::Glow { rim: fade, glow: fade * breath })
}

/// One marked folder as last found in a snapshot: the record and the names its rows were found for, and the rows.
struct Found {
    record: usize,
    names: usize,
    rows: HashSet<u32>,
}

/// A begun glow: when it began, and where its photo was in the snapshot last synced (`drop_ended` checks it is still
/// there before it uses it).
#[derive(Clone, Copy)]
struct Begun {
    start: u64,
    key: PhotoKey,
}

/// The glows that ended in a frame: each photo where it was last seen, with its identity (folder path, `glow_name`).
type EndedAt = Vec<(PhotoKey, Arc<PathBuf>, OsString)>;
/// The folders whose marks a removal changed, each with its names left (`NewMarks::remove`'s answer).
type Changed = Vec<(Arc<PathBuf>, Option<MarkedFolder>)>;

/// The NEW photos of the picture's snapshot and their glows' clocks (one per `Picture`).
#[derive(Default)]
pub(crate) struct NewGlows {
    /// The marks (which, and their revision) and the snapshot content `shown` was found for.
    synced: Option<(usize, u64, usize)>,
    /// The marks were empty at that revision: no snapshot can hold a NEW photo until the revision moves.
    none: bool,
    /// Each marked folder's rows, by folder (the snapshot's key).
    found: HashMap<u32, Found>,
    /// The NEW photos of the synced snapshot, and when each one's glow began (`None`: not drawn yet).
    shown: HashMap<PhotoKey, Option<u64>>,
    /// The glows that have begun and whose marks have not ended yet, by the photo's identity (folder path,
    /// `glow_name`): keys move between snapshots, these do not. Their starts are also kept beside the marks
    /// (`NewMarks::begin`), which outlive this clock.
    begun: HashMap<Arc<PathBuf>, HashMap<OsString, Begun>>,
    /// A glow was alive in the picture at the last frame.
    alive: bool,
    /// The rows a whole-folder pass has looked at (the rows' check that a frame where glows end does none).
    #[cfg(test)]
    pub(crate) rows_walked: usize,
}

impl NewGlows {
    /// Whether a glow was alive in the picture at the last frame (the picture asks for the next one).
    pub(crate) fn alive(&self) -> bool {
        self.alive
    }

    /// Once a frame: follow the marks and the snapshot, end the glows whose time is up (their marks with them), begin
    /// the glows of the NEW photos drawn for the first time with their picture or their last empty tile (`in_view`, the
    /// photos in the picture; `drawn_whole`, whether this frame draws that photo so). The answer: a glow is alive in
    /// the picture.
    pub(crate) fn frame(&mut self, snapshot: &RollSnapshot, marks: Option<&NewMarks>, in_view: &[PhotoKey], drawn_whole: impl Fn(PhotoKey) -> bool, now: u64) -> bool {
        self.alive = false;
        let Some(marks) = marks else { return false };
        self.sync(snapshot, marks);
        if let Some((at, changed)) = self.end(marks, now) {
            self.drop_ended(snapshot, marks, at, &changed);
        }
        if self.shown.is_empty() {
            return false;
        }
        let mut begins = Vec::new();
        for key in in_view {
            let Some(start) = self.shown.get_mut(key) else { continue };
            let start = match *start {
                Some(start) => start,
                None if !drawn_whole(*key) => continue, // still waiting for its picture: no glow, no frame asked
                None => {
                    *start = Some(now);
                    if let Some(node) = snapshot.folders.get(&key.folder) {
                        if let Some(leaf) = node.record.primary_leaf(key.row as usize) {
                            let name = glow_name(leaf).to_owned();
                            self.begun.entry(node.path.clone()).or_default().insert(name.clone(), Begun { start: now, key: *key });
                            begins.push((node.path.clone(), name, now));
                        }
                    }
                    now
                }
            };
            self.alive |= now.saturating_sub(start) < LIFE;
        }
        if !begins.is_empty() {
            marks.begin(&begins);
        }
        self.alive
    }

    /// The NEW photos as this clock holds them, in order (the rows' look).
    #[cfg(test)]
    pub(crate) fn shown_keys(&self) -> Vec<PhotoKey> {
        let mut keys: Vec<PhotoKey> = self.shown.keys().copied().collect();
        keys.sort_by_key(|k| (k.folder, k.row));
        keys
    }

    /// The NEW photos a fresh clock finds in `snapshot` (the rows' reference).
    #[cfg(test)]
    pub(crate) fn found_afresh(snapshot: &RollSnapshot, marks: &NewMarks) -> Vec<PhotoKey> {
        let mut fresh = Self::default();
        fresh.sync(snapshot, marks);
        fresh.shown_keys()
    }

    /// Where `key`'s glow stands at `now` (`None`: not a NEW photo, not begun, or ended).
    pub(crate) fn glow(&self, key: PhotoKey, now: u64) -> Option<super::frames::Glow> {
        if self.shown.is_empty() {
            return None;
        }
        strength(now.saturating_sub(self.shown.get(&key).copied().flatten()?))
    }

    /// The glows whose time is up end, and their photos' marks with them (one removal for the lot). If any did: where
    /// their photos were, and the folders whose marks changed (`NewMarks::remove`'s answer).
    fn end(&mut self, marks: &NewMarks, now: u64) -> Option<(EndedAt, Changed)> {
        if self.begun.is_empty() {
            return None;
        }
        let mut ended: Vec<(Arc<PathBuf>, HashSet<OsString>)> = Vec::new();
        let mut at = Vec::new();
        for (path, names) in &mut self.begun {
            let mut gone = HashSet::new();
            names.retain(|name, begun| {
                let over = now.saturating_sub(begun.start) >= LIFE;
                if over {
                    gone.insert(name.clone());
                    at.push((begun.key, path.clone(), name.clone()));
                }
                !over
            });
            if !gone.is_empty() { ended.push((path.clone(), gone)); }
        }
        self.begun.retain(|_, names| !names.is_empty());
        if ended.is_empty() {
            return None;
        }
        Some((at, marks.remove(&ended)))
    }

    /// The photos whose glows ended leave what was found: out of `shown` and their folders' rows, each folder's names
    /// now the set `remove` left (or the folder gone with its last mark), the synced revision moved past the removal's
    /// own steps. A cost of the glows that ended, not of their folders. If anything else moved the marks meanwhile (the
    /// revision is not exactly the removal's steps on), everything is found again, as on any change of the marks.
    fn drop_ended(&mut self, snapshot: &RollSnapshot, marks: &NewMarks, at: EndedAt, changed: &Changed) {
        let Some((id, revision, content)) = self.synced else { return };
        let moved = revision + changed.len() as u64;
        if id != marks.id() || content != Arc::as_ptr(&snapshot.content) as usize || marks.revision() != moved {
            self.sync(snapshot, marks);
            return;
        }
        for (key, path, name) in at {
            let Some(node) = snapshot.folders.get(&key.folder) else { continue };
            if *node.path != *path || node.record.primary_leaf(key.row as usize).map(glow_name) != Some(name.as_os_str()) {
                continue; // its photo is not where it was last seen: it is not in this snapshot's NEW photos
            }
            self.shown.remove(&key);
            if let Some(found) = self.found.get_mut(&key.folder) {
                found.rows.remove(&key.row);
            }
        }
        for (path, names) in changed {
            let shown = &mut self.shown;
            self.found.retain(|&folder, found| {
                if snapshot.folders.get(&folder).is_none_or(|node| *node.path != **path) {
                    return true;
                }
                match names {
                    Some(names) => {
                        found.names = Arc::as_ptr(names) as usize;
                        true
                    }
                    None => {
                        for &row in &found.rows {
                            shown.remove(&PhotoKey { folder, row });
                        }
                        false
                    }
                }
            });
        }
        self.synced = Some((id, moved, content));
    }

    /// Find the snapshot's NEW photos again if the marks or the snapshot's content changed since the last time.
    fn sync(&mut self, snapshot: &RollSnapshot, marks: &NewMarks) {
        let (id, revision, content) = (marks.id(), marks.revision(), Arc::as_ptr(&snapshot.content) as usize);
        let previous = self.synced.replace((id, revision, content));
        if previous == Some((id, revision, content)) {
            return;
        }
        if previous.is_some_and(|(i, r, _)| i == id && r == revision) && self.none {
            return; // still no marks: no snapshot holds a NEW photo
        }
        if previous.is_some_and(|(i, _, _)| i != id) {
            self.begun.clear(); // another session's marks
        }
        let folders: Vec<(PathBuf, MarkedFolder)> = marks.folders();
        self.none = folders.is_empty();
        let begun = &mut self.begun;
        let mut shown = HashMap::new();
        let mut found = HashMap::new();
        for (&folder, node) in &snapshot.folders {
            let Some((_, names)) = folders.iter().find(|(path, _)| *path == *node.path) else { continue };
            let (record, names_at) = (Arc::as_ptr(&node.record) as usize, Arc::as_ptr(names) as usize);
            let rows = match self.found.remove(&folder) {
                Some(f) if f.record == record && f.names == names_at => f.rows,
                _ => {
                    #[cfg(test)]
                    {
                        self.rows_walked += node.record.len();
                    }
                    (0..node.record.len() as u32)
                        .filter(|&row| node.record.primary_leaf(row as usize).is_some_and(|leaf| names.contains(leaf)))
                        .collect()
                }
            };
            // The starts kept beside the marks: a glow begun under an earlier picture or another name goes on (and one
            // that has ended is ended at once, `end`).
            let kept = if rows.is_empty() { None } else { marks.starts_in(&node.path) };
            for &row in &rows {
                let key = PhotoKey { folder, row };
                let start = kept.as_ref().zip(node.record.primary_leaf(row as usize)).and_then(|(kept, leaf)| {
                    let name: &OsStr = glow_name(leaf);
                    let start = *kept.get(name)?;
                    // A begun glow's photo is where this snapshot has it (`drop_ended` finds it there).
                    begun.entry(node.path.clone()).or_default().insert(name.to_owned(), Begun { start, key });
                    Some(start)
                });
                shown.insert(key, start);
            }
            found.insert(folder, Found { record, names: names_at, rows });
        }
        self.shown = shown;
        self.found = found;
    }
}

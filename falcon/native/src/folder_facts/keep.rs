//! WHAT THE FOLDER FACTS SERVICE REMEMBERS, shared by its names, listing and cover workers. The lock covers
//! bookkeeping only.
//!
//! - A FOLDER'S FACTS ([`Entry`]: its counts, its marks, which photos its pictures come from) and THE FOLDERS INSIDE
//!   A FOLDER with what was learned of each ([`Children`]): for every folder seen this session. Nothing takes them
//!   out but a newer answer for the same folder, so a folder a surface shows is never forgotten, and a year of 150
//!   event folders with the Folders panel and the front page open is listed once. Before 1 December 2026 the store
//!   held 128 folders, fewer than that year has, and a second visit listed 131 of its 152 folders again. Measured
//!   (`measure_tests::measure_the_store`): about 2.6 KiB a folder of two RAW and JPEG pairs, 5.1 MiB for 2000 folders.
//! - THE PICTURES: under a byte budget ([`cover_budget`]); past it the pictures of the folder used longest ago go
//!   first, a folder's pictures together, and its facts stay.
//! - A FOLDER'S WHOLE LISTING, which a cover plan keeps only while one of its first three photos belongs to a name
//!   group whose files have to be read to pair them: at most [`LISTINGS`] folders keep theirs; an older plan reads
//!   its folder again when it needs it (`covers::Plan::refine`).
use super::{covers, Counts, CoverSize, Folder, Marks};
use crate::review_peek::{count_stamp, CountStamp};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::SystemTime,
};

/// The folders whose cover plan may keep the folder's whole listing.
pub(super) const LISTINGS: usize = 128;
const MIB: u64 = 1024 * 1024;

fn cover_budget(ram: u64) -> usize {
    (ram / 128).clamp(48 * MIB, 160 * MIB) as usize
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    modified: SystemTime,
    // None cannot validate marks. A cover search still belongs to this directory listing.
    pub review: Option<CountStamp>,
}

pub(super) fn stamp(folder: &Path, modified: Option<SystemTime>) -> Option<Stamp> {
    let modified = modified?;
    // The review file's own stamp: one question.
    super::stats::asked();
    let review = if crate::support::unsaved_review_bytes(folder).is_none() { count_stamp(folder) } else { None };
    Some(Stamp { modified, review })
}

pub(super) struct Detail {
    pub counts: Counts,
    pub marks: Option<Marks>,
    pub covers: covers::Kept,
}

/// A folder's facts as its last listing gave them.
pub(super) struct Entry {
    stamp: Stamp,
    pub detail: Detail,
}

/// The folders inside one folder, and what the listing code may use again of each (`listing::children`).
pub(super) struct Children {
    pub rows: Arc<[Folder]>,
    /// The parent's own modification time when they were listed.
    pub parent_modified: Option<SystemTime>,
    /// For each row whose answers may be used again: what its own entry said when they were learned, and its place
    /// in `rows`.
    pub settled: HashMap<PathBuf, (super::listing::Seen, usize)>,
}

struct Row {
    entry: Arc<Entry>,
    /// The clock's reading when the folder was last used; its place in [`State::pictured`] while it holds pictures.
    used: u64,
    pictures: [Option<covers::Stored>; 3],
}

#[derive(Default)]
struct CoverBytes {
    used: usize,
    // A buffer's address stays live while any retained slot references it.
    refs: HashMap<usize, usize>,
}

impl CoverBytes {
    fn additional(&self, picture: &covers::Stored) -> usize {
        picture
            .buffers()
            .filter(|bytes| !self.refs.contains_key(&(bytes.as_ptr() as usize)))
            .map(<[u8]>::len)
            .sum()
    }

    fn retain(&mut self, picture: &covers::Stored) {
        for bytes in picture.buffers() {
            let refs = self.refs.entry(bytes.as_ptr() as usize).or_default();
            if *refs == 0 {
                self.used += bytes.len();
            }
            *refs += 1;
        }
    }

    fn release(&mut self, picture: &covers::Stored) {
        for bytes in picture.buffers() {
            let key = bytes.as_ptr() as usize;
            let refs = self.refs.get_mut(&key).expect("retained cover buffer");
            *refs -= 1;
            if *refs == 0 {
                self.refs.remove(&key);
                self.used -= bytes.len();
            }
        }
    }
}

#[derive(Default)]
struct State {
    rows: HashMap<PathBuf, Row>,
    children: HashMap<PathBuf, Arc<Children>>,
    clock: u64,
    /// The folders that hold pictures, least recently used first.
    pictured: BTreeMap<u64, PathBuf>,
    bytes: CoverBytes,
    /// The cover plans that keep their folder's whole listing, oldest first.
    listings: VecDeque<covers::Listing>,
}

impl State {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The folder was used now: its pictures are the last to go.
    fn touch(&mut self, path: &Path) {
        let now = self.tick();
        if let Some(row) = self.rows.get_mut(path) {
            if self.pictured.remove(&row.used).is_some() {
                self.pictured.insert(now, path.to_owned());
            }
            row.used = now;
        }
    }

    fn drop_pictures(&mut self, path: &Path) {
        if let Some(row) = self.rows.get_mut(path) {
            self.pictured.remove(&row.used);
            for picture in row.pictures.iter_mut().filter_map(Option::take) {
                self.bytes.release(&picture);
            }
        }
    }

    fn forget(&mut self, path: &Path) {
        self.drop_pictures(path);
        self.rows.remove(path);
    }

    fn cover_row(&mut self, path: &Path, offer: &covers::Offer) -> Option<&mut Row> {
        self.rows.get_mut(path).filter(|row| row.entry.detail.covers.matches(offer))
    }
}

pub(super) struct Keep {
    generation: AtomicU64,
    state: Mutex<State>,
    cover_budget: usize,
}

impl Default for Keep {
    fn default() -> Self {
        Self::new(cover_budget(falcon_decode::total_ram_bytes().unwrap_or(8_000_000_000)))
    }
}

impl Keep {
    pub fn new(cover_budget: usize) -> Self {
        Self { state: Mutex::default(), cover_budget, generation: AtomicU64::new(0) }
    }

    pub fn window_returned(&self) { self.generation.fetch_add(1, Ordering::AcqRel); }

    pub fn generation(&self) -> u64 { self.generation.load(Ordering::Acquire) }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The folder's facts when its stamp is the one they were learned under; a folder that changed is forgotten.
    pub fn get(&self, path: &Path, stamp: Option<Stamp>) -> Option<Arc<Entry>> {
        let mut state = self.lock();
        let kept = state.rows.get(path)?.entry.clone();
        if stamp != Some(kept.stamp) {
            state.forget(path);
            return None;
        }
        state.touch(path);
        Some(kept)
    }

    pub fn store(&self, path: &Path, stamp: Stamp, detail: Detail) {
        let listing = detail.covers.listing();
        let mut state = self.lock();
        state.forget(path);
        let used = state.tick();
        state.rows.insert(path.to_owned(), Row { entry: Arc::new(Entry { stamp, detail }), used, pictures: Default::default() });
        let mut dropped = Vec::new();
        if let Some(listing) = listing {
            state.listings.push_back(listing);
            while state.listings.len() > LISTINGS {
                dropped.extend(state.listings.pop_front());
            }
        }
        drop(state);
        // Outside the lock: a cover job holds its plan while it asks this store for a picture.
        for listing in dropped {
            listing.release();
        }
    }

    /// The photos the folder was last counted to hold, when its facts are kept.
    pub fn photos(&self, path: &Path) -> Option<usize> {
        self.lock().rows.get(path).map(|row| row.entry.detail.counts.photos)
    }

    pub fn children(&self, parent: &Path) -> Option<Arc<Children>> {
        self.lock().children.get(parent).cloned()
    }

    pub fn store_children(&self, parent: &Path, children: Children) {
        self.lock().children.insert(parent.to_owned(), Arc::new(children));
    }

    pub fn cover(
        &self,
        path: &Path,
        offer: &covers::Offer,
        slot: usize,
        size: CoverSize,
    ) -> Option<covers::Stored> {
        let mut state = self.lock();
        state.cover_row(path, offer)?.pictures[slot].as_ref().filter(|p| p.satisfies(size)).cloned()
    }

    pub fn store_cover(&self, path: &Path, offer: &covers::Offer, slot: usize, picture: covers::Stored) {
        // A ticket can finish a decode after its listing left the store. Its result still
        // reaches the surface, but belongs only to that listing.
        let mut state = self.lock();
        let Some(row) = state.cover_row(path, offer) else { return };
        if row.pictures[slot].as_ref().is_some_and(|old| old.prefer_to(&picture))
            || picture.buffers().map(<[u8]>::len).sum::<usize>() > self.cover_budget
        {
            return;
        }
        if let Some(old) = row.pictures[slot].take() {
            state.bytes.release(&old);
        }
        // The incoming folder is newest. Shed each older folder's pictures as a group, its own last.
        state.touch(path);
        while state.bytes.used + state.bytes.additional(&picture) > self.cover_budget {
            let Some(oldest) = state.pictured.values().next().cloned() else { break };
            state.drop_pictures(&oldest);
        }
        state.bytes.retain(&picture);
        let row = state.rows.get_mut(path).expect("the row looked up above");
        row.pictures[slot] = Some(picture);
        let used = row.used;
        state.pictured.insert(used, path.to_owned());
    }

    #[cfg(test)]
    pub fn kept_folder_count(&self) -> usize {
        self.lock().rows.len()
    }

    #[cfg(test)]
    pub fn kept_cover_bytes(&self) -> usize {
        self.lock().bytes.used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_budget_follows_ram_between_floor_and_ceiling() {
        // Falsifier: use RAM / 64 instead of RAM / 128.
        for (gib, mib) in [(2, 48), (8, 64), (16, 128), (32, 160), (64, 160)] {
            assert_eq!(cover_budget(gib * 1024 * MIB), (mib * MIB) as usize, "{gib} GiB");
        }
    }
}

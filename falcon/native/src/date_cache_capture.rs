//! Session-owned evidence for Library cache transactions. Only workers enumerate rows here;
//! the interface publishes typed settings through a separate atomic slot, without waiting.
//! The lifecycle worker owns scheduling and final retirement; this module performs no IO.

use super::{date_cache_placement::{FolderCount, Limits}, date_cache_write::{Commit, Folder, NewRead, Request}};
use crate::{head_service::PhotoKey, library_record::{DateSlot, FolderRecord, FolderState}};
use std::{collections::{BTreeMap, HashMap, HashSet}, path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}, time::SystemTime};

struct SeenFolder { parent: Option<u32>, children: usize, folder: Folder }
struct Candidate { path_index: usize, modified: Option<SystemTime> }
#[derive(Default)]
struct State {
    folders: BTreeMap<u32, SeenFolder>,
    files: HashSet<PathBuf>,
    above: Option<PathBuf>,
    waiting: HashMap<PhotoKey, Candidate>,
    reads: BTreeMap<PhotoKey, (u64, NewRead)>,
    serial: u64,
    evidence: u64,
    acknowledged: u64,
    walk_ended: bool,
    pass_ended: bool,
    revision: u64,
}
struct Shared { state: Mutex<State>, limits: AtomicU64, wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> }
#[derive(Clone)]
pub(crate) struct Capture(Arc<Shared>);

/// The marker belongs to this request, not to the time its writer eventually replies.
/// Reads accepted after the request was built survive that reply.
#[derive(Clone)]
pub(crate) struct Mark { serial: u64, evidence: u64, keys: Vec<PhotoKey> }
pub(crate) struct Batch { pub(crate) request: Request, pub(crate) mark: Mark }

fn packed(limits: Limits) -> u64 { (u64::from(limits.make()) << 32) | u64::from(limits.keep()) }
impl Capture {
    /// Called by the UI with its loaded Settings values; never consult UI TLS on a worker.
    pub(crate) fn new(limits: Limits) -> Self {
        Self(Arc::new(Shared { state: Mutex::new(State::default()), limits: AtomicU64::new(packed(limits)), wake: Mutex::new(None) }))
    }
    /// A settings change alone neither schedules work nor proves that anything disappeared.
    pub(crate) fn limits(&self, limits: Limits) { self.0.limits.store(packed(limits), Ordering::Relaxed); }
    pub(crate) fn on_ready(&self, wake: Arc<dyn Fn() + Send + Sync>) { *self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake); }
    fn notify(&self) { if let Some(wake) = &*self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) { wake(); } }
    pub(crate) fn observation(&self) -> (u64, bool) {
        let s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.revision, s.walk_ended && (s.waiting.is_empty() || s.pass_ended))
    }
    pub(crate) fn read_pass_ended(&self, displayed_folders: usize) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        // Presentation may omit candidates, but it cannot finish a walk still queued for installation.
        if displayed_folders != s.folders.len() { return; }
        if !s.pass_ended { s.pass_ended = true; if !s.waiting.is_empty() { s.revision += 1; drop(s); self.notify(); } }
    }
    /// Release the final large maps on their owning worker, even if cheap UI handles remain.
    pub(crate) fn retire(&self) {
        let old = std::mem::take(&mut *self.0.state.lock().unwrap_or_else(|e| e.into_inner()));
        drop(old);
    }
    pub(crate) fn above(&self, above: Option<PathBuf>) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        state.above = above;
        state.evidence += 1;
        state.revision += 1;
        drop(state); self.notify();
    }
    /// Called on the walk thread AFTER remembered dates were applied, BEFORE publishing the
    /// record to the UI. This listing includes photos hidden by a view/filter and cloud files.
    pub(crate) fn folder_paths<I>(&self, ix: u32, parent: Option<u32>, path: PathBuf, children: usize,
        record: &FolderRecord<I>, own_file: bool, primary_paths: Vec<(usize, PathBuf)>) {
        self.record_folder(ix, parent, path, children, record, own_file, primary_paths, false);
    }
    /// A new subtree root also changes the child count of its already captured parent. Update
    /// both under one lock, so a cache batch never sees one without the other.
    pub(crate) fn adopted<I>(&self, ix: u32, parent: u32, path: PathBuf, children: usize,
        record: &FolderRecord<I>, primary_paths: Vec<(usize, PathBuf)>) {
        self.record_folder(ix, Some(parent), path, children, record, false, primary_paths, true);
    }
    fn record_folder<I>(&self, ix: u32, parent: Option<u32>, path: PathBuf, children: usize,
        record: &FolderRecord<I>, own_file: bool, primary_paths: Vec<(usize, PathBuf)>, adopted: bool) {
        let complete = record.state == FolderState::Complete;
        let mut paths = Vec::with_capacity(primary_paths.len());
        let mut waiting = Vec::new();
        for (row, primary) in primary_paths {
            if complete && record.date(row) == DateSlot::Unread && !record.picture_cloud(row) {
                waiting.push((PhotoKey { folder: ix, row: row as u32 },
                    Candidate { path_index: paths.len(), modified: record.modified(row) }));
            }
            paths.push(primary);
        }
        let seen = SeenFolder { parent, children,
            folder: Folder { dir: path.clone(), count: FolderCount { parent: None, photos: record.len() as u64 },
                listed: complete.then_some(paths) } };
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        // The walk delivers each identity once. Refuse a duplicate rather than resetting accepted reads.
        if state.folders.contains_key(&ix) { return; }
        if adopted {
            let Some(parent) = parent.and_then(|id| state.folders.get_mut(&id)) else { return };
            parent.children += 1;
        }
        state.waiting.extend(waiting);
        state.folders.insert(ix, seen);
        if own_file { state.files.insert(path); }
        state.evidence += 1;
        state.revision += 1; state.pass_ended = false;
        drop(state); self.notify();
    }
    /// Existing rows keep their accepted reads. A changed primary has its own path and
    /// stamp, so a later answer for that row must never be saved against its old RAW.
    pub(crate) fn append<I>(&self, ix: u32, record: &FolderRecord<I>, paths: Vec<(usize, PathBuf)>,
        mut changed_paths: HashMap<PathBuf, (usize, PathBuf)>) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(seen) = state.folders.get_mut(&ix) else { return };
        let Some(listed) = &mut seen.folder.listed else { return };
        seen.folder.count.photos = record.len() as u64;
        let mut waiting = Vec::new();
        let mut replaced = Vec::new();
        if !changed_paths.is_empty() {
            for (path_index, path) in listed.iter_mut().enumerate() {
                let Some((row, new_path)) = changed_paths.remove(path) else { continue };
                *path = new_path;
                let key = PhotoKey { folder: ix, row: row as u32 };
                replaced.push(key);
                if record.date(row) == DateSlot::Unread && !record.picture_cloud(row) {
                    waiting.push((key, Candidate { path_index, modified: record.modified(row) }));
                }
            }
        }
        for (row, path) in paths {
            if record.date(row) == DateSlot::Unread && !record.picture_cloud(row) {
                waiting.push((PhotoKey { folder: ix, row: row as u32 },
                    Candidate { path_index: listed.len(), modified: record.modified(row) }));
            }
            listed.push(path);
        }
        for key in replaced {
            state.waiting.remove(&key);
            state.reads.remove(&key);
        }
        state.waiting.extend(waiting);
        state.evidence += 1;
        state.revision += 1;
        state.pass_ended = false;
        drop(state);
        self.notify();
    }

    #[cfg(test)]
    pub(crate) fn folder<I>(&self, ix: u32, parent: Option<u32>, path: PathBuf, children: usize,
        record: &FolderRecord<I>, own_file: bool) {
        let paths = record.test_primary_paths(&path);
        self.folder_paths(ix, parent, path, children, record, own_file, paths);
    }
    #[cfg(test)]
    pub(crate) fn listed_storage(&self, ix: u32) -> Vec<usize> {
        let state = self.0.state.lock().unwrap();
        state.folders[&ix].folder.listed.as_ref().unwrap().iter()
            .map(|p| p.as_os_str().as_encoded_bytes().as_ptr() as usize).collect()
    }
    /// Pairing can replace a candidate before the picture worker sees the new listing.
    /// Only the current candidate's file can finish its cache read.
    pub(crate) fn accepted_from(&self, key: PhotoKey, primary: &Path, slot: DateSlot, shape: u8, actually_read: bool) {
        self.accept(key, Some(primary), slot, shape, actually_read);
    }

    #[cfg(test)]
    pub(crate) fn accepted(&self, key: PhotoKey, slot: DateSlot, shape: u8, actually_read: bool) {
        self.accept(key, None, slot, shape, actually_read);
    }

    fn accept(&self, key: PhotoKey, primary: Option<&Path>, slot: DateSlot, shape: u8, actually_read: bool) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(candidate) = state.waiting.get(&key) else { return; };
        let Some(path) = state.folders.get(&key.folder).and_then(|f| f.folder.listed.as_ref())
            .and_then(|paths| paths.get(candidate.path_index)) else { return; };
        if primary.is_some_and(|p| p != path.as_path()) { return; }
        let date = match (actually_read, slot) {
            (true, DateSlot::Known(date)) => Some(Some(date)),
            (true, DateSlot::KnownAbsent) => Some(None),
            _ => None,
        };
        let read = date.zip(candidate.modified).map(|(date, modified)| NewRead { path: path.clone(), modified, date, shape });
        state.waiting.remove(&key);
        state.revision += 1;
        state.pass_ended = false;
        self.notify();
        let Some(read) = read else { return; };
        state.serial += 1;
        let serial = state.serial;
        state.reads.insert(key, (serial, read));
    }
    /// Records termination, including interruption; it is NEVER coverage evidence by itself.
    pub(crate) fn walk_ended(&self) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        s.walk_ended = true; s.revision += 1; drop(s); self.notify();
    }
    /// A scheduling observation only. A hidden folder may still have unread photos; callers can
    /// use their read-pass completion separately, but must not use a view to construct coverage.
    #[cfg(test)]
    pub(crate) fn status(&self) -> (bool, usize, usize, bool) {
        let state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.walk_ended, state.waiting.len(), state.reads.len(), state.evidence > state.acknowledged)
    }
    /// Worker-only: build the operation request from complete listings, never from a displayed
    /// snapshot. Empty NewRead still carries unacknowledged coverage for consolidation.
    pub(crate) fn batch(&self) -> Option<Batch> {
        let state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.folders.is_empty() || (state.reads.is_empty() && state.evidence == state.acknowledged) { return None; }
        let indices: HashMap<_, _> = state.folders.keys().enumerate().map(|(i, &ix)| (ix, i)).collect();
        let mut folders = Vec::with_capacity(indices.len());
        let mut complete = HashMap::new();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&ix, seen) in &state.folders {
            if let Some(parent) = seen.parent { children.entry(parent).or_default().push(ix); }
            folders.push(Folder { dir: seen.folder.dir.clone(), listed: seen.folder.listed.clone(),
                count: FolderCount { photos: seen.folder.count.photos,
                    parent: match seen.parent { Some(p) => Some(*indices.get(&p)?), None => None } } });
        }
        // A complete immediate listing reports its number of subfolders, even those skipped.
        // Every one must have arrived AND be completely listed before claiming its subtree.
        // Failed/unentered/cloud/link branches prevent ancestor coverage; missing IDs are not gone.
        for (&ix, seen) in state.folders.iter().rev() {
            let arrived = children.get(&ix).map_or(&[][..], Vec::as_slice);
            complete.insert(ix, seen.folder.listed.is_some() && arrived.len() == seen.children
                && arrived.iter().all(|child| complete.get(child) == Some(&true)));
        }
        let complete_subtrees = state.folders.iter().filter(|(ix, seen)| complete[ix]
            && seen.parent.is_none_or(|parent| complete.get(&parent) != Some(&true)))
            .map(|(_, seen)| seen.folder.dir.clone()).collect();
        let limits = self.0.limits.load(Ordering::Relaxed);
        Some(Batch { mark: Mark { serial: state.serial, evidence: state.evidence, keys: state.reads.keys().copied().collect() }, request: Request {
            folders, files: state.files.iter().cloned().collect(), above: state.above.clone(),
            limits: Limits::new((limits >> 32) as u32, limits as u32), complete_subtrees,
            // A listing error, even NotFound, may refer to an entry. The walk has no
            // separate positive-gone event; only full subtree proofs establish absent folders.
            gone: Vec::new(),
            reads: state.reads.values().map(|(_, r)| NewRead { path: r.path.clone(), modified: r.modified, date: r.date, shape: r.shape }).collect(),
        } })
    }
    /// A receipt acknowledges only those reads that reached their exact committed home, even
    /// on partial failure. No-op success below MAKE keeps its reads for a growing walk. Only
    /// overall success acknowledges structural evidence; disconnection acknowledges nothing.
    pub(crate) fn acknowledge(&self, mark: Mark, commit: &Commit) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        for &index in &commit.saved_reads {
            let Some(key) = mark.keys.get(index) else { continue; };
            if state.reads.get(key).is_some_and(|(serial, _)| *serial <= mark.serial) { state.reads.remove(key); }
        }
        // A long walk can make a home before finding more inner caches. Keep every actual
        // destination in the inventory for later placement/consolidation, without dirtying it.
        state.files.extend(commit.written.iter().cloned());
        if commit.success { state.acknowledged = state.acknowledged.max(mark.evidence); }
    }
}

#[cfg(test)]
#[path = "date_cache_capture_tests.rs"]
mod tests;

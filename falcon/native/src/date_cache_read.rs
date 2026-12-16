//! Class 1 remembered dates. The walk installs them before publishing a folder's record.
//! All cache IO uses the existing classifier on the session's shared drive queue.
use super::{date_cache_format::{self, Cache, ReadRow}, DateCacheState, DATE_CACHE_NAME};
use crate::{library_record::{DateSlot, FolderRecord}, read_scheduler::{Done, DriveScheduler, Outcome, ReadClass, ReadScheduler}};
use std::{collections::{HashMap, HashSet}, io::Read, path::{Path, PathBuf}, sync::{mpsc, Arc}, time::Duration};

fn load_with(dir: &Path, cloud: impl Fn(&std::fs::Metadata) -> bool,
    read: impl FnOnce(&Path) -> Option<Vec<u8>>) -> Option<Cache> {
    if super::classify_date_cache_with(dir, cloud) != DateCacheState::Ours { return None; }
    date_cache_format::decode(&read(&dir.join(DATE_CACHE_NAME))?)
}

pub(super) fn load(dir: &Path) -> Option<Cache> {
    load_with(dir, falcon_decode::metadata_is_cloud_placeholder, |path| {
        let mut bytes = Vec::new();
        std::fs::File::open(path).ok()?.take(date_cache_format::MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    })
}

pub(crate) struct Remembered {
    pub(crate) dir: PathBuf,
    pub(crate) cache: Cache,
    folders: HashSet<u64>,
}
impl Remembered {
    fn new(dir: PathBuf, cache: Cache) -> Self {
        let folders = cache.rows.iter().map(|r| r.folder).collect();
        Self { dir, cache, folders }
    }
    fn row(&self, path: &Path) -> Option<&ReadRow> {
        self.cache.row(date_cache_format::relative_hash(path.strip_prefix(&self.dir).ok()?)?)
    }
    fn has_folder(&self, dir: &Path) -> bool {
        dir.strip_prefix(&self.dir).ok().and_then(date_cache_format::relative_hash)
            .is_some_and(|hash| self.folders.contains(&hash))
    }
}

pub(crate) struct Reader {
    reads: ReadScheduler<PathBuf, Option<Cache>>,
    done: mpsc::Receiver<Done<PathBuf, Option<Cache>>>,
    /// Includes misses, so each level gets just one cache-file metadata probe.
    pub(crate) files: HashMap<PathBuf, Option<Arc<Remembered>>>,
    pub(crate) above: Option<Arc<Remembered>>,
}
impl Reader {
    pub(crate) fn new(drive: DriveScheduler) -> Self {
        Self::with(drive, |dir| load(dir))
    }
    fn with(drive: DriveScheduler, load: impl Fn(&PathBuf) -> Option<Cache> + Send + Sync + 'static) -> Self {
        let (tx, done) = mpsc::channel();
        // The classifier supplies the file's cloud/metadata check, once. No second path probe.
        let mut reads = ReadScheduler::on(drive, load, |_| false, tx);
        reads.walk_cache = true;
        Self { reads, done, files: HashMap::new(), above: None }
    }
    fn at(&mut self, dir: &Path, cancelled: &dyn Fn() -> bool) -> Option<Arc<Remembered>> {
        if let Some(cached) = self.files.get(dir) { return cached.clone(); }
        if cancelled() { return None; }
        self.reads.submit(dir.to_path_buf(), ReadClass::Date, 0, 0, Vec::new());
        let cache = loop {
            if cancelled() { self.reads.cancel(); return None; }
            match self.done.recv_timeout(Duration::from_millis(20)) {
                Ok(done) => break match done.outcome { Outcome::Read(cache) => cache, _ => None },
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        };
        let value = cache.map(|cache| Arc::new(Remembered::new(dir.to_path_buf(), cache)));
        self.files.insert(dir.to_path_buf(), value.clone());
        value
    }
    /// Start ABOVE the opened top. Local-only/foreign/cloud files do not stop the climb.
    pub(crate) fn ancestors(&mut self, root: &Path, cancelled: &dyn Fn() -> bool) {
        for dir in root.ancestors().skip(1) {
            if cancelled() { break; }
            if let Some(file) = self.at(dir, cancelled).filter(|f| f.cache.is_tree()) {
                self.above = Some(file);
                break;
            }
        }
    }
    /// Parent walk results precede their descendants. A deeper tree file replaces the tree
    /// source for its entire subtree, even when it has no row for a particular photo.
    pub(crate) fn folder_paths<I>(&mut self, dir: &Path, record: &mut FolderRecord<I>,
        paths: &[(usize, PathBuf)], cancelled: &dyn Fn() -> bool) {
        let own = self.at(dir, cancelled);
        let tree = dir.ancestors().find_map(|p| self.files.get(p).and_then(|v| v.clone())
            .filter(|f| f.cache.is_tree()));
        if own.is_none() && tree.is_none() { return; }
        for (row, path) in paths {
            if cancelled() { return; }
            let row = *row;
            // A Date taken file contributes its own folder only; never its descendants.
            let remembered = own.as_ref().and_then(|f| f.row(path))
                .or_else(|| tree.as_ref().and_then(|f| f.row(path)));
            if let Some(saved) = remembered {
                if record.modified(row).and_then(super::date_cache_nanos) == Some(saved.modified) {
                    record.set_date(row, saved.date.map_or(DateSlot::KnownAbsent, DateSlot::Known));
                    record.set_aspect(row, saved.shape);
                } else if !record.picture_cloud(row) {
                    if let Some(date) = saved.date { record.set_estimate(row, date, true); }
                    record.read_early(row);
                }
            } else if !record.picture_cloud(row) && own.iter().chain(tree.iter()).any(|f| f.has_folder(dir)) {
                record.read_early(row);
            }
        }
    }
    #[cfg(test)]
    fn folder<I>(&mut self, dir: &Path, record: &mut FolderRecord<I>, cancelled: &dyn Fn() -> bool) {
        let paths = record.test_primary_paths(dir);
        self.folder_paths(dir, record, &paths, cancelled);
    }
}

#[cfg(test)]
#[path = "date_cache_read_tests.rs"]
mod tests;

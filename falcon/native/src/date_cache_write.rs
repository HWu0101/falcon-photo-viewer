//! Library cache transactions on the existing writer FIFO, submitted by the session cache worker.
//! Names exist only in this worker request; the saved format remains numeric.

use super::{date_cache_format::{self as format, Cache, ReadRow}, date_cache_placement::{self as placement, Destination, FolderCount, Limits}, date_cache_read, WriteMsg};
use std::{collections::{BTreeMap, HashMap, HashSet}, path::{Path, PathBuf}, sync::mpsc, time::SystemTime};

/// The walk's population count and an independently completed immediate-folder listing.
/// None means unentered, interrupted or failed: it never proves any photo is gone.
/// Paths are primary photo paths (RAW+JPEG once), including cloud placeholders, without opening them.
pub(crate) struct Folder {
    pub dir: PathBuf,
    pub count: FolderCount,
    pub listed: Option<Vec<PathBuf>>,
}

/// A result of a NEW actual metadata read, including "read, no date". Never construct this
/// from an estimate or merely from a restored Known row. Keep it pending until a successful ack.
pub(crate) struct NewRead {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub date: Option<i64>,
    pub shape: u8,
}

pub(crate) struct Request {
    /// Parent-before-child, same topology and logical-photo counts as the single placement rule.
    pub folders: Vec<Folder>,
    /// Cache hits from Reader.files. Current bytes are reloaded on the FIFO, not captured here,
    /// so another queued writer's untouched rows are preserved. Include unflagged files too.
    pub files: Vec<PathBuf>,
    pub above: Option<PathBuf>,
    pub limits: Limits,
    /// Every directory below these roots was successfully enumerated, with no interruption,
    /// unentered/cloud branch or failed listing. Allows an absent saved folder hash to be pruned
    /// when the entire source cache's subtree is covered. A walk-end event alone is NOT this proof.
    pub complete_subtrees: Vec<PathBuf>,
    /// Exact folders positively proved gone by the walk. Absence from folders is NOT evidence.
    pub gone: Vec<PathBuf>,
    pub reads: Vec<NewRead>,
}

#[derive(Debug, Default)]
pub(crate) struct Commit {
    /// True only when all needed guarded atomic writes succeeded (or there was nothing to do).
    /// False keeps structural work pending; saved_reads still receipts earlier successful homes.
    pub success: bool,
    /// Indices into THIS Request.reads whose exact rows are now in a committed home (or were
    /// already identical there). May be nonempty on partial failure; below-MAKE reads are absent.
    pub saved_reads: Vec<usize>,
    pub written: Vec<PathBuf>,
    /// The existing removal queue accepted these AFTER successful destination writes. This is
    /// not a removal-completion ack; the ordinary writer barrier drains those messages.
    pub removals_queued: Vec<PathBuf>,
    pub retained: Vec<PathBuf>,
}

/// Worker submission, returning a real completion channel. Do not block the UI awaiting it.
/// The existing pending-removal/closing lock orders acceptance with Date taken's removals.
pub(crate) fn submit(request: Request) -> mpsc::Receiver<Commit> {
    let (ack, done) = mpsc::channel();
    let pending = super::DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if request.folders.iter().any(|f| pending.refuses_write(&f.dir))
        || request.above.as_ref().is_some_and(|dir| pending.refuses_write(dir)) {
        let _ = ack.send(Commit::default());
        return done;
    }
    let message = WriteMsg::LibraryDateCache { request, ack };
    let fallback = match super::WRITER.get() {
        Some(writer) => writer.tx.send(message).err().map(|e| e.0),
        None => Some(message),
    };
    if let Some(WriteMsg::LibraryDateCache { request, ack }) = fallback {
        let _ = ack.send(commit(request));
    }
    done
}

struct Listing<'a> { index: usize, photos: HashMap<u64, &'a Path> }
struct Coverage<'a> {
    folders: HashMap<u64, Listing<'a>>,
    gone: HashSet<u64>,
    whole: bool,
}
enum RowPlace<'a> { Live(usize, &'a Path), Gone, Opaque }
impl<'a> Coverage<'a> {
    fn new(request: &'a Request, root: &Path) -> Option<Self> {
        let mut folders = HashMap::new();
        for (index, folder) in request.folders.iter().enumerate() {
            let (Ok(relative), Some(paths)) = (folder.dir.strip_prefix(root), &folder.listed) else { continue; };
            let mut photos = HashMap::new();
            for path in paths {
                photos.insert(format::relative_hash(path.strip_prefix(root).ok()?)?, path.as_path());
            }
            folders.insert(format::relative_hash(relative)?, Listing { index, photos });
        }
        let gone = request.gone.iter().filter_map(|dir| dir.strip_prefix(root).ok().and_then(format::relative_hash)).collect();
        let whole = request.complete_subtrees.iter().any(|dir| root.starts_with(dir));
        Some(Self { folders, gone, whole })
    }
    fn locate(&self, row: &ReadRow) -> RowPlace<'a> {
        if let Some(folder) = self.folders.get(&row.folder) {
            return folder.photos.get(&row.key).map_or(RowPlace::Gone, |path| RowPlace::Live(folder.index, path));
        }
        if self.whole || self.gone.contains(&row.folder) { RowPlace::Gone } else { RowPlace::Opaque }
    }
}

fn destination(request: &Request, owner: Destination) -> Option<&Path> {
    match owner { Destination::Folder(i) => Some(&request.folders.get(i)?.dir), Destination::Above => request.above.as_deref() }
}
fn rebase(mut row: ReadRow, path: &Path, root: &Path) -> Option<ReadRow> {
    #[cfg(test)]
    REBASED_ROWS.with(|n| n.set(n.get() + 1));
    let relative = path.strip_prefix(root).ok()?;
    row.key = format::relative_hash(relative)?;
    row.folder = format::relative_hash(relative.parent()?)?;
    Some(row)
}

struct Write { dir: PathBuf, cache: Cache }
struct Prepared { writes: Vec<Write>, remove: Vec<PathBuf>, retained: Vec<PathBuf>, reads: HashMap<PathBuf, Vec<usize>> }

#[cfg(test)]
thread_local! {
    static REBASED_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static NEW_READ_FOLDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Pure construction after current files have been classified/read. No source is changed while
/// coverage, rebasing, counts or capacity are being checked.
fn prepare(request: &Request, current: &HashMap<PathBuf, Cache>) -> Option<Prepared> {
    if request.folders.is_empty() { return None; }
    let top = &request.folders[0].dir;
    // A session cannot certify any ancestor's unvisited part of the tree. In particular an
    // above-file rewrite must never interpret the opened subtree's completion as global coverage.
    if request.complete_subtrees.iter().chain(&request.gone).any(|dir| !dir.starts_with(top)) { return None; }
    let counts: Vec<_> = request.folders.iter().map(|f| f.count).collect();
    placement::place(&counts, request.limits, request.above.is_some())?;
    let indices: HashMap<_, _> = request.folders.iter().enumerate().map(|(i, f)| (f.dir.as_path(), i)).collect();
    if indices.len() != request.folders.len() { return None; }
    for (i, folder) in request.folders.iter().enumerate() {
        if !folder.dir.is_absolute() || (i > 0 && folder.dir.parent() != Some(request.folders[folder.count.parent?].dir.as_path()))
            || folder.listed.as_ref().is_some_and(|paths| paths.iter().any(|p| p.parent() != Some(folder.dir.as_path()))) { return None; }
    }
    if request.above.as_ref().is_some_and(|dir| dir == top || !top.starts_with(dir) || !current.get(dir).is_some_and(Cache::is_tree)) { return None; }
    let mut coverage = HashMap::new();
    for dir in current.keys() { coverage.insert(dir.as_path(), Coverage::new(request, dir)?); }
    let mut retained = vec![false; counts.len()];
    // Unwalked saved folders keep the ENTIRE inner file and its subtree at its existing root.
    for (dir, cache) in current.iter().filter(|(_, cache)| cache.is_tree()) {
        if let Some(&i) = indices.get(dir.as_path()) {
            if cache.rows.iter().any(|r| matches!(coverage[dir.as_path()].locate(r), RowPlace::Opaque)) {
                retained[i] = true;
            }
        }
    }
    // Preserve deeper existing precedence under a retained home. Retention never creates a file.
    for i in 0..counts.len() {
        if request.folders[i].dir.ancestors().skip(1).any(|p| indices.get(p).is_some_and(|&j| retained[j]))
            && current.get(&request.folders[i].dir).is_some_and(Cache::is_tree) { retained[i] = true; }
    }
    let placement = placement::place_with_retained(&counts, request.limits, request.above.is_some(), &retained)?;
    if placement.files.iter().any(|file| file.photos > format::MAX_ROWS as u64) { return None; }
    let mut targets: HashSet<PathBuf> = placement.files.iter().map(|f| request.folders[f.folder].dir.clone()).collect();
    if let Some(above) = &request.above { targets.insert(above.clone()); }
    let mut rows: HashMap<PathBuf, BTreeMap<u64, ReadRow>> = targets.iter().map(|dir| (dir.clone(), BTreeMap::new())).collect();
    // Every listed photo was checked above to be an immediate child of its folder.
    // The deepest existing tree therefore applies to the whole listing.
    let deepest: Vec<_> = request.folders.iter().map(|f|
        f.dir.ancestors().find(|dir| current.get(*dir).is_some_and(Cache::is_tree))
    ).collect();
    let mut homes_with_reads = HashSet::<&Path>::new();
    let mut moved = HashSet::<PathBuf>::new();
    let mut moved_from = HashSet::<PathBuf>::new();
    let mut blocked_sources = HashSet::<PathBuf>::new();
    let mut merge_sources = HashSet::<PathBuf>::new();
    let mut sources: Vec<_> = current.iter().collect();
    sources.sort_by_key(|(dir, _)| dir.components().count());
    for (dir, cache) in sources {
        if !cache.is_tree() && !targets.contains(dir) { continue; }
        let mut all_moved = true;
        for &row in &cache.rows {
            match coverage[dir.as_path()].locate(&row) {
                RowPlace::Opaque => { rows.get_mut(dir)?.insert(row.key, row); all_moved = false; }
                RowPlace::Gone => {}
                RowPlace::Live(index, path) => {
                    // A deeper existing tree owns its whole subtree, even for missing keys.
                    if cache.is_tree() && deepest[index].is_some_and(|p| p != dir) { continue; }
                    let target = if cache.is_tree() { destination(request, placement.owners[index])? } else { dir };
                    if !targets.contains(target) {
                        // No receiving file can commit these rows. Keep the old copy at its
                        // unchanged root, including when that root is rewritten for other reads.
                        if let Some(old) = rows.get_mut(dir) { old.insert(row.key, row); }
                        else { blocked_sources.insert(dir.clone()); }
                        all_moved = false; continue;
                    }
                    // Coverage located this row by its folder and photo hashes relative to
                    // dir. They already have their destination values when the home stays put.
                    let row = if target == dir { row } else { rebase(row, path, target)? };
                    rows.get_mut(target)?.insert(row.key, row);
                    if target != dir { moved.insert(target.to_path_buf()); moved_from.insert(dir.clone()); } else { all_moved = false; }
                }
            }
        }
        if cache.is_tree() && !targets.contains(dir) && all_moved {
            // Complete coverage is a structural change even if every source row was proved
            // gone. The existing destination must commit before that source can be removed.
            if let Some(&index) = indices.get(dir.as_path()) {
                let target = destination(request, placement.owners[index])?;
                if targets.contains(target) { moved.insert(target.to_path_buf()); }
            }
            merge_sources.insert(dir.clone());
        }
    }
    if moved_from.iter().any(|dir| blocked_sources.contains(dir)) { return None; }
    let listed: HashSet<_> = request.folders.iter().filter_map(|f| f.listed.as_ref()).flatten().collect();
    let mut saved_reads: HashMap<&Path, Vec<usize>> = HashMap::new();
    let mut folders_with_reads = vec![false; counts.len()];
    for (read_index, read) in request.reads.iter().enumerate() {
        let index = *indices.get(read.path.parent()?)?;
        if !listed.contains(&read.path) { return None; }
        let target = destination(request, placement.owners[index])?;
        if !targets.contains(target) { continue; }
        let row = ReadRow::from_read(read.path.strip_prefix(target).ok()?, read.modified, read.date, read.shape)?;
        rows.get_mut(target)?.insert(row.key, row);
        saved_reads.entry(target).or_default().push(read_index);
        if std::mem::replace(&mut folders_with_reads[index], true) { continue; }
        #[cfg(test)]
        NEW_READ_FOLDERS.with(|n| n.set(n.get() + 1));
        homes_with_reads.insert(target);
        // Moving rows into a deeper keeper also changes the old source's contents. That source
        // can rewrite after the deeper destination succeeds, since dates in its tree were read.
        for ancestor in request.folders[index].dir.ancestors() {
            if current.get(ancestor).is_some_and(Cache::is_tree) && targets.contains(ancestor) {
                homes_with_reads.insert(ancestor);
            }
            if indices.get(ancestor).is_some_and(|&i| retained[i]) { break; }
        }
    }
    let mut writes = Vec::new();
    for (dir, rows) in rows {
        if current.contains_key(&dir) && !homes_with_reads.contains(dir.as_path()) && !moved.contains(&dir) && !moved_from.contains(&dir) {
            // Only a genuinely unchanged home is a no-op. First complete coverage must commit
            // newly possible consolidation even when all dates came from existing caches.
            continue;
        }
        if rows.is_empty() && !current.contains_key(&dir) { continue; }
        let flags = current.get(&dir).map_or(0, |c| c.flags) | format::TREE;
        let cache = Cache { flags, rows: rows.into_values().collect() };
        if cache.rows.len() > format::MAX_ROWS { return None; }
        if current.get(&dir) == Some(&cache) && !moved.contains(&dir) && !moved_from.contains(&dir) { continue; }
        writes.push(Write { dir, cache });
    }
    // Destinations below an existing source must succeed before that source drops moved rows.
    writes.sort_by_key(|w| std::cmp::Reverse(w.dir.components().count()));
    let wrote: HashSet<_> = writes.iter().map(|w| w.dir.as_path()).collect();
    let remove = merge_sources.into_iter().filter(|dir| {
        indices.get(dir.as_path()).and_then(|&i| destination(request, placement.owners[i])).is_some_and(|p| wrote.contains(p))
    }).collect();
    let reads = saved_reads.into_iter().map(|(dir, indices)| (dir.to_owned(), indices)).collect();
    Some(Prepared { writes, remove, reads, retained: retained.iter().enumerate().filter(|(_, keep)| **keep)
        .map(|(i, _)| request.folders[i].dir.clone()).collect() })
}

pub(super) fn commit(request: Request) -> Commit {
    commit_with(request, date_cache_read::load, super::write_date_cache, super::send_date_cache_removals)
}

pub(super) fn commit_queued(request: Request, followups: &mut std::collections::VecDeque<WriteMsg>) -> Commit {
    commit_with(request, date_cache_read::load, super::write_date_cache,
        |dirs| super::send_date_cache_removals_to(dirs, Some(followups)))
}

fn commit_with(request: Request, mut load: impl FnMut(&Path) -> Option<Cache>,
    mut write: impl FnMut(&Path, &[u8]) -> bool, mut remove: impl FnMut(Vec<PathBuf>)) -> Commit {
    let mut result = Commit::default();
    let counts: Vec<_> = request.folders.iter().map(|f| f.count).collect();
    let Some(initial) = placement::place(&counts, request.limits, request.above.is_some()) else { return result; };
    let mut probes: HashSet<_> = request.files.iter().cloned().collect();
    probes.extend(initial.files.iter().map(|f| request.folders[f.folder].dir.clone()));
    probes.extend(request.above.iter().cloned());
    let mut current = HashMap::new();
    for dir in probes { if let Some(cache) = load(&dir) { current.insert(dir, cache); } }
    let Some(prepared) = prepare(&request, &current) else { return result; };
    result.retained = prepared.retained;
    // Encode every file before touching any source. Capacity/invalid data cannot cause half a plan.
    let Some(bytes): Option<Vec<_>> = prepared.writes.iter().map(|w| format::encode(&w.cache)).collect() else { return result; };
    // A target without a write already holds the identical rows. Receipt indices name the
    // exact destination chosen by the ONE placement rule, never an ancestor-prefix guess.
    let changed: HashSet<_> = prepared.writes.iter().map(|job| &job.dir).collect();
    for (dir, reads) in &prepared.reads {
        if !changed.contains(dir) { result.saved_reads.extend(reads); }
    }
    for (job, bytes) in prepared.writes.iter().zip(bytes) {
        if !write(&job.dir, &bytes) { return result; }
        result.written.push(job.dir.clone());
        if let Some(reads) = prepared.reads.get(&job.dir) { result.saved_reads.extend(reads); }
    }
    result.success = true;
    result.removals_queued = prepared.remove;
    if !result.removals_queued.is_empty() { remove(result.removals_queued.clone()); }
    result
}

#[cfg(test)]
pub(super) fn commit_without_writes(request: Request) -> Commit {
    commit_with(request, date_cache_read::load, |_, _| panic!("unchanged visit reached writer"),
        |_| panic!("unchanged visit reached removal"))
}

#[cfg(test)]
#[path = "date_cache_write_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "date_cache_receipt_tests.rs"]
mod receipt_tests;

//! New photos belong to the open walk. The watcher and the window only enqueue hints.
//! The walk coordinator owns all directory evidence and all changes to pending membership.
use super::{take_in::Request, *};
use falcon_decode::{
    walk::{ListedParent, RootFacts},
    Shot, SubDir, WalkListing,
};
use std::{
    ffi::{OsStr, OsString},
    io,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Keep the explicit-add and by-situation choices alongside the shipped policy.
pub(crate) enum Policy {
    Hold,
    OnReturn,
    BySituation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    Wait,
    Offer,
    Add,
}

pub(crate) const NEW_PHOTO_POLICY: Policy = Policy::OnReturn;

impl Policy {
    pub(crate) fn when(self, returning: bool) -> When {
        match (self, returning) {
            (Self::Hold, _) | (Self::BySituation, false) => When::Offer,
            (Self::OnReturn, false) => When::Wait,
            (_, true) => When::Add,
        }
    }
}

/// A writer claims its actual destination folders before starting. Its receipt and the
/// queued take-in share the claim, including when the initiating roll has been parked.
#[derive(Clone, Debug)]
pub(crate) struct OwnOutputs(Arc<HashSet<PathBuf>>);

static WRITING: Mutex<Vec<std::sync::Weak<HashSet<PathBuf>>>> = Mutex::new(Vec::new());

impl OwnOutputs {
    pub(crate) fn claim(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let paths = Arc::new(paths.into_iter()
            .map(|path| super::take_in::leaf_key(&path).into_owned())
            .collect());
        let mut writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        writing.retain(|job| job.strong_count() != 0);
        writing.push(Arc::downgrade(&paths));
        Self(paths)
    }

    fn includes(&self, path: &Path) -> bool {
        path.ancestors().any(|dir| self.0.contains(super::take_in::leaf_key(dir).as_ref()))
    }

    pub(super) fn writing(path: &Path) -> bool {
        WRITING.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter_map(std::sync::Weak::upgrade).any(|job| Self(job).includes(path))
    }

    pub(super) fn keep_for(paths: &[PathBuf]) -> Vec<Self> {
        WRITING.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(std::sync::Weak::upgrade)
            .map(Self).filter(|job| paths.iter().any(|p| job.includes(p))).collect()
    }
}

#[derive(Default)]
pub(super) struct Dirty {
    paths: HashSet<PathBuf>,
    verify: bool,
    queued: bool,
}
impl Dirty {
    pub(super) fn on_return() -> Self {
        Self {
            verify: true,
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub(super) struct Shared {
    dirty: Mutex<Dirty>,
    count: AtomicUsize,
    pub(super) restart: AtomicBool,
}
impl Shared {
    pub(super) fn take(&self) -> Dirty {
        std::mem::take(&mut *self.dirty.lock().unwrap_or_else(|e| e.into_inner()))
    }
    pub(super) fn publish(&self, count: usize) {
        self.count.store(count, Ordering::Release);
    }
}
#[derive(Clone)]
pub(crate) struct Events {
    pub(super) tx: mpsc::Sender<Request>,
    shared: Arc<Shared>,
}
impl Events {
    pub(super) fn new(tx: mpsc::Sender<Request>, shared: Arc<Shared>) -> Self {
        Self { tx, shared }
    }

    fn queue(&self, change: impl FnOnce(&mut Dirty)) {
        let mut dirty = self.shared.dirty.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut dirty);
        if !std::mem::replace(&mut dirty.queued, true) {
            let _ = self.tx.send(Request::Check);
        }
    }
    pub(crate) fn changed(&self, path: PathBuf) {
        self.queue(|dirty| {
            if dirty.paths.len() >= 4096 {
                dirty.paths.clear();
                dirty.verify = true;
            } else {
                dirty.paths.insert(path);
            }
        });
    }
    pub(crate) fn verify(&self) {
        self.queue(|dirty| dirty.verify = true);
    }
    pub(super) fn take_restart(&self) -> bool {
        self.shared.restart.swap(false, Ordering::AcqRel)
    }
    pub(super) fn count(&self) -> usize {
        self.shared.count.load(Ordering::Acquire)
    }
    pub(super) fn add(&self, marks: NewMarks) -> bool {
        // A return check can be ahead of this call in the queue. It may find the first
        // pending photo, even though the view still reads zero.
        self.tx.send(Request::AddPending(marks)).is_ok()
    }
}

/// File identity survives a fresh walk of the same root. The worker builds each union
/// outside the lock; reading a tile only borrows its file name and does two lookups.
pub(crate) type MarkedFolder = Arc<HashSet<OsString>>;
type PrimaryChange = (OsString, OsString);

/// The photos marked NEW (added while the person was away), by folder path and primary file name. A clone shares them.
/// `revision` moves on every change, so the interface sees a change with one atomic load (the Library's blue glow on
/// new photos, `roll_new_glow.rs`, re-reads them only then); a photo's mark ends when its glow has ended (`remove`).
#[derive(Clone, Default)]
pub(crate) struct NewMarks {
    map: Arc<Mutex<HashMap<PathBuf, MarkedFolder>>>,
    revision: Arc<AtomicU64>,
    /// When each NEW photo's glow began, by folder path and the photo's [`glow_name`]: beside the marks, so a running
    /// glow keeps its time when the roll's picture is made again (a walk again, a drive refresh, the folder watcher's
    /// reset) and when a RAW-only photo's mark is renamed to its JPG's. Kept after the glow has ended, so it never
    /// begins again for that photo; they go with the marks (the Library's top folder).
    starts: Arc<Mutex<HashMap<PathBuf, HashMap<OsString, u64>>>>,
}

/// A NEW photo's name among the glows' start times (`NewMarks::starts`): its file name without its extension, the same
/// for a RAW-only photo before and after its JPG arrives (the mark's name changes then, `include_pairs`).
pub(crate) fn glow_name(name: &OsStr) -> &OsStr {
    Path::new(name).file_stem().unwrap_or(name)
}

impl NewMarks {
    /// Which marks these are (clones share it): a session's model has its own.
    pub(crate) fn id(&self) -> usize {
        Arc::as_ptr(&self.map) as usize
    }
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    fn bump(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
    }
    /// Every marked folder and its names, under one lock (the names are shared, not copied).
    pub(crate) fn folders(&self) -> Vec<(PathBuf, MarkedFolder)> {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(path, names)| (path.clone(), names.clone())).collect()
    }
    /// The glows of these photos (folder path, [`glow_name`]s) began at these times; a start already known stays.
    pub(crate) fn begin(&self, begun: &[(Arc<PathBuf>, OsString, u64)]) {
        let mut starts = self.starts.lock().unwrap_or_else(|e| e.into_inner());
        for (path, name, at) in begun {
            starts.entry(path.to_path_buf()).or_default().entry(name.clone()).or_insert(*at);
        }
    }
    /// When the glows in this folder began, by [`glow_name`] (a copy: read when the glows' clock finds the NEW photos).
    pub(crate) fn starts_in(&self, path: &Path) -> Option<HashMap<OsString, u64>> {
        self.starts.lock().unwrap_or_else(|e| e.into_inner()).get(path).cloned()
    }
    /// The marks of these photos (folder path, [`glow_name`]s) end: their glows have ended. Each folder's new set is
    /// built outside the lock, as `include_pairs` builds its unions. The answer: each folder this changed, with its new
    /// names (`None`: no mark is left in it); the revision moved once for each (the glow's clock follows its own removal
    /// without finding the folder's photos again).
    pub(crate) fn remove(&self, ended: &[(Arc<PathBuf>, HashSet<OsString>)]) -> Vec<(Arc<PathBuf>, Option<MarkedFolder>)> {
        let mut changed = Vec::new();
        for (path, names) in ended {
            loop {
                let Some(previous) = self.map.lock().unwrap_or_else(|e| e.into_inner()).get(path.as_path()).cloned() else { break };
                let kept: HashSet<OsString> = previous.iter().filter(|n| !names.contains(glow_name(n))).cloned().collect();
                if kept.len() == previous.len() { break; }
                let kept = (!kept.is_empty()).then(|| Arc::new(kept));
                let mut latest = self.map.lock().unwrap_or_else(|e| e.into_inner());
                if latest.get(path.as_path()).is_some_and(|current| Arc::ptr_eq(current, &previous)) {
                    match &kept {
                        Some(kept) => { latest.insert(path.to_path_buf(), kept.clone()); }
                        None => { latest.remove(path.as_path()); }
                    }
                    self.bump();
                    changed.push((path.clone(), kept));
                    break;
                }
            }
        }
        changed
    }
    /// A photo marked as the walk marks it (the rows of the glow).
    #[cfg(test)]
    pub(crate) fn mark(&self, path: &Path, name: &OsStr) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let mut names: HashSet<OsString> = map.get(path).map(|n| (**n).clone()).unwrap_or_default();
        names.insert(name.to_owned());
        map.insert(path.to_owned(), Arc::new(names));
        self.bump();
    }
    pub(super) fn include(&self, path: &Path, added: MarkedFolder, control: &WalkControl) {
        self.include_pairs(path, added, &[], control);
    }

    fn include_pairs(&self, path: &Path, added: MarkedFolder, promoted: &[PrimaryChange], control: &WalkControl) {
        if added.is_empty() && promoted.is_empty() { return; }
        let mut latest = self.map.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let Some(previous) = latest.get(path).cloned() else {
                if !added.is_empty() && !control.cancelled() {
                    latest.insert(path.to_owned(), added);
                    self.bump();
                }
                return;
            };
            drop(latest);
            // A marked RAW-only photo acquires a new primary name with its finished file.
            let mut combined: HashSet<_> = previous.union(&added).cloned().collect();
            for (raw, jpg) in promoted {
                if previous.contains(raw) {
                    combined.remove(raw);
                    combined.insert(jpg.clone());
                }
            }
            latest = self.map.lock().unwrap_or_else(|e| e.into_inner());
            if control.cancelled() { return; }
            if latest.get(path).is_some_and(|current| Arc::ptr_eq(current, &previous)) {
                latest.insert(path.to_owned(), Arc::new(combined));
                self.bump();
                return;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, shown: &RollSnapshot, photo: PhotoKey) -> bool {
        let Some(node) = shown.folders.get(&photo.folder) else {
            return false;
        };
        let Some(leaf) = node.record.primary_leaf(photo.row as usize) else {
            return false;
        };
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&*node.path)
            .is_some_and(|names| names.contains(leaf))
    }

    /// Every mark ends at once (the rows; in the app a mark ends with its glow, `remove`, or with its Library's top
    /// folder).
    #[cfg(test)]
    pub(crate) fn clear(&self) {
        let old = std::mem::take(&mut *self.map.lock().unwrap_or_else(|e| e.into_inner()));
        if !old.is_empty() { self.bump(); }
        drop(old);
    }
}

/// The first file identifies a split finished image even when another file later shares its stem.
pub(super) fn leaf(shot: &Shot) -> Option<&OsStr> {
    shot.jpg.as_deref().or(shot.raw.as_deref())?.file_name()
}

// Directory-entry facts only. A matching signature is a reason to withhold a NEW mark,
// never evidence that two rows are the same photo. Zero means the listing lacked facts.
fn signature(scan: &falcon_decode::FolderScan, path: &Path) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let Some((len, time)) = scan.metadata.get(path).and_then(|m| Some((m.len(), m.modified().ok()?))) else {
        return 0;
    };
    let mut hash = DefaultHasher::new();
    (len, time).hash(&mut hash);
    hash.finish().max(1)
}

// Packed physical names. Only the eight-byte comparison signature accompanies each file.
#[derive(Default)]
struct Files {
    names: Vec<u8>,
    signatures: Vec<u64>,
}
impl Files {
    fn push(&mut self, path: &Path, scan: &falcon_decode::FolderScan) {
        if let Some(name) = path.file_name() {
            self.names.extend_from_slice(name.as_encoded_bytes());
            self.names.push(0);
            self.signatures.push(signature(scan, path));
        }
    }
    fn iter(&self) -> impl Iterator<Item = (&[u8], u64)> {
        self.names.split(|b| *b == 0).zip(self.signatures.iter().copied())
    }
}

// Compare both physical files of a pending photo when a rename forces a fresh walk.
pub(super) type Pending = HashMap<OsString, [u64; 2]>;

pub(super) fn shot_signatures(scan: &falcon_decode::FolderScan, shot: &Shot) -> [u64; 2] {
    let first = shot.jpg.as_ref().or(shot.raw.as_ref()).map_or(0, |p| signature(scan, p));
    [first, shot.raw.as_ref().filter(|_| shot.jpg.is_some()).map_or(first, |p| signature(scan, p))]
}

struct Folder {
    parent: ListedParent,
    stamp: Option<SystemTime>,
    members: Files,
    paired_raw: Files,
    children: HashSet<OsString>,
    pending: Pending,
    pairs: PairChanges,
    missing: bool,
    gone: HashSet<u64>,
}

#[derive(Default)]
struct PairChanges {
    grown: bool,
    promoted: Vec<PrimaryChange>,
    split: HashSet<OsString>,
}

impl Folder {
    fn new(result: &FolderResult, installed: bool) -> Option<Self> {
        let walk::FolderState::Complete(listing) = &result.state else {
            return None;
        };
        let mut folder = Self {
            parent: result.listed_parent()?,
            stamp: listing.directory_stamp,
            members: Files::default(),
            paired_raw: Files::default(),
            children: HashSet::new(),
            pending: Pending::new(),
            pairs: PairChanges::default(),
            missing: false,
            gone: HashSet::new(),
        };
        for shot in &listing.scan.shots {
            if installed {
                folder.remember(shot, &listing.scan);
            } else if let Some(name) = leaf(shot) {
                folder.pending.insert(name.to_owned(), shot_signatures(&listing.scan, shot));
            }
        }
        Some(folder)
    }
    fn remember(&mut self, shot: &Shot, scan: &falcon_decode::FolderScan) {
        if let Some(primary) = shot.jpg.as_ref().or(shot.raw.as_ref()) {
            self.members.push(primary, scan);
        }
        if let (Some(_), Some(raw)) = (&shot.jpg, &shot.raw) {
            self.paired_raw.push(raw, scan);
        }
    }
    fn needs_take_in(&self) -> bool {
        !self.pending.is_empty() || self.pairs.grown
    }

    fn relisted(&mut self, scan: &falcon_decode::FolderScan) {
        let members: HashSet<_> = self.members.iter().map(|(name, _)| name).collect();
        let paired: HashSet<_> = self.paired_raw.iter().map(|(name, _)| name).collect();
        let mut found = HashSet::new();
        self.pending.clear();
        self.pairs = PairChanges::default();
        self.missing = false;
        for shot in &scan.shots {
            let Some(primary) = leaf(shot) else { continue };
            let raw = shot.raw.as_deref().and_then(Path::file_name);
            let names = shot.jpg.iter().chain(&shot.raw).filter_map(|p| p.file_name())
                .map(OsStr::as_encoded_bytes);
            found.extend(names);
            let known_primary = members.contains(primary.as_encoded_bytes());
            let known = known_primary
                || raw.is_some_and(|r| members.contains(r.as_encoded_bytes()));
            if known {
                if let (Some(_), Some(raw)) = (&shot.jpg, raw) {
                    if !known_primary {
                        self.pairs.promoted.push((raw.to_owned(), primary.to_owned()));
                    }
                    if !known_primary || !paired.contains(raw.as_encoded_bytes()) {
                        self.pairs.grown = true;
                    }
                }
            } else if shot.jpg.is_none() && paired.contains(primary.as_encoded_bytes()) {
                // The ordinary scan can give the finished file to a different RAW.
                self.pairs.split.insert(primary.to_owned());
            } else {
                self.pending.insert(primary.to_owned(), shot_signatures(scan, shot));
            }
        }
        self.gone = self.members.iter().chain(self.paired_raw.iter())
            .filter(|(name, _)| !found.contains(name)).map(|(_, stamp)| stamp).collect();
    }
}

#[derive(Default)]
pub(super) struct Inventory {
    folders: HashMap<PathBuf, Folder>,
    pub(super) restarting: bool,
    // Numbers in an unaccepted subtree are only for classifying its children.
    next: usize,
}
impl Inventory {
    pub(super) fn installed(&mut self, result: &FolderResult) {
        self.next = self.next.max(result.ix + 1);
        self.record(result, true);
    }
    fn record(&mut self, result: &FolderResult, installed: bool) {
        let Some(mut folder) = Folder::new(result, installed) else {
            return;
        };
        if let Some(old) = self.folders.get_mut(&result.path) {
            folder.children = std::mem::take(&mut old.children);
        }
        if let Some(parent) = result.path.parent().and_then(|p| self.folders.get_mut(p)) {
            if let Some(name) = result.path.file_name() {
                parent.children.insert(name.to_owned());
            }
        }
        self.folders.insert(result.path.clone(), folder);
    }

    /// Clear only this branch. Displayed rows stay in the roll even after an outside deletion.
    pub(super) fn missing(&mut self, path: PathBuf, held: &HashMap<PathBuf, Option<ListedParent>>) {
        let mut missing = vec![path];
        while let Some(path) = missing.pop() {
            let Some(folder) = self.folders.get_mut(&path) else {
                continue;
            };
            folder.pending.clear();
            folder.pairs = PairChanges::default();
            folder.missing = true;
            folder.gone = folder.members.iter().chain(folder.paired_raw.iter()).map(|(_, stamp)| stamp).collect();
            folder.stamp = None;
            missing.extend(folder.children.iter().map(|leaf| path.join(leaf)));
            if !held.contains_key(&path) {
                self.folders.remove(&path);
                if let Some(parent) = path.parent().and_then(|p| self.folders.get_mut(p)) {
                    if let Some(name) = path.file_name() {
                        parent.children.remove(name);
                    }
                }
            }
        }
    }
    pub(super) fn count(&self) -> usize {
        self.folders.iter().filter(|(p, f)| !f.pending.is_empty() && !OwnOutputs::writing(p))
            .map(|(_, f)| f.pending.len()).sum()
    }
    pub(super) fn pending(&self) -> Vec<PathBuf> {
        self.folders
            .iter()
            .filter(|(p, f)| f.needs_take_in() && !OwnOutputs::writing(p))
            .map(|(p, _)| p.clone())
            .collect()
    }
    pub(super) fn names(&self, path: &Path) -> Option<&Pending> {
        Some(&self.folders.get(path)?.pending)
    }
    /// Recheck the directory that is about to publish. A writer can move a file
    /// between the discovery pass and the ordinary pairing pass.
    pub(super) fn prepare_members(&mut self, path: &Path, scan: &falcon_decode::FolderScan) -> HashSet<OsString> {
        let folder = self.folders.get_mut(path).unwrap();
        let wanted = std::mem::take(&mut folder.pending);
        folder.relisted(scan);
        folder.pending.keys().filter(|name| wanted.contains_key(*name)).cloned().collect()
    }

    /// Rebuild the packed membership from the accepted listing. A RAW can now be
    /// secondary where it used to be primary. Files first seen during acceptance wait.
    pub(super) fn accepted(&mut self, path: &Path, accepted: Arc<HashSet<OsString>>, scan: &falcon_decode::FolderScan,
        marks: &NewMarks, control: &WalkControl) -> Option<HashSet<OsString>> {
        let folder = self.folders.get_mut(path).unwrap();
        if !folder.pairs.grown && accepted.is_empty() { return None; }
        let pairs = std::mem::take(&mut folder.pairs);
        folder.members = Files::default();
        folder.paired_raw = Files::default();
        for shot in &scan.shots {
            if leaf(shot).is_some_and(|p| !folder.pending.contains_key(p) || accepted.contains(p)) {
                folder.remember(shot, scan);
            }
        }
        folder.relisted(scan);
        marks.include_pairs(path, accepted, &pairs.promoted, control);
        Some(pairs.split)
    }

    pub(super) fn has_pending_changes(&self) -> bool {
        self.folders.iter().any(|(path, folder)| folder.needs_take_in() && !OwnOutputs::writing(path))
    }

    /// If a displayed address disappeared, an add must use the ordinary fresh walk.
    /// Directory entries distinguish unrelated arrivals from possible moves without
    /// touching a photo. Missing or indistinguishable facts leave the photo unmarked.
    pub(super) fn stale(&self) -> bool {
        self.folders.values().any(|f| f.missing || !f.gone.is_empty())
    }

    pub(super) fn mark_before_restart(&mut self, marks: &NewMarks, control: &WalkControl) {
        let gone: HashSet<_> = self.folders.values().flat_map(|f| f.gone.iter().copied()).collect();
        for (path, folder) in &mut self.folders {
            if folder.needs_take_in() && !OwnOutputs::writing(path) {
                let arrived = folder.pending.iter()
                    .filter(|(_, stamps)| !gone.contains(&0) && stamps.iter().all(|s| *s != 0 && !gone.contains(s)))
                    .map(|(name, _)| name.clone()).collect();
                marks.include_pairs(path, Arc::new(arrived), &folder.pairs.promoted, control);
            }
            folder.pending.clear();
            folder.pairs = PairChanges::default();
        }
        self.restarting = true;
    }

    pub(super) fn left_pending(&mut self, path: &Path, names: Pending) {
        if let Some(folder) = self.folders.get_mut(path) {
            folder.pending = names;
        }
    }

    pub(super) fn check<L: Lister>(
        &mut self,
        dirty: Dirty,
        root: &Path,
        held: &HashMap<PathBuf, Option<ListedParent>>,
        lister: &Arc<L>,
        config: &WalkConfig,
        control: &WalkControl,
    ) {
        if self.restarting { return; }
        // A moved-in tree may report only its top folder, or only a file deep inside it.
        let mut dirs = BTreeMap::new();
        if dirty.verify {
            dirs.extend(self.folders.keys().cloned().map(|path| (path, false)));
        }
        for path in dirty.paths {
            if !path.starts_with(root) {
                continue;
            }
            if let Some(dir) = path.ancestors().find(|p| self.folders.contains_key(*p)) {
                dirs.insert(dir.to_owned(), true);
            }
        }
        let entries = Arc::new(Entries(lister.clone()));
        let mut stamps = HashMap::new();
        for (dir, forced) in dirs {
            if control.cancelled() {
                return;
            }
            let Some(folder) = self.folders.get(&dir) else {
                continue;
            };
            if folder.missing && dir != root { continue; }
            let stamp = match directory_stamp(lister.as_ref(), root, &dir, &mut stamps) {
                Ok(stamp) => stamp,
                Err(e) => {
                    if e.kind() == io::ErrorKind::NotFound {
                        self.missing(dir, held);
                    }
                    continue;
                }
            };
            if !forced && stamp.is_some() && stamp == folder.stamp {
                continue;
            }
            if OwnOutputs::writing(&dir) { continue; }
            let parent = folder.parent;
            let Ok(listing) = lister.entries(&dir, &[], &|| control.cancelled()) else {
                continue;
            };
            if OwnOutputs::writing(&dir) { continue; }
            let folder = self.folders.get_mut(&dir).unwrap();
            folder.stamp = stamp;
            folder.relisted(&listing.scan);
            let children: HashSet<_> = listing.subdirs.into_iter().map(|sub| sub.name).collect();
            let removed: Vec<_> = folder
                .children
                .difference(&children)
                .map(|leaf| dir.join(leaf))
                .collect();
            for child in removed {
                self.missing(child, held);
            }
            for name in children {
                let child = dir.join(name);
                if OwnOutputs::writing(&child) {
                    // A refused or empty job may release this directory without a take-in.
                    self.folders.get_mut(&dir).unwrap().stamp = None;
                    continue;
                }
                if let Some(known) = self.folders.get_mut(&child) {
                    known.missing = false;
                    continue;
                }
                if held.contains_key(&child) {
                    continue;
                }
                let first = self.next;
                let mut receive = |result: FolderResult| {
                    self.next = self.next.max(result.ix + 1);
                    if !OwnOutputs::writing(&result.path) { self.record(&result, false); }
                };
                if let Some(end) = walk::walk_new(
                    entries.clone(),
                    &child,
                    parent,
                    first,
                    config,
                    control,
                    &mut receive,
                ) {
                    super::take_in::finish(entries.clone(), end, config, control, receive);
                }
            }
        }
    }
}

/// Stop at a missing, linked or cloud-only ancestor before asking about any child.
pub(super) fn safe_stamp<L: Lister>(
    lister: &L,
    root: &Path,
    path: &Path,
) -> io::Result<Option<SystemTime>> {
    directory_stamp(lister, root, path, &mut HashMap::new())
}

type Stamps = HashMap<PathBuf, Result<Option<SystemTime>, io::ErrorKind>>;

fn directory_stamp<L: Lister>(
    lister: &L,
    root: &Path,
    path: &Path,
    stamps: &mut Stamps,
) -> io::Result<Option<SystemTime>> {
    // One metadata probe per distinct directory in a return check, parents first.
    let mut stamp = None;
    let mut ancestors: Vec<_> = path
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .collect();
    if ancestors.last().copied() != Some(root) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    while let Some(dir) = ancestors.pop() {
        let value = if let Some(value) = stamps.get(dir) {
            *value
        } else {
            let value = lister.listing_stamp(dir).map_err(|e| e.kind());
            stamps.insert(dir.to_owned(), value);
            value
        };
        stamp = value?;
    }
    Ok(stamp)
}

/// New subtrees use the walk's ordinary classification, cancellation and budgets with header reads disabled.
struct Entries<L>(Arc<L>);
impl<L: Lister> Lister for Entries<L> {
    fn root(&self, path: &Path) -> RootFacts {
        self.0.root(path)
    }
    fn stamp(&self, dir: &Path) -> io::Result<Option<SystemTime>> {
        self.0.stamp(dir)
    }
    fn list(
        &self,
        dir: &Path,
        markers: &[&str],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        self.0.stamp(dir)?;
        self.0.entries(dir, markers, cancel)
    }
    fn entry(
        &self,
        parent: &Path,
        name: &OsStr,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<Option<SubDir>> {
        self.0.entry(parent, name, cancel)
    }
}

/// An accepted delta for an existing folder. The model worker merges it into the current
/// record, so even dates and marks delivered after the listing started are carried forward.
pub(super) struct Members {
    pub(super) ix: u32,
    pub(super) scan: falcon_decode::FolderScan,
    pub(super) accepted: Arc<HashSet<OsString>>,
    pub(super) split: HashSet<OsString>,
    pub(super) capture: Option<crate::support::date_cache_capture::Capture>,
}
impl Members {
    pub(super) fn extend(self, node: &Node) -> Node {
        let mut shots = node.record.shots(&node.path);
        let before = shots.len();
        let known: HashMap<_, _> = shots
            .iter()
            .enumerate()
            .filter_map(|(row, s)| Some((leaf(s)?.to_owned(), row)))
            .collect();
        use crate::library_record::RowFiles;
        let mut files = vec![RowFiles::Same; before];
        let mut changed_paths = HashMap::new();
        let picture = |s: &Shot| s.jpg.as_ref().filter(|_| s.has_jpg).or(s.raw.as_ref()).cloned();
        let mut seen = vec![false; before];
        let mut order = Vec::with_capacity(before + self.accepted.len() + self.split.len());
        let picture_files = crate::support::PictureFileStates::from_scan(&self.scan);
        for shot in self.scan.shots {
            let Some(name) = leaf(&shot) else { continue };
            let previous = known
                .get(name)
                .or_else(|| known.get(shot.raw.as_ref()?.file_name()?));
            let row = if let Some(&row) = previous {
                // Preserve the physical row even if the shared-stem naming pass added a
                // suffix or the ordinary walk paired its RAW with a different finished file.
                let old = &shots[row];
                files[row] = if old.jpg == shot.jpg && old.raw == shot.raw
                    && old.has_jpg == shot.has_jpg && old.has_raw == shot.has_raw {
                    RowFiles::Same
                } else if (old.jpg.is_none() && shot.jpg.is_some() && old.raw == shot.raw)
                    || (old.raw.is_none() && shot.raw.is_some() && old.jpg == shot.jpg) {
                    RowFiles::GainedPartner
                } else {
                    RowFiles::Repaired
                };
                if self.capture.is_some() && files[row] != RowFiles::Same {
                    if let Some(old_path) = picture(old) {
                        if let Some(new_path) = picture(&shot).filter(|p| *p != old_path) {
                            changed_paths.insert(old_path, (row, new_path));
                        }
                    }
                }
                seen[row] = true;
                shots[row] = shot;
                row
            } else if self.accepted.contains(name) || self.split.contains(name) {
                let row = shots.len();
                shots.push(shot);
                row
            } else {
                continue;
            };
            order.push(row as u32);
        }
        // Removing old rows is a different operation. They stay addressable after this add.
        order.extend((0..before).filter(|&row| !seen[row]).map(|row| row as u32));
        let mut record =
            FolderRecord::from_listing(node.record.folder, node.record.tags, &shots, |p| {
                self.scan
                    .metadata
                    .get(p)
                    .map(|m| (crate::library_record::FileFacts::of(m), m.created().ok()))
            });
        record.picture_files = picture_files;
        record.keep_existing_rows(&node.record, &files);
        record.set_scan_order(order);
        if let Some(capture) = self.capture {
            let start = node.record.len();
            let paths = shots[start..]
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let primary = s.jpg.as_ref().filter(|_| s.has_jpg).or(s.raw.as_ref())?;
                    Some((start + i, primary.clone()))
                })
                .collect();
            capture.append(self.ix, &record, paths, changed_paths);
        }
        Node {
            record: Arc::new(record),
            number_plan: Arc::new(crate::support::plan_from_shots(&shots)),
            placement_ready: false,
            ..node.clone()
        }
    }
}

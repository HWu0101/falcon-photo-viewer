//! Library rating intentions normally receive a replay journal before their review commits.
//! A journal failure retains the intentions in memory while the primary review still saves.
use crate::{
    review_peek::{self, ReviewPeek},
    support,
};
use falcon_decode::Shot;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::{Arc, LazyLock, Mutex},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Rating {
    stars: u8,
    raw: Option<Member>,
    finished: Option<Member>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum Member {
    Text(String),
    #[cfg(windows)]
    Native(Vec<u16>),
    #[cfg(unix)]
    Native(Vec<u8>),
}
impl Member {
    fn capture(name: &OsStr) -> Self {
        if let Some(text) = name.to_str() {
            return Self::Text(text.to_owned());
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self::Native(name.encode_wide().collect())
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::Native(name.as_bytes().to_vec())
        }
    }
    fn name(&self) -> std::borrow::Cow<'_, OsStr> {
        match self {
            Self::Text(s) => std::borrow::Cow::Borrowed(s.as_ref()),
            #[cfg(windows)]
            Self::Native(data) => {
                use std::os::windows::ffi::OsStringExt;
                OsString::from_wide(data).into()
            }
            #[cfg(unix)]
            Self::Native(data) => {
                use std::os::unix::ffi::OsStringExt;
                OsString::from_vec(data.clone()).into()
            }
        }
    }
}
pub(crate) type Changes = HashMap<String, Rating>;

/// Keep the edit hot path independent of filename lengths, including while sync is off.
/// Expand only a net change actually submitted for a folder, using its retained identities.
#[derive(Default)]
pub(crate) struct Deltas(HashMap<crate::identity::ShotId, (u8, u8)>);
impl Deltas {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn record(&mut self, edit: crate::review_store::Edited) {
        let stars = edit.after.rating.clamp(0, 5) as u8;
        let before = self
            .0
            .get(&edit.id)
            .map_or(edit.before.rating.clamp(0, 5) as u8, |r| r.0);
        if before == stars {
            self.0.remove(&edit.id);
        } else {
            self.0.insert(edit.id, (before, stars));
        }
    }
    pub(crate) fn targets(&self, shots: &[Shot], index: &crate::identity::ShotIndex) -> Changes {
        let member = |p: &Path| p.file_name().map(Member::capture);
        self.0
            .iter()
            .filter_map(|(id, &(_, stars))| {
                let shot = shots.get(index.position_of(*id)?)?;
                Some((
                    shot.name.clone(),
                    Rating {
                        stars,
                        raw: shot.raw.as_deref().and_then(member),
                        finished: shot.jpg.as_deref().and_then(member),
                    },
                ))
            })
            .collect()
    }
}

/// The producer can take longer to serialize the next folder than the writer takes to
/// commit the first. A worker that sees an open submission waits for its FIFO end marker
/// before starting those folders' sidecars. If the whole submission is already queued,
/// the worker's usual primary-first order suffices and no marker is sent.
#[derive(Default, Debug)]
pub(crate) struct Submission(std::sync::atomic::AtomicU8);
impl Submission {
    const OPEN: u8 = 0;
    const SEEN: u8 = 1;
    const FINISHED: u8 = 2;

    fn seen(&self) -> bool {
        self.0
            .compare_exchange(Self::OPEN, Self::SEEN, Ordering::AcqRel, Ordering::Acquire)
            != Err(Self::FINISHED)
    }
}

#[derive(Default)]
struct Producer {
    end: Option<(Arc<Submission>, std::sync::mpsc::Sender<support::WriteMsg>)>,
}
thread_local! {
    static PRODUCER: std::cell::RefCell<Option<Producer>> = const { std::cell::RefCell::new(None) };
}

/// Nested save passes share the outer producer's submission. A photo-view save and a
/// pass without a Library rating packet neither allocate a token nor send a message.
pub(crate) struct SubmissionGuard;
impl SubmissionGuard {
    pub(crate) fn begin(multiple: bool) -> Option<Self> {
        if !multiple {
            return None;
        }
        PRODUCER.with_borrow_mut(|slot| {
            if slot.is_some() {
                return None;
            }
            *slot = Some(Producer::default());
            Some(Self)
        })
    }
}
impl Drop for SubmissionGuard {
    fn drop(&mut self) {
        if let Some((token, tx)) = PRODUCER.with_borrow_mut(Option::take).and_then(|p| p.end) {
            if token
                .0
                .compare_exchange(
                    Submission::OPEN,
                    Submission::FINISHED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                let _ = tx.send(support::WriteMsg::FinishRatingSubmission(token));
            }
        }
    }
}

pub(crate) fn submission(
    tx: &std::sync::mpsc::Sender<support::WriteMsg>,
) -> Option<Arc<Submission>> {
    PRODUCER.with_borrow_mut(|slot| {
        let producer = slot.as_mut()?;
        let end = producer
            .end
            .get_or_insert_with(|| (Arc::default(), tx.clone()));
        Some(end.0.clone())
    })
}

/// While a folder is waiting its turn, keep one snapshot and the last rating per photo.
/// A file-action barrier or an ordinary save to that folder closes the preceding interval.
#[derive(Debug)]
pub(crate) struct Packet {
    dir: PathBuf,
    body: Mutex<Option<Payload>>,
}
#[derive(Debug)]
pub(crate) struct Payload {
    pub(crate) submission: Option<Arc<Submission>>,
    pub(crate) root: Option<PathBuf>,
    pub(crate) data: Arc<[u8]>,
    pub(crate) ticket: u64,
    pub(crate) changes: Arc<Changes>,
}
static WAITING: LazyLock<Mutex<HashMap<PathBuf, Arc<Packet>>>> = LazyLock::new(Mutex::default);
static MAY_WAIT: AtomicBool = AtomicBool::new(false);
impl Packet {
    pub(crate) fn send(
        tx: &std::sync::mpsc::Sender<support::WriteMsg>,
        dir: &Path,
        mut new: Payload,
    ) -> Result<(), Payload> {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(packet) = waiting.get(dir) {
            let mut body = packet.body.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut old) = body.take() {
                let changes = Arc::make_mut(&mut old.changes);
                for (name, rating) in Arc::unwrap_or_clone(new.changes) {
                    changes.insert(name, rating);
                }
                new.changes = old.changes;
                new.submission = new.submission.or(old.submission);
            }
            *body = Some(new);
            return Ok(());
        }
        let packet = Arc::new(Self {
            dir: dir.to_owned(),
            body: Mutex::new(Some(new)),
        });
        queued(dir);
        if tx
            .send(support::WriteMsg::LibraryRatings(packet.clone()))
            .is_err()
        {
            unqueue(dir);
            return Err(packet
                .body
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("unsent packet"));
        }
        waiting.insert(dir.to_owned(), packet);
        MAY_WAIT.store(true, Ordering::Release);
        Ok(())
    }
    pub(crate) fn take(self: Arc<Self>) -> (PathBuf, Payload) {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        if waiting
            .get(&self.dir)
            .is_some_and(|p| Arc::ptr_eq(p, &self))
        {
            waiting.remove(&self.dir);
        }
        MAY_WAIT.store(!waiting.is_empty(), Ordering::Release);
        (
            self.dir.clone(),
            self.body
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("one writer packet"),
        )
    }
}
pub(crate) fn seal(dir: &Path) {
    if !MAY_WAIT.load(Ordering::Acquire) {
        return;
    }
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    waiting.remove(dir);
    MAY_WAIT.store(!waiting.is_empty(), Ordering::Release);
}
pub(crate) fn boundary<R>(send: impl FnOnce() -> R) -> R {
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    waiting.clear();
    MAY_WAIT.store(false, Ordering::Release);
    send()
}

// Recovered work can be retried, but only this process's Library edits participate in close.
#[derive(Default)]
struct Status {
    queued: usize,
    working: bool,
    failed: bool,
    quiet_failed: bool,
    retry: bool,
}
static STATUS: LazyLock<Mutex<HashMap<PathBuf, Status>>> = LazyLock::new(Mutex::default);
fn update(dir: &Path, f: impl FnOnce(&mut Status)) {
    let mut map = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    let state = map.entry(dir.to_owned()).or_default();
    f(state);
    if state.queued == 0 && !state.working && !state.failed && !state.quiet_failed && !state.retry {
        map.remove(dir);
    }
}
pub(crate) fn queued(dir: &Path) {
    update(dir, |s| s.queued += 1);
}
pub(crate) fn unqueue(dir: &Path) {
    update(dir, |s| s.queued = s.queued.saturating_sub(1));
}
pub(crate) fn outstanding() -> Vec<(PathBuf, bool)> {
    STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, s)| s.queued > 0 || s.working || s.failed)
        .map(|(dir, s)| (dir.clone(), s.failed))
        .collect()
}
pub(crate) fn claim_retries() -> Vec<PathBuf> {
    STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter_mut()
        .filter_map(|(dir, s)| {
            if !(s.failed || s.quiet_failed) || s.retry || s.working || s.queued != 0 {
                return None;
            }
            s.retry = true;
            Some(dir.clone())
        })
        .collect()
}
pub(crate) fn release_retry(dir: &Path) {
    update(dir, |s| s.retry = false);
}

pub(crate) fn journal_root() -> Option<PathBuf> {
    support::config_dir().map(|p| p.join("rating-writes"))
}

#[derive(Deserialize, Serialize)]
struct Journal {
    dir: PathBuf,
    changes: Changes,
    // A detached Mac volume can leave an empty mount directory behind. Remember even
    // nonstandard mount locations while the source is accessible.
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume: Option<PathBuf>,
}
impl Journal {
    fn new(dir: PathBuf, changes: Changes) -> Self {
        #[cfg(target_os = "macos")]
        let volume = {
            use falcon_decode::walk::{DiskLister, Lister};
            dir.canonicalize().ok().and_then(|source| {
                source
                    .ancestors()
                    .find(|p| DiskLister.root(p).volume_root)
                    .map(Path::to_owned)
            })
        };
        Self {
            dir,
            changes,
            #[cfg(target_os = "macos")]
            volume,
        }
    }

    /// Only retire a missing folder's journal when its drive or share can answer.
    fn volume_attached(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            use falcon_decode::walk::{DiskLister, Lister};
            // Older journals predate the saved mount path. Finder mounts removable
            // volumes and shares in /Volumes; the startup volume is rooted at /.
            let volume = self.volume.as_deref().unwrap_or_else(|| {
                self.dir
                    .ancestors()
                    .find(|p| p.parent() == Some(Path::new("/Volumes")))
                    .unwrap_or(Path::new("/"))
            });
            // The startup volume can also be reached through a symlink in /Volumes.
            volume.canonicalize().is_ok_and(|p| DiskLister.root(&p).volume_root)
        }
        #[cfg(not(target_os = "macos"))]
        self.dir.ancestors().last().is_some_and(Path::is_dir)
    }
}
struct Locked {
    path: PathBuf,
    handle: File,
}
impl Locked {
    fn create(root: &Path, journal: &Journal) -> io::Result<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(root)?;
        loop {
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let pending = root.join(format!("{}-{time}-{serial}.pending", std::process::id()));
            let creating = pending.with_extension("creating");
            let mut handle = File::create_new(&creating)?;
            // A second Falcon may start during the write. Publish the complete locked file only.
            let result = (|| {
                // A concurrent startup may have claimed this name in the interval
                // between create_new and lock. Its cleanup only holds the lock to unlink.
                handle.lock()?;
                let mut buffer = io::BufWriter::new(&mut handle);
                serde_json::to_writer(&mut buffer, journal)?;
                buffer.flush()?;
                drop(buffer);
                falcon_decode::file_io::sync_file(&handle)?;
                fs::rename(&creating, &pending)
            })();
            if let Err(e) = result {
                drop(handle);
                if matches!(creating.try_exists(), Ok(false)) {
                    // Startup removed it before we locked it. Publish under a fresh name.
                    continue;
                }
                let _ = fs::remove_file(&creating);
                return Err(e);
            }
            return Ok(Self {
                path: pending,
                handle,
            });
        }
    }
    fn retire(&self) -> io::Result<()> {
        // Open files permit deletion on Windows; the lock covers retirement on both platforms.
        fs::remove_file(&self.path)
    }
}

type OfflineRatings = (Option<PathBuf>, Arc<Changes>);
static OFFLINE: LazyLock<Mutex<HashMap<PathBuf, OfflineRatings>>> = LazyLock::new(Mutex::default);

/// If the writer is unavailable, the normal inline path still saves the review. Retain
/// the latest intention per photo until a writer can retry this folder in this process.
pub(crate) fn keep_offline(dir: &Path, root: Option<PathBuf>, changes: Arc<Changes>) {
    let mut offline = OFFLINE.lock().unwrap_or_else(|e| e.into_inner());
    match offline.entry(dir.to_owned()) {
        std::collections::hash_map::Entry::Occupied(mut entry) => {
            let (old_root, old) = entry.get_mut();
            if root.is_some() {
                *old_root = root;
            }
            Arc::make_mut(old).extend(Arc::unwrap_or_clone(changes));
        }
        std::collections::hash_map::Entry::Vacant(entry) => {
            entry.insert((root, changes));
        }
    }
    update(dir, |s| s.failed = true);
}

struct Debt {
    root: Option<PathBuf>,
    journal: Journal,
    file: Option<Locked>,
    sequence: u64,
    recovered: bool,
}
pub(crate) struct FolderBarrier {
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) ack: Box<dyn Fn(bool)>,
}

#[derive(Default)]
pub(crate) struct Writer {
    producing: HashMap<PathBuf, Arc<Submission>>,
    sequence: u64,
    passes: HashMap<PathBuf, VecDeque<(usize, String)>>,
    ready: VecDeque<PathBuf>,
    ordinary: HashMap<PathBuf, HashMap<PathBuf, u64>>,
    folders: HashMap<PathBuf, Vec<Debt>>,
}
impl Writer {
    fn restore_offline(&mut self, dir: &Path) {
        let held = OFFLINE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(dir);
        if let Some((root, changes)) = held {
            self.add(root, dir.to_owned(), Arc::unwrap_or_clone(changes));
        }
    }
    fn add(&mut self, root: Option<PathBuf>, dir: PathBuf, changes: Changes) {
        self.sequence += 1;
        let debts = self.folders.entry(dir.clone()).or_default();
        if let Some(root) = &root {
            for debt in debts
                .iter_mut()
                .filter(|d| d.file.is_none() && d.root.is_none())
            {
                debt.root = Some(root.clone());
            }
        }
        debts.push(Debt {
            journal: Journal::new(dir, changes),
            file: None,
            root,
            sequence: self.sequence,
            recovered: false,
        });
    }
    pub(crate) fn finish_submission(&mut self, submission: &Arc<Submission>) {
        submission.0.store(Submission::FINISHED, Ordering::Release);
        self.producing
            .retain(|_, token| !Arc::ptr_eq(token, submission));
    }

    pub(crate) fn stage(
        &mut self,
        root: Option<PathBuf>,
        dir: PathBuf,
        changes: Changes,
        submission: Option<Arc<Submission>>,
    ) {
        if let Some(token) = submission.filter(|s| s.seen()) {
            self.producing.insert(dir.clone(), token);
        }
        self.restore_offline(&dir);
        update(&dir, |s| {
            s.queued = s.queued.saturating_sub(1);
            s.working = true;
        });
        self.add(root, dir.clone(), changes);
        self.prepare(&dir);
    }
    fn prepare(&mut self, dir: &Path) {
        for debt in self
            .folders
            .get_mut(dir)
            .into_iter()
            .flatten()
            .filter(|d| d.file.is_none())
        {
            if let Some(root) = &debt.root {
                debt.file = Locked::create(root, &debt.journal).ok();
            }
        }
    }
    fn cancel_pass(&mut self, dir: &Path) {
        if self.passes.remove(dir).is_some() {
            self.ready.retain(|d| d != dir);
        }
    }

    pub(crate) fn review_failed(&mut self, dir: &Path) {
        if self.folders.contains_key(dir) {
            self.cancel_pass(dir);
            self.finish_status(dir);
        }
    }

    fn finish_status(&self, dir: &Path) {
        let debts = self.folders.get(dir).map_or(&[][..], Vec::as_slice);
        update(dir, |s| {
            s.failed = debts.iter().any(|d| !d.recovered);
            s.quiet_failed = debts.iter().any(|d| d.recovered);
            s.working = false;
        });
    }

    pub(crate) fn saved(&mut self, dir: &Path, bytes: &[u8]) {
        if !self.folders.contains_key(dir) {
            return;
        }
        match support::parse_selection(bytes) {
            Ok(file) => self.schedule(dir, &file.photos),
            Err(_) => self.review_failed(dir),
        }
    }

    fn schedule(&mut self, dir: &Path, photos: &std::collections::BTreeMap<String, support::Sel>) {
        self.cancel_pass(dir);
        let Some(debts) = self.folders.get_mut(dir) else {
            return;
        };
        let mut names = VecDeque::new();
        for (i, debt) in debts.iter_mut().enumerate() {
            debt.journal
                .changes
                .retain(|name, r| photos.get(name).map_or(0, |s| s.rating) == r.stars);
            if debt.file.is_some() {
                names.extend(debt.journal.changes.keys().cloned().map(|n| (i, n)));
            }
        }
        update(dir, |s| {
            s.working = debts.iter().any(|d| !d.recovered);
            s.failed = false;
            s.quiet_failed = false;
        });
        self.passes.insert(dir.to_owned(), names);
        self.ready.push_back(dir.to_owned());
    }

    /// An ordinary sidecar write that follows a Library intention wins, including while a
    /// barrier or newer review is waiting. Its sibling in a pair still receives its own write.
    pub(crate) fn ordinary_sidecar(&mut self, sidecar: &Path) {
        if let Some(dir) = sidecar.parent().filter(|d| self.folders.contains_key(*d)) {
            self.ordinary
                .entry(dir.to_owned())
                .or_default()
                .insert(sidecar.to_owned(), self.sequence);
        }
    }

    /// One photo (at most two sidecars) per turn. All disk I/O is on this thread. The writer
    /// checks its primary FIFO between turns and puts file actions' requested folders first.
    pub(crate) fn slice(
        &mut self,
        barriers: &[FolderBarrier],
        sink: &mut impl FnMut(&Path, u8) -> io::Result<()>,
    ) -> bool {
        if self.ready.is_empty() {
            return false;
        }
        let available = |dir: &PathBuf| !self.producing.contains_key(dir);
        let preferred = if barriers.is_empty() {
            None
        } else {
            self.ready
                .iter()
                .position(|dir| available(dir) && barriers.iter().any(|b| b.dirs.contains(dir)))
        };
        let Some(pos) = preferred.or_else(|| self.ready.iter().position(available)) else {
            return false; // The receiver sleeps until another primary message or the end marker.
        };
        let dir = self.ready.remove(pos).expect("ready folder");
        let pass = self.passes.get_mut(&dir).expect("ready pass");
        let debts = self.folders.get_mut(&dir).expect("folder obligations");
        if let Some((index, name)) = pass.pop_front() {
            let debt = &mut debts[index];
            let rating = debt
                .journal
                .changes
                .get_mut(&name)
                .expect("scheduled rating");
            for (member, raw) in [(&mut rating.raw, true), (&mut rating.finished, false)] {
                let Some(entry) = member.as_ref() else {
                    continue;
                };
                let name = entry.name();
                if !one_component(&name) {
                    continue;
                }
                let path = dir.join(&*name);
                // Attributes only: an online-only member stays online-only. A departed
                // photo no longer has a target, even on the very first pass.
                match fs::symlink_metadata(&path) {
                    Ok(m) if m.is_file() => {}
                    Err(e) if e.kind() != io::ErrorKind::NotFound => continue,
                    _ => {
                        *member = None;
                        continue;
                    }
                }
                let sidecar = falcon_decode::sidecar_path_for(&path, raw);
                let superseded = self
                    .ordinary
                    .get(&dir)
                    .and_then(|map| map.get(&sidecar))
                    .is_some_and(|&seq| seq >= debt.sequence);
                if superseded || local_write(&sidecar, rating.stars, sidecar_is_cloud, sink).is_ok()
                {
                    *member = None;
                }
            }
            if rating.raw.is_none() && rating.finished.is_none() {
                debt.journal.changes.remove(&name);
            }
        }
        if !pass.is_empty() {
            // Keep idle writes together on disk. The primary FIFO and waiting file actions
            // are checked again before the next photo, including when it is in this folder.
            self.ready.push_front(dir);
            return true;
        }
        self.passes.remove(&dir);
        debts.retain(|debt| {
            !debt.journal.changes.is_empty()
                || debt
                    .file
                    .as_ref()
                    .is_some_and(|file| file.retire().is_err())
        });
        if debts.is_empty() {
            self.folders.remove(&dir);
            self.ordinary.remove(&dir);
        }
        self.finish_status(&dir);
        true
    }

    /// A transfer waits through the current passes for its folders. A failed review or
    /// sidecar keeps its retry state separately, so it cannot hold every later file action.
    pub(crate) fn confirm(&self, barrier: &FolderBarrier) -> bool {
        if barrier.dirs.iter().any(|d| self.passes.contains_key(d)) {
            return false;
        }
        (barrier.ack)(true);
        true
    }
    #[cfg(test)]
    pub(crate) fn all_ready(&self) -> Vec<PathBuf> {
        self.ready.iter().cloned().collect()
    }
    /// Restarts and failed-sidecar retries consult only the locally saved review. A later
    /// successful edit (including one made in another window) supersedes older intentions.
    pub(crate) fn retry(&mut self, dir: &Path) {
        self.restore_offline(dir);
        if self.folders.contains_key(dir) {
            if matches!(
                support::review_final_status(dir),
                Some(support::ReviewSaveStatus::Pending | support::ReviewSaveStatus::Failed)
            ) {
                self.review_failed(dir);
            } else {
                self.prepare(dir);
                match review_peek::writable_disk_peek(dir) {
                    Ok(ReviewPeek::Known { snapshot, .. }) => self.schedule(dir, &snapshot.photos),
                    Ok(ReviewPeek::Absent) => {
                        // Even a committed clear leaves a review file. A missing file supplies
                        // no committed rating, including zero, for a write-ahead intention.
                        for debt in self.folders.get_mut(dir).into_iter().flatten() {
                            debt.journal.changes.clear();
                        }
                        self.schedule(dir, &Default::default());
                    }
                    _ => self.review_failed(dir),
                }
            }
        }
        release_retry(dir);
    }
    pub(crate) fn recover(&mut self, root: &Path, enabled: bool) {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let creating = match path.extension().and_then(OsStr::to_str) {
                Some("creating") => true,
                Some("pending") => false,
                _ => continue,
            };
            let Ok(ty) = entry.file_type() else { continue };
            if !ty.is_file() {
                continue;
            }
            let Ok(handle) = File::options().read(true).write(true).open(&path) else {
                continue;
            };
            if handle.try_lock().is_err() {
                continue;
            }
            let file = Locked { path, handle };
            if creating {
                let _ = file.retire();
                continue;
            }
            let journal =
                match serde_json::from_reader::<_, Journal>(io::BufReader::new(&file.handle)) {
                    Ok(journal) if journal.dir.is_absolute() => journal,
                    // Unavailable storage can become readable on a later launch.
                    Err(e) if e.is_io() => continue,
                    _ => {
                        if file.retire().is_ok() {
                            support::log_event("Discarded an unreadable Library rating journal");
                        }
                        continue;
                    }
                };
            if !enabled {
                let _ = file.retire();
                continue;
            }
            // An absent drive and a deleted folder can report the same error. Leave an
            // unreachable source entirely out of this session's work and close status.
            if let Err(error) = fs::symlink_metadata(&journal.dir) {
                if error.kind() == io::ErrorKind::NotFound && journal.volume_attached() {
                    let _ = file.retire();
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            if (journal.volume.is_some()
                || (journal.dir.parent() == Some(Path::new("/Volumes"))
                    && !support::review_write_target(&journal.dir).is_file()))
                && !journal.volume_attached()
            {
                // An unmounted volume can leave an empty directory. A legacy journal
                // can still replay a real review reached via a nonstandard mount alias.
                continue;
            }
            let dir = journal.dir.clone();
            self.folders.entry(dir.clone()).or_default().push(Debt {
                journal,
                file: Some(file),
                root: None,
                sequence: 0,
                recovered: true,
            });
            self.retry(&dir);
        }
    }
}
fn one_component(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}
fn sidecar_is_cloud(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => {
            Ok(falcon_decode::metadata_is_cloud_placeholder(&m))
        }
        Ok(_) => Err(io::Error::other("rating sidecar is not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn local_write(
    sidecar: &Path,
    stars: u8,
    cloud: impl Fn(&Path) -> io::Result<bool>,
    sink: &mut impl FnMut(&Path, u8) -> io::Result<()>,
) -> io::Result<()> {
    let mut write = || {
        if cloud(sidecar)? {
            return Err(io::Error::other("rating sidecar is online-only"));
        }
        sink(sidecar, stars)
    };
    write().or_else(|_| write())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handoff58_ratings_cloud_sidecar_waits_without_opening() {
        let calls = std::cell::Cell::new(0);
        let mut sink = |_: &Path, _: u8| {
            calls.set(calls.get() + 1);
            Ok(())
        };
        assert!(local_write(Path::new(""), 3, |_| Ok(true), &mut sink).is_err());
        assert_eq!(calls.get(), 0);
        assert!(local_write(Path::new(""), 3, |_| Ok(false), &mut sink).is_ok());
        assert_eq!(calls.get(), 1);
    }
}

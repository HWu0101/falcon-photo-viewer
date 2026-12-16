//! The names walk has its own worker and never enters the shared folder facts queue.

use crate::{
    read_scheduler::{self, ForegroundRead, ReadClass},
    roll_view::app_walk_config,
};
use falcon_decode::{
    dir_class::Tags,
    walk::{self, DiskLister, FolderResult, FolderState, Lister, RootFacts, WalkConfig, WalkControl, WalkEnd},
    WalkListing,
};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;

const ARRIVALS_BUFFER: usize = 256;

/// The coordinator and its visited directories are owned by one panel's search.
pub(super) struct NamesWalk {
    requests: mpsc::Sender<Request>,
    inbox: mpsc::Receiver<Arrival>,
    control: WalkControl,
}

struct Request {
    root: PathBuf,
    near: Option<PathBuf>,
}

pub(super) enum Arrival {
    Row(Folder),
    FinishedRoot,
}

#[derive(Clone, Debug)]
pub(super) struct Folder {
    pub(super) path: PathBuf,
    pub(super) tags: Tags,
    pub(super) state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Complete {
        photos: usize,
        subfolders: usize,
        all_online_only: bool,
    },
    InTheCloud,
    NotAnswering,
    Unavailable,
    Passed,
}

impl NamesWalk {
    pub(super) fn new() -> Self {
        let mut config = app_walk_config();
        config.limits.pool = 1;
        Self::with_lister(Arc::new(DiskLister), config, true)
    }

    fn with_lister<L: Lister>(disk: Arc<L>, config: WalkConfig, yield_reads: bool) -> Self {
        let (requests, waiting) = mpsc::channel();
        let (out, inbox) = mpsc::sync_channel(ARRIVALS_BUFFER);
        let control = WalkControl::new();
        let worker_control = control.clone();
        let _ = thread::Builder::new()
            .name("falcon-folder-search".into())
            .spawn(move || {
                run(disk, config, yield_reads, &worker_control, waiting, out);
            });
        Self {
            requests,
            inbox,
            control,
        }
    }

    /// Queue a root already known to be a folder. Success is paired with one FinishedRoot.
    pub(super) fn add(&self, root: PathBuf, near: Option<&Path>) -> bool {
        let near = near.filter(|path| contains(&root, path)).map(Path::to_owned);
        self.requests.send(Request { root, near }).is_ok()
    }

    pub(super) fn try_recv(&self) -> Result<Arrival, mpsc::TryRecvError> {
        self.inbox.try_recv()
    }
}

impl Drop for NamesWalk {
    fn drop(&mut self) {
        self.control.cancel();
        read_scheduler::wake_rest_reads();
    }
}

/// Key for the search's directory walk and index. Windows ignores case. On a Mac the two canonical
/// forms of one name have one key, and two spellings that differ in case have two keys.
pub(super) fn folder_key(path: &Path) -> PathBuf {
    key_on(path, cfg!(windows))
}

/// `folder_key` with the platform passed in, so both rules run on every host.
pub(super) fn key_on(path: &Path, windows: bool) -> PathBuf {
    if windows {
        path.to_string_lossy().to_lowercase().into()
    } else {
        super::form::canonical_path(path)
    }
}

pub(super) fn contains(root: &Path, folder: &Path) -> bool {
    folder_key(folder).starts_with(folder_key(root))
}

fn run<L: Lister>(
    disk: Arc<L>,
    config: WalkConfig,
    yield_reads: bool,
    control: &WalkControl,
    waiting: mpsc::Receiver<Request>,
    out: mpsc::SyncSender<Arrival>,
) {
    let _priority = ReadClass::Rest.enter();
    let listed = Arc::new(Mutex::new(HashSet::new()));
    let mut sent = HashMap::new();
    while let Ok(Request { root, near }) = waiting.recv() {
        if control.cancelled() {
            break;
        }
        let root_key = folder_key(&root);
        let already_listed = listed.lock().unwrap().contains(&root_key);
        if !already_listed {
            if yield_reads {
                read_scheduler::wait_for_rest(|| (control.cancelled() || !ForegroundRead::busy()).then_some(()));
            }
            if let Some(facts) = root_facts(&disk, &root, control, config.limits.listing_allowed) {
                let lister = Arc::new(EntriesOnly {
                    disk: disk.clone(),
                    facts,
                    listed: listed.clone(),
                    yield_reads,
                });
                let mut receive = |r: FolderResult| {
                    if !control.cancelled() {
                        emit(&mut sent, Folder::from(r), &out);
                    }
                };
                raise(control, near.as_deref());
                let mut end = walk::walk(lister.clone(), &root, &config, control, &mut receive, &|_| {});
                while let WalkEnd::MoreToLookThrough { rest, .. } = end {
                    raise(control, near.as_deref());
                    end = walk::walk_on(lister.clone(), rest, &config, control, &mut receive, &|_| {});
                }
                // A NotAnswering stop leaves the remaining queue alone.
            } else if !control.cancelled() {
                listed.lock().unwrap().insert(root_key);
                emit(
                    &mut sent,
                    Folder {
                        path: root,
                        tags: Tags::NONE,
                        state: State::NotAnswering,
                    },
                    &out,
                );
            }
        }
        if control.cancelled() || out.send(Arrival::FinishedRoot).is_err() {
            break;
        }
    }
}

fn raise(control: &WalkControl, near: Option<&Path>) {
    if let Some(near) = near {
        control.raise(near.to_owned());
    }
}

/// Unix root metadata can hang before the walk has started its own timed listing pool.
fn root_facts<L: Lister>(lister: &Arc<L>, root: &Path, control: &WalkControl, allowed: Duration) -> Option<RootFacts> {
    if control.cancelled() {
        return None;
    }
    let (out, inbox) = mpsc::channel();
    let (lister, root, worker_control) = (lister.clone(), root.to_owned(), control.clone());
    thread::Builder::new()
        .name("falcon-search-root".into())
        .spawn(move || {
            let _priority = ReadClass::Rest.enter();
            walk::refuse_cloud_downloads_on_this_thread();
            if !worker_control.cancelled() {
                let _ = out.send(lister.root(&root));
            }
        })
        .ok()?;
    let deadline = Instant::now() + allowed;
    while !control.cancelled() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match inbox.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(facts) => return Some(facts),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    None
}

struct EntriesOnly<L> {
    disk: Arc<L>,
    facts: RootFacts,
    listed: Arc<Mutex<HashSet<PathBuf>>>,
    yield_reads: bool,
}

impl<L: Lister> Lister for EntriesOnly<L> {
    fn root(&self, _: &Path) -> RootFacts {
        self.facts
    }

    fn ready_to_list(&self) -> bool {
        !self.yield_reads || !ForegroundRead::busy()
    }

    fn should_list(&self, dir: &Path) -> bool {
        !self.listed.lock().unwrap().contains(&folder_key(dir))
    }

    fn list(&self, dir: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let _priority = ReadClass::Rest.enter();
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.listed.lock().unwrap().insert(folder_key(dir));
        // Reject a link or cloud placeholder at the root, or one that replaced a queued folder.
        self.disk.stamp(dir)?;
        let listing = self.disk.entries(dir, markers, cancelled)?;
        #[cfg(unix)]
        let listing = {
            let mut listing = listing;
            // As in the tree, name directory links but leave file links out of both rows and counts.
            listing.subdirs.retain(|child| {
                !child.link || (!cancelled() && std::fs::metadata(dir.join(&child.name)).is_ok_and(|m| m.is_dir()))
            });
            listing
        };
        Ok(listing)
    }
}

impl From<FolderResult> for Folder {
    fn from(result: FolderResult) -> Self {
        let state = match result.state {
            FolderState::Complete(folder) => State::Complete {
                photos: folder.scan.shots.len(),
                subfolders: folder.subfolders,
                all_online_only: folder.all_online_only(),
            },
            FolderState::InTheCloud => State::InTheCloud,
            FolderState::NotAnswering => State::NotAnswering,
            FolderState::Failed(_) | FolderState::NotLookedInto => State::Unavailable,
            FolderState::Passed(_) => State::Passed,
        };
        Self {
            path: result.path,
            tags: result.tags,
            state,
        }
    }
}

fn emit(sent: &mut HashMap<PathBuf, State>, row: Folder, out: &mpsc::SyncSender<Arrival>) {
    let key = folder_key(&row.path);
    if sent.get(&key).is_none_or(|&state| {
        // A pinned volume or a guarded folder can also be an independently readable root.
        // The row at that path is then updated with its real listing.
        matches!(state, State::Passed | State::Unavailable) && matches!(row.state, State::Complete { .. })
    }) {
        sent.insert(key, row.state);
        let _ = out.send(Arrival::Row(row));
    }
}

//! The walk: every folder under the one a person chose, found breadth first, with a result for each.
//!
//! The Library's roll can also list a new subtree under a parent the walk already listed.
//!
//! What the walk guarantees:
//!
//! - **Pointing the Library at a folder never starts a download.** A folder whose listing data
//!   carries a cloud recall bit is not listed ([`crate::dir_class`]); the real lister pairs photos
//!   from the listing alone and opens a file only where an open would, never a placeholder; on macOS
//!   every thread of the walk refuses to materialise a dataless file
//!   ([`refuse_cloud_downloads_on_this_thread`]), so a case missed here fails instead of downloading.
//! - **A slow or unplugged drive never freezes anything.** A listing that runs past the time allowed
//!   is reported Not answering and its thread is left behind (a blocked system call cannot be
//!   interrupted); after a fixed number of those the walk stops entering new folders and says so.
//! - **A folder Falcon could not look into is never shown as empty.** Each folder ends in one state
//!   ([`FolderState`]); photos and their pairing come only with a Complete folder.
//! - **What is being looked at is read first.** A caller can raise one subtree above the queue.
//! - **No name in a log.** The walk's one log line holds counts and times only.
//!
//! The lister is injected ([`Lister`]), as the app's listing thread takes its reader, so the rows
//! give the walk trees that are deep, wide, hung, failing or changing, with no disk.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::dir_class::{self, ClassContext, DirKind, Platform, Tags};
use crate::{FolderScan, SubDir, WalkListing};

mod landing;
pub use landing::FolderLanding;

/// The walk's numbers, each with where it comes from. None is measured on this machine's drives
/// yet (the cold walk over a USB disk, a card and a share is the owner's to allow); they are
/// starting values, in one place.
pub mod limits {
    use std::time::Duration;

    /// Folders listed in one run before it ends in "more to look through". The Library is planned
    /// for 300,000 photos in about 2,000 folders (`PLAN-B2` section 1); five times that leaves room
    /// for trees of small folders while a caller still hears back between runs.
    pub const FOLDERS_PER_RUN: usize = 10_000;
    /// Levels below a run's starting folders. Links are never followed, so a loop cannot happen;
    /// this bounds only a pathological tree. Photo trees are a handful of levels deep.
    pub const DEPTH_PER_RUN: u32 = 64;
    /// Wall time of one run before it ends in "more to look through" (a caller shows what it has and
    /// continues). Today's open lists 16,775 photos in about 90 ms warm (`READINESS.md` 3.1), so a
    /// minute is thousands of ordinary folders.
    pub const WALL_PER_RUN: Duration = Duration::from_secs(60);
    /// How long one folder's listing may take before it is Not answering. A local folder lists in
    /// milliseconds (`PLAN-B2` section 3: 0.05 to 0.09 ms for a small OneDrive folder); a share that
    /// answers at all answers within seconds.
    pub const LISTING_ALLOWED: Duration = Duration::from_secs(10);
    /// Threads left behind on listings that never answered, after which the walk stops entering new
    /// folders. Each costs a blocked thread until the system gives up on its call.
    pub const ABANDONED_CAP: usize = 4;
    /// Listings at once. A small fixed pool: listing is waiting on the drive, not work for the cores,
    /// and a spinning disk or a share gains nothing from more.
    pub const POOL: usize = 4;
}

/// [`limits`] as one value, so a row can give a walk small numbers.
#[derive(Clone, Copy, Debug)]
pub struct WalkLimits {
    pub folders: usize,
    pub depth: u32,
    pub wall: Duration,
    pub listing_allowed: Duration,
    pub abandoned_cap: usize,
    pub pool: usize,
}

impl Default for WalkLimits {
    fn default() -> Self {
        WalkLimits {
            folders: limits::FOLDERS_PER_RUN,
            depth: limits::DEPTH_PER_RUN,
            wall: limits::WALL_PER_RUN,
            listing_allowed: limits::LISTING_ALLOWED,
            abandoned_cap: limits::ABANDONED_CAP,
            pool: limits::POOL,
        }
    }
}

/// Everything about a walk that is not the tree: where it runs and what it calls Falcon's own.
#[derive(Clone, Debug)]
pub struct WalkConfig {
    pub limits: WalkLimits,
    pub platform: Platform,
    /// The person's home folder (macOS: the guarded folders are found by it).
    pub home: Option<PathBuf>,
    /// Falcon's own sub-folder names, from the app's constants.
    pub own_names: Vec<String>,
    /// The record whose presence identifies a Falcon export folder. Picks uses it for copy tracking.
    pub export_manifest: String,
}

/// What a lister knows of the chosen folder itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RootFacts {
    /// Its device (Unix), so a child on another volume is seen.
    pub dev: Option<u64>,
    /// It is a volume's root (a drive, a card, `/`), where the system keeps its own folders.
    pub volume_root: bool,
}

/// One folder's listing. The real one is [`DiskLister`]; rows inject their own.
pub trait Lister: Send + Sync + 'static {
    /// List `dir`. `markers` are file names whose presence is asked (seen, never opened).
    /// `cancelled` is asked between entries; a listing that sees it returns `Interrupted`.
    fn list(&self, dir: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing>;
    /// Names and pairing from directory entries alone. Discovery must never fall back to a header read.
    fn entries(&self, _: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Directory change time, sampled before enumeration. Injected trees need no filesystem probe.
    fn stamp(&self, _: &Path) -> io::Result<Option<SystemTime>> { Ok(None) }
    /// A stamp the arrivals worker can use to skip a later enumeration.
    fn listing_stamp(&self, dir: &Path) -> io::Result<Option<SystemTime>> {
        // Two edits in one filesystem clock tick can leave the same modification time.
        // Only cache a stamp whose tick ended before this listing (FAT ticks span two seconds).
        let before_probe = SystemTime::now();
        Ok(self.stamp(dir)?.filter(|&stamp| {
            before_probe.duration_since(stamp).is_ok_and(|age| age >= Duration::from_secs(2))
        }))
    }
    /// A caller reusing a previous walk can omit an already listed subtree before any disk work.
    fn should_list(&self, _: &Path) -> bool { true }
    /// Quiet callers may hold off new listings. The listing's deadline starts after this gate.
    fn ready_to_list(&self) -> bool { true }
    /// The chosen folder's own facts.
    fn root(&self, root: &Path) -> RootFacts;
    /// Find a child by its leaf name. DiskLister probes the exact entry without listing siblings.
    fn entry(&self, parent: &Path, name: &OsStr, cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<Option<SubDir>> {
        Ok(self.list(parent, &[], cancelled)?.subdirs.into_iter().find(|sub| sub.name == name))
    }
}

/// How a walk is stopped and steered from outside, while it runs.
///
/// Cancelled by generation: the walk keeps the generation it started under and stops when the
/// counter moves (checked between folders, and between entries inside a listing).
#[derive(Clone)]
pub struct WalkControl {
    generation: Arc<AtomicU64>,
    started_under: u64,
    raised: Arc<Mutex<Option<PathBuf>>>,
    listings: Option<Arc<dyn ListingSlots>>,
}

/// Optional shared admission for a caller whose other disk reads use the same drive.
/// A slot covers dispatch through delivery, abandonment or cancellation.
pub trait ListingSlots: Send + Sync {
    fn try_start(&self) -> bool;
    /// Called after admission was denied and the walk has no results outstanding.
    /// Return when it can try again or its generation was cancelled.
    fn wait_if_parked(&self, cancelled: &dyn Fn() -> bool);
    fn finish(&self);
}
struct ListingSlot<'a>(&'a dyn ListingSlots);
impl Drop for ListingSlot<'_> {
    fn drop(&mut self) { self.0.finish(); }
}

impl WalkControl {
    /// A control on the caller's own generation counter: moving it cancels the walk.
    pub fn on_generation(generation: Arc<AtomicU64>) -> Self {
        let started_under = generation.load(Ordering::SeqCst);
        WalkControl { generation, started_under, raised: Arc::new(Mutex::new(None)), listings: None }
    }

    pub fn new() -> Self {
        Self::on_generation(Arc::new(AtomicU64::new(0)))
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.generation.load(Ordering::SeqCst) != self.started_under
    }

    /// List queued folders under this prefix first, including descendants found later.
    /// Whole path components match; a later call replaces this one persistent prefix.
    pub fn raise(&self, folder: PathBuf) {
        *self.raised.lock().unwrap_or_else(|e| e.into_inner()) = Some(folder);
    }

    pub fn share_listing_slots(&mut self, slots: Arc<dyn ListingSlots>) {
        self.listings = Some(slots);
    }

    fn take_raised(&self) -> Option<PathBuf> {
        self.raised.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Default for WalkControl {
    fn default() -> Self {
        Self::new()
    }
}

/// A folder's photos as the walk found them.
pub struct CompleteFolder {
    /// The photos, paired exactly as an open pairs them. A caller turns it into its own compact
    /// record and drops it.
    pub scan: FolderScan,
    /// How many of its photos are online-only: a photo counts when either of its files is (today's
    /// rule for a photo), from the listing's own bits, no extra call.
    pub online_only: usize,
    /// Its sub-folders and folder links, entered or not.
    pub subfolders: usize,
    /// The directory facts used when classifying its children.
    pub facts: RootFacts,
    /// When the walk dispatched this listing, before it could see any entries.
    pub listing_started: Instant,
    pub directory_stamp: Option<SystemTime>,
}

impl CompleteFolder {
    /// "All of them, and at least one": a folder OneDrive keeps online-only as a whole. On OneDrive
    /// that is what a cloud-only sub-folder is (`PLAN-B2` section 3: its directory carries no recall
    /// bit, its files do).
    pub fn all_online_only(&self) -> bool {
        self.online_only > 0 && self.online_only == self.scan.shots.len()
    }
}

/// How a folder of the walk ended. Unknown is never reported as empty.
pub enum FolderState {
    /// Listed and paired.
    Complete(Box<CompleteFolder>),
    /// Its directory carries a cloud recall bit: not listed, so its listing could not download.
    InTheCloud,
    /// A macOS folder behind a permission prompt: not looked into until the person opens it.
    NotLookedInto,
    /// Its listing ran past the time allowed; the thread was left behind.
    NotAnswering,
    /// The system refused: the kind of error, never a name.
    Failed(io::ErrorKind),
    /// Not entered and never followed: a link, another volume, a macOS package.
    Passed(DirKind),
}

/// One folder's result, delivered once, as soon as it is known.
pub struct FolderResult {
    /// The walk's own number for the folder: the chosen folder is 0, every folder found takes the
    /// next. Stable across a continued walk.
    pub ix: usize,
    pub parent: Option<usize>,
    pub path: PathBuf,
    /// Levels below the chosen folder.
    pub depth: u32,
    pub tags: Tags,
    pub state: FolderState,
}

/// Classification context retained from a complete listing, for a future child of that folder.
#[derive(Clone, Copy)]
pub struct ListedParent {
    ix: usize,
    depth: u32,
    tags: Tags,
    facts: RootFacts,
    listing_started: Instant,
}

impl ListedParent {
    pub fn index(self) -> usize { self.ix }

    /// A listing dispatched after a file job reported completion can cover that job's files.
    pub fn listed_after(&self, job_finished: Instant) -> bool {
        self.listing_started > job_finished
    }
}

impl FolderResult {
    pub fn listed_parent(&self) -> Option<ListedParent> {
        let FolderState::Complete(folder) = &self.state else { return None };
        Some(ListedParent { ix: self.ix, depth: self.depth, tags: self.tags, facts: folder.facts,
            listing_started: folder.listing_started })
    }
}

/// Which budget ended a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Budget {
    Folders,
    Depth,
    Time,
}

/// A folder found and not yet listed.
#[derive(Clone, Debug)]
struct Pending {
    ix: usize,
    parent: Option<usize>,
    path: PathBuf,
    depth: u32,
    /// Levels below the folders this run started from (a continued run starts again at 0).
    run_depth: u32,
    tags: Tags,
    dev: Option<u64>,
}

/// What a run left to look through. Hand it to [`walk_on`] to go on where it stopped.
pub struct Continuation {
    pending: Vec<Pending>,
    next_ix: usize,
    volume_root: Option<usize>,
}

impl Continuation {
    /// Folders found and not yet listed.
    pub fn folders_left(&self) -> usize {
        self.pending.len()
    }
}

/// How a run ended.
pub enum WalkEnd {
    /// Every folder found has its result.
    Finished,
    /// A budget ended the run; nothing was cut quietly: continue with the rest.
    MoreToLookThrough { budget: Budget, rest: Continuation },
    /// Too many folders did not answer: the walk stopped entering new folders on this volume.
    StoppedNotAnswering { rest: Continuation },
    /// The caller's generation moved.
    Cancelled,
}

/// Counts for the log line.
#[derive(Default)]
struct Counts {
    listed: usize,
    photos: usize,
    online_only: usize,
    in_the_cloud: usize,
    not_looked_into: usize,
    not_answering: usize,
    failed: usize,
    passed: usize,
}

/// Walk the tree under `root`. Blocks the calling thread (run it on a worker); results arrive in
/// `on_folder` on this thread, the chosen folder's first. `log` receives one line, counts and times
/// only.
pub fn walk<L: Lister>(
    lister: Arc<L>,
    root: &Path,
    config: &WalkConfig,
    control: &WalkControl,
    on_folder: &mut dyn FnMut(FolderResult),
    log: &dyn Fn(&str),
) -> WalkEnd {
    let own: Vec<&str> = config.own_names.iter().map(String::as_str).collect();
    let name = root.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let tags = dir_class::falcon_folder_tags(name, &own);
    walk_classified(lister, root, tags, config, control, on_folder, log)
}

/// Walk from an already classified local entry, retaining its own and inherited folder tags.
pub fn walk_classified<L: Lister>(lister: Arc<L>, root: &Path, tags: Tags, config: &WalkConfig,
    control: &WalkControl, on_folder: &mut dyn FnMut(FolderResult), log: &dyn Fn(&str)) -> WalkEnd {
    let facts = lister.root(root);
    let first = Pending { ix: 0, parent: None, path: root.to_path_buf(), depth: 0, run_depth: 0, tags, dev: facts.dev };
    let start = Continuation { pending: vec![first], next_ix: 1, volume_root: facts.volume_root.then_some(0) };
    run(lister, start, config, control, on_folder, log)
}

/// Go on where a run stopped: the same lister and configuration, the [`Continuation`] it returned.
pub fn walk_on<L: Lister>(
    lister: Arc<L>,
    rest: Continuation,
    config: &WalkConfig,
    control: &WalkControl,
    on_folder: &mut dyn FnMut(FolderResult),
    log: &dyn Fn(&str),
) -> WalkEnd {
    run(lister, rest, config, control, on_folder, log)
}

/// List a newly created subtree. `parent` comes from the complete result for `path.parent()`
/// and `ix` is the next unused walk number. Missing, unenterable or unanswered entries return
/// `None` before delivering anything. A started subtree uses the ordinary walk and its budgets.
pub fn walk_new<L: Lister>(
    lister: Arc<L>,
    path: &Path,
    parent: ListedParent,
    ix: usize,
    config: &WalkConfig,
    control: &WalkControl,
    on_folder: &mut dyn FnMut(FolderResult),
) -> Option<WalkEnd> {
    let dir = path.parent()?;
    let name = path.file_name()?;
    let sub = find_new_entry(&lister, dir, name, config.limits.listing_allowed, control)?;
    if sub.name != name || ix <= parent.ix || control.cancelled() {
        return None;
    }
    let own: Vec<&str> = config.own_names.iter().map(String::as_str).collect();
    let class = dir_class::classify_dir(&sub, &ClassContext {
        platform: config.platform,
        parent: dir,
        parent_dev: parent.facts.dev,
        parent_tags: parent.tags,
        parent_is_volume_root: parent.facts.volume_root,
        home: config.home.as_deref(),
        own_names: &own,
    });
    if !dir_class::walk_enters(class) { return None; }
    let first = Pending { ix, parent: Some(parent.ix), path: path.to_owned(), depth: parent.depth + 1,
        run_depth: 0, tags: class.tags, dev: sub.dev.or(parent.facts.dev) };
    let start = Continuation { pending: vec![first], next_ix: ix + 1, volume_root: None };
    Some(run(lister, start, config, control, on_folder, &|_| {}))
}

/// A metadata operation on an unresponsive volume can stall just like a listing. Give up
/// under the usual listing deadline so the coordinator can still release its cache producer.
fn find_new_entry<L: Lister>(
    lister: &Arc<L>, dir: &Path, name: &OsStr, allowed: Duration, control: &WalkControl,
) -> Option<SubDir> {
    if control.cancelled() { return None; }
    let (tx, rx) = mpsc::channel();
    let (lister, dir, name, worker_control) = (lister.clone(), dir.to_owned(), name.to_owned(), control.clone());
    std::thread::Builder::new().name("falcon-walk-entry".into()).spawn(move || {
        refuse_cloud_downloads_on_this_thread();
        let result = lister.entry(&dir, &name, &|| worker_control.cancelled());
        let _ = tx.send(result);
    }).ok()?;
    let deadline = Instant::now() + allowed;
    while !control.cancelled() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { break; }
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(result) => return result.ok().flatten(),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    None
}

type Outcome = io::Result<(Option<SystemTime>, WalkListing)>;

/// One lister thread: its job channel, and the job it holds.
struct Worker<'a> {
    jobs: Option<mpsc::Sender<(u64, PathBuf)>>,
    holding: Option<(u64, Instant, Pending, Option<ListingSlot<'a>>)>,
}

fn spawn_worker<'a, L: Lister>(
    slot: usize,
    lister: &Arc<L>,
    markers: &Arc<Vec<String>>,
    control: &WalkControl,
    done: &mpsc::Sender<(usize, u64, Outcome)>,
) -> Option<Worker<'a>> {
    let (jobs, inbox) = mpsc::channel::<(u64, PathBuf)>();
    let (lister, markers, mut control, done) = (lister.clone(), markers.clone(), control.clone(), done.clone());
    // Only the coordinator admits listings. An abandoned OS call need only keep its cancellation handle.
    control.listings = None;
    std::thread::Builder::new()
        .name("falcon-walk".into())
        .spawn(move || {
            refuse_cloud_downloads_on_this_thread();
            let names: Vec<&str> = markers.iter().map(String::as_str).collect();
            let cancelled = || control.cancelled();
            while let Ok((job, dir)) = inbox.recv() {
                // A panic in one listing costs that folder only.
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let stamp = lister.listing_stamp(&dir).ok().flatten();
                    lister.list(&dir, &names, &cancelled).map(|listing| (stamp, listing))
                }))
                    .unwrap_or_else(|_| Err(io::Error::other("the listing panicked")));
                if done.send((slot, job, outcome)).is_err() {
                    break;
                }
            }
        })
        .ok()
        .map(|_| Worker { jobs: Some(jobs), holding: None })
}

fn run<L: Lister>(
    lister: Arc<L>,
    start: Continuation,
    config: &WalkConfig,
    control: &WalkControl,
    on_folder: &mut dyn FnMut(FolderResult),
    log: &dyn Fn(&str),
) -> WalkEnd {
    let began = Instant::now();
    let mut paused = Duration::ZERO;
    let lim = config.limits;
    let markers = Arc::new(vec![config.export_manifest.clone()]);
    let own: Vec<&str> = config.own_names.iter().map(String::as_str).collect();
    let (done_tx, done_rx) = mpsc::channel::<(usize, u64, Outcome)>();
    let mut workers: Vec<Worker> = Vec::new();
    for slot in 0..lim.pool.max(1) {
        if let Some(w) = spawn_worker(slot, &lister, &markers, control, &done_tx) {
            workers.push(w);
        }
    }
    let mut queue: VecDeque<Pending> = start.pending.into();
    let mut deferred: Vec<Pending> = Vec::new();
    let mut next_ix = start.next_ix;
    let volume_root = start.volume_root;
    let mut next_job = 0u64;
    let mut dispatched = 0usize;
    let mut abandoned = 0usize;
    let mut stop: Option<WalkStop> = None;
    let mut raised: Option<PathBuf> = None;
    let mut counts = Counts::default();

    let end = loop {
        if control.cancelled() {
            break WalkStop::Cancelled;
        }
        if let Some(r) = control.take_raised() {
            raised = Some(r);
        }
        // Hand out work while a worker is free and no budget has ended the run.
        let mut denied = None;
        while stop.is_none() {
            let Some(slot) = workers.iter().position(|w| w.jobs.is_some() && w.holding.is_none()) else { break };
            if queue.is_empty() {
                break;
            }
            if !lister.ready_to_list() {
                break;
            }
            if dispatched >= lim.folders {
                stop = Some(WalkStop::Budget(Budget::Folders));
                break;
            }
            let permit = match control.listings.as_deref() {
                Some(slots) if slots.try_start() => Some(ListingSlot(slots)),
                Some(slots) => { denied = Some(slots); break; }
                None => None,
            };
            if began.elapsed().saturating_sub(paused) >= lim.wall {
                stop = Some(WalkStop::Budget(Budget::Time));
                break;
            }
            let at = raised
                .as_ref()
                .and_then(|r| queue.iter().position(|p| p.path.starts_with(r)))
                .unwrap_or(0);
            let Some(next) = queue.remove(at) else { break };
            if !lister.should_list(&next.path) {
                continue;
            }
            next_job += 1;
            let dispatched_at = Instant::now();
            let sent = workers[slot].jobs.as_ref().is_some_and(|tx| tx.send((next_job, next.path.clone())).is_ok());
            if sent {
                dispatched += 1;
                workers[slot].holding = Some((next_job, dispatched_at, next, permit));
            } else {
                // The thread is gone (it can only end by a lost channel): retire the slot, keep the folder.
                workers[slot].jobs = None;
                queue.push_front(next);
            }
        }
        let busy = workers.iter().any(|w| w.holding.is_some());
        if !busy {
            if let Some(slots) = denied {
                let start = Instant::now();
                slots.wait_if_parked(&|| control.cancelled());
                paused += start.elapsed();
                continue;
            }
            if let Some(s) = stop.take() {
                break s;
            }
            if queue.is_empty() {
                break WalkStop::Done;
            }
            if !workers.iter().any(|w| w.jobs.is_some()) {
                // No thread could be started or every slot is retired: the rest stays for a later run.
                break WalkStop::NotAnswering;
            }
        }
        // Wait for a result, a deadline, or a poll for a cancel or a raise.
        let now = Instant::now();
        let next_deadline = workers
            .iter()
            .filter_map(|w| w.holding.as_ref().map(|(_, at, _, _)| *at + lim.listing_allowed))
            .min()
            .unwrap_or(now + Duration::from_millis(50));
        let wait = next_deadline.saturating_duration_since(now).min(Duration::from_millis(50));
        match done_rx.recv_timeout(wait) {
            Ok((slot, job, outcome)) => {
                let held = workers.get_mut(slot).and_then(|w| match &w.holding {
                    Some((j, _, _, _)) if *j == job => w.holding.take(),
                    _ => None,
                });
                // A result for a job already given up on (Not answering) or after a cancel is dropped.
                if let Some((_, listing_started, folder, _permit)) = held {
                    // The directory read ended. Its consumer can use this same slot for a
                    // synchronous cache probe, even after the Library has been parked.
                    if control.cancelled() {
                        break WalkStop::Cancelled;
                    }
                    let ctx = Landed { config, own: &own, volume_root, lim: &lim };
                    land(folder, listing_started, outcome, &ctx, &mut next_ix, &mut queue, &mut deferred, &mut counts, on_folder);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
        // A listing past its time: Not answering, its thread left behind, a fresh one in its place
        // until the cap.
        let now = Instant::now();
        for (slot, worker) in workers.iter_mut().enumerate() {
            let late = worker.holding.as_ref().is_some_and(|(_, at, _, _)| now.duration_since(*at) >= lim.listing_allowed);
            if !late {
                continue;
            }
            let (_, _, folder, _) = worker.holding.take().expect("held");
            worker.jobs = None;
            abandoned += 1;
            counts.not_answering += 1;
            on_folder(FolderResult {
                ix: folder.ix,
                parent: folder.parent,
                path: folder.path,
                depth: folder.depth,
                tags: folder.tags,
                state: FolderState::NotAnswering,
            });
            if abandoned >= lim.abandoned_cap {
                stop = Some(WalkStop::NotAnswering);
            } else if let Some(fresh) = spawn_worker(slot, &lister, &markers, control, &done_tx) {
                *worker = fresh;
            }
        }
    };
    // Dropping the job channels lets every thread that is not blocked end; a blocked one ends when
    // its call returns, and its result goes nowhere.
    drop(workers);
    let mut rest: Vec<Pending> = queue.into_iter().chain(deferred).collect();
    for p in &mut rest {
        p.run_depth = 0;
    }
    let left = rest.len();
    let rest = Continuation { pending: rest, next_ix, volume_root };
    let (outcome, said) = match end {
        WalkStop::Cancelled => (WalkEnd::Cancelled, "cancelled".to_string()),
        WalkStop::Budget(budget) => {
            let word = match budget {
                Budget::Folders => "folder budget",
                Budget::Depth => "depth budget",
                Budget::Time => "time budget",
            };
            (WalkEnd::MoreToLookThrough { budget, rest }, format!("more to look through ({word}, {left} folders left)"))
        }
        WalkStop::NotAnswering => (
            WalkEnd::StoppedNotAnswering { rest },
            format!("stopped entering new folders: {abandoned} did not answer ({left} folders left)"),
        ),
        WalkStop::Done if left > 0 => {
            (WalkEnd::MoreToLookThrough { budget: Budget::Depth, rest }, format!("more to look through (depth budget, {left} folders left)"))
        }
        WalkStop::Done => (WalkEnd::Finished, "finished".to_string()),
    };
    log(&walk_line(&counts, began.elapsed(), &said));
    outcome
}

enum WalkStop {
    Done,
    Budget(Budget),
    NotAnswering,
    Cancelled,
}

struct Landed<'a> {
    config: &'a WalkConfig,
    own: &'a [&'a str],
    volume_root: Option<usize>,
    lim: &'a WalkLimits,
}

/// A listing came back: the folder's result, then its sub-folders, each either queued (breadth
/// first, in name order) or delivered at once with why it was not entered.
fn land(
    folder: Pending,
    listing_started: Instant,
    outcome: Outcome,
    ctx: &Landed,
    next_ix: &mut usize,
    queue: &mut VecDeque<Pending>,
    deferred: &mut Vec<Pending>,
    counts: &mut Counts,
    on_folder: &mut dyn FnMut(FolderResult),
) {
    let (directory_stamp, listing) = match outcome {
        Ok(listing) => listing,
        Err(e) => {
            counts.failed += 1;
            on_folder(FolderResult {
                ix: folder.ix,
                parent: folder.parent,
                path: folder.path,
                depth: folder.depth,
                tags: folder.tags,
                state: FolderState::Failed(e.kind()),
            });
            return;
        }
    };
    let WalkListing { scan, mut subdirs, markers } = listing;
    let tags = dir_class::tags_after_listing(folder.tags, markers.first().copied().unwrap_or(false));
    let online_only = scan.shots.iter().filter(|s| s.cloud_placeholder).count();
    counts.listed += 1;
    counts.photos += scan.shots.len();
    counts.online_only += online_only;
    subdirs.sort_by(|a, b| a.name.cmp(&b.name));
    let subfolders = subdirs.len();
    let facts = RootFacts { dev: folder.dev, volume_root: ctx.volume_root == Some(folder.ix) };
    on_folder(FolderResult {
        ix: folder.ix,
        parent: folder.parent,
        path: folder.path.clone(),
        depth: folder.depth,
        tags,
        state: FolderState::Complete(Box::new(CompleteFolder { scan, online_only, subfolders, facts, listing_started, directory_stamp })),
    });
    let class_ctx = ClassContext {
        platform: ctx.config.platform,
        parent: &folder.path,
        parent_dev: facts.dev,
        parent_tags: tags,
        parent_is_volume_root: facts.volume_root,
        home: ctx.config.home.as_deref(),
        own_names: ctx.own,
    };
    for sub in subdirs {
        let class = dir_class::classify_dir(&sub, &class_ctx);
        let ix = *next_ix;
        *next_ix += 1;
        let path = folder.path.join(&sub.name);
        if dir_class::walk_enters(class) {
            let child = Pending {
                ix,
                parent: Some(folder.ix),
                path,
                depth: folder.depth + 1,
                run_depth: folder.run_depth + 1,
                tags: class.tags,
                dev: sub.dev.or(folder.dev),
            };
            if child.run_depth > ctx.lim.depth {
                deferred.push(child);
            } else {
                queue.push_back(child);
            }
            continue;
        }
        let state = match class.kind {
            DirKind::InTheCloud => {
                counts.in_the_cloud += 1;
                FolderState::InTheCloud
            }
            DirKind::Guarded => {
                counts.not_looked_into += 1;
                FolderState::NotLookedInto
            }
            other => {
                counts.passed += 1;
                FolderState::Passed(other)
            }
        };
        on_folder(FolderResult { ix, parent: Some(folder.ix), path, depth: folder.depth + 1, tags: class.tags, state });
    }
}

/// The walk's one log line: counts and times only, never a folder or file name.
fn walk_line(c: &Counts, took: Duration, end: &str) -> String {
    format!(
        "walk: {} folders listed, {} photos ({} online-only); {} in the cloud, {} not looked into, {} not answering, {} failed, {} passed over; {} ms; {end}",
        c.listed,
        c.photos,
        c.online_only,
        c.in_the_cloud,
        c.not_looked_into,
        c.not_answering,
        c.failed,
        c.passed,
        took.as_millis(),
    )
}

/// The real lister: [`crate::list_for_walk`] (the open's own pass and pairing, writing no name).
pub struct DiskLister;

impl Lister for DiskLister {
    fn entries(&self, dir: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        crate::list_walk_catalogue(dir, markers, &cancelled, crate::HeadReads::Entries { keep_metadata: true })
    }

    fn stamp(&self, dir: &Path) -> io::Result<Option<SystemTime>> {
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.is_symlink() || crate::metadata_is_cloud_placeholder(&meta) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(meta.modified().ok())
    }

    fn list(&self, dir: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        crate::list_for_walk(dir, markers, &cancelled)
    }

    fn entry(&self, parent: &Path, name: &OsStr, cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<Option<SubDir>> {
        crate::scan_io::check_cancelled(&cancelled)?;
        disk_entry(&parent.join(name), name)
    }

    fn root(&self, root: &Path) -> RootFacts {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let dev = std::fs::symlink_metadata(root).ok().map(|m| m.dev());
            // A volume's root: no parent, or a parent on another device (a mount point).
            let volume_root = match root.parent() {
                None => true,
                Some(parent) => {
                    let up = std::fs::symlink_metadata(parent).ok().map(|m| m.dev());
                    dev.is_some() && up.is_some() && dev != up
                }
            };
            RootFacts { dev, volume_root }
        }
        #[cfg(not(unix))]
        {
            // A drive's root (`X:\`, `\\server\share\`) has no parent folder.
            RootFacts { dev: None, volume_root: root.parent().is_none() }
        }
    }
}

#[cfg(windows)]
fn disk_entry(path: &Path, leaf: &OsStr) -> io::Result<Option<SubDir>> {
    use std::{ffi::OsString, os::windows::ffi::{OsStrExt, OsStringExt}};
    use windows::{core::PCWSTR, Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW}};
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) || leaf.encode_wide().any(|c| matches!(c, 42 | 63)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected an exact directory entry"));
    }
    wide.push(0);
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: The path is NUL-terminated and data lives until the call returns.
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut data) }
        .map_err(|error| io::Error::from_raw_os_error(error.code().0 & 0xffff))?;
    // SAFETY: FindFirstFileW gave this call the handle and it is closed exactly once.
    let _ = unsafe { FindClose(handle) };
    const DIRECTORY: u32 = 0x10;
    const REPARSE_POINT: u32 = 0x400;
    const NAME_SURROGATE: u32 = 0x2000_0000;
    let attrs = data.dwFileAttributes;
    if attrs & DIRECTORY == 0 { return Ok(None); }
    let end = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
    let name = OsString::from_wide(&data.cFileName[..end]);
    let link = attrs & REPARSE_POINT != 0 && data.dwReserved0 & NAME_SURROGATE != 0;
    Ok(Some(SubDir { name, link, attrs, st_flags: 0, dev: None }))
}

#[cfg(not(windows))]
fn disk_entry(path: &Path, name: &OsStr) -> io::Result<Option<SubDir>> {
    let meta = std::fs::symlink_metadata(path)?;
    let link = meta.file_type().is_symlink();
    if !link && !meta.is_dir() { return Ok(None); }
    #[cfg(unix)]
    let dev = {
        use std::os::unix::fs::MetadataExt;
        Some(meta.dev())
    };
    #[cfg(not(unix))]
    let dev = None;
    #[cfg(target_os = "macos")]
    let st_flags = {
        use std::os::macos::fs::MetadataExt;
        meta.st_flags()
    };
    #[cfg(not(target_os = "macos"))]
    let st_flags = 0;
    Ok(Some(SubDir { name: name.to_owned(), link, attrs: 0, st_flags, dev }))
}

mod cloud_folder;
#[cfg(any(test, feature = "cloud-test-probe"))]
pub use cloud_folder::guard_entries_under;

/// macOS: refuse downloads on this thread. Opening a dataless file then fails with `EDEADLK`.
/// No assumption about the result of listing a dataless directory: walks skip it by its mark.
/// Only an explicit folder open may temporarily allow its names, restoring the thread policy
/// before even the first child lookup. Compile-checked only until a Mac run.
pub fn refuse_cloud_downloads_on_this_thread() -> bool {
    cloud_folder::set_policy(cloud_folder::OFF).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Shot, SrcKind, SubDir};
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::sync::atomic::AtomicUsize;
    use std::sync::Condvar;

    /// What one folder of an injected tree does when listed.
    #[derive(Clone)]
    enum Node {
        /// Lists: this many photos (`online` of them online-only) and these sub-folders.
        Lists { photos: usize, online: usize, subs: Vec<SubDir> },
        /// Never answers until the row lets go.
        Hangs,
        /// The system refuses.
        Fails(io::ErrorKind),
        /// Must never be listed: panics, and the row sees the call.
        MustNotList,
    }

    fn sub(name: &str) -> SubDir {
        SubDir { name: name.into(), link: false, attrs: 0x10, st_flags: 0, dev: None }
    }

    fn photo(i: usize, online: bool) -> Shot {
        Shot { id: i, name: format!("p{i}"), has_raw: false, has_jpg: true, raw: None, jpg: Some(PathBuf::from(format!("p{i}"))),
            kind: SrcKind::Jpeg, cloud_placeholder: online, sniffed: None }
    }

    fn scan_of(shots: Vec<Shot>) -> FolderScan {
        FolderScan { shots, appledouble: 0, metadata: BTreeMap::new(), enumerate_ms: 0, headers_ms: 0, finish_ms: 0,
            header_reads: 0, readers: 1, changed_sources: HashSet::new() }
    }

    type Hook = (PathBuf, Box<dyn Fn() + Send>);

    /// A tree in memory. It writes down every call (folder, thread) and can act on the walk's control
    /// at a chosen folder (cancel it, raise another folder).
    #[derive(Clone, Default)]
    struct Tree {
        nodes: Arc<HashMap<PathBuf, Node>>,
        calls: Arc<Mutex<Vec<(PathBuf, std::thread::ThreadId)>>>,
        release: Arc<(Mutex<bool>, Condvar)>,
        hooks: Arc<Mutex<Vec<Hook>>>,
        delay: Duration,
    }

    impl Tree {
        fn new(nodes: HashMap<PathBuf, Node>) -> Self {
            Tree { nodes: Arc::new(nodes), ..Default::default() }
        }
        fn on(&self, folder: PathBuf, act: impl Fn() + Send + 'static) {
            self.hooks.lock().unwrap().push((folder, Box::new(act)));
        }
        fn listed(&self) -> Vec<PathBuf> {
            self.calls.lock().unwrap().iter().map(|(p, _)| p.clone()).collect()
        }
        fn let_go(&self) {
            *self.release.0.lock().unwrap() = true;
            self.release.1.notify_all();
        }
    }

    impl Lister for Tree {
        fn list(&self, dir: &Path, _markers: &[&str], _cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
            self.calls.lock().unwrap().push((dir.to_path_buf(), std::thread::current().id()));
            for (at, act) in self.hooks.lock().unwrap().iter() {
                if at == dir {
                    act();
                }
            }
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            match self.nodes.get(dir).cloned().unwrap_or(Node::Fails(io::ErrorKind::NotFound)) {
                Node::Lists { photos, online, subs } => Ok(WalkListing {
                    scan: scan_of((0..photos).map(|i| photo(i, i < online)).collect()),
                    subdirs: subs,
                    markers: vec![false],
                }),
                Node::Hangs => {
                    let (lock, wake) = &*self.release;
                    let mut free = lock.lock().unwrap();
                    while !*free {
                        free = wake.wait(free).unwrap();
                    }
                    Err(io::Error::other("let go"))
                }
                Node::Fails(kind) => Err(io::Error::from(kind)),
                Node::MustNotList => panic!("a folder that must not be listed was listed"),
            }
        }
        fn root(&self, _root: &Path) -> RootFacts {
            RootFacts::default()
        }
    }

    fn config(limits: WalkLimits) -> WalkConfig {
        WalkConfig { limits, platform: Platform::Windows, home: None, own_names: vec!["Picks".into()], export_manifest: "falcon_export.json".into() }
    }

    struct Ran {
        results: Vec<FolderResult>,
        end: WalkEnd,
        log: Vec<String>,
    }

    fn run_walk(tree: &Tree, root: &Path, cfg: &WalkConfig, control: &WalkControl) -> Ran {
        let mut results = Vec::new();
        let log = Mutex::new(Vec::new());
        let end = walk(Arc::new(tree.clone()), root, cfg, control, &mut |r| results.push(r), &|l| log.lock().unwrap().push(l.to_string()));
        Ran { results, end, log: log.into_inner().unwrap() }
    }

    fn complete(results: &[FolderResult]) -> Vec<PathBuf> {
        results.iter().filter(|r| matches!(r.state, FolderState::Complete(_))).map(|r| r.path.clone()).collect()
    }

    fn state_of<'a>(results: &'a [FolderResult], path: &Path) -> &'a FolderState {
        &results.iter().find(|r| r.path == path).unwrap_or_else(|| panic!("no result for a folder")).state
    }

    /// A tree `levels` deep and `width` wide under `root`, every folder with one photo.
    fn grid(root: &Path, width: usize, levels: usize) -> HashMap<PathBuf, Node> {
        let mut nodes = HashMap::new();
        let mut level = vec![root.to_path_buf()];
        for depth in 0..=levels {
            let mut next = Vec::new();
            for dir in &level {
                let subs: Vec<SubDir> = if depth < levels { (0..width).map(|i| sub(&format!("f{i:03}"))).collect() } else { Vec::new() };
                next.extend(subs.iter().map(|s| dir.join(&s.name)));
                nodes.insert(dir.clone(), Node::Lists { photos: 1, online: 0, subs });
            }
            level = next;
        }
        nodes
    }

    /// Step 3 (D3): **a deep tree and a wide one come back whole, breadth first**, each folder once,
    /// a folder's children in name order (listed out of order here).
    ///
    /// FALSIFIER: pop the queue from the back (depth first: the one-at-a-time order row reds), drop
    /// the children's sort (the name-order rows red), or skip queueing a folder's last child (the
    /// counts red).
    #[test]
    fn deep_and_wide_trees_come_back_whole_and_breadth_first() {
        let root = PathBuf::from("R");
        // Deep: a chain of 300 folders, past the depth budget's default, under a run allowed 1,000.
        let mut deep = HashMap::new();
        let mut at = root.clone();
        for i in 0..300 {
            deep.insert(at.clone(), Node::Lists { photos: 2, online: 0, subs: vec![sub(&format!("d{i}"))] });
            at = at.join(format!("d{i}"));
        }
        deep.insert(at, Node::Lists { photos: 2, online: 0, subs: vec![] });
        let deep_limits = WalkLimits { depth: 1000, ..WalkLimits::default() };
        let ran = run_walk(&Tree::new(deep), &root, &config(deep_limits), &WalkControl::new());
        assert!(matches!(ran.end, WalkEnd::Finished));
        assert_eq!(complete(&ran.results).len(), 301, "every folder of the chain");

        // Wide: 3 levels of 12, children listed in reverse name order.
        let mut nodes = grid(&root, 12, 3);
        for node in nodes.values_mut() {
            if let Node::Lists { subs, .. } = node {
                subs.reverse();
            }
        }
        let total = nodes.len();
        let ran = run_walk(&Tree::new(nodes), &root, &config(WalkLimits::default()), &WalkControl::new());
        assert!(matches!(ran.end, WalkEnd::Finished));
        let done: Vec<&FolderResult> = ran.results.iter().filter(|r| matches!(r.state, FolderState::Complete(_))).collect();
        assert_eq!(done.len(), total, "1 + 12 + 144 + 1728 folders, each once");
        assert_eq!(done.iter().map(|r| &r.path).collect::<HashSet<_>>().len(), total);
        // With four listings at once, results land in the order the listings finish, which a busy
        // machine can shuffle across levels; what always holds is that a folder lands after its
        // parent (it is found only by its parent's listing). The exact breadth-first order is checked
        // below with one listing at once.
        let landed: std::collections::HashMap<usize, usize> = ran.results.iter().enumerate().map(|(i, r)| (r.ix, i)).collect();
        for r in &done {
            if let Some(parent) = r.parent {
                assert!(landed[&parent] < landed[&r.ix], "a folder landed before its parent");
            }
        }
        // Ixes: the root is 0, its children are 1 to 12 in name order.
        assert_eq!(done[0].ix, 0);
        let mut children: Vec<_> = ran.results.iter().filter(|r| r.parent == Some(0)).map(|r| (r.path.clone(), r.ix)).collect();
        children.sort();
        assert_eq!(children.iter().map(|c| c.1).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>(), "children numbered in name order");

        // With one listing at once the order is exactly breadth first, by name.
        let one = WalkLimits { pool: 1, ..WalkLimits::default() };
        let tree = Tree::new(grid(&root, 3, 2));
        run_walk(&tree, &root, &config(one), &WalkControl::new());
        let order: Vec<String> = tree.listed().iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(&order[..5], ["R", "R/f000", "R/f001", "R/f002", "R/f000/f000"]);
    }

    /// Step 3 (D3): **a folder that never answers does not stop the walk**, is reported Not answering,
    /// and the cap on threads left behind holds: after it the walk stops entering new folders and says
    /// so, and what is left is handed back to continue.
    ///
    /// FALSIFIER: spawn a replacement past the cap (the thread count reds), or keep dispatching after
    /// the cap (the walk then ends Finished: the end row reds). Never timing a listing out hangs the
    /// row, which is the failure.
    #[test]
    fn a_folder_that_never_answers_does_not_stop_the_walk_and_the_cap_holds() {
        let root = PathBuf::from("R");
        let mut subs = Vec::new();
        let mut nodes = HashMap::new();
        for i in 0..8 {
            let name = format!("ok{i}");
            nodes.insert(root.join(&name), Node::Lists { photos: 1, online: 0, subs: vec![] });
            subs.push(sub(&name));
        }
        for name in ["hung1", "hung2"] {
            nodes.insert(root.join(name), Node::Hangs);
            subs.push(sub(name));
        }
        nodes.insert(root.clone(), Node::Lists { photos: 0, online: 0, subs });
        let quick = WalkLimits { listing_allowed: Duration::from_millis(150), abandoned_cap: 4, pool: 2, ..WalkLimits::default() };
        let tree = Tree::new(nodes);
        let ran = run_walk(&tree, &root, &config(quick), &WalkControl::new());
        assert!(matches!(ran.end, WalkEnd::Finished), "the walk went past the folders that did not answer");
        assert!(matches!(state_of(&ran.results, &root.join("hung1")), FolderState::NotAnswering));
        assert!(matches!(state_of(&ran.results, &root.join("hung2")), FolderState::NotAnswering));
        assert_eq!(complete(&ran.results).len(), 9, "the root and every folder that answers");

        // Many that hang, a cap of 2: the walk stops entering new folders, never more threads than
        // its pool and the cap, and the rest is handed back.
        let mut nodes = HashMap::new();
        let subs: Vec<SubDir> = (0..10).map(|i| sub(&format!("h{i}"))).collect();
        for s in &subs {
            nodes.insert(root.join(&s.name), Node::Hangs);
        }
        nodes.insert(root.clone(), Node::Lists { photos: 0, online: 0, subs });
        let capped = WalkLimits { listing_allowed: Duration::from_millis(100), abandoned_cap: 2, pool: 2, ..WalkLimits::default() };
        let tree2 = Tree::new(nodes);
        let ran = run_walk(&tree2, &root, &config(capped), &WalkControl::new());
        let WalkEnd::StoppedNotAnswering { rest } = &ran.end else { panic!("the walk must say it stopped") };
        let threads: HashSet<_> = tree2.calls.lock().unwrap().iter().map(|(_, t)| *t).collect();
        assert!(threads.len() <= capped.pool + capped.abandoned_cap, "{} threads", threads.len());
        let not_answering = ran.results.iter().filter(|r| matches!(r.state, FolderState::NotAnswering)).count();
        assert!((2..=capped.pool + capped.abandoned_cap).contains(&not_answering));
        assert_eq!(not_answering + rest.folders_left(), 10, "every folder is either reported or handed back");
        assert!(ran.log[0].contains("stopped entering new folders"), "and says so");
        tree.let_go();
        tree2.let_go();
    }

    /// Step 3 (D3): **a failing folder is Failed, never empty; a cloud folder is In the cloud and its
    /// lister is never called; a guarded one is Not looked into; links, volumes and packages are passed
    /// over and still reported; a panic in one listing costs that folder only.**
    ///
    /// FALSIFIER: queue every sub-folder whatever `walk_enters` says (the panicking lister is called:
    /// the cloud row reds), report a failure as an empty Complete folder, or drop the not-entered
    /// results (their rows red).
    #[test]
    fn failing_cloud_and_passed_folders_are_each_reported_and_never_empty() {
        let root = PathBuf::from("R");
        let cloud = SubDir { attrs: 0x10 | 0x0040_0000, ..sub("in cloud") };
        let link = SubDir { link: true, attrs: 0x10 | 0x400, ..sub("a link") };
        let mut nodes = HashMap::new();
        nodes.insert(root.clone(), Node::Lists { photos: 3, online: 0, subs: vec![sub("refused"), cloud, link, sub("panics"), sub("fine")] });
        nodes.insert(root.join("refused"), Node::Fails(io::ErrorKind::PermissionDenied));
        nodes.insert(root.join("in cloud"), Node::MustNotList);
        nodes.insert(root.join("a link"), Node::MustNotList);
        nodes.insert(root.join("panics"), Node::MustNotList);
        nodes.insert(root.join("fine"), Node::Lists { photos: 1, online: 0, subs: vec![] });
        let tree = Tree::new(nodes);
        let ran = run_walk(&tree, &root, &config(WalkLimits::default()), &WalkControl::new());
        assert!(matches!(ran.end, WalkEnd::Finished));
        assert!(matches!(state_of(&ran.results, &root.join("refused")), FolderState::Failed(io::ErrorKind::PermissionDenied)));
        assert!(matches!(state_of(&ran.results, &root.join("in cloud")), FolderState::InTheCloud));
        assert!(matches!(state_of(&ran.results, &root.join("a link")), FolderState::Passed(DirKind::Link)));
        assert!(matches!(state_of(&ran.results, &root.join("panics")), FolderState::Failed(io::ErrorKind::Other)), "a panic costs that folder");
        assert!(matches!(state_of(&ran.results, &root.join("fine")), FolderState::Complete(_)), "and the walk goes on");
        let listed = tree.listed();
        assert!(!listed.contains(&root.join("in cloud")) && !listed.contains(&root.join("a link")), "never listed, never followed");
        assert_eq!(ran.results.len(), 6, "every folder has its one result");

        // macOS: a guarded folder is Not looked into, another volume and a package are passed over.
        let home = PathBuf::from("H");
        let mut nodes = HashMap::new();
        let card = SubDir { dev: Some(2), ..sub("card") };
        nodes.insert(home.clone(), Node::Lists { photos: 0, online: 0, subs: vec![sub("Desktop"), card, sub("Photos.photoslibrary")] });
        for name in ["Desktop", "card", "Photos.photoslibrary"] {
            nodes.insert(home.join(name), Node::MustNotList);
        }
        struct OnDevice(Tree);
        impl Lister for OnDevice {
            fn list(&self, d: &Path, m: &[&str], c: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
                self.0.list(d, m, c)
            }
            fn root(&self, _: &Path) -> RootFacts {
                RootFacts { dev: Some(1), volume_root: false }
            }
        }
        let mac = WalkConfig { platform: Platform::MacOs, home: Some(home.clone()), ..config(WalkLimits::default()) };
        let mut results = Vec::new();
        let end = walk(Arc::new(OnDevice(Tree::new(nodes))), &home, &mac, &WalkControl::new(), &mut |r| results.push(r), &|_| {});
        assert!(matches!(end, WalkEnd::Finished));
        assert!(matches!(state_of(&results, &home.join("Desktop")), FolderState::NotLookedInto));
        assert!(matches!(state_of(&results, &home.join("card")), FolderState::Passed(DirKind::OtherVolume)));
        assert!(matches!(state_of(&results, &home.join("Photos.photoslibrary")), FolderState::Passed(DirKind::Package)));
    }

    /// Step 3 (D3): **each budget ends in More to look through, and continuing finishes the tree**,
    /// each folder exactly once across the runs.
    ///
    /// FALSIFIER: end a budget in `Finished` (the rows red: the tree is short), lose the queue in the
    /// continuation (the counts red), or keep the run depth across a continuation (the depth case
    /// then goes one level a run: its run count reds).
    #[test]
    fn each_budget_ends_in_more_to_look_through_and_continuing_finishes() {
        let root = PathBuf::from("R");
        let nodes = grid(&root, 4, 3);
        let total = nodes.len();
        let cases: [(Budget, WalkLimits, Duration); 3] = [
            (Budget::Folders, WalkLimits { folders: 7, ..WalkLimits::default() }, Duration::ZERO),
            (Budget::Depth, WalkLimits { depth: 1, ..WalkLimits::default() }, Duration::ZERO),
            (Budget::Time, WalkLimits { wall: Duration::from_millis(60), pool: 1, ..WalkLimits::default() }, Duration::from_millis(15)),
        ];
        for (budget, limits, delay) in cases {
            let tree = Tree { delay, ..Tree::new(nodes.clone()) };
            let cfg = config(limits);
            let ran = run_walk(&tree, &root, &cfg, &WalkControl::new());
            let mut seen: Vec<PathBuf> = complete(&ran.results);
            let WalkEnd::MoreToLookThrough { budget: said, mut rest } = ran.end else { panic!("{budget:?}: the run must say there is more") };
            assert_eq!(said, budget);
            assert!(ran.log[0].contains("more to look through"), "{budget:?}: and say so");
            let mut runs = 1;
            loop {
                runs += 1;
                assert!(runs < 200, "{budget:?}: continuing must finish");
                let mut results = Vec::new();
                let end = walk_on(Arc::new(tree.clone()), rest, &cfg, &WalkControl::new(), &mut |r| results.push(r), &|_| {});
                seen.extend(complete(&results));
                match end {
                    WalkEnd::Finished => break,
                    WalkEnd::MoreToLookThrough { rest: more, .. } => rest = more,
                    _ => panic!("{budget:?}: only more or finished"),
                }
            }
            if budget == Budget::Depth {
                // A continued run counts its levels afresh: 4 levels at 1 level a run take 2 runs
                // (the root and its children; then two more levels below the deferred ones).
                assert_eq!(runs, 2, "a continuation goes its full depth again");
            }
            assert_eq!(seen.len(), total, "{budget:?}: every folder once");
            assert_eq!(seen.iter().collect::<HashSet<_>>().len(), total, "{budget:?}: none twice");
        }
    }

    /// Falsifier: bypass admission, release before the cache handover, or leak its slot.
    /// The directory and its synchronous consumer occupy one shared slot per delivered folder.
    #[test]
    fn a_listing_keeps_one_shared_slot_through_its_cache_handover() {
        #[derive(Default)]
        struct OneSlot { busy: std::sync::atomic::AtomicBool, admitted: AtomicUsize }
        impl ListingSlots for OneSlot {
            fn try_start(&self) -> bool {
                if self.busy.swap(true, Ordering::SeqCst) { return false; }
                self.admitted.fetch_add(1, Ordering::SeqCst);
                true
            }
            fn wait_if_parked(&self, _: &dyn Fn() -> bool) {
                unreachable!("the one slot is held by an outstanding listing of this walk")
            }
            fn finish(&self) { assert!(self.busy.swap(false, Ordering::SeqCst)); }
        }
        let slots = Arc::new(OneSlot::default());
        let root = PathBuf::from("generated");
        let tree = Arc::new(Tree::new(grid(&root, 4, 1)));
        let mut control = WalkControl::new();
        control.share_listing_slots(slots.clone());
        let cfg = config(WalkLimits { pool: 4, wall: Duration::from_secs(5), ..WalkLimits::default() });
        let mut delivered = 0;
        let end = walk(tree, &root, &cfg, &control, &mut |_| {
            assert!(slots.busy.load(Ordering::SeqCst));
            delivered += 1;
        }, &|_| {});
        assert!(matches!(end, WalkEnd::Finished));
        assert_eq!((delivered, slots.admitted.load(Ordering::SeqCst)), (5, 5));
        assert!(!slots.busy.load(Ordering::SeqCst));
    }

    /// Step 3 (D3): **a cancel stops within one folder; raising a folder serves it next.**
    ///
    /// FALSIFIER: stop checking the generation before a dispatch (more folders are listed after the
    /// cancel), or ignore the raised folder (the order rows red).
    #[test]
    fn a_cancel_stops_within_one_folder_and_a_raised_folder_is_served_next() {
        let root = PathBuf::from("R");
        let one = WalkLimits { pool: 1, ..WalkLimits::default() };
        let tree = Tree::new(grid(&root, 5, 2));
        let control = WalkControl::new();
        let c = control.clone();
        tree.on(root.join("f001"), move || c.cancel());
        let ran = run_walk(&tree, &root, &config(one), &control);
        assert!(matches!(ran.end, WalkEnd::Cancelled));
        assert_eq!(tree.listed().last(), Some(&root.join("f001")), "nothing listed after the folder that saw the cancel");
        assert!(complete(&ran.results).iter().all(|p| *p != root.join("f001")), "its result is dropped");

        // Raised before it is found: served as soon as it is.
        let tree = Tree::new(grid(&root, 5, 2));
        let control = WalkControl::new();
        let c = control.clone();
        let wanted = root.join("f004").join("f003");
        let w = wanted.clone();
        tree.on(root.join("f001"), move || c.raise(w.clone()));
        let ran = run_walk(&tree, &root, &config(one), &control);
        assert!(matches!(ran.end, WalkEnd::Finished));
        let listed = tree.listed();
        let raised_at = listed.iter().position(|p| *p == wanted).unwrap();
        let found_at = listed.iter().position(|p| *p == root.join("f004")).unwrap();
        assert_eq!(raised_at, found_at + 1, "served as soon as it was found, before the queue");
        // Raised when already found: next.
        let tree = Tree::new(grid(&root, 5, 2));
        let control = WalkControl::new();
        let c = control.clone();
        let w = root.join("f003");
        tree.on(root.join("f000"), move || c.raise(w.clone()));
        run_walk(&tree, &root, &config(one), &control);
        let listed = tree.listed();
        assert_eq!(listed[1], root.join("f000"));
        assert_eq!(listed[2], root.join("f003"), "the raised folder goes before f001 and f002");
    }

    /// Step 3 (D3, the owner's privacy rule): **the walk's log holds no name**: counts and times only.
    /// The row fails on any path separator, any dot (no file extension can pass), or any name of the
    /// tree.
    ///
    /// FALSIFIER: put the chosen folder's path, or a failing folder's name, into `walk_line`.
    #[test]
    fn the_walks_log_holds_no_name() {
        let root = PathBuf::from("Secret Trip").join("Day 1.2024");
        let mut nodes = grid(&root, 3, 2);
        nodes.insert(root.join("f001"), Node::Fails(io::ErrorKind::PermissionDenied));
        let cloud = SubDir { attrs: 0x10 | 0x0040_0000, ..sub("Hidden Cove.jpg") };
        if let Some(Node::Lists { subs, .. }) = nodes.get_mut(&root) {
            subs.push(cloud);
        }
        let ran = run_walk(&Tree::new(nodes), &root, &config(WalkLimits::default()), &WalkControl::new());
        assert_eq!(ran.log.len(), 1);
        let line = &ran.log[0];
        assert!(line.starts_with("walk: "), "{line}");
        for bad in ['/', '\\', '.'] {
            assert!(!line.contains(bad), "the line holds {bad:?}");
        }
        for name in ["Secret", "Trip", "Day", "Cove", "f00", "jpg"] {
            assert!(!line.contains(name), "the line holds a name");
        }
        assert!(line.contains("1 failed") && line.contains("1 in the cloud"), "the counts are there");
    }

    /// Step 3 (D3, LQ15 A): **a Complete folder says how many of its photos are online-only.** "All,
    /// and at least one" is the cloud-only folder as OneDrive makes it; true only for the first folder.
    ///
    /// FALSIFIER: count every photo as online-only, or let `all_online_only` be true for an empty
    /// folder (drop the `> 0`).
    #[test]
    fn a_complete_folder_counts_its_online_only_photos() {
        let root = PathBuf::from("R");
        let mut nodes = HashMap::new();
        nodes.insert(root.clone(), Node::Lists { photos: 0, online: 0, subs: vec![sub("all"), sub("some"), sub("none"), sub("empty")] });
        nodes.insert(root.join("all"), Node::Lists { photos: 4, online: 4, subs: vec![] });
        nodes.insert(root.join("some"), Node::Lists { photos: 4, online: 2, subs: vec![] });
        nodes.insert(root.join("none"), Node::Lists { photos: 4, online: 0, subs: vec![] });
        nodes.insert(root.join("empty"), Node::Lists { photos: 0, online: 0, subs: vec![] });
        let ran = run_walk(&Tree::new(nodes), &root, &config(WalkLimits::default()), &WalkControl::new());
        for (name, count, all) in [("all", 4, true), ("some", 2, false), ("none", 0, false), ("empty", 0, false)] {
            let FolderState::Complete(c) = state_of(&ran.results, &root.join(name)) else { panic!("{name}") };
            assert_eq!((c.online_only, c.all_online_only()), (count, all), "{name}");
        }
    }

    pub(super) struct Scratch(pub(super) PathBuf);
    impl Scratch {
        pub(super) fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().canonicalize().unwrap();
            let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let path = root.join(format!("falcon_walk_{}_{}_{}", std::process::id(), nonce, NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folder_landing_uses_own_photos_then_entries_below() {
        use FolderLanding::*;
        let tree = Scratch::new();
        let root = &tree.0;
        let land = || {
            let mut catalogue = crate::FolderCatalogue::read(root, || false).unwrap();
            let own = !catalogue.finish(|| false).unwrap().shots.is_empty();
            catalogue.landing(own, || config(WalkLimits::default()), || false)
        };
        let catalogue = crate::FolderCatalogue::read(root, || false).unwrap();
        let leaf = catalogue.landing(false, || panic!("a leaf started a look"), || false);
        let deep = root.join("event/day");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("._thumbnail.jpg"), []).unwrap();
        std::fs::write(deep.join("notes.txt"), []).unwrap();
        let empty_tree = land();
        std::fs::write(deep.join("one.CR3"), []).unwrap();
        let below = land();
        std::fs::write(root.join("own.PNG"), []).unwrap();
        assert_eq!([leaf, empty_tree, below, land()], [NoPhotos, NoPhotos, FrontPage, Photos]);
    }

    #[test]
    fn folder_landing_stops_at_first_photo() {
        use FolderLanding::*;
        let tree = Scratch::new();
        for name in ["first", "later"] { std::fs::create_dir(tree.0.join(name)).unwrap(); }
        std::fs::write(tree.0.join("first/found.jpg"), []).unwrap();
        let cfg = config(WalkLimits::default());
        let mut calls = Vec::new();
        let children = || vec![sub("first"), sub("later")];
        let kind = landing::look(&tree.0, children(), &cfg, 2, &|| false, &mut |dir, stop| {
            calls.push(dir.to_owned());
            DiskLister::look(dir, stop)
        });
        assert_eq!((calls, kind), (vec![tree.0.join("first")], FrontPage));
    }

    #[test]
    fn folder_landing_budget_exhaustion_preserves_the_front_page() {
        use FolderLanding::*;
        let tree = Scratch::new();
        std::fs::create_dir(tree.0.join("first")).unwrap();
        let cfg = config(WalkLimits::default());
        let children = || vec![sub("first")];
        let never = &mut |_: &Path, _: &(dyn Fn() -> bool + Sync)| panic!("unexpected listing");
        assert_eq!(landing::look(&tree.0, vec![], &cfg, 0, &|| false, never), NoPhotos);
        let folder_limit = landing::look(&tree.0, children(), &cfg, 0, &|| false, never);
        let time_limit = landing::look(&tree.0, children(), &cfg, 2, &|| true, never);
        assert_eq!([folder_limit, time_limit], [FrontPage, FrontPage]);
    }

    #[cfg(windows)]
    #[test]
    fn an_open_does_not_let_the_library_or_landing_enter_its_cloud_child() {
        use windows::{core::HSTRING, Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE}};
        let tree = Scratch::new();
        let child = tree.0.join("child");
        std::fs::create_dir(&child).unwrap();
        for dir in [&child, &tree.0] {
            // SAFETY: generated directory, valid path for the duration of the call.
            unsafe { SetFileAttributesW(&HSTRING::from(dir.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
        }
        let catalogue = crate::FolderCatalogue::read_cloud_open(Platform::HERE, &tree.0, || false).unwrap().unwrap();
        let subs = catalogue.subdirs().to_vec();
        assert_eq!(subs.len(), 1);
        assert_eq!(guard_entries_under(&tree.0), 1);
        let cfg = config(WalkLimits::default());
        let kind = landing::look(&tree.0, subs.clone(), &cfg, 1, &|| false,
            &mut |_, _| panic!("landing entered cloud child"));
        assert_eq!(kind, FolderLanding::FrontPage);
        assert_eq!(guard_entries_under(&tree.0), 1);
        let disk = Tree::new(HashMap::from([
            (tree.0.clone(), Node::Lists { photos: 0, online: 0, subs }),
            (child.clone(), Node::MustNotList),
        ]));
        let ran = run_walk(&disk, &tree.0, &cfg, &WalkControl::new());
        assert!(matches!(state_of(&ran.results, &child), FolderState::InTheCloud));
        assert_eq!(disk.listed(), std::slice::from_ref(&tree.0));
        assert_eq!(guard_entries_under(&tree.0), 1);
    }

    #[cfg(windows)]
    #[test]
    fn folder_landing_cloud_facts_from_the_listing_never_list_the_child() {
        let tree = Scratch::new();
        let mut cloud = sub("cloud");
        cloud.attrs = 0x1000; // OFFLINE, as in the walk's injected directory entries
        let kind = landing::look(&tree.0, vec![cloud], &config(WalkLimits::default()), 1,
            &|| false, &mut |_, _| panic!("listed a cloud-only folder"));
        assert_eq!(kind, FolderLanding::FrontPage);
    }

    /// Step 3 (D3, LQ15 A), on the real listing: **the online-only count follows today's rule for a
    /// photo: a pair counts when either of its files is.** Windows only: a file made with the
    /// `OFFLINE` bit is a placeholder by the same gate a OneDrive file passes, with no cloud provider.
    ///
    /// FALSIFIER: tag a shot at pairing from its finished file alone (drop the RAW term of
    /// `cloud_placeholder` in `scan_catalogue_subset`): the pair whose RAW alone is offline drops out
    /// of "some".
    #[cfg(windows)]
    #[test]
    fn on_disk_a_pair_is_online_only_when_either_file_is() {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        let scratch = Scratch::new();
        let write = |dir: &Path, name: &str, offline: bool| {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            if offline {
                options.attributes(crate::FILE_ATTRIBUTE_OFFLINE);
            }
            options.open(dir.join(name)).unwrap().write_all(b"x").unwrap();
        };
        for name in ["all", "some", "none", "empty"] {
            std::fs::create_dir(scratch.0.join(name)).unwrap();
        }
        write(&scratch.0.join("all"), "a.jpg", true);
        write(&scratch.0.join("all"), "b.CR3", true);
        write(&scratch.0.join("all"), "b.jpg", true);
        write(&scratch.0.join("some"), "a.jpg", false);
        write(&scratch.0.join("some"), "b.CR3", true);
        write(&scratch.0.join("some"), "b.jpg", false);
        write(&scratch.0.join("some"), "c.jpg", true);
        write(&scratch.0.join("none"), "a.jpg", false);
        write(&scratch.0.join("none"), "b.CR3", false);
        write(&scratch.0.join("none"), "b.jpg", false);
        let mut results = Vec::new();
        let cfg = config(WalkLimits::default());
        let end = walk(Arc::new(DiskLister), &scratch.0, &cfg, &WalkControl::new(), &mut |r| results.push(r), &|_| {});
        assert!(matches!(end, WalkEnd::Finished));
        for (name, photos, count, all) in [("all", 2, 2, true), ("some", 3, 2, false), ("none", 2, 0, false), ("empty", 0, 0, false)] {
            let FolderState::Complete(c) = state_of(&results, &scratch.0.join(name)) else { panic!("{name}") };
            assert_eq!((c.scan.shots.len(), c.online_only, c.all_online_only()), (photos, count, all), "{name}");
        }
    }

    /// Step 3 (D3), against real folders made here: **a tree of a few hundred folders with generated
    /// files equals a plain recursive listing of the same tree**, the hidden folder walked, the link
    /// (a junction on Windows) reported and not followed, and the log naming nothing.
    ///
    /// FALSIFIER: enter links (`WALK_POLICY`'s Link row `true`: the tree is listed again through the
    /// link and the sets differ), or skip hidden folders (the hidden folder is missing).
    #[test]
    fn a_real_tree_equals_a_plain_recursive_listing() {
        let scratch = Scratch::new();
        let root = scratch.0.join("tree");
        let mut dirs = vec![root.clone()];
        for a in 0..6 {
            for b in 0..6 {
                for c in 0..6 {
                    dirs.push(root.join(format!("a{a}")).join(format!("b{b}")).join(format!("c{c}")));
                }
            }
        }
        for d in &dirs {
            std::fs::create_dir_all(d).unwrap();
        }
        fn plain(dir: &Path, out: &mut Vec<PathBuf>) {
            out.push(dir.to_path_buf());
            for e in std::fs::read_dir(dir).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    plain(&e.path(), out);
                }
            }
        }
        let hidden = root.join("a0").join("cache");
        std::fs::create_dir(&hidden).unwrap();
        #[cfg(windows)]
        {
            let p = hidden.to_string_lossy().trim_start_matches(r"\\?\").to_string();
            assert!(std::process::Command::new("attrib").arg("+h").arg(p).stdout(std::process::Stdio::null()).status().unwrap().success());
        }
        let mut all: Vec<PathBuf> = Vec::new();
        plain(&root, &mut all);
        for (i, d) in all.iter().enumerate() {
            std::fs::write(d.join(format!("IMG_{i:04}.jpg")), b"x").unwrap();
            std::fs::write(d.join(format!("IMG_{i:04}.CR3")), b"x").unwrap();
            std::fs::write(d.join("notes.txt"), b"x").unwrap();
        }
        // A link back up the tree, made after the plain listing so that listing never sees it.
        let link = root.join("a5").join("back");
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(&link).arg(&root)
                .stdout(std::process::Stdio::null()).status().unwrap();
            assert!(made.success(), "mklink /J");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, &link).unwrap();

        let mut results = Vec::new();
        let log = Mutex::new(Vec::new());
        let cfg = WalkConfig { platform: Platform::HERE, ..config(WalkLimits::default()) };
        let end = walk(Arc::new(DiskLister), &root, &cfg, &WalkControl::new(), &mut |r| results.push(r), &|l| log.lock().unwrap().push(l.to_string()));
        assert!(matches!(end, WalkEnd::Finished));
        let walked: HashSet<PathBuf> = complete(&results).into_iter().collect();
        let expected: HashSet<PathBuf> = all.iter().cloned().collect();
        assert_eq!(walked.len(), 1 + 6 + 36 + 216 + 1, "{} folders", walked.len());
        assert_eq!(walked, expected, "the walk found exactly the plain listing's folders");
        for r in &results {
            if let FolderState::Complete(c) = &r.state {
                assert_eq!(c.scan.shots.len(), 1, "one pair per folder");
                assert!(c.scan.shots[0].has_raw && c.scan.shots[0].has_jpg);
            }
        }
        assert!(matches!(state_of(&results, &link), FolderState::Passed(DirKind::Link)));
        #[cfg(windows)]
        assert!(results.iter().find(|r| r.path == hidden).unwrap().tags.contains(Tags::HIDDEN), "walked, and tagged");
        let line = &log.lock().unwrap()[0];
        assert!(!line.contains('\\') && !line.contains('/') && !line.contains("IMG") && !line.contains("tree"), "{line}");
    }

    /// Falsifiers: exact-path priority instead of starts_with; consume the prefix after one folder;
    /// compare string prefixes ("shoot-other" would wrongly precede "shoot/child").
    #[test]
    fn b3_raised_prefix_keeps_the_subtree_ahead_of_similar_siblings() {
        let root=PathBuf::from("R");
        let mut nodes=HashMap::new();
        let node=|subs: Vec<SubDir>| Node::Lists { photos: 1, online: 0, subs };
        nodes.insert(root.clone(),node(vec![sub("a"),sub("shoot"),sub("shoot-other")]));
        nodes.insert(root.join("a"),node(vec![]));
        nodes.insert(root.join("shoot-other"),node(vec![]));
        nodes.insert(root.join("shoot"),node(vec![sub("child"),sub("z")]));
        nodes.insert(root.join("shoot/child"),node(vec![sub("deep")]));
        nodes.insert(root.join("shoot/z"),node(vec![]));
        nodes.insert(root.join("shoot/child/deep"),node(vec![]));
        let tree=Tree::new(nodes);
        let control=WalkControl::new(); control.raise(root.join("shoot"));
        run_walk(&tree,&root,&config(WalkLimits { pool:1,..WalkLimits::default() }),&control);
        assert_eq!(tree.listed(),["R","R/shoot","R/shoot/child","R/shoot/z","R/shoot/child/deep","R/a","R/shoot-other"].map(PathBuf::from));
    }

}

//! One scheduler per drive, for every read the Library makes: what is wanted most is read first, at a
//! pace the drive can take, and nothing online-only is ever opened.
//!
//! The mounted Library shares this scheduler between its cache, head, thumbnail and review reads.
//!
//! - **Order:** a click, a hover, visible tiles, dates, then the rest. Visible photo and panel tiles
//!   share turns. A request can change class before dequeue. An `AheadDate` read keeps the date order.
//! - **Width:** [`cpu_width`] follows the cores and speed setting on every drive. During the optional
//!   app-wide input interval only reads nothing on screen waits for (`Rest`, `AheadDate`) have a smaller
//!   admission limit, except the ones a client marks as awaited ([`ReadScheduler::await_where`]: something the person
//!   asked for waits on them); a mark changes that limit only, never the order, the thread's priority or the
//!   foreground flag. While the photo view shows, the parked Library starts no reads for its former screen
//!   or background. Awaited reads, panel and pointer reads, and the synchronous probe for a
//!   listing being delivered can still start, independently of the hands clock.
//! - **Near reads on a seeking drive:** within a class and its requested priority, a spinning disk,
//!   USB disk or card reads in folder order, then name order, so the head moves little. Timeline
//!   supplies priorities for uncertain dates and distance from the view; other clients use zero.
//! - **The cloud gate is asked before every open, here,** so no reader can forget it: a request whose
//!   file is online-only right now is answered Unavailable and its reader is never called.
//! - **A panic in one read costs that request only.** Results carry their originating generation;
//!   consumers reject cancelled generations, including answers already sent before cancellation.
//!
//! Readers and the gate are injected, so the order, the widths and the gate are tested with no disk.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};

use crate::support::volume::VolumeKind;
use crate::work_room::{self, Priority};

/// Completed tasks' submission-to-worker time, summed across concurrently waiting requests.
#[cfg(test)]
pub(crate) static QUEUE_WAIT_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What a read is for, most wanted first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ReadClass {
    /// The photo the person clicked.
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    Clicked = 0,
    /// One rested Review-panel pointer, with a visible browse preview to fill.
    Hover = 1,
    /// A tile on screen.
    Tile = 2,
    /// A visible Review-panel tile shares turns with the roll's visible tiles.
    PanelTile = 3,
    /// Visible previews beside the roll bar. Behind both grids; unlike
    /// PanelTile these never alternate turns with the roll's visible tiles.
    RollJump = 4,
    /// A remembered date, placement sample or raised date for what is on screen.
    Date = 5,
    /// With the app clock on, the star-count read of a folder that has left the view (`roll_thumbs`, where nothing
    /// on screen waits for it): narrowed while hands are on. Shares Date queue order and foreground accounting.
    AheadDate = 6,
    /// Everything else (ahead of the person, or the whole tree in quiet time).
    Rest = 7,
}

/// The drive a path is on, as far as the path's own text says it (no call): on Windows the path's prefix (a drive
/// letter, a share), elsewhere the volume under `/Volumes` or the start-up volume. Sixteen places: two drives may
/// share one, and then each waits for the other's reads as every drive did before drives were told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Drive(u8);
impl Drive {
    /// Not known: a read of it counts for every drive, and a job of it waits for the reads of every drive.
    pub(crate) const EVERY: Drive = Drive(0);
    const PLACES: usize = 16;

    pub(crate) fn of(path: &Path) -> Drive {
        use std::hash::Hasher;
        use std::path::Component;
        let mut parts = path.components();
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        match parts.next() {
            Some(Component::Prefix(prefix)) => {
                for byte in prefix.as_os_str().as_encoded_bytes() {
                    hash.write_u8(byte.to_ascii_lowercase());
                }
            }
            Some(Component::RootDir) => {
                let volume = match (parts.next(), parts.next()) {
                    (Some(Component::Normal(first)), Some(Component::Normal(name))) if first == "Volumes" => name,
                    _ => std::ffi::OsStr::new("/"),
                };
                hash.write(volume.as_encoded_bytes());
            }
            _ => return Drive::EVERY,
        }
        Drive(1 + (hash.finish() % (Self::PLACES as u64 - 1)) as u8)
    }
}

/// THE FOREGROUND FLAG: reads that come before the quiet services (the folder lists' background work, the folder
/// search's walk). A quiet service asks before it starts its next file and never holds a reader back; foreground
/// workers only change a counter and never wait.
///
/// - WHO COUNTS: the photo on screen, the photo view's on-screen thumbnails and the open folder's scan
///   ([`ForegroundRead::start`]: every drive), and a Library read above Rest WHILE IT RUNS, for its own drive
///   ([`Reads::running`]: the drive's scheduler takes it when a worker starts the read, so a read that is only
///   queued holds nothing back).
/// - TWO KINDS ([`ForegroundRead::screen_read`], [`ForegroundRead::any_read`]): a read for what the person looks at
///   (the photo view's, a Library tile, a clicked photo, a hover preview), and the Library's date reads, which are
///   thousands for one large folder. `folder_facts::turn` says which folder job waits for which.
/// - [`ForegroundRead::busy`]: any of them, on any drive.
///
/// The process has one set of counters ([`READS`]); a test makes its own, so rows that run side by side do not see
/// each other's reads.
pub(crate) struct Reads {
    /// By the drive's place (0: every drive) and by kind (0: for the screen, 1: a date read).
    by_drive: [[std::sync::atomic::AtomicUsize; 2]; Drive::PLACES],
    /// All of `by_drive`, by kind.
    all: [std::sync::atomic::AtomicUsize; 2],
}
static READS: Reads = Reads::new();

impl Reads {
    const SCREEN: usize = 0;
    const DATES: usize = 1;

    pub(crate) const fn new() -> Self {
        use std::sync::atomic::AtomicUsize;
        Self {
            by_drive: [const { [const { AtomicUsize::new(0) }; 2] }; Drive::PLACES],
            all: [const { AtomicUsize::new(0) }; 2],
        }
    }
    fn count(&'static self, drive: Drive, kind: usize) -> ForegroundRead {
        use std::sync::atomic::Ordering::AcqRel;
        self.all[kind].fetch_add(1, AcqRel);
        self.by_drive[usize::from(drive.0)][kind].fetch_add(1, AcqRel);
        ForegroundRead { reads: self, drive, kind }
    }
    /// A Library read of `class` that a worker starts now on `drive`. A Rest read is itself quiet.
    pub(crate) fn running(&'static self, drive: Drive, class: ReadClass) -> Option<ForegroundRead> {
        match class {
            ReadClass::Rest => None,
            ReadClass::Date => Some(self.count(drive, Self::DATES)),
            _ => Some(self.count(drive, Self::SCREEN)),
        }
    }
    fn reads(&self, drive: Drive, kind: usize) -> bool {
        use std::sync::atomic::Ordering::Acquire;
        if drive == Drive::EVERY {
            return self.all[kind].load(Acquire) != 0;
        }
        self.by_drive[0][kind].load(Acquire) != 0 || self.by_drive[usize::from(drive.0)][kind].load(Acquire) != 0
    }
    /// A read for what the person looks at runs on `drive`.
    pub(crate) fn screen_read(&self, drive: Drive) -> bool {
        self.reads(drive, Self::SCREEN)
    }
    /// Any foreground read runs on `drive`.
    pub(crate) fn any_read(&self, drive: Drive) -> bool {
        self.reads(drive, Self::SCREEN) || self.reads(drive, Self::DATES)
    }
}

pub(crate) struct ForegroundRead {
    reads: &'static Reads,
    drive: Drive,
    kind: usize,
}
impl ForegroundRead {
    /// The photo view's reads: before every quiet read, on every drive.
    pub(crate) fn start() -> Self {
        READS.count(Drive::EVERY, Reads::SCREEN)
    }
    /// A read for what the person looks at runs on `drive`.
    pub(crate) fn screen_read(drive: Drive) -> bool {
        READS.screen_read(drive)
    }
    /// Any foreground read runs on `drive`.
    pub(crate) fn any_read(drive: Drive) -> bool {
        READS.any_read(drive)
    }
    pub(crate) fn busy() -> bool {
        READS.any_read(Drive::EVERY)
    }
}
impl Drop for ForegroundRead {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::AcqRel;
        self.reads.all[self.kind].fetch_sub(1, AcqRel);
        if self.reads.by_drive[usize::from(self.drive.0)][self.kind].fetch_sub(1, AcqRel) == 1 {
            wake_rest_reads();
        }
    }
}

// Quiet reads and the photo thumbnail pool both wait for changes to the same CPU and memory
// resources. The generation prevents a wake between an eligibility check and sleeping. Its
// lock is never held across the check or a file read.
static REST_WAKE: std::sync::OnceLock<(Mutex<u64>, Condvar)> = std::sync::OnceLock::new();

pub(crate) fn wake_rest_reads() {
    if let Some((generation, changed)) = REST_WAKE.get() {
        let mut n = generation.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.wrapping_add(1);
        changed.notify_all();
    }
}

pub(crate) fn wait_for_rest<T>(eligible: impl Fn() -> Option<T>) -> T {
    if let Some(value) = eligible() { return value; }
    let (generation, changed) = REST_WAKE.get_or_init(Default::default);
    loop {
        let seen = *generation.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = eligible() { return value; }
        let current = generation.lock().unwrap_or_else(|e| e.into_inner());
        drop(changed.wait_while(current, |n| *n == seen).unwrap_or_else(|e| e.into_inner()));
    }
}

/// [`wait_for_rest`] that gives up at `until` (never, when there is none): `None` then.
pub(crate) fn wait_for_rest_until<T>(until: Option<std::time::Instant>, eligible: impl Fn() -> Option<T>) -> Option<T> {
    let Some(until) = until else { return Some(wait_for_rest(eligible)) };
    if let Some(value) = eligible() { return Some(value); }
    let (generation, changed) = REST_WAKE.get_or_init(Default::default);
    loop {
        let seen = *generation.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = eligible() { return Some(value); }
        let left = until.checked_duration_since(std::time::Instant::now()).filter(|left| !left.is_zero())?;
        let current = generation.lock().unwrap_or_else(|e| e.into_inner());
        drop(changed.wait_timeout_while(current, left, |n| *n == seen).unwrap_or_else(|e| e.into_inner()));
    }
}

impl ReadClass {
    fn queue_class(self) -> Self { if self == Self::AheadDate { Self::Date } else { self } }
    fn ahead(self) -> bool { matches!(self, Self::Rest | Self::AheadDate) }

    pub(crate) fn enter(self) -> crate::prep_priority::QuietPriority {
        crate::prep_priority::QuietPriority::enter(self == Self::Rest)
    }
}

// NO DRIVE HAS A LIMIT OF ITS OWN ON READS AT ONCE (the owner, 27 November 2026: "so just remove the limit, unless
// someone on HDD found it too slow or something"). Until then every drive but the internal SSD was held to a small
// fixed number by its kind (a spinning disk one, a USB disk or a card two, a share eight), numbers nobody had
// measured: a portable SSD that reads about 500 MB/s was read two files at a time. Now the processor's width and
// the speed setting decide on every drive ([`cpu_width`]). What is known and left alone (`docs/planning/known-issues.md`):
// on a spinning disk many whole-file reads at once make the head jump between files; reasoned, never measured, to
// cost the disk's share of that work two to three times in the worst case, not a collapse. A drive's kind still
// chooses the ORDER of its requests ([`seeks`]).

/// Whether a class's requests go in folder and name order (a drive that seeks), or in the order asked.
pub(crate) fn seeks(kind: VolumeKind) -> bool {
    matches!(kind, VolumeKind::SpinningDisk | VolumeKind::UsbDisk | VolumeKind::CardOrStick)
}

/// The CPU width the speed setting gives `cores`: the same shares the speed modes give the preview
/// workers (`support::mode_limits`): Performance all of them, Balanced and Custom all but one, Power
/// saver half of the rest (`support::efficiency_worker_share`). Never below one.
pub(crate) fn cpu_width(mode: u8, cores: usize) -> usize {
    let cores = cores.max(1);
    let width = match mode {
        crate::support::MODE_POWER_SAVER => crate::support::efficiency_worker_share(cores),
        crate::support::MODE_BALANCED | crate::support::MODE_CUSTOM => {
            cores.saturating_sub(1).max(crate::support::EFFICIENCY_CONCURRENCY_MIN)
        }
        _ => cores,
    };
    width.clamp(1, cores)
}

/// How a request ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome<T> {
    /// The reader ran.
    Read(T),
    /// A file the read would open is online-only right now: not opened, nothing downloaded.
    Unavailable,
    /// The reader panicked: this request only.
    Panicked,
}

/// One finished request.
#[derive(Debug)]
pub(crate) struct Done<K, T> {
    pub(crate) generation: u64,
    pub(crate) key: K,
    pub(crate) outcome: Outcome<T>,
    pub(crate) yielded: bool,
}

/// A queue entry is type-erased only at the drive boundary. Each client retains typed keys/results
/// and its own generation; the drive owns priority and concurrency across ALL its clients.
type Slot = (ReadClass, u64, u64, u64, u64);

/// A client keeps the requested class. The ordered drive queue puts AheadDate beside Date,
/// even though those classes have different admission widths.
fn drive_slot(mut slot: Slot) -> Slot {
    slot.0 = slot.0.queue_class();
    slot
}

#[cfg(test)]
thread_local! { pub(crate) static QUEUE_INSERTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

type WakeFn = Arc<dyn Fn() + Send + Sync>;
/// Shared completion hook. Callers bind before requesting work; notification runs outside locks.
#[derive(Clone, Default)]
pub(crate) struct ReadWake(Arc<Mutex<Option<WakeFn>>>);
impl ReadWake {
    pub(crate) fn bind(&self, wake: WakeFn) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    }
    pub(crate) fn notify(&self) {
        let wake = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(wake) = wake { wake(); }
    }
}

type Task = Box<dyn FnOnce() + Send>;
struct Scheduled {
    picture: Option<work_room::Request>,
    class: ReadClass,
    /// Something the person asked for waits on this read ([`ReadScheduler::await_where`]): never narrowed.
    awaited: bool,
    walk_cache: bool,
    run: Task,
}
impl Scheduled {
    /// Narrowed to the moving width while hands are on the app.
    fn ahead(&self) -> bool { self.class.ahead() && !self.awaited }
    /// Panel and pointer reads serve their own surface. A remembered-cache probe is
    /// synchronous with folder publication and can use its listing's slot.
    fn parkable(&self, walk_slot: bool) -> bool {
        !(self.awaited || self.walk_cache && walk_slot ||
            matches!(self.class, ReadClass::Clicked | ReadClass::Hover | ReadClass::PanelTile))
    }
    /// An awaited read queued among the Rest reads, where the narrowed queue's search does not look by itself.
    fn awaited_rest(&self) -> bool { self.awaited && self.class == ReadClass::Rest }
}
struct DriveState {
    queue: BTreeMap<Slot, (u64, Scheduled)>,
    /// The queued reads for which [`Scheduled::awaited_rest`] holds.
    awaited_rest: usize,
    /// Present only when panel tiles are queued or have just finished.
    next_visible: Option<ReadClass>,
    seq: u64,
    clients: u64,
    running: usize,
    running_ahead: usize,
    listings: usize,
    library_parked: bool,
    walk_waits: bool,
    /// Queued exceptions to the Library pause, including cache probes that may hold a listing slot.
    park_exceptions: usize,
    moving_width: usize,
    width: usize,
    closed: bool,
}
impl DriveState {
    fn walk_slot(&self) -> bool {
        // The initial ancestor probes have no listing slot. Later probes run inside
        // delivery of one completed directory and must never wait for a second slot.
        self.walk_waits || self.listings != 0
    }
    fn enqueue(&mut self, slot: Slot, (client, task): (u64, Scheduled)) {
        #[cfg(test)] QUEUE_INSERTS.with(|n| n.set(n.get() + 1));
        if slot.0 == ReadClass::PanelTile {
            self.next_visible.get_or_insert(ReadClass::Tile);
        }
        self.awaited_rest += usize::from(task.awaited_rest());
        self.park_exceptions += usize::from(!task.parkable(true));
        self.queue.insert(drive_slot(slot), (client, task));
    }
    fn take(&mut self, slot: &Slot) -> Option<(u64, Scheduled)> {
        let entry = self.queue.remove(&drive_slot(*slot))?;
        self.awaited_rest -= usize::from(entry.1.awaited_rest());
        self.park_exceptions -= usize::from(!entry.1.parkable(true));
        Some(entry)
    }
    fn clear(&mut self) {
        self.queue.clear();
        self.awaited_rest = 0;
        self.park_exceptions = 0;
    }
    /// Marks a queued read awaited or not, in place: its slot, and so its order, stay. True when that frees it from
    /// the Library pause or the hands-on width.
    fn mark(&mut self, slot: &Slot, awaited: bool) -> bool {
        let walk_slot = self.walk_slot();
        let Some((_, job)) = self.queue.get_mut(&drive_slot(*slot)) else { return false };
        if job.awaited == awaited { return false; }
        let was = job.awaited_rest();
        let was_wide = !job.parkable(true);
        let freed = awaited && (job.class.ahead() || self.library_parked && job.parkable(walk_slot));
        job.awaited = awaited;
        let now = job.awaited_rest();
        self.park_exceptions = self.park_exceptions + usize::from(!job.parkable(true)) - usize::from(was_wide);
        self.awaited_rest = self.awaited_rest + usize::from(now) - usize::from(was);
        freed
    }

    fn next_read(&mut self, hands: crate::hands_clock::State) -> Option<Scheduled> {
        // With no panel demand, the roll keeps its ordinary single pop from the tree.
        if self.next_visible == Some(ReadClass::PanelTile)
            && self.queue.first_key_value().is_some_and(|(slot, _)| slot.0 == ReadClass::Tile)
        {
            let first_panel = self.queue.range((ReadClass::PanelTile, 0, 0, 0, 0)..)
                .next().filter(|(slot, _)| slot.0 == ReadClass::PanelTile).map(|(&slot, _)| slot);
            if let Some(slot) = first_panel {
                self.next_visible = Some(ReadClass::Tile);
                let (_, task) = self.take(&slot)?;
                return Some(task);
            }
            self.next_visible = None;
        }
        let ahead_full = self.running_ahead >= hands.ahead_width(self.width, self.moving_width);
        if self.library_parked && self.park_exceptions == 0 { return None; }
        let eligible = |job: &Scheduled| {
            if ahead_full && job.ahead() || self.library_parked && job.parkable(self.walk_slot()) { return false; }
            job.picture.as_ref().is_none_or(|p| {
                p.set_priority(Priority::tile(!job.ahead()));
                p.try_start(self.width)
            })
        };
        let (&first, (_, job)) = self.queue.first_key_value()?;
        let slot = if !eligible(job) {
            // A visible Date may sit behind an ahead Date with the same queue priority, and an awaited read behind
            // Rest reads (looked for only while one is queued: the Rest reads can be a thousand).
            let rest = (ReadClass::Rest, 0, 0, 0, 0);
            let wide = |(&slot, (_, job)): (&Slot, &(u64, Scheduled))| eligible(job).then_some(slot);
            self.queue.range(..rest).find_map(wide)
                .or_else(|| if ahead_full && self.awaited_rest == 0 { None } else { self.queue.range(rest..).find_map(wide) })?
        } else { first };
        let (_, task) = self.take(&slot)?;
        if self.next_visible.is_some() {
            match slot.0 {
                ReadClass::Tile => self.next_visible = Some(ReadClass::PanelTile),
                ReadClass::PanelTile => self.next_visible = Some(ReadClass::Tile),
                _ => {}
            }
        }
        Some(task)
    }
}
struct DriveShared {
    state: Mutex<DriveState>,
    wake: Condvar,
    listing_resumed: Condvar,
    /// Whose reads these are for the foreground flag ([`Reads::running`]), and where they are counted.
    drive: Drive,
    reads: &'static Reads,
}
struct DriveOwner {
    shared: Arc<DriveShared>,
    seeks: bool,
    threads: usize,
}
impl Drop for DriveOwner {
    fn drop(&mut self) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        st.clear();
        drop(st);
        self.shared.wake.notify_all();
    }
}

/// Clone this handle for the head, tile and review readers of ONE drive. Creating another drive
/// starts another pool; clients must use `ReadScheduler::on` to share this queue and width.
#[derive(Clone)]
pub(crate) struct DriveScheduler(Arc<DriveOwner>);

impl falcon_decode::walk::ListingSlots for DriveShared {
    fn try_start(&self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.library_parked && !st.walk_waits { return false; }
        st.listings += 1;
        true
    }
    fn wait_if_parked(&self, cancelled: &dyn Fn() -> bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.library_parked && !st.walk_waits && !cancelled() {
            // Cancellation uses the walk's generation; a visibility change wakes us directly.
            st = self.listing_resumed.wait_timeout(st, std::time::Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    fn finish(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.listings -= 1;
    }
}
impl DriveScheduler {
    pub(crate) fn listing_slots(&self) -> Arc<dyn falcon_decode::walk::ListingSlots> { self.0.shared.clone() }

    /// A scheduler that does not know its drive: its reads count for every drive.
    #[cfg(test)]
    pub(crate) fn new(kind: VolumeKind, width: usize, cores: usize) -> Self {
        Self::on_drive(Drive::EVERY, &READS, kind, width, cores)
    }
    /// The scheduler of the drive `root` is on.
    pub(crate) fn for_root(root: &Path, kind: VolumeKind, width: usize, cores: usize) -> Self {
        Self::on_drive(Drive::of(root), &READS, kind, width, cores)
    }
    /// [`Self::for_root`] counting its running reads in a test's own counters.
    #[cfg(test)]
    pub(crate) fn counting_in(reads: &'static Reads, root: &Path, kind: VolumeKind, width: usize, cores: usize) -> Self {
        Self::on_drive(Drive::of(root), reads, kind, width, cores)
    }
    fn on_drive(drive: Drive, reads: &'static Reads, kind: VolumeKind, width: usize, cores: usize) -> Self {
        let threads = cores.max(1);
        let shared = Arc::new(DriveShared {
            state: Mutex::new(DriveState { queue: BTreeMap::new(), awaited_rest: 0, next_visible: None, seq: 0, clients: 0,
                running: 0, running_ahead: 0, listings: 0, park_exceptions: 0, library_parked: false, walk_waits: false, moving_width: crate::thumb_width::shipped(cores), width: width.clamp(1, threads), closed: false }),
            wake: Condvar::new(),
            listing_resumed: Condvar::new(),
            drive,
            reads,
        });
        let mut started = 0;
        for _ in 0..threads {
            let shared = shared.clone();
            if std::thread::Builder::new().name("falcon-library-read".into()).spawn(move || work(&shared)).is_ok() {
                started += 1;
            }
        }
        Self(Arc::new(DriveOwner { shared, seeks: seeks(kind), threads: started }))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, DriveState> {
        self.0.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    #[cfg(test)]
    pub(crate) fn width(&self) -> usize { self.lock().width }
    /// The classes of the reads waiting on this drive, in the order they are taken.
    #[cfg(test)]
    pub(crate) fn queued_classes(&self) -> Vec<ReadClass> { self.lock().queue.values().map(|(_, task)| task.class).collect() }
    /// The reads waiting on this drive that it starts at once under `hands` while the moving width is already busy
    /// with work ahead (and the drive's own width is no limit), in the order they start: each read's `Slot` place 2
    /// (on a seeking drive, the folder it was asked for) and whether it is awaited. Counted on a copy of the queue:
    /// nothing runs.
    #[cfg(test)]
    pub(crate) fn admitted_with_ahead_busy(&self, hands: crate::hands_clock::State) -> Vec<(u64, bool)> {
        self.admissions(hands, true)
    }
    #[cfg(test)]
    pub(crate) fn admissions(&self, hands: crate::hands_clock::State, busy: bool) -> Vec<(u64, bool)> {
        let started = Arc::new(Mutex::new(Vec::new()));
        let mut copy = {
            let st = self.lock();
            let mut copy = DriveState { queue: BTreeMap::new(), awaited_rest: 0, next_visible: None, seq: 0, clients: 0,
                listings: st.listings, park_exceptions: 0, library_parked: st.library_parked, walk_waits: st.walk_waits,
                running: usize::from(busy) * st.moving_width, running_ahead: usize::from(busy) * st.moving_width, moving_width: st.moving_width,
                width: usize::MAX, closed: false };
            for (&slot, (client, job)) in &st.queue {
                let (started, awaited) = (started.clone(), job.awaited);
                copy.enqueue(slot, (*client, Scheduled { picture: None, class: job.class, awaited, walk_cache: job.walk_cache,
                    run: Box::new(move || started.lock().unwrap().push((slot.2, awaited))) }));
            }
            copy
        };
        while let Some(job) = copy.next_read(hands) {
            copy.running_ahead += usize::from(job.ahead());
            copy.running += 1;
            (job.run)();
        }
        let started = started.lock().unwrap().clone();
        started
    }
    pub(crate) fn set_library_parked(&self, parked: bool, walk_waits: bool) {
        let mut st = self.lock();
        if (st.library_parked, st.walk_waits) == (parked, walk_waits) { return; }
        (st.library_parked, st.walk_waits) = (parked, walk_waits);
        drop(st);
        self.0.shared.listing_resumed.notify_all();
        self.0.shared.wake.notify_all();
    }
    pub(crate) fn set_width(&self, width: usize) {
        self.lock().width = width.clamp(1, self.0.threads.max(1));
        self.0.shared.wake.notify_all();
    }
}

struct Client<K> {
    pictures: HashMap<K, work_room::Handle>,
    queued: HashMap<K, Slot>,
    generation: u64,
    closed: bool,
    /// Which of this client's reads something the person asked for waits on ([`ReadScheduler::await_where`]).
    awaited: Option<Awaits<K>>,
}
/// A client's test of a read's key: true when something the person asked for waits on that read.
pub(crate) type Awaits<K> = Arc<dyn Fn(&K) -> bool + Send + Sync>;
type Reader<K,T> = Arc<dyn Fn(&K) -> T + Send + Sync>;
type Gate = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// One Library session's drive. Reader probing/thread creation is lazy on its first worker;
/// the model separately starts the cache lifecycle worker before launching its walk.
/// Cache, head, thumbnail and review clients share the reader scheduler.
#[derive(Clone)]
pub(crate) struct SessionDrive(Arc<SessionResources>);
struct SessionResources {
    root: PathBuf,
    scheduler: std::sync::OnceLock<DriveScheduler>,
    parking: Mutex<(bool, bool)>,
    capture: Option<crate::support::date_cache_capture::Capture>,
    cache: std::sync::OnceLock<crate::support::date_cache_lifecycle::Session>,
}
impl SessionDrive {
    pub(crate) fn new(root: PathBuf) -> Self { Self::with_capture(root, None) }
    /// UI entry: carry the loaded limits into the session before any worker can start.
    pub(crate) fn remembering(root: PathBuf, limits: crate::support::date_cache_placement::Limits) -> Self {
        Self::with_capture(root, Some(crate::support::date_cache_capture::Capture::new(limits)))
    }
    fn with_capture(root: PathBuf, capture: Option<crate::support::date_cache_capture::Capture>) -> Self {
        Self(Arc::new(SessionResources { root, capture, scheduler: Default::default(),
            parking: Mutex::new((false, false)), cache: Default::default() }))
    }
    /// Apply visibility on the frame thread, including before the first worker creates the drive.
    pub(crate) fn set_library_parked(&self, parked: bool, walk_waits: bool) {
        let mut state = self.0.parking.lock().unwrap_or_else(|e| e.into_inner());
        if *state == (parked, walk_waits) { return; }
        *state = (parked, walk_waits);
        if let Some(drive) = self.0.scheduler.get() { drive.set_library_parked(parked, walk_waits); }
    }
    pub(crate) fn capture(&self) -> Option<&crate::support::date_cache_capture::Capture> { self.0.capture.as_ref() }
    pub(crate) fn start_cache(&self) -> std::io::Result<()> {
        if let Some(capture) = self.capture() {
            if self.0.cache.get().is_none() { let _ = self.0.cache.set(crate::support::date_cache_lifecycle::Session::start(capture.clone())?); }
        }
        Ok(())
    }
    pub(crate) fn cache(&self) -> Option<&crate::support::date_cache_lifecycle::Session> { self.0.cache.get() }
    pub(crate) fn scheduler(&self) -> DriveScheduler {
        self.scheduler_with(|| {
            let kind = debug_drive_kind().unwrap_or_else(|| crate::support::volume::volume_kind(&self.0.root));
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            let width = cpu_width(crate::support::saved_mode(), cores);
            DriveScheduler::for_root(&self.0.root, kind, width, cores)
        })
    }
    pub(crate) fn scheduler_with(&self, make: impl FnOnce() -> DriveScheduler) -> DriveScheduler {
        let drive = self.0.scheduler.get_or_init(make);
        // The frame can change visibility while a worker probes the volume and starts the pool.
        let state = self.0.parking.lock().unwrap_or_else(|e| e.into_inner());
        drive.set_library_parked(state.0, state.1);
        drive.clone()
    }
}

/// `FALCON_DEBUG_LIBRARY_DRIVE=usb|disk|card|share|unknown`: a diagnostic switch of the `FALCON_DEBUG_*` family. The
/// Library's reads of this run take that drive class's ORDER ([`seeks`]; no class has a limit any more) whatever drive
/// the folder is on, so a run on an internal SSD can have a USB disk's two readers
/// (`scripts/library-background-return.py`). Nothing else asks it: the folder's real drive still decides every other
/// rule. Unset or another word: the real drive. Windows only, as the script is (elsewhere: always the real drive).
#[cfg(not(windows))]
fn debug_drive_kind() -> Option<VolumeKind> {
    None
}
#[cfg(windows)]
fn debug_drive_kind() -> Option<VolumeKind> {
    match std::env::var("FALCON_DEBUG_LIBRARY_DRIVE").ok()?.trim() {
        "usb" => Some(VolumeKind::UsbDisk),
        "disk" => Some(VolumeKind::SpinningDisk),
        "card" => Some(VolumeKind::CardOrStick),
        "share" => Some(VolumeKind::NetworkShare),
        "unknown" => Some(VolumeKind::Unknown),
        _ => None,
    }
}

/// A typed client on a drive's shared queue. Cancelling or dropping this handle affects only this
/// client. Results already sent still carry their originating generation for the receiving service.
pub(crate) struct ReadScheduler<K: Clone + Eq + Hash + Send + 'static, T: Send + 'static> {
    drive: DriveScheduler,
    id: u64,
    pub(crate) walk_cache: bool,
    client: Arc<Mutex<Client<K>>>,
    read: Reader<K,T>,
    online_only: Gate,
    done: mpsc::Sender<Done<K,T>>,
    wake: ReadWake,
}
impl<K: Clone + Eq + Hash + Send + 'static, T: Send + 'static> ReadScheduler<K,T> {
    /// Convenience for a standalone service. A Library drive creates one DriveScheduler and uses
    /// `on` for each of its services instead.
    #[cfg(test)]
    pub(crate) fn new(kind: VolumeKind, width: usize, cores: usize,
        read: impl Fn(&K) -> T + Send + Sync + 'static,
        online_only: impl Fn(&Path) -> bool + Send + Sync + 'static,
        done: mpsc::Sender<Done<K,T>>) -> Self {
        Self::on(DriveScheduler::new(kind, width, cores), read, online_only, done)
    }
    pub(crate) fn on(drive: DriveScheduler,
        read: impl Fn(&K) -> T + Send + Sync + 'static,
        online_only: impl Fn(&Path) -> bool + Send + Sync + 'static,
        done: mpsc::Sender<Done<K,T>>) -> Self {
        let id = { let mut st = drive.lock(); st.clients += 1; st.clients };
        Self { drive, id, walk_cache: false, client: Arc::new(Mutex::new(Client { pictures: HashMap::new(), queued: HashMap::new(), generation: 0, closed: false, awaited: None })),
            read: Arc::new(read), online_only: Arc::new(online_only), done, wake: ReadWake::default() }
    }
    pub(crate) fn wake_with(&mut self, wake: ReadWake) { self.wake = wake; }
    fn lock(&self) -> std::sync::MutexGuard<'_, Client<K>> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn drive(&self) -> DriveScheduler { self.drive.clone() }
    /// Locks always go client -> drive. Workers release the drive lock before touching a client.
    pub(crate) fn submit(&self, key: K, class: ReadClass, folder: u32, position: u32, files: Vec<PathBuf>) {
        self.submit_priority(key, class, 0, folder, position, files);
    }
    /// Priority within a class: uncertain visible dates first, or distance from the current view.
    /// Zero preserves the existing locality/arrival ordering for all other clients.
    pub(crate) fn submit_priority(&self, key: K, class: ReadClass, priority: u64, folder: u32, position: u32, files: Vec<PathBuf>) {
        self.enqueue(key, class, priority, folder, position, files, None);
    }
    // At width one a new tile's header has to use the same reader. The old
    // request gets its ticket back via Done once its decoder reaches a boundary.
    pub(crate) fn yield_for_visible(&self) {
        let client = self.lock();
        if self.drive.lock().width == 1 {
            for active in client.pictures.values() { active.yield_running(); }
        }
    }
    pub(crate) fn picture(&self, key: K, class: ReadClass, folder: u32, position: u32, path: PathBuf,
                          plan: work_room::Plan, resumed: bool) {
        let shared = Arc::downgrade(&self.drive.0.shared);
        let pool = work_room::Pool::Drive(shared.as_ptr() as usize);
        let wake = Arc::new(move || if let Some(shared) = shared.upgrade() {
            drop(shared.state.lock().unwrap_or_else(|e| e.into_inner()));
            shared.wake.notify_all();
        });
        let request = work_room::Request::new(pool, plan.cost, Priority::tile(!class.ahead()), Arc::default(), Some(wake));
        request.register(&plan);
        request.thumbnail(&path);
        self.enqueue(key, class, u64::from(resumed), folder, position, vec![path], Some(request));
    }
    fn enqueue(&self, key: K, class: ReadClass, priority: u64, folder: u32, position: u32,
               files: Vec<PathBuf>, picture: Option<work_room::Request>) {
        let mut client = self.lock();
        let mut st = self.drive.lock();
        if let Some(old) = client.queued.remove(&key) { st.take(&old); }
        let tiff = picture.as_ref().and_then(work_room::Request::tiff_job);
        let stop = picture.as_ref().map(|p| {
            client.pictures.insert(key.clone(), p.handle());
            p.stop()
        });
        st.seq += 1;
        let awaited = client.awaited.as_ref().is_some_and(|awaits| awaits(&key));
        let slot = if self.drive.0.seeks { (class, priority, u64::from(folder), u64::from(position), st.seq) }
            else { (class, priority, st.seq, 0, st.seq) };
        client.queued.insert(key.clone(), slot);
        let generation = client.generation;
        let state = self.client.clone();
        let (read, gate, done) = (self.read.clone(), self.online_only.clone(), self.done.clone());
        let wake = self.wake.clone();
        #[cfg(test)] let queued = std::time::Instant::now();
        let task = Box::new(move || {
            #[cfg(test)] QUEUE_WAIT_NS.fetch_add(queued.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            {
                let mut c = state.lock().unwrap_or_else(|e| e.into_inner());
                // `raise` changes a class, not its sequence. A replacement keeps its own entry.
                if c.queued.get(&key).is_some_and(|s| s.4 == slot.4) { c.queued.remove(&key); }
                if c.closed || c.generation != generation { return; }
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if files.iter().any(|p| gate(p)) { Outcome::Unavailable }
                else if let Some(stop) = &stop {
                    Outcome::Read(falcon_decode::admission::run_with_tiff(&files[0], None, stop.clone(), tiff, || read(&key)))
                } else { Outcome::Read(read(&key)) }
            })).unwrap_or(Outcome::Panicked);
            let (current,yielded) = {
                let mut c = state.lock().unwrap_or_else(|e| e.into_inner());
                let yielded = stop.is_some() && c.pictures.remove(&key).is_some_and(|h| h.yielded());
                (!c.closed && c.generation == generation
                    && (yielded || !stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::Acquire))), yielded)
            };
            if current { let _ = done.send(Done { generation, key, outcome, yielded }); wake.notify(); }
        });
        st.enqueue(slot, (self.id, Scheduled { picture, class, awaited, walk_cache: self.walk_cache, run: task }));
        drop(st); drop(client);
        self.drive.0.shared.wake.notify_one();
    }
    pub(crate) fn raise(&self, key: &K, class: ReadClass) -> bool {
        self.raise_priority(key, class, 0)
    }
    pub(crate) fn raise_priority(&self, key: &K, class: ReadClass, priority: u64) -> bool {
        let mut client = self.lock();
        let Some(slot) = client.queued.get_mut(key) else { return false };
        if (slot.0, slot.1) == (class, priority) {
            // A worker may already have taken it and still be waiting for the client lock.
            return self.drive.lock().queue.contains_key(&drive_slot(*slot));
        }
        self.move_read(slot, class, priority)
    }
    /// Date passes also run when only a read has finished. Check the borrowed keys in this
    /// client and touch the shared drive queue only for jobs that actually moved.
    pub(crate) fn reprioritize(&self, priority: impl Fn(&K) -> (ReadClass, u64)) {
        for (key, slot) in &mut self.lock().queued {
            let (class, rank) = priority(key);
            if (slot.0, slot.1) != (class, rank) {
                self.move_read(slot, class, rank);
            }
        }
    }
    fn move_read(&self, slot: &mut Slot, class: ReadClass, priority: u64) -> bool {
        let mut st = self.drive.lock();
        let Some((owner, task)) = st.take(slot) else { return false };
        slot.0 = class;
        slot.1 = priority;
        let was_ahead = task.ahead();
        let was_parkable = task.parkable(st.walk_slot());
        let task = Scheduled { class, ..task };
        let freed = was_ahead && !task.ahead() && crate::hands_clock::enabled()
            || st.library_parked && was_parkable && !task.parkable(st.walk_slot());
        st.enqueue(*slot, (owner, task));
        if freed {
            self.drive.0.shared.wake.notify_one();
        }
        true
    }
    pub(crate) fn drop_request(&self, key: &K) -> bool {
        let mut client = self.lock();
        let queued = client.queued.remove(key).is_some_and(|slot| self.drive.lock().take(&slot).is_some());
        let picture = client.pictures.remove(key);
        queued || picture.is_some_and(|p| p.cancel_heavy())
    }
    pub(crate) fn cancel(&self) {
        let mut client = self.lock();
        client.generation += 1;
        for (_, p) in client.pictures.drain() { p.cancel_heavy(); }
        let mut st = self.drive.lock();
        for (_, slot) in client.queued.drain() { st.take(&slot); }
    }
    /// The reads of this client that something the person asked for waits on, from now until the next call (`None`:
    /// none): queued ones are marked again in place and new ones as they are asked. A mark keeps the read's class,
    /// order, thread priority and foreground flag. Awaited reads pass both the hands-on limit and the Library pause.
    pub(crate) fn await_where(&self, awaited: Option<Awaits<K>>) {
        let mut client = self.lock();
        let mut st = self.drive.lock();
        let mut freed = false;
        for (key, slot) in &client.queued {
            freed |= st.mark(slot, awaited.as_ref().is_some_and(|awaits| awaits(key)));
        }
        client.awaited = awaited;
        drop(st); drop(client);
        if freed { self.drive.0.shared.wake.notify_all(); }
    }
    pub(crate) fn generation(&self) -> u64 { self.lock().generation }
    pub(crate) fn set_width(&self, width: usize) { self.drive.set_width(width); }
    pub(crate) fn queued(&self) -> usize { self.lock().queued.len() }
    /// A parked client's unrelated requests stay queued. They must not consume the bounded
    /// producer window for reads which the current photo list awaits.
    pub(crate) fn unawaited_queued(&self) -> usize {
        let client = self.lock();
        match &client.awaited {
            Some(awaited) => client.queued.keys().filter(|key| !awaited(key)).count(),
            None => client.queued.len(),
        }
    }
    pub(crate) fn is_queued(&self, key: &K) -> bool { self.lock().queued.contains_key(key) }
    pub(crate) fn queued_keys(&self) -> Vec<K> { self.lock().queued.keys().cloned().collect() }
}
impl<K: Clone + Eq + Hash + Send + 'static, T: Send + 'static> Drop for ReadScheduler<K,T> {
    fn drop(&mut self) { self.cancel(); self.lock().closed = true; }
}
fn work(shared: &DriveShared) {
    falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
    loop {
        let task = {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if st.closed { return; }
                let hands = crate::hands_clock::now();
                if st.running < st.width {
                    if let Some(task) = st.next_read(hands) {
                        st.running_ahead += usize::from(task.ahead());
                        st.running += 1;
                        break task;
                    }
                }
                st = if hands.active() && st.running < st.width && !st.queue.is_empty() {
                    hands.wait(&shared.wake, st)
                } else { shared.wake.wait(st).unwrap_or_else(|e| e.into_inner()) };
            }
        };
        let ahead = task.ahead();
        let Scheduled { class, picture, run, .. } = task;
        // The flag is held while the read runs, never while it is queued.
        let foreground = shared.reads.running(shared.drive, class.queue_class());
        let priority = class.enter();
        run();
        drop(picture);
        drop(priority);
        drop(foreground);
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.running -= 1;
        st.running_ahead -= usize::from(ahead);
        drop(st);
        shared.wake.notify_one();
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{MODE_BALANCED, MODE_CUSTOM, MODE_PERFORMANCE, MODE_POWER_SAVER};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn hands_clock_library_reads_use_the_class_at_dequeue() {
        crate::hands_clock::panel_cases(|hands, active| {
            let mut drive = DriveState { queue: BTreeMap::new(), awaited_rest: 0, next_visible: None, seq: 0, clients: 0,
                running: 4, running_ahead: 4, listings: 0, park_exceptions: 0, library_parked: false, walk_waits: false, moving_width: 4, width: 19, closed: false };
            for (seq, class) in [ReadClass::AheadDate, ReadClass::Date, ReadClass::Rest,
                    ReadClass::RollJump, ReadClass::PanelTile, ReadClass::Tile, ReadClass::Tile, ReadClass::Clicked, ReadClass::Hover].into_iter().enumerate() {
                drive.enqueue((class.queue_class(), 0, seq as u64, 0, seq as u64), (1, Scheduled { picture: None, class, awaited: false, walk_cache: false, run: Box::new(|| {}) }));
            }
            let admitted: Vec<_> = std::iter::from_fn(|| drive.next_read(hands)).map(|job| job.class).collect();
            assert_eq!(&admitted[..6], &[ReadClass::Clicked, ReadClass::Hover, ReadClass::Tile, ReadClass::PanelTile, ReadClass::Tile, ReadClass::RollJump]);
            if active {
                assert_eq!(&admitted[6..], &[ReadClass::Date], "a visible date passes an ahead date");
                drive.running_ahead -= 1;
                assert_eq!(drive.next_read(hands).unwrap().class, ReadClass::AheadDate);
                drive.running_ahead += 1;
                assert!(drive.next_read(hands).is_none());
            } else { assert_eq!(&admitted[6..], &[ReadClass::AheadDate, ReadClass::Date, ReadClass::Rest]); }
        });
    }

    /// A gate the row holds shut until it lets go, so requests pile up behind the first read.
    #[derive(Clone, Default)]
    struct Hold(Arc<(Mutex<bool>, Condvar)>);
    impl Hold {
        fn wait(&self) {
            let mut open = self.0 .0.lock().unwrap();
            while !*open {
                open = self.0 .1.wait(open).unwrap();
            }
        }
        fn open(&self) {
            *self.0 .0.lock().unwrap() = true;
            self.0 .1.notify_all();
        }
    }

    fn collect<K, T>(rx: &mpsc::Receiver<Done<K, T>>, n: usize) -> Vec<Done<K, T>> {
        (0..n).map(|_| rx.recv_timeout(Duration::from_secs(10)).expect("a result")).collect()
    }

    fn file(name: &str) -> Vec<PathBuf> {
        vec![PathBuf::from(name)]
    }

    /// Step 6 (D7): **a clicked request overtakes queued ones of every other class**, and the classes
    /// go in their order: clicked, tiles, dates, the rest.
    ///
    /// FALSIFIER: order the queue by arrival alone (drop the class from the slot): the clicked request
    /// waits its turn.
    #[test]
    fn a_clicked_request_overtakes_every_other_class() {
        let hold = Hold::default();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let started = Hold::default();
        let (h, o, st) = (hold.clone(), order.clone(), started.clone());
        let s = ReadScheduler::new(VolumeKind::InternalSsd, 1, 8, move |k: &u32| {
            if *k == 0 {
                st.open();
                h.wait();
            }
            o.lock().unwrap().push(*k);
        }, |_| false, tx);
        s.submit(0, ReadClass::Rest, 0, 0, file("first"));
        started.wait(); // the first read is running, so the rest queue behind it
        for (k, class) in [(1, ReadClass::Rest), (2, ReadClass::Date), (3, ReadClass::Tile), (4, ReadClass::Rest), (5, ReadClass::Date), (6, ReadClass::Tile)] {
            s.submit(k, class, 0, 0, file("x"));
        }
        s.submit(7, ReadClass::Clicked, 0, 0, file("clicked"));
        hold.open();
        collect(&rx, 8);
        assert_eq!(*order.lock().unwrap(), [0, 7, 3, 6, 2, 5, 1, 4]);
    }

    /// **Never more reads at once than the width given, and a seeking drive's requests go in folder then name order**
    /// whatever order they were asked in.
    ///
    /// FALSIFIER: start reads past the width (`running < width` dropped: the peak rows red), or ignore the folder
    /// and position on a seeking drive (the order reds).
    #[test]
    fn a_seeking_drive_reads_in_folder_and_name_order_and_never_past_its_width() {
        let width = 1;
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let hold = Hold::default();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let (l, p, h, o) = (live.clone(), peak.clone(), hold.clone(), order.clone());
        let s = ReadScheduler::new(VolumeKind::SpinningDisk, width, 16, move |k: &(u32, u32)| {
            h.wait();
            let n = l.fetch_add(1, Ordering::SeqCst) + 1;
            p.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1));
            l.fetch_sub(1, Ordering::SeqCst);
            o.lock().unwrap().push(*k);
        }, |_| false, tx);
        let mut asks: Vec<(u32, u32)> = (0..4).flat_map(|f| (0..10).map(move |i| (f, i))).collect();
        // Asked in a scrambled order.
        asks.sort_by_key(|(f, i)| (i * 7 + f * 13) % 17);
        for (f, i) in &asks {
            s.submit((*f, *i), ReadClass::Rest, *f, *i, file("x"));
        }
        hold.open();
        collect(&rx, 40);
        assert_eq!(peak.load(Ordering::SeqCst), 1, "one read at a time at width one");
        let got = order.lock().unwrap().clone();
        let mut sorted = got.clone();
        sorted.sort();
        // The first read may be whichever came first; every read after it goes in folder and name order.
        assert_eq!(&got[1..], &sorted.iter().filter(|k| **k != got[0]).copied().collect::<Vec<_>>()[..]);

        // Width two: two at once at most, even with many cores.
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();
        let (l, p) = (live.clone(), peak.clone());
        let s = ReadScheduler::new(VolumeKind::CardOrStick, 2, 32, move |_: &u32| {
            let n = l.fetch_add(1, Ordering::SeqCst) + 1;
            p.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            l.fetch_sub(1, Ordering::SeqCst);
        }, |_| false, tx);
        for k in 0..20 {
            s.submit(k, ReadClass::Tile, 0, k, file("x"));
        }
        collect(&rx, 20);
        assert!(peak.load(Ordering::SeqCst) <= 2);
    }

    /// Step 6 (D7, the owner's rule): **the width follows the speed setting and the core count** on EVERY kind of
    /// drive, with no fixed cap and no limit by the drive's kind (the owner, 27 November 2026: "so just remove the
    /// limit"); and a changed setting changes the width live.
    ///
    /// FALSIFIER: ignore the mode (every core in every mode: the Balanced and Power saver rows red), start reads
    /// past the width (`running < width` dropped: the live peak reds), or give a kind of drive fewer reader threads
    /// than cores (`threads` from a number per kind in `DriveScheduler::new`: that kind's row reds).
    #[test]
    fn the_width_follows_the_speed_setting_and_the_core_count() {
        for (cores, perf, balanced, saver) in [(1, 1, 1, 1), (4, 4, 3, 2), (8, 8, 7, 3), (16, 16, 15, 7), (32, 32, 31, 15), (96, 96, 95, 47)] {
            assert_eq!(cpu_width(MODE_PERFORMANCE, cores), perf, "{cores} cores, Performance");
            assert_eq!(cpu_width(MODE_BALANCED, cores), balanced, "{cores} cores, Balanced");
            assert_eq!(cpu_width(MODE_CUSTOM, cores), balanced, "{cores} cores, Custom");
            assert_eq!(cpu_width(MODE_POWER_SAVER, cores), saver, "{cores} cores, Power saver");
            for kind in [VolumeKind::InternalSsd, VolumeKind::SpinningDisk, VolumeKind::UsbDisk, VolumeKind::CardOrStick, VolumeKind::NetworkShare, VolumeKind::Unknown] {
                assert_eq!(DriveScheduler::new(kind, perf, cores).width(), perf, "{kind:?} at {cores} cores: the processor's width, no limit of the drive's");
            }
        }

        // Live: one at a time, then four.
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();
        let (l, p) = (live.clone(), peak.clone());
        let s = ReadScheduler::new(VolumeKind::InternalSsd, 1, 8, move |_: &u32| {
            let n = l.fetch_add(1, Ordering::SeqCst) + 1;
            p.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            l.fetch_sub(1, Ordering::SeqCst);
        }, |_| false, tx);
        for k in 0..6 {
            s.submit(k, ReadClass::Rest, 0, 0, file("x"));
        }
        collect(&rx, 6);
        assert_eq!(peak.swap(0, Ordering::SeqCst), 1);
        s.set_width(4);
        for k in 10..22 {
            s.submit(k, ReadClass::Rest, 0, 0, file("x"));
        }
        collect(&rx, 12);
        let seen = peak.load(Ordering::SeqCst);
        assert!(seen > 1 && seen <= 4, "{seen} at once");
    }

    /// Step 6 (D7, the cloud rule): **the gate is asked before every open, and an online-only photo is
    /// never opened** (its reader panics), whatever its class.
    ///
    /// FALSIFIER: ask the gate only for some classes, or only for the first file of a request (the
    /// pair whose RAW is online-only is opened: the reader panics, the outcome is `Panicked`).
    #[test]
    fn the_gate_is_asked_before_every_open_and_a_cloud_photo_is_never_opened() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let a = asked.clone();
        let s = ReadScheduler::new(VolumeKind::NetworkShare, 4, 8, |k: &u32| {
            assert!(!k.is_multiple_of(3), "an online-only photo was opened");
            *k
        }, move |p: &Path| {
            a.lock().unwrap().push(p.to_path_buf());
            p.to_string_lossy().contains("cloud")
        }, tx);
        let classes = [ReadClass::Clicked, ReadClass::Tile, ReadClass::Date, ReadClass::Rest];
        for k in 0..24u32 {
            let files = if k.is_multiple_of(3) { vec![PathBuf::from(format!("{k}.jpg")), PathBuf::from(format!("{k}.cloud.CR3"))] } else { vec![PathBuf::from(format!("{k}.jpg"))] };
            s.submit(k, classes[k as usize % 4], 0, k, files);
        }
        let mut done = collect(&rx, 24);
        done.sort_by_key(|d| d.key);
        for d in &done {
            let expected = if d.key.is_multiple_of(3) { Outcome::Unavailable } else { Outcome::Read(d.key) };
            assert_eq!(d.outcome, expected, "request {}", d.key);
        }
        assert_eq!(asked.lock().unwrap().len(), 24 + 8, "every file of every request was asked about");
    }

    /// Step 6 (D7): **raise, drop and cancel**, and a panic costs its request only.
    ///
    /// FALSIFIER: let `raise` keep the old class (the raised request waits), let `drop_request` leave the
    /// request queued (it is read), or send a cancelled generation's result (the row receives it).
    #[test]
    fn raise_drop_cancel_and_a_panic_costs_its_request_only() {
        let hold = Hold::default();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let started = Hold::default();
        let (h, o, st) = (hold.clone(), order.clone(), started.clone());
        let s = ReadScheduler::new(VolumeKind::InternalSsd, 1, 8, move |k: &u32| {
            if *k == 0 {
                st.open();
                h.wait();
            }
            assert!(*k != 99, "this read panics");
            o.lock().unwrap().push(*k);
            *k
        }, |_| false, tx);
        s.submit(0, ReadClass::Rest, 0, 0, file("held"));
        started.wait();
        for k in 1..=5 {
            s.submit(k, ReadClass::Rest, 0, 0, file("x"));
        }
        s.submit(99, ReadClass::Rest, 0, 0, file("x"));
        assert!(s.raise(&5, ReadClass::Clicked), "a queued request can be raised");
        assert!(s.drop_request(&3), "and dropped");
        assert!(!s.drop_request(&0), "a running read cannot be dropped");
        hold.open();
        let done = collect(&rx, 6);
        assert_eq!(*order.lock().unwrap(), [0, 5, 1, 2, 4], "the raised request next; the dropped one never");
        assert!(done.iter().any(|d| d.key == 99 && d.outcome == Outcome::Panicked), "the panic cost its request");
        assert!(done.iter().all(|d| d.key != 3));

        // Cancel: the queue goes, and the read that was running gives no result.
        let hold = Hold::default();
        let (tx, rx) = mpsc::channel();
        let started = Hold::default();
        let (h, st) = (hold.clone(), started.clone());
        let s = ReadScheduler::new(VolumeKind::InternalSsd, 1, 8, move |k: &u32| {
            if *k == 0 {
                st.open();
                h.wait();
            }
            *k
        }, |_| false, tx);
        s.submit(0, ReadClass::Rest, 0, 0, file("held"));
        started.wait();
        for k in 1..10 {
            s.submit(k, ReadClass::Tile, 0, 0, file("x"));
        }
        s.cancel();
        assert_eq!(s.queued(), 0);
        hold.open();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "nothing from before the cancel");
        s.submit(42, ReadClass::Clicked, 0, 0, file("after"));
        let after = collect(&rx, 1);
        assert_eq!((after[0].key, &after[0].outcome), (42, &Outcome::Read(42)), "the scheduler goes on");
    }

    /// Falsifiers: give each client its own DriveScheduler; cancel the entire drive; ignore the
    /// client's generation before delivery. Different result types really share the same queue.
    #[test]
    fn b3_two_clients_share_width_priority_and_cancel_independently() {
        let drive=DriveScheduler::new(VolumeKind::SpinningDisk,1,8);
        let hold=Hold::default(); let started=Hold::default();
        let order=Arc::new(Mutex::new(Vec::new()));
        let live=Arc::new(AtomicUsize::new(0)); let peak=Arc::new(AtomicUsize::new(0));
        let (tx,rx)=mpsc::channel();
        let (h,s,o,l,p)=(hold.clone(),started.clone(),order.clone(),live.clone(),peak.clone());
        let heads=ReadScheduler::on(drive.clone(),move |k:&u32| {
            let n=l.fetch_add(1,Ordering::SeqCst)+1; p.fetch_max(n,Ordering::SeqCst);
            if *k==0 {s.open();h.wait();}
            o.lock().unwrap().push(*k); l.fetch_sub(1,Ordering::SeqCst); *k
        }, |_|false,tx);
        let (tx2,rx2)=mpsc::channel();
        let (o,l,p)=(order.clone(),live,peak.clone());
        let tiles=ReadScheduler::on(drive,move |k:&u32| {
            let n=l.fetch_add(1,Ordering::SeqCst)+1;p.fetch_max(n,Ordering::SeqCst);
            o.lock().unwrap().push(*k);l.fetch_sub(1,Ordering::SeqCst); format!("tile{k}")
        },|_|false,tx2);
        heads.submit(0,ReadClass::Rest,0,0,vec![]); started.wait();
        heads.submit(1,ReadClass::Date,0,1,vec![]);
        tiles.submit(2,ReadClass::Tile,0,2,vec![]);
        heads.cancel(); // running 0 and queued 1 belong only to the cancelled client
        heads.submit(3,ReadClass::Date,0,3,vec![]);
        hold.open();
        let tile=rx2.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(tile.outcome,Outcome::Read("tile2".to_string()));
        let head=rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((head.key,head.generation),(3,1));
        assert!(rx.try_recv().is_err());
        assert_eq!(peak.load(Ordering::SeqCst),1);
        assert_eq!(*order.lock().unwrap(),[0,2,3]);
        drop(heads);
        tiles.submit(4,ReadClass::Tile,0,4,vec![]);
        assert_eq!(rx2.recv_timeout(Duration::from_secs(10)).unwrap().key,4);
    }

    /// Falsifier: omit wake.notify after the result send. The receiver must wake without polling.
    #[test]
    fn completed_read_wakes_its_receiver_after_delivery() {
        let (tx, rx) = mpsc::channel();
        let (signal, notified) = mpsc::channel();
        let wake = ReadWake::default();
        wake.bind(Arc::new(move || { let _ = signal.send(()); }));
        let mut reader = ReadScheduler::new(VolumeKind::InternalSsd, 1, 1, |key: &u32| *key, |_| false, tx);
        reader.wake_with(wake);
        reader.submit(7, ReadClass::Tile, 0, 0, vec![]);
        notified.recv_timeout(Duration::from_secs(3)).expect("completion must wake its receiver");
        assert_eq!(rx.try_recv().unwrap().outcome, Outcome::Read(7));
    }

}

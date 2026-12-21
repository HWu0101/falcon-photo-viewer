//! One account for overlapping decode scratch. Jobs stay in their owner's queue until
//! both the width and the bytes fit. The first oversized decode still tries its own
//! fallible allocations. It cannot borrow the last worker or the light share.
mod bands;
use bands::Binding;
use falcon_decode::{
    admission::{Cost, Input, Target},
    head::HeadFacts,
    Shot, SrcKind,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Arc, LazyLock, Mutex, Weak,
};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Pool {
    Fast,
    Visible,
    Ordinary,
    Drive(usize),
    Detail,
    Zoom,
    Stopped,
    #[cfg(target_os = "macos")]
    Elastic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Priority {
    Current,
    Compare,
    Visible,
    Ahead,
}
impl Priority {
    pub(crate) fn tile(visible: bool) -> Self {
        if visible {
            Self::Visible
        } else {
            Self::Ahead
        }
    }
    pub(crate) fn frame(current: bool, explicit: bool) -> Self {
        if current {
            Self::Current
        } else if explicit {
            Self::Compare
        } else {
            Self::Ahead
        }
    }
}

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;
type Stamp = (u64, SystemTime);
type Heads = HashMap<PathBuf, (Stamp, Arc<HeadFacts>)>;
static HEADS: LazyLock<Mutex<Heads>> = LazyLock::new(Default::default);

/// Only after the owning worker's cloud check. Keep facts, never open descriptors or
/// prefixes, in the version cache. A pending job itself can own one bounded prefix.
pub(crate) struct Plan {
    pub cost: Cost,
    pub source_long: Option<u32>,
    priced_long: u32,
    input: Option<Input>,
    path: PathBuf,
    stamp: Option<Stamp>,
    tiff: Option<(Arc<HeadFacts>, Target)>,
}
impl Plan {
    pub fn local(shot: &Shot, target: Target) -> Self {
        Self::with_input(shot, target, None)
    }
    pub fn with_input(shot: &Shot, target: Target, input: Option<Input>) -> Self {
        let Some(path) = crate::roll_thumbs::picture_path(shot) else { return Self::unknown() };
        let mut plan = Self { path: path.to_owned(), priced_long: target.long, ..Self::unknown() };
        if !shot.has_jpg {
            // Library facts may describe a smaller picture or a sensor directory.
            // Only the photo reader knows the camera JPEG this job will use.
            if let Ok(Some(input)) = Input::open(shot) {
                plan.cost = target.cost(&input.head.facts, input.len_bytes());
                plan.stamp = Some(input.stamp());
                plan.input = Some(input);
            }
            return plan;
        }
        let kind = shot.sniffed.unwrap_or(shot.kind);
        #[cfg(windows)]
        if kind == SrcKind::Heic {
            if falcon_decode::file_is_cloud_placeholder(path) {
                return plan;
            }
            if let Some(cost) = crate::hwheic::heic_cost(path, target) {
                plan.cost = cost;
                return plan;
            }
        }
        if !matches!(kind, SrcKind::Tiff | SrcKind::Jpeg) {
            let bytes = (kind == SrcKind::Png && target.thumb.is_some())
                .then(|| falcon_decode::png_thumbnail_buffer_bytes(path))
                .flatten();
            let dims = falcon_decode::source_dimensions(shot);
            plan.source_long = dims.map(|(w,h)| w.max(h));
            plan.cost = dims.map_or(Cost::UNKNOWN, |d| Cost::raster(d, bytes));
            return plan;
        }
        let Ok(meta) = std::fs::metadata(path) else { return plan };
        if falcon_decode::metadata_is_cloud_placeholder(&meta) {
            return plan;
        }
        let Ok(time) = meta.modified() else { return plan };
        let stamp = (meta.len(), time);
        plan.stamp = Some(stamp);
        let facts = HEADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .filter(|(s, _)| *s == stamp)
            .map(|(_, f)| f.clone());
        if let Some(facts) = facts {
            plan.price(target, &facts, stamp.0);
            plan.input = input;
        } else if let Some(input) = input.or_else(|| Input::open(shot).ok().flatten()) {
            plan.price(target, &input.head.facts, input.len_bytes());
            remember(path, stamp, input.head.facts.clone());
            plan.input = Some(input);
        }
        plan
    }
    /// The drive has already read the local header. No file access from
    /// the queue, including when a photo worker already has this pass.
    pub fn library(path: &std::path::Path, stamp: Option<Stamp>, target: Target, header: &HeadFacts) -> Self {
        let mut plan = Self { path: path.to_owned(), stamp, priced_long: target.long, ..Self::unknown() };
        plan.price(target, header, stamp.map_or(0, |s| s.0));
        plan
    }
    fn price(&mut self, target: Target, facts: &HeadFacts, bytes: u64) {
        self.cost = target.cost(facts, bytes);
        self.source_long = facts.preview.main_dims.map(|(w,h)| w.max(h));
        if facts.kind_by_bytes == Some(SrcKind::Tiff) && target.long != 0
            && facts.preview.main_dims.is_none_or(|(w,h)| target.long < w.max(h))
            && !target.has_preview(facts)
        {
            self.tiff = Some((Arc::new(facts.clone()), target));
        }
    }
    pub fn unknown() -> Self {
        Self { cost: Cost::UNKNOWN, source_long: None, priced_long: 0, path: PathBuf::new(), input: None, stamp: None, tiff: None }
    }
    pub fn matches(&self, shot: &Shot, long: u32) -> bool {
        // JPEG working planes also change when a resize crosses a sampling boundary.
        if self.priced_long != long { return false; }
        crate::roll_thumbs::picture_path(shot).is_some_and(|p| p == self.path) && self.current()
    }
    pub fn current(&self) -> bool {
        self.stamp.is_none_or(|s| {
            std::fs::metadata(&self.path).is_ok_and(|m| m.len() == s.0 && m.modified().ok() == Some(s.1))
        })
    }
}

/// Keep the short facts already available at a Library or photo-view miss.
pub(crate) fn remember(path: &std::path::Path, stamp: Stamp, facts: HeadFacts) {
    let mut heads = HEADS.lock().unwrap_or_else(|e| e.into_inner());
    if heads.len() >= crate::THUMB_CACHE_MAX {
        heads.clear();
    }
    heads.insert(path.to_owned(), (stamp, Arc::new(facts)));
}

#[cfg(test)]
pub(crate) fn probed() -> usize {
    HEADS.lock().unwrap().len()
}
#[cfg(test)]
pub(crate) static CEILING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn room(account:&falcon_decode::admission::Account) -> u64 {
    #[cfg(test)]
    {
        let cap = CEILING.load(Ordering::Relaxed);
        if cap > 0 {
            return cap;
        }
    }
    account.working_room().max(1)
}

const OUTLIER: u64 = 8;
#[repr(u8)]
enum Class {
    Ordinary,
    Oversized,
    WorkOutlier,
}
struct Node {
    pool: Pool,
    cost: Cost,
    priority: AtomicU8,
    class: AtomicU8,
    stop: Arc<AtomicBool>,
    running: AtomicBool,
    yielded: AtomicBool,
    wake: Option<Wake>,
    follow: Mutex<Option<crate::photo_flight::Ticket>>,
    thumbnail: std::sync::OnceLock<PathBuf>,
    band: std::sync::OnceLock<Binding>,
}
impl Node {
    fn group(&self) -> Option<&Binding> {
        self.band.get().filter(|b| b.live())
    }
    fn rank(&self) -> u8 {
        self.group().map_or_else(|| self.priority.load(Ordering::Relaxed), Binding::rank)
    }
    fn cost(&self) -> Cost {
        self.group().map_or(self.cost, Binding::cost)
    }
    fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }
    fn heavy(&self) -> bool {
        self.group().filter(|b| b.active()).map_or_else(|| self.class.load(Ordering::Relaxed) != Class::Ordinary as u8, Binding::heavy)
    }
}
#[derive(Default)]
struct Book {
    jobs: Vec<Weak<Node>>,
    // A wake broadcasts on the owner's existing wait, once per blocked queue.
    waiters: HashMap<Pool, Wake>,
}
#[derive(Default)]
pub(crate) struct Account {
    queues: Mutex<Book>,
    memory: Arc<falcon_decode::admission::Account>,
}
impl Account {
    fn lock(&self) -> std::sync::MutexGuard<'_, Book> {
        self.queues.lock().unwrap_or_else(|e| e.into_inner())
    }
}
static BOOK: LazyLock<Arc<Account>> = LazyLock::new(|| Arc::new(Account {
    queues: Mutex::default(),
    memory: falcon_decode::admission::account(),
}));

/// A waiting ticket owns no bytes. The queue keeps it through promotions. The worker
/// takes it on success. All exits, including panic and cancellation, drop the same grant.
pub(crate) struct Request(Arc<Node>, Arc<Account>);
impl Request {
    #[cfg(test)]
    pub(crate) fn rank_for_test(&self) -> u8 { self.0.rank() }

    pub fn new(pool: Pool, cost: Cost, priority: Priority, stop: Arc<AtomicBool>, wake: Option<Wake>) -> Self {
        Self::in_account(&BOOK, pool, cost, priority, stop, wake)
    }
    fn in_account(
        account: &Arc<Account>,
        pool: Pool,
        cost: Cost,
        priority: Priority,
        stop: Arc<AtomicBool>,
        wake: Option<Wake>,
    ) -> Self {
        let node = Arc::new(Node {
            pool,
            cost,
            priority: AtomicU8::new(priority as u8),
            stop,
            follow: Mutex::default(),
            thumbnail: Default::default(),
            band: Default::default(),
            class: AtomicU8::new(Class::Ordinary as u8),
            running: AtomicBool::new(false),
            yielded: AtomicBool::new(false),
            wake,
        });
        let mut b = account.lock();
        b.jobs.retain(|w| w.strong_count() != 0);
        b.jobs.push(Arc::downgrade(&node));
        Self(node, account.clone())
    }
    fn for_pool(self, pool: Pool, wake: Wake) -> Self {
        if self.0.pool == pool || self.has_output() {
            return self;
        }
        let next = Self::new(pool, self.0.cost, Priority::Ahead, self.stop(), Some(wake));
        next.0.class.store(self.0.class.load(Ordering::Relaxed), Ordering::Relaxed);
        next
    }
    /// Serialize only competing source misses. Never try to join another worker
    /// while holding working room. The ordinary source cache checks the stamp.
    pub fn thumbnail(&self, path: &std::path::Path) {
        self.0.thumbnail.get_or_init(|| path.to_owned());
    }
    pub fn set_priority(&self, priority: Priority) {
        self.0.priority.store(priority as u8, Ordering::Relaxed);
    }
    pub fn heavy(&self) -> bool {
        self.0.heavy()
    }
    pub fn has_output(&self) -> bool {
        self.0.band.get().is_some_and(Binding::ready)
    }
    pub fn try_start(&self, width: usize) -> bool {
        self.check(width, true)
    }
    pub fn ready(&self, width: usize) -> bool {
        self.check(width, false)
    }
    fn check(&self, width: usize, take: bool) -> bool {
        let limit = room(&self.1.memory);
        let width = width.max(1);
        let share = limit / width.max(2) as u64;
        let mut b = self.1.lock();
        let me = &self.0;
        if self.has_output() {
            return true;
        }
        if me.group().is_some_and(Binding::active) {
            if let Some(wake) = &me.wake {
                b.waiters.entry(me.pool).or_insert_with(|| wake.clone());
            }
            return false;
        }
        let cost = me.cost();
        let mut peers = Vec::new();
        let mut small = 0u64;
        let mut large = 0u64;
        let mut busy = 0;
        let mut source_busy = false;
        let mut foreground = false;
        let mut older = false;
        let mut before = true;
        let mut unserved = false;
        for job in b.jobs.iter().filter_map(Weak::upgrade) {
            if Arc::ptr_eq(&job, me) {
                before = false;
                continue;
            }
            if job.band.get().is_some_and(Binding::ready) || job.group().is_some_and(|g|
                (!job.running() && g.active()) || me.group().is_some_and(|other| g.same(other))) {
                continue;
            }
            let peer = job.cost();
            if job.pool == me.pool && !job.heavy() && peer != Cost::UNKNOWN {
                peers.push(peer.work);
            }
            foreground |= job.rank() < Priority::Ahead as u8;
            if job.running() {
                source_busy |= me.thumbnail.get().is_some_and(|p| job.thumbnail.get() == Some(p));
                if job.heavy() {
                    large = large.saturating_add(peer.peak);
                    busy += usize::from(job.pool == me.pool);
                } else {
                    small = small.saturating_add(peer.peak);
                }
            } else if job.heavy() && !job.stop.load(Ordering::Relaxed) {
                unserved |= job.rank() < Priority::Ahead as u8;
                // A drive supplies its own ordered cursor, including seek order.
                older |= job.rank() < me.rank()
                    || (before
                        && job.rank() == me.rank()
                        && job.pool == me.pool
                        && !matches!(me.pool, Pool::Drive(_)));
            }
        }
        // Lower median excludes the candidate. Ordinary requests are never priced
        // against a historical format average from some other directory.
        let work = if peers.is_empty() {
            false
        } else {
            let mid = (peers.len() - 1) / 2;
            cost.work > peers.select_nth_unstable(mid).1.saturating_mul(OUTLIER)
        };
        // Remember a work outlier after its cheaper peers leave. Recheck memory
        // every time: the job only needs to fit beside the reserved visible share.
        let class = if work || me.class.load(Ordering::Relaxed) == Class::WorkOutlier as u8 {
            Class::WorkOutlier
        } else if cost.peak > limit - share {
            Class::Oversized
        } else {
            Class::Ordinary
        };
        let heavy = !matches!(class, Class::Ordinary);
        me.class.store(class as u8, Ordering::Relaxed);
        let fits = !source_busy
            && if heavy {
                let seats = width.saturating_sub(1).max(1);
                let available = limit.saturating_sub(share.max(small));
                !older
                    && busy < seats
                    && !(foreground && me.rank() == Priority::Ahead as u8)
                    && (large == 0 && small <= share
                        || large.checked_add(cost.peak).is_some_and(|n| n <= available))
            } else {
                let available = if unserved { share } else { limit.saturating_sub(large).max(share) };
                small.checked_add(cost.peak).is_some_and(|n| n <= available)
            };
        if fits && take {
            if let Some(g) = me.group() { g.start(heavy, limit - share); }
            me.running.store(true, Ordering::Relaxed);
        }
        if !fits {
            if let Some(wake) = &me.wake {
                b.waiters.entry(me.pool).or_insert_with(|| wake.clone());
            }
        }
        fits
    }
    pub fn stop(&self) -> Arc<AtomicBool> {
        self.0.stop.clone()
    }
    pub fn follow(&self, ticket: &crate::photo_flight::Ticket, priority: Priority) {
        if self.heavy() || self.0.group().is_some() {
            self.follow_visible(ticket, priority);
        }
    }
    pub fn follow_visible(&self, ticket: &crate::photo_flight::Ticket, priority: Priority) {
        if priority != Priority::Ahead {
            *self.0.follow.lock().unwrap_or_else(|e| e.into_inner()) = Some(ticket.clone());
        }
    }
    pub fn handle(&self) -> Handle {
        Handle(Arc::downgrade(&self.0))
    }
}
pub(crate) struct Handle(Weak<Node>);
impl Handle {
    pub fn yield_running(&self) {
        if let Some(n) = self.0.upgrade().filter(|n| n.running() && n.heavy()) {
            n.yielded.store(true, Ordering::Release);
            n.stop.store(true, Ordering::Release);
        }
    }
    pub fn yielded(&self) -> bool {
        self.0.upgrade().is_some_and(|n| n.yielded.load(Ordering::Acquire))
    }
    pub fn cancel_heavy(&self) -> bool {
        let Some(n) = self.0.upgrade().filter(|n| n.heavy() || n.group().is_some()) else { return false };
        n.stop.store(true, Ordering::Release);
        true
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        if let Some(g) = self.0.group().filter(|g| g.active()) {
            if self.0.running() {
                // Fallback, supersession or panic before the normal handoff.
                g.finish();
            } else {
                self.0.stop.store(true, Ordering::Release);
            }
        }
        let wake = {
            let mut b = self.1.lock();
            b.jobs.retain(|w| w.strong_count() != 0 && w.as_ptr() != Arc::as_ptr(&self.0));
            if !self.0.running() {
                return;
            }
            std::mem::take(&mut b.waiters)
        };
        for f in wake.into_values() {
            f();
        }
    }
}

pub(crate) struct Pending {
    pub request: Request,
    pub plan: Plan,
}
impl Pending {
    pub fn local(
        shot: &Shot,
        target: Target,
        pool: Pool,
        priority: Priority,
        stop: Arc<AtomicBool>,
        wake: Option<Wake>,
    ) -> Self {
        let plan = Plan::local(shot, target);
        let request = Request::new(pool, plan.cost, priority, stop, wake);
        Self::priced(request, plan)
    }
    pub fn for_pool(self, pool: Pool, wake: Wake) -> Self {
        let request = self.request.for_pool(pool, wake);
        if request.0.band.get().is_none() { request.register(&self.plan); }
        Self { request, plan: self.plan }
    }
    pub fn priced(request: Request, plan: Plan) -> Self {
        request.register(&plan);
        Self { request, plan }
    }
    pub fn run<T>(&mut self, f: impl FnOnce() -> T) -> T {
        let batch = self.request.tiff_job();
        falcon_decode::admission::run_with_tiff(&self.plan.path, self.plan.input.take(), self.request.stop(), batch, f)
    }
}

pub(crate) struct Tile {
    pub stop: Arc<AtomicBool>,
    pub visible: AtomicBool,
    pub retired: AtomicBool,
    pub running_heavy: AtomicBool,
    pub dispatched: AtomicBool,
    pub yielded: AtomicBool,
    pub pending: Mutex<Option<Pending>>,
    pub width: std::sync::atomic::AtomicUsize,
}
impl Tile {
    pub fn new(visible: bool) -> Arc<Self> {
        Arc::new(Self {
            stop: Arc::default(),
            visible: AtomicBool::new(visible),
            dispatched: AtomicBool::new(true),
            retired: AtomicBool::new(false),
            running_heavy: AtomicBool::new(false),
            yielded: AtomicBool::new(false),
            pending: Mutex::new(None),
            width: std::sync::atomic::AtomicUsize::new(1),
        })
    }
    pub fn ready(&self) -> bool {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|p| {
            p.request.set_priority(Priority::tile(self.visible.load(Ordering::Acquire)));
            p.request.ready(self.width.load(Ordering::Relaxed))
        })
    }
}

pub(crate) struct Attempt {
    pub tile: Arc<Tile>,
    pub wake: Wake,
    pub pool: Pool,
    pub width: usize,
    pub defer: Box<dyn FnOnce(Arc<Tile>) + Send>,
}

/// Called on a selection change. Use the worker receipt so a still-wanted picture
/// that moved in a new list keeps its grant and decode.
pub(crate) fn selection(explicit: crate::support::ExplicitSet) {
    let active: Vec<_> =
        BOOK.lock().jobs.iter().filter_map(Weak::upgrade)
            .filter(|n| n.running() || n.group().is_some_and(Binding::active)).collect();
    for n in active {
        let receipt = n.follow.lock().unwrap_or_else(|e| e.into_inner());
        if receipt.as_ref().is_some_and(|t| t.current().is_none_or(|(_, idx)| !explicit.holds(idx))) {
            n.stop.store(true, Ordering::Release);
        }
    }
}

/// Schedule the native RGB destination. The actual codec admits its own peak,
/// including any conversion buffers, once the header is known. Its caller
/// already has the dimensions used for zoom geometry. A missing memo is not free.
pub(crate) fn native(
    _sources: &crate::zoom_source::Sources,
    pool: Pool,
    rgb: u64,
    priority: Priority,
) -> Option<Request> {
    let cost = if rgb <= 3 {
        Cost::UNKNOWN
    } else {
        Cost { peak: rgb, work: rgb.saturating_add(rgb / 3) }
    };
    let account = &*BOOK;
    // An allocator-failure row supplies its own room. Its private viewer must not
    // wait for a flight that only another test's injected allocator can release.
    #[cfg(test)]
    let account = if _sources.probe.room().is_some() { &_sources.test_account } else { account };
    let request = Request::in_account(account, pool, cost, priority, Arc::default(), None);
    request.try_start(crate::thumb_width::live()).then_some(request)
}

/// The sharp worker is a singleton. Its normal demand list owns one deferred
/// request and clears it as soon as a different photo or rendition wins.
type SharpKey = (u64, usize, u32, u64);
#[derive(Default)]
pub(crate) struct SharpSlot(Mutex<Option<(SharpKey, Pending)>>);
impl std::fmt::Debug for SharpSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharpSlot").finish_non_exhaustive()
    }
}
impl SharpSlot {
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    pub fn ready(&self, key: SharpKey, priority: Priority) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, job)) = slot.as_ref().filter(|(k, _)| *k == key) {
            job.request.set_priority(priority);
            return job.request.ready(crate::thumb_width::live());
        }
        slot.take();
        true
    }
    pub fn take(&self, key: SharpKey) -> Option<Pending> {
        let saved = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        saved.filter(|(k, job)| *k == key && job.plan.current()).map(|(_, job)| job)
    }
    pub fn park(&self, key: SharpKey, job: Pending) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, job));
    }
}

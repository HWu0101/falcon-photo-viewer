//! The Library's roll: its picture and its thumbnails (PLAN-B3 D6, D11, D12; step 6, first part continued).
//!
//! The engine is `falcon_gpu::roll` (the pass), `falcon_gpu::roll_pages` (the pages and their slots),
//! `falcon_gpu::stage` (the batched cell copies) and `roll_thumbs` (the requests). This module is the caller's glue.
//! The drawing callback reserves the page window before sending it to the roll worker.
//! A visible tile that returns from the session store uploads its exact pixels before the
//! draw. First visits use the drive scheduler and the upload thread. The roll worker
//! compresses their pixels, passes frames to the uploader and delivers dates and marks.
//!
//! The worker receives an immutable map of reservations. Both the worker and the
//! drawing callback check the live slot serial before using an upload. Page and store
//! locks protect bookkeeping. File access, compression, expansion and GPU transfers
//! take place outside those locks.
//!
//! Landed cells identify the pixels the next draw can sample. A soft copy cannot
//! overwrite a sharp cell belonging to the same reservation.
//!
//! The current photo's 2 px outline uses the display's accent. Its opacity follows GridThumb's
//! Theme.anim `ease`, instantly under the pointer; only changing visible cells are patched.
//! Each marked tile samples one shared Slint badge page.
#[path = "roll_badges.rs"]
mod badges;
#[path = "roll_outline.rs"]
mod outline;
#[path = "roll_frames.rs"]
pub(crate) mod frames;
#[path = "roll_new_glow.rs"]
pub(crate) mod new_glow;
#[path = "roll_picture_diagnostics.rs"]
pub(crate) mod diagnostics;
use crate::{
    head_service::PhotoKey,
    read_scheduler::SessionDrive,
    roll_layout::RollLayout,
    roll_model::{Cut, ReviewPage, RollSnapshot, TileDateState},
    roll_thumbs::{kept, tier_for, Demand, Slots, State, ThumbService, Updates, ViewRequest},
    roll_view::TOP_PAD,
    ui::MainWindow,
};
use falcon_color::Gamut;
use slint::wgpu_29::wgpu;
use falcon_decode::roll_thumb::Frame;
use falcon_gpu::{
    roll::{year_card_parts, cover_uv, MONTH_CARD, YEAR_CARD, Instance, PageBinding, RollRenderer, Style, Tier},
    roll_pages::{PageSpec, PageStore, PhotoKey as SlotKey, Reservation},
    stage::{CellBatch, CellCopy, Stager},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    ops::Range,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// One piece of work for the upload thread, with that thread's device and `Stager`.
pub(crate) type UploadWork = Box<dyn FnOnce(&wgpu::Device, &mut Stager) + Send>;
/// The door to the upload thread. It never waits: when the thread's queue is full the work comes back.
pub(crate) type UploadDoor = Arc<dyn Fn(UploadWork) -> Result<(), UploadWork> + Send + Sync>;
/// Real thumbnail service, with injectable read/decode doors for caller tests.
pub(crate) type MakeService = Arc<dyn Fn(&SessionDrive, Gamut, u64) -> ThumbService + Send + Sync>;

/// Each lock covers just this slot operation. Service work and all GPU calls run outside it.
struct SharedSlots<'a>(&'a Ask);
/// A worker with no tile asked for ([`Picture::unshown`]): no slot is current and none can be taken.
struct NoTiles;
impl Slots for NoTiles {
    fn set_view(&mut self, _: &[(SlotKey, u64)]) {}
    #[cfg(test)]
    fn capacity(&self) -> usize { 0 }
    fn is_current(&self, _: Reservation) -> bool { false }
    fn reserve(&mut self, _: SlotKey, _: u64) -> Option<Reservation> { None }
}

/// One bounded step of the worker's date pass over `order` (256 records), and the date work said when it changed.
/// False: the interface end has gone (the worker ends).
#[expect(clippy::too_many_arguments, reason = "the worker loop's own locals, lent for one step")]
fn date_pass(service: &mut ThumbService, order: &RollSnapshot, signal: &WorkerWake, drive: &SessionDrive,
    date_work: &mut Option<crate::roll_thumbs::DateWork>, pending: &mut PendingFacts, facts: &FactSenders, wake: &dyn Fn()) -> bool {
    // Continue a bounded metadata scan without waiting for an I/O wake when no read was needed.
    let more = service.queue_dates(order, 256);
    // Cloud and fileless heads can answer inline without a drive completion to wake the drain.
    if more || service.has_inline_dates() { signal.notify(); }
    else { service.publish_date_end(drive.capture(), order); }
    let work = service.date_work();
    if *date_work != Some(work) {
        *date_work = Some(work);
        pending.date_work = Some(work);
        return pending.publish(facts, wake);
    }
    true
}
impl Slots for SharedSlots<'_> {
    fn set_view(&mut self, _: &[(SlotKey, u64)]) {}
    #[cfg(test)]
    fn capacity(&self) -> usize { self.0.demand.len() }
    fn is_current(&self, reservation: Reservation) -> bool { self.0.pages.iter().flatten().any(|p| lock(p).slots.is_current(reservation)) }
    fn reserve(&mut self, key: SlotKey, _: u64) -> Option<Reservation> { self.0.reservations.get(&key).copied() }
    fn restored(&self, r: Reservation) -> bool { self.0.restored.contains(&r.key) }
}

/// What the app gives the roll's picture (the rows give their own: readers that count, an upload thread they hold).
pub(crate) struct Gear {
    pub(crate) upload: UploadDoor,
    pub(crate) service: MakeService,
    /// The display's gamut now and the key that changes with it (a custom profile's content included).
    pub(crate) colour: Box<dyn Fn() -> (Gamut, u64)>,
    /// Asks the window for a frame, from any thread (a prepared batch, dates or marks arrived).
    pub(crate) wake: Arc<dyn Fn() + Send + Sync>,
    #[cfg(test)]
    pub(crate) stops: Option<Arc<Mutex<Vec<Stop>>>>,
}
impl Gear {
    /// The app's: its upload thread, ONE scheduler for the tree's drive (D11: the head reads, the tile reads and the
    /// marks' peeks all join it through the service), the real readers behind the real cloud gate.
    pub(crate) fn app(app: &MainWindow, upload: mpsc::SyncSender<crate::support::UploadJob>, output: Arc<std::sync::atomic::AtomicU32>,
        sources: crate::shared_thumb::Sources, auto: Arc<AtomicBool>) -> Self {
        use crate::support::{self, UploadJob};
        use slint::ComponentHandle;
        let weak = app.as_weak();
        Self {
            #[cfg(test)] stops: None,
            upload: Arc::new(move |work| {
                upload.try_send(UploadJob::Library(work)).map_err(|e| match e {
                    mpsc::TrySendError::Full(UploadJob::Library(w)) | mpsc::TrySendError::Disconnected(UploadJob::Library(w)) => w,
                    _ => unreachable!("the job handed back is the job sent"),
                })
            }),
            service: Arc::new(move |drive, output, colour_key| {
                let mut service = ThumbService::new(drive.scheduler(), output, colour_key);
                service.sources = Some(sources.clone());
                service
            }),
            colour: Box::new(move || {
                let index = output.load(std::sync::atomic::Ordering::Relaxed) as i32;
                // CM uses the low four bits for the named gamut and bits 8+ for ICC generations.
                // Capture orientation in the same presentation revision as colour.
                let orientation = if auto.load(std::sync::atomic::Ordering::Relaxed) { 0 } else { crate::roll_thumbs::AUTO_OFF };
                (Gamut::from_i32(index), support::cm_bake_key(index) | orientation)
            }),
            wake: Arc::new(move || {
                let _ = weak.upgrade_in_event_loop(|a| {
                    let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(a.window(), i_slint_renderer_femtovg::frame_trace::Cause::Roll);
                    if a.get_library_mounted() { a.window().request_redraw(); }
                });
            }),
        }
    }
}

/// The most pixel bytes one batch carries to `prepare_cells` (one staging buffer). Sixteen Large cells or more; far
/// under any device's largest buffer, so the engine's "split before the device's maximum buffer size" always holds.
const BATCH_BYTES: usize = 16 << 20;
/// Only temporary upload/staging backpressure uses a retry timer. Reads wake the worker directly.
const RETRY_MIN: Duration = Duration::from_millis(2);
const RETRY_MAX: Duration = Duration::from_millis(32);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A decoded frame on its way to its cell.
struct Cell {
    retained: u64,
    key: PhotoKey,
    reservation: Reservation,
    state: State,
    terminal: bool,
    base_before_upgrade: bool,
    frame: Frame,
    tier: Tier,
}

#[derive(Default)]
struct PendingCells {
    shown: HashMap<PhotoKey, Reservation>,
    visible: VecDeque<Cell>,
    nearby: VecDeque<Cell>,
}
impl PendingCells {
    // Move pending cells once when the view changes. A retry or a new frame then
    // takes one lookup, and all frames for one destination stay in arrival order.
    fn view(&mut self, demand: &[Demand], reservations: &HashMap<SlotKey, Reservation>) {
        self.shown.clear();
        self.shown.extend(demand.iter().filter(|d| d.visible)
            .filter_map(|d| Some((d.key, *reservations.get(&d.slot())?))));
        let nearby = self.nearby.len();
        for _ in 0..self.visible.len() {
            let c = self.visible.pop_front().unwrap();
            self.arrived(c);
        }
        for _ in 0..nearby {
            let c = self.nearby.pop_front().unwrap();
            self.arrived(c);
        }
    }
    fn lane(&mut self, c: &Cell) -> &mut VecDeque<Cell> {
        if self.shown.get(&c.key) == Some(&c.reservation) { &mut self.visible } else { &mut self.nearby }
    }
    fn arrived(&mut self, c: Cell) { self.lane(&c).push_back(c); }
    fn again(&mut self, cells: Vec<Cell>) {
        for c in cells.into_iter().rev() { self.lane(&c).push_front(c); }
    }
    fn has_visible(&self) -> bool { !self.visible.is_empty() }
    fn next(&mut self) -> &mut VecDeque<Cell> {
        if self.has_visible() { &mut self.visible } else { &mut self.nearby }
    }
    fn batch(&mut self, tier: Tier, slots: &impl Slots) -> Vec<Cell> {
        let waiting = self.next();
        let (mut batch, mut bytes) = (Vec::new(), 0);
        let mut previews = HashSet::new();
        let mut refinements = VecDeque::new();
        while waiting.front().is_some_and(|c| c.tier == tier) {
            let c = waiting.pop_front().unwrap();
            // An upgrade waits one draw behind its own base. Other photos can
            // still share this upload, even when the worker delivered adjacent pairs.
            if previews.contains(&c.key) {
                refinements.push_back(c);
                continue;
            }
            let side = tier.side();
            let whole = c.frame.w > 0 && c.frame.h > 0 && c.frame.w <= side && c.frame.h <= side
                && c.frame.rgba.len() as u64 == u64::from(c.frame.w) * u64::from(c.frame.h) * 4;
            if !whole || !slots.is_current(c.reservation) { continue; }
            if c.base_before_upgrade { previews.insert(c.key); }
            bytes += c.frame.rgba.len();
            batch.push(c);
            if bytes >= BATCH_BYTES { break; }
        }
        while let Some(c) = refinements.pop_back() { waiting.push_front(c); }
        batch
    }
}

#[test]
fn library_visible_first_upload_rechecks_a_blocked_batch_and_its_upgrades() {
    let mut slots = falcon_gpu::roll_pages::SlotAllocator::new(3);
    let mut demand: Vec<_> = (0..3).map(|rank| Demand {
        rank, key: PhotoKey { folder: 0, row: rank as u32 }, visible: rank == 0,
        size: [400, 300], tier: Tier::Large,
    }).collect();
    let reservations: HashMap<_, _> = demand.iter().map(|d|
        (d.slot(), slots.reserve(d.slot(), d.rank as u64).unwrap())).collect();
    let cell = |row, state| Cell {
        key: PhotoKey { folder: 0, row }, reservation: reservations[&SlotKey { folder: 0, row }],
        retained: 0, state, terminal: false, base_before_upgrade: state == State::Soft,
        frame: Frame { w: 1, h: 1, rgba: vec![0; 4], gamut: Gamut::Srgb }, tier: Tier::Large,
    };
    let mut q = PendingCells::default();
    q.view(&demand, &reservations);
    q.arrived(cell(0, State::Soft));
    let (back, events) = mpsc::channel();
    let blocked = prepare(q.batch(Tier::Large, &slots), std::sync::Weak::new(),
        1, Arc::default(), back, Arc::new(|| {}));
    q.arrived(cell(0, State::Sharp));
    q.arrived(cell(1, State::Soft));
    demand[0].visible = false;
    demand[1].visible = true;
    q.view(&demand, &reservations);
    drop(blocked); // UploadDoor returned this closure unrun.
    let Event::Back(Back::Again(1, cells)) = events.try_recv().unwrap() else { panic!("lost the blocked batch") };
    q.again(cells);
    assert!(matches!(events.try_recv(), Ok(Event::Back(Back::Done(1)))));
    q.arrived(cell(1, State::Sharp));
    assert!(q.has_visible());
    for row in [1, 0] {
        for state in [State::Soft, State::Sharp] {
            let batch = q.batch(Tier::Large, &slots);
            assert_eq!(batch.len(), 1);
            let c = &batch[0];
            assert_eq!((c.key.row, c.state), (row, state));
        }
        assert!(!q.has_visible(), "offscreen uploads cannot release the first-tile wait");
    }
}
/// What the drawing callback knows of a cell whose copy it recorded.
#[derive(Clone, Copy)]
struct Landed {
    retained: u64,
    reservation: Reservation,
    state: State,
    size: [u32; 2],
    tier: Tier,
    terminal: bool,
    base_before_upgrade: bool,
}
/// Both kinds of preview use the same size rule when avoiding duplicate uploads.
/// Keep the original state on the cell for every readiness check.
fn upload_quality(state: State) -> State {
    if state == State::Rough { State::Soft } else { state }
}

impl Landed {
    fn draw_state(self, destination: [u32; 2], fill: bool, desired: Tier) -> u32 {
        match self.state_for(destination, fill, desired) {
            State::Empty => 0,
            State::Soft if self.base_before_upgrade => 3,
            State::Rough | State::Soft => 1,
            State::Sharp => 2,
        }
    }
    fn state_for(self, destination: [u32; 2], fill: bool, desired: Tier) -> State {
        if self.state == State::Rough || desired == Tier::Medium { return self.state; }
        if !self.terminal && self.size[0].max(self.size[1]) <= crate::THUMB_DIM
            && (self.tier == Tier::Medium || self.base_before_upgrade || self.state != State::Sharp) {
            return State::Soft;
        }
        if self.state != State::Empty && (self.terminal || kept::covers(self.size, destination, fill)) {
            State::Sharp
        } else { State::Soft }
    }
}
/// A batch the upload thread filled, with what each of its cells is (in the batch's own order).
struct Prepared {
    batch: CellBatch,
    cells: Vec<(PhotoKey, Landed)>,
}
/// Where prepared batches wait for the drawing callback. `closed`: the session ended, and a batch that arrives after
/// is given back on the upload thread, where it stands.
#[derive(Default)]
struct Inbox {
    epoch: u64,
    changes: Vec<(PhotoKey, kept::Change)>,
    closed: bool,
    ready: Vec<Prepared>,
    /// Tiles whose request ended without a picture and none will come (an online-only file, a failed read): their
    /// empty tile is their last look (`Picture::pictureless`).
    pictureless: Vec<PhotoKey>,
    /// Of those, the tiles whose file is only in the cloud (the Library does not read it): the cache bar leaves them out
    /// (`Picture::cloud_only`).
    cloud_only: Vec<PhotoKey>,
    /// The worker publishes these counts for the return line, without making the tick wait for it.
    thumbnail_counts: (usize, usize),
}
struct Ask {
    epoch: u64,
    verify_files: bool,
    reservations: HashMap<SlotKey, Reservation>,
    restored: HashSet<SlotKey>,
    changes: kept::Changes,
    snapshot: Arc<RollSnapshot>,
    visible: Range<usize>,
    device_size: [u32; 2],
    pages: [Option<Arc<Mutex<PageStore>>>; Tier::ALL.len()],
    demand: Vec<Demand>,
    primary: PageSpec,
    output: Gamut,
    colour_key: u64,
    mode: u8,
}
enum Back {
    /// The upload thread is done with the batch (prepared, refused, or the work was dropped unrun).
    Done(u64),
    /// No staging buffer was to be had, or two batches already wait to be recorded: these again, later.
    Again(u64, Vec<Cell>),
}
/// Whether the Library is parked, and which of its reads supply the photo list.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PhotoWaits {
    pub(crate) parked: bool,
    pub(crate) walk: bool,
    pub(crate) dates: bool,
    pub(crate) count: bool,
}

/// Tells the worker that its batch's work is over, however it ended (dropped unrun included).
#[cfg_attr(not(test), expect(clippy::large_enum_variant, reason = "the large variant is kept inline: boxing it would add an allocation to each such message on the worker channel (in the test build the test-only variants even the sizes out)"))]
enum Event {
    PhotoWaits(PhotoWaits),
    CountScope(Arc<RollSnapshot>), RefreshReview(Arc<RollSnapshot>, Vec<u32>, bool),
    /// A "Show all in photo view" waits for its first photo; the open Review panel waits on the review count.
    AwaitFirst(bool), AwaitCount(bool),
    ReleasePages, Ask(Ask), ParkedOrder(Arc<RollSnapshot>), ReturnScreen(Option<Arc<ReturnScreen>>),
    JumpScreen(Option<Box<JumpRequest>>),
    Ready, Back(Back), Capacity, FactsTaken, ReviewsTaken, Budget(usize), Stop,
    Diagnose(Box<diagnostics::Request>),
    #[cfg(test)] Facts(Updates, mpsc::Sender<()>),
    #[cfg(test)] Measure(crate::roll_measure::Memory, mpsc::Sender<crate::roll_measure::Memory>),
}

/// One bounded handover per interface tick. The worker retains the rest without blocking the quiet pass.
/// 256 matches its metadata scan quantum; even after a long kept period the UI sends at most 258 commands
/// (dates, placements, and 256 mark folders), never a command per photo in the tree.
pub(crate) const FACTS_PER_TICK: usize = 256;
struct FactSenders {
    dates: mpsc::SyncSender<Updates>,
    reviews: mpsc::SyncSender<Vec<ReviewPage>>,
}

#[derive(Default)]
struct PendingFacts {
    dates: VecDeque<(PhotoKey, crate::library_record::DateSlot, u8)>,
    placements: VecDeque<crate::roll_model::PlacementFolder>,
    review_pages: VecDeque<ReviewPage>,
    date_work: Option<crate::roll_thumbs::DateWork>,
    offered: Option<Updates>,
    offered_reviews: Option<Vec<ReviewPage>>,
    #[cfg(test)] channel: (usize, usize),
    #[cfg(test)] review_channel_bytes: usize,
}
impl PendingFacts {
    fn append(&mut self, u: Updates) {
        self.dates.extend(u.dates);
        self.placements.extend(u.placements);
        self.review_pages.extend(u.review_pages);
        if u.date_work.is_some() { self.date_work = u.date_work; }
    }
    fn publish(&mut self, tx: &FactSenders, wake: &dyn Fn()) -> bool {
        let u = self.offered.take().unwrap_or_else(|| Updates {
            dates: self.dates.drain(..self.dates.len().min(FACTS_PER_TICK)).collect(),
            placements: self.placements.drain(..self.placements.len().min(FACTS_PER_TICK)).collect(),
            date_work: self.date_work.take(),
            ..Updates::default()
        });
        let mut sent = false;
        if !u.dates.is_empty() || !u.placements.is_empty() || u.date_work.is_some() {
            #[cfg(test)] let channel = measurement::update_size(&u);
            match tx.dates.try_send(u) {
                Ok(()) => { #[cfg(test)] { self.channel = channel; } sent = true; }
                Err(mpsc::TrySendError::Full(u)) => self.offered = Some(u),
                Err(mpsc::TrySendError::Disconnected(_)) => return false,
            }
        }
        // Review pages can reach a parked close without draining the date/placement FIFO.
        let reviews = self.offered_reviews.take().unwrap_or_else(||
            self.review_pages.drain(..self.review_pages.len().min(FACTS_PER_TICK)).collect()
        );
        if !reviews.is_empty() {
            #[cfg(test)] let bytes = measurement::review_size(&reviews, reviews.capacity());
            match tx.reviews.try_send(reviews) {
                Ok(()) => { #[cfg(test)] { self.review_channel_bytes = bytes; } sent = true; }
                Err(mpsc::TrySendError::Full(reviews)) => self.offered_reviews = Some(reviews),
                Err(mpsc::TrySendError::Disconnected(_)) => return false,
            }
        }
        if sent { wake(); }
        true
    }
}

/// Both metadata and prepared pixels use this gate. A return asks for the first frame even if no more I/O lands.
struct PictureWake {
    mounted: AtomicBool,
    #[cfg(windows)]
    return_held: AtomicBool,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl PictureWake {
    fn new(mounted: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            mounted: AtomicBool::new(mounted),
            #[cfg(windows)]
            return_held: AtomicBool::new(false),
            wake,
        }
    }

    fn notify(&self) { if self.mounted.load(Ordering::Acquire) { (self.wake)(); } }
    fn return_held(&self) -> bool {
        #[cfg(windows)]
        { self.return_held.load(Ordering::Acquire) }
        #[cfg(not(windows))]
        { false }
    }
    fn mounted(&self, mounted: bool) -> bool {
        let changed = self.mounted.swap(mounted, Ordering::AcqRel) != mounted;
        if changed && mounted { self.notify(); }
        changed
    }
}
#[derive(Clone)]
struct WorkerWake { tx: mpsc::Sender<Event>, queued: Arc<AtomicBool> }
impl WorkerWake {
    fn notify(&self) {
        if !self.queued.swap(true, Ordering::AcqRel) { let _ = self.tx.send(Event::Ready); }
    }
}
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Stop { tx: mpsc::Sender<Event>, ended: Arc<AtomicBool> }
#[cfg(test)]
impl Stop {
    pub(crate) fn stop(&self) { let _ = self.tx.send(Event::Stop); }
    pub(crate) fn ended(&self) -> bool { self.ended.load(Ordering::Acquire) }
}
#[cfg(test)]
struct Finished(Arc<AtomicBool>);
#[cfg(test)]
impl Drop for Finished { fn drop(&mut self) { self.0.store(true, Ordering::Release); } }
struct Flight {
    back: mpsc::Sender<Event>,
    epoch: u64,
    unstarted: Vec<Cell>,
}
impl Drop for Flight {
    fn drop(&mut self) {
        // A full upload queue returns the closure unrun. Give its cells back
        // through the same path as a staging refusal, before releasing this flight.
        if !self.unstarted.is_empty() {
            let _ = self.back.send(Event::Back(Back::Again(self.epoch, std::mem::take(&mut self.unstarted))));
        }
        let _ = self.back.send(Event::Back(Back::Done(self.epoch)));
    }
}

fn give_back(batch: CellBatch, events: mpsc::Sender<Event>) -> UploadWork {
    let staged = batch.into_staged();
    Box::new(move |_, stager| { stager.done([Some(staged)]); let _ = events.send(Event::Capacity); })
}

fn discard_parked(batch: CellBatch, events: mpsc::Sender<Event>) -> UploadWork {
    let retired = batch.retire();
    Box::new(move |_, stager| { stager.discard_retired(retired); let _ = events.send(Event::Capacity); })
}

/// The work that fills one batch's staging buffer on the upload thread.
fn prepare(cells: Vec<Cell>, page: std::sync::Weak<Mutex<PageStore>>, epoch: u64, inbox: Arc<Mutex<Inbox>>, back: mpsc::Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> UploadWork {
    let mut flight = Flight { back, epoch, unstarted: cells };
    Box::new(move |device, stager| {
        let cells = std::mem::take(&mut flight.unstarted);
        if lock(&inbox).epoch != epoch { return; }
        let Some(page) = page.upgrade() else { return };
        let (texture, spec) = { let p = lock(&page); (p.texture().clone(), p.spec) };
        let copies: Vec<CellCopy<'_>> =
            cells.iter().map(|c| CellCopy { origin: spec.origin(c.reservation.index), size: [c.frame.w, c.frame.h], rgba: &c.frame.rgba }).collect();
        match stager.prepare_cells(device, &texture, &copies) {
            Ok(Some(batch)) => {
                let cells = cells.iter().map(|c| (c.key, Landed { retained: c.retained, reservation: c.reservation, state: c.state, size: [c.frame.w, c.frame.h], tier: c.tier, terminal: c.terminal, base_before_upgrade: c.base_before_upgrade })).collect();
                let mut inbox = lock(&inbox);
                if inbox.closed || inbox.epoch != epoch {
                    drop(inbox);
                    stager.discard_retired(batch.retire());
                } else {
                    inbox.ready.push(Prepared { batch, cells });
                    drop(inbox);
                    wake();
                }
            }
            Ok(None) => {
                drop(copies);
                let _ = flight.back.send(Event::Back(Back::Again(epoch, cells)));
            }
            Err(e) => crate::support::log_event(&format!("library: a batch of thumbnails could not be staged: {e:#}")),
        }
    })
}

/// Completion-driven worker. Stop is explicit because the service's wake callback owns a sender.
/// Shutdown never joins a reader, and no service operation runs while the page lock is held.
fn work(drive: SessionDrive, make: MakeService, colour: (Gamut, u64), events: mpsc::Receiver<Event>, signal: WorkerWake,
    facts: FactSenders, inbox: Arc<Mutex<Inbox>>, store: kept::Shared, upload: UploadDoor, picture: Arc<PictureWake>) {
    let notify = picture.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || notify.notify());
    let mut service = make(&drive, colour.0, colour.1);
    service.store = store;
    service.remember_with(drive.capture().cloned());
    let completed = signal.clone();
    service.on_ready(Arc::new(move || completed.notify()));
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut current: Option<Ask> = None;
    let mut pending = PendingFacts::default();
    let mut count_scope: Option<Arc<RollSnapshot>> = None;
    let mut first_tiles_done = false;
    let mut parked_order = None;
    let mut jump_lane = None;
    let mut date_work = None;
    let mut cells_waiting = PendingCells::default();
    let mut flying = None;
    let (mut retry, mut delay): (Option<Instant>, Duration) = (None, RETRY_MIN);
    'worker: loop {
        let first = match retry {
            Some(at) => match events.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(e) => Some(e), Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match events.recv() { Ok(e) => Some(e), Err(_) => break },
        };
        let mut work_ready = first.is_none(); // a retry deadline elapsed
        let mut latest = None;
        let mut return_screen = None;
        let mut jump_screen = None;
        #[cfg(test)] let mut acknowledgements = Vec::new();
        for event in first.into_iter().chain(events.try_iter().take(255)) {
            match event {
                Event::Budget(0) => {
                    let old = lock(&service.store).take_all();
                    drop(old);
                }
                Event::Budget(limit) => lock(&service.store).trim(limit),
                Event::Stop => break 'worker,
                #[cfg(test)] Event::Facts(u, ack) => { pending.append(u); acknowledgements.push(ack); }
                Event::CountScope(snapshot) => count_scope = Some(snapshot),
                Event::PhotoWaits(waits) => service.photo_waits(waits),
                Event::AwaitFirst(waiting) => service.await_first(waiting),
                Event::AwaitCount(waiting) => service.await_count(waiting),
                Event::RefreshReview(snapshot, folders, verify) => {
                    for ix in folders { service.refresh_review(&snapshot, ix, verify); }
                }
                Event::ReleasePages => {
                    if let Some(old) = latest.take().or_else(|| current.take()) {
                        parked_order.get_or_insert(old.snapshot);
                    }
                    current = None;
                    cells_waiting = PendingCells::default();
                    retry = None;
                    service.cancel_pixels();
                }
                Event::Ask(a) => { parked_order = None; latest = Some(a); }
                Event::ReturnScreen(screen) => return_screen = Some(screen),
                Event::JumpScreen(screen) => jump_screen = Some(screen),
                Event::Diagnose(request) => {
                    // Observe the worker without draining or retrying thumbnail work on this wake.
                    request.answer(current.as_ref(), &service);
                    continue;
                }
                Event::ParkedOrder(snapshot) => {
                    service.ask_sort_reviews(&snapshot);
                    parked_order = Some(snapshot);
                }
                Event::Ready => signal.queued.store(false, Ordering::Release),
                Event::Capacity => { retry = None; delay = RETRY_MIN; }
                Event::FactsTaken => { #[cfg(test)] { pending.channel = (0, 0); } }
                Event::ReviewsTaken => { #[cfg(test)] { pending.review_channel_bytes = 0; } }
                #[cfg(test)] Event::Measure(mut m, reply) => {
                    measurement::worker(&mut m, &service, &current, &pending, &cells_waiting, &inbox);
                    let _ = reply.send(m);
                }
                Event::Back(Back::Done(epoch)) => { if flying == Some(epoch) { flying = None; } }
                Event::Back(Back::Again(epoch, cells)) => {
                    if epoch != lock(&inbox).epoch { continue; }
                    cells_waiting.again(cells);
                    retry = Some(Instant::now() + delay); delay = (delay * 2).min(RETRY_MAX);
                }
            }
            work_ready = true;
        }
        if !work_ready { continue; }
        // Taking facts wakes this same path even after the quiet pass has finished reading.
        if !pending.publish(&facts, &*wake) { break; }
        if matches!(jump_screen, Some(None)) { lock(&service.store).clear_return(); }
        if let Some(screen) = return_screen {
            match screen {
                Some(screen) if !picture.mounted.load(Ordering::Acquire) && !picture.return_held() =>
                    screen.prepare(&service.store, cores, &picture),
                None => lock(&service.store).clear_return(),
                _ => {}
            }
        }
        #[cfg(test)] for ack in acknowledgements { let _ = ack.send(()); }
        if let Some(a) = latest {
            lock(&service.store).returned(); // a fresh view needs no parked expiry index
            service.changed(&a.snapshot, a.changes.clone());
            service.verify_files = a.verify_files;

            service.set_width(crate::read_scheduler::cpu_width(a.mode, cores));
            service.request_pictures(&a.snapshot, &mut SharedSlots(&a), ViewRequest {
                visible: a.visible.clone(), device_size: a.device_size, pages: a.primary, output: a.output, colour_key: a.colour_key,
            }, &a.demand);
            cells_waiting.view(&a.demand, &a.reservations);
            current = Some(a);
            if !service.file_updates.is_empty() {
                lock(&inbox).changes.append(&mut service.file_updates);
                wake();
            }
        }
        if let Some(Some(jump)) = jump_screen {
            let lane = jump_lane.get_or_insert_with(|| Arc::new(Mutex::new(JumpLane::default())));
            JumpLane::submit(lane, jump, service.store.clone(), picture.clone());
        }
        let Some(a) = &current else {
            // A photo can open before the first texture request. Saved stars have no
            // graphics dependency, and that first list still needs the completed peeks.
            if count_scope.as_ref().is_some_and(|s| (s.progress != crate::roll_model::Progress::Walking && s.order.photos.is_empty()) || parked_order.is_some() || service.parked_count_awaited()) {
                service.count_scope(count_scope.take().as_ref().unwrap());
            }
            match &parked_order {
                // No tile asked for yet (`Picture::unshown`: the Library has not been shown): the order's dates are read
                // as after a parked roll's tiles. With no tile there is no slot, and the drain hands on dates and stars.
                Some(order) => {
                    pending.append(service.drain(&NoTiles, |_| {}));
                    if !pending.publish(&facts, &*wake) || !date_pass(&mut service, order, &signal, &drive, &mut date_work, &mut pending, &facts, &*wake) { break; }
                }
                None => {
                    pending.review_pages.extend(service.drain_reviews());
                    if !pending.publish(&facts, &*wake) { break; }
                }
            }
            continue;
        };
        let (mut pictureless, mut cloud_only) = (Vec::new(), Vec::new());
        let updates = service.drain(&SharedSlots(a), |ready| {
            if let Some(frame) = ready.frame {
                cells_waiting.arrived(Cell { retained: ready.retained, key: ready.key, reservation: ready.reservation, state: ready.state, terminal: ready.terminal, base_before_upgrade: ready.base_before_upgrade, frame, tier: ready.tier });
            } else if ready.none_coming {
                pictureless.push(ready.key);
                if ready.cloud { cloud_only.push(ready.key); }
            }
        });
        if !pictureless.is_empty() {
            // A NEW photo's glow waits for its tile's last look (`roll_new_glow.rs`): one frame to begin it.
            let mut inbox = lock(&inbox);
            inbox.pictureless.append(&mut pictureless);
            inbox.cloud_only.append(&mut cloud_only);
            drop(inbox);
            wake();
        }
        if crate::support::diagnostic_logging_enabled() {
            lock(&inbox).thumbnail_counts = (a.demand.len(), service.reads_in_flight());
        }
        // The first visible pixels have reached the upload lane (or all visible reads
        // ended without pixels). Offscreen review I/O can now use spare drive slots.
        if !first_tiles_done {
            first_tiles_done = cells_waiting.has_visible()
                || ((!cells_waiting.shown.is_empty() || a.snapshot.progress != crate::roll_model::Progress::Walking)
                    && service.visible_reads_settled());
        }
        // A parked photo list or panel can need the count before the first tile arrives.
        if first_tiles_done || service.parked_count_awaited() {
            if let Some(scope) = count_scope.take() { service.count_scope(&scope); }
        }
        pending.append(updates);
        if !pending.publish(&facts, &*wake) { break; }
        // Continue a bounded metadata scan without waiting for an I/O wake when no read was needed.
        let date_source = parked_order.as_ref().unwrap_or(&a.snapshot);
        if !date_pass(&mut service, date_source, &signal, &drive, &mut date_work, &mut pending, &facts, &*wake) { break; }
        if retry.is_some_and(|at| at > Instant::now()) { continue; }
        retry = None;
        if flying.is_some() { continue; }
        while cells_waiting.next().front().is_some_and(|c| a.pages[c.tier as usize].as_ref()
            .is_none_or(|p| !lock(p).slots.is_current(c.reservation))) {
            cells_waiting.next().pop_front();
        }
        let Some(tier) = cells_waiting.next().front().map(|c| c.tier) else { continue };
        // Only a draw can consume our parked batches. When we own both staging permits,
        // leave the upload thread free for photos until the roll returns. The existing retry
        // still covers unavailable buffers and permits held by another picture.
        if !picture.mounted.load(Ordering::Acquire)
            && lock(&inbox).ready.len() >= falcon_gpu::stage::PREPARED_CELL_BATCHES {
            continue;
        }
        let batch = cells_waiting.batch(tier, &SharedSlots(a));
        if !batch.is_empty() {
            let page = a.pages[tier as usize].as_ref().unwrap();
            flying = Some(a.epoch);
            let work = prepare(batch, Arc::downgrade(page), a.epoch, inbox.clone(), signal.tx.clone(), wake.clone());
            if upload(work).is_ok() { delay = RETRY_MIN; }
        }
    }
    service.finish_dates();
    service.cancel();
    // Heavy buffer/record drops and rejected return work happen here, never on the interface thread.
    let ready = std::mem::take(&mut lock(&inbox).ready);
    for p in ready { let _ = upload(give_back(p.batch, signal.tx.clone())); }
}

#[derive(Clone, Copy, PartialEq)]
struct BadgeKey {
    scale: f32,
    glass: bool,
    colour: u64,
    palette: badges::Palette,
}

struct Pages {
    store: Arc<Mutex<PageStore>>,
    binding: PageBinding,
    bytes: u64,
    tier: Tier,
    /// The tiles in the picture that the store was sized for (its budget is three of these).
    basis: u32,
}
#[derive(Clone, PartialEq)]
struct Asked {
    card: bool,
    gamut: i32,
    edits: u64,
    revision: u64,
    visible: Range<usize>,
    device_size: [u32; 2],
    store: u64,
    colour_key: u64,
    mode: u8,
}
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    revision: u64,
    top: f64,
    size: [u32; 2],
    scale: f64,
    version: u64,
    cell_fill: [f32; 4],
    badge_key: BadgeKey,
}

/// Where the last picture handed to the window stands: the snapshot it was drawn from, the roll's place at its top
/// (logical pixels, as `Drawn::top`) and the display's scale. A tick reads the roll's place and snapshot a turn ahead of
/// it (the picture is drawn in Slint's `BeforeRendering`, after the tick), so what the person sees is read from here.
struct Presented {
    snapshot: Arc<RollSnapshot>,
    top: f64,
    scale: f64,
}

/// One frame's view of the roll, in logical pixels: the roll's position (as `RollView` counts it), the viewing
/// row's size, how far the picture reaches above it (under the title bar's band), and the display's scale.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub(crate) pos: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) reach: f64,
    pub(crate) scale: f64,
}

impl View {
    pub(crate) fn parked_position(self, snapshot: &Arc<RollSnapshot>, end: f64, current: Option<PhotoKey>) -> f64 {
        let at = crate::roll_stand::Place {
            pos: self.pos, view: self.height, total: TOP_PAD + snapshot.layout.height() + end,
            open: (0.0, self.height - crate::roll_view::BAR_REACH),
        };
        current.and_then(|photo| crate::roll_stand::Target::parked_at(photo).stand(snapshot, at)).unwrap_or(self.pos)
    }

    fn visible(self, snapshot: &RollSnapshot) -> Range<usize> {
        let top = self.pos - TOP_PAD - self.reach;
        visible_ranks(&snapshot.layout.rows_in(top..top + self.reach + self.height))
    }
}

fn visible_ranks(rows: &[crate::roll_layout::Row]) -> Range<usize> {
    match (rows.iter().map(|r| r.ranks.start).min(), rows.iter().map(|r| r.ranks.end).max()) {
        (Some(first), Some(end)) => first..end,
        _ => 0..0,
    }
}

struct ReturnScreen {
    snapshot: Arc<RollSnapshot>,
    view: View,
    end: f64,
    photo: Option<crate::roll_stand::Shown>,
    colour: (Gamut, u64),
    changes: kept::Changes,
    mode: u8,
}

impl ReturnScreen {
    fn prepare(&self, kept: &kept::Shared, cores: usize, wake: &PictureWake) {
        let current = self.photo.as_ref().and_then(|photo| photo.parked_key(&self.snapshot));
        let view = View { pos: self.view.parked_position(&self.snapshot, self.end, current), ..self.view };
        let plan = plan_screen(&self.snapshot, view, self.colour, &self.changes, kept, || !wake.return_held());
        let lanes = crate::read_scheduler::cpu_width(self.mode, cores);
        let expanded = map_pixels(&plan, lanes, |(key, image)| {
            (!wake.return_held()).then(|| (*key, image.serial, image.rgba()))
        });
        let mut store = lock(kept);
        if wake.return_held() { return; }
        let (before_count, before_bytes) = store.return_copy_stats();
        for (key, serial, pixels) in expanded.into_iter().flatten() {
            store.keep_return(key, serial, pixels);
        }
        let (count, bytes) = store.return_copy_stats();
        drop(store);
        kept::log_return_copies("prepared", count - before_count, bytes - before_bytes);
    }
}

fn plan_screen(snapshot: &RollSnapshot, view: View, colour: (Gamut, u64), changes: &kept::Changes,
    kept: &kept::Shared, active: impl FnOnce() -> bool) -> Vec<(kept::Key, Arc<kept::Image>)> {
    let card = snapshot.card_groups().is_some();
    let visible = view.visible(snapshot);
    let sizes = snapshot.layout.tile_rect(visible.start).filter(|_| !visible.is_empty()).map_or_else(Vec::new, |cell| {
        picture_sizes([cell.w * view.scale, cell.h * view.scale],
            snapshot.cut == Cut::Timeline(crate::roll_model::TimelineLevel::Years),
            view.scale, snapshot.layout.base_thumbnail_size())
    });
    let demand = picture_demand(snapshot, &visible, &sizes, visible.clone());
    let mut store = lock(kept);
    if !active() { return Vec::new(); }
    let mut images = BTreeMap::new();
    for tile in demand {
        let key = kept::Key::new(snapshot, tile.key, tile.tier, tile.size, colour.0, colour.1, changes);
        if let Some((source, state, image)) = store.best(&key, tile.size, card, false) {
            if image.is_packed() { images.insert(source, image.clone()); }
            // A native-small source in a larger class can bring the final demand back to Medium.
            if state == State::Sharp && image.width.max(image.height) <= crate::THUMB_DIM && tile.tier != Tier::Medium {
                let medium = key.at_class(Tier::Medium);
                if let Some((source, _, image)) = store.best(&medium, tile.size, card, false).filter(|hit| hit.2.is_packed()) {
                    images.insert(source, image);
                }
            }
        }
    }
    store.plan_return(images)
}

struct JumpRequest {
    snapshot: Arc<RollSnapshot>,
    view: View,
    colour: (Gamut, u64),
    changes: kept::Changes,
    active: Arc<AtomicBool>,
}

impl JumpRequest {
    fn prepare(&self, kept: &kept::Shared, wake: &PictureWake) {
        let active = || self.active.load(Ordering::Acquire)
            && wake.mounted.load(Ordering::Acquire) && !wake.return_held();
        if !active() { return; }
        let plan = plan_screen(&self.snapshot, self.view, self.colour, &self.changes, kept, active);
        for (key, image) in plan {
            if !active() { break; }
            let pixels = image.rgba();
            let mut store = lock(kept);
            if !active() { break; }
            store.keep_return(key, image.serial, pixels);
        }
    }
}

/// Visible preparation uses one quiet CPU lane and leaves new thumbnail requests on the picture worker.
#[derive(Default)]
struct JumpLane {
    pending: Option<Box<JumpRequest>>,
    running: bool,
}

impl JumpLane {
    fn submit(lane: &Arc<Mutex<Self>>, request: Box<JumpRequest>, kept: kept::Shared, wake: Arc<PictureWake>) {
        let mut work = lock(lane);
        work.pending = Some(request);
        if work.running { return; }
        work.running = true;
        let lane = Arc::clone(lane);
        rayon::spawn_fifo(move || {
            let _quiet = crate::prep_priority::QuietPriority::enter(true);
            loop {
                let request = {
                    let mut work = lock(&lane);
                    let Some(request) = work.pending.take() else {
                        work.running = false;
                        return;
                    };
                    request
                };
                request.prepare(&kept, &wake);
            }
        });
    }
}

/// One screen that was recently in view and can be reached by Up, Home or End.
struct JumpTarget {
    view: View,
    visible: Range<usize>,
    order: std::sync::Weak<Vec<PhotoKey>>,
    cut: Cut,
    total: f64,
    edits: u64,
    colour: (Gamut, u64),
    active: Option<Arc<AtomicBool>>,
}

impl JumpTarget {
    fn overlaps(&self, visible: &Range<usize>) -> bool {
        self.visible.start < visible.end && visible.start < self.visible.end
    }

    fn cancel(&mut self) -> bool {
        let Some(active) = self.active.take() else { return false; };
        active.store(false, Ordering::Release);
        true
    }
}

impl Drop for JumpTarget {
    fn drop(&mut self) { self.cancel(); }
}

fn nearby_up_landing(view: View) -> Option<f64> {
    crate::roll_headings::up_heading_top().filter(|&top| view.pos - top < view.height)
}

fn jump_landing(snapshot: &RollSnapshot, view: View, visible: &Range<usize>, total: f64, end: f64) -> Option<f64> {
    let count = snapshot.item_count();
    let max = (total - view.height).max(0.0);
    let pos = if visible.start == 0 && visible.end < count {
        snapshot.layout.tile_rect(0)?.y
    } else if visible.start > 0 && visible.end == count {
        let tile = snapshot.layout.tile_rect(count - 1)?;
        crate::roll_keys::just_enough(tile, 0.0, view.height, total, end)?
    } else {
        nearby_up_landing(view)?
    };
    Some(pos.clamp(0.0, max))
}

fn map_pixels<T: Sync, R: Send>(items: &[T], lanes: usize, map: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    use rayon::prelude::*;
    if items.len() >= 8 && lanes > 1 {
        items.par_iter().with_min_len(items.len().div_ceil(lanes)).map(map).collect()
    } else {
        items.iter().map(map).collect()
    }
}

#[derive(Default)]
struct ReturnFrame {
    prepared: usize,
    unpacked: usize,
}

impl ReturnFrame {
    fn log(self, started: Instant) {
        let Self { prepared, unpacked } = self;
        let ms = started.elapsed().as_millis();
        crate::support::log_event(&format!("library: first return frame: {prepared} prepared, {unpacked} unpacked, {ms} ms"));
    }
}

struct RamHit {
    key: PhotoKey,
    reservation: Reservation,
    state: State,
    image: Arc<kept::Image>,
    tier: Tier,
    base_before_upgrade: bool,
    prepared: Option<Arc<Vec<u8>>>,
}
impl RamHit {
    fn ready(&self) -> Option<&[u8]> {
        self.prepared.as_ref().map(|pixels| pixels.as_slice()).or_else(|| self.image.unpacked_rgba())
    }
}

/// Rectangles in window device pixels; UVs are normalized in this retained image.
pub(crate) struct VisiblePixels {
    pub key: PhotoKey,
    pub pixels: Arc<kept::Image>,
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    pub photo: [f32; 4],
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    pub clip: [f32; 4],
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    pub uv: [f32; 4],
}

thread_local! {
    #[cfg(test)]
    pub(crate) static MEASURE_OPEN_STORE: std::cell::RefCell<Option<kept::Shared>> = const { std::cell::RefCell::new(None) };
    /// Tiles the drawing callback built instances for (a counting row: per tile in the picture, not per photo).
    pub(crate) static PICTURE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A session's picture: the pass, the pages, what has landed, and the worker's ends.
pub(crate) struct Picture {
    drive: SessionDrive,
    panel_source: Arc<std::sync::OnceLock<crate::roll_panel::PanelSource>>,
    panel: Option<crate::roll_panel::PanelPictures>,
    pub(crate) kept: kept::Shared,
    charged: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) rebuild_pages: u64,
    budget: usize,
    shed: bool,
    return_screen: Option<Arc<ReturnScreen>>,
    jump_target: Option<JumpTarget>,
    returning: bool,
    pub(crate) validate_files: bool,
    edits: u64,
    changes: kept::Changes,
    /// Taken from `first_use::take_roll` (the one made ahead or left by the last session, else made there) at
    /// [`Picture::new`], or at the first draw of a picture made out of sight ([`Picture::unshown`]: its worker reads the
    /// dates of a list the Library has not shown, `None` until then); handed back at drop (`first_use::keep_roll`).
    renderer: Option<RollRenderer>,
    badges: Option<falcon_gpu::roll_pages::GlyphPage>,
    badge_key: Option<BadgeKey>,
    #[cfg(test)] pub(crate) badge_builds: usize,
    #[cfg(test)] pub(crate) draws: usize,
    #[cfg(test)] pub(crate) class_scans: std::cell::Cell<usize>,
    #[cfg(test)] pub(crate) frame_inflations: usize,
    pages: [Option<Pages>; Tier::ALL.len()],
    landed: HashMap<PhotoKey, Landed>,
    /// Only the bounded current demand window. A pending larger class remains usable when
    /// a resize asks for fewer pixels, even before its first frame has reached the store.
    requested: HashMap<PhotoKey, kept::Key>,
    asks: mpsc::Sender<Event>,
    facts: mpsc::Receiver<Updates>,
    reviews: mpsc::Receiver<Vec<ReviewPage>>,
    wake: Arc<PictureWake>,
    #[cfg(test)] pub(crate) handed_dates: Vec<PhotoKey>,
    inbox: Arc<Mutex<Inbox>>,
    upload: UploadDoor,
    asked: Option<Asked>,
    /// Visible requests whose tier had no page, before filtering the bounded demand.
    refused_pages: HashSet<PhotoKey>,
    parked_revision: Option<u64>,
    /// What was last said to the worker: a "Show all in photo view" waits for its first photo, the open Review panel
    /// waits on the review count ([`Picture::await_first`], [`Picture::await_count`]).
    awaited: std::cell::Cell<(bool, bool)>,
    photo_waits: std::cell::Cell<Option<PhotoWaits>>,
    drawn: Option<Drawn>,
    /// The last picture handed to the window, which the person sees until the next one (its tiles: `visible`,
    /// `instances`). The tile diagnostic reads it (`diagnostics::Diagnostics::step`).
    presented: Option<Presented>,
    /// The size of the texture the window holds as `roll-picture` (its identity changes only with its size).
    shown: [u32; 2],
    /// Counts what changes the picture besides the view: a cell landing, other pages.
    version: u64,
    /// Counts the page stores made (a view is asked again of a new store).
    store: u64,
    /// Cells changed by a mark edit or by the current-photo line's ease.
    changed_cells: std::collections::HashSet<usize>,
    instances: Vec<Instance>,
    visible: Range<usize>,
    outline: outline::Outline,
    /// The hovered tile (stage 5): its marks are left out of its instance, because the hover overlay (`roll.slint`)
    /// draws them as `GridThumb` draws its corner badges (the reject and flag badges step by visibility there).
    hidden: Option<PhotoKey>,
    /// The bands at the tiles' edges and their fades (stage 5, the second job: `roll_frames.rs`).
    frames: frames::Frames,
    /// What the bands were last worked out from: while it is the same and no fade runs, a frame does no band work.
    look_sig: Option<LookSig>,
    /// Moves on every mark edit (a band may follow a photo's marks).
    marks_rev: u64,
    /// The blue glow on new photos: the NEW photos and their glows' clocks (`roll_new_glow.rs`).
    glows: new_glow::NewGlows,
    /// The tiles no picture will come for (the worker's `Inbox::pictureless`): a NEW photo's glow begins when its empty
    /// tile is drawn. A tile's entry only says that its last request ended so.
    pictureless: HashSet<PhotoKey>,
    /// The tiles the worker did not read because their file is only in the cloud (the worker's `Inbox::cloud_only`);
    /// a file change forgets a tile's entry ([`Picture::invalidate`]).
    cloud_only: HashSet<PhotoKey>,
    /// The pictures of the Library's window outside the screen, for the cache bar ([`Picture::cache_meter`]): set
    /// where the window is asked for; `None` until the first window.
    meter: Option<MeterWindow>,
    /// The last picture was drawn with a new photo's glow alive (the next one is drawn whole again, without it).
    glow_drawn: bool,
    target: Option<wgpu::Texture>,
    said: bool,
}

impl Picture {
    /// Read exactly the current drawing's retained CPU copies. Supply the device-pixel
    /// origin of the roll texture in the window. An evicted or overtaken copy is absent;
    /// this entry neither schedules work nor touches the files or graphics device.
    pub(crate) fn visible_pixels(&self, shown: &RollSnapshot, origin: [f32; 2]) -> Vec<VisiblePixels> {
        let Some(drawn) = self.drawn.filter(|d| d.revision == shown.revision) else { return Vec::new(); };
        let mut visible = Vec::new();
        let mut instances = self.instances.iter().peekable();
        let store = lock(&self.kept);
        for rank in self.visible.clone() {
            let Some(rect) = shown.layout.tile_rect(rank) else { continue; };
            let cell = snapped_cell(rect, drawn.top, drawn.scale);
            let mut part = 0;
            while let Some(instance) = instances.next_if(|quad| quad.cell == cell) {
                let key = match shown.card_groups() {
                    Some(cards) => cards.groups[rank].covers.get(part).copied(),
                    None => shown.order.photos.get(rank).copied(),
                };
                part += 1;
                let Some(key) = key.filter(|_| instance.state != 0) else { continue; };
                let Some(landed) = self.landed.get(&key) else { continue; };
                let Some(image) = self.requested.get(&key).filter(|k| k.belongs_to(shown))
                    .and_then(|&k| store.landed(k, landed.retained)) else { continue; };
                let locate = |r: [f32; 4]| [origin[0] + cell[0] + r[0], origin[1] + cell[1] + r[1], r[2], r[3]];
                let uv = [0., 0., 1., 1.];
                let clip = if instance.kind == YEAR_CARD { instance.clip } else { [0., 0., cell[2], cell[3]] };
                let uv = if instance.kind == 0 { uv } else {
                    cover_uv(uv, landed.size, [instance.photo[2], instance.photo[3]])
                };
                visible.push(VisiblePixels { key, pixels: image, photo: locate(instance.photo), clip: locate(clip), uv });
            }
        }
        visible
    }
    pub(crate) fn panel_thumbs(&mut self, shown: &Arc<RollSnapshot>, rows: &[crate::roll_model::ReviewRow],
        px: [u32; 2], colour: (Gamut, u64)) -> Vec<crate::roll_panel::PanelImage> {
        if self.panel.is_none() && rows.is_empty() { return Vec::new(); }
        let changes = self.changes.clone();
        self.panel_service().map_or_else(|| vec![crate::roll_panel::PanelImage::Pending; rows.len()],
            |panel| panel.tiles(shown, rows, px, colour, &changes))
    }
    pub(crate) fn panel_jump_thumbs(
        &mut self,
        shown: &Arc<RollSnapshot>,
        rows: &[crate::roll_model::ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
    ) -> Vec<crate::roll_panel::PanelImage> {
        if self.panel.is_none() && rows.is_empty() {
            return Vec::new();
        }
        let changes = self.changes.clone();
        self.panel_service().map_or_else(
            || vec![crate::roll_panel::PanelImage::Pending; rows.len()],
            |panel| panel.jump_tiles(shown, rows, px, colour, &changes),
        )
    }
    pub(crate) fn roll_jump_thumbs(
        &mut self,
        shown: &Arc<RollSnapshot>,
        rows: &[crate::roll_model::ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
    ) -> Vec<crate::roll_panel::PanelImage> {
        if self.panel.is_none() && rows.is_empty() {
            return Vec::new();
        }
        let changes = self.changes.clone();
        self.panel_service().map_or_else(
            || vec![crate::roll_panel::PanelImage::Pending; rows.len()],
            |panel| panel.roll_jump_tiles(shown, rows, px, colour, &changes),
        )
    }
    fn panel_service(&mut self) -> Option<&mut crate::roll_panel::PanelPictures> {
        let source = self.panel_source.get()?;
        Some(self.panel.get_or_insert_with(|| crate::roll_panel::PanelPictures::from_source(source, self.kept.clone(), self.wake.wake.clone())))
    }
    pub(crate) fn panel_hover(&mut self, boundary: &crate::roll_panel::OpenHover, shown: &Arc<RollSnapshot>, row: Option<&crate::roll_model::ReviewRow>,
        px: [u32; 2], colour: (Gamut, u64)) -> crate::roll_panel::PanelImage {
        if self.panel.is_none() && row.is_none() { return crate::roll_panel::PanelImage::Pending; }
        let changes = self.changes.clone();
        self.panel_service().map_or(crate::roll_panel::PanelImage::Pending,
            |panel| panel.hover_in_view(boundary, shown, row, px, colour, &changes))
    }
    pub(crate) fn panel_hover_loading(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| panel.hover_loading())
    }
    /// LAG4 (1 December 2026): the renderer is the one made ahead of the Library's first picture or left by the last
    /// session (`first_use::take_roll`: one for the window, not one compiled per session inside a picture).
    pub(crate) fn new(device: &wgpu::Device, drive: SessionDrive, gear: &Gear) -> std::io::Result<Self> {
        Self::start(Some(crate::first_use::take_roll(device)), drive, gear)
    }
    /// A picture whose worker runs before the Library is first shown ("Show all in photo view", `RollView::unshown`):
    /// it reads the dates and the stars of the order it is given ([`Picture::parked_order`]) with no tile asked for and
    /// nothing drawn; its renderer is taken at its first draw, when the Library is shown (`first_use::take_roll`).
    pub(crate) fn unshown(drive: SessionDrive, gear: &Gear) -> std::io::Result<Self> {
        let mut picture = Self::start(None, drive, gear)?;
        picture.mounted(false);
        Ok(picture)
    }
    fn start(renderer: Option<RollRenderer>, drive: SessionDrive, gear: &Gear) -> std::io::Result<Self> {
        let ram = falcon_decode::total_ram_bytes().unwrap_or(8 << 30);
        let kept = Arc::new(Mutex::new(kept::Store::new(crate::l2::l2_budget_bytes(ram) / 2)));
        #[cfg(test)]
        let kept = MEASURE_OPEN_STORE.take().unwrap_or(kept);
        let charged = lock(&kept).charged.clone();
        let worker_store = kept.clone();
        let (asks, asks_rx) = mpsc::channel();
        let signal = WorkerWake { tx: asks.clone(), queued: Arc::new(AtomicBool::new(false)) };
        let (facts_tx, facts) = mpsc::sync_channel(1);
        let (review_tx, reviews) = mpsc::sync_channel(1);
        let fact_senders = FactSenders { dates: facts_tx, reviews: review_tx };
        let inbox = Arc::new(Mutex::new(Inbox::default()));
        let wake = Arc::new(PictureWake::new(true, gear.wake.clone()));
        let notify = wake.clone();
        let (make, colour, i, upload) = (gear.service.clone(), (gear.colour)(), inbox.clone(), gear.upload.clone());
        #[cfg(test)] let ended = Arc::new(AtomicBool::new(false));
        #[cfg(test)] let finished = Finished(ended.clone());
        let panel_source = Arc::new(std::sync::OnceLock::new());
        let source = panel_source.clone();
        let make: MakeService = Arc::new(move |drive, output, key| {
            let service = make(drive, output, key);
            let _ = source.set(service.panel_source());
            service
        });
        let worker_drive = drive.clone();
        let cache_guard = drive.cache().map(|c| c.producer());
        std::thread::Builder::new().name("falcon-roll-thumbs".into()).spawn(move || {
            let _cache_guard = cache_guard;
            #[cfg(test)] let _finished = finished;
            work(worker_drive, make, colour, asks_rx, signal, fact_senders, i, worker_store, upload, notify)
        })?;
        #[cfg(test)] if let Some(stops) = &gear.stops { lock(stops).push(Stop { tx: asks.clone(), ended }); }
        Ok(Self {
            drive, panel_source, panel: None,
            charged, rebuild_pages: 0, kept, budget: crate::l2::l2_budget_bytes(ram) / 2, validate_files: false, edits: 0, changes: Default::default(),
            renderer,
            shed: false,
            return_screen: None,
            jump_target: None,
            returning: false,
            badges: None,
            badge_key: None,
            #[cfg(test)] badge_builds: 0,
            #[cfg(test)] draws: 0,
            #[cfg(test)] class_scans: Default::default(),
            #[cfg(test)] frame_inflations: 0,
            pages: Default::default(),
            landed: HashMap::new(),
            requested: HashMap::new(),
            asks,
            facts,
            reviews,
            wake,
            #[cfg(test)] handed_dates: Vec::new(),
            inbox,
            upload: gear.upload.clone(),
            asked: None,
            refused_pages: HashSet::new(),
            parked_revision: None,
            awaited: std::cell::Cell::new((false, false)),
            photo_waits: Default::default(),
            drawn: None,
            presented: None,
            shown: [0, 0],
            version: 0,
            store: 0,
            changed_cells: Default::default(),
            instances: Vec::new(),
            visible: 0..0,
            outline: Default::default(),
            hidden: None,
            frames: Default::default(),
            look_sig: None,
            marks_rev: 0,
            glows: Default::default(),
            pictureless: HashSet::new(),
            cloud_only: HashSet::new(),
            meter: None,
            glow_drawn: false,
            target: None,
            said: false,
        })
    }

    pub(crate) fn set_budget(&mut self, limit: usize) {
        if self.budget != limit {
            self.budget = limit;
            let _ = self.asks.send(Event::Budget(limit));
            if limit != 0 { self.refresh_return(); } else { self.clear_jump(); }
        }
    }
    pub(crate) fn invalidate(&mut self, photo: PhotoKey, source_changed: bool) {
        let change = Arc::make_mut(&mut self.changes).entry(photo).or_default();
        change.generation += 1;
        if source_changed { change.source_revision += 1; }
        self.landed.remove(&photo);
        self.requested.remove(&photo);
        self.cloud_only.remove(&photo);
        for pages in self.pages.iter().flatten() {
            let mut pages = lock(&pages.store);
            pages.slots.forget(SlotKey { folder: photo.folder, row: photo.row });
        }
        self.edits += 1;
        self.drawn = None;
    }
    /// THE CACHE BAR'S COUNT IN THE LIBRARY (4 December 2026, the owner, message 796). Over the window the Library
    /// last asked for (`None` before its first), the pictures above the screen and those below it that have a place in
    /// the pages ([`MeterWindow`]), each (ready, available); the screen's own are not counted. A picture is ready when
    /// the picture at the size it asked for is in the graphics pages and can be drawn without reading its file again:
    /// it has landed in a slot that is still its own, sharp by the draw's own test (a tile still showing its smaller
    /// first picture is not ready). A picture the worker did not read because its file is only in the cloud is left
    /// out of both numbers, as in the photo view.
    pub(crate) fn cache_meter(&self) -> Option<LibraryMeter> {
        let window = self.meter.as_ref()?;
        // One lock of each page for the whole count.
        let pages = self.pages.each_ref().map(|p| p.as_ref().map(|p| lock(&p.store)));
        let mut meter = LibraryMeter { drawn: window.drawn, ..LibraryMeter::default() };
        for item in &window.items {
            // A place a later pass gave to another picture is no longer this window's.
            if !pages[item.tier as usize].as_ref().is_some_and(|page| page.slots.is_current(item.place)) {
                continue;
            }
            let ready = self.landed.get(&item.key).is_some_and(|l| {
                l.reservation == item.place && l.state_for(item.size, window.card, item.asked) == State::Sharp
            });
            if !ready && self.cloud_only.contains(&item.key) {
                continue;
            }
            let side = if item.above { &mut meter.above } else { &mut meter.below };
            side.0 += usize::from(ready);
            side.1 += 1;
        }
        Some(meter)
    }
    /// Retire changed sources and turns before an upload from the previous snapshot can land.
    pub(crate) fn snapshot_sources_changed(&mut self, old: &RollSnapshot, shown: &RollSnapshot) {
        if !Arc::ptr_eq(&old.content, &shown.content) {
            for (ix, node) in &shown.folders {
                let Some(previous) = old.folders.get(ix) else { continue };
                if previous.record.listing_read == node.record.listing_read { continue; }
                for row in node.record.changed_picture_rows() {
                    if previous.record.picture_read(row) != node.record.picture_read(row) {
                        self.invalidate(PhotoKey { folder: *ix, row }, true);
                    }
                }
            }
        }
        if old.review_counts.source_revision == shown.review_counts.source_revision { return; }
        let changed: Vec<_> = self.requested.keys()
            .chain(self.landed.keys().filter(|k| !self.requested.contains_key(k)))
            .copied()
            .filter(|&k| old.pending_turn(k).unwrap_or(0) != shown.pending_turn(k).unwrap_or(0))
            .collect();
        for key in changed {
            self.invalidate(key, false);
        }
    }

    /// One bounded batch from each facts queue per tick for visible and order-following consumers.
    pub(crate) fn facts(&mut self) -> Option<Updates> {
        let mut updates = self.facts.try_recv().ok();
        #[cfg(test)]
        if let Some(u) = &updates {
            self.handed_dates.extend(u.dates.iter().map(|(key, _, _)| *key));
        }
        if updates.is_some() {
            let _ = self.asks.send(Event::FactsTaken);
        }
        if let Some(reviews) = self.review_facts() {
            updates.get_or_insert_with(Updates::default).review_pages = reviews;
        }
        updates
    }

    pub(crate) fn review_facts(&self) -> Option<Vec<ReviewPage>> {
        let pages = self.reviews.try_recv().ok()?;
        let _ = self.asks.send(Event::ReviewsTaken);
        Some(pages)
    }
    /// Refresh metadata demand without drawing or requesting offscreen thumbnails.
    pub(crate) fn count_scope(&self, snapshot: &Arc<RollSnapshot>) {
        let _ = self.asks.send(Event::CountScope(snapshot.clone()));
    }
    pub(crate) fn refresh_reviews(&self, snapshot: &Arc<RollSnapshot>, folders: Vec<u32>, verify: bool) {
        if !folders.is_empty() { let _ = self.asks.send(Event::RefreshReview(snapshot.clone(), folders, verify)); }
    }
    /// Whether a "Show all in photo view" waits for this roll's first photo (`roll_open.rs`, `first_tick`): the worker
    /// then reads the dates that photo waits on as awaited, never narrowed as work ahead
    /// (`ThumbService::await_first`). Said to the worker only when it changes.
    pub(crate) fn await_first(&self, waiting: bool) {
        let (first, count) = self.awaited.get();
        if first != waiting {
            self.awaited.set((waiting, count));
            let _ = self.asks.send(Event::AwaitFirst(waiting));
        }
    }
    /// Whether the open Review panel waits on this roll's review count (`library_rotations.rs`): the worker then reads
    /// what the count waits on as awaited (`ThumbService::await_count`). Said to the worker only when it changes.
    pub(crate) fn await_count(&self, waiting: bool) {
        let (first, count) = self.awaited.get();
        if count != waiting {
            self.awaited.set((first, waiting));
            let _ = self.asks.send(Event::AwaitCount(waiting));
        }
    }
    pub(crate) fn photo_waits(&self, waits: PhotoWaits) {
        if self.photo_waits.replace(Some(waits)) != Some(waits) {
            self.drive.set_library_parked(waits.parked, waits.walk);
            let _ = self.asks.send(Event::PhotoWaits(waits));
        }
    }
    pub(crate) fn parked_order(&mut self, snapshot: &Arc<RollSnapshot>) {
        if self.parked_revision != Some(snapshot.revision) {
            self.parked_revision = Some(snapshot.revision);
            let _ = self.asks.send(Event::ParkedOrder(snapshot.clone()));
        }
    }
    pub(crate) fn can_prepare_return(&self) -> bool {
        self.shed && self.asked.is_some() && self.budget != 0 && !self.wake.mounted.load(Ordering::Acquire)
    }

    pub(crate) fn prepare_return(&mut self, snapshot: &Arc<RollSnapshot>, view: View, end: f64,
        photo: Option<crate::roll_stand::Shown>, colour: (Gamut, u64), mode: u8) {
        if self.return_screen.as_ref().is_some_and(|last| Arc::ptr_eq(&last.snapshot, snapshot)
            && last.view == view && last.end == end && last.colour == colour
            && Arc::ptr_eq(&last.changes, &self.changes) && last.mode == mode
            && match (&last.photo, &photo) {
                (None, None) => true,
                (Some(last), Some(photo)) => last.same_return_photo(photo),
                _ => false,
            }) { return; }
        self.return_screen = Some(Arc::new(ReturnScreen {
            snapshot: snapshot.clone(), view, end, photo, colour, changes: self.changes.clone(), mode,
        }));
        self.refresh_return();
    }

    pub(crate) fn refresh_return(&self) {
        if !self.shed || self.budget == 0 || self.wake.return_held() { return; }
        if let Some(screen) = &self.return_screen {
            let _ = self.asks.send(Event::ReturnScreen(Some(screen.clone())));
        }
    }

    #[cfg(windows)]
    pub(crate) fn hold_return_preparation(&mut self, held: bool) {
        self.wake.return_held.store(held, Ordering::Release);
        if !held { return; }
        self.return_screen = None;
        self.clear_jump();
        // Clear under the same lock the worker uses to check the hold and publish its pixels.
        lock(&self.kept).clear_return();
    }

    pub(crate) fn mounted(&mut self, mounted: bool) {
        if !mounted { self.panel = None; }
        if mounted { self.parked_revision = None; }
        if !self.wake.mounted(mounted) { return; }
        if mounted {
            self.returning = self.asked.is_some();
            self.shed = false;
            if self.validate_files { self.edits += 1; }
            let _ = self.asks.send(Event::Capacity);
        } else {
            self.clear_jump();
        }
    }

    fn clear_jump(&mut self) {
        if self.jump_target.take().is_some_and(|mut target| target.cancel()) {
            let _ = self.asks.send(Event::JumpScreen(None));
        }
    }

    /// The current view's reservations and ordinary request are already in place.
    fn update_jump(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, view: View,
        visible: &Range<usize>, capacity: usize, colour: (Gamut, u64)) {
        if self.budget == 0 || self.wake.return_held() { return; }
        let end = crate::roll_view::end_pad(app);
        let total = TOP_PAD + snapshot.layout.height() + end;
        let landing = jump_landing(snapshot, view, visible, total, end);
        if self.jump_target.as_ref().is_some_and(|target| {
            let geometry = View { pos: target.view.pos, ..view };
            // Date and review facts can publish a new snapshot of the same order and geometry.
            !std::ptr::eq(target.order.as_ptr(), Arc::as_ptr(&snapshot.order.photos))
                || target.cut != snapshot.cut || target.total != total || target.view != geometry
                || target.edits != self.edits || target.colour != colour
                || landing.is_some_and(|pos| pos != target.view.pos)
        }) {
            self.clear_jump();
        }
        let Some(target) = &mut self.jump_target else {
            if let Some(pos) = landing {
                let view = View { pos, ..view };
                self.jump_target = Some(JumpTarget {
                    view, visible: view.visible(snapshot), order: Arc::downgrade(&snapshot.order.photos),
                    cut: snapshot.cut, total, edits: self.edits, colour, active: None,
                });
            }
            return;
        };
        if target.overlaps(visible) { return; }
        // The request's excess ranks all fit inside this margin, even at the ends.
        let margin = capacity.saturating_sub(visible.len());
        let outside = target.visible.end <= visible.start.saturating_sub(margin)
            || visible.end.saturating_add(margin) <= target.visible.start;
        if !outside || target.active.is_some() { return; }
        let active = Arc::new(AtomicBool::new(true));
        target.active = Some(active.clone());
        let request = Box::new(JumpRequest {
            snapshot: snapshot.clone(), view: target.view, colour, changes: self.changes.clone(), active,
        });
        let _ = self.asks.send(Event::JumpScreen(Some(request)));
    }

    #[cfg(test)]
    pub(crate) fn test_jump_target(&self) -> Option<(f64, bool)> {
        self.jump_target.as_ref().map(|target| (target.view.pos, target.active.is_some()))
    }

    /// Inject completed facts at the worker's ordinary handover, or wait for its next offer (empty facts).
    #[cfg(test)]
    pub(crate) fn test_facts(&self, u: Updates) {
        let (tx, rx) = mpsc::channel();
        self.asks.send(Event::Facts(u, tx)).unwrap();
        rx.recv_timeout(Duration::from_secs(10)).expect("picture facts acknowledgement");
    }
    /// Patch the cached instance while this snapshot still describes the picture. A new layout
    /// builds its instances from the same live mark bytes as usual.
    pub(crate) fn edit_marks(&mut self, snapshot: &RollSnapshot, key: PhotoKey, marks: u8) {
        if snapshot.card_groups().is_some() || self.drawn.is_none_or(|d| d.revision != snapshot.revision) { return; }
        let Some(rank) = snapshot.order.ranks.get(&key).filter(|rank| self.visible.contains(rank)) else { return };
        let offset = rank - self.visible.start;
        if let Some(instance) = self.instances.get_mut(offset) {
            instance.marks = if self.hidden == Some(key) { 0 } else { u32::from(marks) };
            self.changed_cells.insert(offset);
        }
        self.marks_rev += 1;
    }
    /// Whether the drawing callback has something new to record or to draw for this view.
    pub(crate) fn wants_frame(&self, app: &MainWindow, revision: u64, top: f64) -> bool {
        let palette = badges::Palette::theme(app);
        self.outline.pending() || self.frames.pending() || self.glows.alive() || !self.changed_cells.is_empty() || self.drawn.is_none_or(|d| {
            d.revision != revision || d.top != top || d.cell_fill != cell_fill(app)
                || d.badge_key.palette != palette
        })
            || self.asked.as_ref().is_some_and(|a| a.mode != crate::support::mode_from_settings(app.get_mode_in_effect()))
            || { let inbox = lock(&self.inbox); !inbox.ready.is_empty() || !inbox.pictureless.is_empty() }
    }
    /// The ranks in the last drawn picture and its drawn states (0 empty, 1 small soft preview, 2 final, 3 full thumbnail awaiting refinement).
    #[cfg(test)]
    pub(crate) fn states(&self) -> (Range<usize>, Vec<u32>) {
        (self.visible.clone(), self.instances.iter().map(|i| i.state).collect())
    }
    #[cfg(test)]
    pub(crate) fn instances(&self) -> &[Instance] { &self.instances }
    /// What has landed in the pages for `key` (empty, rough, soft or sharp), if anything.
    #[cfg(test)]
    pub(crate) fn landed_state(&self, key: PhotoKey) -> Option<State> { self.landed.get(&key).map(|l| l.state) }
    /// The revision of the snapshot the last picture handed to the window was drawn from.
    #[cfg(test)]
    pub(crate) fn presented_revision(&self) -> Option<u64> { self.presented.as_ref().map(|p| p.snapshot.revision) }
    /// The new photos' glows (the rows' look at what a frame did).
    #[cfg(test)]
    pub(crate) fn new_glows(&self) -> &new_glow::NewGlows { &self.glows }
    /// The current photo's outline is still fading (`roll_idle_draw_tests.rs`).
    #[cfg(test)]
    pub(crate) fn outline_pending(&self) -> bool { self.outline.pending() }
    /// The texture the window shows (the rows read it back).
    #[cfg(test)]
    pub(crate) fn target(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref()
    }
    /// The page arrays this picture holds, and whether it has its renderer (`roll_first_use_tests.rs`).
    #[cfg(test)]
    pub(crate) fn first_use_parts(&self) -> (usize, bool) {
        (self.pages.iter().flatten().count(), self.renderer.is_some())
    }

    /// The session ends: batches that wait are given back on the upload thread (`returns` keeps what its queue
    /// cannot take now). Drop sends Stop explicitly; completion callbacks cannot keep it alive.
    pub(crate) fn end(self, returns: &mut Vec<UploadWork>) {
        let ready = {
            let mut inbox = lock(&self.inbox);
            inbox.closed = true;
            std::mem::take(&mut inbox.ready)
        };
        for p in ready {
            if let Err(w) = (self.upload)(give_back(p.batch, self.asks.clone())) {
                returns.push(w);
            }
        }
    }

    pub(crate) fn page_bytes(&self) -> u64 { self.pages.iter().flatten().map(|p| p.bytes).sum() }

    /// Bytes governed by parked expiry. The disposable return copies use spare room
    /// in the kept store's budget, without changing the ordinary copies' allowance.
    pub(crate) fn parked_bytes(&self) -> (u64, usize) {
        let pages = self.page_bytes();
        let picture = self.target.as_ref().map_or(0, |t| u64::from(t.width()) * u64::from(t.height()) * 4);
        let geometry = self.renderer.as_ref().map_or(0, RollRenderer::grown_bytes);
        let badges = self.badges.as_ref().map_or(0, falcon_gpu::roll_pages::GlyphPage::bytes);
        (pages + picture + geometry + badges, self.charged.load(Ordering::Relaxed))
    }

    /// The first reduction retires the single output texture and every prepared batch. A late upload
    /// checks the old epoch both before staging and before posting. The worker keeps its date/review
    /// service and its schedule for the photo view's awaited work.
    pub(crate) fn release_pages(&mut self, app: &MainWindow, device: &wgpu::Device, queue: &wgpu::Queue,
        snapshot: &RollSnapshot, anchor: usize, target: u64, mut spare: u64, returns: &mut Vec<UploadWork>) {
        if !self.shed {
            let ready = {
                let mut inbox = lock(&self.inbox);
                inbox.epoch += 1;
                std::mem::take(&mut inbox.ready)
            };
            let _ = self.asks.send(Event::ReleasePages);
            for p in ready {
                if let Err(work) = (self.upload)(discard_parked(p.batch, self.asks.clone())) { returns.push(work); }
            }
            app.set_roll_picture(slint::Image::default());
            self.target = None;
            if let Some(renderer) = &mut self.renderer { renderer.park(); }
            self.shown = [0, 0];
            self.presented = None;
            self.drawn = None;
            self.badge_key = None;
            self.badges = None;
            for p in self.pages.iter_mut().flatten() {
                let page = lock(&p.store);
                p.binding = self.renderer.as_ref().unwrap().bind_pages(page.view());
            }
            self.store += 1;
            self.shed = true;
        }
        let specs = self.pages.each_ref().map(|p| p.as_ref().map(|p| lock(&p.store).spec));
        let page_bytes: u64 = specs.iter().flatten().map(|s| s.bytes()).sum();
        if page_bytes <= target { return; }
        self.rebuild_pages = self.rebuild_pages.max(page_bytes);
        // Charge the actual square/layer increment, across every class in one distance order.
        let mut cells = Vec::new();
        if target != 0 {
            for p in self.pages.iter().flatten() {
                let page = lock(&p.store);
                cells.extend(self.landed.iter().filter(|(_, c)| c.tier == p.tier && page.slots.is_current(c.reservation))
                    .filter_map(|(&key, &cell)| Some((*snapshot.order.ranks.get(&key)?, key, cell))));
            }
            cells.sort_unstable_by_key(|&(rank, key, _)| (rank.abs_diff(anchor), key));
        }
        let mut counts = [0; Tier::ALL.len()];
        let mut planned = [None::<PageSpec>; Tier::ALL.len()];
        let mut allocated = 0;
        let mut keep = 0;
        for (_, _, cell) in &cells {
            let t = cell.tier as usize;
            let next = specs[t].unwrap().for_cells(counts[t] + 1).unwrap();
            let bytes = allocated + next.bytes() - planned[t].map_or(0, PageSpec::bytes);
            if bytes > target { break; }
            counts[t] += 1;
            allocated = bytes;
            planned[t] = Some(next);
            keep += 1;
        }
        cells.truncate(keep);
        let mut copies = None;
        let mut retired = Vec::new();
        self.landed.clear();
        for tier in Tier::ALL {
            let t = tier as usize;
            let Some(mut old) = self.pages[t].take() else { continue; };
            let page = lock(&old.store);
            let Some(next) = planned[t] else {
                retired.push(page.texture().clone());
                continue;
            };
            let survivors = cells.iter().filter(|(_, _, cell)| cell.tier == tier);
            if next.bytes() == page.spec.bytes() {
                drop(page);
                old.basis = 0;
                for &(_, key, cell) in survivors { self.landed.insert(key, cell); }
                self.pages[t] = Some(old);
                continue;
            }
            retired.push(page.texture().clone());
            if next.bytes() > spare { continue; } // the active view has first claim on this headroom
            spare -= next.bytes();
            let mut fresh = PageStore::from_spec(device, next);
            let encoder = copies.get_or_insert_with(|| falcon_gpu::submits::encoder(device,
                &wgpu::CommandEncoderDescriptor { label: Some("compact parked roll pages") }));
            for &(rank, key, cell) in survivors {
                let reservation = fresh.slots.reserve(cell.reservation.key, rank as u64).expect("sized for these cells");
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: page.texture(), mip_level: 0, origin: page.spec.origin(cell.reservation.index), aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: fresh.texture(), mip_level: 0, origin: next.origin(reservation.index), aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: cell.size[0], height: cell.size[1], depth_or_array_layers: 1 });
                self.landed.insert(key, Landed { reservation, ..cell });
            }
            let binding = self.renderer.as_ref().unwrap().bind_pages(fresh.view());
            self.pages[t] = Some(Pages { bytes: next.bytes(), store: Arc::new(Mutex::new(fresh)), binding, tier, basis: 0 });
        }
        if let Some(encoder) = copies { falcon_gpu::submits::note(); queue.submit([encoder.finish()]); }
        // An old worker request may still reference the allocation until it receives ReleasePages.
        // All surviving copies have been submitted. No old-epoch batch can be encoded again.
        for texture in retired { texture.destroy(); }
        self.store += 1;
        self.version += 1;
    }

    fn say_once(&mut self, what: String) {
        if !std::mem::replace(&mut self.said, true) {
            crate::support::log_event(&what);
        }
    }

    /// The draw owns the reservations for this view before it publishes the request.
    /// A returning tile copies exact display pixels before the pass samples the page.
    fn reserve_view(&mut self, snapshot: &RollSnapshot, asked: &Asked, demand: &[Demand], colour: (Gamut, u64),
        device: &wgpu::Device, queue: &wgpu::Queue, previous: &[Option<Arc<Mutex<PageStore>>>; Tier::ALL.len()],
        return_frame: Option<&mut ReturnFrame>) -> (HashMap<SlotKey, Reservation>, HashSet<SlotKey>) {
        let previous_live: HashSet<_> = self.landed.iter().filter(|(_, l)| previous[l.tier as usize].as_ref()
            .is_some_and(|p| lock(p).slots.is_current(l.reservation))).map(|(&key, _)| key).collect();
        let mut reservations = HashMap::new();
        for p in self.pages.iter_mut().flatten() {
            let mut store = lock(&p.store);
            if self.asked.as_ref().is_some_and(|a| a.revision != asked.revision) {
                store.slots.reorder(|k| snapshot.item_for(PhotoKey { folder: k.folder, row: k.row }).map(|r| r as u64));
            }
            if self.asked.as_ref().is_some_and(|a| a.colour_key != asked.colour_key || a.gamut != asked.gamut) {
                store.slots.reorder(|_| None);
            }
            let requests = || demand.iter().filter(|d| d.tier == p.tier);
            // One photo has one current destination, even after a card-cover promotion.
            // Within that class a frame keeps its slot, even if its pixels become soft.
            for d in demand {
                if d.tier != p.tier {
                    store.slots.forget(d.slot());
                }
            }
            store.slots.set_view(&requests().filter(|d| d.visible).map(|d| (d.slot(), d.rank as u64)).collect::<Vec<_>>());
            for d in requests() {
                if let Some(r) = store.slots.reserve(d.slot(), d.rank as u64) {
                    reservations.insert(d.slot(), r);
                }
            }
        }
        let mut restored = HashSet::new();
        let mut hits = Vec::new();
        let mut copies = None;
        {
            let mut store = lock(&self.kept);
            for d in demand.iter().filter(|d| d.visible) {
                let key = d.key;
                let slot = d.slot();
                let Some(&r) = reservations.get(&slot) else {continue};
                let cache_key = kept::Key::new(snapshot, key, d.tier, d.size, colour.0, colour.1, &self.changes);
                let live = self.landed.get(&key).copied().filter(|l| l.reservation == r);
                let best = store.best(&cache_key, d.size, asked.card, true);
                if live.is_some_and(|l| l.state_for(d.size, asked.card, d.tier) == State::Sharp) {
                    restored.insert(slot);
                    continue;
                }
                let old = self.landed.get(&key).copied().filter(|old|
                    self.requested.get(&key).is_some_and(|source| source.compatible(cache_key))
                        && previous_live.contains(&key)
                        && old.size.iter().all(|&n| n <= d.tier.side()));
                // A smaller RAM preview must not hide better pixels still resident on the GPU.
                let best = best.filter(|(_, state, image)| *state == State::Sharp || old.is_none_or(|old|
                    old.state_for(d.size, asked.card, d.tier) != State::Sharp
                        && u64::from(image.width) * u64::from(image.height) >= u64::from(old.size[0]) * u64::from(old.size[1])));
                if let Some((source, state, image)) = best {
                    if state == State::Sharp { restored.insert(slot); }
                    if store.first_upload(&source, r) { continue; }
                    if live.is_none_or(|l| l.size != [image.width, image.height] || upload_quality(l.state) != upload_quality(state)) {
                        let retained = store.state(&source).unwrap_or(State::Soft);
                        let base_before_upgrade = source.class() == Tier::Medium && d.tier != Tier::Medium && retained == State::Sharp;
                        let prepared = store.return_pixels(image.serial);
                        hits.push(RamHit { key, reservation: r, state, image, tier: d.tier, base_before_upgrade, prepared });
                    }
                } else if let Some(old) = old {
                    // RAM pressure may have released the retained copy while these pixels are
                    // still on the card. Preserve that first frame across atlas replacement too.
                    let Some(source) = &previous[old.tier as usize] else { continue };
                    let source = lock(source);
                    if old.reservation != r {
                        let target = lock(&self.pages[d.tier as usize].as_ref().unwrap().store);
                        let encoder = copies.get_or_insert_with(|| falcon_gpu::submits::encoder(device,
                            &wgpu::CommandEncoderDescriptor { label: Some("roll class restore") }));
                        encoder.copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo { texture: source.texture(), mip_level: 0, origin: source.spec.origin(old.reservation.index), aspect: wgpu::TextureAspect::All },
                            wgpu::TexelCopyTextureInfo { texture: target.texture(), mip_level: 0, origin: target.spec.origin(r.index), aspect: wgpu::TextureAspect::All },
                            wgpu::Extent3d { width: old.size[0], height: old.size[1], depth_or_array_layers: 1 });
                    }
                    self.landed.insert(key, Landed { reservation: r, tier: d.tier,
                        base_before_upgrade: old.base_before_upgrade || (old.tier == Tier::Medium && old.state == State::Sharp), ..old });
                    if old.state_for(d.size, asked.card, d.tier) == State::Sharp { restored.insert(slot); }
                    self.version += 1;
                }
            }
        }
        if let Some(encoder) = copies { falcon_gpu::submits::note(); queue.submit([encoder.finish()]); }
        if hits.is_empty() { return (reservations, restored); }
        let missing: Vec<_> = hits.iter().filter(|hit| hit.ready().is_none()).collect();
        if let Some(frame) = return_frame {
            frame.prepared = hits.iter().filter(|hit| hit.prepared.is_some()).count();
            frame.unpacked = missing.len();
        }
        #[cfg(test)]
        { self.frame_inflations += missing.len(); }
        let mut expanded = Vec::new();
        if !missing.is_empty() {
            let lanes = crate::read_scheduler::cpu_width(asked.mode, std::thread::available_parallelism().map_or(1, |n| n.get()));
            expanded = map_pixels(&missing, lanes, |hit| hit.image.rgba());
        }
        let mut expanded = expanded.into_iter();
        for hit in hits {
            let RamHit { key, reservation, state, image, tier, base_before_upgrade, .. } = &hit;
            let fallback;
            let pixels = if let Some(pixels) = hit.ready() { pixels } else {
                fallback = expanded.next().expect("one expansion for each packed hit");
                &fallback
            };
            let (texture,spec) = {
                let store = lock(&self.pages[*tier as usize].as_ref().unwrap().store);
                (store.texture().clone(), store.spec)
            };
            let size = [image.width, image.height];
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
                pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: Some(size[1]) },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            self.landed.insert(*key, Landed { retained: image.serial, reservation: *reservation, state: *state, size,
                tier: *tier, terminal: image.terminal, base_before_upgrade: *base_before_upgrade });
            self.version += 1;
        }
        (reservations, restored)
    }

    fn class_demand(&self, snapshot: &RollSnapshot, demand: &mut [Demand], colour: (Gamut, u64)) {
        let fill = snapshot.card_groups().is_some();
        let mut store = lock(&self.kept);
        for d in demand {
            if d.tier == Tier::Medium { continue; }
            let key = kept::Key::new(snapshot, d.key, d.tier, d.size, colour.0, colour.1, &self.changes);
            let pending = self.requested.get(&d.key).filter(|old| old.compatible(key)).map(|old| old.class());
            let retained = store.best(&key, d.size, fill, false);
            let live = self.landed.get(&d.key).filter(|_| self.requested.get(&d.key).is_some_and(|old| old.compatible(key)))
                .filter(|l| self.pages[l.tier as usize].as_ref().is_some_and(|p| lock(&p.store).slots.is_current(l.reservation)));
            if let Some((source, State::Sharp, image)) = &retained {
                if source.class() == Tier::Medium || image.width.max(image.height) > crate::THUMB_DIM {
                    d.tier = tier_for(f64::from(image.width), f64::from(image.height));
                }
                if let Some(old) = pending.filter(|old| old.side() > d.tier.side()) { d.tier = old; }
                continue;
            }
            if let Some(live) = live.filter(|l| l.state_for(d.size, fill, d.tier) == State::Sharp) {
                if live.tier == Tier::Medium || live.size[0].max(live.size[1]) > crate::THUMB_DIM {
                    d.tier = tier_for(f64::from(live.size[0]), f64::from(live.size[1]));
                }
                if let Some(old) = pending.filter(|old| old.side() > d.tier.side()) { d.tier = old; }
                continue;
            }
            let image = retained.as_ref().map(|hit| [hit.2.width, hit.2.height]).or_else(|| live.map(|l| l.size));
            if let Some(image) = image.filter(|s| !s.contains(&0)) {
                let long = f64::from(falcon_decode::roll_thumb::fitted_long(image, d.size, fill));
                d.tier = tier_for(long.max(f64::from(crate::THUMB_DIM + 1)), long);
            }
            if let Some(old) = self.requested.get(&d.key).filter(|old| old.compatible(key)) {
                // Keep room for the existing request. The worker checks whether that read
                // still covers this destination before reusing it.
                if old.class().side() > d.tier.side() { d.tier = old.class(); }
            }
        }
    }

    fn needs_class(&self, snapshot: &RollSnapshot, visible: &Range<usize>, sizes: &[(Tier, [u32; 2])], card: bool) -> bool {
        // A base-size destination never requests a sharper class on account of its crop.
        if sizes.iter().all(|(tier, _)| *tier == Tier::Medium) { return false; }
        #[cfg(test)]
        self.class_scans.set(self.class_scans.get() + 1);
        self.landed.iter().any(|(key, l)| {
            let Some(class) = self.requested.get(key).map(|k| k.class()) else { return false };
            l.state == State::Sharp && !l.terminal && class != Tier::HighDpi
                && snapshot.item_for(*key).filter(|rank| visible.contains(rank)).is_some_and(|rank| {
                let part = snapshot.card_groups().and_then(|groups| groups.groups[rank].covers.iter().position(|cover| cover == key)).unwrap_or(0);
                sizes.get(part).is_some_and(|(tier, destination)| *tier != Tier::Medium
                    && falcon_decode::roll_thumb::fitted_long(l.size, *destination, card) > class.side())
            })
        })
    }

    /// One frame, in `BeforeRendering`, with no bands (the rows that draw a bare picture; the app draws through
    /// [`Picture::draw_rims`]). See the module's top for what it may and may not do.
    #[cfg(test)]
    pub(crate) fn draw(&mut self, app: &MainWindow, device: &wgpu::Device, queue: &wgpu::Queue, gpu_instance: &wgpu::Instance, snapshot: &Arc<RollSnapshot>, v: View, current: Option<PhotoKey>, hot: Option<PhotoKey>, colour: (Gamut, u64), returns: &mut Vec<UploadWork>) {
        self.draw_rims(app, device, queue, gpu_instance, snapshot, v, current, hot, colour, returns, &Rims::default(), None);
    }
    /// [`Picture::draw`] with the chosen photos and the window's Ctrl and Shift previews (`RollView::render`).
    pub(crate) fn draw_rims(&mut self, app: &MainWindow, device: &wgpu::Device, queue: &wgpu::Queue, gpu_instance: &wgpu::Instance, snapshot: &Arc<RollSnapshot>, v: View, current: Option<PhotoKey>, hot: Option<PhotoKey>, colour: (Gamut, u64), returns: &mut Vec<UploadWork>, rims: &Rims<'_>, before_allocation: Option<&dyn Fn(u64, u64)>) {
        #[cfg(test)]
        mark("start");
        let mut return_frame = (self.returning && crate::support::diagnostic_logging_enabled())
            .then(|| (Instant::now(), ReturnFrame::default()));
        let changes = std::mem::take(&mut lock(&self.inbox).changes);
        for (key, old) in changes {
            if self.changes.get(&key).copied().unwrap_or_default().generation == old.generation { self.invalidate(key, true); }
        }
        if self.renderer.is_none() { self.renderer = Some(crate::first_use::take_roll(device)); }
        let size = [(v.width * v.scale).round() as u32, ((v.height + v.reach) * v.scale).round() as u32];
        if size.contains(&0) {
            return;
        }
        let mut new_output = if self.target.as_ref().is_none_or(|t| [t.width(), t.height()] != size)
            && size.iter().all(|&n| n <= device.limits().max_texture_dimension_2d) {
            u64::from(size[0]) * u64::from(size[1]) * 4
        } else { 0 };
        // The picture starts `reach` above the viewing row: the rows under the title bar's band are rows of this one
        // range, drawn and asked for like the rows in view.
        let top = v.pos - TOP_PAD - v.reach;
        let rows = snapshot.layout.rows_in(top..top + v.reach + v.height);
        let visible = visible_ranks(&rows);
        if snapshot.item_count() == 0 {
            self.meter = Some(MeterWindow::default()); // an empty list: nothing above, nothing below
        }
        let year = snapshot.cut == Cut::Timeline(crate::roll_model::TimelineLevel::Years);
        let mut sizes = Vec::new();
        if let Some(cell) = snapshot.layout.tile_rect(visible.start).filter(|_| !visible.is_empty()) {
            let (w, h) = (cell.w * v.scale, cell.h * v.scale);
            let card = snapshot.card_groups().is_some();
            sizes = picture_sizes([w, h], year, v.scale, snapshot.layout.base_thumbnail_size());
            let mut asked = Asked { card, gamut: colour.0.to_i32(), edits: self.edits, revision: snapshot.revision, visible: visible.clone(), device_size: [w.ceil() as u32, h.ceil() as u32], store: self.store, colour_key: colour.1, mode: crate::support::mode_from_settings(app.get_mode_in_effect()) };
            // A newly learned source shape can require a larger card-cover class. It is the
            // actual crop coverage, rather than another geometry event, that triggers that ask.
            if self.asked.as_ref() != Some(&asked) || self.needs_class(snapshot, &visible, &sizes, card) {
                // Let any unfinished work stop, then use the pixels already prepared for this draw.
                let arrived = self.jump_target.as_mut().is_some_and(|target| target.overlaps(&visible) && target.cancel());
                let capacity = visible.len().saturating_mul(falcon_gpu::roll_pages::SCREEN_COPIES as usize);
                let window = crate::roll_thumbs::window(snapshot.item_count(), &visible, capacity);
                let mut demand = picture_demand(snapshot, &visible, &sizes, window);
                self.class_demand(snapshot, &mut demand, colour);
                let previous = self.pages.each_ref().map(|p| p.as_ref().map(|p| p.store.clone()));
                let mut counts = [0; Tier::ALL.len()];
                for d in demand.iter().filter(|d| d.visible) { counts[d.tier as usize] += 1; }
                if counts.iter().all(|&count| count == 0) {
                    // Cloud-only calendar groups have no cover jobs, but still draw their card.
                    counts[sizes[0].0 as usize] = visible.len() as u32;
                }
                let replacements = Tier::ALL.map(|tier| {
                    let at = tier as usize;
                    (counts[at] != 0 && self.pages[at].as_ref().is_none_or(|page| counts[at] > page.basis))
                        .then(|| PageSpec::for_view(tier, counts[at], &device.limits()))
                });
                let pages: u64 = replacements.iter().flatten().filter_map(|plan| plan.as_ref().ok()).map(|s| s.bytes()).sum();
                let needed = pages + std::mem::take(&mut new_output);
                if let Some(announce) = before_allocation.filter(|_| needed != 0) {
                    announce(needed, self.parked_bytes().0);
                }
                for (tier, plan) in Tier::ALL.into_iter().zip(replacements) {
                    let count = counts[tier as usize];
                    let page = &mut self.pages[tier as usize];
                    if count == 0 {
                        if page.take().is_some() { self.store += 1; }
                    } else if let Some(plan) = plan {
                        let making = Instant::now();
                        match plan {
                            Ok(spec) => {
                                let store = PageStore::from_spec(device, spec);
                                crate::first_use::note_page_array(making.elapsed());
                                let binding = match &self.badges {
                                    Some(glyphs) => self.renderer.as_ref().expect("made at the draw's start").bind_pages_with_glyphs(store.view(), glyphs),
                                    None => self.renderer.as_ref().expect("made at the draw's start").bind_pages(store.view()),
                                };
                                *page = Some(Pages { bytes: store.spec.bytes(), store: Arc::new(Mutex::new(store)), binding, tier, basis: count });
                                self.store += 1;
                                self.version += 1;
                            }
                            Err(e) => self.say_once(format!("library: the roll's pages could not be made: {e:#}")),
                        }
                    }
                }
                // Prefetch shares the pages needed by the visible set. It does not allocate
                // another screen merely because a nearby retained photo has a different class.
                self.refused_pages.clear();
                demand.retain(|d| {
                    let has_page = self.pages[d.tier as usize].is_some();
                    if !has_page && d.visible { self.refused_pages.insert(d.key); }
                    has_page
                });
                asked.store = self.store;
                // With no page nothing is kept: the cache bar has nothing above and nothing below.
                self.meter = Some(MeterWindow::default());
                if let Some(p) = self.pages.iter().flatten().next() {
                    let primary = lock(&p.store).spec;
                    let (reservations, restored) = self.reserve_view(
                        snapshot, &asked, &demand, colour, device, queue, &previous,
                        return_frame.as_mut().map(|(_, counts)| counts),
                    );
                    // The cache bar counts the pictures of this window outside the screen that still hold their place in
                    // the pages after the whole pass (`Picture::cache_meter`): a request the pages have no place for waits
                    // and is not kept, and a later request of the pass can take an earlier one's slot (the map keeps both).
                    let pages = &self.pages;
                    let held = |tier: Tier, r: Reservation| pages[tier as usize].as_ref().is_some_and(|p| lock(&p.store).slots.is_current(r));
                    let window = MeterWindow::of(snapshot, &visible, &sizes, card, &demand, &reservations, held);
                    self.meter = Some(window);
                    self.requested = demand.iter().map(|d| (d.key, kept::Key::new(snapshot, d.key, d.tier, d.size, colour.0, colour.1, &self.changes))).collect();
                    let _ = self.asks.send(Event::Ask(Ask {
                        epoch: lock(&self.inbox).epoch,
                        verify_files: self.validate_files, reservations, restored, changes: self.changes.clone(),
                        snapshot: snapshot.clone(), visible: visible.clone(), device_size: asked.device_size,
                        pages: self.pages.each_ref().map(|p| p.as_ref().map(|p| p.store.clone())),
                        demand, primary, output: colour.0, colour_key: colour.1, mode: asked.mode,
                    }));
                    if app.get_library_mounted() { self.update_jump(app, snapshot, v, &visible, capacity, colour); }
                }
                if arrived { let _ = self.asks.send(Event::JumpScreen(None)); }
                self.asked = Some(asked);
                self.rebuild_pages = 0;
            } else if self.drawn.is_some_and(|drawn| drawn.top != top)
                && visible.start > 0 && visible.end < snapshot.item_count()
                && nearby_up_landing(v).is_some_and(|pos| {
                    self.jump_target.as_ref().is_none_or(|target| target.view.pos != pos)
                })
                && app.get_library_mounted()
            {
                // Passing a heading can enable Up while the same rows stay in view.
                let capacity = visible.len().saturating_mul(falcon_gpu::roll_pages::SCREEN_COPIES as usize);
                self.update_jump(app, snapshot, v, &visible, capacity, colour);
            }
        }
        if std::mem::take(&mut self.returning) {
            self.return_screen = None;
            let _ = self.asks.send(Event::ReturnScreen(None));
        }
        #[cfg(test)]
        mark("the tiles asked for and the page arrays made");
        let now = outline::now();
        use slint::ComponentHandle;
        let duration = app.global::<crate::ui::Theme>().get_anim().max(0) as u64;
        let representative = |key: PhotoKey| snapshot.photo_for_item(snapshot.item_for(key)?);
        // THE BANDS (`roll_frames.rs`): `GridThumb`'s facts for each tile in the picture, worked out again only when one
        // of them, or a fade, moved. The current photo's accent line yields while the rim shows on it (`frame-c`).
        let cards = snapshot.card_groups().is_some();
        let tokens = frames::Tokens::theme(app);
        let facts = |key: PhotoKey| frames::Facts {
            chosen: rims.choice.is_some_and(|c| c.contains(snapshot, key)),
            current: current == Some(key), hot: hot == Some(key), ctrl: rims.ctrl, shift: rims.shift,
            rejected: snapshot.folders.get(&key.folder).is_some_and(|n| n.record.marks(key.row as usize) & 16 != 0),
        };
        if !cards {
            let sig: LookSig = (rims.choice.map_or(0, |c| c.revision()), current, hot, rims.ctrl, rims.shift, snapshot.revision, visible.clone(), self.marks_rev, app.get_glass_on());
            if self.look_sig.as_ref() != Some(&sig) || self.frames.pending() {
                self.look_sig = Some(sig);
                let keys: Vec<PhotoKey> = snapshot.order.photos.get(visible.clone()).unwrap_or_default().to_vec();
                let changes = self.frames.update(&keys, |key| frames::look(facts(key), &tokens), hot, now, duration);
                if self.frames.pending() { i_slint_core::animations::animation_tick(); }
                for (key, drawn) in changes {
                    let Some(&rank) = snapshot.order.ranks.get(&key).filter(|rank| self.visible.contains(rank)) else { continue };
                    let offset = rank - self.visible.start;
                    let Some(instance) = self.instances.get_mut(offset) else { continue };
                    let mut next = *instance;
                    drawn.put(&mut next);
                    if next.band != instance.band || next.edge != instance.edge || next.glows != instance.glows {
                        // a glow reaches past the cell: the whole picture
                        if next.edge[2] != instance.edge[2] || (next.glows ^ instance.glows) & 1 != 0 { self.drawn = None; }
                        *instance = next;
                        self.changed_cells.insert(offset);
                    }
                }
            }
        }
        let current = if cards { current } else { current.filter(|&key| !facts(key).sel_vis()) };
        let outline_changes = self.outline.update(current.and_then(representative), snapshot, &visible, hot.and_then(representative), now, duration);
        if self.outline.pending() { i_slint_core::animations::animation_tick(); }
        // The hovered tile's marks go to the overlay and come back when the hover ends: its one instance, no layout.
        let hidden = hot.filter(|_| snapshot.card_groups().is_none());
        if hidden != self.hidden {
            for (key, show) in [(self.hidden, true), (hidden, false)] {
                let Some(key) = key else { continue };
                let Some(&rank) = snapshot.order.ranks.get(&key).filter(|rank| self.visible.contains(rank)) else { continue };
                let offset = rank - self.visible.start;
                let Some(node) = snapshot.folders.get(&key.folder) else { continue };
                let marks = if show { u32::from(node.record.marks(key.row as usize)) } else { 0 };
                if let Some(instance) = self.instances.get_mut(offset).filter(|i| i.kind == 0 && i.marks != marks) {
                    instance.marks = marks;
                    self.changed_cells.insert(offset);
                }
            }
            self.hidden = hidden;
        }
        for (key, alpha) in outline_changes {
            if snapshot.card_groups().is_some() {
                self.drawn = None; // all partitions of a card share its perimeter
            } else if let Some(rank) = snapshot.order.ranks.get(&key).filter(|rank| self.visible.contains(rank)) {
                let offset = rank - self.visible.start;
                if let Some(instance) = self.instances.get_mut(offset) {
                    if instance.outline_opacity != alpha {
                        instance.current = u32::from(alpha > 0.0);
                        instance.outline_opacity = alpha;
                        self.changed_cells.insert(offset);
                    }
                }
            }
        }
        let mut ready = {
            let mut inbox = lock(&self.inbox);
            self.pictureless.extend(inbox.pictureless.drain(..));
            self.cloud_only.extend(inbox.cloud_only.drain(..));
            std::mem::take(&mut inbox.ready)
        };
        // Even if both uploads completed before the compositor ran, present the first
        // available base for one frame. An ordinary small preview may be overtaken by
        // the completed 256 px picture without imposing that delay on the whole screen.
        if ready.len() > 1 {
            let mut previews = HashSet::new();
            if let Some(split) = ready.iter().position(|batch| {
                if batch.cells.iter().any(|(key, _)| previews.contains(key)) { return true; }
                previews.extend(batch.cells.iter().filter(|(_, l)| l.base_before_upgrade).map(|(key, _)| *key));
                false
            }) {
                let mut remaining = ready.split_off(split);
                let mut inbox = lock(&self.inbox);
                remaining.append(&mut inbox.ready);
                inbox.ready = remaining;
                drop(inbox);
                self.wake.notify();
            }
        }
        // THE BLUE GLOW ON NEW PHOTOS (`roll_new_glow.rs`): the NEW photos drawn for the first time with their picture
        // (landed, or landing in this frame) or with their last empty tile (no picture will come) begin their glows.
        // While one is alive in the picture the whole picture is drawn again at every frame (a glow reaches past its
        // cell, as a fading selection glow does: `frames::with_new` over each tile's band at the rebuild below), and
        // once more when the last has ended; then nothing asks.
        let in_view: &[PhotoKey] = if cards { &[] } else { snapshot.order.photos.get(visible.clone()).unwrap_or_default() };
        let drawn_whole = |key: PhotoKey| self.landed.get(&key).is_some_and(|l| l.state != State::Empty)
            || ready.iter().any(|batch| batch.cells.iter().any(|(k, _)| *k == key))
            || self.pictureless.contains(&key);
        let glowing = self.glows.frame(snapshot, rims.marks, in_view, drawn_whole, now);
        if glowing { i_slint_core::animations::animation_tick(); }
        if glowing || self.glow_drawn { self.drawn = None; }
        self.glow_drawn = glowing;
        let palette = badges::Palette::theme(app);
        let accent = rgba(palette.accent);
        let fill = cell_fill(app);
        let badge_key = BadgeKey {
            scale: v.scale as f32,
            glass: app.get_glass_on(),
            colour: colour.1,
            palette,
        };
        let same = |version| Drawn {
            revision: snapshot.revision,
            top,
            size,
            scale: v.scale,
            version,
            cell_fill: fill,
            badge_key,
        };
        let same_picture = self.drawn == Some(same(self.version))
            && (ready.is_empty() || snapshot.card_groups().is_none());
        if same_picture && ready.is_empty() && self.changed_cells.is_empty() {
            if let Some((started, counts)) = return_frame {
                counts.log(started);
            }
            return; // the picture in the texture is this frame's
        }
        #[cfg(test)]
        mark("the bands, rims and glows worked out");
        // An empty roll or a resize with unchanged tile demand can need only the output texture.
        if let Some(announce) = before_allocation.filter(|_| new_output != 0) {
            announce(new_output, self.parked_bytes().0);
        }
        let mut enc = falcon_gpu::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("roll frame") });
        let mut instances = std::mem::take(&mut self.instances);
        let mut patches = Vec::new();
        let mut marked = false;
        if !ready.is_empty() {
            self.version += 1;
        }
        let Self { pages, landed, .. } = self;
        for batch in &ready {
            batch.batch.encode(&mut enc, |i| {
                let (key, cell) = batch.cells[i];
                let Some(page) = &pages[cell.tier as usize] else { return false };
                if !lock(&page.store).slots.is_current(cell.reservation) { return false; }
                if landed.get(&key).is_some_and(|old| old.reservation == cell.reservation
                    && ((old.state == State::Sharp && cell.state != State::Sharp)
                        || (upload_quality(old.state) == upload_quality(cell.state) && u64::from(old.size[0]) * u64::from(old.size[1])
                            >= u64::from(cell.size[0]) * u64::from(cell.size[1])))) { return false; }
                landed.insert(key, cell);
                // A tile arrival changes only its own pixels. Keep all the already-sharp
                // tiles in the render target while a stationary screen fills.
                if same_picture {
                    if let Some(&rank) = snapshot.order.ranks.get(&key).filter(|rank| visible.contains(rank)) {
                        let offset = rank - visible.start;
                        set_tile_image(&mut instances[offset], cell, page, sizes[0].0);
                        self.changed_cells.insert(offset);
                    }
                }
                true
            });
        }
        if same_picture {
            patches.extend(self.changed_cells.iter().map(|&at| instances[at]));
            marked = patches.iter().any(|i| i.marks != 0 || i.date_state != 0);
        } else if pages.iter().any(Option::is_some) {
            instances.clear();
            if landed.len() > 2 * pages.iter().flatten().map(|p| lock(&p.store).slots.capacity()).sum::<usize>() + 64 {
                landed.retain(|_, l| pages.iter().flatten().any(|p| lock(&p.store).slots.is_current(l.reservation)));
            }
            for row in &rows {
                for rank in row.ranks.clone() {
                    let (Some(r), Some(key)) = (snapshot.layout.tile_rect(rank), snapshot.photo_for_item(rank)) else { continue };
                    let cell = snapped_cell(r, top, v.scale);
                    if let Some(groups) = snapshot.card_groups() {
                        let group = &groups.groups[rank];
                        let alpha = self.outline.value(key, now);
                        let parts = year_card_parts([cell[2], cell[3]], v.scale as f32);
                        let whole = [0., 0., cell[2], cell[3]];
                        let cloud = group.only_cloud;
                        marked |= cloud;
                        for (at, _) in sizes.iter().enumerate() {
                            if cloud && at > 0 { break; }
                            let part = &parts[at];
                            let (photo, clip) = if year && !cloud { (part.photo, part.clip) } else { (whole, whole) };
                            let l = group.covers.get(at).and_then(|key| landed.get(key));
                            let tier = l.map(|l| l.tier).unwrap_or_else(|| pages.iter().flatten().next().unwrap().tier);
                            let mut instance = Instance { cell, photo, clip, tier: tier as u32,
                                kind: if year { YEAR_CARD } else { MONTH_CARD }, current: u32::from(alpha > 0.0),
                                outline_opacity: alpha, date_state: if cloud { 2 } else { 0 }, ..Default::default() };
                            if let (Some(l), Some(p)) = (l, &pages[tier as usize]) {
                                let store = lock(&p.store);
                                if let Some(uv) = store.image_uv(l.reservation, l.size) {
                                    instance.uv = cover_uv(uv, l.size, [photo[2], photo[3]]);
                                    instance.state = l.draw_state([photo[2].ceil() as u32, photo[3].ceil() as u32], true, sizes[at].0);
                                    instance.layer = store.spec.origin(l.reservation.index).z;
                                }
                            }
                            instances.push(instance);
                        }
                        continue;
                    }
                    let Some(p) = landed.get(&key).and_then(|l| pages[l.tier as usize].as_ref()).or_else(|| pages.iter().flatten().next()) else { continue };
                    let marks = if self.hidden == Some(key) { 0 } else { u32::from(snapshot.folders[&key.folder].record.marks(key.row as usize)) };
                    let date_state = if matches!(snapshot.cut, Cut::Timeline(_)) {
                        match snapshot.tile_date_state(key) {
                            Some(TileDateState::FileDate) => 1,
                            Some(TileDateState::Cloud) => 2,
                            _ => 0,
                        }
                    } else { 0 };
                    marked |= marks != 0 || date_state != 0;
                    let alpha = self.outline.value(key, now);
                    let mut instance = Instance { cell, marks, date_state, tier: p.tier as u32, current: u32::from(alpha > 0.0), outline_opacity: alpha, ..Instance::default() };
                    let mut band = self.frames.value(key, now);
                    if let Some(glow) = self.glows.glow(key, now) { band = frames::with_new(band, facts(key), glow, &tokens); }
                    band.put(&mut instance);
                    if let Some(&l) = landed.get(&key) { set_tile_image(&mut instance, l, p, sizes[0].0); }
                    instances.push(instance);
                }
            }
        } else {
            instances.clear();
        }
        PICTURE_WORK.with(|n| n.set(n.get() + if same_picture { patches.len() } else { instances.len() }));
        if marked && self.badge_key != Some(badge_key) {
            // A scale, look or display-colour change replaces only the badge binding.
            // Remember an unsuccessful attempt too, so a refused page cannot retry every frame.
            self.badge_key = Some(badge_key);
            #[cfg(test)] { self.badge_builds += 1; }
            self.badges = match badges::make(app, gpu_instance, device, queue, badge_key.scale, palette) {
                Ok(page) => Some(page),
                Err(e) => {
                    self.say_once(format!("library: the roll's badge page could not be drawn: {e}"));
                    None
                }
            };
            for p in self.pages.iter_mut().flatten() {
                let view = lock(&p.store).view().clone();
                p.binding = match &self.badges {
                    Some(page) => self.renderer.as_ref().expect("made at the draw's start").bind_pages_with_glyphs(&view, page),
                    None => self.renderer.as_ref().expect("made at the draw's start").bind_pages(&view),
                };
            }
        }
        let mut bound: [Option<&PageBinding>; Tier::ALL.len()] = [None; Tier::ALL.len()];
        for p in self.pages.iter().flatten() {
            bound[p.tier as usize] = Some(&p.binding);
        }
        #[cfg(test)]
        mark("the landed thumbnails placed and the tiles' list built");
        let style = Style { scale: v.scale as f32, cell_fill: fill, accent, glow_new: tokens.glow_new };
        let drawn = if same_picture {
            self.renderer.as_mut().expect("made at the draw's start").redraw_cells(queue, &mut enc, size, style, &patches, bound)
        } else {
            self.renderer.as_mut().expect("made at the draw's start").encode(queue, &mut enc, size, style, &falcon_gpu::roll::with_glows(&mut instances, v.scale as f32), bound)
        }.cloned();
        falcon_gpu::submits::note(); // the glass log's submit count
        #[cfg(test)] { self.draws += 1; }
        queue.submit([enc.finish()]);
        #[cfg(test)]
        mark("the roll's pass encoded and handed to the card");
        if !ready.is_empty() { let _ = self.asks.send(Event::Capacity); }
        let had_ready = !ready.is_empty();
        for p in ready {
            if let Err(w) = (self.upload)(give_back(p.batch, self.asks.clone())) {
                returns.push(w);
            }
        }
        (self.instances, self.visible) = (instances, visible);
        match drawn {
            Ok(texture) => {
                self.changed_cells.clear();
                self.drawn = Some(same(self.version));
                self.presented = Some(Presented { snapshot: snapshot.clone(), top, scale: v.scale });
                if self.shown != size {
                    match slint::Image::try_from(texture.clone()) {
                        Ok(image) => {
                            app.set_roll_picture(image);
                            self.shown = size;
                        }
                        Err(e) => self.say_once(format!("library: the window refused the roll's picture: {e}")),
                    }
                }
                self.target = Some(texture);
            }
            Err(e) => {
                self.presented = None; // `instances` now describe a picture that never reached the window
                self.say_once(format!("library: the roll's picture could not be drawn: {e:#}"));
            }
        }
        if let Some((started, counts)) = return_frame {
            counts.log(started);
        }
        // The last upload may be the last external event. If it reveals that a crop needs
        // another class, request the follow-up frame now rather than waiting for user input.
        if had_ready && self.needs_class(snapshot, &self.visible, &sizes, snapshot.card_groups().is_some()) {
            self.wake.notify();
        }
    }
}


// Test-only (`roll_first_use_tests.rs`, the timing row): the moments one `draw_rims` passed, for the split of the
// Library's first picture.
#[cfg(test)]
thread_local! {
    pub(crate) static DRAW_MARKS: std::cell::RefCell<Vec<(&'static str, Instant)>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(test)]
fn mark(what: &'static str) {
    DRAW_MARKS.with(|m| m.borrow_mut().push((what, Instant::now())));
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.wake.mounted(false);
        lock(&self.inbox).closed = true;
        let _ = self.asks.send(Event::Stop);
        // LAG4: the renderer waits for the window's next session (its pipelines are not compiled again).
        if let Some(renderer) = self.renderer.take() { crate::first_use::keep_roll(renderer); }
    }
}

#[cfg(test)]
#[path = "roll_cache_lifecycle_tests.rs"]
mod cache_tests;
#[cfg(test)]
#[path = "roll_picture_measurement.rs"]
mod measurement;

/// The chosen photos and the window's previews, for the bands (`RollView::render`; none for the rows that draw a bare
/// picture).
#[derive(Default)]
pub(crate) struct Rims<'a> {
    pub(crate) choice: Option<&'a crate::roll_view::choice::Choice>,
    /// The window's `sel-ctrl-preview` (Ctrl held, gestures live).
    pub(crate) ctrl: bool,
    /// The window's `sel-preview` (Shift held, gestures live).
    pub(crate) shift: bool,
    /// The photos marked NEW (the session model's), for the blue glow on new photos.
    pub(crate) marks: Option<&'a crate::roll_model::arrivals::NewMarks>,
}
/// What the bands are worked out from: the choice's revision, the current and the hovered photo, the two previews, the
/// snapshot, the tiles in the picture, the marks and the look.
type LookSig = (u64, Option<PhotoKey>, Option<PhotoKey>, bool, bool, u64, Range<usize>, u64, bool);
fn cell_fill(app: &MainWindow) -> [f32; 4] {
    use slint::ComponentHandle;
    if app.get_glass_on() {
        [0.0, 0.0, 0.0, 0.32]
    } else {
        rgba(app.global::<crate::ui::Theme>().get_roll_side_legacy())
    }
}
fn rgba(c: slint::Color) -> [f32; 4] {
    [c.red(), c.green(), c.blue(), c.alpha()].map(|v| f32::from(v) / 255.0)
}
pub(crate) fn snapped_cell(r: crate::roll_layout::Rect, top: f64, scale: f64) -> [f32; 4] {
    let (left, right) = ((r.x * scale).round(), ((r.x + r.w) * scale).round());
    let (upper, lower) = (((r.y - top) * scale).round(), ((r.y + r.h - top) * scale).round());
    [left as f32, upper as f32, (right-left) as f32, (lower-upper) as f32]
}
fn picture_sizes(size: [f64; 2], year: bool, scale: f64, base_size: bool) -> Vec<(Tier, [u32; 2])> {
    let tier_size = |w: f64, h: f64| {
        let tier = crate::roll_thumbs::requested_tier([w, h], scale, base_size);
        (tier, [w.ceil() as u32, h.ceil() as u32])
    };
    if year {
        year_card_parts(size.map(|n| n.round() as f32), scale as f32).iter().map(|part|
            tier_size(f64::from(part.photo[2]), f64::from(part.photo[3]))).collect()
    } else { vec![tier_size(size[0], size[1])] }
}

/// The cache bar's count in the Library (`browse_limits::library_cache_meter`): (ready, available) above the screen
/// and below it. See [`Picture::cache_meter`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LibraryMeter {
    pub(crate) above: (usize, usize),
    pub(crate) below: (usize, usize),
    /// The screen's ranks (tiles, or cards) when the window was asked for (from, to; the second not included): for the
    /// bar's diagnostic line (`browse_limits::meter_line`).
    pub(crate) drawn: (usize, usize),
}

/// One picture of the Library's window outside the screen, as it was asked for: a photo tile, or one picture of a
/// date card.
#[derive(Clone, Copy, Debug)]
struct MeterItem {
    key: PhotoKey,
    above: bool,
    /// The size it is drawn at and the size class it asked for (before a crop asked a sharper one): the draw's own
    /// test of "sharp" (`Landed::state_for`) is made with these.
    size: [u32; 2],
    asked: Tier,
    /// Its place in the pages (of its tier's page), as the pass that asked for it left it.
    place: Reservation,
    tier: Tier,
}

/// The pictures of the window the Library last asked for that lie outside the screen (`picture_demand` over
/// `roll_thumbs::window`: about one screen above and one below) and have a place in its pages (the pages hold up to
/// `SCREEN_COPIES` screens' worth; a farther request waits for a place and is not kept, `SlotAllocator::reserve`).
#[derive(Clone, Debug, Default)]
struct MeterWindow {
    card: bool,
    items: Vec<MeterItem>,
    /// The screen's ranks the window was asked around ([`LibraryMeter::drawn`]).
    drawn: (usize, usize),
}
impl MeterWindow {
    /// `held`: whether a reservation is still its slot's current one in that tier's page.
    fn of(snapshot: &RollSnapshot, visible: &Range<usize>, sizes: &[(Tier, [u32; 2])], card: bool, demand: &[Demand],
        placed: &HashMap<SlotKey, Reservation>, held: impl Fn(Tier, Reservation) -> bool) -> Self {
        let items = demand.iter().filter(|d| !d.visible).filter_map(|d| {
            let place = placed.get(&d.slot()).copied().filter(|&r| held(d.tier, r))?;
            let part = snapshot.card_groups()
                .and_then(|groups| groups.groups[d.rank].covers.iter().position(|cover| *cover == d.key))
                .unwrap_or(0);
            Some(MeterItem { key: d.key, above: d.rank < visible.start, size: d.size,
                asked: sizes.get(part).map_or(d.tier, |s| s.0), place, tier: d.tier })
        }).collect();
        Self { card, items, drawn: (visible.start, visible.end) }
    }
}

/// Only a calendar card's covers enter the pixel queue.
fn picture_demand(snapshot: &RollSnapshot, visible: &Range<usize>, sizes: &[(Tier, [u32; 2])], ranks: impl IntoIterator<Item = usize>) -> Vec<Demand> {
    let mut demand = Vec::new();
    for rank in ranks {
        let keys = match snapshot.card_groups() {
            Some(groups) => groups.groups[rank].covers.as_slice(),
            None => &snapshot.order.photos[rank..=rank],
        };
        for (&key, &(tier, size)) in keys.iter().zip(sizes) {
            demand.push(Demand { key, rank, visible: visible.contains(&rank), size, tier });
        }
    }
    demand
}

fn set_tile_image(instance: &mut Instance, image: Landed, page: &Pages, desired: Tier) {
    if instance.date_state == 2 { return; }
    let store = lock(&page.store);
    let Some(uv) = store.image_uv(image.reservation, image.size) else { return; };
    let cell = instance.cell;
    instance.photo = snapped_photo(cell, image.size);
    instance.uv = uv;
    instance.tier = page.tier as u32;
    instance.layer = store.spec.origin(image.reservation.index).z;
    instance.state = image.draw_state([cell[2] as u32, cell[3] as u32], false, desired);
}

fn snapped_photo(cell: [f32; 4], size: [u32; 2]) -> [f32; 4] {
    let fit = (cell[2] / size[0] as f32).min(cell[3] / size[1] as f32);
    let (w,h) = (size[0] as f32 * fit, size[1] as f32 * fit);
    let (left,upper) = (cell[0] + (cell[2]-w)/2.0, cell[1] + (cell[3]-h)/2.0);
    let (right,lower) = ((left+w).round(), (upper+h).round());
    [left.round()-cell[0], upper.round()-cell[1], right-left.round(), lower-upper.round()]
}

#[cfg(test)]
mod date_work_tests {
    use super::*;
    use crate::roll_thumbs::DateWork;
    /// Falsifiers: discard an activity-only handover; overwrite a Full offer; do not
    /// coalesce later work states while keeping the bounded date batch intact.
    #[test]
    fn b42_activity_only_facts_survive_backpressure_and_publish_the_latest_state() {
        let (dates, rx) = mpsc::sync_channel(1);
        let (reviews, _review_rx) = mpsc::sync_channel(1);
        let tx = FactSenders { dates, reviews };
        let mut p = PendingFacts::default();
        let active = DateWork { active: true, reads: 0 };
        p.append(Updates { date_work: Some(active), ..Default::default() });
        assert!(p.publish(&tx, &|| {}));
        p.append(Updates { date_work: Some(DateWork { active: true, reads: 10 }), ..Default::default() });
        assert!(p.publish(&tx, &|| {})); // channel full: this offer must survive
        p.append(Updates { date_work: Some(DateWork { active: false, reads: 12 }), ..Default::default() });
        assert_eq!(rx.try_recv().unwrap().date_work, Some(active));
        assert!(p.publish(&tx, &|| {}));
        assert_eq!(rx.try_recv().unwrap().date_work.unwrap().reads, 10);
        assert!(p.publish(&tx, &|| {}));
        assert_eq!(rx.try_recv().unwrap().date_work, Some(DateWork { active: false, reads: 12 }));
        assert!(p.publish(&tx, &|| {}));
        assert!(rx.try_recv().is_err(), "unchanged activity is not repeated");
    }
}

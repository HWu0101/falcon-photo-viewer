//! Library thumbnails: worker-side view requests through the drive shared with dates and review
//! peeks. Each result carries its page reservation. The session keeps a lossless copy
//! of its display pixels in RAM for later visits to the same tree.
use crate::{
    head_service::{HeadService, NearFacts, PhotoKey},
    library_record::DateSlot,
    read_scheduler::{Done, DriveScheduler, Outcome, ReadClass, ReadScheduler},
    review_peek::{review_peek, ReviewPeek},
    roll_model::RollSnapshot,
};
use falcon_color::Gamut;
use falcon_decode::{
    head::{DateState, FileRole, HeadFacts},
    roll_thumb::{self, CoverSize, Frame},
    Shot,
};
use falcon_gpu::{
    roll::Tier,
    roll_pages::{PageSpec, PhotoKey as SlotKey, Reservation, SlotAllocator},
};
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

pub(crate) mod kept;
pub(crate) mod watch;
mod timeline;
mod placement;
#[cfg(test)]
mod measurement;
#[cfg(test)]
pub(crate) static PACK_NS: AtomicU64 = AtomicU64::new(0);
#[cfg(test)]
pub(crate) static COLOUR_NS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    Empty,
    /// A first picture can fill a blank tile but never satisfy a request, even at the requested size.
    Rough,
    /// A verified intermediate can cover a smaller request.
    Soft,
    Sharp,
}
pub(crate) struct Ready {
    pub(crate) retained: u64,
    pub(crate) key: PhotoKey,
    pub(crate) reservation: Reservation,
    pub(crate) tier: Tier,
    pub(crate) state: State,
    pub(crate) terminal: bool,
    pub(crate) base_before_upgrade: bool,
    /// Its file is only in the cloud, so the Library does not read it (the cache bar leaves it out).
    pub(crate) cloud: bool,
    /// No picture will come for this request (its file is online-only, or its read ended without one): the tile's
    /// empty look is its last (a NEW photo's glow begins when it is drawn, `roll_new_glow.rs`).
    pub(crate) none_coming: bool,
    pub(crate) frame: Option<Frame>,
}
#[derive(Clone)]
pub(crate) struct Job {
    ticket: u64,
    cache_key: kept::Key,
    generation: u64,
    pub(crate) key: PhotoKey,
    reservation: Reservation,
    tier: Tier,
    pub(crate) shot: Shot,
    near: NearFacts,
    output: Gamut,
    device_size: [u32; 2],
    fill: bool,
    picture_file: crate::head_service::PictureFile,
    retain: bool,
    sources: Option<crate::shared_thumb::Sources>,
    base_ready: bool,
    #[cfg(test)] pub(crate) measure_decode: Option<ProductionDoor>,
}
impl Job {
    #[cfg(test)]
    pub(crate) fn class_size(&self) -> [u32; 2] { [self.tier.side(); 2] }

    fn source_shape(&self) -> Option<(u32, u32)> {
        self.near.preview.main_dims.or(self.near.stored_dims).filter(|&(w, h)| w != 0 && h != 0)
    }

    fn fits_request(&self, device_size: [u32; 2], fill: bool) -> bool {
        !self.shot.has_jpg || self.tier.side() <= crate::THUMB_DIM
            || ((!fill || self.fill) && device_size[0] <= self.device_size[0] && device_size[1] <= self.device_size[1])
    }

    fn terminal(&self, state: State, class: Tier, frame: &Frame) -> bool {
        if state != State::Sharp { return false; }
        let side = frame.w.max(frame.h);
        if side == Tier::HighDpi.side() { return true; }
        let full_size = if self.shot.has_jpg && class.side() > crate::THUMB_DIM {
            self.source_shape().map(|(w, h)| w.max(h))
        } else {
            None
        };
        full_size.map_or(side < class.side(), |full| side >= full)
    }
}
impl PartialEq for Job {
    fn eq(&self, other: &Self) -> bool {
        self.ticket == other.ticket
    }
}
impl Eq for Job {}
impl Hash for Job {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.ticket.hash(state)
    }
}
type Emit<'a> = dyn FnMut(State, Frame) -> bool + 'a;
type Door = Arc<dyn Fn(&Job, &mut Emit<'_>) -> Result<(), String> + Send + Sync>;
type Gate = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
type HeadDoor = Arc<dyn Fn(&Path, FileRole) -> HeadFacts + Send + Sync>;
struct Pixel {
    ticket: u64,
    generation: u64,
    key: PhotoKey,
    state: State,
    frame: Frame,
    packed: Option<kept::Image>,
    class: Tier,
    terminal: bool,
}
struct Entry {
    job: Job,
    file_state: Option<kept::FileState>,
    queued: bool,
    yielded: bool,
    finished: bool,
    /// Finished by a retained picture, rather than by a completed read or a failure.
    restored: bool,
    /// Best publication for this reservation. A rough picture alone leaves the read unsatisfied.
    offered: State,
    visible: bool,
}

pub(crate) enum PictureProgress { NoDemand, Queued, Reading, UploadPending, NoPixels }
#[derive(Default)]
pub(crate) struct Updates {
    pub(crate) placements: Vec<crate::roll_model::PlacementFolder>,
    pub(crate) dates: Vec<(PhotoKey, DateSlot, u8)>,
    pub(crate) review_pages: Vec<crate::roll_model::ReviewPage>,
    pub(crate) date_work: Option<DateWork>,
}
/// Worker activity and real accepted reads, carried with the bounded facts handover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DateWork {
    pub(crate) active: bool,
    pub(crate) reads: usize,
}
#[derive(Clone)]
struct ReviewJob {
    serial: u64,
    revision: u64,
    previous: Option<CountStamp>,
    /// The first read of the folder's listing: the Library's review count waits for its page (`roll_model/counts.rs`,
    /// a folder whose review data is not known yet keeps the count `Counting`).
    first: bool,
    folder: u32,
    path: PathBuf,
    record: Arc<crate::library_record::FolderRecord>,
}
impl PartialEq for ReviewJob {
    fn eq(&self, o: &Self) -> bool {
        self.folder == o.folder && self.serial == o.serial
    }
}
impl Eq for ReviewJob {}
impl Hash for ReviewJob {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.folder.hash(h); self.serial.hash(h)
    }
}

use crate::review_peek::CountStamp;
enum PageRead {
    Unchanged,
    Read { stamp: Option<CountStamp>, rows: Option<Vec<(u32, u8)>> },
}

pub(crate) fn review_rows(record: &crate::library_record::FolderRecord, peek: ReviewPeek) -> Option<Vec<(u32, u8)>> {
    match peek {
        ReviewPeek::Absent => Some(Vec::new()),
        ReviewPeek::Unknown(_) => None,
        ReviewPeek::Known { mut snapshot, .. } => {
            let mut rows = Vec::with_capacity(snapshot.photos.len());
            for (name, s) in snapshot.photos {
                let Some(row) = record.named_row(&name) else { continue };
                let turn = snapshot.rotations.remove(&name).unwrap_or(0) & 3;
                // The ordinary review reader gives Reject precedence in a hand-edited file.
                let mark = if s.reject { 16 } else if s.flag { 8 } else { 0 };
                rows.push((row, s.rating.min(5) | mark | turn << 5));
            }
            rows.extend(snapshot.rotations.into_iter().filter_map(|(name, turn)| {
                Some((record.named_row(&name)?, (turn & 3) << 5))
            }));
            Some(rows)
        }
    }
}

pub(crate) fn window(total: usize, visible: &Range<usize>, capacity: usize) -> Vec<usize> {
    let centre = visible.start + (visible.len() - 1) / 2;
    let begin = centre.saturating_sub(capacity / 2);
    let end = (begin + capacity).min(total);
    let mut ranks: Vec<_> = (end.saturating_sub(capacity)..end).collect();
    ranks.sort_unstable_by_key(|rank| (!visible.contains(rank), rank.abs_diff(centre), *rank));
    ranks
}

// Owner: "15%, but since 4K at 200% is either a laptop screen or a big TV screen
// that are less sensitive to sharpness than my desktop monitor at 4K 150%".
pub(crate) const AUTO_OFF: u64 = 1 << 4;
const ACCEPTED_STRETCH: f64 = 1.15;
const SHARPNESS_SCALE: f64 = 1.5;
pub(crate) fn shared_thumb_limit(scale: f64) -> f64 {
    f64::from(crate::THUMB_DIM) * ACCEPTED_STRETCH * (scale / SHARPNESS_SCALE).max(1.0)
}

pub(crate) fn requested_tier(size: [f64; 2], scale: f64, base_size: bool) -> Tier {
    if base_size || size[0].max(size[1]) <= shared_thumb_limit(scale) {
        Tier::Medium
    } else {
        tier_for(size[0], size[1])
    }
}

pub(crate) fn tier_for(device_width: f64, device_height: f64) -> Tier {
    let side = device_width.max(device_height).ceil().max(f64::from(crate::THUMB_DIM));
    Tier::ALL
        .into_iter()
        .find(|t| f64::from(t.side()) >= side)
        .unwrap_or(Tier::ALL[Tier::ALL.len() - 1])
}


/// Slot operations only. A shared caller locks each operation, never the surrounding service work.
pub(crate) trait Slots {
    fn set_view(&mut self, photos: &[(SlotKey, u64)]);
    #[cfg(test)]
    fn capacity(&self) -> usize;
    fn restored(&self, _: Reservation) -> bool { false }
    fn is_current(&self, reservation: Reservation) -> bool;
    fn reserve(&mut self, key: SlotKey, rank: u64) -> Option<Reservation>;
}
impl Slots for SlotAllocator {
    fn set_view(&mut self, photos: &[(SlotKey, u64)]) { SlotAllocator::set_view(self, photos); }
    #[cfg(test)]
    fn capacity(&self) -> usize { SlotAllocator::capacity(self) }
    fn is_current(&self, reservation: Reservation) -> bool { SlotAllocator::is_current(self, reservation) }
    fn reserve(&mut self, key: SlotKey, rank: u64) -> Option<Reservation> { SlotAllocator::reserve(self, key, rank) }
}

/// A picture in a viewport's bounded working set. Card ranks refer to calendar groups.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Demand {
    pub key: PhotoKey,
    pub rank: usize,
    pub visible: bool,
    pub size: [u32; 2],
    pub tier: Tier,
}
impl Demand {
    pub fn slot(&self) -> SlotKey { SlotKey { folder: self.key.folder, row: self.key.row } }
}

/// One view's demand and display configuration, supplied as one consistent value.
pub(crate) struct ViewRequest {
    pub(crate) visible: Range<usize>,
    pub(crate) device_size: [u32; 2],
    pub(crate) pages: PageSpec,
    pub(crate) output: Gamut,
    pub(crate) colour_key: u64,
}

/// This service is used on the Library worker, not in the drawing callback. `Ready` pixel bytes go
/// to the existing upload worker's batched `prepare_cells`; the drawing callback only encodes that
/// batch. The caller keeps the allocator and validates its reservation again before the GPU copy.
/// Keep draining while any request is outstanding, or cancel when hidden: a full pixel channel holds a drive slot.
pub(crate) struct ThumbService {
    pub(crate) store: kept::Shared,
    pub(crate) changes: kept::Changes,
    pub(crate) verify_files: bool,
    pub(crate) file_updates: Vec<(PhotoKey, kept::Change)>,
    heads: HeadService,
    wake: crate::read_scheduler::ReadWake,
    reads: ReadScheduler<Job, Result<(), String>>,
    done: mpsc::Receiver<Done<Job, Result<(), String>>>,
    pixels: mpsc::Receiver<Pixel>,
    epoch: Arc<AtomicU64>,
    entries: HashMap<PhotoKey, Entry>,
    ticket: u64,
    head_asked: HashSet<PhotoKey>,
    date_cursor: HashMap<u32, u32>,
    date_plan: Option<timeline::DatePlan>,
    placement: placement::Placement,
    date_visible: Range<usize>,
    dates_exhausted: bool,
    dates_paused: bool,
    /// A "Show all in photo view" waits for its first photo ([`ThumbService::await_first`]).
    first_awaited: bool,
    panel_awaited: bool,
    photo_waits: crate::roll_picture::PhotoWaits,
    /// The dates whose reads are marked awaited now (`RollSnapshot::dates_the_first_photo_waits_on`).
    dates_awaited: crate::roll_model::DatesAwaited,
    // A parked photo list only needs heads whose capture date was unread when requested.
    unread_dates_only: bool,
    reviews: ReadScheduler<ReviewJob, PageRead>,
    review_done: mpsc::Receiver<Done<ReviewJob, PageRead>>,
    review_asked: HashMap<u32, (u64, ReadClass)>,
    /// Folders whose listing's first page the review count still waits for ([`ReviewJob::first`]).
    count_waits: HashSet<u32>,
    visible_reviews: HashSet<u32>,
    review_versions: HashMap<u32, (u64, Option<CountStamp>)>,
    review_serial: u64,
    tier: Option<Tier>,
    device_size: Option<[u32; 2]>,
    colour_key: u64,
    output: Gamut,
    empty: Vec<Ready>,
    gate: Gate,
    pub sources: Option<crate::shared_thumb::Sources>,
    #[cfg(test)] pub(crate) measure_decode: Option<ProductionDoor>,
}
impl ThumbService {
    pub(crate) fn new(drive: DriveScheduler, output: Gamut, colour_key: u64) -> Self {
        Self::real(drive, output, colour_key, Arc::new(falcon_decode::file_is_cloud_placeholder))
    }
    /// The app's service ([`Self::new`]) with the cloud gate in a test's hands: the real gate asks the file system,
    /// which cannot make a generated file "only in the cloud" (the Library panel's cloud row, `roll_review_tests.rs`).
    #[cfg(test)]
    pub(crate) fn new_gated(drive: DriveScheduler, output: Gamut, colour_key: u64, gate: Gate) -> Self {
        Self::real(drive, output, colour_key, gate)
    }
    fn real(drive: DriveScheduler, output: Gamut, colour_key: u64, gate: Gate) -> Self {
        let mut service = Self::with(
            drive,
            output,
            colour_key,
            Arc::new(falcon_decode::head::read_file_facts),
            gate,
            Arc::new(decode),
            Arc::new(review_peek),
        );
        service.sources = Some(Default::default());
        service.open_heads_with(Arc::new(falcon_decode::head::read_open_file_facts));
        service
    }
    pub(crate) fn panel_source(&self) -> crate::roll_panel::PanelSource {
        crate::roll_panel::PanelSource { drive: self.reads.drive(), sources: self.sources.clone().unwrap_or_default(), gate: self.gate.clone() }
    }
    pub(crate) fn open_heads_with(&mut self, reader: crate::head_service::OpenDoor) { self.heads.open_heads_with(reader); }
    pub(crate) fn with(
        drive: DriveScheduler,
        output: Gamut,
        colour_key: u64,
        head: HeadDoor,
        gate: Gate,
        door: Door,
        peek: Arc<dyn Fn(&Path) -> ReviewPeek + Send + Sync>,
    ) -> Self {
        let wake = crate::read_scheduler::ReadWake::default();
        let mut heads = HeadService::on(drive.clone(), true, head, gate.clone());
        heads.wake_with(wake.clone());
        let pixel_wake = wake.clone();
        // Bounded completion bytes: at most 32 frames waiting for the upload worker. Back-pressure
        // stops producers; cancellation/disconnection releases a producer waiting to deliver.
        let (pixel_tx, pixels) = mpsc::sync_channel(32);
        let epoch = Arc::new(AtomicU64::new(0));
        let e = epoch.clone();
        let (tx, done) = mpsc::channel();
        let g = gate.clone();
        let mut reads = ReadScheduler::on(
            drive.clone(),
            move |job: &Job| {
                let mut publish = |state, mut frame: Frame, class: Tier, shared: Option<Arc<crate::shared_thumb::Display>>| {
                    #[cfg(test)] let stamp = std::time::Instant::now();
                    falcon_color::transform_rgba(&mut frame.rgba, frame.gamut, job.output);
                    #[cfg(test)] COLOUR_NS.fetch_add(stamp.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    frame.gamut = job.output;
                    // Independent decode workers pack their own result. The single coordinator
                    // can feed uploads as soon as any worker finishes, without compressing a
                    // whole backlog before it submits the first batch.
                    let side = job.tier.side();
                    let terminal = job.terminal(state, class, &frame);
                    let packed = if let Some(display) = shared { job.retain.then(|| kept::Image::from(display)) } else { (job.retain && frame.w > 0 && frame.h > 0 && frame.w <= side
                        && frame.h <= side && frame.rgba.len() == frame.w as usize * frame.h as usize * 4)
                        .then(|| {
                            #[cfg(test)] let start = std::time::Instant::now();
                            let packed = roll_thumb::packed::Packed::new(&frame);
                            #[cfg(test)] PACK_NS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
                            kept::Image::from(packed)
                        }) }.map(|image| image.with_terminal(terminal));
                    let mut value = Pixel {
                        ticket: job.ticket,
                        generation: job.generation,
                        key: job.key,
                        state,
                        frame,
                        packed,
                        class,
                        terminal,
                    };
                    loop {
                        if e.load(Ordering::Acquire) != job.generation {
                            return false;
                        }
                        match pixel_tx.try_send(value) {
                            Ok(()) => { pixel_wake.notify(); return true; },
                            Err(mpsc::TrySendError::Disconnected(_)) => return false,
                            Err(mpsc::TrySendError::Full(v)) => {
                                value = v;
                                std::thread::sleep(Duration::from_millis(2));
                            }
                        }
                    }
                };
                if job.sources.is_some() {
                    #[cfg(test)] if let Some(measure) = &job.measure_decode { return measure(job, &mut publish); }
                    decode_shared(job, &mut publish)
                } else {
                    door(job, &mut |state, frame| publish(state, frame, job.tier, None))
                }
            },
            move |p| g(p),
            tx,
        );
        reads.wake_with(wake.clone());
        let (tx, review_done) = mpsc::channel();
        let review_gate = gate.clone();
        let mut reviews = ReadScheduler::on(
            drive,
            move |job: &ReviewJob| {
                if job.previous.is_some()
                    && crate::support::unsaved_review_bytes(&job.path).is_none()
                    && crate::review_peek::count_stamp(&job.path) == job.previous
                {
                    return PageRead::Unchanged;
                }
                let saved = peek(&job.path);
                PageRead::Read {
                    stamp: saved.count_stamp(),
                    rows: review_rows(&job.record, saved),
                }
            },
            move |p| review_gate(p),
            tx,
        );
        reviews.wake_with(wake.clone());
        Self {
            store: Arc::new(std::sync::Mutex::new(kept::Store::new(0))),
            changes: Default::default(),
            verify_files: false,
            file_updates: Vec::new(),
            heads,
            wake,
            reads,
            done,
            pixels,
            epoch,
            entries: HashMap::new(),
            ticket: 0,
            head_asked: HashSet::new(),
            date_cursor: HashMap::new(),
            date_plan: None, date_visible: 0..0, dates_exhausted: false, dates_paused: false,
            first_awaited: false, panel_awaited: false, photo_waits: Default::default(), dates_awaited: Default::default(), unread_dates_only: false,
            placement: placement::Placement::default(),
            reviews,
            review_done,
            review_asked: HashMap::new(), count_waits: HashSet::new(), visible_reviews: HashSet::new(), review_versions: HashMap::new(), review_serial: 0,
            tier: None,
            device_size: None,
            colour_key,
            output,
            empty: Vec::new(),
            gate,
            sources: None,
            #[cfg(test)] measure_decode: None,
        }
    }

    pub(crate) fn changed(&mut self, snapshot: &RollSnapshot, changes: kept::Changes) {
        if Arc::ptr_eq(&self.changes, &changes) { return; }
        for (&key, change) in changes.iter() {
            if self.changes.get(&key) != Some(change) {
                if change.source_revision != self.changes.get(&key).copied().unwrap_or_default().source_revision {
                    if let (Some(sources), Some(node)) = (&self.sources, snapshot.folders.get(&key.folder)) {
                        if (key.row as usize) < node.record.len() {
                            sources.forget(&node.record.shot(&node.path, key.row as usize));
                        }
                    }
                }
                self.store.lock().unwrap().forget(key);
                self.heads.file_changes(key);
                self.head_asked.remove(&key);
                if let Some(entry) = self.entries.remove(&key) { self.reads.drop_request(&entry.job); }
            }
        }
        self.changes = changes;
    }

    /// Bind on the owning worker before the first request. Pixel, head, review and final replies wake it.
    pub(crate) fn on_ready(&self, wake: Arc<dyn Fn() + Send + Sync>) { self.wake.bind(wake); }
    /// All three clients share this drive, so one width update covers them together.
    pub(crate) fn set_width(&self, width: usize) { self.reads.set_width(width); }
    /// Frame/view changes retain resident photos. A screen-size, tier or colour change invalidates only this
    /// thumbnail client; head reads and other clients on the drive keep working.
    #[cfg(test)]
    pub(crate) fn request_view(
        &mut self,
        snapshot: &RollSnapshot,
        slots: &mut impl Slots,
        request: ViewRequest,
    ) {
        let ViewRequest {
            ref visible, device_size, pages: spec, ..
        } = request;
        let total = snapshot.order.photos.len();
        let visible = visible.start.min(total)..visible.end.min(total);
        let capacity = spec.capacity().min(slots.capacity() as u32) as usize;
        let demand = if visible.is_empty() { Vec::new() } else {
            window(total, &visible, capacity).into_iter().map(|rank| Demand {
                key: snapshot.order.photos[rank], rank, visible: visible.contains(&rank),
                size: device_size, tier: spec.tier,
            }).collect()
        };
        self.request_pictures(snapshot, slots, request, &demand);
    }

    pub(crate) fn request_pictures(&mut self, snapshot: &RollSnapshot, slots: &mut impl Slots,
        request: ViewRequest, demand: &[Demand]) {
        let ViewRequest { visible, device_size, pages, output, colour_key } = request;
        // Keep reads whose destination still fits, even when the viewport replaces its atlas.
        if self.output != output || self.colour_key != colour_key {
            self.cancel_pixels();
            self.output = output;
            self.colour_key = colour_key;
        }
        self.tier = Some(pages.tier);
        self.device_size = Some(device_size);
        self.date_visible = snapshot.photo_range(visible.clone());
        let fill = snapshot.card_groups().is_some();
        // Priorities belong to the requested photos, independently of which
        // atlas held them. Move the old work before any reviews, file checks or
        // cache expansion for this view can keep the worker busy.
        let wanted: HashMap<_, _> = demand.iter().map(|d| (d.key, d)).collect();
        let mut give_way = false;
        for (&key, entry) in &mut self.entries {
            let visible = wanted.get(&key).is_some_and(|d| {
                // A larger ticket kept across a switch to the shared base is
                // only for the cache. Its pixels cannot land in the smaller slot.
                d.visible && !(d.tier == Tier::Medium && entry.job.tier.side() > d.tier.side())
            });
            if entry.visible == visible { continue; }
            entry.visible = visible;
            if entry.finished || entry.yielded { continue; }
            let class = if visible { ReadClass::Tile } else { ReadClass::Rest };
            let moved = if entry.queued {
                self.reads.raise(&entry.job, class)
            } else {
                self.heads.raise(key, class)
            };
            give_way |= visible && moved;
        }
        // A header can be waiting for a date alone, before it has a tile entry.
        for d in demand.iter().filter(|d| d.visible && !self.entries.contains_key(&d.key)) {
            if self.head_asked.contains(&d.key) {
                give_way |= self.heads.raise(d.key, ReadClass::Tile);
            }
        }
        if give_way { self.reads.yield_for_visible(); }
        if crate::hands_clock::enabled() {
            let mut shown: HashSet<_> = demand.iter().filter(|d| d.visible).map(|d| d.key.folder).collect();
            if let Some(groups) = snapshot.card_groups() {
                shown.extend(groups.groups[visible.clone()].iter().flat_map(|group| group.folders.iter().copied()));
            }
            if shown != self.visible_reviews {
                // Queued badge reads follow their folder out of view as well as into it. Where the Rating sort needs
                // the stars, `ask_sort_reviews` below raises them back to Date: the order waits for them.
                for job in self.reviews.queued_keys() {
                    if self.visible_reviews.contains(&job.folder) && !shown.contains(&job.folder) {
                        if let Some((_, class)) = self.review_asked.get_mut(&job.folder) {
                            *class = ReadClass::AheadDate;
                            self.reviews.raise(&job, *class);
                        }
                    }
                }
                self.visible_reviews = shown;
            }
        }
        self.ask_sort_reviews(snapshot);
        if let Some(groups) = snapshot.card_groups() {
            for group in &groups.groups[visible] {
                for &folder in &group.folders { self.ask_review(snapshot, folder); }
            }
        }
        slots.set_view(&demand.iter().filter(|d| d.visible).map(|d| (d.slot(), d.rank as u64)).collect::<Vec<_>>());
        self.entries.retain(|key, e| {
            let current = slots.is_current(e.job.reservation);
            let keep = wanted.contains_key(key) || (current && e.finished)
                // Cancel queued and expensive work. An ordinary started read can
                // still land in the cache or be reattached to a new reservation.
                || (e.queued && !e.finished && !self.reads.drop_request(&e.job));
            if !keep { self.reads.drop_request(&e.job); }
            keep
        });
        let mut kept_upgrades = HashSet::new();
        for picture in demand {
            let Demand { key, rank, visible, size: device_size, tier } = *picture;
            let Some(reservation) = slots.reserve(picture.slot(), rank as u64) else {
                continue;
            };
            if visible {
                self.ask_review(snapshot, key.folder);
            }
            let cache_key = kept::Key::new(snapshot, key, tier, device_size, output, colour_key, &self.changes);
            let retained = self.store.lock().unwrap().best(&cache_key, device_size, fill, false);
            if self.verify_files && visible && slots.restored(reservation) {
                let old = self.store.lock().unwrap().file_state(&retained.as_ref().map_or(cache_key, |hit| hit.0))
                    .or_else(|| self.entries.get(&key).and_then(|e| e.file_state));
                let node = &snapshot.folders[&key.folder];
                let shot = node.record.shot(&node.path, key.row as usize);
                if old.is_some() && old != kept::FileState::read(&shot) {
                    self.file_updates.push((key, cache_key.change));
                    continue;
                }
            }
            // Switching down must show the shared base immediately, even while a larger
            // read is running. Keep that ticket and cache its result under its own class.
            if tier == Tier::Medium && slots.restored(reservation) && self.entries.get(&key).is_some_and(|entry|
                entry.queued && !entry.finished && entry.job.tier.side() > tier.side()
                    && entry.job.cache_key.compatible(cache_key)) {
                kept_upgrades.insert(key);
                continue;
            }
            if let Some(e) = self
                .entries
                .get_mut(&key)
                .filter(|e| e.job.cache_key == cache_key
                    && (e.job.fits_request(device_size, fill) || (e.finished && slots.restored(reservation)))
                    && (!e.finished
                    || if e.restored {
                        slots.restored(reservation) || retained.as_ref().is_some_and(|hit| hit.1 == State::Sharp)
                    } else { e.job.reservation == reservation || slots.restored(reservation) }))
            {
                // Pixels may already have been retained for an obsolete slot while Done is
                // still pending. Reattach the running ticket and restore those pixels too;
                // there may be no later Pixel left to deliver to this new reservation.
                if e.job.reservation != reservation {
                    e.offered = if slots.restored(reservation) { State::Sharp } else { State::Empty };
                }
                if !slots.restored(reservation) {
                    if let Some((source, state, image)) = &retained {
                        let store = self.store.lock().unwrap();
                        if !store.first_upload(source, reservation) {
                            let retained = store.state(source).unwrap_or(State::Soft);
                            drop(store);
                            e.offered = e.offered.max(*state);
                            self.empty.push(Ready { retained: image.serial, key, reservation, tier, state: *state, terminal: image.terminal, base_before_upgrade: retained == State::Sharp && source.class() == Tier::Medium && tier != Tier::Medium, cloud: false, none_coming: false,
                                frame: Some(Frame { rgba: image.rgba(), w: image.width, h: image.height, gamut: output }) });
                        }
                    }
                }
                // The immutable job already on a drive worker is identified by ticket, not by
                // its former slot. Pixel delivery resolves this current reservation instead.
                e.job.reservation = reservation;
                continue;
            }
            let Some(node) = snapshot.folders.get(&key.folder) else {
                continue;
            };
            let restored = slots.restored(reservation);
            // A result can reach RAM after the UI reserved the view but before this worker
            // accepts it. Restore that visible miss here too instead of decoding it again.
            // A slot already restored by the UI needs no redundant staged copy.
            let nearby = if !restored { retained } else { None };
            let offered = if restored { State::Sharp } else { nearby.as_ref().map_or(State::Empty, |hit| hit.1) };
            let available = offered == State::Sharp;
            let shot = node.record.shot(&node.path, key.row as usize);
            let file_state = self.verify_files.then(|| kept::FileState::read(&shot)).flatten();
            let (jpg, raw) = node.record.file_cloud(key.row as usize);
            let cloud = if shot.has_jpg { jpg } else { raw };
            self.ticket += 1;
            let retain = self.store.lock().unwrap().limit != 0;
            let job = Job {
                retain,
                sources: self.sources.clone(),
                #[cfg(test)] measure_decode: self.measure_decode.clone(),
                base_ready: self.store.lock().unwrap().state(&cache_key.at_class(Tier::Medium)) == Some(State::Sharp),
                ticket: self.ticket,
                cache_key,
                generation: self.epoch.load(Ordering::Acquire),
                key,
                reservation,
                tier,
                shot,
                near: NearFacts {
                    kind_by_bytes: None, preview: Default::default(),
                    orientation: None,
                    container_turn: None,
                    stored_dims: None,
                    software: None,
                    embedded: Vec::new(),
                },
                output,
                device_size,
                fill,
                picture_file: self.entries.get(&key)
                    .filter(|old| !old.queued && old.job.cache_key.compatible(cache_key))
                    .map_or_else(Default::default, |old| old.job.picture_file.clone()),
            };
            self.empty.push(Ready {
                retained: 0,
                key,
                reservation,
                tier,
                state: State::Empty,
                terminal: false,
                base_before_upgrade: false,
                cloud,
                none_coming: cloud,
                frame: None,
            });
            if let Some((source, state, image)) = nearby {
                let retained = self.store.lock().unwrap().state(&source).unwrap_or(State::Soft);
                self.empty.push(Ready { retained: image.serial, key, reservation, tier, state, terminal: image.terminal, base_before_upgrade: retained == State::Sharp && source.class() == Tier::Medium && tier != Tier::Medium, cloud: false, none_coming: false,
                    frame: Some(Frame { rgba: image.rgba(), w:image.width, h:image.height, gamut:output }) });
            }
            let kept_facts = self.entries.get(&key).filter(|e| e.queued && !e.job.near.preview.out_of_memory)
                .map(|e| e.job.near.clone());
            if let Some(old) = self.entries.remove(&key) {
                self.reads.drop_request(&old.job);
            }
            self.entries.insert(
                key,
                Entry {
                    job,
                    file_state,
                    queued: false,
                    yielded: false,
                    finished: cloud || available,
                    restored: available,
                    offered,
                    visible,
                },
            );
            if !cloud && !available {
                if visible && !give_way {
                    self.reads.yield_for_visible();
                    give_way = true;
                }
                if let Some(near) = kept_facts.or_else(|| self.heads.near(key).cloned()) {
                    self.queue(key, near, visible);
                } else {
                    let class = if visible { ReadClass::Tile } else { ReadClass::Rest };
                    if !self.head_asked.contains(&key) || self.placement.observed.remove(&key).is_some() {
                        // A finished head whose near facts aged out must be read for the picture.
                        let file = self.entries[&key].job.picture_file.clone();
                        self.heads.request_picture(key, class, &node.record, &node.path, key.folder, file);
                        self.head_asked.insert(key);
                    } else if visible {
                        // A sample/quiet head is already queued or active. Its completion supplies
                        // these same near facts. Preserve a date's priority for offscreen work.
                        self.heads.raise(key, class);
                    }
                }
            }
        }
        // Reservations made later in this batch may replace a resident entry outside the new view.
        self.entries.retain(|key, e| {
            let current = slots.is_current(e.job.reservation);
            let keep = current || kept_upgrades.contains(key)
                || (e.queued && !e.finished && !self.reads.drop_request(&e.job));
            if !current { e.visible = false; }
            if !keep {
                self.reads.drop_request(&e.job);
                if !e.queued && !e.finished {
                    self.heads.raise(*key, ReadClass::Rest);
                }
            }
            keep
        });
    }
    /// The selected order needs the same saved stars in offscreen folders as on visible
    /// tiles. One request per folder across mounted and parked use of this walk.
    pub(crate) fn ask_sort_reviews(&mut self, snapshot: &RollSnapshot) {
        if snapshot.cut == crate::roll_model::Cut::Folder && snapshot.folder_sort.0 == crate::support::SortMethod::Rating {
            for &folder in &snapshot.included_folders { self.ask_review(snapshot, folder); }
        }
    }

    /// THE READS A PERSON WAITS ON ARE NOT WORK AHEAD (`hands_clock.rs`; the owner's words: "what the user is currently
    /// interacting always comes first"). A "Show all in photo view" waits for its first photo (`roll_open.rs`,
    /// `first_tick`), or no longer does. While it waits, the date reads that photo waits on
    /// (`RollSnapshot::dates_the_first_photo_waits_on`, marked again at each date pass) are awaited
    /// (`ReadScheduler::await_where`): their class, order and thread priority stay, and hands on the app no longer
    /// narrow them to the moving width. Without this, the press that asked for the photo held back the reads it waits
    /// on: an unshown Library reads every date as `Rest`.
    pub(crate) fn await_first(&mut self, waiting: bool) {
        self.first_awaited = waiting;
        if !waiting && !self.photo_waits.dates { self.set_awaited_dates(crate::roll_model::DatesAwaited::Nothing); }
    }
    fn mark_awaited_dates(&mut self, snapshot: &RollSnapshot) {
        let awaited = if snapshot.cut != crate::roll_model::Cut::Folder && !snapshot.reads_timeline_dates() {
            crate::roll_model::DatesAwaited::Nothing
        } else if self.photo_waits.dates {
            crate::roll_model::DatesAwaited::Every
        } else if self.first_awaited {
            snapshot.dates_the_first_photo_waits_on()
        } else { Default::default() };
        self.set_awaited_dates(awaited);
    }
    fn set_awaited_dates(&mut self, awaited: crate::roll_model::DatesAwaited) {
        let unread_only = self.photo_waits.parked;
        if awaited == self.dates_awaited && self.unread_dates_only == unread_only { return; }
        self.unread_dates_only = unread_only;
        let marks = (awaited != crate::roll_model::DatesAwaited::Nothing).then(|| {
            let awaited = awaited.clone();
            Arc::new(move |key: PhotoKey| awaited.covers(key.folder)) as Arc<dyn Fn(PhotoKey) -> bool + Send + Sync>
        });
        self.heads.await_where(marks, unread_only);
        self.dates_awaited = awaited;
    }
    /// The open Review panel waits on the Library's review count (`library_rotations.rs`: Apply rotations stays faded
    /// while the count is `Counting`), or no longer does. While it waits, each folder's first read of its review data
    /// (what the count waits on, [`ReviewJob::first`]) is awaited, as [`ThumbService::await_first`] says; refreshes
    /// of data already counted are not. Mounted count work yields to the first visible tiles. A parked count the photo view
    /// awaits starts immediately, with the same cloud check.
    pub(crate) fn await_count(&mut self, waiting: bool) {
        let was = self.panel_awaited || self.photo_waits.count;
        self.panel_awaited = waiting;
        if was != (waiting || self.photo_waits.count) { self.mark_count(); }
    }
    pub(crate) fn photo_waits(&mut self, waits: crate::roll_picture::PhotoWaits) {
        let old = std::mem::replace(&mut self.photo_waits, waits);
        if !self.panel_awaited && waits.count != old.count { self.mark_count(); }
        if waits.dates { self.set_awaited_dates(crate::roll_model::DatesAwaited::Every); }
        else if !self.first_awaited { self.set_awaited_dates(crate::roll_model::DatesAwaited::Nothing); }
    }
    pub(crate) fn parked_count_awaited(&self) -> bool {
        self.photo_waits.parked && (self.photo_waits.count || self.panel_awaited)
    }
    fn mark_count(&self) {
        self.reviews.await_where((self.panel_awaited || self.photo_waits.count).then(|| Arc::new(|job: &ReviewJob| job.first) as crate::read_scheduler::Awaits<ReviewJob>));
    }

    fn ask_review(&mut self, snapshot: &RollSnapshot, folder: u32) {
        self.queue_review(snapshot, folder, ReadClass::Date, false, false);
    }
    pub(crate) fn count_scope(&mut self, snapshot: &RollSnapshot) {
        for &folder in &snapshot.included_folders { self.queue_review(snapshot, folder, ReadClass::Rest, false, false); }
    }
    pub(crate) fn refresh_review(&mut self, snapshot: &RollSnapshot, folder: u32, verify: bool) {
        self.queue_review(snapshot, folder, ReadClass::Rest, true, verify);
    }
    fn queue_review(&mut self, snapshot: &RollSnapshot, folder: u32, class: ReadClass, refresh: bool, verify: bool) {
        let class = if self.visible_reviews.contains(&folder) { ReadClass::Date } else { class };
        let Some(node) = snapshot.folders.get(&folder) else { return };
        if node.record.state != crate::library_record::FolderState::Complete { return; }
        let listing = node.record.listing_read;
        let make_job = |serial, previous, first| ReviewJob {
            serial, revision: snapshot.review_list.worker_revision, previous, first, folder,
            path: node.path.as_ref().clone(), record: node.record.clone(),
        };
        let same_listing = self.review_asked.get(&folder).is_some_and(|&(before, _)| before == listing);
        if same_listing && !refresh {
            let (_, queued_class) = self.review_asked.get_mut(&folder).unwrap();
            if class < *queued_class {
                *queued_class = class;
                // A queued count becomes the visible badge read. An active or completed
                // read already serves both callers and needs no replacement.
                self.reviews.raise(&make_job(self.review_versions[&folder].0, None, false), class);
            }
            return;
        }
        self.review_asked.insert(folder, (listing, class));
        if !same_listing { self.count_waits.insert(folder); }
        self.review_serial += 1;
        let serial = self.review_serial;
        let previous = self.review_versions.insert(folder, (serial, None)).and_then(|(_, stamp)| stamp);
        self.reviews.submit(
            make_job(serial, if verify && same_listing { previous } else { None }, self.count_waits.contains(&folder)),
            class,
            folder,
            0,
            vec![node.path.as_ref().clone()],
        );
    }
    fn queue(&mut self, key: PhotoKey, near: NearFacts, visible: bool) {
        let Some(e) = self.entries.get_mut(&key) else {
            return;
        };
        if e.queued || e.finished {
            return;
        }
        e.job.near = near;
        e.queued = true;
        let Some(path) = picture_path(&e.job.shot) else {
            e.finished = true;
            return;
        };
        let class = if visible { ReadClass::Tile } else { ReadClass::Rest };
        if e.job.sources.is_some() {
            let side = e.job.tier.side();
            let mut target = falcon_decode::admission::Target::thumbnail(side.max(crate::THUMB_DIM));
            target.keep = side > crate::THUMB_DIM && !e.job.base_ready;
            if side > crate::THUMB_DIM && e.job.source_shape().is_some() {
                target.thumb = Some(CoverSize::Tile { device:e.job.device_size, fill:e.job.fill, limit:side });
            }
            let header = facts(&e.job);
            if matches!(header.kind_by_bytes, Some(falcon_decode::SrcKind::Tiff | falcon_decode::SrcKind::Png |
                    falcon_decode::SrcKind::Bmp | falcon_decode::SrcKind::Gif)) {
                let turns = crate::support::compose_turns(e.job.cache_key.auto_orient(),
                    falcon_decode::orientation_to_turns(header.orientation.unwrap_or(1)), e.job.cache_key.change.turns as u8);
                target.long = target.thumb.unwrap().turned(turns).side(e.job.source_shape());
            }
            let plan = crate::work_room::Plan::library(path, e.job.cache_key.stamp.filter(|_| e.job.shot.has_jpg), target, &header);
            if let Some(stamp) = e.job.cache_key.stamp.filter(|_| e.job.shot.has_jpg && header.preview.main_dims.is_some()) {
                crate::work_room::remember(path,stamp,header);
            }
            self.reads.picture(e.job.clone(), class, key.folder, key.row, path.to_owned(), plan, e.yielded);
            e.yielded = false;
        } else {
            self.reads.submit(e.job.clone(), class, key.folder, key.row, vec![path.to_owned()]);
        }
    }
    pub(crate) fn remember_with(&mut self, capture: Option<crate::support::date_cache_capture::Capture>) { self.heads.remember_with(capture); }

    /// Bounded background date requests. Called on the model worker after drains, not on the
    /// interface thread. `limit` limits records visited as well as reads asked; growth is resumed.
    /// True means another bounded scan can proceed immediately; false waits for a read or new view.
    pub(crate) fn queue_dates(&mut self, snapshot: &RollSnapshot, limit: usize) -> bool {
        self.mark_awaited_dates(snapshot);
        if matches!(snapshot.cut, crate::roll_model::Cut::Timeline(_)) && !snapshot.reads_timeline_dates() {
            if !self.dates_paused {
                self.dates_paused = true;
                self.date_plan = None;
                let dropped = self.heads.drop_queued_except(|key| self.entries.get(&key)
                    .is_some_and(|entry| !entry.queued && !entry.finished));
                if !dropped.is_empty() {
                    self.placement.revisit_batch();
                    for key in dropped {
                        self.head_asked.remove(&key);
                        if let Some(cursor) = self.date_cursor.get_mut(&key.folder) { *cursor = (*cursor).min(key.row); }
                    }
                }
            }
            self.dates_exhausted = true;
            return false;
        }
        self.dates_paused = false;
        self.dates_exhausted = false;
        let parked_wait = self.photo_waits.parked && self.dates_awaited != crate::roll_model::DatesAwaited::Nothing;
        // Old tile prerequisites remain queued. Keep the same 1,024-request window for
        // the awaited pass even if those unrelated heads already occupy the whole queue.
        let queue_limit = 1024 + if parked_wait && self.heads.queued() >= 1024usize.saturating_sub(limit) {
            self.heads.unawaited_queued()
        } else { 0 };
        let first_group = parked_wait && matches!(self.dates_awaited, crate::roll_model::DatesAwaited::Folders(_));
        // Folder rank zero only needs this group's unread dates, including its changed
        // files. Leave the whole-tree remembered/placement passes intact for their next user.
        if limit != 0 && !first_group {
            if self.queue_remembered_changes(snapshot, limit, queue_limit) { return false; }
            if self.queue_placement(snapshot, limit, queue_limit) { return false; }
        }
        if matches!(snapshot.cut, crate::roll_model::Cut::Timeline(_)) {
            let more = self.queue_timeline_dates(snapshot, self.date_visible.clone(), limit, queue_limit);
            self.dates_exhausted = limit != 0 && !more;
            return more;
        }
        let foreground: HashSet<_> = snapshot.order.slices.iter()
            .filter(|s| s.ranks.start < self.date_visible.end && self.date_visible.start < s.ranks.end)
            .flat_map(|s| s.folders.iter().copied()).collect();
        self.heads.reprioritize(|key| {
            (if self.entries.get(&key).is_some_and(|e| e.visible) { ReadClass::Tile }
                else if foreground.contains(&key.folder) { ReadClass::Date } else { ReadClass::Rest }, 0)
        });
        let mut visited = 0;
        let folders = snapshot.folders.iter().filter(|(ix, _)| foreground.contains(ix))
            .chain(snapshot.folders.iter().filter(|(ix, _)| !foreground.contains(ix)));
        for (&folder, node) in folders {
            if !snapshot.included_folders.contains(&folder) || first_group && !self.dates_awaited.covers(folder) { continue; }
            let start = self.date_cursor.get(&folder).copied().unwrap_or(0);
            for row in start..node.record.len() as u32 {
                if visited == limit || self.heads.queued() >= queue_limit {
                    self.date_cursor.insert(folder, row);
                    return limit != 0 && self.heads.queued() < queue_limit;
                }
                visited += 1;
                let key = PhotoKey { folder, row };
                if node.record.date(row as usize) == DateSlot::Unread && self.head_asked.insert(key)
                {
                    self.heads
                        .request(key, if foreground.contains(&folder) { ReadClass::Date } else { ReadClass::Rest }, &node.record, &node.path, folder);
                }
            }
            self.date_cursor.insert(folder, node.record.len() as u32);
        }
        self.dates_exhausted = !first_group;
        false
    }
    /// Deliver small previews as soon as they arrive, even while the sharp decode is still running.
    /// `emit` transfers ownership to the upload worker; no CPU pixel copy or GPU call happens here.
    pub(crate) fn drain(&mut self, slots: &impl Slots, mut emit: impl FnMut(Ready)) -> Updates {
        let mut updates = Updates::default();
        let mut near = Vec::new();
        self.heads.drain_facts(&mut |key, date, shape, facts| {
            self.placement.observed.insert(key, date);
            updates.dates.push((key, date, shape));
            if let Some(f) = facts {
                if self
                    .entries
                    .get(&key)
                    .is_some_and(|e| !e.queued && !e.finished)
                {
                    near.push((key, f.clone()));
                }
            } else if let Some(e) = self
                .entries
                .get_mut(&key)
                .filter(|e| !e.queued && !e.finished)
            {
                e.finished = true;
                let cloud = picture_path(&e.job.shot).is_some_and(|p| (self.gate)(p));
                self.empty.push(Ready {
                retained: 0,
                    key,
                    reservation: e.job.reservation,
                    tier: e.job.tier,
                    state: State::Empty,
                    terminal: false,
                    base_before_upgrade: false,
                    cloud,
                    none_coming: true,
                    frame: None,
                });
            }
        });
        for (key, facts) in near {
            let visible = self.entries.get(&key).is_some_and(|e| e.visible);
            self.queue(key, facts, visible);
        }
        for r in self.empty.drain(..) {
            if slots.is_current(r.reservation) {
                emit(r)
            }
        }
        // The decoder sends all pixels before Done. Accept Done first so any entry marked
        // finished in this drain also has every preceding pixel cached before another ask
        // can retire it. A later Done leaves the entry in flight until the next drain.
        let mut read_out = Vec::new();
        while let Ok(d) = self.done.try_recv() {
            if d.generation != self.reads.generation() {
                continue;
            }
            let Some(e) = self.entries.get_mut(&d.key.key) else {
                continue;
            };
            if e.job.ticket != d.key.ticket {
                continue;
            }
            if d.yielded && matches!(d.outcome, Outcome::Read(Err(_))) {
                e.queued = false;
                e.yielded = true;
                continue;
            }
            e.finished = true;
            e.job.picture_file.discard();
            if d.outcome == Outcome::Unavailable && slots.is_current(e.job.reservation) {
                emit(Ready {
                    retained: 0,
                    key: e.job.key,
                    reservation: e.job.reservation,
                    tier: e.job.tier,
                    state: State::Empty,
                    terminal: false,
                    base_before_upgrade: false,
                    cloud: true,
                    none_coming: true,
                    frame: None,
                });
            } else {
                read_out.push(e.job.key);
            }
        }
        // A single drive reader may just have handed its turn to a newly
        // requested header. Put the interrupted decode behind the resulting tiles.
        if !self.entries.values().any(|e| e.visible && !e.finished && !e.queued && !e.yielded) {
            let resume: Vec<_> = self.entries.iter().filter(|(_,e)| e.yielded)
                .map(|(&key,e)| (key,e.job.near.clone(),e.visible)).collect();
            for (key,near,visible) in resume { self.queue(key,near,visible); }
        }
        let generation = self.epoch.load(Ordering::Acquire);
        while let Ok(p) = self.pixels.try_recv() {
            if p.generation != generation {
                continue;
            }
            let Some(e) = self.entries.get_mut(&p.key) else {
                continue;
            };
            if e.job.ticket != p.ticket {
                continue;
            }
            let current = slots.is_current(e.job.reservation);
            let retained = p.packed.as_ref().map_or(0, |image| image.serial);
            if let Some(packed) = p.packed {
                // A shared base is complete in its own class even while its tile awaits an upgrade.
                let state = if p.class != e.job.tier && p.state == State::Soft { State::Sharp } else { p.state };
                self.store.lock().unwrap().insert(e.job.cache_key.at_class(p.class), state, packed,
                    current && e.visible, e.file_state, current.then_some(e.job.reservation));
            }
            if !current { continue; }
            e.offered = e.offered.max(p.state);
            emit(Ready {
                retained,
                key: p.key,
                reservation: e.job.reservation,
                tier: e.job.tier,
                state: p.state,
                base_before_upgrade: p.class == Tier::Medium && e.job.tier != Tier::Medium,
                terminal: p.terminal,
                cloud: false,
                none_coming: false,
                frame: Some(p.frame),
            });
        }
        // Only an actually empty tile needs the last-empty-frame signal for the new-photo glow.
        // An unsuccessful read may already have put a rough picture on this reservation.
        for key in read_out {
            let Some(e) = self.entries.get(&key).filter(|e| e.finished && e.offered == State::Empty) else { continue };
            if slots.is_current(e.job.reservation) {
                emit(Ready {
                    retained: 0,
                    key,
                    reservation: e.job.reservation,
                    tier: e.job.tier,
                    state: State::Empty,
                    terminal: false,
                    base_before_upgrade: false,
                    cloud: false,
                    none_coming: true,
                    frame: None,
                });
            }
        }
        updates.review_pages = self.drain_reviews();
        updates.placements = std::mem::take(&mut self.placement.ready);
        updates
    }

    pub(crate) fn reads_in_flight(&self) -> usize {
        self.entries.values().filter(|entry| !entry.finished).count()
    }

    pub(crate) fn picture_progress(&self, key: PhotoKey) -> PictureProgress {
        use PictureProgress::*;
        let Some(entry) = self.entries.get(&key) else { return NoDemand; };
        if entry.finished && entry.offered < State::Soft { NoPixels }
        else if entry.offered != State::Empty { UploadPending }
        else if entry.queued {
            if self.reads.is_queued(&entry.job) { Queued } else { Reading }
        } else if self.heads.is_queued(key) { Queued }
        else if self.heads.is_pending(key) { Reading }
        else { NoDemand }
    }

    pub(crate) fn drain_reviews(&mut self) -> Vec<crate::roll_model::ReviewPage> {
        let mut pages = Vec::new();
        while let Ok(done) = self.review_done.try_recv() {
            let job = done.key;
            let Some((serial, stamp)) = self.review_versions.get_mut(&job.folder) else { continue };
            if done.generation != self.reviews.generation() || job.serial != *serial { continue; }
            self.count_waits.remove(&job.folder);
            let rows = match done.outcome {
                Outcome::Read(PageRead::Unchanged) => { *stamp = job.previous; continue; }
                Outcome::Read(PageRead::Read { stamp: new, rows }) => { *stamp = new; rows }
                _ => None,
            };
            pages.push(crate::roll_model::ReviewPage {
                folder: job.folder, listing: job.record.listing_read, revision: job.revision,
                rows,
            });
        }
        pages
    }

    pub(crate) fn visible_reads_settled(&self) -> bool {
        self.entries.values().all(|entry| !entry.visible || entry.finished)
    }

    pub(crate) fn cancel_pixels(&mut self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.reads.cancel();
        for (&key, e) in &self.entries {
            if !e.queued && !e.finished {
                self.heads.raise(key, ReadClass::Rest);
            }
        }
        self.entries.clear();
        self.empty.clear();
        while self.pixels.try_recv().is_ok() {}
    }
    pub(crate) fn has_inline_dates(&self) -> bool { self.heads.has_inline_dates() }
    pub(crate) fn date_reads_idle(&self) -> bool { self.dates_exhausted && self.heads.idle() }
    /// Metadata scanning and placement are work even before a physical read starts. Discovery alone is not.
    pub(crate) fn date_work(&self) -> DateWork {
        DateWork { active: !self.date_reads_idle(), reads: self.heads.reads() }
    }
    pub(crate) fn publish_date_end(&self, capture: Option<&crate::support::date_cache_capture::Capture>, snapshot: &RollSnapshot) {
        if (snapshot.cut == crate::roll_model::Cut::Folder || snapshot.reads_timeline_dates()) && self.date_reads_idle() {
            if let Some(capture) = capture { capture.read_pass_ended(snapshot.folders.len()); }
        }
    }
    /// Accept already completed heads before cancelling the generation. No UI delivery is needed.
    pub(crate) fn finish_dates(&mut self) { self.heads.drain_facts(&mut |_, _, _, _| {}); }
    pub(crate) fn cancel(&mut self) {
        self.cancel_pixels();
        self.heads.cancel();
        self.reviews.cancel();
        self.head_asked.clear();
        self.review_asked.clear();
        self.count_waits.clear();
        self.visible_reviews.clear();
        self.review_versions.clear();
        self.date_cursor.clear();
        self.placement = placement::Placement::default();
        self.date_plan = None;
        self.date_visible = 0..0;
        self.set_awaited_dates(Default::default());
        self.dates_exhausted = false;
        self.dates_paused = false;
    }
}
impl Drop for ThumbService {
    fn drop(&mut self) {
        self.cancel();
    }
}
pub(crate) fn picture_path(shot: &Shot) -> Option<&Path> {
    shot.jpg
        .as_deref()
        .filter(|_| shot.has_jpg)
        .or(shot.raw.as_deref())
}

#[cfg(test)]
pub(crate) type ProductionDoor = Arc<dyn Fn(&Job, &mut Publish<'_>) -> Result<(), String> + Send + Sync>;
pub(crate) type Publish<'a> = dyn FnMut(State, Frame, Tier, Option<Arc<crate::shared_thumb::Display>>) -> bool + 'a;

/// Resolve the same 256 px source the filmstrip and grid request. A larger tile publishes
/// that source before its upgrade (a cold progressive JPEG above the sharp cap sends its first
/// scan and then its own size in its place). The head, base and upgrade can all use one open file.
pub(crate) fn decode_shared(job: &Job, publish: &mut Publish<'_>) -> Result<(), String> {
    let sources = job.sources.as_ref().expect("production thumbnail source");
    let facts = facts(job);
    let side = job.tier.side();
    let coverage = if job.shot.has_jpg && job.source_shape().is_some() {
        CoverSize::Tile { device: job.device_size, fill: job.fill, limit: side }
    } else {
        CoverSize::Long(side)
    };
    let target = TileSource { shot: &job.shot, tier: job.tier, output: job.output,
        auto: job.cache_key.auto_orient(), turns: job.cache_key.change.turns as u8, base_ready: job.base_ready, coverage };
    job.picture_file.use_file(|file| decode_tile(&target, sources, &facts, file, publish))
}

struct TileSource<'a> {
    shot: &'a Shot,
    tier: Tier,
    output: Gamut,
    auto: bool,
    turns: u8,
    base_ready: bool,
    coverage: CoverSize,
}

/// Both consumers use the same embedded preview, RAW fallback, display conversion and quarter-turns.
pub(crate) fn panel_frame(sources: &crate::shared_thumb::Sources, shot: &Shot, px: [u32; 2],
    output: Gamut, auto: bool, turns: u8, active: &dyn Fn() -> bool) -> Result<Frame, String> {
    let path = picture_path(shot).ok_or("no picture")?;
    if falcon_decode::file_is_cloud_placeholder(path) { return Err("picture is online-only".into()); }
    let mut file = std::fs::File::open(path).map_err(|_| "thumbnail could not be read")?;
    let role = if shot.has_jpg { FileRole::Finished } else { FileRole::Raw };
    let facts = falcon_decode::head::read_open_file_facts(path, role, &mut file);
    if !active() { return Err("thumbnail cancelled".into()); }
    let tier = tier_for(f64::from(px[0]), f64::from(px[1]));
    let target = TileSource { shot, tier, output, auto, turns, base_ready: false, coverage: CoverSize::Long(tier.side()) };
    let mut result = None;
    decode_tile(&target, sources, &facts, Some(file), &mut |state, mut frame, _, _| {
        if !active() { return false; }
        if state == State::Sharp {
            falcon_color::transform_rgba(&mut frame.rgba, frame.gamut, output);
            frame.gamut = output;
            result = Some(frame);
        }
        true
    })?;
    result.ok_or_else(|| "thumbnail could not be read".into())
}

fn refresh_replaced_jpeg(shot: &Shot, state: Option<kept::FileState>, facts: &HeadFacts,
    file: &mut Option<std::fs::File>) -> Result<Option<HeadFacts>, String> {
    if !shot.has_jpg || facts.kind_by_bytes != Some(falcon_decode::SrcKind::Jpeg) { return Ok(None); }
    let Some(open) = file else { return Ok(None); };
    let stamp = state.ok_or("missing finished picture")?;
    if stamp.matches_picture(open) { return Ok(None); }
    let path = picture_path(shot).ok_or("missing finished picture")?;
    if falcon_decode::file_is_cloud_placeholder(path) { return Err("picture is online-only".into()); }
    crate::head_service::source_opened();
    *open = std::fs::File::open(path).map_err(|_| "thumbnail could not be read")?;
    if !stamp.matches_picture(open) { return Err("picture changed before thumbnail read".into()); }
    let head = falcon_decode::head::try_finished_preview_head(shot, open).map_err(|e| e.to_string())?
        .filter(|h| h.facts.kind_by_bytes == Some(falcon_decode::SrcKind::Jpeg))
        .ok_or("finished picture changed format")?;
    Ok(Some(head.facts))
}

fn decode_tile(target: &TileSource, sources: &crate::shared_thumb::Sources, facts: &HeadFacts,
    mut file: Option<std::fs::File>, publish: &mut Publish<'_>) -> Result<(), String> {
    facts.preview.check_room().map_err(|e| e.to_string())?;
    let reader = roll_thumb::ThumbnailReader::current();
    let auto = target.auto;
    let upgrade = target.tier.side() > crate::THUMB_DIM;
    // One stamp for the retained handle, the shared gate and a possible upgrade (even when
    // the base is already visible). Never use the previous JPEG's ranges or turn on its replacement.
    let retained_jpeg = file.is_some() && target.shot.has_jpg && facts.kind_by_bytes == Some(falcon_decode::SrcKind::Jpeg);
    let state = (!upgrade || !target.base_ready || retained_jpeg).then(|| kept::FileState::read(target.shot)).flatten();
    let refreshed = refresh_replaced_jpeg(target.shot, state, facts, &mut file)?;
    let facts = refreshed.as_ref().unwrap_or(facts);
    // A cold pair retains only the covering fit when the source can be read
    // by rows. Other whole-picture formats reuse their original RGB source.
    let mut kept = None;
    if !upgrade || !target.base_ready {
        let mut shot = target.shot.clone();
        if shot.has_jpg { shot.raw = None; shot.has_raw = false; }
        let manual = target.turns;
        let mut active = true;
        let mut paired_frame = None;
        let mut existing = None;
        if !shot.has_jpg && shot.raw.is_some() && roll_thumb::can_try_library_preview(&shot, facts) {
            existing = sources.cached(&shot);
            if existing.is_none() && publish_indexed_raw(target, facts, file.take(), publish)? {
                return Ok(());
            }
        }
        let paired_size = |orientation| target.coverage.turned(crate::support::compose_turns(
            auto, falcon_decode::orientation_to_turns(orientation), manual));
        // With neither a cached base nor a stored copy, a progressive
        // JPEG can supply the soft step directly during the requested
        // stop. Do not run its scans a second time for a larger tile.
        let cap = sources.detail_cap();
        if upgrade && shot.has_jpg && falcon_decode::first_picture::progressive_tile(facts, cap) {
            existing = sources.cached(&shot);
            if existing.is_none() {
                let orientation = roll_thumb::local_base_orientation(&shot);
                let turns = crate::support::compose_turns(auto, crate::support::note_orientation(orientation), manual);
                let size = target.coverage.turned(turns);
                let frame = falcon_decode::first_picture::jpeg_tile(
                    &shot, file.as_mut(), reader, cap, size, facts.preview.main_dims, |soft| {
                        active = publish(State::Rough, turned(soft, turns), target.tier, None);
                    }
                ).map_err(|_| "thumbnail could not be read".to_string())?;
                if active {
                    publish(State::Sharp, turned(frame, turns), target.tier, None);
                }
                return Ok(());
            }
        }
        let photo = match existing {
            Some(photo) => photo,
            None => sources.get_from_head(&shot, state, facts, &mut file, reader,
                upgrade.then_some((&paired_size, &mut paired_frame)), upgrade.then_some(&mut kept), &mut |state, frame, orientation| {
                let base = crate::support::note_orientation(Some(orientation));
                let turns = crate::support::compose_turns(auto, base, manual);
                active = publish(state, turned(frame, turns), target.tier, None);
            }).map_err(|_| "thumbnail could not be read".to_string())?,
        };
        if !active { return Ok(()); }
        let orientation = photo.orientation.or_else(|| roll_thumb::local_base_orientation(&shot));
        let applied = crate::support::compose_turns(auto, crate::support::note_orientation(orientation), manual);
        let mut display = crate::shared_thumb::Display::new(photo, target.output, applied);
        // A main-image DCT stop can be up to 12.5% over its target.
        display.fit_atlas(crate::THUMB_DIM);
        let frame = display.frame(target.output);
        if !publish(if upgrade { State::Soft } else { State::Sharp }, frame, Tier::Medium, Some(Arc::new(display))) {
            return Ok(());
        }
        if let Some(frame) = paired_frame {
            publish(State::Sharp, turned(frame, applied), target.tier, None);
            return Ok(());
        }
    }
    if upgrade {
        let file = range_file(target.shot, facts, file)?;
        let frame = reader.covering_sized_kept(target.shot, facts, file, auto, target.coverage.turned(target.turns), kept.as_ref())
            .map_err(|_| "thumbnail could not be read".to_string())?;
        drop(kept);
        publish(State::Sharp, turned(frame, target.turns), target.tier, None);
    }
    Ok(())
}

/// RAW-only photos retain the Library's indexed preview and the photo decoder's own RAW
/// rendition. An indexed small image may appear while the larger RAW range is decoding.
fn publish_indexed_raw(target: &TileSource, facts: &HeadFacts, file: Option<std::fs::File>, publish: &mut Publish<'_>)
    -> Result<bool, String> {
    let upgrade = target.tier.side() > crate::THUMB_DIM;
    let side = if upgrade { target.tier.side() } else { crate::THUMB_DIM };
    let mut active = true;
    let mut base_shown = false;
    let finished = roll_thumb::try_raw_preview(target.shot, facts, file, side, target.auto, |sharp, frame| {
        let frame = turned(frame, target.turns);
        if upgrade && !base_shown && (sharp || frame.w.max(frame.h) >= crate::THUMB_DIM) {
            let (rgba, w, h) = falcon_decode::downscale_rgba(&frame.rgba, frame.w, frame.h, crate::THUMB_DIM);
            active = publish(State::Soft, Frame { rgba, w, h, gamut: frame.gamut }, Tier::Medium, None);
            base_shown = true;
            if !active || !sharp { return active; }
        }
        active = publish(if sharp { State::Sharp } else { State::Soft }, frame, target.tier, None);
        active
    }).map_err(|_| "thumbnail could not be read".to_string())?;
    Ok(!active || finished)
}

fn turned(mut frame: Frame, turns: u8) -> Frame {
    if turns != 0 {
        (frame.rgba, frame.w, frame.h) = falcon_decode::rotate_rgba(&frame.rgba, frame.w, frame.h, turns);
    }
    frame
}

fn facts(job: &Job) -> HeadFacts {
    HeadFacts {
        date: DateState::KnownAbsent,
        kind_by_bytes: job.near.kind_by_bytes,
        preview: job.near.preview.clone(),
        orientation: job.near.orientation,
        container_turn: job.near.container_turn,
        stored_dims: job.near.stored_dims,
        software: job.near.software.clone(),
        embedded: job.near.embedded.clone(),
        ..HeadFacts::default()
    }
}

pub(crate) fn decode(job: &Job, emit: &mut Emit<'_>) -> Result<(), String> {
    let facts = facts(job);
    job.picture_file.use_file(|mut file| {
        let state = file.as_ref().and_then(|_| kept::FileState::read(&job.shot));
        let refreshed = refresh_replaced_jpeg(&job.shot, state, &facts, &mut file)?;
        let facts = refreshed.as_ref().unwrap_or(&facts);
        let file = range_file(&job.shot, facts, file)?;
        roll_thumb::decode_with_orientation_from_file(&job.shot, facts, file, job.cache_key.auto_orient(), |_| job.tier.side(),
            |sharp, frame| emit(if sharp { State::Sharp } else { State::Soft }, turned(frame, job.cache_key.change.turns as u8)))
            .map_err(|_| "thumbnail could not be read".into())
    })
}

fn range_file(shot: &Shot, facts: &HeadFacts, file: Option<std::fs::File>) -> Result<Option<std::fs::File>, String> {
    if file.is_some() || !roll_thumb::can_try_library_preview(shot, facts) { return Ok(file); }
    let path = picture_path(shot).ok_or_else(|| "thumbnail could not be read".to_string())?;
    if falcon_decode::file_is_cloud_placeholder(path) { return Err("thumbnail could not be read".into()); }
    crate::head_service::source_opened();
    std::fs::File::open(path).map(Some).map_err(|_| "thumbnail could not be read".into())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "roll_thumbs/png3_tests.rs"]
mod png3_tests;

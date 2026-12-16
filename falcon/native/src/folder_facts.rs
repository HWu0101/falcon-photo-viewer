//! Background facts about folders outside the open photo list. Each surface owns its ticket.
//!
//! WHICH JOB RUNS NEXT AND WHAT IT WAITS FOR is said in one place: [`turn`]. This file queues the jobs
//! ([`Jobs`]), tells that module which rows each surface has in view ([`Ticket::view`]) and admits a request's rows
//! to the queues ([`Ticket::drain_with_cover_window`]).
use crate::{
    read_scheduler::{self, Drive},
    thumb_budget, thumb_width,
};
use std::{
    collections::{hash_map::Entry, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, OnceLock, Weak,
    },
};

mod covers;
mod keep;
mod listing;
pub(crate) use listing::revealed_tags;
mod probe;
pub(crate) use probe::{ProbeResult, SearchProbe};
mod stats;
pub(crate) use stats::perf_fields;
#[cfg(test)]
mod measure_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod tests;
mod turn;
mod worker;

/// Rows NOT IN VIEW admitted to the listing queue per ticket. A row in view is always admitted
/// ([`Ticket::admit_listings`]): three rows that wait for the Library's date reads must not keep it out.
const WINDOW: usize = 3;
/// Cover jobs admitted to the cover queue per ticket: the queue stays short, so a row that comes into view is not
/// behind a long line of this ticket's rows that left it.
pub(crate) const COVER_WINDOW: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Beside,
    Inside,
    One,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoverSize {
    #[default]
    Thumbnail,
    Card,
}

impl CoverSize {
    fn pixels(self) -> u32 {
        match self {
            Self::Thumbnail => crate::THUMB_DIM,
            Self::Card => 480,
        }
    }
}

pub struct Request {
    pub purpose: Purpose,
    pub folder: PathBuf,
    /// Values above three are treated as three.
    pub covers: u8,
    /// Target long side. Thumbnail (256 px) is the default and can reuse a kept Card cover.
    pub cover_size: CoverSize,
    /// Full paths to work first, in this order. All remaining folders follow in name order.
    pub first: Vec<PathBuf>,
}

impl Request {
    pub fn new(purpose: Purpose, folder: PathBuf) -> Self {
        Self { purpose, folder, covers: 0, cover_size: CoverSize::default(), first: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    Ordinary,
    Picks,
    Rejected,
    Export,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub own: Own,
    pub readable: bool,
    /// This list skips the directory's contents. Only an explicit open may fetch its names. Photo availability comes from Counts.
    pub cloud: bool,
}

pub enum Fact {
    Names(Arc<[Folder]>),
    /// Exact entry attributes for one of the paths supplied by a pinned list.
    Entry(Folder),
    /// The containing folder could not be enumerated, or a named row failed its own listing.
    Unreadable(PathBuf),
    Counts {
        folder: PathBuf,
        counts: Counts,
    },
    Marks {
        folder: PathBuf,
        marks: Marks,
    },
    /// A readable pin's review data could not be read.
    PinMarksUnavailable(PathBuf),
    Cover {
        folder: PathBuf,
        slot: u8,
        result: Cover,
    },
}

#[derive(Clone)]
pub enum Cover {
    /// Colour-managed and turned on the worker. The interface can pass this straight to Image::from_rgba8.
    Picture(slint::SharedPixelBuffer<slint::Rgba8Pixel>),
    CloudOnly,
    Failed,
    NoPhoto,
}

#[derive(Clone)]
pub struct Counts {
    pub photos: usize,
    /// Own photos with an online-only file (either partner of a pair), from their listed entries.
    pub online_only: usize,
    pub with_raw: usize,
    pub finished_only: usize,
    pub folders: usize,
    pub own_folders: usize,
    pub children: Arc<[Folder]>,
}

impl Counts {
    /// All of this folder's own photos are online-only and there is at least one.
    /// The directory's own recall bit is carried by Folder::cloud.
    pub fn photos_all_online_only(&self) -> bool {
        self.photos > 0 && self.online_only == self.photos
    }

    fn from_shots(shots: &[falcon_decode::Shot], children: Arc<[Folder]>) -> Self {
        let mut with_raw = 0;
        let mut online_only = 0;
        for shot in shots {
            with_raw += usize::from(shot.has_raw);
            online_only += usize::from(shot.cloud_placeholder);
        }
        Self::from_listing(shots.len(), with_raw, online_only, children)
    }

    fn from_listing(photos: usize, with_raw: usize, online_only: usize, children: Arc<[Folder]>) -> Self {
        let own_folders = children.iter().filter(|c| c.own != Own::Ordinary).count();
        Self {
            photos,
            online_only,
            with_raw,
            finished_only: photos - with_raw,
            folders: children.len() - own_folders,
            own_folders,
            children,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: f32,
    pub reject: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Marks {
    pub positions: Arc<[Mark]>,
    pub picks: usize,
    pub rejects: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TicketId(u64);

pub struct Answer {
    pub ticket: TicketId,
    pub fact: Fact,
}

pub(crate) type Pixels = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

#[cfg(test)]
type EntryProbe = dyn Fn(&Path, &(dyn Fn() -> bool + Sync)) -> Folder + Send + Sync;

/// The page can release its strong pixel reference when a card goes off screen.
/// The public facts answer still carries the same directly drawable pixel buffer.
pub(crate) struct Received {
    pub fact: Fact,
    pub kept: Weak<Pixels>,
    pub cover_size: CoverSize,
}

#[derive(Clone)]
pub struct FolderFacts {
    names: turn::Turns<NamesJob>,
    jobs: Jobs,
    gates: Gates,
    probes: Arc<probe::Service>,
    search: Arc<SearchWork>,
    stats: Arc<stats::Stats>,
    /// The rows each surface has in view (`turn`).
    screen: Arc<turn::Screen>,
}

/// The listing queue and the cover queue of one surface group (the tree, the menus and the pages; the search list).
/// A [`Job::Cover`] goes to the cover queue, everything else to the listing queue.
#[derive(Clone)]
struct Jobs {
    listings: turn::Turns<Job>,
    covers: turn::Turns<covers::Job>,
}

impl Jobs {
    /// The two queues; their worker threads start with the first job of each.
    fn start(
        thread: &'static str,
        gates: &Gates,
        screen: &Arc<turn::Screen>,
        stats: &Arc<stats::Stats>,
        reader: covers::Reader,
        peek: fn(&Path) -> crate::review_peek::ReviewPeek,
        keep: &Arc<keep::Keep>,
    ) -> Self {
        // One order of asking for both, so a test's fence in the listing queue holds back the covers asked after it.
        let asked = Arc::<turn::Asked>::default();
        let listings = {
            let (keep, stats) = (keep.clone(), stats.clone());
            turn::Turns::new(stats::Stage::Listing, gates.clone(), screen.clone(), stats.clone(), asked.clone(), move |worker| {
                let (keep, stats) = (keep.clone(), stats.clone());
                // A window can still open if a background thread is unavailable. The job then comes back to its
                // ticket, which gives the request an Unreadable result through its normal drain.
                std::thread::Builder::new().name(thread.into()).spawn(move || worker::run(worker, peek, &keep, &stats)).is_ok()
            })
        };
        let covers = {
            let (keep, stats, budget) = (keep.clone(), stats.clone(), gates.clone());
            turn::Turns::new(stats::Stage::Cover, gates.clone(), screen.clone(), stats.clone(), asked, move |worker| {
                covers::start(worker, reader.clone(), budget.pixel_budget(), keep.clone(), peek, stats.clone())
            })
        };
        Self { listings, covers }
    }

    /// The job comes back, boxed (it is large), when its queue has closed.
    fn send(&self, job: Job) -> Result<(), mpsc::SendError<Box<Job>>> {
        match job {
            Job::Cover(job) => {
                let sent = self.covers.send(job).map_err(|mpsc::SendError(job)| mpsc::SendError(Box::new(Job::Cover(job))));
                #[cfg(test)]
                if sent.is_ok() {
                    self.listings.tally().submitted.fetch_add(1, Ordering::Relaxed);
                }
                sent
            }
            job => self.listings.send(job).map_err(|mpsc::SendError(job)| mpsc::SendError(Box::new(job))),
        }
    }
}

struct SearchWork {
    jobs: OnceLock<Jobs>,
    reader: covers::Reader,
    peek: fn(&Path) -> crate::review_peek::ReviewPeek,
    keep: Arc<keep::Keep>,
    probes: OnceLock<probe::Service>,
}

/// The selected cover's source can outlive the keep's display pixels.
pub(crate) struct SearchCover(covers::Offer);

/// Each ticket uses its service's scheduling gates. The app reads the live process state.
#[derive(Clone)]
enum Gates {
    Process,
    #[cfg(test)]
    Private(Arc<TestGates>),
}

impl Gates {
    fn check_pin(&self, path: &Path, cancelled: &(dyn Fn() -> bool + Sync)) -> Folder {
        match self {
            Self::Process => listing::one(path, cancelled),
            #[cfg(test)]
            Self::Private(gates) => (gates.pin_probe)(path, cancelled),
        }
    }

    // The four things a folder job can wait for. `turn::held` says which job waits for which.

    /// A read for what the person looks at runs on `drive`: the photo on screen, the photo view's on-screen
    /// thumbnails, the open folder's scan, a Library tile, a clicked photo, a hover preview.
    fn screen_read(&self, drive: Drive) -> bool {
        match self {
            Self::Process => read_scheduler::ForegroundRead::screen_read(drive),
            #[cfg(test)]
            Self::Private(gates) => gates.foreground.load(Ordering::Acquire),
        }
    }

    /// One of those, or a date read of the Library, runs on `drive`.
    fn any_read(&self, drive: Drive) -> bool {
        match self {
            Self::Process => read_scheduler::ForegroundRead::any_read(drive),
            #[cfg(test)]
            Self::Private(gates) => gates.foreground.load(Ordering::Acquire) || gates.dates.load(Ordering::Acquire),
        }
    }

    /// A gesture moves the photo view.
    fn moving(&self) -> bool {
        match self {
            Self::Process => thumb_width::moving(),
            #[cfg(test)]
            Self::Private(gates) => gates.moving.get(),
        }
    }

    /// Every seat of the photo view's thumbnail workers is taken.
    fn seats_full(&self) -> bool {
        let (seats, width) = self.cover_seats();
        let working = seats.working();
        working != 0 && working >= width()
    }

    fn cover_seats(&self) -> (&thumb_width::Seats, fn() -> usize) {
        match self {
            Self::Process => (&thumb_width::SEATS, thumb_width::seat_width_now),
            #[cfg(test)]
            Self::Private(gates) => (&gates.seats, TestGates::seat_width),
        }
    }

    fn pixel_budget(&self) -> Arc<thumb_budget::PixelBudget> {
        match self {
            Self::Process => thumb_budget::shared(),
            #[cfg(test)]
            Self::Private(gates) => gates.pixels.clone(),
        }
    }

    #[cfg(test)]
    fn private_for_test() -> Self {
        Self::Private(Arc::new(TestGates::new()))
    }
}

#[cfg(test)]
struct TestGates {
    foreground: AtomicBool,
    /// A date read of the Library runs.
    dates: AtomicBool,
    moving: thumb_width::Switch,
    seats: thumb_width::Seats,
    pixels: Arc<thumb_budget::PixelBudget>,
    pin_probe: Arc<EntryProbe>,
}

#[cfg(test)]
impl TestGates {
    fn new() -> Self {
        Self {
            foreground: AtomicBool::new(false),
            dates: AtomicBool::new(false),
            moving: thumb_width::Switch::new(),
            seats: thumb_width::Seats::new(Self::seat_width),
            pixels: Arc::new(thumb_budget::PixelBudget::new(1024 * 1024)),
            pin_probe: Arc::new(listing::one),
        }
    }

    fn seat_width() -> usize {
        1
    }

    fn set_foreground(&self, busy: bool) {
        self.foreground.store(busy, Ordering::Release);
        read_scheduler::wake_rest_reads();
    }

    fn set_dates(&self, busy: bool) {
        self.dates.store(busy, Ordering::Release);
        read_scheduler::wake_rest_reads();
    }
}

// Each request has its own return channel. Dropping or replacing a ticket also discards results
// which were already sent but have not yet been drawn.
pub struct Ticket {
    service: FolderFacts,
    route: Route,
    inbox: Receiver<Message>,
    rows: Arc<[Folder]>,
    names_working: bool,
    pinned: Option<Pinned>,
    /// A mounted volume can end the tree before the filesystem path runs out of parents.
    pub(crate) volume_root: Option<PathBuf>,
    listing_pending: VecDeque<usize>,
    priority_before_names: Option<Vec<PathBuf>>,
    cover_pending: VecDeque<(PathBuf, covers::Offer)>,
    // Counts for these ordinary tree rows offer their first picture from the same listing.
    visible_covers: HashSet<PathBuf>,
    preparing_cover: HashSet<PathBuf>,
    sibling_ticket: Option<TicketId>,
    // A surface may keep resolved source identities for restoring or sharpening visible covers.
    sources: Option<HashMap<PathBuf, covers::Offer>>,
    cover_size: CoverSize,
    covers: u8,
    /// The surface keeps the pictures it is given as thumbnails ([`Ticket::fit_covers`]).
    fit: bool,
    working: usize,
    covers_working: usize,
}

struct Pinned {
    probes: probe::Batch,
    first: Vec<PathBuf>,
    checking: HashMap<PathBuf, Check>,
    refresh: Option<PinCheck>,
    retained: HashSet<PathBuf>,
    readable: HashMap<PathBuf, Arc<AtomicBool>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PinCheck {
    Availability,
    Details,
}

struct Check {
    index: usize,
    kind: PinCheck,
    slow: bool,
    repeat: bool,
}

#[derive(Clone)]
struct Route {
    id: TicketId,
    live: Arc<AtomicBool>,
    out: Sender<Message>,
    gates: Gates,
    // A recheck can retire one card's work independently of the ticket's other cards.
    pin: Option<Arc<AtomicBool>>,
    /// The job's place in its queue, once a worker has taken it (`turn`): what it waits for is asked there.
    seat: Option<Arc<turn::Seat>>,
}

impl Route {
    fn cancelled(&self) -> bool {
        !self.live.load(Ordering::Acquire)
            || self.pin.as_ref().is_some_and(|live| !live.load(Ordering::Acquire))
    }

    /// Whether the job must wait before it does `wait` (`turn`, rule 3).
    fn held(&self, wait: turn::Wait) -> bool {
        match &self.seat {
            Some(seat) => seat.held(wait),
            None => turn::held(&self.gates, wait, Drive::EVERY, || false),
        }
    }

    /// Whether the job's folder is a row in view now.
    fn on_screen(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.on_screen())
    }

    /// Waits until `ready` gives a value, giving the job's turn away meanwhile (`turn`, rule 4); `None` when the
    /// job was cancelled.
    fn wait_until<T>(&self, ready: impl Fn() -> Option<T>) -> Option<T> {
        match &self.seat {
            Some(seat) => seat.wait_until(&|| self.cancelled(), ready),
            None => read_scheduler::wait_for_rest(|| if self.cancelled() { Some(None) } else { ready().map(Some) }),
        }
    }

    /// Waits until the job may do `wait`, or was cancelled.
    fn wait(&self, wait: turn::Wait) {
        self.wait_until(|| (!self.held(wait)).then_some(()));
    }

    /// A catalogue calls this between entries. Nothing in the open-folder path waits for us.
    fn yield_to_foreground(&self) -> bool {
        self.wait(turn::Wait::Disk);
        self.cancelled()
    }

    fn send(&self, message: Message) {
        if !self.cancelled() {
            self.send_completion(message);
        }
    }

    /// Even retired rows must settle their outstanding detail and cover slots.
    fn send_completion(&self, message: Message) {
        if self.live.load(Ordering::Acquire) {
            let message = match &self.pin {
                Some(live) => Message::Pinned(live.clone(), Box::new(message)),
                None => message,
            };
            let _ = self.out.send(message);
        }
    }
}

enum Message {
    Names(Arc<[Folder]>, VecDeque<usize>, Option<PathBuf>),
    NamesFailed(PathBuf),
    Fact(Fact),
    Picture { folder: PathBuf, slot: u8, pixels: Arc<Pixels>, size: CoverSize },
    Finished(PathBuf, Option<covers::Offer>),
    CoverDone(Option<(PathBuf, covers::Offer)>),
    Pinned(Arc<AtomicBool>, Box<Message>),
}

enum NamesJob {
    #[cfg(test)]
    Inspect(Box<dyn FnOnce() + Send>),
    Read(Route, Request, bool),
}

impl turn::Work for NamesJob {
    fn folder(&self) -> Option<&Path> {
        match self {
            #[cfg(test)]
            Self::Inspect(_) => None,
            Self::Read(_, request, _) => Some(&request.folder),
        }
    }

    fn cancelled(&self) -> bool {
        match self {
            #[cfg(test)]
            Self::Inspect(_) => false,
            Self::Read(route, ..) => route.cancelled(),
        }
    }
}

#[derive(Clone, Copy)]
enum FolderRead {
    Details(u8),
    VisibleRow,
    CoverOnly,
}

enum Job {
    #[cfg(test)]
    Inspect(Box<dyn FnOnce() + Send>),
    Folder { route: Route, path: PathBuf, read: FolderRead },
    Cover(covers::Job),
}

impl turn::Work for Job {
    fn folder(&self) -> Option<&Path> {
        match self {
            #[cfg(test)]
            Self::Inspect(_) => None,
            Self::Folder { path, .. } => Some(path),
            Self::Cover(job) => Some(&job.folder),
        }
    }

    fn cancelled(&self) -> bool {
        match self {
            #[cfg(test)]
            Self::Inspect(_) => false,
            Self::Folder { route, .. } => route.cancelled(),
            Self::Cover(job) => job.route.cancelled(),
        }
    }
}

impl FolderFacts {
    pub(crate) fn new(output: Arc<AtomicU32>, auto_orient: Arc<AtomicBool>) -> Self {
        let service = Self::with_keep(
            covers::Reader::new(output, auto_orient),
            crate::review_peek::review_peek,
            Arc::new(keep::Keep::default()),
            Gates::Process,
        );
        stats::set_app(&service.stats);
        service
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        let reader = covers::Reader::new(Default::default(), Arc::new(AtomicBool::new(true)));
        Self::with_readers(reader, crate::review_peek::review_peek)
    }

    #[cfg(test)]
    pub(crate) fn for_test_with_pin_probe(
        probe: impl Fn(&Path, &(dyn Fn() -> bool + Sync)) -> Folder + Send + Sync + 'static,
    ) -> Self {
        let reader = covers::Reader::new(Default::default(), Arc::new(AtomicBool::new(true)));
        let gates = Gates::Private(Arc::new(TestGates { pin_probe: Arc::new(probe), ..TestGates::new() }));
        Self::with_keep(reader, crate::review_peek::review_peek, Arc::new(keep::Keep::default()), gates)
    }

    /// The three queues' state, for a row that waited too long.
    #[cfg(test)]
    pub(crate) fn dump(&self) -> String {
        format!(
            "names: {}
listings: {}
covers: {}
memory: {} decodes waiting",
            self.names.dump(),
            self.jobs.listings.dump(),
            self.jobs.covers.dump(),
            self.gates.pixel_budget().waiting(),
        )
    }

    #[cfg(test)]
    pub(crate) fn listing_count(&self) -> usize {
        tests::activity(self).1
    }

    /// The cover jobs handed to the cover worker so far (the tree's and the cards'; not the search list's).
    #[cfg(test)]
    pub(crate) fn cover_job_count(&self) -> usize {
        tests::cover_jobs(self)
    }

    #[cfg(test)]
    fn with_readers(reader: covers::Reader, peek: fn(&Path) -> crate::review_peek::ReviewPeek) -> Self {
        Self::with_keep(reader, peek, Arc::new(keep::Keep::default()), Gates::private_for_test())
    }

    fn with_keep(
        reader: covers::Reader,
        peek: fn(&Path) -> crate::review_peek::ReviewPeek,
        keep: Arc<keep::Keep>,
        gates: Gates,
    ) -> Self {
        let stats = Arc::new(stats::Stats::default());
        let screen = Arc::new(turn::Screen::default());
        let names = {
            let (keep, stats) = (keep.clone(), stats.clone());
            turn::Turns::new(stats::Stage::Names, gates.clone(), screen.clone(), stats.clone(), Arc::default(), move |worker| {
                let (keep, stats) = (keep.clone(), stats.clone());
                std::thread::Builder::new()
                    .name("falcon-folder-names".into())
                    .spawn(move || worker::run_names(worker, &keep, &stats))
                    .is_ok()
            })
        };
        let jobs = Jobs::start("falcon-folder-facts", &gates, &screen, &stats, reader.clone(), peek, &keep);
        let search = Arc::new(SearchWork {
            jobs: OnceLock::new(),
            reader: reader.clone(),
            peek,
            keep,
            probes: OnceLock::new(),
        });
        let probes = Arc::new(probe::Service::new(gates.clone()));
        Self { names, jobs, gates, probes, search, stats, screen }
    }

    pub(crate) fn window_returned(&self) { self.search.keep.window_returned(); }

    pub(crate) fn cover_generation(&self) -> u64 { self.search.keep.generation() }

    /// Opens an independent request. Other surfaces keep their tickets.
    pub fn request(&self, request: Request) -> Ticket {
        self.start_request(request, false)
    }

    /// Return Names and finish. The tree can pass individual visible rows to inside_listed later.
    pub(crate) fn names_only(&self, request: Request) -> Ticket {
        self.start_request(request, true)
    }

    fn start_request(&self, request: Request, names_only: bool) -> Ticket {
        let mut ticket = self.ticket(request.covers);
        ticket.cover_size = request.cover_size;
        ticket.names_working = true;
        if let Err(mpsc::SendError(NamesJob::Read(_, request, _))) =
            self.names.send(NamesJob::Read(ticket.route.clone(), request, names_only))
        {
            ticket.route.send(Message::NamesFailed(request.folder));
        }
        ticket
    }

    /// Continue an Inside listing from the direct children already delivered in Counts.
    /// The caller can pass just the visible cells. No second Names or parent read is needed.
    /// `on_screen`: the rows are in view now.
    pub(crate) fn inside_listed(&self, rows: Arc<[Folder]>, on_screen: bool) -> Ticket {
        self.listed(rows, false, on_screen)
    }

    /// The tree's rows in view that another request named: their counts, and with `visible_covers` a first picture.
    pub(crate) fn listed_rows(&self, rows: Arc<[Folder]>, visible_covers: bool) -> Ticket {
        self.listed(rows, visible_covers, true)
    }

    fn listed(&self, rows: Arc<[Folder]>, visible_covers: bool, on_screen: bool) -> Ticket {
        let mut ticket = self.ticket(0);
        if visible_covers {
            ticket.visible_covers.extend(rows.iter().map(|row| row.path.clone()));
            ticket.fit = true;
        }
        if on_screen {
            let shown: Vec<PathBuf> = rows.iter().map(|row| row.path.clone()).collect();
            self.screen.show(ticket.id(), &shown);
        }
        ticket.listing_pending.extend((0..rows.len()).filter(|&i| rows[i].readable));
        ticket.rows = rows;
        ticket.admit_listings(&|_| true, WINDOW);
        ticket
    }

    /// A visible tree row already named by another family can need a cover after its count arrives.
    pub(crate) fn listed_cover(&self, path: PathBuf) -> Ticket {
        let mut ticket = self.viewport_ticket(1, &path);
        ticket.list_folder(path, FolderRead::CoverOnly);
        ticket
    }

    /// A request for one row of the Folders panel's tree that is in view: `row`.
    fn viewport_ticket(&self, covers: u8, row: &Path) -> Ticket {
        let mut ticket = self.ticket(covers);
        ticket.route.pin = Some(Arc::new(AtomicBool::new(true)));
        ticket.fit = true;
        self.screen.show(ticket.id(), &[row.to_owned()]);
        ticket
    }

    /// Probe search roots and named pins without queuing any details.
    pub(crate) fn search_probe(&self, paths: Vec<PathBuf>) -> SearchProbe {
        self.search_probes().search(paths, false)
    }

    /// Resolve a pasted directory or a file's containing directory off the interface thread.
    pub(crate) fn paste_probe(&self, path: PathBuf) -> SearchProbe {
        self.search_probes().search(vec![path], true)
    }

    fn search_probes(&self) -> &probe::Service {
        self.search.probes.get_or_init(|| probe::Service::new(self.gates.clone()))
    }

    /// Request counts, marks and one 256 px cover for a row already in the search viewport.
    pub(crate) fn search_row(&self, row: Folder) -> Ticket {
        let mut ticket = self.search_ticket(1, &row.path);
        if row.readable {
            ticket.listing_pending.push_back(0);
        }
        ticket.rows = Arc::from([row]);
        ticket.keep_cover_sources();
        ticket.admit_listings(&|_| true, WINDOW);
        ticket
    }

    /// Restore an evicted picture without listing the folder again.
    pub(crate) fn restore_search_cover(&self, path: &Path, source: &SearchCover) -> Ticket {
        let mut ticket = self.search_ticket(0, path);
        ticket.send_cover(path.to_owned(), source.0.clone(), [true, false, false], CoverSize::Thumbnail);
        ticket
    }

    /// A request for one row of the search list that is in view: `row`.
    fn search_ticket(&self, covers: u8, row: &Path) -> Ticket {
        let jobs = self.search.jobs.get_or_init(|| {
            let mut reader = self.search.reader.clone();
            reader.sources = Default::default(); // independent source locks for the search's quiet covers
            // Queues of its own: the front page's and the title menu's rows are never in one line with the search's.
            Jobs::start("falcon-search-facts", &self.gates, &self.screen, &self.stats, reader, self.search.peek, &self.search.keep)
        });
        let mut ticket = self.ticket(covers);
        ticket.service.jobs = jobs.clone();
        ticket.fit = true;
        self.screen.show(ticket.id(), &[row.to_owned()]);
        ticket
    }

    /// Paths already named by the store. Only probes that find a readable entry can queue details.
    pub(crate) fn pinned(&self, paths: Vec<PathBuf>) -> Ticket {
        let mut ticket = self.ticket(3);
        ticket.pinned = Some(Pinned {
            probes: self.probes.batch(),
            first: Vec::new(),
            checking: HashMap::new(),
            refresh: Some(PinCheck::Availability),
            retained: HashSet::new(),
            readable: HashMap::new(),
        });
        let rows: Arc<[Folder]> = paths.into_iter().map(|path| Folder {
            name: listing::label(&path), path, readable: false, cloud: false, own: Own::Ordinary,
        }).collect();
        ticket.names_working = true;
        ticket.route.send(Message::Names(rows, VecDeque::new(), None));
        ticket
    }

    fn ticket(&self, covers: u8) -> Ticket {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (out, inbox) = mpsc::channel();
        let route = Route {
            id: TicketId(NEXT.fetch_add(1, Ordering::Relaxed)),
            live: Arc::new(AtomicBool::new(true)),
            out,
            gates: self.gates.clone(),
            pin: None,
            seat: None,
        };
        Ticket {
            service: self.clone(),
            route,
            inbox,
            rows: Arc::from([]),
            names_working: false,
            pinned: None,
            volume_root: None,
            listing_pending: VecDeque::new(),
            priority_before_names: None,
            cover_pending: VecDeque::new(),
            visible_covers: HashSet::new(),
            preparing_cover: HashSet::new(),
            sibling_ticket: None,
            sources: None,
            cover_size: CoverSize::default(),
            covers: covers.min(3),
            fit: false,
            working: 0,
            covers_working: 0,
        }
    }
}

impl Ticket {
    pub(crate) fn take_search_cover(&mut self, path: &Path) -> Option<SearchCover> {
        self.sources.as_mut()?.remove(path).map(SearchCover)
    }

    pub(crate) fn keep_cover_sources(&mut self) {
        self.sources = Some(HashMap::new());
    }

    /// The surface keeps the pictures it is given as thumbnails (the Folders panel's store, `folder_thumbs`): a
    /// larger picture the service holds is made a thumbnail on the cover worker, never on the interface thread.
    /// A request that takes this one's place ([`Self::replace`]) keeps it.
    pub(crate) fn fit_covers(&mut self) {
        self.fit = true;
    }

    /// A fresh Names for the same sibling group can keep completed off-screen rows.
    /// Carry their resolved sources across the cancellation, without retaining their pixels.
    pub(crate) fn replace_keeping_sources(&mut self, request: Request) {
        let sources = self.sources.take();
        self.replace(request);
        self.sources = sources;
    }

    /// Check the current entries and carry forward the resolved cover offers for surviving paths.
    pub(crate) fn replace_pinned_keeping_sources(
        &mut self,
        paths: Vec<PathBuf>,
        complete: impl Fn(&Path, bool) -> bool,
    ) {
        let retained: HashSet<_> = paths.iter().collect();
        let mut sources = self.sources.take().unwrap_or_default();
        sources.retain(|path, _| retained.contains(path));
        let complete = paths.iter().filter(|p| complete(p, sources.contains_key(*p))).cloned().collect();
        let mut ticket = self.service.pinned(paths);
        ticket.pinned.as_mut().expect("pinned ticket").retained = complete;
        ticket.sources = Some(sources);
        self.hand_over(&mut ticket);
        *self = ticket;
    }

    /// `next` takes this request's place on the same surface: the rows in view are the same rows.
    fn hand_over(&mut self, next: &mut Ticket) {
        next.fit = self.fit;
        self.service.screen.hand_over(self.id(), next.id());
    }

    fn retire_pin(&mut self, folder: &Path) {
        let Some(pinned) = &mut self.pinned else { return };
        if let Some(live) = pinned.readable.remove(folder) {
            live.store(false, Ordering::Release);
            read_scheduler::wake_rest_reads();
            self.listing_pending.retain(|&i| self.rows[i].path != folder);
            self.cover_pending.retain(|(path, _)| path != folder);
        }
        if let Some(sources) = &mut self.sources {
            sources.remove(folder);
        }
    }

    pub(crate) fn recheck_pins(&mut self) {
        if let Some(pinned) = &mut self.pinned {
            pinned.refresh.get_or_insert(PinCheck::Availability);
        }
    }

    pub(crate) fn refresh_pin_details(&mut self) {
        if let Some(pinned) = &mut self.pinned {
            pinned.refresh = Some(PinCheck::Details);
        }
    }

    pub(crate) fn pin_probe_is_slow(&self, path: &Path) -> bool {
        self.pinned.as_ref().and_then(|pinned| pinned.checking.get(path)).is_some_and(|check| check.slow)
    }

    fn drain_pins(&mut self) -> Vec<Folder> {
        let Some(pinned) = &mut self.pinned else { return Vec::new() };
        let mut paths = Vec::new();
        if let Some(kind) = pinned.refresh.take() {
            for (index, row) in self.rows.iter().enumerate() {
                match pinned.checking.entry(row.path.clone()) {
                    Entry::Vacant(entry) => {
                        entry.insert(Check { index, kind, slow: false, repeat: false });
                        paths.push(row.path.clone());
                    }
                    // A fresh event can recheck the other cards immediately. Queue just one
                    // follow-up for a path already being checked, without holding another worker.
                    Entry::Occupied(mut entry) => entry.get_mut().repeat = true,
                }
            }
        }
        let mut entries = Vec::new();
        for answer in pinned.probes.inbox.try_iter() {
            match answer {
                probe::Answer::Entry(row) => {
                    let check = pinned.checking.remove(&row.path).expect("one answer per queued probe");
                    if check.repeat {
                        pinned.checking.insert(row.path.clone(), Check { index: check.index, kind: PinCheck::Availability, slow: false, repeat: false });
                        paths.push(row.path.clone());
                    }
                    entries.push((check, row));
                }
                probe::Answer::Slow(path) => {
                    if let Some(check) = pinned.checking.get_mut(&path) {
                        check.slow = true;
                    }
                }
                probe::Answer::Search(..) => unreachable!("a pin batch only receives pin answers"),
            }
        }
        pinned.probes.queue(paths, &pinned.first);
        for (check, row) in &entries {
            let pinned = self.pinned.as_mut().expect("pinned ticket");
            let kept = pinned.retained.remove(&row.path);
            if row.readable {
                let newly_readable = if let Entry::Vacant(entry) = pinned.readable.entry(row.path.clone()) {
                    entry.insert(Arc::new(AtomicBool::new(true)));
                    true
                } else {
                    false
                };
                if check.kind == PinCheck::Details || (newly_readable && !kept) {
                    self.listing_pending.push_back(check.index);
                }
            } else {
                self.retire_pin(&row.path);
            }
        }
        entries.into_iter().map(|(_, row)| row).collect()
    }

    /// Called after the new Names and before admitting any listings. Remove rows for which
    /// the surface already has the complete answer. Drop sources for gone or refreshed rows.
    pub(crate) fn reuse_completed(&mut self, complete: impl Fn(&Folder, bool) -> bool) {
        let Some(sources) = &mut self.sources else { return };
        let mut previous = std::mem::take(sources);
        self.listing_pending.retain(|&i| {
            let row = &self.rows[i];
            if !complete(row, previous.contains_key(&row.path)) { return true; }
            if let Some(source) = previous.remove(&row.path) {
                sources.insert(row.path.clone(), source);
            }
            false
        });
    }

    /// A second cover pass for these same resolved slots, with its own cancellation guard.
    /// It never re-asks for Names, Counts or Marks and holds no pixels between passes.
    pub(crate) fn further_covers(&self, folder: &Path, slots: [bool; 3], size: CoverSize) -> Option<Ticket> {
        let offer = self.sources.as_ref()?.get(folder)?.clone();
        let mut ticket = self.service.ticket(0);
        ticket.send_cover(folder.to_owned(), offer, slots, size);
        Some(ticket)
    }

    pub(crate) fn collect_visible_covers(&mut self, paths: &HashSet<PathBuf>) {
        self.visible_covers.clone_from(paths);
        self.cover_pending.retain(|(path, _)| paths.contains(path));
    }

    pub(crate) fn preparing_cover(&self, path: &Path) -> bool { self.preparing_cover.contains(path) }

    pub(crate) fn has_offer(&self, path: &Path) -> bool {
        self.cover_pending.iter().any(|(p, _)| p == path)
    }

    pub(crate) fn restore_visible_cover(&self, path: &Path) -> Option<Ticket> {
        let offer = self.sources.as_ref()?.get(path)?.clone();
        let mut ticket = self.service.viewport_ticket(0, path);
        ticket.send_cover(path.to_owned(), offer, [true, false, false], CoverSize::Thumbnail);
        Some(ticket)
    }

    pub(crate) fn visible_cover(&mut self, path: &Path, sibling: bool) -> Option<Ticket> {
        let i = self.cover_pending.iter().position(|(p, _)| p == path)?;
        let mut ticket = self.service.viewport_ticket(0, path);
        let offer = if sibling {
            // Leave the original pending until this visible request finishes. A cancelled sibling
            // can still be filled by its family's ordinary background pass when the view settles.
            ticket.sibling_ticket = Some(self.id());
            ticket.keep_cover_sources();
            self.cover_pending[i].1.clone()
        } else {
            self.cover_pending.remove(i)?.1
        };
        ticket.send_cover(path.to_owned(), offer, [true, false, false], CoverSize::Thumbnail);
        Some(ticket)
    }

    pub(crate) fn finish_visible_cover(&mut self, path: &Path, ticket: &mut Ticket) {
        if ticket.sibling_ticket == Some(self.id()) && !ticket.route.cancelled() {
            self.cover_pending.retain(|(p, _)| p != path);
            if let (Some(kept), Some(sources)) = (&mut self.sources, ticket.sources.take()) {
                kept.extend(sources);
            }
        }
    }

    /// Retire a viewport row immediately, keeping its admission credit until the worker acknowledges it.
    pub(crate) fn retire_visible_cover(&mut self) {
        if let Some(live) = &self.route.pin { live.store(false, Ordering::Release); }
        self.cover_pending.clear();
        self.service.screen.hide(self.id());
        crate::read_scheduler::wake_rest_reads();
    }

    pub(crate) fn covers_in_flight(&self) -> usize { self.covers_working }

    fn send_cover(&mut self, folder: PathBuf, offer: covers::Offer, slots: [bool; 3], size: CoverSize) {
        self.covers_working += 1;
        let job = Job::Cover(covers::Job {
            route: self.detail_route(&folder),
            folder,
            offer,
            slots,
            size,
            keep_sources: self.sources.is_some(),
            fit: self.fit,
        });
        if let Err(mpsc::SendError(job)) = self.service.jobs.send(job) {
            if let Job::Cover(job) = *job {
                job.failed();
            }
        }
    }

    /// The rows of this request's surface that are in view now, nearest the middle of the view first. They come
    /// before every row that is not in view, of every request (`turn`, rule 1), and first among this request's
    /// unstarted rows. Buffered facts and already admitted work survive.
    pub fn reprioritise(&mut self, first: &[PathBuf]) {
        self.view(first, &[]);
    }

    /// The surface no longer shows this request's rows (another list covers them): none of them is a row in view.
    /// The order of its unstarted rows stays.
    pub fn hide_view(&mut self) {
        self.service.screen.hide(self.id());
    }

    /// [`Self::reprioritise`] for a surface that also orders the rows it has not in view: `beyond`, nearest first
    /// (it may name the rows in view again).
    pub fn view(&mut self, on_screen: &[PathBuf], beyond: &[PathBuf]) {
        self.service.screen.show(self.id(), on_screen);
        if beyond.is_empty() {
            self.order(on_screen);
        } else {
            self.order(&[on_screen, beyond].concat());
        }
    }

    /// Change the order of unstarted rows.
    fn order(&mut self, first: &[PathBuf]) {
        if let Some(pinned) = &mut self.pinned {
            pinned.first = first.to_vec();
            pinned.probes.prioritise(first);
        }
        if self.names_working {
            self.priority_before_names = Some(first.to_vec());
            return;
        }
        self.reprioritise_details(first);
    }

    fn reprioritise_details(&mut self, first: &[PathBuf]) {
        let rank: HashMap<_, _> = first.iter().enumerate().rev().map(|(i, p)| (p, i)).collect();
        self.listing_pending
            .make_contiguous()
            .sort_unstable_by_key(|&i| (rank.get(&self.rows[i].path).copied().unwrap_or(usize::MAX), i));
        self.cover_pending.make_contiguous().sort_by_key(|(p, _)| rank.get(p).copied().unwrap_or(usize::MAX));
    }

    pub fn id(&self) -> TicketId {
        self.route.id
    }

    pub(crate) fn names_pending(&self) -> bool {
        self.names_working
    }

    pub fn cancel(&mut self) {
        if self.route.live.swap(false, Ordering::AcqRel) {
            self.pinned = None;
            self.cover_pending.clear();
            self.service.screen.hide(self.id());
            crate::read_scheduler::wake_rest_reads();
        }
    }

    pub fn replace(&mut self, request: Request) {
        let mut next = self.service.request(request);
        self.hand_over(&mut next);
        self.cancel();
        *self = next;
    }

    /// Whether this ticket still has queued work, active work, or answers to drain.
    pub fn pending(&self) -> bool {
        // Completion messages follow their answers. Keep each stage pending until its
        // completion is drained, even when the worker has already finished.
        self.route.live.load(Ordering::Acquire)
            && (self.names_working
                || self.working != 0
                || self.pinned.as_ref().is_some_and(|p| p.refresh.is_some() || !p.checking.is_empty())
                || !self.listing_pending.is_empty()
                || self.covers_working != 0
                || !self.cover_pending.is_empty())
    }

    /// Nonblocking. Admit listings and covers through separate per-ticket windows. The surface leaves the choice of
    /// what is admitted to the request, so a cover of a row in view is admitted past the cover window too: eight
    /// covers of rows that left the view, waiting for the photo view's thumbnail workers, must not keep it out.
    pub fn drain(&mut self) -> Vec<Answer> {
        let id = self.id();
        self.drain_admitting(|_| true, usize::MAX, COVER_WINDOW, true, |r| Answer { ticket: id, fact: r.fact })
    }

    /// Leave later rows unstarted while the page fills visible descendants. Limit the entire
    /// background first-cover pipeline while letting visible counts proceed when covers wait.
    pub(crate) fn drain_rows<T>(
        &mut self,
        allow: impl Fn(&Path) -> bool,
        outstanding: usize,
        receive: impl Fn(Received) -> T,
    ) -> Vec<T> {
        self.drain_with_cover_window(allow, outstanding, COVER_WINDOW, receive)
    }

    /// The surface chooses which covers are admitted (`allow`, `cover_window`): the cover window holds for every row.
    pub(crate) fn drain_with_cover_window<T>(
        &mut self, allow: impl Fn(&Path) -> bool, outstanding: usize, cover_window: usize,
        receive: impl Fn(Received) -> T,
    ) -> Vec<T> {
        self.drain_admitting(allow, outstanding, cover_window, false, receive)
    }

    /// `in_view_past_window`: [`Self::drain`].
    fn drain_admitting<T>(
        &mut self, allow: impl Fn(&Path) -> bool, outstanding: usize, cover_window: usize, in_view_past_window: bool,
        receive: impl Fn(Received) -> T,
    ) -> Vec<T> {
        if !self.route.live.load(Ordering::Acquire) {
            return Vec::new();
        }
        // The first drain delivers Names before a pin can post an Entry. Later drains
        // apply availability before any old detail facts that were queued concurrently.
        let entries = if self.names_working { Vec::new() } else { self.drain_pins() };
        let new_entries = !entries.is_empty();
        let mut answers: Vec<_> = entries.into_iter().map(|row| {
            receive(Received { fact: Fact::Entry(row), kept: Weak::new(), cover_size: CoverSize::default() })
        }).collect();
        while let Ok(message) = self.inbox.try_recv() {
            let (message, live) = match message {
                Message::Pinned(live, message) => (*message, live.load(Ordering::Acquire)),
                message => (message, true),
            };
            let mut kept = Weak::new();
            let mut cover_size = CoverSize::default();
            let fact = match message {
                Message::Finished(path, offer) => {
                    self.working -= 1;
                    let offered_to_view = self.preparing_cover.remove(&path);
                    if live && (!offered_to_view || self.visible_covers.contains(&path)) {
                        if let Some(offer) = offer { self.cover_pending.push_back((path, offer)); }
                    }
                    continue;
                }
                Message::CoverDone(source) => {
                    self.covers_working -= 1;
                    if live {
                        if let (Some(sources), Some((folder, offer))) = (&mut self.sources, source) {
                            sources.insert(folder, offer);
                        }
                    }
                    continue;
                }
                _ if !live => continue,
                Message::Names(rows, order, volume_root) => {
                    self.names_working = false;
                    self.volume_root = volume_root;
                    self.rows = rows.clone();
                    self.listing_pending = order;
                    Fact::Names(rows)
                }
                Message::NamesFailed(path) => {
                    self.names_working = false;
                    Fact::Unreadable(path)
                }
                Message::Fact(fact) => {
                    if let Fact::Unreadable(path) = &fact {
                        self.retire_pin(path);
                    }
                    fact
                }
                Message::Picture { folder, slot, pixels, size } => {
                    kept = Arc::downgrade(&pixels);
                    cover_size = size;
                    Fact::Cover { folder, slot, result: Cover::Picture((*pixels).clone()) }
                }
                Message::Pinned(..) => unreachable!("unwrapped above"),
            };
            answers.push(receive(Received { fact, kept, cover_size }));
        }
        if !self.names_working {
            if let Some(first) = self.priority_before_names.take() {
                self.order(&first);
            }
        }
        if new_entries {
            if let Some(pinned) = &self.pinned {
                self.reprioritise_details(&pinned.first.clone());
            }
        }
        self.admit_listings(&allow, outstanding);
        let mut in_view = None;
        loop {
            // Offers can arrive after a scroll, from listings admitted in the old viewport.
            let next = if self.covers_working < cover_window {
                self.cover_pending.iter().position(|(path, _)| allow(path))
            } else if in_view_past_window && !self.cover_pending.is_empty() {
                let in_view = in_view.get_or_insert_with(|| self.service.screen.in_view());
                self.cover_pending.iter().position(|(path, _)| in_view.contains_key(path) && allow(path))
            } else {
                None
            };
            let Some(next) = next else { break };
            let (folder, offer) = self.cover_pending.remove(next).expect("pending cover at position");
            let slots = std::array::from_fn(|i| i < usize::from(self.covers));
            self.send_cover(folder, offer, slots, self.cover_size);
        }
        answers
    }

    /// Admits this request's next rows to the listing queue: up to [`WINDOW`] rows that are not in view, and every
    /// row in view that is next in the request's order (the surface puts those first: [`Self::view`]).
    fn admit_listings(&mut self, allow: &impl Fn(&Path) -> bool, outstanding: usize) {
        let mut in_view = None;
        while self.working + self.covers_working + self.cover_pending.len() < outstanding {
            let Some(&i) = self.listing_pending.front() else { break };
            if !allow(&self.rows[i].path) {
                break;
            }
            if self.working >= WINDOW
                && !in_view.get_or_insert_with(|| self.service.screen.in_view()).contains_key(&self.rows[i].path)
            {
                break;
            }
            self.listing_pending.pop_front();
            let row = &self.rows[i];
            let read = if row.own == Own::Ordinary && self.visible_covers.contains(&row.path) {
                self.preparing_cover.insert(row.path.clone());
                FolderRead::VisibleRow
            } else { FolderRead::Details(self.covers) };
            self.list_folder(row.path.clone(), read);
        }
    }

    fn list_folder(&mut self, path: PathBuf, read: FolderRead) {
        self.working += 1;
        let job = Job::Folder { route: self.detail_route(&path), path, read };
        if let Err(mpsc::SendError(job)) = self.service.jobs.send(job) {
            if let Job::Folder { path, route, .. } = *job {
                route.send(Message::Fact(Fact::Unreadable(path.clone())));
                route.send_completion(Message::Finished(path, None));
            }
        }
    }

    fn detail_route(&self, path: &Path) -> Route {
        let mut route = self.route.clone();
        if let Some(pinned) = &self.pinned { route.pin = Some(pinned.readable[path].clone()); }
        route
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.cancel();
    }
}

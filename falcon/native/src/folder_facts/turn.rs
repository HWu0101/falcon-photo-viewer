//! WHOSE TURN IT IS: the one place that says which folder job runs next, and what a job waits for.
//!
//! The folder facts service has three kinds of work, each with its own queue here ([`Turns`]): the NAMES of the folders
//! beside or inside a folder, a folder's LISTING (its counts and marks) and a folder's COVER (its pictures). The
//! Folders panel's search list has a listing queue and a cover queue of its own.
//!
//! THE OWNER'S RULE: "what the user is currently interacting always comes first". A row ON SCREEN in an open menu,
//! panel or page is what the person is looking at ([`Screen`]: each surface says which of its rows are in view,
//! nearest first; a job is on-screen work when its FOLDER is on screen in any surface, whichever request queued it,
//! and that is read when the choice is made, so a row that scrolls into view is served as an on-screen row at once).
//!
//! THE RULES
//!
//! 1. WHICH JOB IS NEXT ([`Inner::choose`]): of the jobs that may start, a cancelled one first (it only has to say it
//!    is over); then the rows on screen before every other row; among rows on screen a first picture before a sharper
//!    one, then the row nearest the middle of its view; among the rest the order they were asked in.
//! 2. ONE JOB OF A KIND RUNS AT A TIME, as before this module: one names answer, one listing, one cover. And a
//!    folder has ONE STARTED JOB in a queue, running or waiting: a cover job holds its folder's cover plan while it
//!    works, so a second job of the folder started while the first waits (rule 4) would stand at that lock, count
//!    as running, and keep the first from ever taking its turn back.
//! 3. WHAT A JOB WAITS FOR ([`held`]). The photo on screen, the photo view's own on-screen thumbnails and the open
//!    folder's scan come before every folder row, on every drive. Otherwise:
//!
//!    | the job is about to           | a row ON SCREEN waits for                      | every other row waits for            |
//!    |-------------------------------|------------------------------------------------|--------------------------------------|
//!    | answer names                  | nothing                                        | nothing                              |
//!    | ask the disk ([`Wait::Disk`]) | the photo view; a Library tile being read on   | those, and the Library's date reads  |
//!    |                               | its drive                                      | running on its drive                 |
//!    | decode ([`Wait::Decode`])     | those, and a gesture in the photo view         | those, and a free seat of the photo  |
//!    |                               |                                                | view's thumbnail workers             |
//!    | hold memory ([`room`])        | room, and the photo view's on-screen decodes   | room, and every decode of the photo  |
//!    |                               | waiting for memory                             | view that waits                      |
//!
//!    A Library read counts while it RUNS and for its own drive ([`crate::read_scheduler::ForegroundRead`]); one
//!    that is only queued holds nothing back.
//!    With the "hands on the app" rule on (`hands_clock.rs`, the default), every hold above stays, and while any input is recent
//!    the decodes of rows NOT in view also wait, and offscreen listings and covers start at most the photo view's
//!    moving width of spares (`thumb_width::shipped`). Names and the spares of rows in view keep their width.
//! 4. A JOB THAT WAITS GIVES ITS TURN AWAY ([`Seat::wait_until`]): while a started job waits for one of the things
//!    above, the next job that may start is taken by another worker; the waiting job goes on when what it waited for
//!    is over, no other job runs and none is late on its own drive (rule 5, as for a job not yet started). It looks
//!    again when the job that runs becomes late, as nothing else may wake it then.
//! 5. A DRIVE THAT DOES NOT ANSWER HOLDS BACK ONLY ITS OWN ROWS: a job that has run for [`SPARE_AFTER`] is taken to
//!    be waiting for its drive (asleep, a network share). The rows of other drives go on with another worker; the
//!    rows of that drive wait until it answers. At most [`MAX_THREADS`] workers a kind, and rows that are not in view
//!    never make more started jobs than that. A job that waits (rule 4) keeps its worker, so when no started job has
//!    the turn and a row in view waits, that row takes a spare beyond them, up to [`MAX_THREADS_IN_VIEW`]: jobs that
//!    wait keep a row in view out only when that many of them wait at once. A job that waits starts that spare when a
//!    row comes into view.
//!
//! WHERE A LEDGER ACROSS ALL POOLS WOULD PLUG IN: [`held`] is the only place that reads the photo view's and the
//! Library's state, and [`Inner::choose`] the only place that starts a job; a row on screen is `rank.is_some()` there.
//!
//! A test's fence (a job with no folder) runs when everything asked before it has finished, and holds back
//! everything asked after it, as it did when each kind of work was one thread reading one queue.
use super::{stats, Gates, TicketId};
use crate::{
    read_scheduler::{self, Drive},
    thumb_budget,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

/// A job that has run this long is taken to be waiting for its drive (the exact checks' figure, `probe.rs`).
pub(super) const SPARE_AFTER: Duration = Duration::from_secs(2);
/// The most worker threads one kind of work has for rows that are not in view: the one that works, and the spares of
/// rules 4 and 5. Rows that are not in view never make more started jobs than this.
pub(super) const MAX_THREADS: usize = 4;
/// The most worker threads one kind of work has: a row in view may take a spare beyond [`MAX_THREADS`] while every
/// started job waits (rule 4), so jobs that wait cannot keep it out.
pub(super) const MAX_THREADS_IN_VIEW: usize = 2 * MAX_THREADS;

/// What a job is about to do when it asks whether it must wait (rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wait {
    /// Ask the disk: a listing, or the checks of a picture's file.
    Disk,
    /// Decode a picture.
    Decode,
}

fn ahead_width(stage: stats::Stage, hands: crate::hands_clock::State, moving_width: usize) -> usize {
    // Names have to arrive before a surface can report the rows in view.
    if stage == stats::Stage::Names { MAX_THREADS } else { hands.ahead_width(MAX_THREADS, moving_width) }
}

/// RULE 3: whether a job of a folder on `drive` must wait before it does `wait`. `on_screen` (is the folder a row in
/// view) is asked only when the answer depends on it, so a job that waits for nothing pays a few loads.
pub(super) fn held(gates: &Gates, wait: Wait, drive: Drive, on_screen: impl FnOnce() -> bool) -> bool {
    held_at(gates, wait, drive, on_screen, crate::hands_clock::now())
}

fn held_at(gates: &Gates, wait: Wait, drive: Drive, on_screen: impl FnOnce() -> bool, hands: crate::hands_clock::State) -> bool {
    // Before every folder row: what the person looks at in the photo view and in the Library.
    if gates.screen_read(drive) {
        return true;
    }
    let decode = wait == Wait::Decode;
    // Before every folder's decode: a gesture in the photo view (with the app clock on as well).
    if decode && gates.moving() {
        return true;
    }
    // Before the rows that are not in view only: the Library's date reads on the drive, and the photo view's
    // whole-folder pass (it has every seat of the thumbnail workers).
    let hands_hold = decode && hands.active();
    let dates = gates.any_read(drive);
    let seats = decode && gates.seats_full();
    (dates || seats || hands_hold) && !on_screen()
}

/// RULE 3, memory: room for `pixels` in the photo view's decode budget, or `None` when the job must wait.
pub(super) fn room(budget: &thumb_budget::PixelBudget, pixels: u64, on_screen: bool) -> Option<thumb_budget::Permit<'_>> {
    if on_screen {
        budget.try_on_screen(pixels)
    } else {
        budget.try_rest(pixels)
    }
}

/// The rows each surface has in view, nearest the middle of its view first.
#[derive(Default)]
pub(super) struct Screen {
    state: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    by_ticket: HashMap<TicketId, Arc<[PathBuf]>>,
    /// The list given last: the Folders panel gives one list to each of its requests.
    last: Option<Arc<[PathBuf]>>,
    /// Every row in view with its place in its list (the smallest, when several surfaces show it). Made when asked.
    ranks: Option<Arc<HashMap<PathBuf, u32>>>,
}

impl Screen {
    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The rows of `ticket`'s surface that are in view now, nearest first; none takes the ticket out.
    pub(super) fn show(&self, ticket: TicketId, rows: &[PathBuf]) {
        let mut shown = self.lock();
        if shown.by_ticket.get(&ticket).map_or(rows.is_empty(), |old| **old == *rows) {
            return;
        }
        let new = (!rows.is_empty()).then(|| match &shown.last {
            Some(last) if **last == *rows => last.clone(),
            _ => Arc::from(rows),
        });
        let old = match &new {
            Some(list) => shown.by_ticket.insert(ticket, list.clone()),
            None => shown.by_ticket.remove(&ticket),
        };
        // The Folders panel gives one list to each of its requests: all the rows in view together change only when
        // a list comes that no request had, or the last request holding a list lets it go.
        let held_by_another = |list: &Arc<[PathBuf]>| {
            shown.by_ticket.iter().any(|(other, rows)| *other != ticket && Arc::ptr_eq(rows, list))
        };
        let changed = new.as_ref().is_some_and(|list| !held_by_another(list))
            || old.as_ref().is_some_and(|list| !held_by_another(list) && new.as_ref().is_none_or(|n| !Arc::ptr_eq(n, list)));
        shown.last = if shown.by_ticket.is_empty() { None } else { new.or(shown.last.take()) };
        if !changed {
            return;
        }
        shown.ranks = None;
        drop(shown);
        // A queued or waiting job of a row that came into view is looked at again.
        read_scheduler::wake_rest_reads();
    }

    pub(super) fn hide(&self, ticket: TicketId) {
        self.show(ticket, &[]);
    }

    /// The request `to` takes `from`'s place on the same surface: the rows in view stay the same rows.
    pub(super) fn hand_over(&self, from: TicketId, to: TicketId) {
        let mut shown = self.lock();
        if let Some(rows) = shown.by_ticket.remove(&from) {
            shown.by_ticket.insert(to, rows);
        }
    }

    /// Every row in view of any surface, with its place in its list.
    pub(super) fn in_view(&self) -> Arc<HashMap<PathBuf, u32>> {
        let mut shown = self.lock();
        if let Some(ranks) = &shown.ranks {
            return ranks.clone();
        }
        let mut ranks = HashMap::new();
        let mut merged: Vec<*const PathBuf> = Vec::new();
        for rows in shown.by_ticket.values() {
            if merged.contains(&rows.as_ptr()) {
                continue;
            }
            merged.push(rows.as_ptr());
            for (place, row) in rows.iter().enumerate() {
                let place = place as u32;
                ranks.entry(row.clone()).and_modify(|rank: &mut u32| *rank = (*rank).min(place)).or_insert(place);
            }
        }
        let ranks = Arc::new(ranks);
        shown.ranks = Some(ranks.clone());
        ranks
    }

    /// Whether `folder` is a row in view of any surface.
    pub(super) fn on_screen(&self, folder: &Path) -> bool {
        self.in_view().contains_key(folder)
    }
}

/// What a queue asks of its jobs.
pub(super) trait Work: Send + 'static {
    /// The folder the job reads. `None` is a test's fence.
    fn folder(&self) -> Option<&Path>;
    fn cancelled(&self) -> bool;
    /// A sharper picture of a row that already shows one.
    fn sharpening(&self) -> bool {
        false
    }
}

/// The order jobs were asked in, and the fences among them, shared by the queues that were one thread's queue (a
/// listing queue and its cover queue).
#[derive(Default)]
pub(super) struct Asked {
    next: AtomicU64,
    fences: Mutex<Vec<u64>>,
}

impl Asked {
    fn oldest_fence(&self) -> Option<u64> {
        self.fences.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().min()
    }
}

struct Waiting<J> {
    seq: u64,
    asked: Instant,
    drive: Drive,
    job: J,
}

/// A job a worker has taken and not finished.
struct Flight {
    seq: u64,
    drive: Drive,
    /// Empty for a fence.
    folder: PathBuf,
    /// When it started, or went on after a wait.
    since: Instant,
    /// It waits for something of rule 3.
    waits: bool,
    fence: bool,
}

impl Flight {
    /// RULE 5: it has run so long that it is taken to be waiting for its drive.
    fn late(&self, now: Instant) -> bool {
        !self.waits && !self.fence && now.saturating_duration_since(self.since) >= SPARE_AFTER
    }

    /// RULE 2: the job that has the turn.
    fn runs(&self, now: Instant) -> bool {
        !self.waits && !self.late(now)
    }
}

struct State<J> {
    waiting: Vec<Waiting<J>>,
    flights: Vec<Flight>,
    threads: usize,
    idle: usize,
    closed: bool,
}

type Start<J> = Box<dyn Fn(Worker<J>) -> bool + Send + Sync>;

struct Inner<J> {
    moving_width: usize,
    stage: stats::Stage,
    gates: Gates,
    screen: Arc<Screen>,
    stats: Arc<stats::Stats>,
    asked: Arc<Asked>,
    state: Mutex<State<J>>,
    /// Wakes the workers that sleep because nothing is queued.
    sent: Condvar,
    /// Starts one more worker thread; false when the machine gave none.
    start: Start<J>,
    #[cfg(test)]
    tally: Arc<Tally>,
}

/// One kind of work's queue. Dropping the last handle lets its workers end once the queue is empty.
pub(super) struct Turns<J: Work>(Arc<Handle<J>>);

impl<J: Work> Clone for Turns<J> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

struct Handle<J: Work>(Arc<Inner<J>>);

impl<J: Work> Drop for Handle<J> {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.sent.notify_all();
        read_scheduler::wake_rest_reads();
    }
}

impl<J: Work> Turns<J> {
    /// `start` starts a thread that calls [`Worker::run`]. No thread exists before the first job.
    pub(super) fn new(
        stage: stats::Stage,
        gates: Gates,
        screen: Arc<Screen>,
        stats: Arc<stats::Stats>,
        asked: Arc<Asked>,
        start: impl Fn(Worker<J>) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Handle(Arc::new(Inner {
            moving_width: crate::thumb_width::shipped(crate::thumb_cores()),
            stage,
            gates,
            screen,
            stats,
            asked,
            state: Mutex::new(State { waiting: Vec::new(), flights: Vec::new(), threads: 0, idle: 0, closed: false }),
            sent: Condvar::new(),
            start: Box::new(start),
            #[cfg(test)]
            tally: Arc::default(),
        }))))
    }

    /// Queues `job`. It comes back when no worker thread could be started for it.
    pub(super) fn send(&self, job: J) -> Result<(), mpsc::SendError<J>> {
        let inner = &self.0 .0;
        let seq = inner.asked.next.fetch_add(1, Ordering::Relaxed);
        let fence = job.folder().is_none();
        let drive = job.folder().map_or(Drive::EVERY, Drive::of);
        if fence {
            inner.asked.fences.lock().unwrap_or_else(|e| e.into_inner()).push(seq);
        }
        let mut state = inner.lock();
        state.waiting.push(Waiting { seq, asked: Instant::now(), drive, job });
        let start = inner.wants_a_worker(&mut state);
        drop(state);
        if start && !inner.started() {
            let mut state = inner.lock();
            if state.threads == 0 {
                if let Some(at) = state.waiting.iter().position(|w| w.seq == seq) {
                    let waiting = state.waiting.swap_remove(at);
                    drop(state);
                    inner.asked.fences.lock().unwrap_or_else(|e| e.into_inner()).retain(|&f| f != seq);
                    return Err(mpsc::SendError(waiting.job));
                }
            }
        }
        inner.sent.notify_all();
        // A worker that watches jobs which may not start yet looks at this one too.
        read_scheduler::wake_rest_reads();
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn tally(&self) -> &Arc<Tally> {
        &self.0 .0.tally
    }

    /// The queue in one line, for a row that waited too long: the jobs that wait (how many of them may not start
    /// now), and each started job as (order, waits, late, ms since it started or went on).
    #[cfg(test)]
    pub(super) fn dump(&self) -> String {
        let inner = &self.0 .0;
        let now = Instant::now();
        let state = inner.lock();
        let ranks = inner.screen.in_view();
        let held = state
            .waiting
            .iter()
            .filter(|w| w.job.folder().is_some_and(|f| held(&inner.gates, Wait::Disk, w.drive, || ranks.contains_key(f))))
            .count();
        let flights: Vec<_> =
            state.flights.iter().map(|f| (f.seq, f.waits, f.late(now), now.duration_since(f.since).as_millis())).collect();
        format!(
            "{} waiting ({held} held, {} cancelled, chosen {:?}), started {flights:?}, {} threads, {} idle",
            state.waiting.len(),
            state.waiting.iter().filter(|w| w.job.cancelled()).count(),
            inner.choose(&state, now),
            state.threads,
            state.idle,
        )
    }
}

/// What a worker's look at the queue found.
enum Look<J> {
    Job(J, Arc<Seat>),
    /// Nothing is queued: the worker sleeps until a job is sent.
    Nothing,
    /// A job runs, and this worker went to sleep with no time limit: it takes one, to see the job become late.
    Watch,
    Closed,
}

impl<J: Work> Inner<J> {
    fn lock(&self) -> MutexGuard<'_, State<J>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Rules 4 and 5 need a worker that is not in a job: one that takes the next job when the running one waits, and
    /// that sees a job become late. Past [`MAX_THREADS`], one for a row in view while no started job has the turn
    /// (they all wait or are late): jobs that wait hold their threads. Counts the thread it asks for.
    fn wants_a_worker(&self, state: &mut State<J>) -> bool {
        if state.waiting.is_empty() || state.idle > 0 {
            return false;
        }
        let wanted = state.threads < MAX_THREADS
            || (state.threads < MAX_THREADS_IN_VIEW && self.a_row_in_view_is_kept_out(state));
        if wanted {
            state.threads += 1;
        }
        wanted
    }

    /// No started job has the turn, and a row in view waits for one.
    fn a_row_in_view_is_kept_out(&self, state: &State<J>) -> bool {
        let now = Instant::now();
        if state.flights.iter().any(|f| f.runs(now)) {
            return false;
        }
        let ranks = self.screen.in_view();
        state.waiting.iter().any(|w| !w.job.cancelled() && w.job.folder().is_some_and(|f| ranks.contains_key(f)))
    }

    /// Starts the thread [`Self::wants_a_worker`] counted.
    fn started(self: &Arc<Self>) -> bool {
        let started = (self.start)(Worker(self.clone()));
        if !started {
            self.lock().threads -= 1;
        }
        started
    }

    /// RULE 1, among the jobs that may start under rules 3 and 5 (and a test's fences).
    fn choose(&self, state: &State<J>, now: Instant) -> Option<usize> {
        let ahead_width = ahead_width(self.stage, crate::hands_clock::now(), self.moving_width);
        let oldest_fence = self.asked.oldest_fence();
        let ranks = self.screen.in_view();
        // The least key wins: cancelled, then in view, then a first picture, then nearest, then asked first.
        type Key = (bool, bool, bool, u32, u64);
        let mut best: Option<(usize, Key)> = None;
        for (at, waiting) in state.waiting.iter().enumerate() {
            let Some(folder) = waiting.job.folder() else {
                let first = oldest_fence == Some(waiting.seq)
                    && state.flights.is_empty()
                    && state.waiting.iter().all(|other| other.seq >= waiting.seq);
                if first {
                    return Some(at);
                }
                continue;
            };
            if oldest_fence.is_some_and(|fence| fence < waiting.seq) {
                continue;
            }
            let cancelled = waiting.job.cancelled();
            let rank = ranks.get(folder).copied();
            if !cancelled {
                // Rule 2: its folder has a started job.
                if state.flights.iter().any(|f| f.folder == folder) {
                    continue;
                }
                // Rule 5: the spares past `MAX_THREADS` are for rows in view.
                if rank.is_none() && state.flights.len() >= ahead_width {
                    continue;
                }
                // Rule 5: its drive does not answer.
                if state.flights.iter().any(|f| f.drive == waiting.drive && f.late(now)) {
                    continue;
                }
                // Rule 3: names wait for nothing; a listing and a cover start by asking the disk.
                if self.stage != stats::Stage::Names && held(&self.gates, Wait::Disk, waiting.drive, || rank.is_some()) {
                    continue;
                }
            }
            let key: Key = (!cancelled, rank.is_none(), waiting.job.sharpening(), rank.unwrap_or(0), waiting.seq);
            if best.as_ref().is_none_or(|(_, least)| key < *least) {
                best = Some((at, key));
            }
        }
        best.map(|(at, _)| at)
    }

    /// The next job, when one may start now. Called by a worker that is counted idle; `timed`: its sleep ends when
    /// the running job becomes late ([`Self::next_late`]).
    fn look(self: &Arc<Self>, timed: bool) -> Option<Look<J>> {
        let now = Instant::now();
        let mut state = self.lock();
        if state.waiting.is_empty() {
            if state.closed {
                state.idle -= 1;
                state.threads -= 1;
                return Some(Look::Closed);
            }
            return Some(Look::Nothing);
        }
        // Rule 2.
        if state.flights.iter().any(|f| f.runs(now)) {
            // Rule 5: a job started after this worker went to sleep.
            return (!timed && state.flights.iter().any(|f| f.runs(now) && !f.fence)).then_some(Look::Watch);
        }
        let at = self.choose(&state, now)?;
        let Waiting { seq, asked, drive, job } = state.waiting.swap_remove(at);
        let fence = job.folder().is_none();
        let folder = job.folder().map(Path::to_owned).unwrap_or_default();
        state.flights.push(Flight { seq, drive, folder: folder.clone(), since: now, waits: false, fence });
        state.idle -= 1;
        let start = self.wants_a_worker(&mut state);
        // Another idle worker watches the queue: it has to see when this job becomes late.
        let watched = state.idle > 0 && !state.waiting.is_empty();
        drop(state);
        if start {
            self.started();
        }
        if watched {
            read_scheduler::wake_rest_reads();
        }
        if !fence && !job.cancelled() {
            self.stats.note_wait(self.stage, self.screen.on_screen(&folder), asked.elapsed());
        }
        let desk: Arc<dyn Desk> = self.clone();
        Some(Look::Job(job, Arc::new(Seat { desk, seq, folder, drive })))
    }

    /// The moment the job that has the turn becomes late (rule 5), for the idle worker's sleep.
    fn next_late(&self) -> Option<Instant> {
        let now = Instant::now();
        self.lock().flights.iter().filter(|f| f.runs(now) && !f.fence).map(|f| f.since + SPARE_AFTER).min()
    }

    fn finish(&self, seq: u64) {
        let mut state = self.lock();
        let fence = state.flights.iter().position(|f| f.seq == seq).map(|at| state.flights.swap_remove(at).fence);
        if std::thread::panicking() {
            state.threads -= 1;
        }
        // A worker watches the queue, or a job waits to take its turn back.
        let watched = !state.waiting.is_empty() || state.flights.iter().any(|f| f.waits);
        drop(state);
        if fence == Some(true) {
            self.asked.fences.lock().unwrap_or_else(|e| e.into_inner()).retain(|&f| f != seq);
        }
        // A fence holds back the jobs of the queue it shares its order with, whose workers this one cannot see.
        if watched || fence == Some(true) {
            read_scheduler::wake_rest_reads();
        }
    }
}

/// Whether the started job `seq` that waits may not go on yet: another job has the turn (rule 2), or one is late on
/// its drive (rule 5, as for a job that has not started).
fn kept_waiting<J>(state: &State<J>, seq: u64, now: Instant) -> bool {
    let drive = state.flights.iter().find(|f| f.seq == seq).map(|f| f.drive);
    state.flights.iter().any(|f| f.seq != seq && (f.runs(now) || (Some(f.drive) == drive && f.late(now))))
}

/// What a started job asks its queue (rule 4).
trait Desk: Send + Sync {
    fn gates(&self) -> &Gates;
    fn screen(&self) -> &Screen;
    /// The job waits: its turn is free.
    fn wait(self: Arc<Self>, seq: u64);
    /// No other job has the turn, and none is late on the job's drive (rule 5).
    fn free(&self, seq: u64) -> bool;
    /// When the job that has the turn becomes late (rule 5): a job that waits looks again then.
    fn late_at(&self) -> Option<Instant>;
    /// The job takes the turn back; false when another took it meanwhile.
    fn resume(&self, seq: u64) -> bool;
    /// A row in view is kept out while every started job waits: one more worker for it (rule 5).
    fn spare(self: Arc<Self>);
}

impl<J: Work> Desk for Inner<J> {
    fn gates(&self) -> &Gates {
        &self.gates
    }

    fn screen(&self) -> &Screen {
        &self.screen
    }

    fn wait(self: Arc<Self>, seq: u64) {
        let mut state = self.lock();
        if let Some(flight) = state.flights.iter_mut().find(|f| f.seq == seq) {
            flight.waits = true;
        }
        let start = self.wants_a_worker(&mut state);
        drop(state);
        if start {
            self.started();
        }
        read_scheduler::wake_rest_reads();
    }

    fn free(&self, seq: u64) -> bool {
        !kept_waiting(&self.lock(), seq, Instant::now())
    }

    fn late_at(&self) -> Option<Instant> {
        self.next_late()
    }

    fn resume(&self, seq: u64) -> bool {
        let now = Instant::now();
        let mut state = self.lock();
        if kept_waiting(&state, seq, now) {
            return false;
        }
        if let Some(flight) = state.flights.iter_mut().find(|f| f.seq == seq) {
            flight.waits = false;
            flight.since = now;
        }
        let watched = state.idle > 0 && !state.waiting.is_empty();
        drop(state);
        // A worker that watches the queue has to see when this job becomes late.
        if watched {
            read_scheduler::wake_rest_reads();
        }
        true
    }

    fn spare(self: Arc<Self>) {
        let start = self.wants_a_worker(&mut self.lock());
        if start {
            self.started();
        }
    }
}

/// A started job's place in its queue: what the job asks while it runs.
pub(super) struct Seat {
    desk: Arc<dyn Desk>,
    seq: u64,
    folder: PathBuf,
    drive: Drive,
}

impl Seat {
    /// Whether the job's folder is a row in view now.
    pub(super) fn on_screen(&self) -> bool {
        self.desk.screen().on_screen(&self.folder)
    }

    /// RULE 3 for this job, now.
    pub(super) fn held(&self, wait: Wait) -> bool {
        held(self.desk.gates(), wait, self.drive, || self.on_screen())
    }

    /// RULE 4. Answers `ready`'s value as soon as it gives one; `None` when `cancelled`. While `ready` gives none
    /// the job's turn is free, and the job goes on only when no other job has the turn.
    pub(super) fn wait_until<T>(&self, cancelled: &dyn Fn() -> bool, ready: impl Fn() -> Option<T>) -> Option<T> {
        if cancelled() {
            return None;
        }
        if let Some(value) = ready() {
            return Some(value);
        }
        self.desk.clone().wait(self.seq);
        let look = || {
            if cancelled() {
                return Some(None);
            }
            // A row that came into view while every worker holds a job that waits (rule 5): the waiting jobs see it
            // (a row coming into view wakes them) and start a worker for it.
            self.desk.clone().spare();
            if !self.desk.free(self.seq) {
                return None;
            }
            let value = ready()?;
            // Another job can take the turn between the two looks; then this one waits on.
            self.desk.resume(self.seq).then_some(Some(value))
        };
        loop {
            // The job that has the turn becomes late at a moment nothing wakes this one for: it looks again then.
            if let Some(answer) = read_scheduler::wait_for_rest_until(self.desk.late_at(), look) {
                return answer;
            }
        }
    }
}

/// A worker thread's end of a queue.
pub(super) struct Worker<J>(Arc<Inner<J>>);

impl<J: Work> Worker<J> {
    /// Takes jobs until the queue is closed and empty. `work` gets each job with its seat.
    pub(super) fn run(self, mut work: impl FnMut(&Self, J, Arc<Seat>)) {
        #[cfg(test)]
        TALLY.with(|tally| *tally.borrow_mut() = Some(self.0.tally.clone()));
        struct Finish<'a, J: Work>(&'a Inner<J>, u64);
        impl<J: Work> Drop for Finish<'_, J> {
            fn drop(&mut self) {
                self.0.finish(self.1);
            }
        }
        self.0.lock().idle += 1;
        loop {
            // Jobs that may not start yet are watched with everything else that waits for the photo view and the
            // Library (their one wake); with nothing queued the worker sleeps until a job is sent.
            let until = self.0.next_late();
            match read_scheduler::wait_for_rest_until(until, || self.0.look(until.is_some())) {
                Some(Look::Job(job, seat)) => {
                    let _finish = Finish(&self.0, seat.seq);
                    work(&self, job, seat);
                }
                Some(Look::Nothing) => {
                    let state = self.0.lock();
                    drop(self.0.sent.wait_while(state, |s| s.waiting.is_empty() && !s.closed).unwrap_or_else(|e| e.into_inner()));
                    continue;
                }
                Some(Look::Closed) => return,
                // A job became late, or one started that has to be watched: look again.
                Some(Look::Watch) | None => continue,
            }
            self.0.lock().idle += 1;
        }
    }

    /// The queued jobs `same` accepts, asked before any fence still standing: they share the running job's answer.
    pub(super) fn take_also(&self, same: impl Fn(&J) -> bool) -> Vec<J> {
        let oldest_fence = self.0.asked.oldest_fence();
        let mut state = self.0.lock();
        let mut taken = Vec::new();
        let mut at = 0;
        while at < state.waiting.len() {
            let waiting = &state.waiting[at];
            if waiting.job.folder().is_some() && oldest_fence.is_none_or(|fence| waiting.seq < fence) && same(&waiting.job) {
                taken.push(state.waiting.remove(at));
            } else {
                at += 1;
            }
        }
        drop(state);
        taken.sort_by_key(|waiting| waiting.seq);
        taken
            .into_iter()
            .map(|waiting| {
                if !waiting.job.cancelled() {
                    let on_screen = waiting.job.folder().is_some_and(|folder| self.0.screen.on_screen(folder));
                    self.0.stats.note_wait(self.0.stage, on_screen, waiting.asked.elapsed());
                }
                waiting.job
            })
            .collect()
    }
}

/// What a test's fence reads on a worker thread: the listings its queue's workers made, and the cover jobs handed on.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Tally {
    pub listings: std::sync::atomic::AtomicUsize,
    pub submitted: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
thread_local! { static TALLY: std::cell::RefCell<Option<Arc<Tally>>> = const { std::cell::RefCell::new(None) }; }

/// A count of this thread's queue, read as the thread-local counters were when each queue was one thread.
#[cfg(test)]
pub(super) struct Counter(pub fn(&Tally) -> &std::sync::atomic::AtomicUsize);

#[cfg(test)]
impl Counter {
    pub(super) fn get(&self) -> usize {
        TALLY.with(|tally| tally.borrow().as_ref().map_or(0, |tally| (self.0)(tally).load(Ordering::Relaxed)))
    }

    pub(super) fn add(&self) {
        TALLY.with(|tally| {
            if let Some(tally) = tally.borrow().as_ref() {
                (self.0)(tally).fetch_add(1, Ordering::Relaxed);
            }
        });
    }
}

#[cfg(test)]
mod hands_tests {
    use super::*;

    #[test]
    fn hands_clock_folder_lists_and_visible_first_covers() {
        let gates = Gates::private_for_test();
        crate::hands_clock::panel_cases(|hands, active| {
            let moving = crate::thumb_width::shipped(8);
            assert_eq!(ahead_width(stats::Stage::Listing, hands, moving), if active { 2 } else { 4 });
            assert_eq!(ahead_width(stats::Stage::Cover, hands, moving), if active { 2 } else { 4 });
            assert_eq!(ahead_width(stats::Stage::Names, hands, moving), 4);
            assert_eq!(held_at(&gates, Wait::Decode, Drive::EVERY, || false, hands), active);
            assert!(!held_at(&gates, Wait::Disk, Drive::EVERY, || true, hands));
            assert!(!held_at(&gates, Wait::Decode, Drive::EVERY, || true, hands));
        });
        // A photo-view gesture still holds the cover decodes of rows in view, with the clock on or off.
        let Gates::Private(test) = &gates else { unreachable!() };
        test.moving.set(true, &test.seats);
        crate::hands_clock::panel_cases(|hands, _| {
            assert!(held_at(&gates, Wait::Decode, Drive::EVERY, || true, hands));
            assert!(!held_at(&gates, Wait::Disk, Drive::EVERY, || true, hands));
        });
    }
}

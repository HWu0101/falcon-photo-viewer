//! Worker-side Library cache timing and retirement. The UI only signals producers and publishes
//! settings. All snapshots, writer submissions, receipts and large-map drops stay here.
use super::{date_cache_capture::{Capture, Mark}, date_cache_write::{self, Commit, Request}};
use std::sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc, Arc, Condvar, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
type Submit = Arc<dyn Fn(Request) -> mpsc::Receiver<Commit> + Send + Sync>;

struct Control {
    tx: mpsc::Sender<()>,
    queued: AtomicBool,
    producers: AtomicUsize,
    finishing: AtomicBool,
    // Closing fences future submissions before DateCachePending takes its closing lock.
    accepting: Mutex<bool>,
    submitted: Mutex<bool>,
    done: Condvar,
}
impl Control {
    fn wake(&self) { if !self.queued.swap(true, Ordering::AcqRel) { let _ = self.tx.send(()); } }
    fn finish(&self) { self.finishing.store(true, Ordering::Release); self.wake(); }
    fn submitted(&self) { *self.submitted.lock().unwrap_or_else(|e| e.into_inner()) = true; self.done.notify_all(); }
}
static SESSIONS: LazyLock<Mutex<Vec<Weak<Control>>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// The drive owns this small handle; the worker retains the large capture independently.
pub(crate) struct Session(Arc<Control>);
pub(crate) struct Producer(Arc<Control>);
impl Drop for Producer {
    fn drop(&mut self) { self.0.producers.fetch_sub(1, Ordering::AcqRel); self.0.wake(); }
}
impl Drop for Session { fn drop(&mut self) { self.finish(); } }
impl Session {
    pub(crate) fn start(capture: Capture) -> std::io::Result<Self> {
        Self::start_with(capture, Arc::new(date_cache_write::submit))
    }
    fn start_with(capture: Capture, submit: Submit) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let control = Arc::new(Control { tx, queued: AtomicBool::new(false), producers: AtomicUsize::new(0),
            finishing: AtomicBool::new(false), accepting: Mutex::new(true), submitted: Mutex::new(false), done: Condvar::new() });
        let weak = Arc::downgrade(&control);
        capture.on_ready(Arc::new(move || { if let Some(c) = weak.upgrade() { c.wake(); } }));
        let worker = control.clone();
        std::thread::Builder::new().name("falcon-library-cache".into()).spawn(move || run(capture, worker, rx, submit))?;
        let mut sessions = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|s| s.strong_count() != 0);
        sessions.push(Arc::downgrade(&control));
        Ok(Self(control))
    }
    /// Register on the launching thread BEFORE spawn, release after its last captured event.
    pub(crate) fn producer(&self) -> Producer {
        self.0.producers.fetch_add(1, Ordering::AcqRel);
        Producer(self.0.clone())
    }
    pub(crate) fn finish(&self) { self.0.finish(); }
}

/// Called after stopping the roll, before closing cache acceptance. This shares the existing
/// writer-barrier deadline; a stalled producer cannot add another shutdown wait. After the fence,
/// a late producer can only retire its memory, never submit work behind the closing barrier.
pub(crate) fn finish_all(deadline: Instant) {
    let sessions: Vec<_> = SESSIONS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade).collect();
    finish_controls(sessions, deadline);
}
fn finish_controls(sessions: Vec<Arc<Control>>, deadline: Instant) {
    for c in &sessions { c.finish(); }
    for c in sessions {
        let done = c.submitted.lock().unwrap_or_else(|e| e.into_inner());
        let (done, _) = c.done.wait_timeout_while(done, deadline.saturating_duration_since(Instant::now()), |done| !*done)
            .unwrap_or_else(|e| e.into_inner());
        if !*done { super::log_event("shutdown: Library cache producer did not finish before the writer deadline"); }
        drop(done);
        *c.accepting.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

/// The injected monotonic clock tests this same policy used by the worker. Retained below-MAKE
/// reads do not change the revision: a successful no-op cannot cause a repeated end flush.
struct Schedule { last: Instant, attempted: u64, end_attempted: u64, retry: bool, interval: Duration }
impl Schedule {
    fn new(now: Instant) -> Self { Self { last: now, attempted: 0, end_attempted: 0, retry: false, interval: MINUTE } }
    fn delay(&self, now: Instant, (revision, ended): (u64, bool)) -> Option<Duration> {
        if revision == self.attempted && !self.retry { return None; }
        if ended && revision != self.end_attempted && !self.retry { return Some(Duration::ZERO); }
        Some(self.interval.saturating_sub(now.saturating_duration_since(self.last)))
    }
    fn received(&mut self, success: bool) {
        self.retry = !success;
        // Keep the attempt's clock origin: failures retry after 2, 4, 8, then 16 minutes.
        self.interval = if success { MINUTE } else { (self.interval * 2).min(MINUTE * 16) };
    }
    fn attempted(&mut self, now: Instant, (revision, ended): (u64, bool)) {
        self.last = now; self.attempted = revision; self.retry = false;
        if ended { self.end_attempted = revision; }
    }
}
struct Pending { mark: Mark, rx: mpsc::Receiver<Commit> }
fn dispatch(capture: &Capture, control: &Control, submit: &Submit) -> Option<Pending> {
    let batch = capture.batch()?;
    let accepting = control.accepting.lock().unwrap_or_else(|e| e.into_inner());
    if !*accepting { return None; }
    Some(Pending { mark: batch.mark, rx: submit(batch.request) })
}
fn receive(capture: &Capture, pending: Pending, deadline: Instant) {
    if let Ok(commit) = pending.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        capture.acknowledge(pending.mark, &commit);
    }
}
struct Retire(Capture);
impl Drop for Retire { fn drop(&mut self) { self.0.retire(); } }
fn run(capture: Capture, control: Arc<Control>, events: mpsc::Receiver<()>, submit: Submit) {
    run_scheduled(capture, control, events, submit, Schedule::new(Instant::now()));
}
fn run_scheduled(capture: Capture, control: Arc<Control>, events: mpsc::Receiver<()>, submit: Submit, mut schedule: Schedule) {
    let _retire = Retire(capture.clone());
    let mut pending: Option<Pending> = None;
    loop {
        control.queued.store(false, Ordering::Release);
        if control.finishing.load(Ordering::Acquire) && control.producers.load(Ordering::Acquire) == 0 {
            // At most ONE final batch. An earlier in-flight batch may still contain these same
            // reads; FIFO reload and exact receipts make that harmless. Never wait for pending=0.
            let final_batch = dispatch(&capture, &control, &submit);
            control.submitted();
            let deadline = Instant::now() + Duration::from_secs(10);
            for p in pending.into_iter().chain(final_batch) { receive(&capture, p, deadline); }
            break;
        }
        let delay = tick(&capture, &control, &submit, &mut schedule, &mut pending, Instant::now());
        let result = match delay { Some(d) => events.recv_timeout(d), None => events.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) };
        if matches!(result, Err(mpsc::RecvTimeoutError::Disconnected)) { break; }
    }
}

fn tick(capture: &Capture, control: &Control, submit: &Submit, schedule: &mut Schedule, pending: &mut Option<Pending>, now: Instant) -> Option<Duration> {
    if let Some(p) = pending.take() {
        match p.rx.try_recv() {
            Ok(commit) => { schedule.received(commit.success); capture.acknowledge(p.mark, &commit); }
            Err(mpsc::TryRecvError::Empty) => *pending = Some(p),
            Err(mpsc::TryRecvError::Disconnected) => schedule.received(false),
        }
    }
    let observation = capture.observation();
    let mut delay = schedule.delay(now, observation);
    if pending.is_none() && delay == Some(Duration::ZERO) {
        schedule.attempted(now, observation);
        *pending = dispatch(capture, control, submit);
        delay = schedule.delay(now, capture.observation());
    }
    // Only a write awaiting acknowledgment needs polling; capture changes wake directly.
    // The existing writer API returns a receiver, so no extra forwarding thread is needed.
    if pending.is_some() { delay = Some(Duration::from_millis(100)); }
    delay
}

#[cfg(test)]
#[path = "date_cache_lifecycle_tests.rs"]
mod tests;

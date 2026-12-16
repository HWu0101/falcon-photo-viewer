//! Exact-entry checks. A probe can sleep inside the OS, so it never owns a detail job.
use super::{listing, Folder, Gates, Own};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

const SPARE_AFTER: Duration = Duration::from_secs(2);
const MAX_WORKERS: usize = 4;
const SEARCH_DEADLINE: Duration = Duration::from_secs(10);

/// An exact search probe distinguishes a missing path from one a drive cannot answer.
pub(crate) enum ProbeResult {
    Found(Folder),
    Missing,
    Unavailable,
}

/// An independent set of search checks. Dropping it cancels queued probes.
pub(crate) struct SearchProbe {
    batch: Option<Batch>,
    paths: HashSet<PathBuf>,
    deadline: Instant,
}

impl SearchProbe {
    pub(crate) fn pending(&self) -> bool {
        !self.paths.is_empty()
    }

    pub(crate) fn drain(&mut self) -> Vec<(PathBuf, ProbeResult)> {
        let mut answers = Vec::new();
        if let Some(batch) = &self.batch {
            for answer in batch.inbox.try_iter() {
                let Answer::Search(path, result) = answer else { continue };
                if self.paths.remove(&path) {
                    answers.push((path, result));
                }
            }
        }
        if Instant::now() >= self.deadline {
            answers.extend(self.paths.drain().map(|path| (path, ProbeResult::Unavailable)));
        }
        if self.paths.is_empty() {
            self.batch = None;
        }
        answers
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Pin,
    KnownFolder,
    PastedPath,
}

pub(super) enum Answer {
    Entry(Folder),
    Slow(PathBuf),
    Search(PathBuf, ProbeResult),
}

pub(super) struct Service(Arc<Pool>);

impl Service {
    pub(super) fn new(gates: Gates) -> Self {
        Self(Arc::new(Pool { gates, state: Mutex::new(State::default()), wake: Condvar::new() }))
    }

    pub(super) fn batch(&self) -> Batch {
        self.batch_for(Mode::Pin)
    }

    pub(super) fn search(&self, mut paths: Vec<PathBuf>, paste: bool) -> SearchProbe {
        let mut pending = HashSet::new();
        paths.retain(|path| pending.insert(path.clone()));
        let mode = if paste { Mode::PastedPath } else { Mode::KnownFolder };
        let batch = self.batch_for(mode);
        batch.queue(paths, &[]);
        SearchProbe { batch: Some(batch), paths: pending, deadline: Instant::now() + SEARCH_DEADLINE }
    }

    fn batch_for(&self, mode: Mode) -> Batch {
        let (out, inbox) = mpsc::channel();
        Batch {
            pool: self.0.clone(),
            reply: Arc::new(Reply { live: AtomicBool::new(true), out, mode }),
            inbox,
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.closed = true;
        state.queue.clear();
        self.0.wake.notify_all();
    }
}

pub(super) struct Batch {
    pool: Arc<Pool>,
    reply: Arc<Reply>,
    pub(super) inbox: Receiver<Answer>,
}

impl Batch {
    pub(super) fn queue(&self, paths: Vec<PathBuf>, first: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut state = self.pool.state.lock().unwrap();
        if let Some(queued) = state.queue.iter_mut().find(|q| Arc::ptr_eq(&q.reply, &self.reply)) {
            queued.paths.extend(paths);
            queued.prioritise(first);
        } else {
            let mut queued = Queued { reply: self.reply.clone(), paths: paths.into() };
            queued.prioritise(first);
            state.queue.push_back(queued);
        }
        self.pool.ensure_worker(&mut state);
        if state.workers == 0 {
            // Thread creation failed. Let the cards settle with an unavailable answer.
            for queued in state.queue.drain(..) {
                for path in queued.paths {
                    let answer = match queued.reply.mode {
                        Mode::Pin => Answer::Entry(Folder {
                            name: listing::label(&path), path, own: Own::Ordinary, readable: false, cloud: false,
                        }),
                        Mode::KnownFolder | Mode::PastedPath => Answer::Search(path, ProbeResult::Unavailable),
                    };
                    queued.reply.send(answer);
                }
            }
        }
        self.pool.wake.notify_all();
    }

    pub(super) fn prioritise(&self, first: &[PathBuf]) {
        let mut state = self.pool.state.lock().unwrap();
        if let Some(queued) = state.queue.iter_mut().find(|q| Arc::ptr_eq(&q.reply, &self.reply)) {
            queued.prioritise(first);
        }
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.reply.live.store(false, Ordering::Release);
        let mut state = self.pool.state.lock().unwrap();
        state.queue.retain(|q| !Arc::ptr_eq(&q.reply, &self.reply));
        self.pool.wake.notify_all();
    }
}

struct Reply {
    live: AtomicBool,
    out: Sender<Answer>,
    mode: Mode,
}

impl Reply {
    fn cancelled(&self) -> bool {
        !self.live.load(Ordering::Acquire)
    }

    fn send(&self, answer: Answer) {
        if !self.cancelled() {
            let _ = self.out.send(answer);
        }
    }
}

struct Queued {
    reply: Arc<Reply>,
    paths: VecDeque<PathBuf>,
}

impl Queued {
    fn prioritise(&mut self, first: &[PathBuf]) {
        let rank: HashMap<_, _> = first.iter().enumerate().map(|(i, path)| (path, i)).collect();
        self.paths.make_contiguous().sort_by_key(|path| rank.get(path).copied().unwrap_or(usize::MAX));
    }
}

struct Check {
    reply: Arc<Reply>,
    path: PathBuf,
}

struct Lead {
    check: Check,
    worker: usize,
    until: Instant,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Queued>,
    workers: usize,
    busy: usize,
    lead: Option<Lead>,
    closed: bool,
}

struct Pool {
    gates: Gates,
    state: Mutex<State>,
    wake: Condvar,
}

impl Pool {
    /// The first queued path starts the primary. A waiting spare watches the current lead's
    /// deadline only while there is more work. The spare itself takes over at that deadline.
    fn ensure_worker(self: &Arc<Self>, state: &mut State) {
        if state.queue.is_empty() || state.busy != state.workers || state.workers == MAX_WORKERS {
            return;
        }
        let worker = state.workers;
        let pool = self.clone();
        if std::thread::Builder::new()
            .name(format!("falcon-pin-probe-{worker}"))
            .spawn(move || pool.run(worker))
            .is_ok()
        {
            state.workers += 1;
        }
    }

    fn take(self: &Arc<Self>, worker: usize, mut state: MutexGuard<'_, State>) -> Option<Check> {
        while !state.closed {
            if let Some(lead) = &state.lead {
                let left = lead.until.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    state = self.wake.wait_timeout(state, left).unwrap().0;
                    continue;
                }
                lead.check.reply.send(Answer::Slow(lead.check.path.clone()));
                state.lead = None;
            }
            if let Some(queued) = state.queue.front_mut() {
                let path = queued.paths.pop_front().expect("a queued batch has paths");
                let reply = queued.reply.clone();
                if queued.paths.is_empty() {
                    state.queue.pop_front();
                }
                state.lead = Some(Lead {
                    check: Check { reply: reply.clone(), path: path.clone() },
                    worker,
                    until: Instant::now() + SPARE_AFTER,
                });
                state.busy += 1;
                self.ensure_worker(&mut state);
                return Some(Check { reply, path });
            }
            // With no lead or queued path all workers park until the next batch or shutdown.
            state = self.wake.wait(state).unwrap();
        }
        None
    }

    fn run(self: Arc<Self>, worker: usize) {
        falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
        let _priority = crate::read_scheduler::ReadClass::Rest.enter();
        let mut state = self.state.lock().unwrap();
        while let Some(Check { reply, path }) = self.take(worker, state) {
            let cancelled = || reply.cancelled();
            let answer = (!cancelled()).then(|| match reply.mode {
                Mode::Pin | Mode::KnownFolder => {
                    let mut entry = self.gates.check_pin(&path, &cancelled);
                    // Use the saved spelling even when the OS returned another name.
                    entry.path.clone_from(&path);
                    match reply.mode {
                        Mode::Pin => Answer::Entry(entry),
                        _ => Answer::Search(path, ProbeResult::Found(entry)),
                    }
                }
                Mode::PastedPath => {
                    let resolved = listing::pasted(&path, &cancelled);
                    Answer::Search(path, resolved)
                }
            });
            state = self.state.lock().unwrap();
            if state.lead.as_ref().is_some_and(|lead| lead.worker == worker) {
                state.lead = None;
            }
            state.busy -= 1;
            if let Some(answer) = answer {
                reply.send(answer);
            }
            self.wake.notify_all();
            // Iterate with the lock still held so a fast lead takes its next path itself.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_facts::FolderFacts;
    use std::{
        fs,
        sync::atomic::AtomicU64,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "falcon-search-probe-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn first(probe: &mut SearchProbe) -> (PathBuf, ProbeResult) {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(answer) = probe.drain().into_iter().next() {
                return answer;
            }
            assert!(Instant::now() < until, "search probe did not answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn an_exact_paste_finds_the_folder_for_a_directory_or_file_and_settles_absent() {
        let scratch = Scratch::new();
        let folder = scratch.0.join("outside search reach");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("image.png");
        fs::write(&file, b"no file body read").unwrap();
        let facts = FolderFacts::for_test();
        for path in [&folder, &file] {
            let mut probe = facts.paste_probe(path.clone());
            let (requested, answer) = first(&mut probe);
            assert_eq!(&requested, path);
            assert!(matches!(answer, ProbeResult::Found(row) if row.path == folder && row.readable));
            assert!(!probe.pending());
        }
        let missing = folder.join("missing.png");
        let mut probe = facts.paste_probe(missing.clone());
        let (requested, answer) = first(&mut probe);
        assert_eq!(requested, missing);
        assert!(matches!(answer, ProbeResult::Missing));
    }

    #[test]
    fn a_hung_named_probe_does_not_hold_the_next_root_or_the_panel() {
        let scratch = Scratch::new();
        let stuck = scratch.0.join("fake unavailable");
        let local = scratch.0.join("local");
        fs::create_dir(&local).unwrap();
        let (entered, at_gate) = mpsc::channel();
        let (allow, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let blocked_path = stuck.clone();
        let facts = FolderFacts::for_test_with_pin_probe(move |path, cancelled| {
            if path == blocked_path {
                let _ = entered.send(());
                let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(9));
            }
            listing::one(path, cancelled)
        });
        let mut probe = facts.search_probe(vec![stuck.clone(), local.clone()]);
        at_gate.recv_timeout(Duration::from_secs(5)).expect("the blocked probe started");
        let (requested, answer) = first(&mut probe);
        assert_eq!(requested, local);
        assert!(matches!(answer, ProbeResult::Found(row) if row.readable));
        assert!(probe.pending());
        // Advance the deadline while the simulated operating-system call is held.
        probe.deadline = Instant::now();
        let (requested, answer) = first(&mut probe);
        assert_eq!(requested, stuck);
        assert!(matches!(answer, ProbeResult::Unavailable));
        assert!(!probe.pending());
        let _ = allow.send(());
    }
}

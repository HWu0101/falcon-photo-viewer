//! WHAT THE FOLDER FACTS SERVICE COUNTS ABOUT ITSELF (the lag round, 1 December 2026): plain counters with accessors.
//!
//! - DISK QUESTIONS ([`asked`]): one for each call the service's listing code makes to the file system (a metadata
//!   lookup, an open, an exact-entry lookup, one enumeration of a directory). A worker thread counts into its own
//!   service ([`count_on_this_thread`]); a thread that was never told counts nothing.
//! - NAMES ([`Stats::note_names`]): how long the last and the slowest names answer took, for how many folders, with
//!   how many disk questions.
//! - QUEUE WAITS ([`Stats::note_wait`]): the time from a job being asked for to a worker starting it, per stage
//!   ([`Stage`]) and for rows on screen and the rest apart; the count, the longest and the 95th percentile.
//! - WHO READS THEM: the `perf:` line ([`perf_fields`], the app's own service), and the rows of the service's tests.
//!   The recorder for late pictures (`late_frames`) is given three of them as its own counts, so a `late:` line says
//!   what the folder lists' background work did since the picture before: `folder_questions=` (disk questions),
//!   `folder_listings=` (directories enumerated) and `folder_jobs=` (names answers, counts and pictures started).
//!
//! Nothing here holds a folder's name or path.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// The three kinds of work the service queues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Names = 0,
    Listing = 1,
    Cover = 2,
}

/// Upper bounds of the wait buckets, in milliseconds (half an octave apart; the last bucket has no bound).
const BOUNDS_MS: [u32; 24] =
    [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096];

/// Waits of one stage and one class since the last [`Waits::take`].
#[derive(Default)]
pub(crate) struct Waits {
    n: AtomicU32,
    max_us: AtomicU64,
    buckets: [AtomicU32; BOUNDS_MS.len() + 1],
}

/// What [`Waits::take`] answers: how many jobs, the longest wait and the 95th percentile's bucket bound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WaitSummary {
    pub n: u32,
    pub max_ms: f32,
    pub p95_ms: u32,
}

impl Waits {
    fn note(&self, wait: Duration) {
        let us = u64::try_from(wait.as_micros()).unwrap_or(u64::MAX);
        self.n.fetch_add(1, Relaxed);
        self.max_us.fetch_max(us, Relaxed);
        let ms = us.div_ceil(1000);
        let bucket = BOUNDS_MS.iter().position(|&b| ms <= u64::from(b)).unwrap_or(BOUNDS_MS.len());
        self.buckets[bucket].fetch_add(1, Relaxed);
    }

    /// The figures since the last call, which empties them.
    pub(crate) fn take(&self) -> WaitSummary {
        let n = self.n.swap(0, Relaxed);
        let max_ms = self.max_us.swap(0, Relaxed) as f32 / 1000.0;
        let counts: Vec<u32> = self.buckets.iter().map(|b| b.swap(0, Relaxed)).collect();
        let total: u32 = counts.iter().sum();
        let mut seen = 0;
        let mut p95_ms = 0;
        for (i, count) in counts.iter().enumerate() {
            seen += count;
            // The first bucket by which 95 in 100 of the waits have been counted.
            if total != 0 && u64::from(seen) * 100 >= u64::from(total) * 95 {
                p95_ms = BOUNDS_MS.get(i).copied().unwrap_or_else(|| max_ms.ceil() as u32);
                break;
            }
        }
        WaitSummary { n, max_ms, p95_ms }
    }
}

/// One service's counters.
#[derive(Default)]
pub(crate) struct Stats {
    /// Disk questions since the service started.
    fs_calls: AtomicU64,
    /// Directory enumerations since the service started (a names answer's parent, a folder's own listing).
    listings: AtomicUsize,
    names_last_us: AtomicU64,
    names_max_us: AtomicU64,
    names_last_children: AtomicU32,
    names_last_calls: AtomicU64,
    /// Indexed by [`Stage`], then 0 for rows on screen and 1 for the rest.
    waits: [[Waits; 2]; 3],
}

/// What the last names answer cost.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NamesCost {
    pub children: u32,
    pub ms: f32,
    pub calls: u64,
}

impl Stats {
    pub(crate) fn fs_calls(&self) -> u64 {
        self.fs_calls.load(Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn listings(&self) -> usize {
        self.listings.load(Relaxed)
    }

    pub(crate) fn note_listing(&self) {
        self.listings.fetch_add(1, Relaxed);
    }

    pub(crate) fn note_names(&self, children: usize, took: Duration, calls: u64) {
        let us = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        self.names_last_us.store(us, Relaxed);
        self.names_max_us.fetch_max(us, Relaxed);
        self.names_last_children.store(u32::try_from(children).unwrap_or(u32::MAX), Relaxed);
        self.names_last_calls.store(calls, Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn last_names(&self) -> NamesCost {
        NamesCost {
            children: self.names_last_children.load(Relaxed),
            ms: self.names_last_us.load(Relaxed) as f32 / 1000.0,
            calls: self.names_last_calls.load(Relaxed),
        }
    }

    /// The slowest names answer since the last call, in milliseconds.
    pub(crate) fn take_names_max_ms(&self) -> f32 {
        self.names_max_us.swap(0, Relaxed) as f32 / 1000.0
    }

    pub(crate) fn note_wait(&self, stage: Stage, on_screen: bool, wait: Duration) {
        crate::late_frames::count!("folder_jobs"); // the recorder for late pictures: a job of the folder lists started
        self.waits[stage as usize][usize::from(!on_screen)].note(wait);
    }

    pub(crate) fn take_waits(&self, stage: Stage, on_screen: bool) -> WaitSummary {
        self.waits[stage as usize][usize::from(!on_screen)].take()
    }
}

thread_local! {
    /// The service this worker thread counts its disk questions into.
    static COUNTING: RefCell<Option<Arc<Stats>>> = const { RefCell::new(None) };
}

/// Called once by each of a service's worker threads.
pub(super) fn count_on_this_thread(stats: &Arc<Stats>) {
    COUNTING.with(|c| *c.borrow_mut() = Some(stats.clone()));
}

/// One call to the file system is about to be made by the listing code on this thread.
pub(super) fn asked() {
    COUNTING.with(|c| {
        if let Some(stats) = c.borrow().as_ref() {
            stats.fs_calls.fetch_add(1, Relaxed);
            crate::late_frames::count!("folder_questions"); // the recorder for late pictures
        }
    });
}

/// One directory is about to be enumerated by this thread.
pub(super) fn listing() {
    COUNTING.with(|c| {
        if let Some(stats) = c.borrow().as_ref() {
            stats.note_listing();
            crate::late_frames::count!("folder_listings"); // the recorder for late pictures
        }
    });
}

/// The app's own service (the one made by `FolderFacts::new`), for the `perf:` line.
static APP: OnceLock<Arc<Stats>> = OnceLock::new();

pub(super) fn set_app(stats: &Arc<Stats>) {
    let _ = APP.set(stats.clone());
}

/// A wait past this is said on the `perf:` line whatever else happened in its window.
const SLOW_MS: u32 = 100;

/// The folder lists' figures for the `perf:` line since its last window, or nothing when no row on screen was served
/// and no names were read: ` facts_wait_p95=<ms> cover_wait_p95=<ms> names_ms=<ms>` (the wait from asked to started
/// of the counts and of the pictures of rows on screen, and the slowest names answer), with `!` after a figure past
/// 100 ms. Reading them empties them.
pub(crate) fn perf_fields() -> String {
    let Some(stats) = APP.get() else { return String::new() };
    let listing = stats.take_waits(Stage::Listing, true);
    let cover = stats.take_waits(Stage::Cover, true);
    let names = stats.take_names_max_ms();
    for stage in [Stage::Names, Stage::Listing, Stage::Cover] {
        stats.take_waits(stage, false);
    }
    stats.take_waits(Stage::Names, true);
    if listing.n == 0 && cover.n == 0 && names == 0.0 {
        return String::new();
    }
    let mark = |ms: u32| if ms > SLOW_MS { "!" } else { "" };
    format!(
        " facts_wait_p95={}ms{} cover_wait_p95={}ms{} names_ms={:.0}{}",
        listing.p95_ms,
        mark(listing.p95_ms),
        cover.p95_ms,
        mark(cover.p95_ms),
        names,
        mark(names.ceil() as u32),
    )
}


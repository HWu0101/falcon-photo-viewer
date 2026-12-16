//! Admission for whole-picture thumbnail reads. The shared account uses eight-byte units:
//! folder covers and other whole-picture formats reserve one unit per source pixel, up to
//! one eighth of installed RAM. Photo-view PNGs reserve their actual full-size decode and
//! conversion buffers, rounded up to a unit, against one eighth of currently available RAM.
//! Each pool takes its permit after the cloud check and releases it before publishing.
//! Visible requests go first, FIFO within each class. An image too large to fit runs alone.

use falcon_decode::{Shot, SrcKind};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use crate::thumb_width::{Seats, Work};

#[derive(Clone)]
pub(crate) enum Visibility {
    Fixed(bool),
    Tracked(Arc<OnceLock<crate::read_scheduler::ForegroundRead>>),
}

impl Visibility {
    pub(crate) fn visible(&self) -> bool {
        match self {
            Self::Fixed(value) => *value,
            Self::Tracked(flag) => flag.get().is_some(),
        }
    }
}


/// Shared memory reservations, in eight-byte units.
pub(crate) struct PixelBudget {
    cap: u64,
    state: Mutex<State>,
    available: fn() -> Option<u64>,
}

/// One process-wide allowance for the fixed photo pool and the folder cover reader.
static SHARED: std::sync::LazyLock<Arc<PixelBudget>> =
    std::sync::LazyLock::new(|| Arc::new(PixelBudget::of_this_machine()));

pub(crate) fn shared() -> Arc<PixelBudget> { SHARED.clone() }
pub(crate) fn shared_ref() -> &'static PixelBudget { &SHARED }

#[derive(Default)]
struct State {
    in_flight: u64,
    running: usize,
    next: u64,
    pngs: usize,
    waiting: VecDeque<Waiter>,
}

struct Waiter {
    ticket: u64,
    visibility: Visibility,
    memory: bool,
    worker: bool,
}

impl Waiter {
    fn precedes(&self, other: &Self) -> bool {
        let competing = (self.memory && other.memory) || (self.worker && other.worker);
        let order = |w: &Self| (!w.visibility.visible(), w.ticket);
        competing && order(self) < order(other)
    }
}

/// Releases the reservation when the full-size decode finishes, including an unwind.
pub(crate) struct Permit<'a> {
    budget: &'a PixelBudget,
    pixels: u64,
    png: bool,
}

/// `RAM / 64` pixels: an eighth of the memory at 8 bytes a pixel (the module's top).
pub(crate) fn cap_for_ram(ram: u64) -> u64 {
    (ram / 64).max(1)
}

impl PixelBudget {
    pub(crate) fn new(cap: u64) -> Self {
        Self { cap: cap.max(1), state: Mutex::new(State::default()), available: falcon_decode::avail_ram_bytes }
    }

    /// The budget of this machine. 8 GB is assumed when the memory cannot be read (the decode crate's own fallback).
    pub(crate) fn of_this_machine() -> Self {
        Self::new(cap_for_ram(falcon_decode::total_ram_bytes().unwrap_or(8_000_000_000)))
    }

    pub(crate) fn cap(&self) -> u64 {
        self.cap
    }

    /// Folder covers take only spare room. They never join the line ahead of a photo-view
    /// decode, and can reconsider a gesture or a cancelled ticket between attempts.
    pub(crate) fn try_rest(&self, pixels: u64) -> Option<Permit<'_>> {
        let mut s = self.lock();
        if !s.waiting.is_empty() || !self.fits(&s, pixels, false) {
            return None;
        }
        if pixels > 0 {
            s.in_flight += pixels;
            s.running += 1;
        }
        Some(Permit { budget: self, pixels, png: false })
    }

    /// A folder row ON SCREEN (`folder_facts::turn`): as [`Self::try_rest`], but the photo view's decodes that are
    /// not on screen and wait (for a seat, or for memory) do not hold it back. It still never joins the line ahead
    /// of a photo-view decode on screen (whichever of the two that one waits for), and never takes room that is not
    /// there.
    pub(crate) fn try_on_screen(&self, pixels: u64) -> Option<Permit<'_>> {
        let mut s = self.lock();
        let ahead = s.waiting.iter().any(|w| w.visibility.visible());
        if ahead || !self.fits(&s, pixels, false) {
            return None;
        }
        if pixels > 0 {
            s.in_flight += pixels;
            s.running += 1;
        }
        Some(Permit { budget: self, pixels, png: false })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }


    fn fits(&self, state: &State, units: u64, png: bool) -> bool {
        if units == 0 || state.running == 0 { return true; }
        // When headroom is unknown, one PNG at a time. A cover or another format joining a
        // running PNG shares its ceiling too. Other jobs keep their installed-memory limit.
        let cap = if png || state.pngs > 0 {
            (self.available)().map_or(1, cap_for_ram).min(self.cap)
        } else { self.cap };
        state.in_flight.saturating_add(units) <= cap
    }

    pub(crate) fn admit_photo<'a>(&'a self, shot: &Shot, visibility: Visibility, seats: Option<&'a Seats>)
        -> (Permit<'a>, Option<Work<'a>>) {
        let checked = falcon_decode::shot_by_bytes(shot);
        let png = checked.has_jpg && checked.kind == SrcKind::Png;
        let units = if png {
            checked.jpg.as_deref().and_then(falcon_decode::png_thumbnail_buffer_bytes)
                .map_or(self.cap, |bytes| bytes.div_ceil(8))
        } else {
            charge(&checked)
        };
        self.reserve(units, png, visibility, seats)
    }

    #[cfg(test)]
    pub(crate) fn admit(&self, pixels: u64, on_screen: bool) -> Permit<'_> {
        self.reserve(pixels, false, Visibility::Fixed(on_screen), None).0
    }

    /// A worker waiting for RAM holds no decode slot, and a worker waiting for a slot holds
    /// no RAM. Width changes, releases of either resource, and promotions wake the same wait.
    fn reserve<'a>(&'a self, pixels: u64, png: bool, visibility: Visibility, seats: Option<&'a Seats>)
        -> (Permit<'a>, Option<Work<'a>>) {
        if pixels == 0 && seats.is_none() {
            return (Permit { budget: self, pixels, png }, None);
        }
        let mut s = self.lock();
        let ticket = s.next;
        s.next += 1;
        s.waiting.push_back(Waiter { ticket, visibility, memory: pixels > 0, worker: seats.is_some() });
        drop(s);
        let work = crate::read_scheduler::wait_for_rest(|| {
            let mut s = self.lock();
            let pos = s.waiting.iter().position(|w| w.ticket == ticket).expect("queued until admitted");
            // Compare only jobs that compete for a resource this job needs. For example a
            // visible JPEG on its own lane can pass a large PNG that is waiting for memory.
            if s.waiting.iter().any(|w| w.precedes(&s.waiting[pos])) || !self.fits(&s, pixels, png) {
                return None;
            }
            let work = match seats { Some(seats) => Some(seats.try_work_for(s.waiting[pos].visibility.visible())?), None => None };
            s.waiting.remove(pos);
            if pixels > 0 {
                s.in_flight += pixels;
                s.running += 1;
                s.pngs += usize::from(png);
            }
            Some(work)
        });
        crate::read_scheduler::wake_rest_reads();
        (Permit { budget: self, pixels, png }, work)
    }

    #[cfg(test)]
    pub(crate) fn in_flight(&self) -> (u64, usize) {
        let s = self.lock();
        (s.in_flight, s.running)
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.lock().waiting.len()
    }
}

impl Permit<'_> {
    /// The camera decoder has finished. Keep charging the smaller handoff through GPU publication.
    pub(crate) fn retain_bytes(&mut self, bytes: u64) {
        let units = bytes.div_ceil(8).max(1);
        if units < self.pixels {
            self.budget.lock().in_flight -= self.pixels - units;
            self.pixels = units;
            crate::read_scheduler::wake_rest_reads();
        }
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if self.pixels == 0 {
            return;
        }
        let mut s = self.budget.lock();
        s.in_flight -= self.pixels;
        s.running -= 1;
        s.pngs -= usize::from(self.png);
        drop(s);
        crate::read_scheduler::wake_rest_reads();
    }
}

/// The pixels a thumbnail read of `shot` holds at once (the module's top), from the file's header only. Called only
/// for a file that is on this device (the worker's cloud check runs first), so it never downloads.
pub(crate) fn charge(shot: &Shot) -> u64 {
    if !shot.has_jpg || matches!(shot.sniffed.unwrap_or(shot.kind), SrcKind::Jpeg | SrcKind::Heic) {
        return 0;
    }
    falcon_decode::source_dimensions(shot).map_or(0, |(w, h)| u64::from(w) * u64::from(h))
}

#[cfg(test)]
#[path = "thumb_budget_tests.rs"]
mod tests;

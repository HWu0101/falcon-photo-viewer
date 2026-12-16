//! How many of the photo view's ordinary thumbnail workers work at once: the width the speed setting gives.
//!
//! WHY (27 November 2026, the owner on the PNG thumbnail report: "build 1, 2 and 3"; its way 2: "prepare the rest of
//! the folder with the cores the speed setting allows, at low priority"; and the standing rule: pool widths follow the
//! speed setting and the core count, a limit only where a measurement shows the device cannot keep up). Until then the
//! ordinary workers were a fixed 2 to 4 (`(cores / 4).clamp(2, 4)`) at every speed setting, so the whole folder's
//! thumbnails were made four at a time on a 20-core machine, Turbo included.
//!
//! - THE WIDTH ([`width`]): the shared width rule of the Library's reads (`read_scheduler::cpu_width`: Performance
//!   every core, Balanced and Custom all but one, Power saver its share), never past the queue's own cap of
//!   `THUMB_PENDING_MAX` requests. It follows the live speed setting: the pool starts that many threads at most, and
//!   [`Seats`] lets only the current width of them take a job; a change of the setting wakes them
//!   ([`Seats::changed`], from `browse_limits`).
//! - BELOW WHAT THE PERSON DOES: a thumbnail nobody is looking at still runs below normal priority through the
//!   priority registry (`prep_priority`), behind the on-screen lane (`visible_lane.rs`) and everything at normal
//!   priority; and the pixel budget lets tiles on screen in first (`thumb_budget.rs`).
//! - THE WHOLE FOLDER'S SHARE OF THE QUEUE follows the same width (`folder_grid::whole_folder_share`), so the wider
//!   pool has the work to fill it.
//! - WHILE THE PERSON MOVES THE PHOTO VIEW, AS BEFORE ([`set_moving`]; the owner's standing words: "what the user is
//!   currently interacting always comes first", and a limit only where a measurement shows the device cannot keep up;
//!   the main session's answer of 28 November 2026). Measured on 400 PNGs of 8 MP at Balanced on 20 logical cores, 19
//!   at once cost frames while the person moves, even below normal priority (the threads share the cores' hardware
//!   with the frame): a wheel browse with the grid open missed every other refresh, and a grid scroll into tiles not
//!   yet made, with up to 19 on-screen PNG decodes at normal priority, lifted the frame gap's 95th percentile from
//!   8 ms to 16 to 24 ms. With the width the pool shipped with, [`shipped`] (`cores / 4`, 2 to 4), the frames held.
//!   So while the person is moving (`folder_grid::photo_view_settled`: a wheel or held-key browse, a key scrub, a
//!   filmstrip drag, a grid or Review panel scroll, a stage drag or zoom, and 700 ms after; a folder opening or a
//!   click is no gesture, [`GESTURES`]), the seats are [`shipped`] wide and an on-screen picture goes where it went
//!   before (`visible_lane::route`: a JPEG to the lane if it has room within the width less the shipped width, every
//!   other one within the ordinary decode width); the whole folder's pass is not held and
//!   shares those seats, nearest the current photo first. Still again, the seats widen at once.
//! - FROM THE GESTURE'S FIRST MOMENT. A gesture sets the switch the moment it is stamped ([`gesture`]), and the tick
//!   sets it before the feeders ask for that tick's tiles (`frame_control.rs`, right after the publish posture). A
//!   change wakes everything that waits on the width ([`Switch::set`]): the seats, and the on-screen lane's gate, whose
//!   waiting workers then hand their jobs back (`visible_lane::place`) and run them in a seat of the narrower width. A
//!   job taken by an ordinary worker starts only while fewer than the width of the workers' jobs run ([`Seats::try_work_for`],
//!   which counts running jobs, never the seats of idle workers blocked on an empty queue). So once the person moves,
//!   no new decode starts beyond what the base allowed while moving: the shipped width on the ordinary workers, plus
//!   on-screen JPEGs on the lane within the width less the shipped width; the decodes already running finish.
//!
//! WITH THE "HANDS ON THE APP" RULE (`hands_clock.rs`; on unless `FALCON_HANDS_CLOCK=0`), everything above stays as it is: a
//! photo-view gesture narrows the seats and routes on-screen pictures as above, for visible and ahead work alike.
//! The rule adds one thing: while any other input is recent, work AHEAD (not on screen) also keeps to [`shipped`];
//! on-screen work keeps the speed setting's width ([`seat_width_at`]). So a click that opens a folder, which is no
//! photo-view gesture, leaves that folder's first screen at full width.
//!
//! The waits are plain condition variables, and no thumbnail job is ever started inside another.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// Whether the person moves the photo view, and what is woken when that changes (the module's top).
pub(crate) struct Switch {
    moving: AtomicBool,
    wakes: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl Switch {
    pub(crate) const fn new() -> Self {
        Self { moving: AtomicBool::new(false), wakes: Mutex::new(Vec::new()) }
    }

    /// A change wakes the workers waiting for `seats` and every waiter given to [`Switch::on_change`], so they look at
    /// the width again at once.
    pub(crate) fn set(&self, moving: bool, seats: &Seats) {
        if self.moving.swap(moving, Ordering::SeqCst) != moving {
            seats.changed();
            for wake in self.wakes.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                wake();
            }
        }
    }

    pub(crate) fn get(&self) -> bool {
        self.moving.load(Ordering::SeqCst)
    }

    /// `wake` is called on every change (the on-screen lane's gate, `visible_lane::Lane::wake`).
    pub(crate) fn on_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.wakes.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(wake));
    }
}

/// The process's switch.
static SWITCH: Switch = Switch::new();

/// The tick's answer for this frame (the module's top).
pub(crate) fn set_moving(moving: bool) {
    SWITCH.set(moving, &SEATS);
}

/// Whether the person moves the photo view now.
pub(crate) fn moving() -> bool {
    SWITCH.get()
}

/// `wake` is called on every change of [`moving`].
pub(crate) fn on_change(wake: impl Fn() + Send + Sync + 'static) {
    SWITCH.on_change(wake);
}

/// A continuous gesture of the person, now: stamps [`GESTURES`] and sets the switch at once, before the next tick.
pub(crate) fn gesture(now: std::time::Instant) {
    crate::hands_clock::touch(now);
    GESTURES.stamp(now);
    set_moving(true);
}

/// When the person last made a continuous gesture in the photo view (`folder_grid::photo_view_settled`), stamped
/// through [`gesture`]: the wheel and held-key browse (`navigation.rs`), a grid or Review panel scroll (the
/// panel-scroll detector, `window_render.rs`), a filmstrip drag, wheel or scroll bar (`navigation::InputStamp`), a
/// stage drag or zoom (`inspection.rs`). Empty until the first one, so an app start or a folder opening is no gesture.
pub(crate) struct GestureClock(Mutex<Option<std::time::Instant>>);

impl GestureClock {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(crate) fn stamp(&self, now: std::time::Instant) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    }

    /// Time since the last gesture; [`std::time::Duration::MAX`] before the first.
    pub(crate) fn since(&self, now: std::time::Instant) -> std::time::Duration {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).map_or(std::time::Duration::MAX, |t| now.saturating_duration_since(t))
    }
}

/// The process's gesture clock.
pub(crate) static GESTURES: GestureClock = GestureClock::new();

/// The ordinary workers' width before the pool followed the speed setting: `cores / 4`, 2 to 4.
pub(crate) fn shipped(cores: usize) -> usize {
    (cores / 4).clamp(2, 4)
}

/// The seats' width: [`shipped`] while the person moves, else the speed setting's [`width`].
pub(crate) fn seat_width(moving: bool, mode: u8, cores: usize) -> usize {
    if moving { shipped(cores) } else { width(mode, cores) }
}

/// The seats' width now for work ahead ([`seat_width_at`]).
pub(crate) fn seat_width_now() -> usize { worker_width(false) }

fn worker_width(visible: bool) -> usize {
    seat_width_at(crate::hands_clock::now(), moving(), crate::browse_limits::thumbnail_mode(), crate::thumb_cores(), visible)
}

/// The width for one job (the module's top): a photo-view gesture gives [`seat_width`] to every job, as without the
/// rule; otherwise on-screen work has the speed setting's width, and work ahead [`shipped`] while hands are on.
pub(crate) fn seat_width_at(hands: crate::hands_clock::State, photo_moving: bool, mode: u8, cores: usize, visible: bool) -> usize {
    if !hands.enabled || photo_moving { return seat_width(photo_moving, mode, cores); }
    let full = width(mode, cores);
    if visible { full } else { hands.ahead_width(full, shipped(cores)) }
}

/// The width the speed setting `mode` gives `cores` for thumbnails (the module's top).
pub(crate) fn width(mode: u8, cores: usize) -> usize {
    crate::read_scheduler::cpu_width(mode, cores).min(crate::THUMB_PENDING_MAX)
}

/// The width now, from the live speed setting.
pub(crate) fn live() -> usize {
    width(crate::browse_limits::thumbnail_mode(), crate::thumb_cores())
}

/// The ordinary workers' seats and work (the module's top): at most `width()` of the workers look at the queue at once
/// (their seats), and at most `width()` of them run a job at once ([`Seats::try_work_for`]).
pub(crate) struct Seats {
    counts: Mutex<Counts>,
    free: Condvar,
    width: fn() -> usize,
    visible_width: fn() -> usize,
}

#[derive(Default)]
struct Counts {
    /// Seated workers: looking at the queue, blocked on an empty one, or running a job.
    taken: usize,
    /// Workers running a job ([`Seats::try_work_for`]). An idle worker blocked on an empty queue holds a seat but no work, so
    /// it never keeps a job from starting.
    working: usize,
}

/// One worker's seat, given back when it drops.
pub(crate) struct Seat<'a>(&'a Seats);

/// One running job's place in the width ([`Seats::try_work_for`]), given back when it drops.
pub(crate) struct Work<'a>(&'a Seats);

/// The process's seats, at the live width ([`seat_width`]).
pub(crate) static SEATS: Seats = Seats::with_widths(seat_width_now, visible_width_now);

/// The seats' width now for work on screen ([`seat_width_at`]).
fn visible_width_now() -> usize { worker_width(true) }

impl Seats {
    /// Seats with one width for all work (the rows' own seats).
    #[cfg(test)]
    pub(crate) const fn new(width: fn() -> usize) -> Self { Self::with_widths(width, width) }

    /// Seats whose on-screen work has its own width. (A constructor, not `..Seats::new(..)` in the static: on macOS
    /// the lock and the condition variable have destructors, and a static's initialiser may not drop a value.)
    const fn with_widths(width: fn() -> usize, visible_width: fn() -> usize) -> Self {
        Self { counts: Mutex::new(Counts { taken: 0, working: 0 }), free: Condvar::new(), width, visible_width }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reserve a running decode slot without holding it while waiting for PNG memory.
    pub(crate) fn try_work_for(&self, visible: bool) -> Option<Work<'_>> {
        let mut c = self.lock();
        let width = if visible { self.visible_width } else { self.width };
        if c.working >= width().max(1) { return None; }
        c.working += 1;
        Some(Work(self))
    }

    #[cfg(test)]
    pub(crate) fn work(&self) -> Work<'_> {
        crate::read_scheduler::wait_for_rest(|| self.try_work_for(false))
    }

    /// Waits until fewer than the width are seated, then takes a seat.
    pub(crate) fn sit(&self) -> Seat<'_> {
        let mut c = self.lock();
        while c.taken >= (self.visible_width)().max(1) {
            c = self.free.wait(c).unwrap_or_else(|e| e.into_inner());
        }
        c.taken += 1;
        Seat(self)
    }

    /// The width may have changed (the speed setting, [`set_moving`]): the waiting workers look at it again.
    pub(crate) fn changed(&self) {
        let _c = self.lock();
        self.free.notify_all();
        crate::read_scheduler::wake_rest_reads();
    }

    #[cfg(test)]
    pub(crate) fn taken(&self) -> usize {
        self.lock().taken
    }

    pub(crate) fn working(&self) -> usize {
        self.lock().working
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.0.lock().taken -= 1;
        self.0.free.notify_all();
    }
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        self.0.lock().working -= 1;
        self.0.free.notify_all();
        crate::read_scheduler::wake_rest_reads();
    }
}

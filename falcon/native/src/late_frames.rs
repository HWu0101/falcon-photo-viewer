//! The instruments that NAME what ran in a late picture. A picture is late when it reaches the screen more than one and
//! a half refresh periods ([`late_threshold_us`]) after it was asked for. Everything here except the counters lives on
//! the interface thread.
//!
//! - **The step clock** ([`StepClock`]): the tick's `mk!("label")` marks. One label per step; the slowest span of a tick
//!   is its `worst_step=` on the `perf:` line, and the slowest span since the last presented picture is the recorder's
//!   `tick=`.
//! - **The draw clock** ([`draw`]): each hook the window runs in Slint's `BeforeRendering` / `AfterRendering`
//!   (`window_render::install_notifier`) is timed under its own name; the slowest of a `perf:` window is
//!   `worst_draw_step=`, the slowest since the last picture is the recorder's `draw=`.
//! - **The callback clock** ([`callback`]): `let _t = late_frames::callback("fold");` as the first line of a Slint
//!   callback that can do real work. One over [`CALLBACK_SLOW_US`] writes a `callback:` line with its name; the last one
//!   timed is the recorder's `callback=`.
//! - **The counts** ([`counter`], [`source`], [`count!`]): a small fixed table of named work counts (list rebuilds, rows,
//!   pictures handed to the graphics card, the filmstrip's and the grid's tiles, graphics programs made, layers drawn,
//!   the interface renderer's pictures and shadows). The recorder prints what each moved by since the last picture. A
//!   new count is ONE line: `late_frames::count!("name")` where the work happens, or
//!   `late_frames::source("name", some_crate::accessor)` in [`register_sources`] for a number another crate keeps.
//! - **The recorder** ([`Recorder::present`]): called once per presented picture of the main window. A good picture
//!   costs a few plain reads and writes and one load per count; nothing is allocated and nothing is written. A late one
//!   writes ONE `late:` line ([`logic.md`, "The recorder for late pictures"] explains each field).
//!
//! **The switch** ([`on`]). With Diagnostic logging off and no profiling lever, in a release build, the tick, each draw
//! hook, each wrapped callback and each input read ONE atomic and do nothing else: no clock, no thread-local, no
//! string. The counts stay plain atomic adds. The switch is on with Diagnostic logging (pictures then come from the
//! frame trace, with their real present and request times: [`Mode::Trace`]), under `FALCON_FRAME_PROF=1`, and always in
//! a debug build of the app ([`arm`], called by `main` only), where a picture is closed when its own drawing has ended
//! ([`Mode::Notifier`]) and lines go to stderr. Every change of the switch starts a fresh series: the first picture
//! after it has no picture before it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ── The switch ───────────────────────────────────────────────────────────────────────────────────────────────────

const LOGGING: u8 = 1;
const DEBUG_BUILD: u8 = 2;
const FRAME_PROF: u8 = 4;

/// Who wants the instruments: [`LOGGING`] (Diagnostic logging), [`DEBUG_BUILD`], [`FRAME_PROF`]. 0 = nobody.
static SWITCH: AtomicU8 = AtomicU8::new(0);
/// Counts the switch's changes: the recorder starts a fresh series when it sees a new number ([`Recorder::series`]).
static SERIES: AtomicU32 = AtomicU32::new(0);

/// The one check every instrument makes first.
#[inline]
pub(crate) fn on() -> bool {
    SWITCH.load(Ordering::Relaxed) != 0
}

/// Where the recorder's pictures come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    /// The rendering notifier: a picture is closed when its own drawing has ended (`AfterRendering`). It knows no
    /// present and no request time. A debug build, or the frame profile, with Diagnostic logging off.
    Notifier,
    /// The frame trace (Diagnostic logging on): the real present, and when the picture was first asked for.
    Trace,
}

pub(crate) fn mode_of(switch: u8) -> Mode {
    if switch & LOGGING != 0 {
        Mode::Trace
    } else if switch != 0 {
        Mode::Notifier
    } else {
        Mode::Off
    }
}

/// Lines are written: with Diagnostic logging (to the log) and in a debug build (to stderr); the frame profile alone
/// only takes the gaps.
fn armed_of(switch: u8) -> bool {
    switch & (LOGGING | DEBUG_BUILD) != 0
}

/// Called by `main` once at start: a debug build of the app records with Diagnostic logging off too, and so does
/// `FALCON_FRAME_PROF=1`. No test calls it.
pub(crate) fn arm() {
    let mut switch = 0;
    if cfg!(debug_assertions) {
        switch |= DEBUG_BUILD;
    }
    if crate::support::frame_prof_armed() {
        switch |= FRAME_PROF;
    }
    if crate::support::diagnostic_logging_enabled() {
        switch |= LOGGING;
    }
    SWITCH.store(switch, Ordering::Relaxed);
    SERIES.fetch_add(1, Ordering::Relaxed);
}

/// Diagnostic logging was switched (`process_life::set_diagnostic_logging`): a fresh series, and the screen's refresh
/// rate is read again (it was not followed while nobody used it).
pub(crate) fn logging_changed(enabled: bool) {
    let before = if enabled { SWITCH.fetch_or(LOGGING, Ordering::Relaxed) } else { SWITCH.fetch_and(!LOGGING, Ordering::Relaxed) };
    if (before & LOGGING != 0) != enabled {
        SERIES.fetch_add(1, Ordering::Relaxed);
        REFRESH_READ.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
thread_local! {
    /// A test seam: the clock reads this thread made through [`now`].
    static CLOCKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The clock reads this thread's instruments made so far (rows: none with the switch off).
#[cfg(test)]
pub(crate) fn clocks_read() -> u32 {
    CLOCKS.with(std::cell::Cell::get)
}

/// Every clock read of the instruments this work added (the tick's older marks read theirs in [`StepClock::mark`]).
#[inline]
fn now() -> Instant {
    #[cfg(test)]
    CLOCKS.with(|c| c.set(c.get() + 1));
    Instant::now()
}

// ── The threshold ────────────────────────────────────────────────────────────────────────────────────────────────

/// The refresh rate (mHz) of the screen the window is on, as last read (`window_chrome::probe_monitor`); 0 = unknown.
static REFRESH_MHZ: AtomicU32 = AtomicU32::new(0);
/// A reading was taken since the switch last came on.
static REFRESH_READ: AtomicBool = AtomicBool::new(false);

/// Used while the screen's rate is unknown.
const FALLBACK_MHZ: u32 = 60_000;

/// A reading as it is kept: an unknown or nonsense rate is 0 (unknown), whatever was known before, so one screen's
/// limit is never carried to another.
pub(crate) fn refresh_reading(mhz: Option<u32>) -> u32 {
    mhz.filter(|m| *m >= 1_000).unwrap_or(0)
}

/// The monitor probe's reading.
pub(crate) fn set_refresh_mhz(mhz: Option<u32>) {
    REFRESH_MHZ.store(refresh_reading(mhz), Ordering::Relaxed);
    REFRESH_READ.store(true, Ordering::Relaxed);
}

/// Whether the refresh rate is read now: only while something uses it, and then once, and again when the display the
/// window is on was resolved anew (after the window moved, or the displays changed). A resize reads nothing.
pub(crate) fn refresh_read_due_if(in_use: bool, read_before: bool, display_resolved: bool) -> bool {
    in_use && (!read_before || display_resolved)
}

/// [`refresh_read_due_if`] for the app. With the switch off it reads the switch and nothing else.
pub(crate) fn refresh_read_due(display_resolved: bool) -> bool {
    on() && refresh_read_due_if(true, REFRESH_READ.load(Ordering::Relaxed), display_resolved)
}

/// One and a half refresh periods at `mhz`, in µs: the longest wait that still is one picture of that screen with room
/// for scheduling noise. 60 Hz: 25 ms; 120 Hz: 12.5 ms; 144 Hz: 10.4 ms. A fixed 20 ms could not see one dropped
/// picture at 120 Hz (a 16.7 ms gap). An unknown rate (0) is taken as 60 Hz.
pub(crate) fn late_threshold_us_at(mhz: u32) -> u64 {
    1_500_000_000 / u64::from(if mhz == 0 { FALLBACK_MHZ } else { mhz })
}

/// [`late_threshold_us_at`] for the screen the window is on now.
pub(crate) fn late_threshold_us() -> u64 {
    late_threshold_us_at(REFRESH_MHZ.load(Ordering::Relaxed))
}

// ── The counts ───────────────────────────────────────────────────────────────────────────────────────────────────

/// How many named counts the table holds. A count past it is counted nowhere (its adds land in a spare cell), and
/// `late:` says `counts_full` so the table is grown.
pub(crate) const MAX_COUNTS: usize = 32;

struct Slot {
    name: OnceLock<&'static str>,
    value: AtomicU64,
    /// A number kept elsewhere (another crate's accessor), read on the interface thread at each present.
    read: OnceLock<fn() -> u64>,
}

static SLOTS: [Slot; MAX_COUNTS] =
    [const { Slot { name: OnceLock::new(), value: AtomicU64::new(0), read: OnceLock::new() } }; MAX_COUNTS];
static USED: AtomicUsize = AtomicUsize::new(0);
static FULL: AtomicBool = AtomicBool::new(false);
static SPARE: AtomicU64 = AtomicU64::new(0);

fn slot(name: &'static str) -> Option<&'static Slot> {
    let find = |n: usize| SLOTS[..n].iter().find(|s| s.name.get() == Some(&name));
    if let Some(s) = find(USED.load(Ordering::Acquire)) {
        return Some(s);
    }
    static REGISTER: Mutex<()> = Mutex::new(());
    let _one = REGISTER.lock().unwrap_or_else(|e| e.into_inner());
    let n = USED.load(Ordering::Acquire);
    if let Some(s) = find(n) {
        return Some(s);
    }
    if n == MAX_COUNTS {
        FULL.store(true, Ordering::Relaxed);
        return None;
    }
    let _ = SLOTS[n].name.set(name);
    USED.store(n + 1, Ordering::Release);
    Some(&SLOTS[n])
}

/// The count named `name`, made on first use. Any thread may add to it. Prefer [`count!`], which looks the name up
/// once per call site.
pub(crate) fn counter(name: &'static str) -> &'static AtomicU64 {
    slot(name).map_or(&SPARE, |s| &s.value)
}

/// A count another crate keeps: `read` gives its running total and is called on the interface thread at each present.
pub(crate) fn source(name: &'static str, read: fn() -> u64) {
    if let Some(s) = slot(name) {
        let _ = s.read.set(read);
    }
}

/// `late_frames::count!("list_rebuilds")` adds one, `late_frames::count!("list_rows", rows.len())` adds that many
/// (a `usize`). The name is looked up once for each place that counts.
macro_rules! count {
    ($name:literal) => {
        $crate::late_frames::count!($name, 1usize)
    };
    ($name:literal, $n:expr) => {{
        static COUNT: std::sync::OnceLock<&'static std::sync::atomic::AtomicU64> = std::sync::OnceLock::new();
        $crate::late_frames::add(&COUNT, $name, $n);
    }};
}
pub(crate) use count;

/// [`count!`]'s body.
#[inline]
pub(crate) fn add(cell: &OnceLock<&'static AtomicU64>, name: &'static str, n: usize) {
    cell.get_or_init(|| counter(name)).fetch_add(n as u64, Ordering::Relaxed);
}

/// The counts another crate keeps, and the order the app's own appear in on the `late:` line. Called once at start.
/// The app's own: the lists made again and their rows, the pictures handed to the graphics card, the filmstrip's and
/// the grid dock's tiles and pictures (`tile_rows::move_window`).
/// The interface renderer's pictures and shadows are read from its own running totals.
pub(crate) fn register_sources() {
    for name in ["list_rebuilds", "list_rows", "pictures", "picture_bytes", "strip_tiles", "strip_pictures", "grid_tiles", "grid_pictures"] {
        counter(name);
    }
    source("programs", i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled);
    source("layers_drawn", || i_slint_renderer_femtovg::layer_stats().rendered);
    source("layers_redrawn", || i_slint_renderer_femtovg::layer_stats().rephased);
    source("layers_resampled", || i_slint_renderer_femtovg::layer_stats().resampled);
    source("frame_pictures", i_slint_renderer_femtovg::pictures_created);
    source("frame_picture_bytes", i_slint_renderer_femtovg::pictures_created_bytes);
    source("pictures_shared", i_slint_renderer_femtovg::pictures_shared);
    source("shadows_blurred", i_slint_renderer_femtovg::shadows_blurred);
    source("shadows_coloured", i_slint_renderer_femtovg::shadows_coloured);
}

/// The table as the recorder reads it: how many counts, and each one's name and running total.
pub(crate) trait Counts {
    fn len(&self) -> usize;
    fn at(&self, i: usize) -> (&'static str, u64);
}

struct Table;
impl Counts for Table {
    fn len(&self) -> usize {
        USED.load(Ordering::Acquire)
    }
    fn at(&self, i: usize) -> (&'static str, u64) {
        let s = &SLOTS[i];
        (s.name.get().copied().unwrap_or(""), s.read.get().map_or_else(|| s.value.load(Ordering::Relaxed), |read| read()))
    }
}

/// The app's own table.
pub(crate) fn table() -> &'static dyn Counts {
    &Table
}

// ── The step clock ───────────────────────────────────────────────────────────────────────────────────────────────

/// The tick's marks. `mark("label")` books the time since the previous mark under `label`, so a label names the span
/// of code that ENDS at it: one label per step, or a slow tick is blamed on the wrong step.
pub(crate) struct StepClock {
    last: Instant,
    worst: (&'static str, u32),
    /// Every span of this tick, kept only under `FALCON_TICK_PROF=1` (the only part that allocates).
    spans: Option<Vec<(&'static str, u32)>>,
    /// The switch as the tick's start read it: the tick hands its figures to the recorder.
    recording: bool,
    /// The finer labels ([`Self::mark_fine`]) are read: someone records, or `FALCON_TICK_PROF=1`.
    fine: bool,
}

impl StepClock {
    /// `recording` is [`on`], read once for the whole tick.
    pub(crate) fn start(at: Instant, recording: bool, keep_spans: bool) -> Self {
        Self { last: at, worst: ("", 0), spans: keep_spans.then(Vec::new), recording, fine: recording || keep_spans }
    }

    /// A label the tick has always had: read in every build (the `perf:` line's `worst_step=`).
    #[inline]
    pub(crate) fn mark(&mut self, label: &'static str) {
        self.mark_at(label, Instant::now());
    }

    /// One of the finer labels that split what used to be one span (the Library's roll, the folder surfaces, the
    /// Library's export and file actions). Read only while someone reads it; otherwise its span stays in the next
    /// label, as before, and this costs a branch.
    #[inline]
    pub(crate) fn mark_fine(&mut self, label: &'static str) {
        if self.fine {
            self.mark_at(label, now());
        }
    }

    #[inline]
    pub(crate) fn mark_at(&mut self, label: &'static str, at: Instant) {
        let us = at.saturating_duration_since(self.last).as_micros() as u32;
        self.last = at;
        if us > self.worst.1 {
            self.worst = (label, us);
        }
        if let Some(spans) = &mut self.spans {
            spans.push((label, us));
        }
    }

    /// The slowest span so far and its time in µs (`("", 0)` when no span took a whole microsecond).
    pub(crate) fn worst(&self) -> (&'static str, u32) {
        self.worst
    }

    pub(crate) fn recording(&self) -> bool {
        self.recording
    }

    /// `FALCON_TICK_PROF`'s line for a slow tick: its six slowest spans.
    pub(crate) fn slowest_six(&mut self) -> String {
        let mut top = String::new();
        if let Some(spans) = &mut self.spans {
            spans.sort_by_key(|&(_, us)| std::cmp::Reverse(us));
            for (n, us) in spans.iter().take(6) {
                top.push_str(&format!(" {n}={:.1}ms", *us as f32 / 1000.0));
            }
        }
        top
    }
}

// ── The recorder ─────────────────────────────────────────────────────────────────────────────────────────────────

/// A callback at or over this is written with its name (8 ms: half a picture at 60 Hz, a whole one at 120 Hz).
pub(crate) const CALLBACK_SLOW_US: u32 = 8_000;

/// "Within 300 ms of input": a picture later than that after the last input is not judged unless something moves.
const NEAR_INPUT: Duration = Duration::from_millis(300);

/// At most this many `late:` lines a second; the rest are counted and said on the next line written (`unwritten=`).
const LINES_PER_SECOND: u32 = 20;

/// The tick's live duties (`frame_control`'s `tick_active`) during which the tick itself moves something: it asks for
/// a picture at ITS rate (every 16 ms), not at the screen's. A held arrow, a wheel and a playing GIF are not here:
/// their pictures come as fast as photos or GIF frames do, by design.
pub(crate) fn tick_moves(live: &str) -> bool {
    matches!(live, "overview-drag" | "strip-drag" | "strip-glide" | "tile-slide")
}

/// One picture of the main window.
#[derive(Clone, Copy)]
pub(crate) struct Presented {
    /// The present's completion (the frame trace), or the end of the picture's drawing (the notifier).
    pub at: Instant,
    /// When this picture was first asked for (the frame trace's first demand), if known.
    pub wanted_at: Option<Instant>,
    /// Slint has an animation running (`Window::has_active_animations`).
    pub animating: bool,
}

/// What made a late picture count, for the line's `why=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// Something was moving at the picture before or at this one.
    Moving,
    /// Input within 300 ms.
    Input,
}

/// A late picture: how long it took from being asked for, the gap from the picture before, and why it counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Late {
    pub wait_us: u64,
    pub gap_us: u64,
    pub why: Why,
}

/// A run of motion that the tick paces: its pictures, and how many of them came more than the limit after the one
/// before although each was shown on time once asked for.
#[derive(Clone, Copy)]
struct Paced {
    duty: &'static str,
    pictures: u32,
    over: u32,
    limit_us: u64,
}

/// What ran since the last presented picture (and, for the draw hooks, since the last `perf:` line).
#[derive(Default)]
pub(crate) struct Recorder {
    /// The switch's change count this series belongs to ([`Self::series`]).
    series: u32,
    last_present: Option<Instant>,
    /// Slint was animating at the last present.
    was_animating: bool,
    /// Something moved at the last present (Slint animating, or [`tick_moves`]).
    was_moving: bool,
    last_input: Option<Instant>,
    /// The first input since the last present.
    first_input: Option<Instant>,
    /// The latest tick's live duty.
    tick_live: &'static str,
    tick_worst: (&'static str, u32),
    ticks: u32,
    ticks_us: u64,
    draw_worst: (&'static str, u32),
    /// `BeforeRendering` to `AfterRendering`, summed: the hooks and Slint's own drawing.
    render_us: u64,
    callbacks_us: u64,
    /// The last timed callback: its name, its time, when it ended.
    callback: Option<(&'static str, u32, Instant)>,
    /// The slowest draw hook since the last `perf:` line.
    draw_window: (&'static str, u32),
    /// Each count's total at the last present: the very values the last line was written from.
    base: [u64; MAX_COUNTS],
    paced: Option<Paced>,
    second: Option<Instant>,
    lines: u32,
    unwritten: u32,
}

impl Recorder {
    /// A fresh series when the switch has changed since the last call (Diagnostic logging switched, which also starts
    /// or ends the frame trace): nothing from before is carried into the first picture after it.
    pub(crate) fn series(&mut self, series: u32) {
        if self.series != series {
            *self = Self { series, ..Self::default() };
        }
    }

    /// Input reached the window. The first input after a picture, with nothing moving, is where the person starts to
    /// wait: what the interface thread did before it (the idle ticks of a rest) is not held against the next picture.
    pub(crate) fn input(&mut self, at: Instant) {
        self.last_input = Some(at);
        if self.first_input.is_none() {
            self.first_input = Some(at);
            if !self.was_moving {
                self.forget_work();
            }
        }
    }

    fn forget_work(&mut self) {
        self.tick_worst = ("", 0);
        self.ticks = 0;
        self.ticks_us = 0;
        self.draw_worst = ("", 0);
        self.render_us = 0;
        self.callbacks_us = 0;
    }

    /// The tick ended. Returns the `tick-paced:` line when a run of tick-paced motion ended with this tick.
    pub(crate) fn tick_done(&mut self, worst: (&'static str, u32), tick_us: u32, live: &'static str) -> Option<String> {
        if worst.1 > self.tick_worst.1 {
            self.tick_worst = worst;
        }
        self.ticks += 1;
        self.ticks_us += u64::from(tick_us);
        self.tick_live = live;
        let run = self.paced.filter(|run| run.duty != live)?;
        self.paced = None;
        (run.over > 0).then(|| {
            format!("tick-paced: {} pictures={} over_limit={} limit={:.1}ms", run.duty, run.pictures, run.over, run.limit_us as f64 / 1000.0)
        })
    }

    pub(crate) fn draw_done(&mut self, name: &'static str, us: u32) {
        if us > self.draw_worst.1 {
            self.draw_worst = (name, us);
        }
        if us > self.draw_window.1 {
            self.draw_window = (name, us);
        }
    }

    /// A picture's drawing ended (`AfterRendering`), `us` after it began. With the notifier as the source of pictures
    /// (`shown`), the picture is closed HERE, after its own hooks and drawing, so they are in its own record.
    pub(crate) fn render_end(&mut self, us: u64, shown: Option<Presented>, threshold_us: u64, armed: bool, counts: &dyn Counts)
        -> (Option<u64>, Option<String>) {
        self.render_us += us;
        match shown {
            Some(p) => self.present(p, threshold_us, armed, counts),
            None => (None, None),
        }
    }

    pub(crate) fn callback_done(&mut self, name: &'static str, us: u32, at: Instant) {
        self.callback = Some((name, us, at));
        self.callbacks_us += u64::from(us);
    }

    /// The slowest draw hook since the last call, for the `perf:` line.
    pub(crate) fn take_worst_draw(&mut self) -> (&'static str, u32) {
        std::mem::take(&mut self.draw_window)
    }

    /// The device or the surface was set up anew: the next picture has no picture before it.
    pub(crate) fn forget_present(&mut self) {
        self.last_present = None;
        self.was_animating = false;
        self.was_moving = false;
        self.paced = None;
    }

    /// Whether this picture is late: it was asked for, and reached the screen more than the limit after that.
    ///
    /// Judged only while a person could see it: within 300 ms of input, or with something moving at the picture
    /// before or at this one (so the first and the last picture of a motion are judged too). The wait never starts
    /// before the picture before. Three ways to be late:
    /// 1. Slint was animating at the picture before and at this one: an animation asks for every picture of the screen,
    ///    so the wait is the gap between the two.
    /// 2. The picture was asked for (the frame trace's first demand) more than the limit before it was shown.
    /// 3. It was shown promptly once asked for, but the first input was more than the limit ago and the interface
    ///    thread itself worked for at least half the limit since then (`busy_us`: ticks, timed callbacks, drawing). A
    ///    click whose callback took 30 ms is late; a held arrow whose next photo took 30 ms to DECODE on a worker is not.
    ///
    /// Motion the tick paces (a glide, a drag) asks for a picture every 16 ms: on a fast screen its pictures are more
    /// than the limit apart with each of them on time. That is not lateness (way 2 finds nothing); [`Self::present`]
    /// counts it for the `tick-paced:` line.
    pub(crate) fn judge(&self, p: Presented, threshold_us: u64, busy_us: u64) -> Option<Late> {
        let before = self.last_present?;
        let moving = self.was_moving || p.animating || tick_moves(self.tick_live);
        let near_input = self.last_input.is_some_and(|i| p.at.saturating_duration_since(i) <= NEAR_INPUT);
        if !moving && !near_input {
            return None;
        }
        let gap_us = p.at.saturating_duration_since(before).as_micros() as u64;
        let since = |from: Instant| p.at.saturating_duration_since(from.max(before)).as_micros() as u64;
        let animated = (self.was_animating && p.animating).then_some(gap_us);
        let asked = p.wanted_at.map(since);
        let touched = self.first_input.filter(|_| near_input).map(since);
        if let Some(wait) = animated.max(asked).filter(|w| *w > threshold_us) {
            let why = if moving { Why::Moving } else { Why::Input };
            let wait_us = if moving { wait } else { wait.max(touched.unwrap_or(0)) };
            return Some(Late { wait_us, gap_us, why });
        }
        let touched = touched?;
        (touched > threshold_us && busy_us.saturating_mul(2) >= threshold_us).then_some(Late { wait_us: touched, gap_us, why: Why::Input })
    }

    /// One presented picture. Returns the `late:` line when it was late and the recorder is `armed`; the gap from the
    /// picture before (µs) is returned either way, for the frame profile. Then what ran is forgotten: the next picture
    /// starts clean. Each count is read ONCE: the value a line is written from is the next picture's baseline, so no
    /// work falls between two lines.
    pub(crate) fn present(&mut self, p: Presented, threshold_us: u64, armed: bool, counts: &dyn Counts) -> (Option<u64>, Option<String>) {
        let gap = self.last_present.map(|b| p.at.saturating_duration_since(b).as_micros() as u64);
        let busy_us = self.ticks_us + self.callbacks_us + self.render_us;
        let late = if armed { self.judge(p, threshold_us, busy_us) } else { None };
        let n = counts.len().min(MAX_COUNTS);
        let mut read = [("", 0u64); MAX_COUNTS];
        for (i, cell) in read[..n].iter_mut().enumerate() {
            *cell = counts.at(i);
        }
        let line = late.and_then(|late| {
            let second = self.second.filter(|s| p.at.saturating_duration_since(*s) < Duration::from_secs(1));
            if second.is_none() {
                self.second = Some(p.at);
                self.lines = 0;
            }
            if self.lines >= LINES_PER_SECOND {
                self.unwritten += 1;
                return None;
            }
            self.lines += 1;
            Some(self.line(p, late, threshold_us, &read[..n]))
        });
        for (base, (_, total)) in self.base[..n].iter_mut().zip(&read[..n]) {
            *base = *total;
        }
        // Motion the tick paces: count its pictures, and those that came more than the limit after the one before
        // without being late. Said once, when the run ends (`tick_done`).
        if armed && tick_moves(self.tick_live) {
            let duty = self.tick_live;
            let run = self.paced.filter(|run| run.duty == duty).unwrap_or(Paced { duty, pictures: 0, over: 0, limit_us: threshold_us });
            let over = run.pictures > 0 && late.is_none() && gap.is_some_and(|g| g > threshold_us);
            self.paced = Some(Paced { pictures: run.pictures + 1, over: run.over + u32::from(over), limit_us: threshold_us, ..run });
        }
        self.last_present = Some(p.at);
        self.was_animating = p.animating;
        self.was_moving = p.animating || tick_moves(self.tick_live);
        self.first_input = None;
        self.forget_work();
        (gap, line)
    }

    fn line(&mut self, p: Presented, late: Late, threshold_us: u64, read: &[(&'static str, u64)]) -> String {
        use std::fmt::Write;
        let ms = |us: u64| us as f64 / 1000.0;
        let mut s = String::with_capacity(320);
        let _ = write!(s, "late: wait={:.1}ms gap={:.1}ms limit={:.1}ms why=", ms(late.wait_us), ms(late.gap_us), ms(threshold_us));
        match late.why {
            Why::Moving if tick_moves(self.tick_live) => { let _ = write!(s, "moving:{}", self.tick_live); }
            Why::Moving => s.push_str("moving:animation"),
            Why::Input => s.push_str("input"),
        }
        match self.last_input {
            Some(i) => { let _ = write!(s, " input={:.0}ms_ago", ms(p.at.saturating_duration_since(i).as_micros() as u64)); }
            None => s.push_str(" input=-"),
        }
        let named = |s: &mut String, field: &str, (name, us): (&'static str, u32)| {
            if us == 0 { let _ = write!(s, " {field}=-"); } else { let _ = write!(s, " {field}={name}:{:.1}ms", ms(u64::from(us))); }
        };
        named(&mut s, "tick", self.tick_worst);
        let _ = write!(s, " ticks={}/{:.1}ms", self.ticks, ms(self.ticks_us));
        named(&mut s, "draw", self.draw_worst);
        let _ = write!(s, " render={:.1}ms", ms(self.render_us));
        match self.callback {
            Some((name, us, at)) => {
                let _ = write!(s, " callback={name}:{:.1}ms,{:.0}ms_ago", ms(u64::from(us)), ms(p.at.saturating_duration_since(at).as_micros() as u64));
            }
            None => s.push_str(" callback=-"),
        }
        for ((name, total), base) in read.iter().zip(&self.base) {
            let _ = write!(s, " {name}={}", total.saturating_sub(*base));
        }
        if FULL.load(Ordering::Relaxed) {
            s.push_str(" counts_full");
        }
        if self.unwritten > 0 {
            let _ = write!(s, " unwritten={}", std::mem::take(&mut self.unwritten));
        }
        s
    }
}

/// The `callback:` line of a timed callback, or none under [`CALLBACK_SLOW_US`].
pub(crate) fn callback_line(name: &str, us: u32) -> Option<String> {
    (us >= CALLBACK_SLOW_US).then(|| format!("callback: {name} took {:.1} ms on the interface thread", us as f32 / 1000.0))
}

// ── The interface thread's own recorder ──────────────────────────────────────────────────────────────────────────

thread_local! {
    /// Borrowed for one call at a time and never across code that could come back here.
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// The recorder, in the series the switch is in now. Reached only with the switch on.
fn with<R>(f: impl FnOnce(&mut Recorder) -> R) -> Option<R> {
    let series = SERIES.load(Ordering::Relaxed);
    RECORDER
        .try_with(|r| {
            r.try_borrow_mut().ok().map(|mut r| {
                r.series(series);
                f(&mut r)
            })
        })
        .ok()
        .flatten()
}

/// A line of the instruments: to the log with Diagnostic logging on, to stderr in a debug build without it.
fn write_line(line: &str) {
    let switch = SWITCH.load(Ordering::Relaxed);
    if switch & LOGGING != 0 {
        crate::log_event(line);
    } else if switch & DEBUG_BUILD != 0 {
        eprintln!("{line}");
    }
}

fn write_presented((gap, line): (Option<u64>, Option<String>), threshold_us: u64) {
    if let Some(gap) = gap.filter(|_| crate::support::frame_prof_armed()) {
        crate::support::note_frame_gap(gap, threshold_us);
    }
    if let Some(line) = line {
        write_line(&line);
    }
}

/// Actual input reached the main window (the same stamp as the glass timing judge's clock, `frame_control::wire`).
pub(crate) fn input(at: Instant) {
    if on() {
        with(|r| r.input(at));
    }
}

/// The tick ended: its slowest span, its whole time, its live duty. Nothing when the tick's start read the switch off.
pub(crate) fn tick_done(steps: &StepClock, tick_us: u32, live: &'static str) {
    if !steps.recording() {
        return;
    }
    if let Some(line) = with(|r| r.tick_done(steps.worst(), tick_us, live)).flatten() {
        if armed_of(SWITCH.load(Ordering::Relaxed)) {
            write_line(&line);
        }
    }
}

/// Runs one draw hook under its name.
#[inline]
pub(crate) fn draw<R>(name: &'static str, hook: impl FnOnce() -> R) -> R {
    draw_if(on(), name, hook)
}

/// [`draw`] with the switch given.
#[inline]
pub(crate) fn draw_if<R>(on: bool, name: &'static str, hook: impl FnOnce() -> R) -> R {
    if !on {
        return hook();
    }
    let start = now();
    let out = hook();
    let us = now().saturating_duration_since(start).as_micros() as u32;
    with(|r| r.draw_done(name, us));
    out
}

/// A picture's drawing begins (`BeforeRendering`): its start, or nothing with the switch off.
pub(crate) fn render_begin() -> Option<Instant> {
    on().then(now)
}

/// A picture's drawing ended (`AfterRendering`); `began` is [`render_begin`]'s answer. Returns the time between the two
/// (µs: the hooks and Slint's own drawing). Without the frame trace this also closes the picture
/// ([`Recorder::render_end`]); `animating` is asked only then.
pub(crate) fn render_end(began: Option<Instant>, animating: impl FnOnce() -> bool) -> Option<u64> {
    let began = began?;
    let at = now();
    let us = at.saturating_duration_since(began).as_micros() as u64;
    let switch = SWITCH.load(Ordering::Relaxed);
    let shown = (mode_of(switch) == Mode::Notifier).then(|| Presented { at, wanted_at: None, animating: animating() });
    let threshold_us = late_threshold_us();
    if let Some(out) = with(|r| r.render_end(us, shown, threshold_us, armed_of(switch), table())) {
        write_presented(out, threshold_us);
    }
    Some(us)
}

/// One presented picture of the main window, from the frame trace (Diagnostic logging on). Feeds the frame profile's
/// gap (`FALCON_FRAME_PROF=1`) and writes the `late:` line of a late picture.
pub(crate) fn presented(p: Presented) {
    let switch = SWITCH.load(Ordering::Relaxed);
    if mode_of(switch) != Mode::Trace {
        return;
    }
    let threshold_us = late_threshold_us();
    if let Some(out) = with(|r| r.present(p, threshold_us, true, table())) {
        write_presented(out, threshold_us);
    }
}

/// The slowest draw hook since the last `perf:` line (none with the switch off: no hook was timed).
pub(crate) fn take_worst_draw() -> (&'static str, u32) {
    if !on() {
        return ("", 0);
    }
    with(Recorder::take_worst_draw).unwrap_or_default()
}

pub(crate) fn forget_present() {
    if on() {
        with(Recorder::forget_present);
    }
}

/// A timed callback: `let _t = late_frames::callback("fold");` as the callback's first line.
#[must_use = "the callback is timed until this is dropped: bind it to `_t`, not to `_`"]
pub(crate) struct Callback {
    name: &'static str,
    /// None with the switch off: nothing is read and nothing is written.
    start: Option<Instant>,
}

pub(crate) fn callback(name: &'static str) -> Callback {
    callback_if(on(), name)
}

/// [`callback`] with the switch given.
pub(crate) fn callback_if(on: bool, name: &'static str) -> Callback {
    Callback { name, start: on.then(now) }
}

impl Drop for Callback {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let at = now();
        let us = at.saturating_duration_since(start).as_micros() as u32;
        with(|r| r.callback_done(self.name, us, at));
        if let Some(line) = callback_line(self.name, us) {
            write_line(&line);
        }
    }
}

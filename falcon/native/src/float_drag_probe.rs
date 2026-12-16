//! `FALCON_DEBUG_FLOAT_DRAG=<start_ms>:<dur_ms>[:upload]`: a no-click drag of the floating EXIF panel (15 November
//! 2026, the drag-smoothness round). A developer switch in the `FALCON_DEBUG_*` family (`main.rs`, "self-driving
//! debug hooks"): inert unless the variable is set and parses, and it ships in release builds like the rest.
//!
//! WHY IT EXISTS. The owner: "the glass panels like the floating exif panel (opened from context menu) may
//! drop frames when dragging right after scrolled past a few photos and stopped." That needs a drag at a
//! chosen moment after a browse, and a clicking test cannot run while the owner is at the PC. So this drags
//! floating EXIF panel 0 by its header with REAL pointer events through the Slint window
//! (`slint::Window::dispatch_event`: a move onto the header, the left button pressed there, a move about every
//! [`MOVE_EVERY_MS`] ms along a circle of [`RADIUS`] px, the button released at the end). The panel's own
//! title-row drag arms run (`PanelHeader`'s `phlead`, `ui/panels.slint`), every move redraws, and the release
//! publishes the landing through `float-exif-moved`, exactly as a hand's drag does. Open the panel first with `FALCON_DEBUG_FLOAT_EXIF`.
//!
//! WHAT IT WRITES TO THE LOG. One line at the press and one at the release (the release line also says where
//! the panel went, which proves the drag took hold), then the time of every frame Slint drew between the two
//! (`BeforeRendering` to `BeforeRendering`, in µs), so a measurement can count frames per quarter second and
//! list the long gaps. The app's own frame timer (`FALCON_FRAME_PROF`) reports once per 1.5 s, too coarse to
//! see a burst of under two seconds from the inside.
//!
//! THE MOVES COME FROM THEIR OWN THREAD, each handed to the interface thread on its own (as the system hands
//! over a mouse's moves), and at most one waits at a time: while the interface thread is held up, moves merge
//! into one, as Windows merges mouse moves. A Slint timer would tie the moves' rate to the event loop's own
//! timer and to the very frames being measured.
//!
//! THE `:upload` FORM presses inside an upload. From `start_ms` the switch waits, and the press goes down the
//! moment the upload thread next STARTS a full-size photo's upload (or after 4 s, if none starts; the press
//! line says which). It exists for one measurement: what a drag feels when its press lands while a
//! full-size upload is under way, which no fixed time can hit. (A photo still being decoded at the press is
//! held back by the publish gate and is not uploaded during the drag; one already uploading runs on.)
//!
//! LIMITS, said plainly. The real pointer still works: a hand moving the mouse over the test window during
//! the drag sends its own moves to the same drag. And the frame times are the interface thread's (when Slint
//! began each frame), not the screen's.

use crate::*;
use slint::platform::{PointerEventButton, WindowEvent};
use std::sync::atomic::AtomicU32;

/// The circle's radius in logical px, and the time of one turn. A turn of 1.5 s is about 630 px a second,
/// a brisk hand's drag. (The round's brief gave "about 150 px"; the turn time is the builder's.)
pub(crate) const RADIUS: f32 = 150.0;
pub(crate) const TURN_MS: f32 = 1500.0;
/// One move about every 8 ms: a 125 Hz mouse, the slowest common report rate.
pub(crate) const MOVE_EVERY_MS: u64 = 8;

/// `<start_ms>:<dur_ms>[:upload]`, whole numbers, whitespace-tolerant: the press `start_ms` after start (at
/// most ten minutes, as `FALCON_DEBUG_COMPARE`) and the release `dur_ms` later (1 ms to two minutes). With
/// `:upload` the press waits, from `start_ms`, for the next full-size upload to start. Anything else leaves
/// the switch inert.
pub(crate) fn parse(v: &str) -> Option<(u64, u64, bool)> {
    let mut parts = v.split(':');
    let start = parts.next()?.trim().parse::<u64>().ok().filter(|ms| *ms <= 600_000)?;
    let dur = parts.next()?.trim().parse::<u64>().ok().filter(|ms| (1..=120_000).contains(ms))?;
    let on_upload = match parts.next().map(str::trim) {
        None => false,
        Some("upload") => true,
        Some(_) => return None,
    };
    parts.next().is_none().then_some((start, dur, on_upload))
}

// The `:upload` form: the upload thread says when a full-size upload starts; the switch's watcher hears it.
static WAITING_FOR_UPLOAD: AtomicBool = AtomicBool::new(false);
static UPLOAD_STARTED: AtomicBool = AtomicBool::new(false);

/// How long the `:upload` form waits for an upload before it presses anyway.
const UPLOAD_WAIT: Duration = Duration::from_secs(4);

/// Called by the upload thread as it starts a full-size photo's upload. One relaxed load unless the
/// `:upload` form is waiting.
#[inline]
pub(crate) fn note_full_upload_start() {
    if WAITING_FOR_UPLOAD.load(Ordering::Relaxed) {
        UPLOAD_STARTED.store(true, Ordering::Release);
    }
}

/// Where the press lands for a panel whose stored position is `panel`: on the header's drag handle, 40 px
/// into it and at its mid height. The header strip starts at the panel's padding (`Theme.space-4`, 16 px) and
/// is as tall as its buttons (`Theme.hit-primary`, 28 px); the handle is the strip left of the pin and the ×.
/// `the_drag_switch_presses_the_header_and_moves_the_panel` pins that this point is on the handle.
pub(crate) fn header_point(panel: (f32, f32)) -> (f32, f32) {
    (panel.0 + 16.0 + 40.0, panel.1 + 16.0 + 14.0)
}

/// The pointer's place `elapsed_ms` after the press: a circle of [`RADIUS`] that starts AT the press point (its
/// top) and lies below it, so the panel moves right, down, left and back up and never rises above where it
/// opened (the panel's own clamp keeps it under the title bar, and a clamped panel would not move).
pub(crate) fn point(press: (f32, f32), elapsed_ms: f32) -> (f32, f32) {
    let a = std::f32::consts::TAU * elapsed_ms / TURN_MS;
    (press.0 + RADIUS * a.sin(), press.1 + RADIUS * (1.0 - a.cos()))
}

// ── The frame times between the press and the release ────────────────────────────────────────────────────
// `ARMED` is the whole cost with the switch unset: one relaxed load and a branch per frame. The list itself
// is the interface thread's (the rendering notifier and the release both run there).
static ARMED: AtomicBool = AtomicBool::new(false);
thread_local! {
    static FRAMES: RefCell<Vec<Instant>> = const { RefCell::new(Vec::new()) };
}

/// Called from the rendering notifier at every `BeforeRendering`. Records the frame's start while a drag of
/// this switch is in progress; nothing otherwise.
#[inline]
pub(crate) fn note_frame() {
    if !ARMED.load(Ordering::Relaxed) {
        return;
    }
    FRAMES.with(|f| f.borrow_mut().push(Instant::now()));
}

fn at(p: (f32, f32)) -> slint::LogicalPosition {
    slint::LogicalPosition::new(p.0, p.1)
}

/// The press: the pointer arrives over the header, then the left button goes down there.
pub(crate) fn press(a: &MainWindow, p: (f32, f32)) {
    a.window().dispatch_event(WindowEvent::PointerMoved { position: at(p) });
    a.window().dispatch_event(WindowEvent::PointerPressed { position: at(p), button: PointerEventButton::Left });
}

/// One move of the held pointer.
pub(crate) fn move_to(a: &MainWindow, p: (f32, f32)) {
    a.window().dispatch_event(WindowEvent::PointerMoved { position: at(p) });
}

/// The release, where the pointer is.
pub(crate) fn release(a: &MainWindow, p: (f32, f32)) {
    a.window().dispatch_event(WindowEvent::PointerReleased { position: at(p), button: PointerEventButton::Left });
}

fn panel0(a: &MainWindow) -> Option<(f32, f32)> {
    use slint::Model;
    a.get_float_exif().row_data(0).map(|p| (p.x, p.y))
}

/// Reads the variable and, when it parses, arms the drag. Called once at start, with the family.
pub(crate) fn arm(app: &MainWindow) {
    let Some((start_ms, dur_ms, on_upload)) = std::env::var("FALCON_DEBUG_FLOAT_DRAG").ok().as_deref().and_then(parse) else {
        return;
    };
    let aw = app.as_weak();
    slint::Timer::single_shot(Duration::from_millis(start_ms), move || {
        if !on_upload {
            if let Some(a) = aw.upgrade() {
                begin(&a, dur_ms, "");
            }
            return;
        }
        // The `:upload` form: a watcher of its own waits for the upload thread's word, then hands the
        // press to the interface thread.
        UPLOAD_STARTED.store(false, Ordering::Release);
        WAITING_FOR_UPLOAD.store(true, Ordering::Release);
        log_event("dbg: FALCON_DEBUG_FLOAT_DRAG armed: the press goes down when the next full-size upload starts");
        let aw = aw.clone();
        let armed = Instant::now();
        let spawned = std::thread::Builder::new().name("falcon-debug-float-drag-wait".into()).spawn(move || {
            while !UPLOAD_STARTED.load(Ordering::Acquire) && armed.elapsed() < UPLOAD_WAIT {
                std::thread::sleep(Duration::from_micros(200));
            }
            let heard = UPLOAD_STARTED.load(Ordering::Acquire).then(Instant::now);
            WAITING_FOR_UPLOAD.store(false, Ordering::Release);
            let _ = aw.upgrade_in_event_loop(move |a| {
                let how = match heard {
                    // How long the press took to reach the interface thread after the upload's start was
                    // heard (the watcher looks every 0.2 ms).
                    Some(at) => format!(" (within {:.1} ms of a full-size upload's start)", at.elapsed().as_secs_f32() * 1000.0),
                    None => " (no full-size upload started within 4 s: pressed anyway)".to_string(),
                };
                begin(&a, dur_ms, &how);
            });
        });
        if spawned.is_err() {
            WAITING_FOR_UPLOAD.store(false, Ordering::Release);
            log_event("dbg: FALCON_DEBUG_FLOAT_DRAG could not start its waiting thread; nothing done");
        }
    });
}

/// The press and the whole drag (called on the interface thread). `how`: what the press line adds about
/// when it went down.
fn begin(a: &MainWindow, dur_ms: u64, how: &str) {
    {
        let Some(panel) = panel0(a) else {
            log_event("dbg: FALCON_DEBUG_FLOAT_DRAG no floating EXIF panel is open; nothing to do (open one first with FALCON_DEBUG_FLOAT_EXIF)");
            return;
        };
        let p0 = header_point(panel);
        FRAMES.with(|f| {
            let mut f = f.borrow_mut();
            f.clear();
            f.reserve(4096);
        });
        let t0 = Instant::now();
        ARMED.store(true, Ordering::Relaxed);
        press(a, p0);
        log_event(&format!(
            "dbg: FALCON_DEBUG_FLOAT_DRAG press on panel 0's header at ({:.0}, {:.0}), panel at ({:.0}, {:.0}); dragging for {dur_ms} ms{how}",
            p0.0, p0.1, panel.0, panel.1
        ));
        let moves = Arc::new(AtomicU32::new(0));
        let waiting = Arc::new(AtomicBool::new(false));
        let aw = a.as_weak();
        let spawned = std::thread::Builder::new().name("falcon-debug-float-drag".into()).spawn(move || {
            let dur = Duration::from_millis(dur_ms);
            loop {
                std::thread::sleep(Duration::from_millis(MOVE_EVERY_MS));
                if t0.elapsed() >= dur {
                    break;
                }
                // At most one move waits for the interface thread at a time (see the module's top).
                if waiting.swap(true, Ordering::AcqRel) {
                    continue;
                }
                let (waiting, moves) = (waiting.clone(), moves.clone());
                let sent = aw.upgrade_in_event_loop(move |a| {
                    waiting.store(false, Ordering::Release);
                    move_to(&a, point(p0, t0.elapsed().as_secs_f32() * 1000.0));
                    moves.fetch_add(1, Ordering::Relaxed);
                });
                if sent.is_err() {
                    return; // the event loop has ended
                }
            }
            let _ = aw.upgrade_in_event_loop(move |a| {
                let end = point(p0, dur_ms as f32);
                move_to(&a, end);
                release(&a, end);
                ARMED.store(false, Ordering::Relaxed);
                let landed = panel0(&a);
                log_event(&format!(
                    "dbg: FALCON_DEBUG_FLOAT_DRAG release at ({:.0}, {:.0}) after {} moves in {} ms; panel 0 went from ({:.0}, {:.0}) to {}",
                    end.0,
                    end.1,
                    moves.load(Ordering::Relaxed),
                    t0.elapsed().as_millis(),
                    panel.0,
                    panel.1,
                    landed.map_or("nowhere (closed during the drag)".to_string(), |(x, y)| format!("({x:.0}, {y:.0})")),
                ));
                log_frames(t0);
            });
        });
        if let Err(e) = spawned {
            ARMED.store(false, Ordering::Relaxed);
            release(a, p0);
            log_event(&format!("dbg: FALCON_DEBUG_FLOAT_DRAG could not start its move thread ({e}); released at once"));
        }
    }
}

/// The frames drawn during the drag, as lines of at most 200 intervals: the first number of the first line
/// is the first frame's time after the press, every other number the time since the frame before (µs).
fn log_frames(t0: Instant) {
    let frames = FRAMES.with(|f| std::mem::take(&mut *f.borrow_mut()));
    log_event(&format!("dbg: FALCON_DEBUG_FLOAT_DRAG frames n={} (us: the first after the press, then frame to frame)", frames.len()));
    let mut prev = t0;
    for (k, chunk) in frames.chunks(200).enumerate() {
        let mut line = format!("dbg: FALCON_DEBUG_FLOAT_DRAG frames part={k}:");
        for &t in chunk {
            line.push_str(&format!(" {}", t.saturating_duration_since(prev).as_micros()));
            prev = t;
        }
        log_event(&line);
    }
}


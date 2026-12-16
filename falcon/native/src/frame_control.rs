//! Main window frame scheduling and native input.
//! `State::new` seeds the clocks and returns the timer kept by startup. `wire`
//! installs the single native event filter before the window starts dispatching.
//! `start` registers the ordered frame pipeline, its panic recovery and idle scheduling.
//!
//! Readable by others: `judge_input_at` is the glass timing judge's input clock.
//! On macOS, `note_menu_activity` wakes the timer for actions handled by AppKit.

use std::cell::OnceCell;

use crate::*;

pub(crate) fn whole_folder_thumbnail_cap(
    limits: support::EfficiencyLimits,
    pressure: memory_pressure::Pressure,
    held: bool,
    ready: impl FnOnce() -> bool,
    quiet: impl FnOnce() -> (crate::hands_clock::State, Duration),
) -> Option<usize> {
    if limits.thumbs != support::ThumbScope::WholeFolder || held || pressure.active {
        return None;
    }
    let cap = pressure.thumbnail_cap(limits.thumbs_max);
    #[cfg(windows)]
    if cap <= THUMB_CACHE_MAX {
        return None;
    }
    if !ready() {
        return None;
    }
    let (hands, since_browse) = quiet();
    folder_grid::whole_folder_settled(hands, since_browse).then_some(cap)
}

const PANIC_SURFACE_TICKS: u32 = 30; // N9: ~0.5 s of consecutive tick panics → surface + rescue-flush

fn zoom_preparation_power(power: &browse_limits::PowerWatch) -> bool {
    power.on_battery() == Some(false)
}

#[cfg(test)]
#[test]
fn zoom_review_balanced_prepares_off_battery_once_power_is_sampled() {
    use support::PowerSource;

    for (source, expected) in [
        (None, false),
        (Some(PowerSource::Dc), false),
        (Some(PowerSource::Ac), true),
        (Some(PowerSource::Unknown), true),
    ] {
        let power = browse_limits::PowerWatch::with_sample(source);
        assert_eq!(
            zoom_source::mode_allows(support::MODE_BALANCED, zoom_preparation_power(&power)),
            expected,
            "power sample {source:?}"
        );
    }
}
const PANIC_REFLUSH_TICKS: u32 = 300; // N9: re-flush the selection every ~5 s while panicking persists

/// The tick's body, shared by its timer and its wake (`TickPosture::wake_now`).
type TickBody = RefCell<dyn FnMut()>;

/// A WAKE: the tick's body and the window it serves (the main window), both WEAK for the same reason as the posture's
/// `timer` (the body holds the posture that holds this). Every taker of a wake makes that window's tree before the body
/// runs ([`serve_wake`], [`regular_tick`]).
#[derive(Clone)]
struct Wake {
    body: std::rc::Weak<TickBody>,
    window: slint::Weak<MainWindow>,
}

/// v0.8.142 (POSTURE T1) — THE ADAPTIVE TICK'S POSTURE CELL.
///
/// Shared (Rc, UI-thread only) by the two parties that can change the tick's rate: the winit window
/// -event filter, which SNAPS BACK to full rate before an event is handled, and the tick's own tail,
/// which drops to idle once its ACTIVE enumeration and the hysteresis both say nothing is live. The
/// rate constants and the decision rule are in `support` ([`support::TICK_FULL_MS`],
/// [`support::TICK_IDLE_MS`], [`support::tick_wants_full`]); this type owns only the *state*.
///
/// `timer` is a WEAK handle on purpose. The tick's own callback holds an `Rc<TickPosture>`, so a
/// strong handle here would close the cycle Timer → callback → posture → Timer and leak the timer
/// (and every capture in the frame closure) for the life of the process. The strong `Rc` stays
/// a local in the setup scope, which outlives `app.run()`.
struct TickPosture {
    timer: std::rc::Weak<slint::Timer>,
    /// true = FULL (16 ms). Seeded true: the timer is STARTED at full rate, so the state and the
    /// timer agree before the first tick, and the first transition logged is a real one.
    full: Cell<bool>,
    /// The last window event or navigation. Seeded at setup so boot runs at full rate.
    last_activity: Cell<Instant>,
    /// The tick's body and its window ([`Wake`]): run at once by an input that wakes the tick from rest
    /// ([`TickPosture::note_activity`]). Set once by `start`.
    wake: RefCell<Option<Wake>>,
}

impl TickPosture {
    /// A window event (or any other genuine activity) happened. Stamp the clock and, if we were
    /// idling, restart the timer at FULL *now* — before the caller lets the event proceed to its
    /// normal handling. That ordering is the whole of the first-input guarantee: `set_interval`
    /// re-anchors a running Slint timer to `now + interval`, so the tick that will service this
    /// event fires ≤ 16 ms from here whether the app has been idle for 200 ms or an hour.
    /// v0.9.67 (F2): `why` is a parameter now, because there are TWO snap-back choke points on the
    /// mac line and a log that calls both of them "window event" cannot tell a field reader which
    /// one un-idled the app. The winit filter passes `"window event"`, so its line is byte-identical
    /// to v0.9.66 on every platform; the macOS menu-bar arm passes `"menu action"`.
    ///
    /// THE FIRST RESPONSE AFTER REST (the lag round, 1 December 2026): re-anchored, the tick that serves the input
    /// came a whole full-rate period (16 ms) after it, so whatever a tick step writes for the input (a panel's rows, a
    /// pill's value, the next photo) came a picture or two after the window's own answer, and at 60 Hz it raced the
    /// window's next picture (16.7 ms). An input that wakes the tick from rest therefore also asks for one run of the
    /// tick's body before anything else ([`TickPosture::wake_now`]). At full rate nothing is added: the next tick is
    /// at most 16 ms away anyway, as it was before.
    fn note_activity(&self, now: Instant, why: &'static str) {
        self.last_activity.set(now);
        let was_resting = !self.full.get();
        self.set_full(true, why);
        if was_resting {
            self.wake_now();
        }
    }

    /// The tick's body and the window it serves are given to the posture once ([`start`]); from then on every picture
    /// of that window starts by running a wake that waits ([`wake_at_draw`], the renderer's `before_draw` hook).
    fn arm_wake(&self, body: &Rc<TickBody>, app: &MainWindow) {
        *self.wake.borrow_mut() = Some(Wake { body: Rc::downgrade(body), window: app.as_weak() });
        i_slint_renderer_femtovg::before_draw::set(Some(wake_at_draw));
    }

    /// Ask for one run of the tick's body, by whichever comes first after the event being handled now
    /// ([`serve_wake`]): the window's next picture (the start of its draw runs the body first, [`wake_at_draw`]:
    /// after a quiet spell the window may draw the picture the input asked for in the same turn of the event loop,
    /// before Slint serves its timers, Codex review 118), a zero-delay timer (for an input that draws nothing itself;
    /// on macOS the display link serves timers before it draws, and winit serves them as a turn of the event loop
    /// begins, so it can come first, Codex review 123), or the regular tick ([`regular_tick`]). The first takes the
    /// request; the others find none, so the body runs once for it. Each makes the window's tree first.
    fn wake_now(&self) {
        let Some(body) = self.wake.borrow().clone() else { return };
        WAKE_PENDING.with(|p| *p.borrow_mut() = Some(body));
        slint::Timer::single_shot(Duration::ZERO, run_pending_wake);
    }

    /// Apply a posture. A no-op when the posture is unchanged — which matters twice: `set_interval`
    /// re-anchors the timer (calling it every tick would make the period *tick duration + interval*
    /// and drift the shipped 62.5 Hz), and the log gets one line per TRANSITION rather than 62 a
    /// second. While FULL the timer is therefore left strictly alone, exactly as it was before this
    /// round existed.
    fn set_full(&self, full: bool, why: &str) {
        if self.full.get() == full {
            return;
        }
        self.full.set(full);
        let ms = if full { support::TICK_FULL_MS } else { support::TICK_IDLE_MS };
        if let Some(t) = self.timer.upgrade() {
            t.set_interval(Duration::from_millis(ms));
        }
        log_event(&format!(
            "tick: {} {:.1} Hz ({why})",
            if full { "full" } else { "idle" },
            1000.0 / ms as f32
        ));
    }
}

thread_local! {
    /// The wake while an input that woke the tick from rest still waits for its run ([`TickPosture::wake_now`]).
    static WAKE_PENDING: RefCell<Option<Wake>> = const { RefCell::new(None) };
}

/// Slint makes what an input opened and runs the `changed` and `init` handlers that are due: the call Slint makes first
/// in every draw (`ensure_tree_instantiated`). A wake's body runs after it wherever the wake is taken, so the tick
/// finds an opened panel made, as a tick after the input's own picture does: the Review panel's list exists and has
/// taken, as it was made, every scroll request made before it (`scroller-made`), so the tick's request to stand at
/// the current photo is a new one it applies.
fn make_tree(window: &slint::Window) {
    i_slint_core::window::WindowInner::from_pub(window).ensure_tree_instantiated();
}

/// The wake's zero-delay timer ([`TickPosture::wake_now`]): it serves the wake if no draw served it first.
fn run_pending_wake() {
    serve_wake(None);
}

/// Serve the wake that waits, if an input woke the tick from rest and no run has served it yet: make its window's tree
/// ([`make_tree`]), then run the tick's body once. Called at the start of a draw ([`wake_at_draw`], `drawn` the window
/// drawn) and by the wake's zero-delay timer (`drawn` none). A draw of ANOTHER window on this thread (the Mac's
/// toolbar window, an offscreen adapter) leaves the wake for the main window's draw, the timer or the regular tick
/// (Codex review 123): it would make the wrong window's tree. A body that is running (a picture drawn from inside the
/// tick) is not entered: the request stays for the next taker. Read with no dependency taken, as Slint's own pre-draw
/// work is.
fn serve_wake(drawn: Option<&slint::Window>) {
    let Some(wake) = WAKE_PENDING.with(|p| p.borrow().clone()) else { return };
    let (Some(body), Some(app)) = (wake.body.upgrade(), wake.window.upgrade()) else {
        WAKE_PENDING.with(|p| *p.borrow_mut() = None);
        return;
    };
    if drawn.is_some_and(|drawn| !std::ptr::eq(drawn, app.window())) {
        return;
    }
    i_slint_core::properties::evaluate_no_tracking(|| {
        make_tree(app.window());
        let Ok(mut run) = body.try_borrow_mut() else { return };
        WAKE_PENDING.with(|p| *p.borrow_mut() = None);
        (*run)();
    });
}

/// THE WAKE AT THE START OF A DRAW: the first thing every draw on the interface thread does (the vendored FemtoVG
/// renderer's `before_draw` hook, set by [`TickPosture::arm_wake`]), before the surface is acquired and before Slint's
/// own pre-draw work. With a wake waiting for the window drawn, in the order of a tick that comes after the input's own
/// picture, all in that one picture:
/// 1. the window's own answer to the input: Slint makes what the input opened ([`make_tree`]);
/// 2. the tick ([`serve_wake`]);
/// 3. Slint's pre-draw work (`draw_contents`) runs the handlers of what the tick wrote: the list takes its place in
///    `changed feed` before it is drawn.
///
/// The window's "before rendering" hook, where the wake ran at first, came after Slint's handlers: what goes through a
/// handler missed the picture (Codex review 121). Without a wake this costs one thread-local read. The tick's time is
/// counted once, as the tick's (`late_frames::tick_done`), not as the picture's.
pub(crate) fn wake_at_draw(window: &slint::Window) {
    if WAKE_PENDING.with(|p| p.borrow().is_none()) {
        return;
    }
    serve_wake(Some(window));
}

/// ONE RUN OF THE REGULAR TICK (its timer's callback). A wake that waits is this run's: it is the run the input waited
/// for, and the wake's window's tree is made first, as every taker of a wake does ([`serve_wake`]). A body that is
/// running is not entered, and its wake stays.
fn regular_tick(body: &TickBody) {
    let Ok(mut run) = body.try_borrow_mut() else { return };
    if let Some(app) = WAKE_PENDING.with(|p| p.borrow_mut().take()).and_then(|wake| wake.window.upgrade()) {
        i_slint_core::properties::evaluate_no_tracking(|| make_tree(app.window()));
    }
    (*run)();
}

// ── v0.9.67 (F2 — the Wave-A verify's B-Y1): THE MENU BAR'S ARM OF THE SNAP-BACK ────────────────
// The adaptive tick has exactly one snap-back choke point, the winit event filter, and macOS has a
// second input surface winit never sees: the native NSMenu bar. Its actions do not arrive as winit
// events — `action_cb` enqueues a tag into `mac_menu::CMD_QUEUE` and the TICK drains it — so with
// the governor idling at 8 Hz the first menu-bar command after ≥2 s of quiet was serviced up to
// TICK_IDLE_MS (125 ms) late, ⌘-chords included. That is precisely the first-input latency the
// filter's snap-back exists to prevent, on the platform this whole governor was wired for.
//
// The registration is a WEAK handle in a main-thread `thread_local`, mirroring `TickPosture::timer`
// for the same reason: nothing here may extend the lifetime of the posture (and through it the
// timer and its frame closure) past the setup scope. A failed upgrade is a silent no-op.
//
// HOUSE-RULE NOTE, stated rather than assumed: mac_menu's header rule is "no Slint call inside an
// AppKit callback", and it is about re-entering the property graph / invoking `.slint` callbacks
// from a frame AppKit owns. What this does is `slint::Timer::set_interval` — it reads and writes no
// property, invokes no callback, and touches no `MainWindow`; it re-anchors an already-running
// timer in the backend's timer list, on the main thread, from a frame that is NOT nested inside a
// timer callback (a menu action is delivered after AppKit's tracking loop has ended). The queue
// push stays the only thing that talks to Falcon's own state.
#[cfg(target_os = "macos")]
thread_local! {
    static MENU_SNAP: RefCell<Option<std::rc::Weak<TickPosture>>> = const { RefCell::new(None) };
}

/// Arm [`note_menu_activity`]. Called once, beside the posture's construction.
#[cfg(target_os = "macos")]
fn arm_menu_activity_snap(posture: &Rc<TickPosture>) {
    MENU_SNAP.with(|c| *c.borrow_mut() = Some(Rc::downgrade(posture)));
}

/// A native menu-bar action just enqueued a command: stamp the activity clock and, if the governor
/// was idling, restart the tick at FULL rate NOW — so the tick that drains this tag is ≤16 ms out
/// instead of ≤125 ms. Exactly the winit filter's ordering, from the other input surface.
#[cfg(target_os = "macos")]
pub(crate) fn note_menu_activity() {
    MENU_SNAP.with(|c| {
        if let Some(p) = c.borrow().as_ref().and_then(|w| w.upgrade()) {
            p.note_activity(Instant::now(), "menu action");
        }
    });
}

pub(crate) struct State {
    posture: Rc<TickPosture>,
    #[cfg(target_os = "macos")]
    pinching: Rc<Cell<bool>>,
    user_input_at: Rc<Cell<Option<Instant>>>,
    pub(crate) judge_input_at: Rc<Cell<Option<Instant>>>,
    local: OnceCell<Local>,
}

impl State {
    pub(crate) fn new() -> (Rc<slint::Timer>, Self) {
        // v0.8.142 (POSTURE T1): the tick timer + its posture cell are created HERE, well above
        // `tick.start(…)`, for ONE reason: the window-event filter (registered in `wire`, below) is the
        // adaptive tick's snap-back choke point, and a closure cannot capture a handle that does not
        // exist yet. (There is only ever one filter registration — a second would REPLACE this one —
        // so the snap-back has to ride inside it rather than beside it.) The timer is still started,
        // once, in `start` below (`tick.start(…)`, after the filter); nothing about its lifetime changed.
        let tick = Rc::new(slint::Timer::default());
        let posture = Rc::new(TickPosture {
            timer: Rc::downgrade(&tick),
            full: Cell::new(true),
            last_activity: Cell::new(Instant::now()),
            wake: RefCell::default(),
        });
        // v0.9.67 (F2): the macOS menu bar's snap-back arm — see `note_menu_activity`. Registered
        // HERE, with the winit filter below, because these are the app's two input surfaces and the
        // governor must hear from both.
        #[cfg(target_os = "macos")]
        arm_menu_activity_snap(&posture);
        // 2026-10-25 (graphics-memory sharing, round 1): when USER INPUT last reached the main window —
        // pointer, wheel, keys, touch, gestures — as opposed to `posture.last_activity`, which every
        // window event moves (focus changes, moves, resizes). Windows and macOS both deliver wheel
        // scrolling to a window that is not active, so a photographer can browse Falcon with the wheel
        // while Photoshop has focus; the background release must read that as Falcon in use.
        let user_input_at: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let judge_input_at = Rc::new(Cell::new(None));
        (tick, Self { posture, #[cfg(target_os = "macos")] pinching: Rc::default(), user_input_at, judge_input_at, local: OnceCell::new() })
    }

    fn local(&self) -> &Local {
        self.local.get().expect("frame clocks are seeded before the timer starts")
    }
}

pub(crate) fn wire(
    app: &MainWindow,
    state: &State,
    begin_reload: &Rc<dyn Fn(PathBuf)>,
    display_move_at: &Rc<Cell<Option<Instant>>>,
    window_activated: impl Fn() + 'static,
    #[cfg(target_os = "macos")] stage_cursor: &Rc<Cell<(f32, f32)>>,
) {
    #[cfg(target_os = "macos")]
    let pinching = state.pinching.clone();
    let posture = &state.posture;
    let user_input_at = &state.user_input_at;
    let judge_input_at = &state.judge_input_at;
    #[cfg(target_os = "macos")]
    mac_experiment::set_open_handler(begin_reload.clone());

    // file/folder drop → open it (the winit backend delivers DroppedFile on the main thread).
    // ASYNC open (begin_reload) so a large dropped folder scans off-thread (U1).
    // v0.9.12 (C2/M11): the SAME hook also drives the macOS trackpad pinch — winit 0.30 delivers it as
    // WindowEvent::PinchGesture. The pinch `delta` is a scale-factor STREAM (many small increments), not
    // wheel ticks, so we accumulate it and emit one step per PINCH_STEP of cumulative magnification, each
    // one wheel notch; the steps go to Ctrl with the wheel's own path in the view shown
    // (`inspection::pinch`): the photo's zoom (invoke_zoom_at, the same anchor/clamp/detail-request
    // machinery), or in the Library the tile size (`roll-size-wheel`). Gated macOS-only: PinchGesture only
    // fires on trackpad hardware, and gating avoids ANY Windows precision-touchpad side effect.
    // v0.8.65 (C3/H5): the SAME hook (one registration — a second on_winit_window_event would
    // replace this closure) also LATCHES the last NORMAL-state window rect + maximized flag for the
    // opt-in geometry memory: Moved/Resized update the WIN_GEOM snapshot in window_geometry.rs unless the window
    // is minimized / OS-fullscreen / immersive (Windows immersive covers the monitor as a NORMAL
    // undecorated window — only the app flag knows; this branch's Mac NATIVE fullscreen immersive is
    // caught by BOTH is_fullscreen() and the immersive property — the "gated off during
    // os-fullscreen" merge rule). While maximized only the flag updates — the rect keeps its
    // pre-maximize value (restore semantics). Latching is unconditional and RAM-only; persistence is
    // gated on the Settings toggle in build_settings and debounced by the periodic save's JSON dedup.
    {
        let begin_reload = begin_reload.clone();
        let awz_ev = app.as_weak();
        #[cfg(target_os = "macos")]
        let awz_pinch = app.as_weak();
        #[cfg(target_os = "macos")]
        let pinch_cursor = stage_cursor.clone();
        #[cfg(target_os = "macos")]
        let pinch_acc = std::cell::Cell::new(0.0f32);
        // v0.9.21 (item 1 diagnostic): the ime-starvation throttle state (first line immediate,
        // then ≤1 summary/10 s — pure core `ImeStarveThrottle` in window_geometry.rs, unit-tested).
        #[cfg(target_os = "macos")]
        let ime_starve = std::cell::RefCell::new(support::ImeStarveThrottle::new());
        let dmove_ev = display_move_at.clone(); // v0.8.107: the active-display move debounce
        let posture_ev = posture.clone(); // v0.8.142 (POSTURE T1): the snap-back
        let input_ev = user_input_at.clone(); // 2026-10-25: the background release's input clock
        let judge_clock = judge_input_at.clone();
        let held_buttons = Cell::new(0);
        // v0.9.62 (B1.3 / N1): the LAST PHYSICAL SIZE this window reported, taken from Resized's own
        // payload. The hook runs BEFORE Slint updates its window state, so `win.size()` inside a
        // Resized handler answers the PRE-resize size — the read that made "achieved" lines quote the
        // size the window had a moment ago. A Moved event carries no size, and the size genuinely has
        // not changed under it, so it reads this cache instead; `(0,0)` (nothing seen yet, i.e. a
        // Moved before the very first Resized) falls back to `win.size()`, which is correct there
        // precisely because no resize is in flight.
        let last_phys_size = std::cell::Cell::new((0u32, 0u32));
        #[cfg(windows)]
        let aw_backstop = app.as_weak();
        app.window().on_winit_window_event(move |win, ev| {
            use i_slint_backend_winit::winit::event::WindowEvent;
            #[cfg(windows)]
            window_chrome::backstop_event(&aw_backstop, ev);
            #[cfg(target_os = "macos")]
            mac_experiment::record_main_input(ev);
            // v0.8.142 (POSTURE T1) — THE SNAP-BACK, and it runs FIRST for a reason. This filter is
            // invoked by the winit event loop BEFORE Slint dispatches the event to the window, so
            // restarting the full-rate timer here means the tick that services this keypress is
            // already scheduled 16 ms out by the time the .slint handler runs. A polled snap-back
            // (the tick noticing on its next wake) would answer the first input after an idle
            // period up to one IDLE period late — the one thing the owner would feel immediately.
            //
            // The deny-list is one variant wide and it is load-bearing: see
            // `support::winit_event_is_activity`. On macOS a redraw is believed to accompany every
            // event-loop wake, so counting `RedrawRequested` as activity would pin the tick at full
            // rate forever on exactly the platform this round exists for.
            if support::winit_event_is_activity(matches!(ev, WindowEvent::RedrawRequested)) {
                posture_ev.note_activity(Instant::now(), "window event");
                crate::first_use::note_input(); // LAG4: work done ahead waits for the person (until it has ended)
            }
            // Fix round 2 (`CS-7`): bare pointer movement is not in the list (see the predicate).
            let counts_as_use = background_memory::window_input_counts_as_use(ev);
            if counts_as_use {
                input_ev.set(Some(Instant::now()));
            }
            let held = held_buttons.get();
            crate::hands_clock::window_input(ev, held);
            let (next, stamp) = glass_trial::judge_input_event(ev, held, counts_as_use);
            if next != held {
                held_buttons.set(next);
                crate::tile_rows::note_held(next != 0);
            }
            // Where the pointer rests, for a grid tile made new under it (`tile_rows::hover_new_tiles`) and for
            // the place a Mac pinch's probe is sent at in the Library (`inspection::pinch`).
            match ev {
                WindowEvent::CursorMoved { position, .. } => crate::tile_rows::note_pointer(Some((position.x, position.y))),
                WindowEvent::CursorLeft { .. } => crate::tile_rows::note_pointer(None),
                _ => {}
            }
            if stamp {
                let at = Instant::now();
                judge_clock.set(Some(at));
                late_frames::input(at); // the recorder for late pictures judges "within 300 ms of input" by the same stamp
            }
            // v0.9.62 (B1.3): ONE geometry handler, fed the half the event actually carries. `pos`
            // is `None` on a Resized (the origin is live and correct there — N1's finding was
            // "live origin + stale size"), `size` is `None` on a Moved.
            let on_geometry = |pos: Option<(i32, i32)>, size: Option<(u32, u32)>| {
                // v0.8.107: arm the DEBOUNCED active-display re-resolve. A drag across a monitor
                // edge fires dozens of Moved events and each resolve can end in a full
                // developed-cache drop, so the tick does the work ~300 ms after the last one —
                // on the UI thread, where the gamut chokepoint lives.
                display_colour::note_window_move(&dmove_ev);
                window_chrome::record_geometry(win, &awz_ev, &last_phys_size, pos, size);
            };
            match ev {
                WindowEvent::DroppedFile(path) => {
                    roll_stand::dropped(&awz_ev, path); // only while the Library is shown: remembered until it is resolved
                    begin_reload(path.clone())
                }
                WindowEvent::Moved(p) => on_geometry(Some((p.x, p.y)), None),
                WindowEvent::Resized(s) => on_geometry(None, Some((s.width, s.height))),
                WindowEvent::Focused(true) => window_activated(),
                WindowEvent::MouseInput { state: i_slint_backend_winit::winit::event::ElementState::Pressed, .. } => {
                    if let Some(a) = awz_ev.upgrade() {
                        pointer_pressed(&a);
                    }
                }
                _ => {}
            }
            // v0.9.21 (item 1, DIAGNOSTIC for the next tester log): a PRESSED KeyboardInput whose
            // physical key is a plain printable class (letters/digits) but which carries NO text is
            // the signature of IME text-starvation (the OS composed the key away). With the
            // set_ime_allowed(false) fix live this should never fire outside the two text fields —
            // its presence/absence in the tester log is the proof either way. Throttled: first
            // occurrence immediately, then at most one summary line per 10 s. Never spams.
            #[cfg(target_os = "macos")]
            if let WindowEvent::KeyboardInput { event, .. } = ev {
                use i_slint_backend_winit::winit::event::ElementState;
                use i_slint_backend_winit::winit::keyboard::PhysicalKey;
                if event.state == ElementState::Pressed && event.text.is_none() {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        let dbg = format!("{code:?}");
                        // v0.9.21 (item 1, addendum): a DELIBERATELY IME-on field (wtin/pin CJK
                        // composition) legitimately yields text:None here — that is NOT starvation.
                        // Skip the diagnostic when IME is allowed; when it fires, name the state in
                        // the line (belt-and-braces) so the tester log is unambiguous either way.
                        if support::printable_physical_key(&dbg) && !support::ime_allowed() {
                            if let Some(n) = ime_starve.borrow_mut().on_starved_key(support::now_ms()) {
                                if n == 1 {
                                    log_event(&format!(
                                        "ime-starved key: physical {dbg} produced no text (ime_allowed=false)"
                                    ));
                                } else {
                                    log_event(&format!(
                                        "ime-starved keys: {n} in the last 10s (physical {dbg}, ime_allowed=false)"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            // v0.9.21 (items 2+3): Slint/wgpu may reconfigure the CAMetalLayer on resize and
            // fullscreen transitions (both surface here as Resized), which can drop the colorspace
            // tag; AppKit also resets the traffic-light button frames. Re-assert both — cheap and
            // coalesced (the colorspace apply is a pointer compare when the tag stuck; every line
            // here is change-only), so a live-resize storm costs microseconds.
            // v0.9.68 fix tail (T4): "and stays silent" is no longer true and was not true as
            // shipped — v0.9.68 added the achieved-geometry line, whose memo v0.9.68 keyed on the
            // whole string at 0.1 pt (a line per frame of a drag). The memo is now keyed on the
            // deviations plus a 100-pt window-height bucket, so a whole drag costs a handful of
            // lines: not silence, but bounded, and each line is a geometry the log had not seen.
            #[cfg(target_os = "macos")]
            if let WindowEvent::Resized(_) = ev {
                if let Some(a) = awz_ev.upgrade() {
                    if let Some(view) = mac_ns_view_of(a.window()) {
                        support::apply_metal_layer_colorspace(view, a.get_output_gamut());
                        window_chrome::resize_native_chrome(&a, view);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if matches!(ev, WindowEvent::Focused(false)) { pinching.set(false); }
            #[cfg(target_os = "macos")]
            if let WindowEvent::PinchGesture { delta, phase, .. } = ev {
                use i_slint_backend_winit::winit::event::TouchPhase;
                pinching.set(matches!(phase, TouchPhase::Started | TouchPhase::Moved));
                // Tuning-pending on real hardware (the M4Pro tester validates the feel): PINCH_STEP is the
                // cumulative magnification that equals one wheel-notch (1.1× of the photo's zoom; one column
                // of the Library's tiles). Larger = less sensitive. A fast pinch can cross several notches in
                // one event; PINCH_CAP bounds the loop (both doors clamp at their ends anyway, so extra steps
                // would just be no-ops).
                const PINCH_STEP: f32 = 0.04;
                const PINCH_CAP: i32 = 32;
                let (steps, leftover) = pinch_zoom_steps(pinch_acc.get(), *delta as f32, PINCH_STEP, PINCH_CAP);
                pinch_acc.set(leftover);
                if steps != 0 {
                    if let Some(a) = awz_pinch.upgrade() {
                        // The steps go to the photo's zoom at the stage's pointer in the photo view, or to the
                        // Library's tile size where a still wheel event sent at the pointer reaches the roll
                        // (`inspection::pinch`); the photo view's log line is the one it always wrote.
                        let went = inspection::pinch(&a, steps, pinch_cursor.get());
                        log_event(&inspection::pinch_log(steps, went));
                    }
                }
            }
            i_slint_backend_winit::EventResult::Propagate
        });
    }
}

/// Where a queued native menu-bar command goes (`route_native_context_command`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum NativeRoute {
    /// Queued for a context menu that is no longer the open one (or no longer current): nothing acts, an open menu
    /// closes.
    Discarded,
    /// The open context menu took it (`menu-action`): its target, its dimmed-row rules.
    Taken,
    /// Not about a context menu: the command's ordinary arm.
    Ordinary,
}

/// A QUEUED NATIVE MENU-BAR COMMAND AGAINST THE OPEN CONTEXT MENU (Codex review 61, C7). A context-sensitive command
/// (`menubar_model::context_action`: Copy, Undo, the stars, Flag, Reject, Unmark, the two turns) carries the serial of
/// the context menu that was open when it was queued (`queued`, `None`: none was). It is DISCARDED when that is not
/// the menu open now (`serial`: the window's context serial, which every open of a context menu steps, the menu on a
/// Library tile included) or when that menu is no longer current (`context-stale`, the one check); otherwise the open
/// menu TAKES it through `menu-action`, as the key with the same meaning: the menu's target (never the photo parked
/// behind the Library, never the photo on stage under a thumbnail's menu), and a dimmed row's command does nothing.
/// With no menu open and none queued for, the command takes its ORDINARY arm. Shared code: the macOS pump below calls
/// it, and the rig runs it on Windows.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn route_native_context_command(app: &MainWindow, tag: i32, queued: Option<u64>, serial: u64) -> NativeRoute {
    let Some(action) = menubar_model::context_action(tag) else { return NativeRoute::Ordinary };
    let live = (app.get_ctx_open() || app.get_sel_ctx_open()).then_some(serial);
    if queued != live || (live.is_some() && app.invoke_context_stale()) {
        app.set_menu_key_used(true);
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
        return NativeRoute::Discarded;
    }
    if app.invoke_menu_action(action.into(), true) { NativeRoute::Taken } else { NativeRoute::Ordinary }
}

struct Local {
    aw: slint::Weak<MainWindow>,
    #[cfg(target_os = "macos")]
    menu_fp_t: Cell<Option<u64>>,
    #[cfg(target_os = "macos")]
    menu_built_t: Cell<Instant>,
    date_card_counts_t: Cell<(usize, usize)>,
    worst_tick_ms: Cell<u32>,
    worst_tick_step: Cell<&'static str>,
    last_perf_log: RefCell<Instant>,
    tick_prof: bool,
    tick_prof_ms: u32,
    autoscrub_secs: u64,
    autoscrub_rev: bool,
    debug_jump: i64,
    debug_step: (u32, u64),
    tick_rate_secs: u64,
    tick_rate_n: Cell<u32>,
    tick_rate_at: Cell<Instant>,
    boot_at: Instant,
    autoscrub_done: Cell<bool>,
    autoscrub_dir: Cell<i32>,
    debug_jump_done: Cell<bool>,
    debug_step_n: Cell<u32>,
    panic_streak: Cell<u32>,
    tick_active: Cell<&'static str>,
}

pub(crate) struct Inputs<'a> {
    #[cfg(target_os = "macos")]
    pub(crate) begin_reload: &'a Rc<dyn Fn(PathBuf)>,
    pub(crate) working_said: &'a Rc<RefCell<Option<(u64, String)>>>,
    pub(crate) cur_atomic: &'a Arc<AtomicUsize>,
    pub(crate) nvjpeg_ready: &'a Arc<AtomicBool>,
    pub(crate) fast_decodes: &'a Arc<AtomicUsize>,
    pub(crate) frost_misses: &'a Arc<AtomicUsize>,
    pub(crate) present_frames: &'a Rc<Cell<u32>>,
    #[cfg(target_os = "macos")]
    pub(crate) mac_pool_gov: &'a Option<Rc<MacPoolGov>>,
    pub(crate) nworkers: usize,
    pub(crate) costly_cap: usize,
    pub(crate) posture_on: bool,
    pub(crate) t0: VramTier,
    pub(crate) bench_rx: Receiver<Option<BenchResult>>,
    pub(crate) posture_done_rx: Receiver<()>,
    pub(crate) thumb_res_rx: Receiver<tick::ThumbDrop>,
    pub(crate) gpu_memory: gpu_memory::GpuMemory,
    pub(crate) upload_done_rx: Receiver<UploadDone>,
    pub(crate) rx: Receiver<Decoded>,
    pub(crate) det_rx: Receiver<Detail>,
    pub(crate) roi_res_rx: Receiver<RoiRes>,
    pub(crate) roi_yuv_res_rx: Receiver<RoiYuvRes>,
    pub(crate) dims_res_rx: Receiver<tick::DimsAnswer>,
    pub(crate) gif: window_render::GifLane,
}

pub(crate) fn start(
    app: &MainWindow,
    tick: &slint::Timer,
    shared: Shared,
    inputs: Inputs<'_>,
) -> (Rc<RefCell<roll_view::RollView>>, Shared) {
    let Inputs {
        #[cfg(target_os = "macos")]
        begin_reload,
        working_said,
        cur_atomic,
        nvjpeg_ready,
        fast_decodes,
        frost_misses,
        present_frames,
        #[cfg(target_os = "macos")]
        mac_pool_gov,
        nworkers,
        costly_cap,
        posture_on,
        t0,
        bench_rx,
        posture_done_rx,
        thumb_res_rx,
        gpu_memory,
        upload_done_rx,
        rx,
        det_rx,
        roi_res_rx,
        roi_yuv_res_rx,
        dims_res_rx,
        gif,
    } = inputs;
    let posture = &shared.frame_control.posture;
    // Held past the body's move of `shared`: the posture is given the body below (its wake).
    let posture_wake = posture.clone();
    let user_input_at = shared.frame_control.user_input_at.clone();
    let actual_vram = shared.render.cells.actual_vram;
    let display_boot_tries = &shared.display_colour.display_boot_tries;
    let display_move_at = &shared.display_colour.display_move_at;
    let topology_listener_on = &shared.display_colour.topology_listener_on;
    let topology_tries = &shared.display_colour.topology_tries;
    let shots = &shared.photos.shots;
    #[cfg(target_os = "macos")]
    let viewed_lru = &shared.folder_opening.memory.viewed_lru;
    #[cfg(target_os = "macos")]
    let keymap = &shared.keyboard.keymap;
    let fast = &shared.thumbnails.fast;
    let current = &shared.photos.current;
    let held_dir = &shared.navigation.held_dir;
    let scrubbing = &shared.navigation.scrubbing;
    let prime_jump = shared.navigation.prime_jump();
    let last_motion = &shared.navigation.last_motion;
    let wheel_accum = &shared.navigation.wheel_accum;
    let dims_req_tx = &shared.photo_details.workers.dims_req_tx;
    let export_progress = &shared.transfers.progress;
    let applying_rotations = &shared.rotation.applying_rotations;
    let file_queue = &shared.transfers.queue;
    let landing_name = &shared.folder_opening.rereads.landing_name;
    let reread = &shared.folder_opening.rereads.reread;
    let notices = &shared.notices;
    let compare = &shared.comparison.compare;
    let cmp_a_idx = &shared.comparison.cmp_a_idx;
    let cmp_b_idx = &shared.comparison.cmp_b_idx;
    let cmp_wheel_accum = &shared.comparison.cmp_wheel_accum;
    let cmp_pin_pulse = &shared.comparison.cmp_pin_pulse;
    let cmp_bothpin_hint = &shared.comparison.cmp_bothpin_hint;
    let film_pos = &shared.filmstrip.film_pos;
    let film_dragging = &shared.filmstrip.film_dragging;
    let last_film_key = &shared.filmstrip.last_film_key;
    let film = &shared.thumbnails.film;
    let folders = &shared.photos.folders;
    let sel_busy = &shared.transfers.busy;
    #[cfg(target_os = "macos")]
    let mac_os_fullscreen = &shared.window_chrome.mac_os_fullscreen;
    let roll = &shared.library.roll;

    // v0.8.107: the per-display colour state the tick's active-display resolve needs.
    let dtries_t = display_boot_tries.clone();
    let dmove_t = display_move_at.clone();
    let dsub_t = topology_listener_on.clone();
    let dsubtries_t = topology_tries.clone();
    // v0.8.142 (POSTURE T1): `State::new` creates `tick` before the native event filter
    // that snaps it back. This is the tick's own handle on the
    // posture cell, used once per tick at the tail to publish the ACTIVE verdict.
    let posture_t = posture.clone();
    let aw = app.as_weak();
    let shots_t = shots.clone();
    // macOS menu snapshots also read the resume LRU (Open Recent) and live keymap.
    #[cfg(target_os = "macos")]
    let menu_lru_t = viewed_lru.clone();
    #[cfg(target_os = "macos")]
    let menu_km_t = keymap.clone();
    // v0.9.60 (W2-1): the menu snapshot's CHEAP-GATE latches. `menu_fp_t` is the last
    // `menubar_model::tick_fingerprint` the tick built a snapshot for (None = nothing built yet, so
    // the first tick always builds); `menu_built_t` is when that build happened, for the ≤4 Hz
    // belt-and-braces floor. Both macOS-only — the whole snapshot block is.
    #[cfg(target_os = "macos")]
    let menu_fp_t: Cell<Option<u64>> = Cell::new(None);
    #[cfg(target_os = "macos")]
    let menu_built_t = Cell::new(Instant::now());
    // v0.8.26 (§64): ONE fast-tier handle into the tick (was 4: cache_t, pump_t, fast_failed_t,
    // uploading_fast_t). Steps read `&fast_t.cache` / `.pump` / `.failed` / `.uploading`, or take
    // `&fast_t` (step_prefetch_fast, step_upload_fast).
    let fast_t = fast.clone();
    let l2_t = shared.render.cells.l2.clone(); // v0.7.7 RAM L2: the tick owns deposit (drain), hit (prefetch), purge (adapt)
    // v0.9.23 (one-pool): the macOS elastic-pool governor rides into the tick (None = classic).
    #[cfg(target_os = "macos")]
    let mac_pool_gov_t = mac_pool_gov.clone();
    // v0.8.30 (§64): ONE detail-tier handle into the tick (was 4: detail_t=detail_cache, order_t,
    // det_failed_t, det_uploading_t). Steps read `&detail_t.cache` / `.order` / `.failed` / `.uploading`,
    // or take `&detail_t` (step_prefetch_detail, step_upload_detail).
    let detail_t = shared.render.cells.detail.clone();
    let cur_t = current.clone();
    let shown_t = shared.render.cells.shown.clone();
    let dims_t = shared.render.cells.shown_dims.clone();
    let hd_t = held_dir.clone();
    let scr_t = scrubbing.clone();
    // v0.8.112: the jump-priming handle, for the FALCON_DEBUG_JUMP measurement hook below — the
    // SAME `prime_jump` a filmstrip click drives, so the hook exercises the real discontinuous-jump
    // path (nav_dir + cur_atomic + the front-pushed proxy) rather than a lookalike.
    let pj_dbg = prime_jump.clone();
    let lm_t = last_motion.clone();
    // v0.8.176 (W2): the supplementary input clock (stage drag / stage zoom / panel scroll).
    let wacc_t = wheel_accum.clone();
    // v1.0.0-rc (queue item 30, §1.D): when the wheel's own refusal last spoke. The tick is its
    // only reader and its only writer, so it is minted here rather than shared — the cull gate's
    // limiter cell has the same shape and the same single owner.
    let det_busy_t = shared.render.cells.det_busy.clone();
    let det_cpu_t = shared.render.cells.det_cpu.clone(); // v0.8.99 (H4): the detail tier's CPU-bound-decode flag → the window collapse
    let dims_req_tx_t = dims_req_tx.clone();
    #[cfg(target_os = "macos")]
    let select_t = shared.review_selection.select_set.clone(); // the native menu reads the selection
    #[cfg(target_os = "macos")]
    let context_serial_t = shared.clipboard.context_serial.clone();
    let export_progress_t = export_progress.clone();
    let applying_rotations_t = applying_rotations.clone(); // fix round 1: …and the sort picks' Apply-only switch
    let file_queue_t = file_queue.clone(); // Delete round, Stage B: its results fold at the tick's top
    let landing_name_t = landing_name.clone(); // R2
    let reread_t = reread.clone(); // R13
    let working_said_t = working_said.clone(); // R17
    let chip_left_t = notices.chip_left.clone(); // v0.8.33 (M8): the cull-chip reveal countdown, into the tick
    let info_left_t = notices.info_left.clone(); // v0.8.92 (L25): the fully-off info-stub reveal countdown, into the tick
    let raw_left_t = notices.raw_left.clone(); // v0.8.33 (M8): the RAW-peek reveal countdown, into the tick
    let date_card_counts_t = Cell::new((usize::MAX, usize::MAX));
    let compare_t = compare.clone();
    let cmp_a_idx_t = cmp_a_idx.clone();
    let cmp_b_idx_t = cmp_b_idx.clone();
    let cmp_wacc_t = cmp_wheel_accum.clone(); // v0.8.126 (R6b): the compare wheel's banked notches
    let cmp_pin_pulse_t = cmp_pin_pulse.clone(); // v0.8.126 (N25): the anchored refusal signal
    let cmp_bothpin_hint_t = cmp_bothpin_hint.clone(); // v0.8.126 (N26): the caption's linger
    let film_pos_t = film_pos.clone();
    let film_dragging_t = film_dragging.clone();
    let rc_t = shared.render.cells.photo_count.clone();
    let pfr_t = present_frames.clone(); // v0.8.150 (J2): the real present-frame counter → `frames=`
    let fps_t = shared.browse_limits.cur_fps.clone();
    let dms_t = shared.render.cells.last_detail_ms.clone();
    let dgpu_t = shared.render.cells.last_detail_gpu.clone();
    let fk_t = last_film_key.clone();
    let fast_decodes_t = fast_decodes.clone();
    let frost_misses_t = frost_misses.clone(); // A3: perf-line fmiss counter
    // v0.8.32 (§64): `frost_map_t` (drain_thumbs evicts it in lockstep) folded into `film_t` below.
    let frost_thumb_t = shared.render.cells.frost_thumb.clone();   // v0.8.0 frost-feed: gate the feeder in the tick
    let picker_busy_t = shared.folder_opening.picker().picker_busy.clone();
    #[cfg(target_os = "macos")]
    let begin_reload_t = begin_reload.clone();
    // v0.8.32 (§64): ONE film-tier handle into the tick (was 4: thumb_cache_t, thumb_pending_t, frost_map_t,
    // thumb_failed_t). Steps read `&film_t.thumbs` / `.pending` / `.frost` / `.failed`, or take `&film_t`
    // (drain_thumbs, step_frost_feed, filmstrip::step_filmstrip, review_selection::step_selection). thumb_gen_t (the monotonic arrival
    // counter) + the thumb request CHANNEL stay separate — out of Film.
    let film_t = film.clone();
    // v0.9.60 (W2-3): under the macOS elastic pool the tick sends through the notify RELAY (same
    // channel type, one extra hop, and every send now wakes a parked worker). Window setup selects
    // the relay in Shared's thumbnail service. Windows, Linux and the Mac classic hatch keep the
    // pool's own sender.
    let nv_ready = nvjpeg_ready.clone();
    let cur_atomic_t = cur_atomic.clone();
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): the awaited-frame mirror — written once per tick
    // below (the ONE writer), read by the detail tier's four holds and by both L2 evictions.
    let det_awaited_t = shared.render.cells.det_awaited.clone();
    // v0.8.26 (§64): pump + fast_failed now reached via `fast_t.pump` / `fast_t.failed`.
    let scrub_dim_atomic_t = shared.render.cells.scrub_dim_atomic.clone();
    // adaptive hi-res (ROI) tick state. v0.8.31 (§64): ONE ROI-tier handle into the tick (was 4:
    // roi_src_t=roi_src, roi_region_t, roi_tiles_t, roi_failed_t). Steps read `&roi_t.src` / `.region` /
    // `.tiles` / `.failed`, or take `&roi_t` (step_roi_single, step_roi_compare). The zoom/pan gesture +
    // handshake handles (roi_settle, last_view, roi_busy, roi_req_tx) stay separate — out of RoiZoom.
    let roi_t = shared.render.cells.roi.clone();
    let roi_busy_t = shared.render.cells.roi_busy.clone();
    // VRAM-tiered adaptive-hi-res state (read by 6c/6d for the tiling gate + tile sizing; rewritten
    // by the OOM recovery so a card under real pressure drops back to the safe screen-size base).
    let detail_cap_t = shared.render.cells.detail_cap.clone();
    let fast_budget_t = shared.render.cells.fast_budget.clone();
    let detail_budget_t = shared.render.cells.detail_budget.clone();
    let prefetch_ahead_t = shared.render.cells.prefetch_ahead.clone();
    let prefetch_behind_t = shared.render.cells.prefetch_behind.clone();
    let raw_t = shared.render.cells.raw_mode.clone();
    let gen_t = shared.folder_opening.generation().clone();
    let folders_t = folders.clone(); // the per-folder table: `folders_t.row()` is the open folder's row, asked for where it is read
    // Stage 5, part C (LQ13 B): the Library's one failed-saves entry.
    let library_local = library_bridge::Local::new();
    let sel_busy_qt = sel_busy.clone(); // N24 (file-op posture)
    let fast_super_t = shared.render.cells.fast_super.clone();
    let chrome_settle_t = shared.window_chrome.chrome_settle.clone(); // common frame posture reader
    // v0.9.10 (Mac fix 1): the tick reconciles our immersive state against the OS's native-fullscreen
    // state (clears the async-transition latch once settled; detects an EXTERNAL exit — a Space swipe
    // or the green button, live since the v0.9.11 traffic-lights round). macOS only — cfg'd out on
    // Windows. v0.9.11: also resets the fullscreen-ownership flag on an external exit.
    #[cfg(target_os = "macos")]
    let mac_fs_t = mac_os_fullscreen.clone(); // v0.9.63 (B-R5-2): the cache the F arm + the menu read
    // v0.7.7 stage 2: ~1/s throttle for the L2 RAM-pressure sample (GlobalMemoryStatusEx is cheap,
    // but the controller is DESIGNED around a ~1 Hz cadence — its calm-streak counts are seconds).
    let l2_pressure_at = RefCell::new(Instant::now());
    // 2026-10-25 (graphics-memory sharing, round 1): the background release (`background_memory`).
    // Since round 2a its policy follows the mode in effect and the user's wait, every tick (see the
    // release's evaluation in the tick); FALCON_BACKGROUND_TIER=performance|balanced forces a target
    // for verification, read once.
    let background_t = RefCell::new(background_memory::Background::new());
    let bg_forced = background_memory::Policy::forced_from_env(
        std::env::var("FALCON_BACKGROUND_TIER").ok().as_deref(),
    );
    let bg_enabled =
        background_memory::Policy::release_enabled(std::env::var("FALCON_BACKGROUND_RELEASE").ok().as_deref());
    // The `memory:` line's clock (A1 of the laptop log): when the tick was built, and when the line was last written.
    let bg_mem_started = Instant::now();
    log_event(&if bg_enabled {
        format!(
            "background: graphics memory is released after the wait in another application ({} s now, \
             the Settings value; at once when minimised), over {} s; target {}",
            app.get_bg_wait_s(),
            background_memory::RAMP.as_secs(),
            match bg_forced {
                Some(t) => format!(
                    "forced to {} (FALCON_BACKGROUND_TIER)",
                    background_memory::Policy::for_mode(support::MODE_BALANCED, &support::CustomLimits::BALANCED_COPY, Some(t), 0)
                        .name()
                ),
                None if cfg!(target_os = "macos") => "follows the mode in effect (Turbo: a quarter of Apple's \
                    recommended graphics budget while macOS reports normal memory pressure and nothing is \
                    swapped; Balanced and Eco: the requested photos; Custom: its own choice and release time)"
                    .to_string(),
                None => "follows the mode in effect (Turbo: a quarter of the card; Balanced and Eco: the \
                         requested photos; Custom: its own choice and release time)"
                    .to_string(),
            }
        )
    } else {
        "background: release OFF (FALCON_BACKGROUND_RELEASE=0, a comparison switch)".to_string()
    });
    let worst_tick_ms = Cell::new(0u32);
    // v0.8.128 (SEL-LAG P3): …and WHICH STEP made that worst tick worst. Tracked unconditionally
    // (not behind FALCON_TICK_PROF) precisely because the reports that matter come from the field,
    // where nobody has set an env var: a `worst_tick=102ms` line that does not name its culprit
    // starts a round of guessing, and this exact ambiguity is what the 07-29 SEL-LAG diagnosis had
    // to be measured out of. The cost is one `Instant::now()` per step (~35/tick, ~25 ns each on
    // Windows' QPC) and an integer compare — no allocation, no Vec push; the per-step Vec that the
    // profiler's breakdown line needs is still gated on the env var.
    let worst_tick_step: Cell<&'static str> = Cell::new("");
    // v0.8.150 (J1): the `blurprof:` split line's ≤1 Hz rate limiter (window_glass::step_blur_backdrop).
    // ALWAYS ON like `worst_step=` above and for the same reason — but throttled, because the state
    // that produces a 100 ms backdrop produces it on every shot change, and an unthrottled line
    // during a 320-shot browse would be its own load.
    let blur_split_at = Cell::new(Instant::now());
    let last_perf_log = RefCell::new(Instant::now());
    // v0.8.24 (D3): ~30 s throttle stamp for the cloud-placeholder retry sweep (step_cloud_retry).
    let last_cloud_sweep = RefCell::new(Instant::now());
    // ── dev-only tick diagnostics (env-gated; both cost nothing when unset) ──
    // FALCON_TICK_PROF=1 → log a per-step ms breakdown for any tick slower than the threshold, so a
    // worst_tick spike in falcon.log names the step that caused it instead of the whole tick.
    // FALCON_TICK_PROF_MS=<n> → that threshold, in ms (default 25). v0.8.128 (SEL-LAG P3): a
    // separate variable from the switch above, so every runbook that says `FALCON_TICK_PROF=1`
    // keeps reporting at exactly 25 ms — see `support::tick_prof_threshold_ms`.
    // FALCON_AUTOSCRUB=<secs> → ~6 s after boot, drive the REAL held-key scrub state machine
    // forward for <secs> (at the user's scrub-fps setting) — reproduces a large-folder scrub
    // headlessly so the profiler can measure it without hand-held input.
    let tick_prof = std::env::var_os("FALCON_TICK_PROF").is_some();
    let tick_prof_ms =
        support::tick_prof_threshold_ms(std::env::var("FALCON_TICK_PROF_MS").ok().as_deref());
    if tick_prof {
        log_event(&format!(
            "tickprof: enabled — reporting the per-step breakdown for any tick slower than {tick_prof_ms} ms (FALCON_TICK_PROF_MS)"
        ));
    }
    let autoscrub_secs: u64 =
        std::env::var("FALCON_AUTOSCRUB").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    // A3 harness (v0.3.67): FALCON_AUTOSCRUB_REV=1 flips the autoscrub direction every REV_PERIOD s
    // so the run exercises momentum reversals — the split must re-skew AND not thrash on the turn.
    let autoscrub_rev: bool =
        std::env::var("FALCON_AUTOSCRUB_REV").ok().is_some_and(|v| v == "1");
    // v0.8.112: FALCON_DEBUG_JUMP=<delta> → ONE discontinuous jump of <delta> shots, two seconds
    // after the autoscrub releases (or ~8 s after boot with no autoscrub), through the REAL
    // `prime_jump` path a filmstrip click uses. The pool posture's worst measured case is a jump
    // into a cold region — the owner's log has the fast pool at inflight=16 and the full-res he
    // jumped to taking 7.4 s — and until now there was no way to reproduce it headlessly: the
    // autoscrub walks ±1 and never teleports. Ships in release, costs nothing unset, like every
    // hook in this family.
    let debug_jump: i64 =
        std::env::var("FALCON_DEBUG_JUMP").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    // v0.8.114: FALCON_DEBUG_STEP=<n>[:<ms>] → `n` DISCRETE single-shot advances, spaced `ms`
    // apart (default 500, i.e. ~2 shots/s), each leaving exactly the state an arrow TAP leaves —
    // one step, `scrubbing` FALSE, the settle clock restamped by `step_bookkeeping`.
    //
    // It is deliberately NOT the autoscrub. A held key sets `scrubbing`, and the detail tier issues
    // NOTHING while that is true — so the autoscrub cannot reproduce the browse the pool posture is
    // actually measured on: the owner's step-through, where every landing's full-res decode runs to
    // completion and the next step arrives while it does. That browse is where v0.8.112's
    // alternation lived (810–910 ms steps against 2500–3200 ms ones), and until this hook there was
    // no headless way to produce it. Same family as FALCON_DEBUG_JUMP: env-gated, parse failure →
    // 0 → inert, costs nothing unset, ships in release.
    //
    // v0.8.126 (audit N38) — WHAT THIS HOOK CANNOT MEASURE. `land_debug_step` writes the current index
    // directly inside the tick. It therefore never enters `step_scrub_advance` and never consults
    // `scrub_wait_ready`, so it is INSENSITIVE to "Scrub waits for loaded photos" in either
    // position — a v0.8.125 note offering an unchanged 30/30 DEBUG_STEP probe as evidence that C7
    // did not regress tap browsing was proving nothing. Gate-sensitive pacing must be measured with
    // FALCON_AUTOSCRUB (the held-key path). It also lands AFTER `step_compare_retarget`'s
    // top-of-tick call, which is why it tags `nav_kind` for the step-4c re-invocation to read.
    let debug_step: (u32, u64) = std::env::var("FALCON_DEBUG_STEP")
        .ok()
        .map(|v| {
            let (n, ms) = v.split_once(':').unwrap_or((v.as_str(), "500"));
            (n.parse().unwrap_or(0), ms.parse().unwrap_or(500))
        })
        .unwrap_or((0, 500));
    // v0.8.142 (POSTURE T1) — THE WAKE-RATE INSTRUMENT. `FALCON_TICK_RATE=<secs>` logs the MEASURED
    // tick rate every `secs` seconds, with the posture that produced it. It exists because the
    // round's central claim ("the wake rate collapses at idle") is otherwise unmeasurable from
    // inside the app: the `perf:` line is deliberately silent when nothing is happening, which is
    // exactly the state under test. Env-gated like every other FALCON_DEBUG_* hook — ships in
    // release, costs one `u64` comparison when unset (the Cell increment sits INSIDE the guard),
    // and its own log line is the only thing that could ever wake anything, which is why it is
    // not on by default.
    let tick_rate_secs: u64 =
        std::env::var("FALCON_TICK_RATE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let tick_rate_n = Cell::new(0u32);
    let tick_rate_at = Cell::new(Instant::now());
    let boot_at = Instant::now();
    let autoscrub_done = Cell::new(false);
    let autoscrub_dir = Cell::new(0i32);
    let debug_jump_done = Cell::new(false);
    let debug_step_n = Cell::new(0u32);
    // N9: consecutive tick-panic counter. One caught panic degrades one frame (fine); ~0.5 s of
    // them means a DETERMINISTIC failure that silently kills everything downstream of the panicking
    // step — including the autosave. Past the threshold we surface a banner + rescue-flush the
    // selection OUTSIDE the panicking pipeline; a clean tick clears it.
    let panic_streak = Cell::new(0u32);
    // v0.8.142 (POSTURE T1): the ACTIVE verdict, published by the last statement of the tick
    // pipeline and read by the posture decision just below the catch_unwind. It is a Cell rather
    // than a `let` because the enumeration is computed INSIDE the unwind-guarded body (it reads the
    // same handles the steps do) while the decision must be taken OUTSIDE it — a tick that panicked
    // produced no verdict, and must not be allowed to idle on a stale one.
    //
    // The value is the NAME of the first live duty, or "" for "nothing is live"; see the
    // enumeration for why a name and not a bool. Seeded with one so the very first decision (before
    // any tick has completed) is FULL.
    let tick_active: Cell<&'static str> = Cell::new("boot");
    // v0.3.56 held-wheel suppression state: (last current, when it changed, was that change rapid).
    // A "rapid" landing (gap < SETTLE_MS, i.e. mid-hold) defers the current shot's full-res to the
    // settle — wheel holds stopped firing one 45 MP decode per shot passed (see step_prefetch_detail).
    let det_last_nav: Cell<(usize, Instant, bool)> = Cell::new((usize::MAX, Instant::now(), false));
    // v0.3.56 filmstrip dt-chase: the previous tick's Instant, so the glide alpha compensates for
    // slow ticks instead of slowing down with them (see filmstrip::step_filmstrip).
    filmstrip::seed_frame_clock(&shared, Instant::now());
    // The Empty-./Rejected probe's transition trackers (panel open, an operation finishing, a folder move, and the
    // Empty → Bin confirm's own open edge, which re-probes the count its title was composed from) are
    // `delete_recover`'s frame state.
    // v0.3.56: the EFFECTIVE (capacity-clamped) fast window, published by step_prefetch_fast for
    // the perf line — the boot-sized prefetch_ahead/behind Cells overstate it at big frame sizes.
    let eff_win: Cell<(usize, usize)> = Cell::new((t0.ahead, t0.behind));
    // v0.8.111: the DECODE runway step_prefetch_fast is actually enqueueing over — equal to
    // `eff_win` until a COSTLY format (software-decoded HEIC) enters the window, then the short
    // costly runway. Published for the perf line's `cwin=` field, so the log states the posture.
    let pf_win: Cell<(usize, usize)> = Cell::new((t0.ahead, t0.behind));
    // v0.8.114 (V4): …and the CACHE METER's denominator, counted PER SHOT by the same step (cheap
    // frames over the whole retention window, costly ones only inside the runway). Deliberately not
    // `pf_win`: that one is folder-grain by design (`any(is_costly)`) because it describes the
    // POSTURE for the log, and as a user-facing denominator it made one HEIC collapse a JPEG
    // folder's bar to 8+3. See `support::meter_attempted`.
    let meter_win: Cell<(usize, usize)> = Cell::new((t0.ahead, t0.behind));
    let vel_t: Cell<Instant> = Cell::new(Instant::now());
    // P1 (v0.7.5): the shot generation the sustained-rate EWMA (detail_fps) belongs to — reset it on a
    // folder swap EXACTLY like the momentum split's vel_gen. detail_fps only ever ratchets via the
    let limits_local = browse_limits::Local::new(bench_rx, posture_done_rx);
    // v0.8.178 (W4): …and the finished UPLOADS the drain bound is holding back, in arrival order.
    // Same discipline, one tier down: held with their in-flight marks intact, never dropped, and
    // taken first by the very next drain. See `step_upload_drain`'s own params.
    // v0.8.178 (W4 tail): folder opening and rendering use the same parked-upload cell because the
    // folder swap has to drop it before the next drain.
    // v0.8.193 (C1, owner order): the WINDOWS COLOUR-SETTINGS WATCHER. Started here, before the
    // tick, because the tick owns the receiving end: the thread snapshots Windows' colour setup for
    // the active display every 2 s (or at once on a topology kick) and posts only DIFFERENCES, so
    // the tick's whole cost is one `try_recv` that is empty on essentially every frame. The probe
    // itself — `QueryDisplayConfig` + two `DisplayConfigGetDeviceInfo` + one mscms read — never
    // touches the UI thread.
    let colour_watch_rx = support::start_display_colour_watch();
    let limits_power = browse_limits::PowerWatch::start();
    // v0.8.193 (C3): the boot warning fires at most once per launch. The watcher's own `First`
    // verdict is already once-per-process, so this is a belt against a future second producer
    // rather than the mechanism — stated here so nobody removes it thinking it is the mechanism.
    // v0.8.142 (POSTURE T1): started at FULL rate — the identical 16 ms this line has always
    // carried, now named. The rate is only ever changed afterwards, through `TickPosture`, and only
    // on a transition, so a FULL-posture session is byte-identical to every build before this one.
    // The Library's roll (PLAN-B3 step 6): while it is not mounted and no roll is kept, one property read a tick; with
    // a parked roll, that read and the comparison of two folders.
    let roll_shutdown = roll.clone();
    let roll_sizes_tick = roll.borrow().sizes.clone();
    shared.glass.seed_frame(blur_split_at);
    let settings_shutdown = shared.clone();
    shared.render.seed_frame(window_render::FrameSeeds {
        gpu_memory,
        l2_pressure_at,
        background_t,
        bg_forced,
        bg_enabled,
        bg_mem_started,
        last_cloud_sweep,
        det_last_nav,
        eff_win,
        pf_win,
        meter_win,
        vel_t,
    });
    let pumps = window_render::Pumps { upload_done_rx, rx, det_rx, roi_res_rx, roi_yuv_res_rx, dims_res_rx, gif };
    let local = Local {
        aw,
        #[cfg(target_os = "macos")]
        menu_fp_t,
        #[cfg(target_os = "macos")]
        menu_built_t,
        date_card_counts_t,
        worst_tick_ms,
        worst_tick_step,
        last_perf_log,
        tick_prof,
        tick_prof_ms,
        autoscrub_secs,
        autoscrub_rev,
        debug_jump,
        debug_step,
        tick_rate_secs,
        tick_rate_n,
        tick_rate_at,
        boot_at,
        autoscrub_done,
        autoscrub_dir,
        debug_jump_done,
        debug_step_n,
        panic_streak,
        tick_active,
    };
    assert!(shared.frame_control.local.set(local).is_ok());
    let bg_was_held = Cell::new(false);
    let run_tick = move || {
        let local = shared.frame_control.local();
        let aw = &local.aw;
        let Some(app) = aw.upgrade() else { return };
        let frame = Frame { app: &app, shared: &shared };
        let (eff_win, meter_win) = shared.render.cache_windows();
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Tick);
        #[cfg(target_os = "macos")]
        mac_experiment::sync_toolbar(&app);
        let now = Instant::now();
        if window_render::halt_after_device_loss(&frame, now) { return; }
        #[cfg(windows)]
        window_chrome::try_window_icon(&frame);
        let date_card_counts_t = &local.date_card_counts_t;
        let worst_tick_ms = &local.worst_tick_ms;
        let worst_tick_step = &local.worst_tick_step;
        let last_perf_log = &local.last_perf_log;
        let tick_prof = local.tick_prof;
        let tick_prof_ms = local.tick_prof_ms;
        let autoscrub_secs = local.autoscrub_secs;
        let autoscrub_rev = local.autoscrub_rev;
        let debug_jump = local.debug_jump;
        let debug_step = local.debug_step;
        let tick_rate_secs = local.tick_rate_secs;
        let tick_rate_n = &local.tick_rate_n;
        let tick_rate_at = &local.tick_rate_at;
        let boot_at = local.boot_at;
        let autoscrub_done = &local.autoscrub_done;
        let autoscrub_dir = &local.autoscrub_dir;
        let debug_jump_done = &local.debug_jump_done;
        let debug_step_n = &local.debug_step_n;
        let panic_streak = &local.panic_streak;
        let tick_active = &local.tick_active;
        // Wrap the WHOLE per-frame pipeline in catch_unwind (#2 — the single largest crash surface).
        // The tick runs ~24 steps over ~95 shared RefCell/Cell handles + user-supplied indices; a panic
        // here (an index mismatch, a RefCell double-borrow across steps, or a poisoned-Mutex cascade
        // from a worker that panicked while holding a lock) would otherwise ABORT the process and lose
        // up to ~1 s of un-flushed ratings. Catching it degrades ONE frame instead of killing the app:
        // unwinding drops every held Ref/RefMut guard (releasing its borrow), so the NEXT tick is clean
        // and the ~1 s autosave still persists the ratings. (Lock POISONING is handled separately: every
        // `.lock()`/`cv.wait()` recovers a poisoned guard via `unwrap_or_else(|e| e.into_inner())`.
        // Recovery is safe here: the shot list + result slots are plain state; the Pump's queue/inflight
        // pair CAN be half-updated by a panic between pop+insert, but the enqueue side re-checks both, so
        // the worst case is one duplicate decode — never a hang or a lost frame.)
        let tick_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // The step clock (`late_frames::StepClock`): `mk!("label")` books the time since the previous mark under
        // `label`. The marks the tick has always had run in every build, for the `perf:` line's `worst_step=`; the
        // finer ones (`steps.mark_fine`) and the hand-over to the recorder for late pictures (`tick=`) run only while
        // the instruments are on (`late_frames::on`, read here once for the tick); the list of every span, the only part that allocates,
        // is kept only under FALCON_TICK_PROF, for the breakdown of a tick over FALCON_TICK_PROF_MS.
        let mut steps = late_frames::StepClock::start(now, late_frames::on(), tick_prof);
        macro_rules! mk {
            ($n:expr) => {
                steps.mark($n)
            };
        }
        // v0.8.107) THE ACTIVE DISPLAY. Resolved (a) at boot POST-SHOW — winit enumerates ZERO
        // monitors before the window is shown, so this cannot be done in the settings-apply block at
        // all; (b) ~300 ms after the last WindowEvent::Moved; (c) whenever the topology listener
        // flags a WM_DISPLAYCHANGE. Every path installs through the SAME `on_set_output_gamut`
        // chokepoint, so a real change drops every developed cache exactly as a manual chip click
        // does — and an identical configuration costs nothing at all (design D4: silent auto-switch,
        // one log line only on a real change).
        // v0.8.151 (ORANGE-1, the PROLOGUE split): everything from the tick's first instruction to
        // the drains used to be ONE label — `prologue` — covering the display resolve, four worker
        // drains, the shots snapshot, the monitor probe, the chrome settle and the re-maximize
        // watchdog. The wave's V2 measured a `worst_step=prologue` of **111 ms** in the owner's live
        // log during a folder-open window and could say nothing more about it, because the bracket
        // spans an OS display enumeration, a whole `apply_scan`, and a `current_monitor()` syscall.
        // Each of those is now its own label, on the same one-per-step rule the other five brackets
        // just got, so the next occurrence names itself.
        mk!("tick_top");
        display_colour::frame(&frame, display_colour::Step::Topology);
        mk!("disp_sub");
        // v0.8.151 (YELLOW-9): bound the verdict — the monitor-size probe below asks the SAME
        // question ("did the displays move?") and now rides this answer instead of running its own
        // syscall every tick.
        // v0.9.62 (B1.2): the topology take is BOUND rather than passed inline, so the branch below
        // can also ask WHY it ran. Behaviourally identical (one take, one read, same argument).
        let display_resolved = display_colour::frame_resolve(&frame, now);
        // The Win32 display ENUMERATION + the whole colour install that follows it. Gated by
        // `display_resolve_due`, so this is 0 µs on the overwhelming majority of ticks and the
        // rare non-zero one is a real topology answer — which is exactly the shape a bracket
        // hides and a label exposes.
        mk!("disp_resolve");
        // ── v0.8.193 (C1/C2/C3, owner order): WINDOWS' COLOUR SETTINGS CHANGED ────────────────────
        //
        // The subclass only records the display change. Kick the watcher here once the resolve
        // has re-published the hint it aims at. This catches a monitor swap immediately instead
        // of waiting for the watcher's next 2 s wake.
        display_colour::frame(&frame, display_colour::Step::Watch {
            now, display_resolved, colour_watch_rx: &colour_watch_rx,
        });
        mk!("colour_watch");
        let browse_limits::Verdict { mode_eff, custom_now, limits, power_saver, quality_bias } =
            browse_limits::frame_verdict(&frame, &limits_power, now, nworkers, || {
            mk!("power_watch");
            });
        // Delete round, Stage B: a delete pressed since the last tick. First of all, while the places it
        // holds still address the list, and before a report below could send steps on their way to a
        // landing that doesn't list their photo. It lands here for the reason the reread drain below
        // does (N5/N6), and a reread in this same tick lands after it (`KeptScroll::after`).
        delete_recover::frame(&frame, delete_recover::Step::Press { take_out_t: shared.folder_opening.take_out_action() });
        mk!("take_out");
        // Delete round, Stage B: what the file queue finished since the last tick, in press order. Ahead
        // of the reread drain, because a job's report is what asks for the reread and names its photo.
        delete_recover::frame(&frame, delete_recover::Step::Completions(delete_recover::QueueFrame { now, landing_name_t: &landing_name_t, working_said_t: &working_said_t }));
        folder_opening::frame(&frame, folder_opening::Step::QueueRequest);
        folder_opening::frame(&frame, folder_opening::Step::AskOnReturn);
        let landing_holds = |reload_pending| folder_opening::landing_holds(&frame, now, reload_pending, &applying_rotations_t);
        folder_opening::frame(&frame, folder_opening::Step::AcceptReread { now, generation: &gen_t, working_said: &working_said_t, landing_holds: &landing_holds });
        transfers::frame(&frame, transfers::Step::ResumeUndo);
        // R17: a person waiting on a job hears that it's working, once, after a second, from every route.
        // The message goes when the job has reported, above. A clean Recover says nothing then (R36), so the
        // person is still waiting for the photo: it's the same wait, up to the landing, however the time
        // divides between the job and the listing. Never left wondering, and never two messages at once.
        delete_recover::frame(&frame, delete_recover::Step::Working(delete_recover::QueueFrame { now, landing_name_t: &landing_name_t, working_said_t: &working_said_t }));
        // R14: what the bin check found, and its next look, at the reread's quiet second. On its own
        // thread: a Ctrl+Z never waits behind a listing of the whole bin.
        delete_recover::frame(&frame, delete_recover::Step::BinCheck(delete_recover::QueueFrame { now, landing_name_t: &landing_name_t, working_said_t: &working_said_t }));
        folder_opening::frame(&frame, folder_opening::Step::SortAndList { now, generation: &gen_t, landing_holds: &landing_holds });
        mk!("reload_req");
        crate::sort_overview::tick(&frame);
        // The Sort menu's folder overview, drawn from what the tick above left: nothing with the menu closed.
        crate::sort_overview::publish(frame.app, frame.shared);
        folder_opening::frame(&frame, folder_opening::Step::ScanResults { landing_holds: &landing_holds });
        // THE folder swap: ~25 per-folder clears, the ratings/marks load, the sort, the tier
        // resets. It runs on ONE tick per folder open — which is precisely the window V2's 111 ms
        // `prologue` residue was measured in, and the first thing to look at when it recurs.
        window_render::frame(&frame, window_render::Step::UploadFocus { gen_t: &gen_t });
        clipboard::frame(&frame);
        // The sidecar switch over several folders (`xmp_catch_up.rs`): a press waiting for the Library's newest listing
        // is counted; a count that has arrived ends without a word when the switch is on by then, ends with a card when
        // the person left the view the press was made in (`xmp_catch_up::left`), is counted again (the listing or list it was counted for is
        // no longer current, or a mark changed), asks nothing (a folder still lists, or a dialog is up), switches on
        // with nothing rated, or asks its question.
        xmp_catch_up::frame(frame.app);
        mk!("apply_scan");
        folder_opening::frame(&frame, folder_opening::Step::PickerResults);
        #[cfg(target_os = "macos")]
        folder_opening::frame(&frame, folder_opening::Step::MacOpenDocuments);
        // v0.9.22 (macOS native menu bar): pump the menu machinery — push a fresh state snapshot
        // (validateMenuItem:/menuNeedsUpdate: read it synchronously), install the graft once muda's
        // default bar exists (first window activation), re-title/re-check on state change, and drain
        // clicked commands. Every command routes to the SAME invoke_*/setter the in-app control uses
        // (single dispatch path — each arm cites its in-app twin), with the SAME modal/empty gates
        // the in-app arms carry (belt + braces over the menu's own enablement). One greppable
        // "menubar: action …" line per command.
        #[cfg(target_os = "macos")]
        {
            use menubar_model as mm;
            let menu_fp_t = &local.menu_fp_t;
            let menu_built_t = &local.menu_built_t;
            // v0.9.60 (W2-1 / findings energy item 2a): THE SNAPSHOT IS BUILT ONLY WHEN IT WOULD
            // DIFFER. What follows is the same assembly as before in two halves: the SCALAR half
            // (pure `app.get_*` property reads plus two RefCell peeks — no allocation), and the
            // EXPENSIVE half (twenty `menu_shortcut` Strings + the recents Vec) which is filled in
            // only past the gate. `menubar_model::tick_fingerprint` hashes the scalars together
            // with allocation-free hashes of the two SOURCES the expensive half is derived from, so
            // an unchanged fingerprint means an identical snapshot and the one stored in
            // `mac_menu`'s mutex is still exactly what `validateMenuItem:` should read.
            //
            // The ownership re-check inside `tick_pump` (v0.9.59 S1 ruling 1) is NOT gated by any
            // of this — it runs on every tick, on the None path too, because it is a couple of objc
            // reads with no allocation and it is the thing that notices muda replacing the bar.
            let recents_now = || -> Vec<String> {
                // The resume LRU is most-recent LAST on disk — reverse for the menu.
                menu_lru_t
                    .borrow()
                    .iter()
                    .rev()
                    .take(mm::RECENTS_MAX)
                    .map(|(f, _)| f.clone())
                    .collect()
            };
            let mut snap = {
                let undo_kind = transfers::menu_undo_kind(&frame);
                mm::MenuSnapshot {
                    // R27: the row's own rule, from what the press will ask. The Mac has no cloud reason.
                    trash_at_once: !folders_t.row().drive_asks.get() && (compare_t.get() || {
                        let sel = select_t.borrow();
                        sel.is_empty() || sel.contains(*cur_t.borrow())
                    }),
                    has_photo: !app.get_empty_state(),
                    count: app.get_count_all(),
                    modal: app.get_modal_open(),
                    context: (app.get_ctx_open() || app.get_sel_ctx_open()).then(|| context_serial_t.get()),
                    opening_photo: app.get_opening_photo(),
                    // Fix round 1 (1 November, L21/L26): the Sort rows grey on the same switch as
                    // the in-app rows; `apply_pick` refuses on its atomic.
                    applying_rotations: app.get_applying_rotations(),
                    inspect_open: app.get_opening_photo() && app.get_photo_ready() && !app.get_inspection_blocked(),
                    // v0.9.67 (OWNER RULING 08-08 (ii)): `modal-open` minus welcome — the fullscreen
                    // row's own gate, from the same .slint property the key arms read.
                    modal_fs: app.get_modal_open_fs(),
                    // v0.8.121 (Round-B fix F5 = audit A7): the scrim-bearing subset, so the
                    // menubar can mirror the in-app O8/O9 gate the title-bar buttons carry.
                    modal_blocking: app.get_modal_blocking(),
                    typing: app.get_folders_find_typing(),
                    compare: app.get_compare(),
                    // at_fit = on_photo_clicked's own resting-state test (zoom ≈ 1.0, ±0.01): the live
                    // `zoom` property the toggle handler reads. Drives the honest Zoom 1:1 / Zoom to
                    // Fit enablement split (menubar_model::enabled_for, L17).
                    at_fit: (app.get_zoom() - 1.0).abs() <= 0.01,
                    immersive: app.get_immersive(),
                    // v0.9.63 (B-R5-2): the NSWindow's own fullscreen state, from the 4 Hz poll's
                    // cache — a property read, not an AppKit call, so the scalar half of this
                    // literal stays what W2-1 made it. The View row's title reads
                    // `immersive || os_fullscreen`, because the ONE fullscreen command now leaves a
                    // green-button fullscreen too.
                    os_fullscreen: mac_fs_t.get(),
                    grid_open: app.get_grid_open(),
                    film_visible: app.get_film_visible(),
                    // v0.9.24: the info panel's two fields — the View row's title derives from
                    // them (support::info_menu_title), and hashing them moves the fingerprint so
                    // the row re-titles within a frame of ANY surface changing the state.
                    info_open: app.get_info_open(),
                    info_min: app.get_info_min(),
                    raw_open: app.get_raw_open(), // v0.8.97 (ruling 5): the OFF title's plural depends on it
                    library_sort: !app.get_ordinary_sort_enabled(),
                    date_sort_only: app.get_date_sort_only(),
                    sort_method: app.get_shown_sort_method(),
                    sort_desc: app.get_shown_sort_desc(),
                    xmp_sync: app.get_xmp_sync(),
                    rating: app.get_rating(),
                    flagged: app.get_flagged(),
                    rejected: app.get_rejected(),
                    // v0.9.64 (OWNER RULING 08-04): the SELECTION's four scalars, which is what
                    // lets the five Photo rows title themselves with a count and a direction. Every
                    // one is a plain property read of a number the tick's OWN gated selection sweep
                    // (`review_selection::frame`, keyed on sel_gen/gen/select_gen) already computed
                    // this frame for the Review panel and the always-on-screen cull row — so this
                    // adds four scalar reads to the W2-1 probe and NOT one walk, one allocation or
                    // one AppKit round-trip. It also means the menu bar and the cull button are
                    // rendering the same numbers from the same producer, which is the property that
                    // stops them ever disagreeing about what a press would do.
                    sel_count: app.get_count_selected(),
                    // `bulk-flag-on` is the GROUP's state — the sweep publishes `!flag_sets` — so
                    // the predicate's own answer is one negation away. Carrying `sets` rather than
                    // `on` keeps the model's field named after `bulk_mark_sets`, which is what
                    // decides both the verb and the checkmark downstream.
                    sel_flag_sets: !app.get_bulk_flag_on(),
                    sel_reject_sets: !app.get_bulk_reject_on(),
                    sel_rating: app.get_bulk_uniform_rating(), // -1 = mixed spread
                    undo: undo_kind,
                    // While the Library is shown: what the rows that act on photos speak of and which are
                    // available (an open tile menu's, else the keys'). The chosen photos' summary is
                    // kept: a tick with nothing changed compares a few stamps and reads it, walking and allocating
                    // nothing for the chosen photos; they are listed, their values read and the summary worked out
                    // again only when the roll, its listing, the choice, who asks or a mark changed, and the summary
                    // once more when their saved marks, read off this thread, arrive (`roll_menubar.rs`). The rest of
                    // the reading (the outline, an open menu, the gates, a photo to open) is read on every tick.
                    library: roll_view::menu_bar_target(&app, &shared.library.roll),
                    // v0.9.60 (W2-1): the two COLLECTION fields start empty — `String::new()` and
                    // `Vec::new()` allocate nothing, so the literal's own fields are heap-free and it can be
                    // hashed as the gate's scalar probe (the Library's reading above allocates on a tick when
                    // its chosen photos are worked out again). They are filled below only on a miss.
                    // Listing every field explicitly (no `..Default::default()`) is deliberate: a
                    // future field must be written HERE to compile, which is what keeps the gate
                    // exhaustive by construction rather than by review.
                    //
                    // This literal is inside a mac-only arm, so the compile guard works in a Mac build
                    // and under `cargo check --target aarch64-apple-darwin`; a Windows build does not
                    // compile it.
                    recents: Vec::new(),
                    keys: mm::MenuKeys::default(),
                }
            };
            // The gate: hash the scalars + the two derivation SOURCES, by reference.
            let cheap_fp = {
                let km = menu_km_t.borrow();
                let lru = menu_lru_t.borrow();
                mm::tick_fingerprint(
                    &snap,
                    mm::hash_keymap(&km),
                    mm::hash_recents(lru.iter().rev().take(mm::RECENTS_MAX).map(|(f, _)| f.as_str())),
                )
            };
            // Rebuild when the fingerprint moved, and — belt and braces — at least every
            // MENU_REBUILD_FLOOR_MS regardless, so a hypothetical field outside the probe can go
            // stale for a quarter second rather than for the session.
            let due = menu_fp_t.get() != Some(cheap_fp)
                || now.duration_since(menu_built_t.get())
                    >= Duration::from_millis(mm::MENU_REBUILD_FLOOR_MS);
            let snap = if due {
                menu_fp_t.set(Some(cheap_fp));
                menu_built_t.set(now);
                let km = menu_km_t.borrow();
                let g = |id: &str| support::menu_shortcut(&km, id);
                snap.recents = recents_now();
                snap.keys = mm::MenuKeys {
                    rate: [g("rate1"), g("rate2"), g("rate3"), g("rate4"), g("rate5")],
                    rate0: g("rate0"),
                    flag: g("flag"),
                    reject: g("reject"),
                    unflag: g("unflag"),
                    rotcw: g("rotcw"),
                    rotccw: g("rotccw"),
                    delete: g("delete"),
                    compare: g("compare"),
                    cmpswap: g("cmpswap"),
                    cmppin: g("cmppin"),
                    zoom: g("zoom"),
                    full: g("full"),
                    info: g("info"), // v0.9.24: the info-panel row's display-only key suffix
                };
                Some(snap)
            } else {
                None
            };
            for command in mac_menu::tick_pump(snap) {
                if command.repeated && app.get_menu_key_used() { continue; }
                if !command.repeated { app.set_menu_key_used(false); }
                let tag = command.tag;
                match route_native_context_command(&app, tag, command.context, context_serial_t.get()) {
                    NativeRoute::Discarded => {
                        log_event("menubar: discarded a command from a stale photo context");
                        continue;
                    }
                    NativeRoute::Taken => {
                        log_event(&format!("menubar: {} routed through the photo context", mm::tag_name(tag)));
                        continue;
                    }
                    NativeRoute::Ordinary => {}
                }
                // In the Library, use the route queued with the displayed title. This tick's newer
                // snapshot may already show the opposite direction for Flag or Reject.
                if roll_view::menu_bar_command(&app, &shared.library.roll, &shared.notices.pending, command.library, command.repeated) {
                    log_event(&format!("menubar: action {} (tag {tag}) in the Library", mm::tag_name(tag)));
                    continue;
                }
                let modal = app.get_modal_open();
                let empty = app.get_empty_state();
                // v0.9.64 (OWNER RULING 08-04): how many photographs this click is about. Asked
                // HERE, from the LIVE properties, through `menubar_model::bulk_count` — the same
                // call `build_menus` titled the row with — because a title may be up to one pump
                // cycle stale and the ACT must never be. The plural doors below then re-ask
                // `bulk_actions_allowed` Rust-side against the selection itself, so this branch is
                // a mirror in exactly the sense every other arm's `!modal && !empty` is one: it
                // chooses which shared body to enter, it is not the authority on whether that body
                // may run.
                let bulk = mm::bulk_count(app.get_count_selected(), app.get_compare(), app.get_immersive());
                // The one-per-action line now says the scale, because "the menu row did something
                // to twelve photographs" is the first thing a field report needs to be able to say.
                log_event(&format!(
                    "menubar: action {} (tag {tag}){}",
                    mm::tag_name(tag),
                    bulk.map_or(String::new(), |n| format!(" — selection armed, {n} photo(s)"))
                ));
                match tag {
                    mm::TAG_HELP_LOG => {
                        // v0.8.119 (design-sweep Y58): Help → "Show log file" — the SAME dispatch
                        // the photo's right-click menu runs, which is where this command used to
                        // live and nowhere else. Help is where a Mac user (and a field tester) looks.
                        app.invoke_show_log();
                    }
                    mm::TAG_SETTINGS | mm::TAG_HELP_SHORTCUTS => {
                        // Help → "Shortcuts in Settings…" OPENS SETTINGS (the shortcut sections live
                        // there; v0.8.119/Y58 named the row so, since the label is the contract). It
                        // asks for no section: Settings opens where it was left while Falcon runs
                        // (`setflick` in main_window.slint), as the gear opens it; the section list's
                        // jumps and the guide's landing at the Mode card are the panel's anchors, and
                        // this entry uses neither. Mirror of the gear's OPEN arm (main_window.slint,
                        // the title bar's `action == "settings"`: sibling exclusivity; `panel-switch` is
                        // a .slint-PRIVATE animation hint and stays untouched — the FALCON_DEBUG_
                        // SETTINGS precedent also opens without it). Open-only: an already-open
                        // panel stays (the menu verb is "open", never the gear's toggle).
                        if !app.get_settings_open() {
                            app.set_welcome_open(false);
                            app.set_settings_open(true);
                            app.set_loading_open(false);
                            app.set_sel_open(false);
                        }
                    }
                    mm::TAG_WELCOME => {
                        // Mirror of the Settings footer's "Show welcome" link (main_window.slint, the panel's footer).
                        app.set_settings_open(false);
                        app.set_welcome_open(true);
                    }
                    mm::TAG_QUIT => {
                        if !settings_quit::quit_from_menu(&frame) { continue; }
                    }
                    mm::TAG_CLOSE => {
                        // ⌘W → the SAME handler as the title-bar × (on_close_requested): mid-op
                        // quit-when-idle + rotation-reminder guards, then quit_event_loop() →
                        // app.run() returns → the final save_settings + selection flush + writer
                        // barrier at the tail of main(). NEVER a raw NSApp terminate:.
                        app.invoke_close_requested();
                    }
                    mm::TAG_FOLDERS_PANEL => app.invoke_folders_panel_key(), // the window's Ctrl+O door (open already: stays open)
                    mm::TAG_REVEAL => {
                        if !modal && !empty {
                            app.invoke_reveal_shot(-1); // the context menus' reveal-current twin
                        }
                    }
                    mm::TAG_UNDO => {
                        if !modal {
                            app.invoke_undo(); // FocusScope ⌘Z arm twin (recovery-first undo)
                        }
                    }
                    mm::TAG_COPY => {
                        if !modal {
                            app.invoke_copy_shortcut(); // FocusScope ⌘C arm twin (ranked copy priority)
                        }
                    }
                    // ── v0.9.64: the four PLURAL-CAPABLE rating/mark arms ────────────────────────
                    // Each is the key arm's twin in BOTH of its states, which is the whole ruling:
                    // armed it knocks on the same bulk door the key knocks on, unarmed its body is
                    // byte-identical to v0.9.63's. The single-photo arms below the branch are
                    // untouched — same helper, same invoker, same order.
                    t if (mm::TAG_RATE1..=mm::TAG_RATE5).contains(&t) => {
                        // on_key_typed "rateN" twin — same-key-clears via the SAME shared helper.
                        if !modal && !empty {
                            let n = t - mm::TAG_RATE1 + 1;
                            if bulk.is_some() {
                                // NEVER a direct rating: this door raises the ask-first toast the
                                // digit raises ("Rate all 12 photos 3★?") and only [Yes] writes.
                                app.invoke_bulk_rate_ask_key(n);
                            } else {
                                let target = support::same_key_clear_target(
                                    n,
                                    app.get_rating(),
                                    app.get_same_key_clear(),
                                );
                                app.invoke_set_rating(target);
                            }
                        }
                    }
                    mm::TAG_RATE0 => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_rate_ask_key(0); // "Clear rating on 12 photos?"
                            } else {
                                app.invoke_set_rating(0); // on_key_typed "rate0" twin
                            }
                        }
                    }
                    mm::TAG_FLAG => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_mark(0); // the P key's plural — uniform-state toggle
                            } else {
                                app.invoke_set_flag(!app.get_flagged()); // on_key_typed "flag" twin
                            }
                        }
                    }
                    mm::TAG_REJECT => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_mark(1); // the X key's plural
                            } else {
                                app.invoke_set_reject(!app.get_rejected()); // on_key_typed "reject" twin
                            }
                        }
                    }
                    mm::TAG_UNMARK => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_unmark(); // the U key's plural (BulkOp::Clear)
                            } else {
                                app.invoke_clear_mark(); // on_key_typed "unflag" twin
                            }
                        }
                    }
                    // v1.0.0-rc (queue item 27, sheet 2.1 B2 b): the ruling's plurality, dispatched
                    // exactly as TAG_UNMARK two arms above does it — the row's TITLE counts and its
                    // click goes through the same plural door the keys and the menus use. With no armed
                    // selection both arms are byte-identical to what v0.9.63 shipped. (In the Library the two
                    // rows are the roll's R and Shift+R, above: `roll_view::menu_bar_command`.)
                    mm::TAG_ROT_LEFT => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_rotate(-1); // the Shift+R key's plural
                            } else {
                                app.invoke_rotate_shot(-1, -1); // on_key_typed "rotccw" twin (current shot)
                            }
                        }
                    }
                    mm::TAG_ROT_RIGHT => {
                        if !modal && !empty {
                            if bulk.is_some() {
                                app.invoke_bulk_rotate(1); // the R key's plural
                            } else {
                                app.invoke_rotate_shot(-1, 1); // on_key_typed "rotcw" twin
                            }
                        }
                    }
                    mm::TAG_TRASH => {
                        // FocusScope delete-key twin — Rust gates, then goes at once or opens the SAME
                        // confirm popup (kind 6), by the same rule (R26). A held key is one press there, so
                        // it is here (R18), and it does nothing with the bell panel open (R19). In Compare it
                        // takes the active half, as the key does (R5).
                        //
                        // v0.9.64 (OWNER RULING 08-04): THIS ARM IS UNCHANGED, AND THAT IS THE
                        // FINDING. `on_delete_key`'s body has consulted `bulk_armed` and handed off
                        // to `open_bulk_delete` since v0.8.130, so this row has ALWAYS opened the
                        // count-naming "Delete 12 photos?" confirm over a live selection — while
                        // titling itself "Move to Trash…", singular, which is an imperative label
                        // stating the wrong SCALE of what it does (L20). v0.9.63's note that Trash
                        // "has no such callback and would need one" was measuring the plumbing, not
                        // the behaviour. The ruling is satisfied by the title alone (build_menus'
                        // "Delete 12 Photos…"), and adding a menu-only bulk-delete door here would
                        // have built a twin of a path that already works.
                        if !modal && !empty && !command.repeated && !app.get_notif_open() {
                            app.invoke_delete_key();
                        }
                    }
                    mm::TAG_XMP => {
                        // The Selection-panel XMP pill's twin — Rust owns the flip (OFF→ON may open
                        // the kind-7 backfill confirm; the menu check mirrors xmp-sync afterwards,
                        // so a cancelled backfill stays visibly OFF — the same contract as the pill).
                        if !modal && !empty {
                            app.invoke_toggle_xmp_sync();
                        }
                    }
                    // The View menu's rows of the view of one photo: their one body (`view_rows::act`), which a press of
                    // the same row while the Library is shown runs on the photo it opened (`roll_open::at_landing`).
                    mm::TAG_COMPARE => crate::view_rows::act(&app, crate::view_rows::ViewRow::Compare, -1),
                    mm::TAG_SWAP => {
                        // FocusScope Tab arm twin (compare-gated swap of the active half).
                        if !modal && app.get_compare() {
                            app.invoke_compare_set_active(if app.get_cmp_focus() == 0 { 1 } else { 0 });
                        }
                    }
                    mm::TAG_PIN => {
                        // FocusScope Space arm twin (pin the active half).
                        if !modal && app.get_compare() {
                            app.invoke_compare_toggle_pin(app.get_cmp_focus());
                        }
                    }
                    mm::TAG_ZOOM_11 => crate::view_rows::act(&app, crate::view_rows::ViewRow::ZoomOne, -1),
                    mm::TAG_ZOOM_FIT => crate::view_rows::act(&app, crate::view_rows::ViewRow::ZoomFit, -1),
                    mm::TAG_GRID => crate::view_rows::act(&app, crate::view_rows::ViewRow::Grid, -1),
                    mm::TAG_FILM => crate::view_rows::act(&app, crate::view_rows::ViewRow::Film, -1),
                    // The SAME `toggle-info-panel` the photo menu's info row calls, behind `!modal && !empty` (the
                    // predicate `enabled_for(TAG_INFO_PANEL)` mirrors); its immersive half lives in the callback.
                    mm::TAG_INFO_PANEL => crate::view_rows::act(&app, crate::view_rows::ViewRow::Info, -1),
                    mm::TAG_FULLSCREEN => {
                        // The ⌃⌘F arm's twin (drives the ONE toggle-fullscreen handler, the same one
                        // the in-app F key drives; the .slint arm gates on !modal-open-fs —
                        // mirrored). v0.9.67 (OWNER RULING 08-08 (ii)): `modal-open-fs`, not
                        // `modal-open`, so the row this snapshot just ENABLED on the welcome screen
                        // actually acts there — an enablement only the greying honours is not one.
                        if !app.get_modal_open_fs() {
                            app.invoke_toggle_fullscreen();
                        }
                    }
                    t if (mm::TAG_SORT_M0..=mm::TAG_SORT_M6).contains(&t) => {
                        if !modal && !empty {
                            app.invoke_sort_pick(t - mm::TAG_SORT_M0); // the in-app sort menu's method rows' twin
                        }
                    }
                    mm::TAG_SORT_ASC => {
                        if !modal && !empty {
                            app.invoke_sort_dir_pick(false);
                        }
                    }
                    mm::TAG_SORT_DESC => {
                        if !modal && !empty {
                            app.invoke_sort_dir_pick(true);
                        }
                    }
                    t if t >= mm::TAG_RECENT_BASE => {
                        // Open Recent pick → the SAME begin_reload channel argv / drag-drop / odoc
                        // use (a missing folder degrades to the channel's own scan-failure path).
                        let i = (t - mm::TAG_RECENT_BASE) as usize;
                        // v0.9.60 (W2-1): read the list HERE (one click, once) instead of cloning
                        // it into a per-tick `recents_snap` that 62 ticks a second threw away.
                        // Same walk the snapshot builds from, so the tag→path mapping is the one
                        // the rendered menu was built with.
                        if let Some(p) = recents_now().get(i) {
                            (*begin_reload_t)(PathBuf::from(p));
                        }
                    }
                    _ => {}
                }
            }
        }
        export_editor::frame(&frame, export_editor::Step::Logo);
        // The async file-picker results. v0.8.151 (F5): the watermark arm no longer decodes and
        // colour-transforms a user-supplied PNG here — it hands the path to a worker — so a label
        // that used to be able to carry a whole PNG decode now carries a channel drain.
        mk!("picker");
        rotation_controls::frame(&frame, &gen_t);
        mk!("rot_apply");
        folder_opening::frame(&frame, folder_opening::Step::CheckedKind);
        // per-tick snapshot of the (swappable) shot list + its generation, read under one
        // lock so gen_now always matches shots_now (consistent with the worker reads, B1/B2).
        let (shots_now, gen_now) = {
            let s = shots_t.lock().unwrap_or_else(|e| e.into_inner());
            (s.clone(), gen_t.load(Ordering::Relaxed))
        };
        let len = shots_now.len();
        shared.publish_frame_length(len);

        browse_limits::frame_reset_detail(&frame, &limits_local, gen_now);
        // The tick shares the installed list by Arc. This mark includes the folder-swap pace reset.
        mk!("shots_snap");

        window_chrome::probe_monitor(&frame, now, display_resolved);
        mk!("screen_wh");

        #[cfg(windows)]
        window_chrome::log_window_style(&frame);

        window_chrome::settle_transition(&frame, now);
        mk!("chrome_settle");

        #[cfg(windows)]
        window_chrome::fullscreen_backstop(&frame, now);

        window_chrome::remax_watchdog(&frame, now);
        mk!("want_max");

        #[cfg(target_os = "macos")]
        window_chrome::poll_native_fullscreen(&frame, now);

        transfers::frame(&frame, transfers::Step::ExportProgress);
        // Date taken sort: the capture-date read's card. Not part of the quit gate (closing is never
        // delayed by it), and the text is composed only when the count moves.
        let date_read = folders_t.row().taken_pass.borrow().as_ref().map(|p| p.handle.progress());
        let (done, total, elapsed, running) = date_read.unwrap_or_default();
        let show_card = support::date_card_shows(running, elapsed, done, total);
        let date_frac = done as f32 / total.max(1) as f32;
        if app.get_dates_reading_show() != show_card {
            app.set_dates_reading_show(show_card);
            // The line appears: its bar stands where the read is, at once (`bar_ease.rs`).
            if show_card {
                crate::bar_ease::Bars::snap(&app, crate::bar_ease::Which::Reading, date_frac);
            }
        }
        if show_card && date_card_counts_t.replace((done, total)) != (done, total) {
            app.set_dates_reading_text(support::date_card_text(done, total).into());
            // Its bar eases there, picture by picture (`bar_ease.rs`).
            crate::bar_ease::Bars::to(&app, crate::bar_ease::Which::Reading, now, date_frac);
        }

        // 0/0b/0c/0d/0e) drain off-thread worker results into UI state (see fn docs above).
        mk!("export_prog"); // v0.8.151: the prologue's tail — `prologue` itself is now 12 labels
        browse_limits::frame_benchmarks(&frame, &limits_local);
        photo_details::frame(&frame, now, photo_details::Step::Drain { generation: gen_now, shots: &shots_now });
        window_render::frame(&frame, window_render::Step::Dims { gen_now, pumps: &pumps });
        export_editor::frame(&frame, export_editor::Step::Fonts);
        mk!("drains");

        // A5: the Review panel's pinned list, asked once here for the steps of this tick that take no
        // window (preparing ahead reads `review_pin::current`); every step with the window asks itself.
        let _ = review_pin::order(&app);
        comparison::frame(&frame, comparison::Step::RetargetBefore { len });

        // Landing by photo, R2 (Delete round, 3 November): the Compare wheel here and the held arrow
        // and wheel further down move `current` as the person's own navigation. They are counted once,
        // after the last of them, by whether the photo moved. This tick's landing ran above.
        let browse_from = *cur_t.borrow();
        comparison::frame(&frame, comparison::Step::Browse { now, len, gen_now, shots_now: &shots_now, limits });

        // 1) current-change bookkeeping (returns current `c`; see fn doc above). G1: also syncs
        // the header/cull chrome + zoom reset to `current` immediately (identity leads the pixels).
        let c = navigation::frame_bookkeeping(&frame, now, &roi_t, &shots_now);
        window_render::frame(&frame, window_render::Step::Prepare {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
        });
        let stage_release_now = || window_render::release_staging(&frame);
        let (away_hold, foreground) = window_render::background(&frame, c, len, now, &mode_eff, &custom_now, &stage_release_now, &user_input_at);
        // Back is the only transition out of a held release. The controller logs it just above.
        if bg_was_held.replace(away_hold) && !away_hold && support::diagnostic_logging_enabled() {
            frame.shared.library.roll.borrow().log_background_return();
        }
        let bg_hold = away_hold || window_render::hidden_photo_hold(&frame);
        let (zoomed, det_ahead, det_behind, det_cache_cap, det_retain_bytes, wanted_cap, det_reach) = window_render::detail_window(
            &frame,
            now,
            limits,
            bg_hold,
        );
        // G2: mirror compare-mode for the detail worker's jump-away abandon (see the worker).
        shared.mirror_compare_for_detail();
        // The upload drain runs before this tick's navigation; the meter runs after it.
        let sharp_window = |current| zoomed.then(|| render_prefetch::SharpWindow::new(
            current, len, shared.navigation.nav_dir.get(), det_ahead, det_behind, wanted_cap,
        ));

        window_render::frame(&frame, window_render::Step::VramRecovery {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            stage_release_now: &stage_release_now,
        });
        mk!("vram");

        let (moving, gpu_ready, settings_throttle, lane_cap, publish_arm, publish_gate, pressure, holds) = window_render::publish_posture(
            &frame,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            bg_hold,
            power_saver,
            limits,
            #[cfg(target_os = "macos")] &mac_pool_gov_t,
        );
        // While the person moves the photo view (`folder_grid::photo_view_settled`), its thumbnails work as they did
        // before the PNG round, and at the speed setting's width only once it is still (`thumb_width::set_moving`,
        // 28 November 2026). Here, before the filmstrip, the Review panel and the grid ask for this tick's tiles, so
        // a gesture's first tiles are placed as moving ones; the scrub flag, the strip drag and the gesture clock are
        // final by now (the navigation steps and the panel-scroll stamp ran above).
        crate::thumb_width::set_moving(!folder_grid::photo_view_settled(
            *scr_t.borrow(), film_dragging_t.get(), crate::thumb_width::GESTURES.since(now)));
        window_render::frame(&frame, window_render::Step::UploadFast {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            gpu_ready,
            holds: &holds,
            pumps: &pumps,
        });
        mk!("up_fast");

        window_render::frame(&frame, window_render::Step::UploadDetail {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            det_reach,
            gpu_ready,
            publish_gate,
            live_browse: publish_arm == support::GateArm::Browse && publish_gate == support::PublishGate::Pace,
            pumps: &pumps,
        });
        mk!("up_det");

        window_render::frame(&frame, window_render::Step::UploadRoi {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            gpu_ready,
            pumps: &pumps,
        });
        mk!("up_roi"); // v0.8.151 (ORANGE-1): its OWN label — this bracket used to cover the drain too

        window_render::frame(&frame, window_render::Step::UploadDrain {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            limits,
            det_reach,
            sharp_window: sharp_window(c),
            det_cache_cap,
            det_retain_bytes,
            publish_gate,
            pumps: &pumps,
        });

        // 3z) GPU memory reclaim MOVED to the upload thread (E2, v0.3.56). The per-tick
        // device.poll here was measured at 26–52 ms (spikes to 98 ms) under heavy upload traffic
        // — "costs microseconds" only held at light load — and was the direct cause of the laggy
        // zoom-drag / choppy strip glide / unsmooth scrub (2026-07-06 tickprof bisect, all of
        // v0.3.53/54/55 alike). The upload thread now polls after every job (busy path) and on a
        // 250 ms recv timeout (idle path — covers tick-side evictions/cache-clears, preserving
        // the iGPU shared-RAM leak guard this poll originally provided).
        mk!("up_drain");

        // 3c) drain decoded thumbnails into the RAM thumb cache (see fn doc above).
        // A4: the strip's visible centre (= smoothed film_pos, clamped) protects dragged-strip thumbs.
        let strip_anchor = (film_pos_t.get().round() as i64).clamp(0, len.saturating_sub(1) as i64) as usize;
        folder_grid::frame(&frame, folder_grid::Step::Drain { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, thumb_res_rx: &thumb_res_rx, strip_anchor, cap: pressure.thumbnail_cap(limits.thumbs_max) });
        mk!("thumbs");

        // dev: FALCON_AUTOSCRUB drives the REAL held-key scrub state machine (see the env doc at the
        // declarations) — engaged ~6 s after boot, released after the requested duration. Direction
        // is picked once, toward the folder's far end, so it can't pin at an edge immediately.
        if autoscrub_secs > 0 && !autoscrub_done.get() && len > 1 {
            let since = now.duration_since(boot_at).as_secs();
            if since >= 6 && since < 6 + autoscrub_secs {
                if autoscrub_dir.get() == 0 {
                    let dir = if *cur_t.borrow() * 2 < len { 1 } else { -1 };
                    autoscrub_dir.set(dir);
                    log_event(&format!(
                        "autoscrub: engaged dir={dir} at {}/s for {autoscrub_secs}s{}",
                        app.get_scrub_fps(),
                        if autoscrub_rev { " (reversing)" } else { "" }
                    ));
                }
                // A3 harness: flip direction every 2 s so the split re-skews back and forth; the
                // eff-window in the perf line (win=A+B) should track the direction, thrash-free.
                let mut dir = autoscrub_dir.get();
                if autoscrub_rev && ((since - 6) / 2) % 2 == 1 {
                    dir = -dir;
                }
                shared.start_debug_scrub(dir, now);
            } else if since >= 6 + autoscrub_secs {
                shared.stop_debug_scrub();
                autoscrub_done.set(true);
                log_event("autoscrub: released");
            }
        }
        // dev (v0.8.114): FALCON_DEBUG_STEP — the paced ARROW-TAP browse. Each step reproduces
        // `on_navigate`'s no-key-held arm exactly (advance one, `scrubbing` false, `held_dir` 0,
        // the key clock stamped); `step_bookkeeping` restamps `last_motion` on the shot change, so
        // the settle machinery, the rapid-nav latch and the detail tier all see a genuine tap.
        if debug_step.0 > 0 && debug_step_n.get() < debug_step.0 && len > 1 {
            let since = now.duration_since(boot_at).as_millis() as u64;
            let n = debug_step_n.get();
            if since >= 6_000 + autoscrub_secs * 1_000 + u64::from(n) * debug_step.1 {
                debug_step_n.set(n + 1);
                let from = *cur_t.borrow();
                let dir: i64 = if from * 2 < len { 1 } else { -1 };
                // A5: the tap's own answer to "what is next", so a pinned Review list is stepped too.
                let order = review_pin::order(&app);
                let ask = review_pin::next_photo(len, from, dir, order.list());
                review_pin::note_step(&app, ask, from, order.list().is_some());
                let to = ask.to;
                shared.land_debug_step(to, dir as i32, now);
                log_event(&format!(
                    "dbg: FALCON_DEBUG_STEP {}/{} #{from} -> #{to} (the arrow-tap path)",
                    n + 1,
                    debug_step.0
                ));
            }
        }
        // dev (v0.8.112): FALCON_DEBUG_JUMP — one discontinuous jump, after the browse has settled,
        // through the SAME `prime_jump` a filmstrip click drives. The measurement it exists for is
        // the pool posture's worst case: does the cap still hold when the window teleports into a
        // cold region, and does the full-res the user jumped TO decode in the uncontended class?
        if debug_jump != 0 && !debug_jump_done.get() && len > 1 {
            let since = now.duration_since(boot_at).as_secs();
            if since >= 8 + autoscrub_secs {
                debug_jump_done.set(true);
                let from = *cur_t.borrow();
                let to = (from as i64 + debug_jump).clamp(0, len as i64 - 1) as usize;
                log_event(&format!("dbg: FALCON_DEBUG_JUMP #{from} -> #{to} (the filmstrip-click path)"));
                pj_dbg(to);
            }
        }
        // v0.8.151 (ORANGE-1): the three DEV hooks (autoscrub / DEBUG_STEP / DEBUG_JUMP) get their
        // own label. They are inert unless an env lever is armed, so a non-zero `devhooks` on a
        // field log is itself the finding — and they used to hide inside `scrub+adapt`, which is
        // exactly the bracket every measurement run drives them from.
        mk!("devhooks");

        // 4) steady-rate scrub advance while a key is held (see fn doc above). The last three args
        // are the §43 zoom-always-sharp detail backpressure — pace the browse to the CACHED sharp
        // tier (detail + det_failed) at the measured sustained rate (detail_fps).
        // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): …and it REPLIES with the index its §43 gate is
        // blocked on, if any. Nothing is stored here — see the single write below both steps.
        let scrub_block = navigation::frame_scrub(&frame, navigation::BrowseInputs {
            now, len, gen_now, shots_now: &shots_now, detail_t: &detail_t,
            detail_fps_t: frame.shared.detail_browse_rate(),
                detail_pace_t: frame.shared.detail_browse_probe(), limits,
        });
        mk!("scrub_adv");
        // 4b) wheel-scrub: apply the coalesced pending notches drift-free; drop residual when the
        // wheel goes stale (phantom-scroll fix — see fn doc). Same detail backpressure while zoomed.
        let wheel_block = navigation::frame_wheel(&frame, navigation::BrowseInputs {
            now, len, gen_now, shots_now: &shots_now, detail_t: &detail_t,
            detail_fps_t: frame.shared.detail_browse_rate(),
                detail_pace_t: frame.shared.detail_browse_probe(), limits,
        });
        if *cur_t.borrow() != browse_from {
            shared.note_navigation();
        }
        window_render::frame(&frame, window_render::Step::Awaited { scrub_block, wheel_block });
        mk!("wheel_adv");

        comparison::frame(&frame, comparison::Step::RetargetAfter { len });
        mk!("cmp_retarget");

        let c = *cur_t.borrow();
        let stopped = *hd_t.borrow() == 0;

        // 4b) adaptive scrub resolution (see fn doc above). v0.9.10 wave 2: `adapt_max` is re-read
        // LIVE from `screen_long()` each tick, NOT the boot snapshot — so once the macOS post-show
        // monitor probe populates the screen cache (~600 ms after show), the adaptive scrub ceiling
        // lifts from the 2880 fallback to the true panel long side and immersive scrubs at native. On
        // Windows `screen_long()` is a constant (GetSystemMetrics), so this is bit-identical to the
        // former boot snapshot (proven by the unchanged `scrub res → …` boot line).
        let adapt_max = adapt_max_for(screen_long());
        browse_limits::frame_adaptive(
            &frame, now, stopped, adapt_max, &scrub_dim_atomic_t, &fast_super_t, &fast_t,
            &l2_t, quality_bias, power_saver,
        );
        let stage = if compare_t.get() {
            [Some(cmp_a_idx_t.get().min(len.saturating_sub(1))), Some(cmp_b_idx_t.get().min(len.saturating_sub(1)))]
        } else { [Some(c), None] };
        let rested = !*scr_t.borrow() && !film_dragging_t.get()
            && now.saturating_duration_since(*lm_t.borrow()) >= Duration::from_millis(SETTLE_MS);
        film_t.sources.set_detail_cap(detail_cap_t.get());
        fast_t.camera.configure(&app, stage, gen_now, scrub_dim_atomic_t.load(Ordering::Relaxed),
            fast_super_t.load(Ordering::Relaxed), rested, fast_budget_t.get());
        {
            let cache = fast_t.cache.borrow();
            for idx in stage.into_iter().flatten() {
                if let Some(dims) = cache.get(&idx).and_then(|e| e.rendition.source()) {
                    window_render::record_source_dims(&roi_t, idx, dims);
                }
            }
        }
        mk!("adapt_res");

        // 5-) v0.8.159 (B2, Q19 first sentence): the compare EDGE minimises / restores the info
        //     panel. Runs BEFORE the settle build so `step_settle_exif`'s own mount edge sees the
        //     new state on the same tick rather than one late.
        photo_details::frame(&frame, now, photo_details::Step::ComparePanel);

        // 5) settle → EXIF request + panel build (incl. the info-panel EXPAND trigger; see fn doc above).
        photo_details::frame(&frame, now, photo_details::Step::Settle {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            stopped,
            last_motion: &lm_t,
        });
        mk!("exif");

        // 5b) v0.8.159 (B2, Q19): the floating EXIF panels — re-target the unpinned ones, request
        //     their parses through the same predicate/latch/backoff, republish on a change. Returns
        //     on its first line when none are open, which is the overwhelmingly common case.
        photo_details::frame(&frame, now, photo_details::Step::Float {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            stopped,
            last_motion: &lm_t,
        });
        mk!("float_exif");

        let (split_ahead, prime_shuts_c) = window_render::arm_prime(
            &frame,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            moving,
            posture_on,
        );
        mk!("prime_arm");
        let prime_hold = window_render::prime_hold(
            &frame,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
        );
        mk!("prime_hold");
        let (cost_view, costly_c, zoom_sharp_disp, interactive_busy, costly_cap, derive_c, c_serves, cap_eff) = window_render::prefetch_policy(
            &frame,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            zoomed,
            posture_on,
            costly_cap,
            #[cfg(target_os = "macos")] &mac_pool_gov_t,
        );
        mk!("derive_c");
        let defer_thumbs = window_render::defer_thumbnails(&frame, now, prime_hold);
        folder_grid::frame(&frame, folder_grid::Step::Scope { defer_thumbs, limits });
        let thumbnail_startup_hold = film_t.startup_hold(now);
        window_render::frame(&frame, window_render::Step::PrefetchFast {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            cur_atomic_t: &cur_atomic_t,
            cost_view,
            costly_cap,
            cap_eff: &cap_eff,
            settings_throttle,
            lane_cap,
            split_ahead,
            moving,
            prime_hold,
            prime_shuts_c,
            interactive_busy,
            derive_c,
            c_serves: &c_serves,
            holds: &holds,
            thumbnail_startup_hold,
            limits,
        });
        mk!("pf_fast");
        let derive_ask = window_render::log_posture(
            &frame,
            now,
            &holds,
            settings_throttle,
            &cap_eff,
            publish_arm,
            derive_c,
            &c_serves,
        );

        // 6-frost) frost-feed thumb-coverage (see folder_grid::step_frost_feed). Proactively feed the thumb-
        // derived frost map over the fast window step_prefetch_fast just published, so a first-visit
        // fast fill HITS the mip instead of paying the ~20 % per-frame downscale tax. Behind the live
        // `frost_thumb` flag (OFF ⇒ the pool never reads the map, so feeding is pointless). Its 32-slot
        // budget partition keeps it from starving the visible strip; runs here, before the strip's own
        // request loop, so a feeder thumb for a visible cell also fills that strip cell via the shared
        // thumb_cache. Requests carry the shot's manual delta (rot) exactly like the strip path.
        // Round 2b: part of "Visible and nearby" — off under Custom's "Visible only".
        let frost_feeding =
            frost_thumb_t.load(Ordering::Relaxed) && limits.thumbs != support::ThumbScope::VisibleOnly;
        folder_grid::frame(&frame, folder_grid::Step::Frost { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, eff_win, frost_feeding, thumbnail_startup_hold, defer_thumbs });
        mk!("frost_feed");

        window_render::frame(&frame, window_render::Step::PrefetchDetail {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            thumbnail_startup_hold,
            det_ahead,
            det_behind,
            wanted_cap,
            zoom_sharp_disp,
            costly_c,
            derive_ask,
            publish_gate,
        });
        mk!("pf_det");

        window_render::frame(&frame, window_render::Step::RoiSingle {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            dims_req_tx_t: &dims_req_tx_t,
        });

        comparison::frame(&frame, comparison::Step::Reclamp);

        window_render::frame(&frame, window_render::Step::RoiCompare {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            dims_req_tx_t: &dims_req_tx_t,
        });
        mk!("roi");

        let gif_active = window_render::gif_advance(
            &frame,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            zoomed,
            &pumps,
        );
        window_render::frame(&frame, window_render::Step::GifRotations {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
        });
        mk!("gif");

        window_render::frame(&frame, window_render::Step::Display {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            gif_active,
        });
        // A Zoom 1:1 pressed in the Library waits for its landed photo's own picture (`roll_open::photo_shown`).
        crate::roll_open::photo_shown(&app, c, gen_now);

        transfers::frame(&frame, transfers::Step::MoveAvailable);
        mk!("display");

        window_glass::frame(&frame, window_glass::Step::Backdrop { current: c });
        mk!("blur");

        shared.review_selection.sync_photo_selection(&app);
        let film_glide = filmstrip::frame(&frame, window_state::View {
            current: c, len, generation: gen_now, shots: &shots_now,
        }, now, limits);
        mk!("film");

        // 8b) Selection panel: result banner + counts + tile grid (see fn doc above).
        folder_opening::frame(&frame, folder_opening::Step::ResumeRecord { current: c, stopped, shots: &shots_now });
        window_render::frame(&frame, window_render::Step::UploadNotices { now });
        // W3d: refresh the Empty-./Rejected button's enabled state — ONE read_dir probe on panel
        // OPEN, on a file-op FINISHING while open (move and empty run under sel_busy, and an undo's
        // reread moves the generation), and on a folder change while open. Never per-tick (the probe
        // touches the disk).
        delete_recover::frame(&frame, delete_recover::Step::RejectedCount { gen_now });
        let kept_scroll = review_selection::frame(&frame, window_state::View {
            current: c, len, generation: gen_now, shots: &shots_now,
        });
        // The confirm dialog's spec, kept current while it is open (`confirm_dialog.rs`): AFTER the steps that write its
        // facts (the rotations' above, the count of ./Rejected and the Review selection's just before), so a fact written
        // this tick reaches the spec this tick. Closed, one property read.
        confirm_dialog::frame(&frame);
        window_glass::frame(&frame, window_glass::Step::LineInk { current: c });
        mk!("sel");

        // 8b-2) v1.0.0-rc (queue item 31): the Review panel's HOVER PREVIEW. It MUST run after
        // review_selection::step_selection: a filter change that alters the row count makes that step `set_vec` the
        // model, destroying the hovered tile's TouchArea — "a destroyed TouchArea never fires
        // `changed has-hover`" (ledger L22) — and it clears the pushed index in the same breath, so
        // this step reads an index the destroyed tile can no longer speak for. It touches
        // `film.pinned` not at all, so step_folder_grid's own "MUST run after review_selection::step_selection"
        // contract below is unaffected by sitting one step further down.
        folder_grid::frame(&frame, folder_grid::Step::Hover { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, now });
        mk!("hover_preview");

        // 8c) v0.8.50 (G1): the folder-grid dock (see fn doc). MUST run AFTER review_selection::step_selection —
        // the Selection step replaces/clears `film.pinned` wholesale (its v0.8.42 contract,
        // untouched); the grid then EXTENDS it, so both visible sets stay eviction-exempt.
        folder_grid::frame(&frame, folder_grid::Step::Publish { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, kept_scroll: &kept_scroll, limits });
        mk!("grid");

        // 8c-i) Delete round (R41 to R43): the movement's clock, once the strip and the grid have placed a
        // landing's slide. A gesture (the posture's first group) keeps the snap at a landing and ends a
        // slide at once, and so does anything the person moves (`tile_slide::Watch`).
        let tile_slide_live = delete_recover::frame_slide(&frame, now, c, &cmp_wacc_t);
        mk!("tile_slide");

        // 8c-i b) Delete round (R46): the blue edge, once the strip and the grid have settled where they are for
        // this frame. Costs nothing unless a photo the person brought back is waiting or an edge is lit.
        delete_recover::frame(&frame, delete_recover::Step::Edge { now, c, len });
        mk!("blue_edge");

        // 8c-ii) After all three visible producers: drop queued thumbnail requests whose tiles have
        // left every visible window, so a scroll's new rows are not stuck behind the old ones.
        let strip_window = { let k = *fk_t.borrow(); (k.0, k.3) };
        let thumb_keep = folder_grid::thumb_keep_around(
            c, compare_t.get().then(|| (cmp_a_idx_t.get(), cmp_b_idx_t.get())));
        folder_grid::frame(&frame, folder_grid::Step::Retire { gen_now, strip_window, thumb_keep: &thumb_keep });
        mk!("thumb_retire");

        // 8c-iii) 2026-10-27 (round 2b, owner answer 5): THE WHOLE FOLDER'S THUMBNAILS, where the mode
        // prepares it — after every visible producer, and only while nothing else is asked for: still
        // for the settled fill's interval (no browse, scrub or strip drag), the photo on screen ready,
        // no sharp frame awaited, no folder-open hold, no background release or RAM pressure hold.
        // Out to the radius the cache can keep at the live cap, including during Windows recovery.
        // This avoids churning the cache. The feeder skips cloud-only files.
        if let Some(cap) = whole_folder_thumbnail_cap(
            limits, pressure,
            thumbnail_startup_hold || defer_thumbs || bg_hold,
            || app.get_photo_ready() && det_awaited_t.load(Ordering::Relaxed) < 0
                && !*scr_t.borrow() && !film_dragging_t.get(),
            || (crate::hands_clock::now(), now.saturating_duration_since(*lm_t.borrow())),
        ) {
            folder_grid::frame(&frame, folder_grid::Step::WholeFolder {
                view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
                strip_anchor, limits: support::EfficiencyLimits { thumbs_max: cap, ..limits },
            });
        }
        mk!("whole_folder");

        window_render::frame(&frame, window_render::Step::CloudLanded {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
        });
        window_render::frame(&frame, window_render::Step::CloudRetry {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            strip_window,
            thumb_keep: &thumb_keep,
        });
        mk!("cloud_retry"); // v0.8.151 (ORANGE-1): this bracket was SEVEN steps under one name

        // 8c) zoom vs SOURCE pixels for the focus-check badge (100% = true 1:1; see fn doc above).
        // v0.8.121 (Round-B fix F3a): …and whether this shot has a finished file at all — the one
        // fact that decides whether the presented frame may stand in for the source dimensions.
        navigation::frame_zoom(&frame, c, &roi_t, &dims_t, &shots_now, &detail_cap_t, &raw_t);
        mk!("zoom_pct");

        browse_limits::frame_cache_meter(
            &frame, &limits_local,
            window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            sharp_window(c).as_ref(), &fast_t, &detail_t, &film_t, eff_win, meter_win,
            limits, &raw_t,
        );
        mk!("cache_meter");

        comparison::frame(&frame, comparison::Step::Feed { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, detail_t: &detail_t, detail_cap_t: &detail_cap_t });
        mk!("cmp_feed");
        comparison::frame(&frame, comparison::Step::Zoom { view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now }, detail_t: &detail_t, detail_cap_t: &detail_cap_t, dims_req_tx_t: &dims_req_tx_t });
        mk!("cmp_zoom");
        comparison::frame(&frame, comparison::Step::Linger);
        mk!("cmp_linger");

        export_editor::frame(&frame, export_editor::Step::Preview);
        mk!("wm_preview");
        export_editor::frame(&frame, export_editor::Step::Captions);

        browse_limits::frame_photo_rate(&frame, now, &rc_t);
        mk!("photo_rate"); // v0.8.151 (ORANGE-1): four steps shared `plog+hud`, and two of them log

        window_render::frame(&frame, window_render::Step::L2Pressure {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            holds: &holds,
        });
        mk!("l2_pressure");

        #[cfg(windows)]
        let zoom_pressure = l2_t.borrow().work_ahead_pressure().active;
        #[cfg(not(windows))]
        let zoom_pressure = pressure.active;
        #[cfg(target_os = "macos")]
        let pinching = shared.frame_control.pinching.get();
        #[cfg(not(target_os = "macos"))]
        let pinching = false;
        window_render::prepare_zoom(&frame, window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now, mode_eff.mode, zoom_preparation_power(&limits_power), foreground && !bg_hold, zoom_pressure,
            pinching || wacc_t.get() != 0 || cmp_wacc_t.get() != 0 || (app.get_sort_open() && shared.library.overview.borrow().dragging()));

        // 9a-bis) v0.9.23 (one-pool): the macOS elastic-pool GOVERNOR (1 Hz — floor r×L, ceiling
        // P-cores, grow-on-starvation / shrink-on-pressure via the valve's own zone constants).
        // Decision lines only; silent when stable. None under the classic hatch.
        // 9a-ter) A2 (15 November 2026): the display's scale for the line icons (`Theme.device-scale`): each icon
        // carries the drawing that lands on whole screen pixels at 100, 150 and 200 % and picks by this value
        // (glyphs.slint, `LineIcon`). Written only when it changes (a move to another display).
        sync_device_scale(&app);
        window_glass::frame(&frame, window_glass::Step::Trial { now });
        steps.mark_fine("glass_trial");
        // The Library's roll and the folder surfaces, ONE LABEL EACH, marked inside `frame_title` in this order:
        // `roll`, `title_row`, `row_menu`, `pinned`, `front_page`, `folders_panel` (the Folders panel with its
        // search and the search's list).
        // The photo shown, for the title bar's Back and Forward (`front_nav`: the place keeps it).
        let photo_shown = shots_now.get(c).and_then(|s| s.jpg.as_deref().or(s.raw.as_deref()));
        library_bridge::frame_title(&frame, &l2_t, away_hold, cfg!(target_os = "macos") && pressure.active, &mut steps, photo_shown);
        if let Ok(mut roll) = frame.shared.library.roll.try_borrow_mut() {
            roll.thumbnail_diagnostics(&app, now);
        }
        library_bridge::frame_events(&frame);
        steps.mark_fine("library_events");
        // Export from the Library: the facts its button and sheet read (from the panel's list the roll's frame just
        // made), a waiting count, the questions' counts and the run's result (`library_export.rs`).
        library_export::frame(&frame);
        steps.mark_fine("library_export");
        // The Library's file actions: the count for the panel's Empty button, the question that stands, the engine's
        // results as notices, what the notices' Undo and Recover can take back, a fresh walk (`library_file_ops.rs`).
        library_file_ops::frame(&frame);
        steps.mark_fine("library_file_ops");
        // 9b) perf diagnostics (~1.5 s; logged only on activity/slowness — see `step_perf_log`).
        window_render::frame(&frame, window_render::Step::PerfLog {
            view: window_state::View { current: c, len, generation: gen_now, shots: &shots_now },
            now,
            cap_eff: &cap_eff,
            last_perf_log,
            worst_tick_ms,
            worst_tick_step,
            fps_t: &fps_t,
            pfr_t: &pfr_t,
            fast_decodes_t: &fast_decodes_t,
            frost_misses_t: &frost_misses_t,
        });
        mk!("perf_log");

        // 10) HUD text (dev overlay; pushed only on change — see `about::frame`).
        about::frame(
            &frame, actual_vram, &shown_t, &dims_t, &dms_t, &dgpu_t, &scrub_dim_atomic_t, &fast_t.cache,
            &detail_t.cache, &roi_t.tiles, &fast_budget_t, &detail_budget_t, &fps_t, &prefetch_ahead_t,
            &prefetch_behind_t, &nv_ready,
        );
        mk!("hud");

        // 11) periodic persistence (~1 s; write only when changed — see settings_quit::step_persistence).
        library_bridge::frame_mount(&frame, &library_local, &shots_now);
        settings_quit::frame(&frame, settings_quit::Step::Persist {
            shots: &shots_now, roll_sizes: &roll_sizes_tick, now,
        });

        // 11a) v1.0.0-rc (queue item 33, sheet 2.4b): the two DEVELOPER folds' "· N changed"
        // counts. Beside the settings dirty compare deliberately — it answers the same question
        // ("does the live state differ from what a fresh install would hold?") one fold at a time,
        // and it reads the same live properties `build_settings` persists. Cheap and unconditional;
        // see the fn doc for why there is no dirty gate.
        settings_quit::frame(&frame, settings_quit::Step::DeveloperCounts);

        settings_quit::frame(&frame, settings_quit::Step::QuitWhenIdle(now));

        operation_notices::frame(&frame, operation_notices::Step::Fold(now));
        library_bridge::frame_failure(&frame, &library_local, now);
        // Fix round 1 (1 November, F13-apply-4): the sort rows' Apply-only switch, re-derived from
        // its atomic every tick like `sel-busy` inside step_notifs, so it comes down the frame after
        // the Apply worker ends, however it ends.
        let applying_now = applying_rotations_t.load(Ordering::SeqCst);
        if app.get_applying_rotations() != applying_now {
            app.set_applying_rotations(applying_now);
        }
        // v0.8.120 (design-sweep O5): publish the delete-recovery liveness — a record still held AND
        // the folder it ran in still open. The events row's Recover pill ANDs with it, so a logged
        // delete stops offering a recovery the moment `on_recover_delete` would refuse one, instead
        // of firing a cross-folder refusal. `can-undo-move` (a few lines above) is the same shape.
        // v0.8.121 (Round-B fix F20 = audit Y3): against the SCAN domain's folder, so a swap into a
        // photo-less folder retires the offer instead of leaving a pill that would restore into — and
        // reload — the folder the user just left. (`cur_dir` is unchanged there by design.)
        // v0.8.122 (M6): through the SHARED predicate `on_recover_delete`'s own guard now calls, so
        // the pill and the handler can never disagree about what "still recoverable" means.
        delete_recover::frame(&frame, delete_recover::Step::RecoverLiveness);
        transfers::frame(&frame, transfers::Step::HistorySurfaces);
        operation_notices::frame(&frame, operation_notices::Step::Reveal);
        // v0.9.69 (OWNER RULING §8b): the FOURTH surface — the macOS immersive top-edge bar reveal
        // — is retired here and everywhere. Immersive hands the window controls back to the system
        // strip, which is the reveal macOS already ships; see the retirement note above `apply_info_key`
        // in `operation_notices.rs`.
        mk!("persist+notif");

        // ── v0.8.142 (POSTURE T1): IS ANYTHING LIVE? ────────────────────────────────────────────
        //
        // The exhaustive answer, taken from the tick's OWN duties (the per-duty table is in
        // POSTURE_INVESTIGATION_2026-08-04 §3.2) and computed HERE, at the tail, so it sees work
        // this very tick started — a decode the prefetch just dispatched, a countdown a callback
        // just armed, a navigation a debug hook just wrote. Anything true ⇒ the next wake is FULL.
        //
        // It NAMES the first live duty rather than returning a bare bool, and that is not
        // decoration. An enumeration this wide fails in exactly one way — one term wired to
        // something that is permanently true, after which the whole round is silently inert — and a
        // bool cannot tell you which. (The first falsifier run hit precisely that: a strip-glide
        // term written as "distance from the strip to `c`", which the step's own end-clamp holds at
        // 3.5 cells forever on shot #0. The log said `posture=full` for sixty seconds and nothing
        // else.) The name rides into the transition line, so item 7's "say the rate and why" and
        // the diagnosis of a stuck posture are the same mechanism.
        //
        // Cost: a short-circuiting if/else-if over ~30 Cell/atomic loads and four `is_empty()`
        // reads on collections the tick already borrowed this frame. Below the measurement floor of
        // a ~90 µs tick, and it stops at the first `true`.
        //
        // The single `try_lock` is deliberate and its WouldBlock arm is the safe one: the fast
        // pump's mutex is (almost) only contended by decode workers, so "a worker holds it" is
        // treated as work in flight for this one tick. The UI thread never blocks on it.
        // POISONED is NOT WouldBlock and must recover (the tick's standing poisoning rule above):
        // a panic unwinding through a live pump guard would otherwise read as "busy" on every
        // later tick, latch the "fast-pool" term true, and pin the tick at FULL for the session —
        // silently defeating the idle posture in exactly the direction nothing would ever report.
        let fast_pump_busy = match fast_t.pump.0.try_lock() {
            Ok(p) => !p.queue.is_empty() || p.running_count() != 0,
            Err(std::sync::TryLockError::Poisoned(p)) => {
                let p = p.into_inner();
                !p.queue.is_empty() || p.running_count() != 0
            }
            Err(std::sync::TryLockError::WouldBlock) => true,
        };
        // The speed mode in use, decided once this tick, handed to the glass (the Glass quality's level while nothing is
        // picked by hand follows it).
        window_glass::follow_mode(&frame, mode_eff.mode);

        // Lane F: a fullscreen backstop waiting to show (bounded: it ends at the show, a failure, or
        // when the decision fails) must not ride on the idle tick.
        #[cfg(windows)]
        let fs_backstop_pending = fs_backstop::pending();
        #[cfg(not(windows))]
        let fs_backstop_pending = false;
        tick_active.set(
            // (1) GESTURES IN PROGRESS — a held arrow, a wheel notch still banked (single view or
            //     compare), the filmstrip under the pointer. Each is paced by this tick's clock.
            if *hd_t.borrow() != 0 { "key-hold" }
            else if *scr_t.borrow() { "scrub" }
            else if app.get_sort_open() && shared.library.overview.borrow().dragging() { "overview-drag" }
            else if film_dragging_t.get() { "strip-drag" }
            else if wacc_t.get() != 0 { "wheel" }
            else if cmp_wacc_t.get() != 0 { "compare-wheel" }
            // (2) THE SETTLE/PACING WINDOWS. Every elapsed-time gate the tick owns hangs off
            //     `last_motion` — SETTLE_MS (150), 2×SETTLE_MS, IDLE_DEEPEN_MS (700) — and the
            //     longest of them is well inside the hysteresis, so ONE term covers the family
            //     while stating the actual dependency. Navigation from ANY source restamps it
            //     (`step_bookkeeping`), including sources winit never sees: a folder land, a
            //     filmstrip jump, a debug hook.
            else if now.duration_since(*lm_t.borrow())
                < Duration::from_millis(support::TICK_HYSTERESIS_MS) { "motion" }
            // (3) ANIMATION THIS TICK IS THE CLOCK FOR. The strip glide is chased here (measured,
            //     see `film_glided`); a playing GIF is advanced here. Slint's own `animate`
            //     bindings are NOT in this list on purpose — they run on Slint's animation driver,
            //     which schedules its own frames, and the round's investigation confirmed none of
            //     them is infinite.
            else if film_glide { "strip-glide" }
            else if tile_slide_live { "tile-slide" } // Delete round (R43): a slide's clock is this tick's
            else if gif_active { "gif" }
            else if pumps.gif_loading() { "gif-decode" }
            // (4) DECODE / UPLOAD WORK IN FLIGHT — or its results still travelling. Results arrive
            //     on mpsc channels that cannot be peeked, so the in-flight bookkeeping stands in
            //     for them: while a worker owes us a frame, the tick stays awake to drain it.
            //     Covers the fast pool, the detail worker (decode, publish and upload hop alike),
            //     the ROI worker, the thumbnail pool and the async backdrop.
            else if fast_pump_busy { "fast-pool" }
            else if det_busy_t.load(Ordering::Relaxed) { "detail-worker" }
            else if det_cpu_t.load(Ordering::Relaxed) { "detail-cpu" }
            else if roi_busy_t.load(Ordering::Relaxed) { "roi-worker" }
            else if detail_t.uploading.get().is_some() { "detail-upload" }
            else if shared.render.detail_queued() { "detail-queued" }
            else if !fast_t.uploading.borrow().is_empty() { "fast-upload" }
            else if !film_t.pending.borrow().is_empty() { "thumb-pool" }
            else if frame.shared.glass.backdrop_inflight() { "backdrop" }
            // (5) OPERATIONS RUNNING. Each publishes progress or a result into the UI through this
            //     tick, from a worker thread that owes no window event.
            else if export_progress_t.running.load(Ordering::Relaxed) { "export" }
            else if frame.shared.browse_bench_running() { "bench" }
            else if sel_busy_qt.load(Ordering::Relaxed) || !file_queue_t.quiet() { "file-op" }
            else if reread_t.borrow().working() { "reread" }
            else if picker_busy_t.get() { "picker" }
            else if app.get_scanning() { "scan" }
            // The folder row's open menu: its facts arrive through this tick's drain, from workers that owe no event.
            else if crate::row_menu::pending() { "row-menu-facts" }
            else if shared.pinned.borrow().pending() { "pinned-folders" }
            // The front page's feeder: its facts arrive the same way.
            else if crate::front_page_view::pending() { "front-page-facts" }
            // "Show all in photo view" while its list is made (the roll's walk arrivals are installed and its first
            // photo decided by this tick) and while the rest of the list joins behind the photo it opened.
            else if crate::roll_open::pending() { "show-all-list" }
            // The Folders panel's feeder: its facts arrive the same way.
            else if crate::folders_panel::pending() { "folders-panel-facts" }
            else if shared.settings_quit.quit_is_pending() { "quit-pending" }
            // (6) COUNTDOWNS MEASURED IN TICKS. This is the class the idle rate would STRETCH
            //     rather than merely delay, so every one of them is a reason to hold FULL: the
            //     three immersive reveal lingers (`reveal_linger_frames`, 60–600), the two compare
            //     linger frames, and the ~250 ms post-edit quiescence flush (`QUIESCE_TICKS`).
            //
            //     v0.8.155 (D2, OWNER RULING 2): THE TOAST HAS LEFT THIS SET. `else if
            //     app.get_toast_show() { "toast" }` stood here, and it meant a single Undo card
            //     held the whole app at 62.5 Hz for its entire linger — 28.8 s of full-rate ticking
            //     for a card that does not animate and (verified at tip) carries NO countdown text
            //     to update: its time line is the literal "Just now", and the "+N" chip and the
            //     sentence are both static for the toast's whole life. It qualified for this group
            //     only because its counter was measured in TICKS; the same wave makes that counter
            //     wall-clock milliseconds, which is what lets it leave. The 8 Hz idle pool expires
            //     it within 125 ms of its real deadline — finer than the 1 s granularity the group
            //     comment above is written against.
            //
            //     What still holds FULL while a toast is up: any of the ~30 terms around this one
            //     that is independently true (a running op, a decode in flight, recent input's
            //     2 s hysteresis — which covers the click that RAISED the toast). So the card
            //     appears and animates in on the active clock and only then drops to idle.
            else if chip_left_t.get() > 0 { "cull-chip-linger" }
            else if raw_left_t.get() > 0 { "raw-peek-linger" }
            else if info_left_t.get() > 0 { "info-stub-linger" }
            else if cmp_pin_pulse_t.get() > 0 { "compare-pulse" }
            else if cmp_bothpin_hint_t.get() > 0 { "compare-hint" }
            else if shared.settings_quit.review_is_quiescing() { "selection-flush" }
            // (7) DEADLINES ARMED BY WINDOW / BOOT STATE. The folder-open priming hold has a 500 ms
            //     bound and SUPPRESSES the browse while it runs, so it is deadline-class twice
            //     over; the chrome-settle debounce IS clocked by this tick; the display move-quiet
            //     and the two bounded boot retries all have work still due.
            else if shared.render.open_priming() { "open-priming" }
            else if chrome_settle_t.active.get() { "chrome-settle" }
            else if fs_backstop_pending { "fs-backstop" }
            else if dmove_t.get().is_some() { "display-move" }
            else if dtries_t.get() > 0 { "display-retry" }
            else if !dsub_t.get() && dsubtries_t.get() > 0 { "display-listener" }
            else { "" },
        );

        // perf: track the slowest single tick this window (a >40 ms tick reads as a visible stall).
        // v0.8.128 (SEL-LAG P3): the winning STEP is latched with it, so `perf:` can name the
        // culprit. Latched together, in one place, so the pair can never describe two different
        // ticks — the name is only ever the name of the tick whose ms is being reported.
        let tick_took = now.elapsed();
        let tms = tick_took.as_millis() as u32;
        if tms > worst_tick_ms.get() {
            worst_tick_ms.set(tms);
            worst_tick_step.set(steps.worst().0);
        }
        // The recorder for late pictures: this tick's slowest span, its whole time, and what it is the clock for.
        late_frames::tick_done(&steps, tick_took.as_micros() as u32, tick_active.get());
        // Dev profiler report: name the steps that made a slow tick slow (top 6 by elapsed).
        if tick_prof && tms > tick_prof_ms {
            log_event(&format!("tickprof: total={tms}ms{}", steps.slowest_six()));
        }
        }));
        // Stage 5 (15 November 2026): the textures this tick's steps let go are handed to the upload thread
        // now, when every interface-side copy of them is gone (`support::flush_retired`). After the catch,
        // so a step that panicked does not strand them.
        support::flush_retired();
        // A panicked step already released its borrows by unwinding, so the next frame is clean and the
        // ~1 s autosave still has the ratings. We do NOT log per-tick: the panic HOOK already recorded
        // the message + location (rate-limited to ~1/s), so logging again would double every line.
        // N9: but a DETERMINISTIC panic — one that fires every tick in an early step — silently kills
        // everything downstream of the panicking step, INCLUDING the autosave (step_persistence never
        // runs again). Track consecutive failures: after PANIC_SURFACE_TICKS (~0.5 s) surface a
        // persistent banner (set HERE, outside the panicking pipeline, so it renders regardless of
        // which step is broken) and rescue-flush the selection directly; re-flush every ~5 s while
        // the condition persists. One clean tick clears the banner and the counter.
        match tick_res {
            Ok(_) => {
                if panic_streak.get() >= PANIC_SURFACE_TICKS {
                    app.set_tick_degraded(false);
                    log_event("tick recovered after repeated panics — banner cleared");
                }
                panic_streak.set(0);
            }
            Err(fault) => {
                // A debug build stops at the tripwire's fault (`ui_thread::forbid`), with its message, instead of
                // skipping the rest of every tick until the banner.
                if cfg!(debug_assertions) && crate::ui_thread::is_fault(&*fault) {
                    std::panic::resume_unwind(fault);
                }
                let n = panic_streak.get().saturating_add(1);
                panic_streak.set(n);
                if n == PANIC_SURFACE_TICKS {
                    app.set_tick_degraded(true);
                    log_event("tick panicking repeatedly — banner surfaced, rescue-flushing review data");
                }
                if n == PANIC_SURFACE_TICKS || (n > PANIC_SURFACE_TICKS && n.is_multiple_of(PANIC_REFLUSH_TICKS)) {
                    settings_quit::frame(&frame, settings_quit::Step::PanicRescue);
                }
            }
        }
        // ── v0.8.142 (POSTURE T1): THE POSTURE DECISION ─────────────────────────────────────────
        //
        // OUTSIDE the catch_unwind, so a panicking tick can never idle: a panic short-circuits the
        // enumeration above (leaving the previous verdict standing), and a repeating panic is its
        // own reason to stay awake — the rescue-flush cadence just above is tick-counted
        // (PANIC_REFLUSH_TICKS), so `panic_streak` joins the ACTIVE set here rather than there.
        //
        // The DEMOTION is what the winit filter cannot do: nothing generates an event when the last
        // thing running stops, so the tick itself has to notice it has become idle. That is the one
        // job left to polling, and it costs at most one full-rate tick of lateness.
        let since_activity = now.duration_since(posture_t.last_activity.get()).as_millis() as u64;
        // A repeating panic joins the ACTIVE set HERE rather than in the enumeration: its
        // rescue-flush cadence (PANIC_REFLUSH_TICKS) is tick-counted, and the enumeration it would
        // have lived in is the very thing a panic skips.
        let live = if panic_streak.get() > 0 { "tick-panic" } else { tick_active.get() };
        let want_full = support::tick_wants_full(!live.is_empty(), since_activity);
        posture_t.set_full(
            want_full,
            if !live.is_empty() {
                live
            } else {
                "quiet" // nothing live, and past the hysteresis window
            },
        );
        // The wake-rate instrument (see FALCON_TICK_RATE at its declaration). Counts REAL callback
        // entries — the one number that answers "did the wake-ups actually go away" — and names
        // whatever is holding the clock, so a posture that never idles says why in one line.
        if tick_rate_secs > 0 {
            tick_rate_n.set(tick_rate_n.get() + 1);
            let win = now.duration_since(tick_rate_at.get());
            if win >= Duration::from_secs(tick_rate_secs) {
                let n = tick_rate_n.replace(0);
                tick_rate_at.set(now);
                log_event(&format!(
                    "tickrate: {n} ticks in {:.1}s = {:.2} Hz (posture={}, holding={})",
                    win.as_secs_f32(),
                    n as f32 / win.as_secs_f32(),
                    if posture_t.full.get() { "full" } else { "idle" },
                    if live.is_empty() { "-" } else { live }
                ));
            }
        }
    };
    // The body is shared by the timer and the posture's wake (an input at rest runs it at once): the timer holds it;
    // the posture holds it weakly (the body holds the posture).
    let run_tick: Rc<TickBody> = Rc::new(RefCell::new(run_tick));
    posture_wake.arm_wake(&run_tick, app);
    tick.start(slint::TimerMode::Repeated, Duration::from_millis(support::TICK_FULL_MS), move || regular_tick(&run_tick));
    (roll_shutdown, settings_shutdown)
}

/// A mouse button went down in the window, BEFORE Slint dispatches the press (the window's event hook calls this; a
/// press does not move the keyboard focus by itself). While the Folders panel's search field is typed in, the window
/// decides whether the press is beside the search (`folders-find-pressed`: the field goes to rest) or on it (the
/// field, its cancel button, the search's list and its scroll bar: nothing here, their own handlers act).
pub(crate) fn pointer_pressed(app: &ui::MainWindow) {
    if app.get_folders_find_typing() {
        app.invoke_folders_find_pressed();
    }
}

/// The first tick after an input at rest (the lag round, item 2); its real tick at rest (`Resting`) serves other rows too.
#[cfg(test)]
#[path = "tick_wake_tests.rs"]
pub(crate) mod tick_wake_tests;

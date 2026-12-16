//! Lane F (13 November 2026): the FULLSCREEN BACKSTOP, so other programs' overlays draw solid over
//! Falcon's fullscreen view.
//!
//! Falcon's window is created transparent (it paints its own 16 px rounded corners on a see-through
//! root), so its swapchain is premultiplied and Windows blends every frame over whatever lies behind
//! the window. In fullscreen a monitoring overlay draws into Falcon's frame with alpha below 1, and
//! another program's bar showed through its box (memory_archive/rounds/2026-11-13_fullscreen_overlays/
//! FINDINGS.md). Measured on the owner's PC (lane F): switching DWM blur-behind off changes nothing,
//! and reconfiguring the swapchain `Opaque` does make the window opaque but cannot be switched back on
//! that driver's present path (the corners stayed black after leaving fullscreen). So the swapchain is
//! not touched at all.
//!
//! Instead, while the window covers its monitor in fullscreen, Falcon keeps one plain opaque BLACK
//! window of its own directly beneath it, covering the same monitor. A premultiplied frame blended over
//! black is exactly the frame shown opaque, so nothing of Falcon's own picture changes (every fullscreen
//! pixel Falcon paints is opaque anyway), and whatever another program draws into the frame with alpha
//! below 1 can no longer let other windows show through.
//!
//! Its worst failure is being visible ON ITS OWN (a black monitor); the second worst is not being there
//! (the see-through returns). The rules, in this order of concern:
//! - SHOWN by the tick only while [`backstop_wanted`] holds (fullscreen, square chrome, not minimised,
//!   not cloaked, the DWM corner mask down, the window's outer position AND size exactly the monitor
//!   rectangle the enter covered) and, by [`backstop_may_show`], once [`SETTLE_FRAMES`] frames were
//!   drawn since it began to hold, counted by the module's own counter ([`note_frame`], never zeroed).
//!   While it waits only for those frames the tick asks Slint for a redraw, and a waiting backstop keeps
//!   the tick at its full rate ([`pending`]), so the show never depends on a redraw that happens to come.
//! - After the window was AWAY (minimised, cloaked by the shell on a virtual-desktop switch, or moved,
//!   resized or rescaled off the cover), it shows only once the decision has held for
//!   [`REAPPEAR_HOLD`], so it never sits behind a window Windows is still animating back in.
//! - HIDDEN at the start of every window transition (`chrome_transition_begin`, before the corner mask
//!   goes up and before the exit moves or resizes anything), again in `immersive_exit` before the move,
//!   at once from the window-event filter when the window moves, resizes or changes scale off the cover
//!   (a minimise is a resize to 0 x 0), at once from an `EVENT_OBJECT_CLOAKED` hook when the shell
//!   cloaks the window, and by the tick whenever the decision fails.
//! - On a move to another monitor it stays hidden (the behaviour before lane F there); following the
//!   window to the other monitor is not built. A failed create or show is logged once and not retried
//!   until the next fullscreen enter.
//!
//! `FALCON_DEBUG_FS_OPAQUE=off` keeps the behaviour before lane F (no backstop); `=proxy` is a
//! diagnostic that shows the backstop beneath the NORMAL window, at its own rectangle, from 2.0 s to
//! 3.0 s after start (the rounded corners' tips then read black instead of see-through).
//! `FALCON_DEBUG_FS_AWAY=cloak:<at_ms>:<for_ms>` (or `min:...`) cloaks (or minimises) Falcon's own
//! window `at_ms` after start for `for_ms`, so the away path is checked with no input sent.

// The backstop is Windows-only; elsewhere only the tests use the pure rules.

#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

/// Frames Falcon must have drawn at the covering size before the backstop shows, so the frame on
/// screen is a full-monitor one (never a smaller or unpainted frame with the black beneath it).
pub(crate) const SETTLE_FRAMES: u32 = 2;
const _: () = assert!(SETTLE_FRAMES >= 2, "one frame could still be the old size");

/// How long the decision must have held before the backstop shows again after the window was away
/// (minimised, cloaked, or moved off the cover). Longer than Windows' restore-from-minimised animation
/// and its virtual-desktop slide, both a few hundred milliseconds: the black window must not appear
/// behind a window that is still growing or sliding in. The normal way in needs no hold (the DWM
/// corner mask already holds it back for about 250 ms after the edge).
#[cfg(any(windows, test))]
pub(crate) const REAPPEAR_HOLD: Duration = Duration::from_millis(600);

/// How often the place directly beneath Falcon is re-asserted while the backstop is shown (the shell
/// reorders windows when a full-screen app takes the foreground).
#[cfg(windows)]
pub(crate) const REASSERT_EVERY: Duration = Duration::from_millis(500);

/// A rectangle in physical pixels: position, size.
#[cfg(any(windows, test))]
pub(crate) type Cover = ((i32, i32), (u32, u32));

/// THE DECISION: does Falcon want the backstop beneath it now? Exactly while the window is in
/// fullscreen (`immersive`), its chrome is square (`chrome-square`, the latch that already knows "the
/// chrome is square because the window fills the screen"), it is not minimised, not cloaked (the
/// shell moved it out of sight, e.g. to another virtual desktop: no move, resize or minimise event
/// comes then), and its outer position and size (`window`) are exactly the monitor rectangle the
/// fullscreen enter covered (`cover`, recorded by `immersive_enter`; `None` outside fullscreen).
/// Physical pixels, exact: the enter sets exactly the monitor's bounds, and the position is read the
/// way the enter set it (the outer position). And not while the transition's DWM corner mask is up
/// (`corner_mask`, `ChromeSettle::dwm_round`): the mask rounds the window's corners for about 250 ms
/// after every fullscreen edge, and the backstop would show black in those tips where the screen
/// showed what lies behind (measured in lane F's first backstop launch).
#[cfg(any(windows, test))]
pub(crate) fn backstop_wanted(
    immersive: bool,
    chrome_square: bool,
    minimized: bool,
    cloaked: bool,
    corner_mask: bool,
    window: Cover,
    cover: Option<Cover>,
) -> bool {
    immersive
        && chrome_square
        && !minimized
        && !cloaked
        && !corner_mask
        && cover.is_some_and(|c| c.1 .0 > 0 && c.1 .1 > 0 && c == window)
}

/// Whether a backstop is WAITING to show: a cover is set, it is not shown, no failure is latched and
/// the decision holds. Only then does the tick stay at its full rate for it and ask for redraws.
#[cfg(any(windows, test))]
pub(crate) fn backstop_pending(cover_set: bool, shown: bool, failed: bool, wanted: bool) -> bool {
    cover_set && !shown && !failed && wanted
}

/// The hold that applies: [`REAPPEAR_HOLD`] after the window was away, none on the normal way in.
#[cfg(any(windows, test))]
pub(crate) fn hold_for(away: bool) -> Duration {
    if away {
        REAPPEAR_HOLD
    } else {
        Duration::ZERO
    }
}

/// When the decision first held, and the frame counter's value then.
#[cfg(any(windows, test))]
pub(crate) type Since = (Instant, u32);

/// What the timing allows this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum Timing {
    /// The decision does not hold.
    No,
    /// The decision holds, but not yet for the hold that applies (no redraw is asked for).
    Holding,
    /// The hold has passed; frames are missing (the tick asks for a redraw).
    AwaitingFrames,
    /// Show it.
    Show,
}

/// THE TIMING: given the decision this tick, the module's own frame counter (one per frame Slint drew,
/// wrapping, never zeroed), `now`, when the decision first held (`since`) and the hold that applies
/// ([`hold_for`]), what the backstop may do and the new `since`. It shows only once the decision has
/// held for `hold` AND [`SETTLE_FRAMES`] frames were drawn since it began to hold (so they were drawn
/// at the covering size); any tick where the decision fails starts over.
#[cfg(any(windows, test))]
pub(crate) fn backstop_may_show(
    wanted: bool,
    frames: u32,
    now: Instant,
    since: Option<Since>,
    hold: Duration,
) -> (Timing, Option<Since>) {
    if !wanted {
        return (Timing::No, None);
    }
    let (at, f0) = since.unwrap_or((now, frames));
    let t = if now.saturating_duration_since(at) < hold {
        Timing::Holding
    } else if frames.wrapping_sub(f0) < SETTLE_FRAMES {
        Timing::AwaitingFrames
    } else {
        Timing::Show
    };
    (t, Some((at, f0)))
}

/// What a window event means for a SHOWN backstop: `Some(why)` = hide it at once (before Slint has
/// handled the event: the window is leaving the cover). Pure, so the rule is tested without a window.
#[cfg(any(windows, test))]
pub(crate) fn event_hides(
    moved_to: Option<(i32, i32)>,
    resized_to: Option<(u32, u32)>,
    scale_changed: bool,
    cover: Option<Cover>,
) -> Option<&'static str> {
    let Some((pos, size)) = cover else { return Some("no cover") };
    if moved_to.is_some_and(|p| p != pos) {
        Some("moved off the monitor's origin")
    } else if resized_to.is_some_and(|s| s != size) {
        Some("resized off the monitor's size")
    } else if scale_changed {
        Some("scaling changed")
    } else {
        None
    }
}

/// The diagnostic selector `FALCON_DEBUG_FS_OPAQUE`: unset (or anything else) = the backstop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum Mode {
    Backstop,
    Off,
    Proxy,
}

#[cfg(any(windows, test))]
pub(crate) fn parse_mode(v: Option<&str>) -> Mode {
    match v.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("off") => Mode::Off,
        Some("proxy") => Mode::Proxy,
        _ => Mode::Backstop,
    }
}

/// The diagnostic `FALCON_DEBUG_FS_AWAY`: what Falcon does to its own window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum Away {
    Cloak,
    Min,
}

/// `cloak:<at_ms>:<for_ms>` or `min:<at_ms>:<for_ms>`; anything else is ignored.
#[cfg(any(windows, test))]
pub(crate) fn parse_away(v: &str) -> Option<(Away, u64, u64)> {
    let mut it = v.trim().split(':');
    let kind = match it.next()?.trim().to_ascii_lowercase().as_str() {
        "cloak" => Away::Cloak,
        "min" => Away::Min,
        _ => return None,
    };
    let at = it.next()?.trim().parse().ok()?;
    let dur = it.next()?.trim().parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((kind, at, dur))
}

#[cfg(windows)]
pub(crate) use win::{
    debug_away, destroy, hide_for_transition, init, note_frame, on_window_event, pending, set_cover, step,
};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::support::log_event;
    use crate::ui::MainWindow;
    use std::cell::Cell;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindow, RegisterClassExW, SetWindowPos,
        CHILDID_SELF, EVENT_OBJECT_CLOAKED, GW_HWNDNEXT, MA_NOACTIVATE, OBJID_WINDOW, SWP_HIDEWINDOW,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        WINEVENT_OUTOFCONTEXT, WM_MOUSEACTIVATE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use i_slint_backend_winit::WinitWindowAccessor;
    use slint::ComponentHandle;

    /// All of it `Cell`s on the UI thread. The cloak hook's callback arrives on this same thread during
    /// message dispatch; should it ever arrive INSIDE one of the module's own `SetWindowPos` calls
    /// (`busy`), it only records the hide (`hide_due`), which the call's owner carries out right after.
    struct State {
        mode: Cell<Mode>,
        hwnd: Cell<Option<HWND>>,
        /// Falcon's own window, recorded by the tick while a cover is set (the hook acts only for it).
        falcon: Cell<Option<HWND>>,
        hook: Cell<Option<HWINEVENTHOOK>>,
        shown: Cell<bool>,
        cover: Cell<Option<Cover>>,
        since: Cell<Option<Since>>,
        /// The backstop's own frame counter (wrapping, never zeroed).
        frames: Cell<u32>,
        /// The window was away (minimised, cloaked, moved off the cover) since the last show or enter.
        away: Cell<bool>,
        /// A create or show failed: latched until the next `set_cover`.
        failed: Cell<bool>,
        /// The tick's verdict for the tick rate (`backstop_pending`).
        pending: Cell<bool>,
        busy: Cell<bool>,
        hide_due: Cell<bool>,
        /// The position-mismatch note is logged once per cover.
        pos_noted: Cell<bool>,
        last_reassert: Cell<Option<Instant>>,
        started: Cell<Option<Instant>>,
        /// `FALCON_DEBUG_FS_AWAY=cloak`: when the switch cloaked the window (for the hook's latency line).
        dbg_cloak_at: Cell<Option<Instant>>,
    }

    thread_local! {
        static ST: State = const {
            State {
                mode: Cell::new(Mode::Backstop),
                hwnd: Cell::new(None),
                falcon: Cell::new(None),
                hook: Cell::new(None),
                shown: Cell::new(false),
                cover: Cell::new(None),
                since: Cell::new(None),
                frames: Cell::new(0),
                away: Cell::new(false),
                failed: Cell::new(false),
                pending: Cell::new(false),
                busy: Cell::new(false),
                hide_due: Cell::new(false),
                pos_noted: Cell::new(false),
                last_reassert: Cell::new(None),
                started: Cell::new(None),
                dbg_cloak_at: Cell::new(None),
            }
        };
    }

    unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }

    /// Read the selector once, at start.
    pub(crate) fn init() {
        let raw = std::env::var("FALCON_DEBUG_FS_OPAQUE").ok();
        let mode = parse_mode(raw.as_deref());
        if let Some(r) = raw {
            log_event(&format!("dbg: FALCON_DEBUG_FS_OPAQUE={r:?} -> {mode:?}"));
        }
        ST.with(|s| {
            s.mode.set(mode);
            s.started.set(Some(Instant::now()));
        });
    }

    /// The rendering notifier, once per frame Slint draws (`BeforeRendering`).
    pub(crate) fn note_frame() {
        ST.with(|s| s.frames.set(s.frames.get().wrapping_add(1)));
    }

    /// For the tick rate: a backstop is waiting to show (see `backstop_pending`).
    pub(crate) fn pending() -> bool {
        ST.with(|s| s.pending.get())
    }

    fn falcon_hwnd(app: &MainWindow) -> Option<HWND> {
        app.window()
            .with_winit_window(|w| {
                use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let handle = w.window_handle().ok()?;
                let RawWindowHandle::Win32(wh) = handle.as_raw() else { return None };
                Some(HWND(wh.hwnd.get() as *mut core::ffi::c_void))
            })
            .flatten()
    }

    /// The window's outer position, read the way `immersive_enter` set it (`set_outer_position`).
    fn outer_position(app: &MainWindow) -> Option<(i32, i32)> {
        app.window().with_winit_window(|w| w.outer_position().ok().map(|p| (p.x, p.y))).flatten()
    }

    fn is_cloaked(falcon: HWND) -> bool {
        let mut v: u32 = 0;
        let ok = unsafe {
            DwmGetWindowAttribute(
                falcon,
                DWMWA_CLOAKED,
                &mut v as *mut u32 as *mut core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        }
        .is_ok();
        ok && v != 0
    }

    /// The window was away: the next show waits for `REAPPEAR_HOLD`, counted from a fresh start.
    fn mark_away(s: &State, why: &str) {
        s.since.set(None);
        if !s.away.replace(true) {
            log_event(&format!("fullscreen backstop: the window is away ({why}); it returns only after the hold"));
        }
    }

    /// `EVENT_OBJECT_CLOAKED` on Falcon's own process: hide at once when Falcon's window is cloaked.
    unsafe extern "system" fn on_cloaked(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if event != EVENT_OBJECT_CLOAKED || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
            return;
        }
        let _ = ST.try_with(|s| {
            if s.mode.get() != Mode::Backstop || s.falcon.get() != Some(hwnd) {
                return;
            }
            // One line per cloak (a virtual-desktop switch), whether or not the backstop is shown.
            let after = s
                .dbg_cloak_at
                .get()
                .map_or(String::new(), |t| format!(", {} us after the switch's cloak call", t.elapsed().as_micros()));
            log_event(&format!(
                "fullscreen backstop: cloak event for the window (shown={}{after})",
                s.shown.get()
            ));
            mark_away(s, "cloaked, from the hook");
            if s.busy.get() {
                s.hide_due.set(true);
                return;
            }
            hide(s, &format!("the window was cloaked, from the hook{after}"));
        });
    }

    /// The backstop window, created hidden on first use: its own class with a black background, a
    /// popup with no title, a tool window (no taskbar button, not in Alt+Tab) that never activates; not
    /// topmost, not layered, not owned and owning nothing. The cloak hook is installed with it.
    fn backstop(s: &State) -> Option<HWND> {
        if let Some(h) = s.hwnd.get() {
            return Some(h);
        }
        let class = w!("FalconFullscreenBackstop");
        let created = unsafe {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: class,
                ..Default::default()
            };
            // A second registration (never expected) fails harmlessly; creation below decides.
            let _ = RegisterClassExW(&wc);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        };
        match created {
            Ok(h) => {
                s.hwnd.set(Some(h));
                let hook = unsafe {
                    SetWinEventHook(
                        EVENT_OBJECT_CLOAKED,
                        EVENT_OBJECT_CLOAKED,
                        None,
                        Some(on_cloaked),
                        GetCurrentProcessId(),
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                };
                if hook.is_invalid() {
                    log_event("fullscreen backstop: the cloak hook could not be installed (the tick still sees a cloak)");
                } else {
                    s.hook.set(Some(hook));
                }
                Some(h)
            }
            Err(e) => {
                s.failed.set(true);
                log_event(&format!("fullscreen backstop: could not be created ({e}); fullscreen as before"));
                None
            }
        }
    }

    fn show(s: &State, falcon: HWND, (pos, size): Cover, why: &str) {
        let Some(b) = backstop(s) else { return };
        // Shown BEFORE the call, so a cloak arriving inside it is carried out right after (`hide_due`).
        s.shown.set(true);
        s.busy.set(true);
        let ok = unsafe {
            SetWindowPos(
                b,
                Some(falcon),
                pos.0,
                pos.1,
                size.0 as i32,
                size.1 as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            )
            .is_ok()
        };
        s.busy.set(false);
        s.last_reassert.set(Some(Instant::now()));
        if !ok {
            s.shown.set(false);
            s.failed.set(true);
            log_event(&format!(
                "fullscreen backstop: could not be shown at {},{} {}x{} ({why}); fullscreen as before until the next enter",
                pos.0, pos.1, size.0, size.1
            ));
            return;
        }
        s.away.set(false);
        log_event(&format!(
            "fullscreen backstop: shown beneath the window at {},{} {}x{} ({why}) ok=true",
            pos.0, pos.1, size.0, size.1
        ));
        if s.hide_due.take() {
            hide(s, "the window was cloaked while the backstop was being shown");
        }
    }

    fn hide(s: &State, why: &str) {
        if !s.shown.replace(false) {
            return;
        }
        if let Some(b) = s.hwnd.get() {
            s.busy.set(true);
            let ok = unsafe {
                SetWindowPos(
                    b,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                )
                .is_ok()
            };
            s.busy.set(false);
            // A cloak that arrived inside this call needs nothing more: it is hidden.
            s.hide_due.set(false);
            log_event(&format!("fullscreen backstop: hidden ({why}) ok={ok}"));
        }
    }

    /// Put it back directly beneath Falcon if anything landed between (never moves or sizes it).
    fn reassert(s: &State, falcon: HWND, why: &str) {
        s.last_reassert.set(Some(Instant::now()));
        let Some(b) = s.hwnd.get() else { return };
        let below = unsafe { GetWindow(falcon, GW_HWNDNEXT) }.ok();
        if below == Some(b) {
            return;
        }
        s.busy.set(true);
        let ok = unsafe {
            SetWindowPos(b, Some(falcon), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER)
                .is_ok()
        };
        s.busy.set(false);
        log_event(&format!("fullscreen backstop: put back directly beneath the window ({why}) ok={ok}"));
        if s.hide_due.take() {
            hide(s, "the window was cloaked while the backstop was being put back");
        }
    }

    /// `immersive_enter` records the monitor rectangle it covers (`Some`); `immersive_exit` calls this
    /// with `None` BEFORE it moves or resizes the window, which hides the backstop first. Either way the
    /// away and failure latches start over.
    pub(crate) fn set_cover(cover: Option<Cover>) {
        ST.with(|s| {
            if s.mode.get() == Mode::Off {
                return;
            }
            if cover.is_none() {
                hide(s, "leaving fullscreen, before the window moves");
            }
            s.cover.set(cover);
            s.since.set(None);
            s.away.set(false);
            s.failed.set(false);
            s.pending.set(false);
            s.pos_noted.set(false);
        });
    }

    /// Every window-state transition (`chrome_transition_begin`, BEFORE it raises the DWM corner mask and
    /// before the exit moves anything): a shown backstop hides first; the tick shows it again once the
    /// window covers its monitor and the mask is down.
    pub(crate) fn hide_for_transition() {
        ST.with(|s| {
            if s.mode.get() == Mode::Backstop {
                hide(s, "a window transition begins");
                s.since.set(None);
            }
        });
    }

    /// The window-event filter (before Slint handles the event): hide at once when a shown backstop's
    /// window leaves the cover (and remember the window was away); re-assert the place when the window
    /// gains the foreground.
    pub(crate) fn on_window_event(app: &MainWindow, ev: &i_slint_backend_winit::winit::event::WindowEvent) {
        use i_slint_backend_winit::winit::event::WindowEvent;
        ST.with(|s| {
            if !s.shown.get() || s.mode.get() != Mode::Backstop {
                return;
            }
            let why = match ev {
                WindowEvent::Moved(p) => event_hides(Some((p.x, p.y)), None, false, s.cover.get()),
                WindowEvent::Resized(z) => event_hides(None, Some((z.width, z.height)), false, s.cover.get()),
                WindowEvent::ScaleFactorChanged { .. } => event_hides(None, None, true, s.cover.get()),
                WindowEvent::Focused(true) => {
                    if let Some(f) = falcon_hwnd(app) {
                        reassert(s, f, "the window took the foreground");
                    }
                    None
                }
                _ => None,
            };
            if let Some(why) = why {
                hide(s, why);
                mark_away(s, why);
            }
        });
    }

    /// The tick: show once the cover has landed and settled (asking for the frames it needs), hide when
    /// the decision fails, re-assert the place slowly while shown. Returns at once outside fullscreen
    /// (nothing runs then).
    pub(crate) fn step(app: &MainWindow, corner_mask: bool, now: Instant) {
        ST.with(|s| match s.mode.get() {
            Mode::Off => {}
            Mode::Proxy => step_proxy(s, app, now),
            Mode::Backstop => step_backstop(s, app, corner_mask, now),
        });
    }

    fn step_backstop(s: &State, app: &MainWindow, corner_mask: bool, now: Instant) {
        let cover = s.cover.get();
        if cover.is_none() && !s.shown.get() {
            s.pending.set(false);
            return;
        }
        let falcon = falcon_hwnd(app);
        if falcon.is_some() {
            s.falcon.set(falcon);
        }
        let minimized = app.window().is_minimized();
        let cloaked = cover.is_some() && falcon.is_some_and(is_cloaked);
        if cover.is_some() && (minimized || cloaked) {
            mark_away(s, if minimized { "minimised" } else { "cloaked" });
        }
        let size = app.window().size();
        let size = (size.width, size.height);
        let pos = outer_position(app);
        let immersive = app.get_immersive();
        let square = app.get_chrome_square();
        let wanted = pos.is_some_and(|p| {
            backstop_wanted(immersive, square, minimized, cloaked, corner_mask, (p, size), cover)
        });
        // The position check, logged once per cover when it alone keeps the backstop hidden.
        if let (Some(c), false) = (cover, wanted) {
            let rest = immersive && square && !minimized && !cloaked && !corner_mask && c.1 == size;
            if rest && pos != Some(c.0) && !s.pos_noted.replace(true) {
                log_event(&format!(
                    "fullscreen backstop: the window's outer position {pos:?} is not the cover's {},{}; it stays hidden",
                    c.0 .0, c.0 .1
                ));
            }
        }
        if s.shown.get() {
            s.pending.set(false);
            if !wanted {
                hide(s, "the window no longer covers its monitor in fullscreen");
                s.since.set(None);
            } else if s.last_reassert.get().is_none_or(|t| now.duration_since(t) >= REASSERT_EVERY) {
                if let Some(f) = falcon {
                    reassert(s, f, "watchdog");
                }
            }
            return;
        }
        let pending = backstop_pending(cover.is_some(), false, s.failed.get(), wanted);
        s.pending.set(pending);
        if !pending {
            s.since.set(None);
            return;
        }
        let away = s.away.get();
        let frames = s.frames.get();
        let (t, since) = backstop_may_show(true, frames, now, s.since.get(), hold_for(away));
        s.since.set(since);
        match t {
            Timing::AwaitingFrames => {
                let _caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Falcon);
                app.window().request_redraw();
            }
            Timing::Show => {
                let (Some(f), Some(c), Some((at, f0))) = (falcon, cover, since) else { return };
                let why = format!(
                    "the cover has landed; window at {},{}; held {} ms, {} frames{}",
                    pos.map_or(0, |p| p.0),
                    pos.map_or(0, |p| p.1),
                    now.saturating_duration_since(at).as_millis(),
                    frames.wrapping_sub(f0),
                    if away { ", back after being away" } else { "" }
                );
                show(s, f, c, &why);
                s.pending.set(false);
            }
            Timing::No | Timing::Holding => {}
        }
    }

    /// Diagnostic: beneath the NORMAL window at its own rectangle, 2.0 s to 3.0 s after start.
    fn step_proxy(s: &State, app: &MainWindow, now: Instant) {
        let el = s.started.get().map_or(0, |t| now.duration_since(t).as_millis());
        let on = (2000..3000).contains(&el);
        if on && !s.shown.get() {
            let p = app.window().position();
            let z = app.window().size();
            if let Some(f) = falcon_hwnd(app) {
                show(s, f, ((p.x, p.y), (z.width, z.height)), "proxy");
            }
        } else if !on && s.shown.get() {
            hide(s, "proxy");
        }
    }

    /// `FALCON_DEBUG_FS_AWAY=cloak:<at_ms>:<for_ms>` / `min:<at_ms>:<for_ms>`: Falcon cloaks (DWM) or
    /// minimises (through the winit window) its OWN window `at_ms` after this call for `for_ms`, so the
    /// away path is checked with no input sent. Read once at start; a diagnostic.
    pub(crate) fn debug_away(app: &MainWindow) {
        let Ok(raw) = std::env::var("FALCON_DEBUG_FS_AWAY") else { return };
        let Some((kind, at, dur)) = parse_away(&raw) else {
            log_event(&format!(
                "dbg: FALCON_DEBUG_FS_AWAY={raw:?} not understood (cloak:<at_ms>:<for_ms> or min:<at_ms>:<for_ms>)"
            ));
            return;
        };
        log_event(&format!("dbg: FALCON_DEBUG_FS_AWAY={raw:?} -> {kind:?} at {at} ms for {dur} ms"));
        for (delay, on) in [(at, true), (at.saturating_add(dur), false)] {
            let aw = app.as_weak();
            slint::Timer::single_shot(Duration::from_millis(delay), move || {
                if let Some(a) = aw.upgrade() {
                    debug_away_set(&a, kind, on);
                }
            });
        }
    }

    fn debug_away_set(app: &MainWindow, kind: Away, on: bool) {
        match kind {
            Away::Cloak => {
                let Some(h) = falcon_hwnd(app) else { return };
                log_event(&format!("dbg: FALCON_DEBUG_FS_AWAY {} the window", if on { "cloaking" } else { "uncloaking" }));
                let v: i32 = i32::from(on);
                ST.with(|s| s.dbg_cloak_at.set(on.then(Instant::now)));
                let ok = unsafe {
                    DwmSetWindowAttribute(
                        h,
                        DWMWA_CLOAK,
                        &v as *const i32 as *const core::ffi::c_void,
                        std::mem::size_of::<i32>() as u32,
                    )
                }
                .is_ok();
                if !ok {
                    log_event("dbg: FALCON_DEBUG_FS_AWAY the cloak call failed");
                }
            }
            Away::Min => {
                log_event(&format!(
                    "dbg: FALCON_DEBUG_FS_AWAY {} the window",
                    if on { "minimising" } else { "restoring" }
                ));
                app.window().with_winit_window(|w| w.set_minimized(on));
            }
        }
    }

    /// With the app: after the event loop ends. The hook goes first, then the window.
    pub(crate) fn destroy() {
        ST.with(|s| {
            s.shown.set(false);
            if let Some(h) = s.hook.take() {
                let _ = unsafe { UnhookWinEvent(h) };
            }
            if let Some(b) = s.hwnd.take() {
                let _ = unsafe { DestroyWindow(b) };
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The decision: only in fullscreen, square chrome, not minimised, not cloaked, the corner mask
    /// down, at exactly the covered monitor's position and size.
    #[test]
    fn the_backstop_is_wanted_only_while_the_window_covers_its_monitor_in_fullscreen() {
        let mon = ((0, 0), (3840, 2160));
        let cover = Some(mon);
        assert!(backstop_wanted(true, true, false, false, false, mon, cover));
        // The way in: immersive and square, the cover not landed yet.
        assert!(!backstop_wanted(true, true, false, false, false, ((418, 454), (2100, 1350)), cover));
        // The cover landed but the transition's DWM corner mask is still up: not yet.
        assert!(!backstop_wanted(true, true, false, false, true, mon, cover));
        // The way out: immersive off (the exit already hid it), the latch still square, still covering.
        assert!(!backstop_wanted(false, true, false, false, false, mon, cover));
        // Rounded chrome, minimised, outside fullscreen, an unknown or empty cover: no.
        assert!(!backstop_wanted(true, false, false, false, false, mon, cover));
        assert!(!backstop_wanted(true, true, true, false, false, mon, cover));
        assert!(!backstop_wanted(true, true, false, false, false, mon, None));
        assert!(!backstop_wanted(true, true, false, false, false, ((0, 0), (0, 0)), Some(((0, 0), (0, 0)))));
        // Cloaked by the shell (another virtual desktop): no, with every other term true.
        assert!(!backstop_wanted(true, true, false, true, false, mon, cover));
        // One pixel off the monitor's size is not the cover.
        assert!(!backstop_wanted(true, true, false, false, false, ((0, 0), (3840, 2159)), cover));
        // The same size on another monitor (Win+Shift+Arrow between equal monitors) is not the cover;
        // nor is one pixel off its origin.
        assert!(!backstop_wanted(true, true, false, false, false, ((3840, 0), (3840, 2160)), cover));
        assert!(!backstop_wanted(true, true, false, false, false, ((0, 1), (3840, 2160)), cover));
        let left = ((-3840, 0), (3840, 2160));
        assert!(backstop_wanted(true, true, false, false, false, left, Some(left)), "a monitor left of the main one");
    }

    /// The timing, with the module's own counter: shown only after SETTLE_FRAMES frames were drawn
    /// while the decision held, and after the window was away only once it has held for REAPPEAR_HOLD.
    #[test]
    fn the_backstop_shows_only_after_frames_were_drawn_at_the_cover() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let none = Duration::ZERO;
        // Not wanted: nothing, and the start is forgotten.
        assert_eq!(backstop_may_show(false, 10, ms(0), Some((t0, 3)), none), (Timing::No, None));
        // Not away (the normal way in): the first tick starts the count and asks for frames at once.
        assert_eq!(backstop_may_show(true, 10, ms(0), None, none), (Timing::AwaitingFrames, Some((t0, 10))));
        assert_eq!(backstop_may_show(true, 11, ms(16), Some((t0, 10)), none), (Timing::AwaitingFrames, Some((t0, 10))));
        assert_eq!(
            backstop_may_show(true, 10 + SETTLE_FRAMES, ms(32), Some((t0, 10)), none),
            (Timing::Show, Some((t0, 10)))
        );
        // The counter is never zeroed; it wraps, and the count still holds across the wrap.
        assert_eq!(backstop_may_show(true, 1, ms(32), Some((t0, u32::MAX)), none).0, Timing::Show, "the counter wraps");
        assert_eq!(backstop_may_show(true, 0, ms(32), Some((t0, u32::MAX)), none).0, Timing::AwaitingFrames);
        // Away (latched): not before 600 ms, however many frames were drawn ...
        let hold = hold_for(true);
        assert_eq!(hold, REAPPEAR_HOLD);
        assert_eq!(backstop_may_show(true, 10, ms(0), None, hold), (Timing::Holding, Some((t0, 10))));
        assert_eq!(backstop_may_show(true, 50, ms(599), Some((t0, 10)), hold).0, Timing::Holding);
        // ... and not before two frames once the hold has passed (no redraw asked for during the hold).
        assert_eq!(backstop_may_show(true, 11, ms(600), Some((t0, 10)), hold).0, Timing::AwaitingFrames);
        assert_eq!(backstop_may_show(true, 12, ms(600), Some((t0, 10)), hold).0, Timing::Show);
        assert_eq!(backstop_may_show(true, 12, ms(1000), Some((t0, 10)), hold).0, Timing::Show);
        // A new cover clears the latch: the hold that applies is none again.
        assert_eq!(hold_for(false), Duration::ZERO);
        assert_eq!(backstop_may_show(true, 12, ms(32), Some((t0, 10)), hold_for(false)).0, Timing::Show);
    }

    /// Pending (keeps the tick at its full rate and asks for redraws): only while a cover is set, it is
    /// not shown, no failure is latched and the decision holds. A failed create or show is latched.
    #[test]
    fn a_pending_backstop_ends_at_the_show_a_failure_or_a_false_decision() {
        assert!(backstop_pending(true, false, false, true));
        assert!(!backstop_pending(false, false, false, true), "no cover: nothing runs");
        assert!(!backstop_pending(true, true, false, true), "shown");
        assert!(!backstop_pending(true, false, true, true), "a failure is latched: no retry");
        assert!(!backstop_pending(true, false, false, false), "the decision fails");
        assert_eq!(parse_away("cloak:3100:300"), Some((Away::Cloak, 3100, 300)));
        assert_eq!(parse_away(" MIN:3100:300 "), Some((Away::Min, 3100, 300)));
        assert_eq!(parse_away("cloak:3100"), None);
        assert_eq!(parse_away("hide:1:2"), None);
        assert_eq!(parse_away("min:1:2:3"), None);
    }

    /// Events: a shown backstop hides at once when the window leaves the cover.
    #[test]
    fn a_window_leaving_the_cover_hides_the_backstop_at_once() {
        let cover = Some(((-3840, 0), (3840, 2160)));
        assert_eq!(event_hides(Some((-3840, 0)), None, false, cover), None);
        assert_eq!(event_hides(None, Some((3840, 2160)), false, cover), None);
        assert!(event_hides(Some((152, 188)), None, false, cover).is_some());
        assert!(event_hides(None, Some((2100, 1350)), false, cover).is_some());
        assert!(event_hides(None, Some((0, 0)), false, cover).is_some(), "minimised");
        assert!(event_hides(None, None, true, cover).is_some());
        assert!(event_hides(None, None, false, None).is_some());
        assert_eq!(parse_mode(None), Mode::Backstop);
        assert_eq!(parse_mode(Some(" OFF ")), Mode::Off);
        assert_eq!(parse_mode(Some("proxy")), Mode::Proxy);
        assert_eq!(parse_mode(Some("surface")), Mode::Backstop, "the removed values mean nothing now");
    }
}

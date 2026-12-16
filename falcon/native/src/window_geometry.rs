//! The window's place and size: the saved rectangle and whether it fits today's monitors, maximise and shrink-to-fit,
//! absorbing the moves Falcon makes itself, the restore decision, the full-screen poll, and the Mac traffic-light and
//! band posture. Also the IME diagnostic's pure parts (`printable_physical_key`, `ImeStarveThrottle`) and `IME_ALLOWED`.
use super::*;

// ───────────────── v0.8.65 (C3/H5): window-geometry latch + restore clamp ─────────────────

/// The single live source of the last NORMAL-state window rect — the GPU-memo pattern: main.rs's
/// winit event hook writes it on Moved/Resized (gated off while minimized / maximized-rect /
/// OS-fullscreen / immersive), and `build_settings` snapshots it into the periodic save when the
/// "Remember window size & position" toggle is ON. A process-global so no save path has to thread
/// a boot-scoped parameter (the v0.8.39/41 lesson). UI-thread only in practice.
static WIN_GEOM: Mutex<Option<SavedWinGeom>> = Mutex::new(None);
/// Overwrite the live geometry latch (the winit Moved/Resized hook + the boot restore seed).
pub(crate) fn set_win_geom(g: SavedWinGeom) {
    *WIN_GEOM.lock().unwrap_or_else(|e| e.into_inner()) = Some(g);
}
/// Snapshot the live geometry latch (read by `build_settings` when the toggle is ON).
pub(crate) fn win_geom_snapshot() -> Option<SavedWinGeom> {
    *WIN_GEOM.lock().unwrap_or_else(|e| e.into_inner())
}

/// v0.8.66 (C3 audit): the geometry-latch gate. Boot geometry-restore normally leaves this `Live` and
/// every qualifying Moved/Resized latches. But when restore finds the saved rect UNUSABLE (the common
/// monitor-unplug case) the app default-places itself — and the show-time Moved/Resized would then
/// latch that default rect over the user's saved one, losing it for good once the monitor returns. The
/// not-usable branch arms `SuppressUntilMoved`: the FIRST event is recorded as the app's own placement
/// (never latched), events within tolerance of it are swallowed (DPI/frame settle), and the first event
/// that lands meaningfully elsewhere is a genuine user move — latch it and return to `Live`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LatchGate {
    /// Normal operation — every qualifying Moved/Resized latches.
    Live,
    /// Suppressed after an unusable restore; `placed` is the app's own placement once the first event
    /// reveals it (position is OS-assigned, so it can't be known before the window is shown).
    SuppressUntilMoved { placed: Option<(i32, i32, u32, u32)> },
}
/// Physical-px slack below which a post-restore Moved/Resized counts as the app's own placement
/// settling (DPI/frame rounding), not a user move. A genuine drag/resize is far larger.
pub(crate) const SELF_PLACE_TOL_PX: i32 = 8;
/// Do two physical-px rects differ by more than `tol` on ANY of x/y/w/h?
fn rect_differs(a: (i32, i32, u32, u32), b: (i32, i32, u32, u32), tol: i32) -> bool {
    (a.0 - b.0).abs() > tol
        || (a.1 - b.1).abs() > tol
        || (i64::from(a.2) - i64::from(b.2)).unsigned_abs() as i32 > tol
        || (i64::from(a.3) - i64::from(b.3)).unsigned_abs() as i32 > tol
}
/// v0.9.21 (item 4, addendum): during the ~800 ms macOS post-show validation window, did the user
/// move/resize the window away from the rect the boot restore applied? Compares the CURRENTLY latched
/// rect (if any) against that boot-applied rect, reusing `rect_differs`. `true` only when a latched
/// rect exists AND differs beyond `tol` on any of x/y/w/h — a genuine drag/resize, never the window's
/// own DPI/frame settle (which stays within `tol`). A `None` latch (untouched since boot) is never a
/// user move. Pure; unit-tested (`user_move_during_validation_beats_reposition`).
#[cfg(any(target_os = "macos", test))] // caller is the Mac-gated post-show timer
pub(crate) fn user_moved_during_validation(
    applied: SavedWinGeom,
    current: Option<SavedWinGeom>,
    tol: i32,
) -> bool {
    match current {
        Some(c) => rect_differs(
            (applied.x, applied.y, applied.w, applied.h),
            (c.x, c.y, c.w, c.h),
            tol,
        ),
        None => false,
    }
}
/// Pure state transition for the latch gate: given the current gate and an incoming rect, return
/// `(should_latch, next_gate)`. `Live` always latches. While suppressed, the first rect is recorded
/// (not latched); later rects within `tol` are swallowed; the first rect that differs meaningfully is a
/// real move — latch it and drop back to `Live`. Pure; unit-tested.
pub(crate) fn latch_gate_step(
    gate: LatchGate,
    rect: (i32, i32, u32, u32),
    tol: i32,
) -> (bool, LatchGate) {
    match gate {
        LatchGate::Live => (true, LatchGate::Live),
        LatchGate::SuppressUntilMoved { placed: None } => {
            (false, LatchGate::SuppressUntilMoved { placed: Some(rect) })
        }
        LatchGate::SuppressUntilMoved { placed: Some(p) } => {
            if rect_differs(p, rect, tol) {
                (true, LatchGate::Live)
            } else {
                (false, LatchGate::SuppressUntilMoved { placed: Some(p) })
            }
        }
    }
}
/// The live gate (process-global, UI-thread only in practice — same pattern as `WIN_GEOM`).
static LATCH_GATE: Mutex<LatchGate> = Mutex::new(LatchGate::Live);
/// Arm latch suppression — called by the boot restore path when the saved rect is unusable.
pub(crate) fn arm_latch_suppress() {
    *LATCH_GATE.lock().unwrap_or_else(|e| e.into_inner()) =
        LatchGate::SuppressUntilMoved { placed: None };
}
/// Advance the live gate with an incoming rect; returns whether the caller should latch it.
pub(crate) fn latch_gate_advance(rect: (i32, i32, u32, u32), tol: i32) -> bool {
    let mut g = LATCH_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let (latch, next) = latch_gate_step(*g, rect, tol);
    *g = next;
    latch
}

/// Is a saved window rect still MEANINGFULLY on a live monitor? Restore-time sanity clamp: requires
/// a plausible size (200..=32768 px each axis — a corrupt value can't drive the window absurd) AND
/// ≥ 120×80 px of the rect intersecting ONE monitor, INCLUDING part of its top 44 px title-bar band
/// (a rect whose only visible part is its bottom edge is as good as lost — the user couldn't drag it
/// back). An unplugged monitor (or an empty monitor list — enumeration unavailable) fails and boot
/// falls back to the default placement. Pure; unit-tested.
pub(crate) fn saved_rect_usable(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    monitors: &[(i32, i32, u32, u32)],
) -> bool {
    if !saved_rect_sane(w, h) {
        return false;
    }
    let (x, y, w, h) = (i64::from(x), i64::from(y), i64::from(w), i64::from(h));
    monitors.iter().any(|&(mx, my, mw, mh)| {
        let (mx, my, mw, mh) = (i64::from(mx), i64::from(my), i64::from(mw), i64::from(mh));
        let iw = (x + w).min(mx + mw) - x.max(mx); // horizontal overlap
        let ih = (y + h).min(my + mh) - y.max(my); // vertical overlap
        let it = (y + 44).min(my + mh) - y.max(my); // vertical overlap of the title-bar band
        iw >= 120 && ih >= 80 && it > 0
    })
}

/// The w/h sanity gate shared by [`saved_rect_usable`] and the Mac trust path: 200..=32768 px each
/// axis — a corrupt persisted value can't drive the window absurd.
pub(crate) fn saved_rect_sane(w: u32, h: u32) -> bool {
    (200..=32768).contains(&w) && (200..=32768).contains(&h)
}

// ───────── v0.9.59 (round-4 item S2 / findings §B): the physical→logical restore collapse ─────────
// Falcon persists the window rect in PHYSICAL px and restored it with `slint::PhysicalSize` BEFORE
// the window (and therefore the real scale factor) exists. Slint's pre-show `resize_window` converts
// with `scale_factor == 1.0`, so PhysicalSize(3052,1732) reached AppKit as 3052x1732 POINTS = 4x the
// panel on a 2.0 display, AppKit clamped it to the screen, the clamp latched, and ONE launch
// destroyed the user's saved size for good. The three pure fns below are that fix's decidable core:
// the conversion, the FIT test the old validator never had (it tested the SAVED rect for OVERLAP —
// a rect twice the screen passes trivially), and the anti-self-destruction latch guard.

/// The pre-show physical→logical conversion: LOGICAL points = physical px ÷ the display's backing
/// scale factor. A non-finite/absurd scale degrades to 1.0 — i.e. to EXACTLY today's behaviour
/// (identity), never to a wilder number. Pure → unit-tested on any platform.
/// v0.9.63 (merge of main v0.8.128 W-5): BOTH restore arms call this now — the mac one for the size
/// AND the origin, the Windows one for the size. Main's port had grown a byte-identical second copy beside
/// `SavedWinGeom`; that duplicate is deleted here rather than kept, because two definitions of one
/// conversion is exactly the drift this fn exists to prevent.
pub(crate) fn phys_to_logical_size(w: u32, h: u32, scale: f64) -> (f32, f32) {
    let s = if scale.is_finite() && (1.0..=8.0).contains(&scale) { scale } else { 1.0 };
    ((w as f64 / s) as f32, (h as f64 / s) as f32)
}

/// Does a LIVE window rect FIT the display it is on? The size half of "is this window sane", which
/// `saved_rect_usable` deliberately never asked (it answers the POSITION half — does the rect still
/// overlap a live monitor — and both are needed). `tol` absorbs frame/rounding slack. Deliberately a
/// NEW fn: `saved_rect_usable`'s Windows semantics and its unit tests stay untouched.
/// Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))] // caller is the Mac-gated post-show check
pub(crate) fn rect_fits_monitor(w: u32, h: u32, mon_w: u32, mon_h: u32, tol: u32) -> bool {
    if mon_w == 0 || mon_h == 0 {
        return true; // unknown monitor never accuses the window
    }
    w <= mon_w.saturating_add(tol) && h <= mon_h.saturating_add(tol)
}

/// v0.9.62 (B1.4): what the post-show validator must do about a restored MAXIMIZED window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MaxVerdict {
    /// Not a maximized window — carry on to the size re-assert.
    NotMaximized,
    /// The zoom took (or the user maximized during validation): nothing to do, and above all NO
    /// size re-assert.
    Took,
    /// The restore asked for maximized and the window is not: re-issue the ZOOM.
    ReIssueZoom,
}

/// v0.9.62 (B1.4 / S1): the decision, as a pure fn. `g_max` = the saved rect says maximized;
/// `live_maximized` = what the window reports RIGHT NOW, read in the timer where it is current (the
/// winit hook's read runs before Slint's state update — N1).
///
/// The defect this closes: v0.9.59 re-asserted the saved SIZE unconditionally, so a restored
/// maximized window was handed its un-maximize rect while still flagged maximized — the restored
/// state destroyed by the code meant to validate it. A maximized window has no size to assert; the
/// only honest correction is to re-issue the zoom, and only when it did not take.
///
/// `(false, true)` — the window is maximized but the saved rect is not — is the user maximizing
/// during the 800 ms window, and it is `Took` for the same reason: never re-size a maximized window.
/// Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn maximize_verdict(g_max: bool, live_maximized: bool) -> MaxVerdict {
    match (g_max, live_maximized) {
        (false, false) => MaxVerdict::NotMaximized,
        (_, true) => MaxVerdict::Took,
        (true, false) => MaxVerdict::ReIssueZoom,
    }
}

/// v0.9.62 (B1.5): SHRINK-TO-FIT. When the target rect is bigger than the monitor it is about to be
/// restored onto — a window saved on a 6K panel, reopened on the laptop's own — asking for it anyway
/// produces a clamp we then have to explain. Shrink it per axis instead, and the caller ADOPTS the
/// result as the new saved rect: the honest answer to "saved on a bigger screen" is a window that
/// fits, remembered at the size it actually got. An unknown monitor (0) changes nothing.
/// Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))] // caller is the Mac-gated restore validator
pub(crate) fn shrink_to_fit(w: u32, h: u32, mon_w: u32, mon_h: u32) -> (u32, u32) {
    (
        if mon_w == 0 { w } else { w.min(mon_w) },
        if mon_h == 0 { h } else { h.min(mon_h) },
    )
}

// ───── v0.9.62 (B1.2): PROVENANCE REPLACES THE ≥95% GUARD — the pending-self-placement set ─────
//
// v0.9.59 tried to stop a window-manager CLAMP overwriting the user's remembered size by asking a
// question about the rect's SIZE: refuse to latch anything covering ≥95% of the screen over a normal
// incumbent. Both round-4 skeptics took that apart from opposite ends and agreed. It is a PERMANENT
// one-way refusal for a user who never maximizes (nothing can ever produce the screen-filling
// incumbent that switches it off — "a guard whose escape condition can only be produced by the guard
// being off"), and it is trivially disarmed for a user who does (one maximized incumbent and every
// clamp latches again). Wrong in both directions, from the same mistake: SIZE cannot answer a
// question about ORIGIN.
//
// The question actually being asked is "did WE do this?", and only the code that did it knows. So
// every programmatic `set_size`/`set_position` now RECORDS what it asked for, and an incoming
// Moved/Resized matching a live expectation is ABSORBED — never latched, expectation consumed.
// Everything else is the user or the window manager, and latches UNCONDITIONALLY: a genuine clamp
// therefore lands in the latch as an honest fact about the window's real size, which is exactly what
// B1.5's shrink-to-fit adoption wants it to be.
//
// N4 WINDOWS CAUTION (binding): `LatchGate` / `latch_gate_advance` / the Deny branch's
// `arm_latch_suppress` are SHARED code with pinned Windows semantics. This layer sits IN FRONT of
// them and is macOS-only — off macOS `absorb_self_placement` is a compile-time `false`, so the
// Windows latch reaches `latch_gate_advance` exactly as it did in v0.8.66, Deny branch included.

/// What asked for a programmatic placement — named, so the "achieved" line can say which request
/// landed rather than just that something did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))] // consumed by the Mac-gated absorb arm + tests
pub(crate) enum PlaceWhy {
    /// The pre-show boot restore of the saved rect (position + size).
    BootRestore,
    /// The post-show size re-assert once the real scale factor exists.
    PostShowReassert,
    /// The post-show "saved rect is off every live monitor" default re-placement.
    OffMonitorReplace,
}
#[cfg(any(target_os = "macos", test))]
impl PlaceWhy {
    #[cfg(target_os = "macos")]
    pub(crate) fn label(self) -> &'static str {
        match self {
            PlaceWhy::BootRestore => "boot restore",
            PlaceWhy::PostShowReassert => "post-show re-assert",
            PlaceWhy::OffMonitorReplace => "off-monitor re-place",
        }
    }
}

/// ONE placement this app asked the window manager for and has not yet seen arrive. `pos`/`size` are
/// `None` for the half the request never named (a `set_size` says nothing about where the window
/// will be, and the WM is free to choose) — an expectation is matched on the halves it DID name.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) struct PendingPlace {
    pub(crate) pos: Option<(i32, i32)>,
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) why: PlaceWhy,
    pub(crate) at_ms: u64,
}

/// How long an expectation may keep absorbing before it is assumed never to have landed. Long enough
/// to cover a boot restore's settle (the post-show validator runs at 800 ms), short enough that a
/// request the OS silently dropped cannot swallow a user's drag for the rest of the session — the
/// failure mode of an expectation set with no expiry, and the reason this constant exists.
#[cfg(any(target_os = "macos", test))]
pub(crate) const SELF_PLACE_TTL_MS: u64 = 2500;

/// Does `rect` satisfy `p`? Per named half: a size-only expectation is matched by its SIZE alone,
/// a position-only one by its POSITION alone, and one that named both must match both. An
/// expectation naming NEITHER half matches nothing (it could otherwise absorb every event).
/// Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn place_matches(p: &PendingPlace, rect: (i32, i32, u32, u32), tol: i32) -> bool {
    if p.pos.is_none() && p.size.is_none() {
        return false;
    }
    let pos_ok = p
        .pos
        .is_none_or(|(x, y)| (x - rect.0).abs() <= tol && (y - rect.1).abs() <= tol);
    let size_ok = p.size.is_none_or(|(w, h)| {
        (i64::from(w) - i64::from(rect.2)).unsigned_abs() as i32 <= tol
            && (i64::from(h) - i64::from(rect.3)).unsigned_abs() as i32 <= tol
    });
    pos_ok && size_ok
}

/// Drop expired expectations, then CONSUME the first one `rect` satisfies. `Some(why)` = this event
/// was our own placement arriving (absorb it); `None` = the user or the window manager (latch it).
/// Pure — the live set is a caller-owned `Vec` — so the whole decision is unit-testable on the
/// Windows host that cannot run a single line of the AppKit side.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn place_absorb(
    pending: &mut Vec<PendingPlace>,
    rect: (i32, i32, u32, u32),
    tol: i32,
    now_ms: u64,
) -> Option<PlaceWhy> {
    pending.retain(|p| now_ms.saturating_sub(p.at_ms) <= SELF_PLACE_TTL_MS);
    let i = pending.iter().position(|p| place_matches(p, rect, tol))?;
    Some(pending.remove(i).why)
}

/// The live expectation set (process-global, UI-thread only in practice — the `WIN_GEOM`/`LATCH_GATE`
/// pattern, so no boot-scoped handle has to be threaded from the restore site to the winit hook).
#[cfg(any(target_os = "macos", test))]
static SELF_PLACE: Mutex<Vec<PendingPlace>> = Mutex::new(Vec::new());

/// Record what a programmatic placement just asked for. Called IMMEDIATELY BEFORE the `set_size` /
/// `set_position` it describes — never after (C8b: the off-monitor branch used to mutate first, and
/// an event that arrived in the gap was then indistinguishable from a user move).
#[cfg(any(target_os = "macos", test))] // callers are the Mac-gated restore arms
pub(crate) fn expect_self_placement(
    pos: Option<(i32, i32)>,
    size: Option<(u32, u32)>,
    why: PlaceWhy,
) {
    SELF_PLACE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(PendingPlace { pos, size, why, at_ms: now_ms() });
}

/// The shared latch-hook clause, in front of the shared gate. On macOS: was this rect OURS? — and if
/// it was, say so ONCE per expectation, which is also B1.5's "achieved" half (the "requested" half is
/// logged where the request is made; C9 proved the synchronous read after `request_inner_size` is
/// always the PRE-resize size on winit/macOS, so the only honest source for what LANDED is the event
/// that reports it). Off macOS this is a compile-time `false`: the Windows latch falls straight
/// through to `latch_gate_advance` with its v0.8.66 semantics and codegen intact.
pub(crate) fn absorb_self_placement(rect: (i32, i32, u32, u32), tol: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut g = SELF_PLACE.lock().unwrap_or_else(|e| e.into_inner());
        match place_absorb(&mut g, rect, tol, now_ms()) {
            Some(why) => {
                drop(g);
                log_event(&format!(
                    "window: {} achieved {}x{} at {},{} (our own placement — not latched)",
                    why.label(),
                    rect.2,
                    rect.3,
                    rect.0,
                    rect.1
                ));
                true
            }
            None => false,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (rect, tol);
        false
    }
}

// ───────── v0.9.60 (WAVE 2 / findings "ISSUE 2 — THE ENERGY EVIDENCE LIST"): idle cost ─────────
// The round-4 tester measured 1836 energy units over 12 hours, and the renderer was CLEARED: at
// idle Falcon's cost is CPU WAKEUPS, not frames. Two of the confirmed contributors are per-tick
// macOS-only work (item 2), one is the pool's timed park (item 3), one is the adapter power
// preference (item 5). The decidable parts live here as pure fns so they can be tested — and
// falsified — on the Windows host that cannot run any of them.

/// v0.9.60 (W2-2 / energy item 2b): how often the tick may ask AppKit whether the window is in
/// native fullscreen. `app.window().with_winit_window(|w| w.fullscreen().is_some())` ran on EVERY
/// 16 ms tick — 62.5 AppKit round-trips a second to answer a question that changes when the user
/// presses a key or swipes a Space.
#[cfg(any(target_os = "macos", test))]
pub(crate) const FS_POLL_MS: u64 = 250;

/// Is a native-fullscreen poll due? 4 Hz normally — but UNCONDITIONALLY while a Spaces transition
/// is in flight, because that latch is what the poll is FOR: it clears when the OS reaches the
/// requested state, and a 1.5 s safety timeout sits behind it. Sampling a live transition at 4 Hz
/// would make the F key feel a quarter-second sloppier for a saving that is zero (transitions last
/// under a second and are rare); sampling an IDLE app at 4 Hz costs 4 round-trips a second instead
/// of 62.5. Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))] // caller is the Mac-gated tick arm
pub(crate) fn fs_poll_due(since_last_ms: u64, transition_armed: bool) -> bool {
    transition_armed || since_last_ms >= FS_POLL_MS
}

/// v0.9.21 (item 4): the boot geometry-restore decision. On Windows the pre-show monitor list is
/// always available (winit or the GetSystemMetrics virtual-screen fallback), so an empty list stays
/// a conservative DENY. On macOS NOTHING can enumerate monitors pre-show (winit's window doesn't
/// exist yet and there is no GetSystemMetrics analogue), so an empty list would deny EVERY restore —
/// instead the saved rect is TRUSTED (AppKit constrains grossly-offscreen windows) behind the same
/// w/h sanity gate, and the caller arms a POST-SHOW validation that re-runs `saved_rect_usable`
/// with the real winit monitor list once it exists. Pure; unit-tested on every OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestoreDecision {
    /// The rect passed the live-monitor check — apply it (the Windows path).
    Apply,
    /// macOS pre-show: no monitors enumerable — apply the (sane) rect and validate post-show.
    ApplyUnvalidated,
    /// Corrupt/off-screen/unverifiable — default placement.
    Deny,
}
pub(crate) fn restore_decision(
    is_mac: bool,
    monitors: &[(i32, i32, u32, u32)],
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> RestoreDecision {
    if !saved_rect_sane(w, h) {
        return RestoreDecision::Deny;
    }
    if monitors.is_empty() {
        return if is_mac { RestoreDecision::ApplyUnvalidated } else { RestoreDecision::Deny };
    }
    if saved_rect_usable(x, y, w, h, monitors) {
        RestoreDecision::Apply
    } else {
        RestoreDecision::Deny
    }
}

// ───────────────────────── v0.9.21 platform-neutral cores for the Mac round ─────────────────────────
// The Mac-gated arms below (IME diagnostic, traffic-light centering) are compiler-blind on this
// Windows host (cargo check never compiles cfg(macos) bodies and NEVER compiles their cfg-test
// code), so every DECISION lives here as a pure fn with Windows-runnable tests; the Mac arms only
// do the FFI plumbing around them.

/// v0.9.21 (item 1, IME diagnostic): is a winit `KeyCode`'s Debug name a plain printable class
/// (letters/digits) — the keys a composing IME (Pinyin etc.) swallows, so a KeyboardInput carrying
/// NO text on one of these is evidence of text starvation? String-typed (the caller formats the
/// KeyCode with `{:?}`: `KeyA`…`KeyZ`, `Digit0`…`Digit9`) so the classifier + tests run everywhere.
#[cfg(any(target_os = "macos", test))] // runtime caller is the Mac-gated winit arm
pub(crate) fn printable_physical_key(debug_name: &str) -> bool {
    if let Some(rest) = debug_name.strip_prefix("Key") {
        return rest.len() == 1 && rest.chars().all(|c| c.is_ascii_uppercase());
    }
    if let Some(rest) = debug_name.strip_prefix("Digit") {
        return rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

/// v0.9.21 (item 1): the ime-starved log throttle — the FIRST starved key logs immediately, then at
/// most ONE summary line per 10 s covering everything since (never spams the tester's log during a
/// typing burst). `on_starved_key` returns `Some(count)` when a line should be emitted; `count` is
/// the number of starved keys it covers (1 = the immediate first line).
#[cfg(any(target_os = "macos", test))] // runtime caller is the Mac-gated winit arm
pub(crate) struct ImeStarveThrottle {
    last_log_ms: Option<u64>,
    pending: u64,
}
#[cfg(any(target_os = "macos", test))]
pub(crate) const IME_STARVE_WINDOW_MS: u64 = 10_000;
#[cfg(any(target_os = "macos", test))]
impl ImeStarveThrottle {
    pub(crate) const fn new() -> Self {
        Self { last_log_ms: None, pending: 0 }
    }
    pub(crate) fn on_starved_key(&mut self, now_ms: u64) -> Option<u64> {
        self.pending += 1;
        let due = match self.last_log_ms {
            None => true, // first occurrence of the whole session logs immediately
            Some(t) => now_ms.saturating_sub(t) >= IME_STARVE_WINDOW_MS,
        };
        if due {
            self.last_log_ms = Some(now_ms);
            let n = self.pending;
            self.pending = 0;
            Some(n)
        } else {
            None
        }
    }
}

/// v0.9.21 (item 1, addendum): a mirror of winit's `set_ime_allowed` state. The ime-starvation
/// diagnostic reads it to tell a DELIBERATELY IME-on text field (wtin/pin CJK composition, where
/// a KeyboardInput carrying no text is legitimate) from a genuinely starved cull key — WITHOUT the
/// mirror it fired on every composed key inside those fields, destroying the line's evidentiary
/// value. Written at every `set_ime_allowed` call site (the post-show opt-out + the `on_set_ime`
/// focus observer). macOS is the only platform that toggles winit IME, but the flag + accessors
/// compile everywhere (dead-code-allowed off macOS) so the diagnostic gate needs no cfg fork.
#[cfg(target_os = "macos")]
static IME_ALLOWED: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "macos")] // written by the Mac-gated set_ime call sites
pub(crate) fn set_ime_allowed_flag(allowed: bool) {
    IME_ALLOWED.store(allowed, Ordering::Relaxed);
}
#[cfg(target_os = "macos")] // read by the Mac-gated starvation diagnostic
pub(crate) fn ime_allowed() -> bool {
    IME_ALLOWED.load(Ordering::Relaxed)
}

/// v0.9.21 (item 3, traffic lights): the desired BOTTOM edge of a title-bar button in WINDOW BASE
/// coordinates (origin bottom-left, y up): vertically centered in the top `bar_h` points of a
/// `win_h`-point window. Pure; the Mac arm feeds it into `convertPoint:fromView:` so AppKit owns
/// every flipped/offset subtlety of the button's actual superview.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar
pub(crate) fn traffic_light_window_y(win_h: f64, bar_h: f64, button_h: f64) -> f64 {
    win_h - bar_h + (bar_h - button_h) / 2.0
}
/// The frame-origin y for that converted bottom edge in the button's superview space: a FLIPPED
/// superview (y down from the top — AppKit's theme frame is flipped) puts frame.origin at the TOP
/// edge, so the bottom-edge point maps to `p.y - h`; an unflipped one puts it at the bottom edge.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar
pub(crate) fn traffic_light_origin_y(converted_bottom_y: f64, button_h: f64, flipped: bool) -> f64 {
    if flipped {
        converted_bottom_y - button_h
    } else {
        converted_bottom_y
    }
}

/// v0.9.59 (round-4 item S3 / findings §C-1): the breathing gap between the traffic-light cluster's
/// right edge and the first Falcon title-bar chip. It is the SAME 8 pt the 80 px
/// `titlebar_leading_inset` was built from (main.rs: "the standard lights end ≈72px from the left
/// edge; +8px = the bar chips' Theme.space-2 breathing gap"), so the clamp below and the .slint
/// inset stay one arithmetic.
#[cfg(any(target_os = "macos", test))] // runtime consumer is mac_titlebar
pub(crate) const TRAFFIC_LIGHT_GAP_PT: f64 = 8.0;

/// v0.9.59 (OWNER RULING 08-02, superseding the round spec's equalize-with-the-vertical-padding
/// default): the target LEFT INSET OF THE CLOSE BUTTON'S CENTRE — the macOS standard, which the
/// findings doc's §C-1 [VD] states as "the macOS-standard ~20 pt button-centre". The owner: "try the
/// macOS standard ~20pt in the next version and see how it works."
/// NOTE the metric is the button's CENTRE, not its frame origin: with AppKit's 14-pt-wide buttons
/// the frame origin lands at 20 − 7 = 13 pt. Reading it as the ORIGIN would need ~27 pt of cluster
/// travel, which the 80 px `titlebar-leading-inset` cannot give (see the clamp below) — flagged for
/// the owner rather than silently forcing.
#[cfg(any(target_os = "macos", test))] // runtime consumer is mac_titlebar
pub(crate) const TRAFFIC_LIGHT_TARGET_CENTRE_PT: f64 = 20.0;

/// v0.9.59 (round-4 item S3 / findings §C-1): the ONE horizontal delta the traffic-light cluster is
/// shifted by. v0.9.21 centred the cluster VERTICALLY only ("keeping AppKit's horizontal spacing (x
/// untouched)"), so a 44-pt bar gave ~14-16 pt of vertical padding against AppKit's ~7 pt left inset
/// — unequal by construction, which is exactly what the tester saw.
///
/// TARGET (OWNER RULING 08-02): the close button's CENTRE sits `target_centre` pt from the window's
/// left edge — the macOS standard. ONE delta for all three buttons, so AppKit's own inter-button
/// spacing is preserved rather than re-derived.
///
/// CLAMPED so the cluster can never slide under Falcon's own chips: the shifted cluster's right edge
/// plus `gap` must stay within `leading_inset` (the LIVE `titlebar-leading-inset` property the
/// .slint layout reserves — one source, so a future inset change moves this clamp with it), and the
/// close button's left edge can never go negative. A cluster that already fills the inset therefore
/// stays put (dx = 0) rather than colliding — the honest degradation, logged by the caller.
/// Pure → unit-tested on any platform; the objc frame reads around it are compile-gated only.
///
/// v0.9.68 (P5(1)): the clamp's INPUT is [`traffic_light_want_dx`], so the achieved-geometry line
/// can say `clamped=yes|no` from the two numbers rather than from a second copy of the arithmetic.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar
pub(crate) fn traffic_light_dx(
    close_x: f64,
    close_w: f64,
    cluster_right: f64,
    target_centre: f64,
    leading_inset: f64,
    gap: f64,
) -> f64 {
    if ![close_x, close_w, cluster_right, target_centre, leading_inset, gap]
        .iter()
        .all(|v| v.is_finite())
        || close_w <= 0.0
        || target_centre <= 0.0
    {
        return 0.0; // a garbage frame read never moves anything
    }
    let want = traffic_light_want_dx(close_x, close_w, target_centre);
    // The most we may move RIGHT before the cluster + its gap eat into the chip zone. Never
    // negative: a cluster already at/over the inset is left where AppKit put it, not dragged left.
    let hi = ((leading_inset - gap) - cluster_right).max(0.0);
    // The most we may move LEFT: onto (never past) the window's left edge.
    let lo = (-close_x).min(hi);
    want.clamp(lo, hi)
}

/// v0.9.68 (P5(1)): the UNCLAMPED delta — what OWNER RULING 08-02's 20-pt target asks for, before
/// the chip zone gets a say. [`traffic_light_dx`] is one of its two callers; the other is the
/// achieved-geometry log line, which reports `clamped=yes|no` as the FACT `dx != want`. Extracting
/// it is what stops that line from being a second copy of the same arithmetic — a copy that would
/// drift out of step with the real one and then lie about the silently-zeroing clamp, which is
/// mechanism 1 of the four the line exists to separate.
///
/// Its degenerate-input guard is deliberately the same shape as `traffic_light_dx`'s (and a strict
/// subset of it), so `want == dx == 0.0` on garbage and `clamped` reads `no` rather than blaming a
/// clamp for a NaN frame read.
#[cfg(any(target_os = "macos", test))] // runtime callers are mac_titlebar + the clamp above
pub(crate) fn traffic_light_want_dx(close_x: f64, close_w: f64, target_centre: f64) -> f64 {
    if ![close_x, close_w, target_centre].iter().all(|v| v.is_finite())
        || close_w <= 0.0
        || target_centre <= 0.0
    {
        return 0.0;
    }
    (target_centre - close_w / 2.0).max(0.0) - close_x
}

/// v0.9.65 (mac fullscreen chrome — OWNER RULING 08-06, from tester round 5): WHERE the macOS
/// window-control cluster is PARENTED, and whether it is visible. The whole decision lives here as a
/// pure function of the two live facts, so the objc arm below is plumbing only.
///
/// THE DEFECT. In native fullscreen AppKit takes the window's title bar AWAY from the window and
/// re-hosts it in an auto-revealing strip of its own (the `NSTitlebarContainerView`, moved into the
/// system's fullscreen toolbar window). The three standard buttons go with it — so a top-edge hover
/// in fullscreen drops a BARE SYSTEM BAND carrying Falcon's traffic lights above Falcon's own
/// designed 44 px bar, which is left with an empty leading inset where its window controls used to
/// be. That band is the owner's report, and it is outside the app's designed UI.
///
/// THE FIX SHAPE. Falcon ADOPTS the three real buttons into its own content view for the duration of
/// the fullscreen, so they ride the app's own bar exactly as they do windowed — the SAME objects, and
/// the SAME `center` geometry, which needs no change because it converts through whatever superview
/// a button currently has. AppKit's strip is then left with nothing of ours to show. They stay the
/// real close/miniaturize/zoom buttons throughout: nothing is drawn, nothing is re-implemented, and
/// "the properly designed mac window controls" the ruling names are the ones that were always there.
///
/// WHY NOT THE ALTERNATIVES, recorded because both are defensible:
///   * SIMPLE FULLSCREEN (`WindowExtMacOS::set_simple_fullscreen`) sidesteps AppKit's strip entirely
///     — and it breaks B-R5-2 (v0.9.63, e7b3568): `mac_f_key_intent` and `immersive_fs_transition`
///     both decide from `window.fullscreen().is_some()`, which simple fullscreen never sets, so F
///     would stop being "the fullscreen toggle, whoever started the fullscreen". It also re-opens
///     the simple-vs-native state matrix v0.9.10 deliberately closed, and it does nothing at all for
///     the GREEN BUTTON — which is the state the owner's screenshot shows.
///   * STYLEMASK SURGERY (dropping `.titled` while fullscreen) is what would actually delete the
///     strip, and it is not ours to hold: Slint's winit backend re-asserts `set_decorations(!no_frame)`
///     on every window-property pass (winitwindowadapter.rs:1311, quoted by `mac_titlebar_window_attributes`),
///     so the mask would be fought continuously — and a titled-ness we lose mid-fullscreen is a window
///     that may not come back.
///
/// THE HONEST LIMIT, stated here so no call site over-claims: adopting the cluster stops the DOTS
/// reaching AppKit's strip and puts them in the app's own bar. Whether AppKit still slides an EMPTY
/// band down on a top hover is a system behaviour no public API turns off (a natively fullscreen
/// `NSWindow` is necessarily `.titled`) — that residual is a tester question, not a claim this makes.
///
/// ── v0.9.69 (OWNER RULING §8b, 2026-08-09): THE DECOUPLED MODEL, and why `HeldHidden` is gone ────
/// The honest limit above was answered by the tester and then RULED ON. The residual band cannot be
/// deleted, so the owner stopped trying to make one fullscreen serve two purposes and split them:
///   * OS FULLSCREEN WITHOUT IMMERSIVE **is the MAXIMIZE workspace** — Falcon's full chrome
///     permanently visible, every title-bar button live, the lights in Falcon's own bar. The band is
///     NEUTRALIZED there, because a system strip carrying a second copy of the window controls over a
///     bar that already shows them is chrome doubled.
///   * TRUE IMMERSIVE (which on mac always rides native fullscreen — `immersive_fs_transition`: a
///     titled window cannot overlap the menu bar) **uses the STANDARD macOS SYSTEM STRIP.** The band
///     is released to stock and the lights are handed HOME into its container, so a top hover gives
///     the user exactly what every other fullscreen mac app gives them. Falcon's own fullscreen
///     top-edge bar reveal is RETIRED (the corner reveals are untouched).
///     So there is no longer any state in which Falcon holds a HIDDEN window control, and the variant
///     that existed to describe one is deleted rather than left unreachable: `hidden()` was the one write
///     in this module that outlived our ownership of the object (symptom S2 — AppKit re-hosting a button
///     we had hidden), and an L43-class landmine is safest when the state it needs cannot be spelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MacClusterPosture {
    /// AppKit's own chrome owns the cluster and Falcon asserts nothing about its visibility. Two
    /// states share this arm and they are the same instruction — "not ours":
    ///   * A NORMAL WINDOW. Byte-identical to v0.9.64; the cluster sits in the window's title bar and
    ///     `center` places it in Falcon's 44 pt bar.
    ///   * v0.9.69 (§8b): NATIVE FULLSCREEN WITH THE CHROME DOWN (immersive). The cluster goes HOME
    ///     into the stashed titlebar container — which AppKit has re-hosted into its own fullscreen
    ///     band — so the standard system strip carries the real window controls the stock way. That
    ///     hand-back is the v0.9.68 T1 arm, unchanged and now the immersive steady state rather than
    ///     a fallback; `mac_cluster_placement` is what stops us also trying to lay them out there.
    Released,
    /// NATIVE FULLSCREEN, Falcon's chrome UP (the green button / ⌃⌘F / Mission Control / F from a
    /// windowed photo-less screen): hold the cluster in the content view and show it, so the app's
    /// own bar carries its window controls. This is the owner's MAXIMIZE workspace.
    Held,
}

#[cfg(any(target_os = "macos", test))]
impl MacClusterPosture {
    /// Does the cluster belong to Falcon's content view in this posture?
    pub(crate) fn holds(self) -> bool {
        matches!(self, Self::Held)
    }
    /// The greppable name for the change-only log line.
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Released => "released to AppKit (windowed, or the stock fullscreen strip)",
            // v0.9.69 TAIL-2 (U6b): the tag says WHOSE the cluster is, and nothing about the chrome.
            // It used to read "held in the app bar (fullscreen, chrome up)", which is a second fact
            // and one this value cannot vouch for: `mac_posture_after_restore` can return `Held` on
            // an IMMERSIVE pass — chrome down, no bar on screen — to keep the lights out of a band it
            // could not un-silence. The chrome fact is already on the same log line, in `immersive=`,
            // which is where a thing that is read live belongs; the `HELD-BACK` token says why.
            Self::Held => "held in Falcon's own views (fullscreen)",
        }
    }
}

/// v0.9.65: the posture table. `os_fullscreen` is read LIVE off the window's own styleMask on every
/// pass (never latched by us), so the posture is a FUNCTION of the OS's answer rather than a memory
/// of how the fullscreen started.
///
/// L43 (live-but-irreversible latches) — THE DEMOTION EDGES, enumerated: the green button, F (both
/// the immersive exit and the B-R5-2 "leave the foreign fullscreen" arm), ⌃⌘F, Mission Control /
/// a Spaces swipe, and the window simply being restored by anything else. EVERY one of them arrives
/// here as `os_fullscreen == false`, whatever the immersive flag says, and every one of them maps to
/// `Released` — the cluster goes back to AppKit's title bar and is un-hidden unconditionally. There
/// is no state of ours that can survive leaving fullscreen, because there is no state of ours: the
/// applier re-derives this on every `Resized` (which every one of those edges produces) and on the
/// immersive edges that make no OS transition at all.
///
/// NOTE `(false, true)` — immersive WITHOUT an OS fullscreen — is `Released` for two reasons that
/// now agree. It is the async gap between `set_fullscreen` and the Spaces transition, plus the
/// `no current monitor` early-out in `immersive_enter`; asserting nothing there keeps the blast
/// radius inside fullscreen, and the transition's own `Resized` completes the posture a moment
/// later. Since v0.9.69 it is also what immersive means everywhere: not ours.
///
/// ── v0.9.69 (OWNER RULING §8b): `revealed`, THE THIRD INPUT, IS GONE ─────────────────────────────
/// v0.9.67 added a third term because immersive fullscreen had no way at all to show Falcon's bar,
/// so the adopted cluster was hidden with nothing to bring it back short of leaving fullscreen; the
/// top-edge hover reveal was the way out, and `revealed` was that state arriving here. The ruling
/// retires the whole reveal on mac: immersive hands the cluster back to the system strip, which IS
/// the way out, and it is the one every other mac app already teaches. With the reveal gone the
/// term is structurally `false` on every call, and a decorative input that no row can distinguish is
/// exactly what this file's tests exist to refuse — so the parameter goes with the feature. The
/// tester-visible consequence of the same deletion is in the tick: `step_mac_bar_reveal` and the
/// stage's `top-hot` zone are removed, and with them the state the owner reported as the click
/// defect (a bar visible over a photograph with every Falcon control inert, because every input gate
/// inside the bar reads `!immersive`).
///
/// ══ v0.9.69 L43 REVIEW (§8b, MANDATORY): THE WHOLE STATE SPACE, WALKED ═══════════════════════════
/// The two rules the ruling sets: **the window controls must EXIST somewhere in every reachable
/// state**, and **no transition may leave both a neutralized band AND a cluster the user cannot
/// see.** The space is (os_fs × immersive × photo-on-screen × band-state). `photo-on-screen` turns
/// out not to be a dimension of THIS table at all — it selects which F ARM runs
/// (`mac_plain_fullscreen_arm`, main.rs) and therefore which of the two columns below the user
/// lands in — so it is walked as the two entry routes rather than as a third axis.
///
/// THE FOUR STATES, and where the lights are in each:
///   S1 WINDOWED (os_fs 0). Posture `Released`, band untouched (`mac_band_action`'s `(false,…)` row
///      restores anything held and zeroes the miss counter). LIGHTS: AppKit's own title bar, placed
///      into Falcon's 44 pt bar by `center` (`mac_cluster_placement(false, Released) == true`).
///   S2 FULLSCREEN, CHROME UP (os_fs 1, immersive 0) — the MAXIMIZE workspace, reached by the green
///      button, ⌃⌘F, Mission Control, a Spaces swipe, or F on a photo-less screen. Posture `Held`,
///      band NEUTRALIZED. LIGHTS: adopted into our content view, `setHidden:NO`, centred in our bar.
///   S3 FULLSCREEN, IMMERSIVE (os_fs 1, immersive 1) — F over a photograph. Posture `Released`, band
///      STOCK. LIGHTS: handed home into the stashed titlebar container, which AppKit hosts in its
///      own fullscreen band — i.e. exactly where every other mac app puts them.
///   S4 IMMERSIVE WITHOUT os_fs — the async Spaces gap, ≤ one transition long. Posture `Released`,
///      band untouched. LIGHTS: still AppKit's, in the title bar. Resolves into S3 or S1.
/// No state hides a light: `HeldHidden` is deleted, and every arm of `apply_posture_inner` now
/// writes `setHidden:NO` unconditionally — the holding arm because `Held` is the chrome-UP posture,
/// the released arm because it always did.
///
/// THE TRANSITIONS, and the ORDER inside the one pass that carries each:
///   S1→S2 / S1→S3: the styleMask flips, `Resized` and `DidEnterFullScreen` both run the pass. Into
///      S2 the band is identified and silenced — chains (2)/(3) bootstrap on the first pass (the
///      stash is empty; the windowed arm emptied it) and chain (1) sustains from the second, so the
///      neutralization lands within one 250 ms `fs_poll` of AppKit building the band. Until it does,
///      `Absent` keeps the PRIMARY posture (fix tail T2) — lights in our bar, band still stock: a
///      brief doubling, never a disappearance. Into S3 nothing is adopted at all.
///   S2→S3 — and v0.9.69's first cut got its NAME wrong, which is worth recording because the walk
///      is a proof and a proof over an unreachable path proves nothing. It said "F pressed inside a
///      green-button fullscreen". That is not S2→S3: in S2 `immersive` is false and the window IS
///      fullscreen, so `mac_f_key_intent(false, true)` is `LeaveForeign` and F **exits to S1** —
///      B-R5-2's whole ruling. The reachable route is narrower: `mac_f_key_intent` reads the
///      TICK-CACHED `mac_os_fullscreen`, refreshed on the 250 ms `fs_poll`, so for up to one poll
///      after an externally-started fullscreen (green button, ⌃⌘F, a Spaces swipe) the cache still
///      says windowed. F in that window is scored `Enter`, `immersive_enter` runs, and
///      `immersive_fs_transition` returns `FsAction::None` — the fullscreen is already standing and
///      is not ours — so the chrome goes down inside it with no OS transition at all, and
///      `immersive_enter`'s own posture pass is the edge. That is the whole of S2→S3.
///      ITS ORDER IS STILL WHAT THE PROOF NEEDS, and the order is a property of the pass rather than
///      of the route: `mac_band_action` returns `Restore` for `(true, Released, …)`, so
///      `restore_band` runs BEFORE the button loop — the container the lights are about to be handed
///      into is functional stock chrome by the time they arrive. Then the loop's released arm
///      un-hides each button, restores its home frame (tail T2) and hands it back with
///      `sup_ok = attached` (the v0.9.68 T1 fullscreen rule). Both halves of the forbidden pair are
///      therefore impossible in the same pass: the band is stock and the cluster is visible.
///      TAIL-2 (U3): the stale-cache window is the ONE route, and this paragraph briefly claimed a
///      second — "a folder opened while in S2, then F". There is no such route, for the reason the
///      paragraph itself gives two sentences earlier: opening a folder changes neither `immersive`
///      (false) nor the cache (true by then), so that F is `LeaveForeign` and EXITS to S1. Correcting
///      it rather than deleting it, because a walk that quietly drops a route it once asserted is
///      indistinguishable from one that never checked.
///   S3→S2: symmetrically, F in S3 is `Exit`, and `immersive_fs_transition(false, true, owns=false)`
///      is `(None, false)` — a fullscreen Falcon does not own stays standing while the chrome comes
///      back up. So this is reachable exactly when the S3 was entered over a foreign fullscreen,
///      which is the route above. The band is then looked for and silenced again, and the stash is
///      empty on that first pass — so it bootstraps through chains (2)/(3) exactly like a fresh
///      enter, ≤250 ms. During that window the lights are ALREADY ours and visible in our bar; the
///      residue is the strip the tester has already reported as a one-off flash, not a missing
///      control.
///   S2→S1 / S3→S1 (any exit — green button, F, ⌃⌘F, Mission Control, Spaces, an external restore):
///      all arrive as `os_fullscreen == false`, all map to `Released`, all restore the band and all
///      un-hide. `mac_band_action`'s `(false,…)` row also zeroes `BAND_MISSES`, so a fullscreen
///      cannot bequeath a grudge to the next one (L43(b), unchanged).
///
/// THE HYSTERESIS ACROSS THE IMMERSIVE BOUNDARY, checked because it is the one counter that could
/// flap: `BAND_MISSES` can only RISE on `(true, holds, FoundUnneutralizable)`, which is S2 alone.
/// Entering S3 hits `(true, false, _)` and zeroes it; leaving fullscreen zeroes it. So an immersive
/// toggle can never accumulate misses, and a demotion can never be inherited across one — every
/// S2 arrives at the primary arm with a clean count and spends two consecutive 250 ms failures
/// before it will take the §6b fallback.
///
/// ══ THE RESIDUES, STATED WITHOUT THE ROUND'S OPTIMISM (v0.9.69 TAIL, T5f) ════════════════════════
/// The round's own commit message says the maximize workspace has "every title-bar button live".
/// That is a claim about the PRIMARY ARM, and it is true of it: with the band identified and
/// neutralized, nothing sits above Falcon's bar and every `hit:` gate inside it reads `!immersive`,
/// which is false there. It is NOT a claim about every second of every fullscreen, and two states
/// break it. Neither is a stranding — the lights exist and work in both — and both are candidate
/// readings of the 7b report the owner filed, not hypotheticals about some future build:
///
///   (1) THE §6b DEMOTION. If the band in S2 is positively identified and refuses to read back
///       twice running, the fallback fires: the lights go home and AppKit's band, restored to full
///       function, hosts them. That band then covers Falcon's own bar, so the maximize workspace's
///       Slint buttons are dead for as long as it stands. Re-derived per pass, promote-on-success
///       immediate, and the log names it `DEMOTED (§6b …)`.
///   (2) THE ENTRY RACE, which is not bounded by two passes but by the fullscreen ANIMATION.
///       `band_geometry_ok` measures the candidate against OUR window's frame — same width, same
///       left edge, top at or above ours — and during the ~1 s Spaces transition neither frame is
///       at its final value, so the gate fails and the state is `Absent`. `Absent` correctly keeps
///       the primary posture (the v0.9.68 T2 rule), which means the adopted lights are in our bar
///       from the first pass — while AppKit's band is still LIVE above them. For that second, a
///       click on Settings or Review lands in the band. Every fullscreen entry pays it.
///
///   (3) A PERMANENTLY FAILING BAND RESTORE — and this one the TAIL itself introduced, which is why
///       it is named here rather than left for the next reader to find. `mac_posture_after_restore`
///       keeps the cluster whenever a restore fails on a fullscreen-Released pass, and its own doc
///       says "the lights ride our content view over the photograph until the retry lands". That
///       sentence presupposes landing. If the band never comes back — a rebuilt object we cannot
///       reach, an AppKit build where the write does not take — the condition is re-derived to the
///       same answer on every 250 ms pass, and the lights sit in the top 44 pt over the photograph
///       for the whole of that immersive fullscreen. It is deliberately the better of the two states
///       §8b ranks (visible and clickable in the wrong place beats sealed inside an invisible
///       window), it is bounded by leaving fullscreen, and it is not silent: `HELD-BACK` rides the
///       `band=` token for exactly as long as it lasts. It is still a residue, and "until the retry
///       lands" is not a promise this code can make.
///
/// The 7b report — lights working, the rest of the bar visible and not clickable — is consistent
/// with (1) and (2) as well as with the retired immersive reveal this round deleted. The reveal
/// is the mechanism that matches it in a steady state rather than for a second, which is why it is
/// named as the diagnosis; the others are named here so nobody reads that as a proof.
/// NO CODE CHANGE for (2) in this round, by instruction: widening the identification (dropping or
/// loosening the geometry gate during a transition) trades a bounded cosmetic race for an unbounded
/// wrong-window write, and that trade wants the runtime evidence the owner may still produce from
/// the 7b log. FIELD-CHECK, not code-check, for all three: `DEMOTED (§6b …)`, the timing of the
/// first `neutralized(via …)` line after a fullscreen enter, and a `HELD-BACK` that never clears
/// are the three discriminators in `falcon.log`.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar
pub(crate) fn mac_cluster_posture(os_fullscreen: bool, immersive: bool) -> MacClusterPosture {
    match (os_fullscreen, immersive) {
        (false, _) => MacClusterPosture::Released,
        // THE MAXIMIZE WORKSPACE: our chrome is up, so our bar carries the lights (§8b (1)).
        (true, false) => MacClusterPosture::Held,
        // TRUE IMMERSIVE: the stock system strip carries them (§8b (2)) — hand them home.
        (true, true) => MacClusterPosture::Released,
    }
}

/// v0.9.69 (§8b): DOES THIS PASS LAY THE CLUSTER OUT? — the second consequence of the decoupled
/// model, as a pure row rather than a branch inside the objc frame.
///
/// `center` has always run on every pass, Released included, because windowed it MUST: AppKit puts
/// the cluster at its own ~28 pt-bar position and Falcon's bar is 44 pt, so a windowed Released pass
/// is precisely where the v0.9.21 centering earns its keep.
///
/// Fullscreen-Released is new, and it is the opposite case. There the buttons have gone home into
/// AppKit's fullscreen band — a DIFFERENT WINDOW — and `center`'s v0.9.67 (c) refusal would fire on
/// every pass for the rest of the fullscreen: `center=refused` plus `reposition failed (foreign
/// window …)` printed as the steady state of the design the owner just asked for. That is a log
/// telling the next reader a lie about a mechanism working exactly as ruled. There is also nothing
/// to compute: with the chrome down there is no Falcon bar to centre anything in, and the band's
/// layout is AppKit's own.
///
/// So: place ⇔ the cluster is ours, OR we are windowed. False in exactly one cell — fullscreen with
/// the cluster released — and that cell is reachable by two routes that mean the same thing
/// (immersive, and the §6b demotion), which is why it keys on the effective posture and not on
/// `immersive`. Pure and cfg-free so the table runs on the Windows dev box.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar::center
pub(crate) fn mac_cluster_placement(os_fullscreen: bool, posture: MacClusterPosture) -> bool {
    posture.holds() || !os_fullscreen
}

/// v0.9.69 TAIL, T3 (skeptic A's Y-6): A BAND WE COULD NOT GIVE BACK IS NOT A BAND TO HAND THE
/// LIGHTS INTO.
///
/// `restore_band` writes AppKit's two saved values back and READS THEM BACK, so it can say honestly
/// that a restore failed — and until this tail, saying so was all it did. The pass carried on into
/// the hand-back regardless, which on a fullscreen-Released pass produces precisely the pair §8b
/// forbids: a band that is still `alpha 0` and still `ignoresMouseEvents YES` — invisible and
/// click-through — now holding the ONLY window controls in the process. Nothing would ever look at
/// it again, because the guard had been `take()`n on the way past.
///
/// The rule: while a restore is failing, KEEP the cluster. `Held` in this position is not a claim
/// that the chrome is up — in immersive it plainly is not, and the lights ride our content view
/// over the photograph until the retry lands. It is the lesser of the two states §8b ranks: a
/// cluster the user can see and click in the wrong place beats a cluster sealed inside an invisible
/// window. The band's guard is retained across the same edge (see `restore_band`), so the next 250
/// ms pass retries, and one success hands home normally.
///
/// WINDOWED is deliberately exempt. There the hand-back's destination is the window's own title
/// bar, which is visible and functional whatever the band did, so holding would be pure loss.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar::apply_posture
pub(crate) fn mac_posture_after_restore(
    os_fullscreen: bool,
    posture_req: MacClusterPosture,
    restore_failed: bool,
) -> MacClusterPosture {
    if os_fullscreen && restore_failed && !posture_req.holds() {
        MacClusterPosture::Held
    } else {
        posture_req
    }
}

/// v0.9.69 TAIL, T4 (skeptic B's Y-2): AN ADOPTION THAT DID NOT TAKE IS A BAND MISS.
///
/// The band decision is taken BEFORE the button loop — it has to be, since the neutralization is
/// what makes the adopted cluster the only one on screen. So a pass can silence the band and then
/// fail to adopt (`addSubview:` is a no-op for reasons AppKit owns; the pass re-reads the parent and
/// records `ours == false` honestly). What it recorded, it then ignored: the light stays inside a
/// band that is invisible and click-through, and the tri-state says `Neutralized` — the primary arm,
/// no escalation, nothing counted — until some later pass happens to adopt.
///
/// The fix routes it into the machinery that already exists for exactly this shape of failure. A
/// neutralized band we could not populate is, in consequence, indistinguishable from a band we
/// identified and could not silence — the user cannot reach their window controls either way — so
/// it is scored as [`MacBandState::FoundUnneutralizable`] and the v0.9.68 hysteresis takes it from
/// there: one occurrence is patience, two consecutive ones demote to the §6b stock arm, and one
/// clean pass forgives it all. No new counter, no new threshold, no second policy to keep in step.
///
/// `Absent` is deliberately untouched: with no band neutralized there is nothing sealing the light
/// away, and absence is not failure (the v0.9.68 T2 rule this must not undo).
/// v0.9.69 TAIL-2, U2 (verifier O-2): WHAT THIS PASS HANDS THE NEXT ONE — AN OBSERVATION ONLY.
///
/// The tail shipped this rule as `band_kept && posture.holds() && !all_adopted`, and the extra term
/// is what stopped the escalation it was written to cause. The sequence:
///   pass N   — band silenced, adoption fails → `keeps_band` true, so the carry is RAISED;
///   pass N+1 — the carry turns `Neutralized` into `FoundUnneutralizable`, `mac_band_action` returns
///              `(Restore, 1)`, and `Restore.keeps_band()` is FALSE — so this rule cleared the carry
///              on the very pass its own escalation had produced;
///   pass N+2 — nothing carried, the band reads back clean → `(Neutralize, 0)`, misses reset.
/// 0 → 1 → 0 → 1 for ever: `MAC_BAND_DEMOTE_AFTER` unreachable, the §6b fallback never taken, and
/// the band alternately silenced and restored at the 4 Hz poll while a window control sits sealed
/// inside it. Every cell row passed; the PATH was the defect, which is why its falsifier
/// (`the_adoption_carry_escalates_monotonically_to_the_demote`, in `window_geometry_tests.rs`) is a
/// sequence and not a table.
///
/// THE SPLIT THAT FIXES IT — produce on observation, consume on danger:
///   * RAISING it is a fact about THIS pass and nothing else: we were meant to be holding the
///     cluster (`posture.holds()`) and at least one button is not in our content view. No term about
///     the band, because the band's state is not what this pass observed about the adoption.
///   * CONSUMING it is where the band matters, and that already lives in
///     [`mac_band_state_carry`], which escalates only when the next pass observes `Neutralized` —
///     i.e. only when the un-adopted light is genuinely sealed inside a silenced window. With the
///     band absent or stock, the carry is raised, consumed harmlessly and forgotten.
///     So the escalation is monotonic across consecutive failing passes, and the harmless cases stay
///     harmless. `posture` is the EFFECTIVE posture, so a demoted pass — where the lights are not ours
///     by design — correctly raises nothing.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar::apply_posture
pub(crate) fn mac_adoption_carry(posture: MacClusterPosture, all_adopted: bool) -> bool {
    posture.holds() && !all_adopted
}

#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar::apply_posture
pub(crate) fn mac_band_state_carry(
    observed: MacBandState,
    prev_adoption_incomplete: bool,
) -> MacBandState {
    if prev_adoption_incomplete && matches!(observed, MacBandState::Neutralized) {
        MacBandState::FoundUnneutralizable
    } else {
        observed
    }
}

/// v0.9.68 (§7 P2/P3 — OWNER FALLBACK RULING §6b): what to do about AppKit's residual fullscreen
/// BAND this pass. One value, three arms, and the whole §6b hierarchy lives in `mac_band_action`'s table below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MacBandAction {
    /// Leave AppKit's band exactly as AppKit wants it, and give back anything we changed. This is
    /// every windowed pass and every fullscreen pass where the cluster is not ours to hold.
    Restore,
    /// PRIMARY (§6b): the band was positively identified AND our two writes read back — keep it
    /// neutralized, and Falcon's own bar carries the lights.
    Neutralize,
    /// FALLBACK (§6b, "explicitly second-best"): we are in fullscreen, we WANT the primary, and the
    /// band has now been positively identified and refused to read back neutralized on
    /// [`MAC_BAND_DEMOTE_AFTER`] consecutive passes. Demote the posture to `Released` so AppKit's own
    /// band hosts the real window controls the stock way — one build serving both outcomes, with the
    /// log naming which arm the field took.
    Demote,
}

/// v0.9.68 fix tail (T2, skeptic E's R1/O1/O2): WHAT THE PASS FOUND WHEN IT WENT LOOKING.
///
/// The shipped v0.9.68 asked a `bool`, and that bool conflated the two answers that could not be
/// more different in consequence. Skeptic E's R1 is the proof: the very first pass of every
/// fullscreen runs BEFORE AppKit has built its band (chain (1) reads a stash the windowed `Released`
/// arm has just emptied, so the first pass can only ask chains (2)/(3), and those describe a window
/// that does not exist yet). Under the bool, "not built yet" was scored identically to "found it and
/// could not silence it", so the §6b fallback — the explicitly second-best arm — became the STEADY
/// ENTRY PATH of every fullscreen. Three states, and only the third is a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MacBandState {
    /// Nothing shaped like the band was found this pass — including every pass that never looked
    /// (windowed, or the cluster is not ours). NOT A FAILURE: AppKit creates the band lazily, so
    /// this is the expected first answer of a fullscreen. The posture stays PRIMARY, the P4 4 Hz
    /// rider keeps asking, and the neutralization lands within 250 ms of the band appearing.
    Absent,
    /// Positively identified AND both writes READ BACK off the object. The primary arm's own state.
    Neutralized,
    /// Positively identified — geometry and all — and then the writes did not read back. THIS is the
    /// failure the owner's fallback exists for: a band that is provably there and provably not
    /// silenced is a band still stealing the clicks.
    FoundUnneutralizable,
}

/// v0.9.68 fix tail (T2, skeptic E's O2 — HYSTERESIS): how many CONSECUTIVE `FoundUnneutralizable`
/// passes it takes before the §6b demotion fires. Two, at the 4 Hz P4 cadence, so a single
/// mid-transition oddity costs 250 ms of patience instead of a visible cluster flip.
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAC_BAND_DEMOTE_AFTER: u32 = 2;

#[cfg(any(target_os = "macos", test))]
impl MacBandAction {
    /// Does this arm force the cluster back to AppKit even though the OS says fullscreen?
    pub(crate) fn demotes(self) -> bool {
        matches!(self, Self::Demote)
    }
    /// Should the band stay neutralized after this pass? (Everything else restores.)
    pub(crate) fn keeps_band(self) -> bool {
        matches!(self, Self::Neutralize)
    }
}

/// v0.9.68 (§7 P3): THE SELF-DECIDING DEMOTION, as a pure function of the pass's live facts.
///
/// The owner's §6b ruling authorises a build that implements the PRIMARY (band neutralized +
/// placement parity) and falls back to stock behaviour when the band cannot be handled on this
/// macOS build. Making that a pure function is what makes the choice row-testable instead of a
/// branch buried in an objc frame no test on this box can reach: the applier asks this fn twice per
/// pass — once with `MacBandState::Neutralized` ("if I found it and silenced it, would I keep it
/// that way?", which is how it decides whether to go looking at all) and once with the truth — and
/// then does what it is told.
///
/// [`MacBandState`] is not "we saw a window". `Neutralized` is the AND of the structural
/// identification and the READ-BACK of both writes; `FoundUnneutralizable` is a band we wrote to and
/// could not read back, which is as bad as no fix at all, because the symptom the owner reported
/// (the strip stealing the clicks) survives it. `Absent` is neither — see the type's own doc.
///
/// ── THE COUNTER, AND WHY IT IS NOT A LATCH (L43(b), at the mechanism level this time) ───────────
/// `misses_before` is the caller's count of consecutive `FoundUnneutralizable` passes so far, and
/// the returned count is what the caller must store back — the whole hysteresis is therefore inside
/// this pure fn and row-testable as a SEQUENCE. Every arm but the failing one returns `0`, so the
/// counter is reset by: leaving fullscreen (the `(false, …)` row — every demotion edge in the app
/// lands there), the cluster ceasing to be ours, a band that reads back (promote-on-success is
/// immediate, never hysteretic), and a band that is merely absent. There is no arm that carries a
/// non-zero count forward without re-observing the failure THIS pass, which is exactly what makes
/// the demotion re-derived rather than remembered. The caller keeps no other state.
///
/// ── v0.9.69 (OWNER RULING §8b): THE ROW THAT WAS UNREACHABLE IS NOW THE IMMERSIVE ARM ───────────
/// v0.9.68 wrote of `(true, Released, _)`: "unreachable through `mac_cluster_posture`, which never
/// returns `Released` for an OS fullscreen — it is here because a total function has no unreachable
/// rows, and it is pinned by the table so a future fourth posture cannot silently inherit
/// `Neutralize`." The decoupled model makes it reachable and load-bearing, and NOT ONE BYTE OF THIS
/// FUNCTION CHANGES to carry it: the owner's whole band decision — neutralize ⇔ chrome-up
/// fullscreen, stock ⇔ immersive fullscreen — falls out of the posture table alone, because
/// `holds()` is now false in immersive. The pinned row was right about what "the cluster is not
/// ours" should mean; it just had no way to happen yet.
///
/// Returns `(what to do this pass, the consecutive-miss count to remember)`.
#[cfg(any(target_os = "macos", test))] // runtime caller is mac_titlebar::apply_posture
pub(crate) fn mac_band_action(
    os_fullscreen: bool,
    posture: MacClusterPosture,
    band: MacBandState,
    misses_before: u32,
) -> (MacBandAction, u32) {
    match (os_fullscreen, posture.holds(), band) {
        // Windowed: there is no fullscreen band, and anything we neutralized in the fullscreen we
        // just left is given back here. This is the L43(a) restore edge — and the L43(b) reset.
        (false, _, _) => (MacBandAction::Restore, 0),
        // Fullscreen and the cluster is not ours: AppKit's band is hosting the lights — hands off.
        // v0.9.69 (§8b): this is TRUE IMMERSIVE's arm, and the §6b demotion's. A band we neutralized
        // while the chrome was up is given back HERE the moment the chrome goes down, which is what
        // makes the immersive strip stock rather than an invisible one with our lights inside it.
        (true, false, _) => (MacBandAction::Restore, 0),
        // THE PRIMARY. Promote-on-success is immediate: one good pass ends any demotion.
        (true, true, MacBandState::Neutralized) => (MacBandAction::Neutralize, 0),
        // NOT YET BUILT (or gone). Keep the primary posture and keep looking; give back anything we
        // are still holding, since we cannot re-assert a write on an object we did not identify
        // THIS pass (L43(a)) and a band we can no longer find must not keep our retain either.
        (true, true, MacBandState::Absent) => (MacBandAction::Restore, 0),
        // THE FAILURE. Count it; demote only once it has happened twice running.
        (true, true, MacBandState::FoundUnneutralizable) => {
            let misses = misses_before.saturating_add(1);
            let action = if misses >= MAC_BAND_DEMOTE_AFTER {
                MacBandAction::Demote
            } else {
                MacBandAction::Restore // patience: undo our failed write, keep the primary posture
            };
            (action, misses)
        }
    }
}

#[cfg(test)]
#[path = "window_geometry_tests.rs"]
mod tests;

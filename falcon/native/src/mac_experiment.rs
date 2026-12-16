//! Which title bar a Mac build takes (`bar_for`), the explicitly isolated diagnostic variants, and the launch check's
//! decisions (`smoke_round_trip`, `launch_report`). A normal build takes the bar inside its window; the separate bar
//! in Apple's title-bar slot is taken only where a diagnostic build asks for it by its mode.
//! Bundle mode is frozen before settings/window creation. Every mode has isolated data.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static NATIVE_TOOLBAR_FAILED: AtomicBool = AtomicBool::new(false);

/// Selection is not health: after attaching to the title-bar slot fails, every chrome entry point
/// must use the window-button/fullscreen handling of the bar inside the window again.
fn native_toolbar_route(selected: bool, failed: bool) -> bool {
    selected && !failed
}
#[cfg(target_os = "macos")]
pub(crate) fn mark_toolbar_failed() {
    NATIVE_TOOLBAR_FAILED.store(true, Ordering::Release);
}

/// A missing layer is temporary during native transitions. Remember the surface,
/// not a stale colour choice; retry with the current output profile after it renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum ColourTagResult {
    Applied,
    SurfaceUnavailable,
    TargetRejected,
}
#[cfg(any(target_os = "macos", test))]
impl ColourTagResult {
    pub(crate) fn needs_retry(self) -> bool {
        self == Self::SurfaceUnavailable
    }
}
#[derive(Default)]
#[cfg(any(target_os = "macos", test))]
pub(crate) struct ColourTagRetry(std::collections::BTreeSet<usize>);
#[cfg(any(target_os = "macos", test))]
impl ColourTagRetry {
    pub(crate) fn record(&mut self, surface: usize, result: ColourTagResult) {
        if result.needs_retry() {
            self.0.insert(surface);
        } else {
            self.0.remove(&surface);
        }
    }
    pub(crate) fn pending(&self, surface: usize) -> bool {
        self.0.contains(&surface)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Candidate,
    Control,
    #[cfg_attr(not(any(all(target_os = "macos", feature = "mac-chrome-experiment"), test)), expect(dead_code, reason = "constructed only by the macOS chrome experiment (feature mac-chrome-experiment); the tests build it on every host"))]
    NativeHost,
    #[cfg_attr(not(any(all(target_os = "macos", feature = "mac-chrome-experiment"), test)), expect(dead_code, reason = "constructed only by the macOS chrome experiment (feature mac-chrome-experiment); the tests build it on every host"))]
    NativeReference,
    #[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "read only on macOS; the tests build it on every host"))]
    CompatHost,
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Control => "control",
            Self::NativeHost => "native-host",
            Self::NativeReference => "native-reference",
            Self::CompatHost => "compat-host",
        }
    }
    #[cfg(any(all(target_os = "macos", feature = "mac-chrome-experiment"), test))]
    fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "candidate" => Some(Self::Candidate),
            "control" => Some(Self::Control),
            "native-host" => Some(Self::NativeHost),
            "native-reference" => Some(Self::NativeReference),
            "compat-host" => Some(Self::CompatHost),
            _ => None,
        }
    }
}

pub(crate) fn mode() -> Option<Mode> {
    #[cfg(all(target_os = "macos", feature = "mac-chrome-experiment", not(test)))]
    {
        static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
        Some(*MODE.get_or_init(|| {
            resources()
                .and_then(|p| std::fs::read_to_string(p.join("experiment-mode.txt")).ok())
                .as_deref()
                .and_then(Mode::parse)
                .unwrap_or(Mode::Candidate)
        }))
    }
    #[cfg(not(all(target_os = "macos", feature = "mac-chrome-experiment", not(test))))]
    {
        None
    }
}

pub(crate) fn full_candidate() -> bool {
    mode() == Some(Mode::Candidate)
}
fn requires_fixture(mode: Option<Mode>, ci: bool) -> bool {
    ci || (mode.is_some() && mode != Some(Mode::Candidate))
}
pub(crate) fn fixture_only() -> bool {
    requires_fixture(mode(), ci_smoke())
}

pub(crate) fn active() -> bool {
    mode().is_some()
}
/// The title bar a Mac build shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarRoute {
    /// The bar inside the window: the main window mounts `MainToolbar` itself, as on Windows, under a transparent
    /// system title bar that keeps Apple's three window buttons (`mac_window.rs`, `mac_titlebar`).
    Window,
    /// The separate bar: `MainToolbar` in a second Slint window (`MacToolbarWindow`) whose drawing surface sits in
    /// Apple's title-bar slot (`mac_experiment_native.rs`).
    Separate,
    /// A diagnostic probe in Apple's title-bar slot; Falcon's toolbar is not shown.
    Probe,
}

/// Which bar each build takes. A normal build has no mode and takes the bar inside the window, so that its bar is
/// the code Windows runs (the owner, 7 December 2026: "the mac must have consistent looks to the windows version,
/// and the title bar is not an exception"). The separate bar is taken only by the diagnostic mode `candidate`: it
/// stays reachable until a Mac has run the bar inside the window, because it is the route known to work in the
/// Mac's full screen. `control` is the bar inside the window in a diagnostic build; the other three modes are probes.
fn bar_for(mode: Option<Mode>) -> BarRoute {
    // `==`, not patterns: a build without the feature constructs `Mode::Control` nowhere else.
    if mode.is_none() || mode == Some(Mode::Control) {
        BarRoute::Window
    } else if mode == Some(Mode::Candidate) {
        BarRoute::Separate
    } else {
        BarRoute::Probe
    }
}
/// Whether Apple's title-bar slot is taken (the separate bar or a probe): the main window then mounts no bar.
fn native_toolbar_for(mac: bool, mode: Option<Mode>) -> bool {
    mac && bar_for(mode) != BarRoute::Window
}
pub(crate) fn native_host() -> bool {
    native_toolbar_route(
        native_toolbar_for(cfg!(all(target_os = "macos", not(test))), mode()),
        NATIVE_TOOLBAR_FAILED.load(Ordering::Acquire),
    )
}
#[cfg(target_os = "macos")]
pub(crate) fn full_toolbar() -> bool {
    native_toolbar_route(
        full_toolbar_for(cfg!(all(target_os = "macos", not(test))), mode()),
        NATIVE_TOOLBAR_FAILED.load(Ordering::Acquire),
    )
}
/// Whether the separate bar is the one in use.
#[cfg(any(target_os = "macos", test))]
fn full_toolbar_for(mac: bool, mode: Option<Mode>) -> bool {
    mac && bar_for(mode) == BarRoute::Separate
}
pub(crate) fn ci_smoke() -> bool {
    cfg!(all(target_os = "macos", not(test)))
        && std::env::var_os("FALCON_MAC_PROBE_SMOKE_OUT").is_some()
}
pub(crate) fn associations_allowed() -> bool {
    !active() && !ci_smoke()
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn uses_slint_bar(mode: Mode) -> bool {
    matches!(mode, Mode::Candidate | Mode::NativeHost | Mode::CompatHost)
}

pub(crate) fn build_label() -> String {
    if cfg!(feature = "mac-chrome-experiment") {
        format!("{}-mac-full04", env!("CARGO_PKG_VERSION"))
    } else {
        env!("CARGO_PKG_VERSION").to_string()
    }
}

fn profile_for(home: &Path, mode: Mode) -> PathBuf {
    home.join("Library/Application Support/Falcon Mac Full 04")
        .join(mode.name())
}

pub(crate) fn profile_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if let Some(mode) = mode() {
        let p = profile_for(Path::new(&home), mode);
        Some(if ci_smoke() { p.join("ci-smoke") } else { p })
    } else if ci_smoke() {
        Some(Path::new(&home).join("Library/Application Support/Falcon/ci-smoke"))
    } else {
        None
    }
}

fn resources() -> Option<PathBuf> {
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .parent()?
            .join("Resources"),
    )
}

pub(crate) fn label() -> String {
    let revision = resources()
        .and_then(|p| std::fs::read_to_string(p.join("source-revision.txt")).ok())
        .filter(|s| s.trim().len() == 40 && s.trim().bytes().all(|c| c.is_ascii_hexdigit()))
        .map(|s| s.trim()[..8].to_string())
        .unwrap_or_else(|| "unbundled".into());
    format!(
        "{} · {} · {revision}",
        build_label(),
        mode().map_or("off", Mode::name)
    )
}

pub(crate) fn fixture() -> Option<PathBuf> {
    profile_dir().map(|p| p.join("fixture/chrome-test.png"))
}

pub(crate) fn allows_open(path: &Path) -> bool {
    !fixture_only() || fixture().is_some_and(|p| is_fixture_path(path, &p))
}

fn is_fixture_path(path: &Path, fixture: &Path) -> bool {
    path == fixture || Some(path) == fixture.parent()
}

pub(crate) fn prepare() -> Result<(), Box<dyn std::error::Error>> {
    if !active() && !ci_smoke() {
        return Ok(());
    }
    let path = fixture().ok_or("Mac experiment requires HOME for its isolated profile")?;
    std::fs::create_dir_all(path.parent().ok_or("invalid fixture path")?)?;
    std::fs::write(path, include_bytes!("../assets/chrome-test.png"))?;
    Ok(())
}

/// Apply at the settings-load boundary, including the later UI settings read.
pub(crate) fn prepare_settings(settings: &mut crate::support::Settings, diagnostic: bool) {
    if diagnostic {
        settings.onboarding_shown = true;
        settings.assoc_prompt_shown = true;
        // Round 2a: …and the guide's return after a feature update, for the same reason.
        settings.guide_seen_feature = crate::support::feature_version_text(env!("CARGO_PKG_VERSION"));
    }
}

/// The Mac title bar's height as AppKit laid it out: the content view's top minus the top of the
/// window's `contentLayoutRect`, both in window coordinates. The title-bar toolbar is sized to this,
/// never to Falcon's 44 pt Windows bar: AppKit fits a trailing title-bar accessory to the title bar
/// (38 pt in the compact toolbar style on macOS 15.7, 26.6 and 27.0) and clips anything taller.
/// `None` when the reading is not a plausible title bar (a transition's degenerate rect, NaN).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn titlebar_band(content_top: f64, layout_top: f64) -> Option<f64> {
    let band = content_top - layout_top;
    (band.is_finite() && (24.0..=80.0).contains(&band)).then_some(band)
}

/// True when AppKit shows less of the toolbar surface than its frame, i.e. part of it is cut off.
/// Half a point of slack absorbs fractional layout.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn toolbar_clipped(frame_h: f64, visible_h: f64) -> bool {
    frame_h.is_finite() && visible_h.is_finite() && visible_h + 0.5 < frame_h
}

/// The keys the Mac field log may name, by winit `KeyCode` debug name: modifiers, Caps Lock, the
/// input-source keys, arrows and paging, function keys and Escape. They tell an input-source switch
/// or a shortcut apart without revealing typed text. Every other key is `other`, even when macOS
/// supplies no text for it: a dead key or an unreadable keyboard layout also arrives without text
/// (Codex review O1, 2026-09-27).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn diagnostic_key_name(debug_name: &str) -> &str {
    const NAMED: &[&str] = &[
        "ShiftLeft",
        "ShiftRight",
        "ControlLeft",
        "ControlRight",
        "AltLeft",
        "AltRight",
        "SuperLeft",
        "SuperRight",
        "Meta",
        "Hyper",
        "Fn",
        "FnLock",
        "CapsLock",
        "Lang1",
        "Lang2",
        "Lang3",
        "Lang4",
        "Lang5",
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Escape",
    ];
    let function_key = debug_name
        .strip_prefix('F')
        .is_some_and(|n| (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    if function_key || NAMED.contains(&debug_name) {
        debug_name
    } else {
        "other"
    }
}

/// The Mac field log line for a key press on the main window. `key` is the physical key's winit
/// `KeyCode` debug name, `None` when winit could not identify it. Typed text is never logged: only
/// whether there was any, its length, and whether it was exactly the F shortcut.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn main_key_line(
    key: Option<&str>,
    text: Option<&str>,
    repeat: bool,
    ime_allowed: bool,
) -> String {
    format!(
        "main key pressed key={} physical_f={} text_present={} text_len={} exact_f={} repeat={repeat} ime_allowed={ime_allowed}",
        key.map_or("unidentified", diagnostic_key_name),
        key == Some("KeyF"),
        text.is_some(),
        text.map_or(0, |t| t.chars().count()),
        text == Some("f"),
    )
}

#[derive(Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum DonorReadiness {
    Waiting,
    Ready,
    WrongHandle,
    TimedOut,
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn donor_readiness(
    has_window: bool,
    has_appkit: bool,
    elapsed_ms: u128,
) -> DonorReadiness {
    if has_appkit {
        DonorReadiness::Ready
    } else if has_window {
        DonorReadiness::WrongHandle
    } else if elapsed_ms >= 5_000 {
        DonorReadiness::TimedOut
    } else {
        DonorReadiness::Waiting
    }
}

/// One step of the CI launch check's toolbar round trip (`FALCON_MAC_PROBE_SMOKE_OUT` only): press
/// the toolbar's Grid button, see the grid flip, press again, see it flip back. Both bars' checks step through it.
#[derive(Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum SmokeStep {
    /// The last press has not run yet; look again on the next tick.
    Wait,
    /// Queue a Grid press, then continue in this phase.
    Press(u8),
    /// The round trip is over: `true` when the grid flipped and flipped back.
    Finish(bool),
}

/// How long the launch check waits for a queued press to run before it fails.
#[cfg(any(target_os = "macos", test))]
pub(crate) const SMOKE_PRESS_LIMIT_MS: u128 = 10_000;

/// `phase` is 0 before the first press, then the number of presses queued. `delivered` counts the
/// presses that have run, and `waited_ms` is the time since the first press was queued.
///
/// The separate bar's press is queued from the timer callback so it runs outside the host's borrow, like a real
/// click. A due timer can fire before that queued work runs (for example from Slint's display-link
/// frame tick on macOS 14+, which runs timers outside winit's delivery of queued work), so on a slow
/// machine the next tick can arrive before the press has run (1.0.12's first cloud run). Each step
/// therefore waits for its press to be delivered, never for a tick. The bar inside the window has no host to
/// borrow: its check presses inside its own timer callback, so its press has always run by the next tick.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn smoke_round_trip(
    phase: u8,
    delivered: u32,
    grid_open: bool,
    original: bool,
    waited_ms: u128,
) -> SmokeStep {
    match phase {
        0 => SmokeStep::Press(1),
        p if delivered < u32::from(p) => {
            if waited_ms >= SMOKE_PRESS_LIMIT_MS {
                SmokeStep::Finish(false)
            } else {
                SmokeStep::Wait
            }
        }
        1 if grid_open == original => SmokeStep::Finish(false),
        1 => SmokeStep::Press(2),
        _ => SmokeStep::Finish(grid_open == original),
    }
}

/// What a start showed about its title bar, for the launch check's report ([`launch_report`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum LaunchBar {
    /// The bar inside the window.
    Window {
        /// The main window mounts its `MainToolbar` (its `tb-bar-shown`).
        mounted: bool,
        /// What the last pass over Apple's three window buttons did (`mac_titlebar::center`'s log word): "ok" when
        /// it placed them in Falcon's bar, "refused" when it could not, "not-ours" when they are AppKit's to place;
        /// `None` when no pass has run.
        buttons: Option<&'static str>,
        /// What the main window's view answers to AppKit's `mouseDownCanMoveWindow`: no since MACTOP (8 December
        /// 2026; the vendored winit's `view.rs`), so that only Falcon's own bar moves or zooms the window. Reported,
        /// not judged.
        mouse_down_moves_window: Option<bool>,
    },
    /// Apple's title-bar slot: the separate bar (`full`) or a diagnostic probe.
    Slot {
        full: bool,
        /// AppKit shows less of the bar than its height.
        clipped: Option<bool>,
        /// The title bar's height as AppKit laid it out ([`titlebar_band`]).
        titlebar_height: Option<f64>,
        /// AppKit can also move the window for the bar's mouse-down (duplicated title-bar handling).
        mouse_down_moves_window: Option<bool>,
    },
}

/// Everything the launch report is built from, gathered by the Mac-only code (`native::finish_smoke`).
#[derive(Clone, Copy, Debug)]
#[cfg(any(target_os = "macos", test))]
pub(crate) struct LaunchFacts<'a> {
    pub(crate) build: &'a str,
    pub(crate) status: &'a str,
    /// The start reached its bar; false when attaching to the title-bar slot failed.
    pub(crate) started: bool,
    pub(crate) welcome: bool,
    pub(crate) association: bool,
    pub(crate) photo_width: u32,
    /// The Grid press took effect and the second press undid it.
    pub(crate) roundtrip: bool,
    pub(crate) bar: LaunchBar,
    pub(crate) log: Option<&'a str>,
}

/// The launch check's report (`FALCON_MAC_PROBE_SMOKE_OUT` only), read by `scripts/test-mac-chrome-smoke.py`.
/// `bar` names the bar the start took ("window", "separate" or "probe"), so the script can refuse a build that took
/// another bar than its bundle's mode asks for. `ready` is the app's own verdict: no welcome or association dialog,
/// and for the bar inside the window a mounted bar, placed window buttons and the Grid round trip; for the separate
/// bar the round trip, a bar AppKit does not cut off and no duplicated mouse-down handling; a probe has no toolbar
/// of Falcon's to press. Each bar's own facts are `null` under the other bar. `scripts/mac-launch-reports.json`
/// holds this function's reports for every mode; the scripts' test runs them through the script's validation.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn launch_report(f: &LaunchFacts) -> serde_json::Value {
    let no_dialog = f.started && !f.welcome && !f.association;
    let (bar, ready) = match f.bar {
        LaunchBar::Window { mounted, buttons, .. } => ("window", no_dialog && f.roundtrip && mounted && buttons == Some("ok")),
        LaunchBar::Slot { full, clipped, mouse_down_moves_window, .. } => (
            if full { "separate" } else { "probe" },
            no_dialog && (f.roundtrip || !full) && clipped == Some(false) && mouse_down_moves_window == Some(false),
        ),
    };
    let (window_toolbar, window_buttons, window_mouse_down) = match f.bar {
        LaunchBar::Window { mounted, buttons, mouse_down_moves_window } => (Some(mounted), buttons, mouse_down_moves_window),
        LaunchBar::Slot { .. } => (None, None, None),
    };
    let (toolbar_clipped, titlebar_height, toolbar_mouse_down) = match f.bar {
        LaunchBar::Slot { clipped, titlebar_height, mouse_down_moves_window, .. } => (clipped, titlebar_height, mouse_down_moves_window),
        LaunchBar::Window { .. } => (None, None, None),
    };
    serde_json::json!({
        "build": f.build, "ready": ready, "status": f.status,
        "welcome": f.welcome, "association": f.association, "photo_width": f.photo_width,
        "bar": bar, "full_toolbar": matches!(f.bar, LaunchBar::Slot { full: true, .. }),
        "toolbar_roundtrip": f.roundtrip,
        "window_toolbar": window_toolbar, "window_buttons": window_buttons,
        "window_mouse_down_can_move_window": window_mouse_down,
        "toolbar_clipped": toolbar_clipped, "titlebar_height": titlebar_height,
        "toolbar_mouse_down_can_move_window": toolbar_mouse_down,
        "log": f.log
    })
}

#[cfg(target_os = "macos")]
#[path = "mac_experiment_native.rs"]
mod native;

#[cfg(any(test, target_os = "macos"))]
#[path = "mac_experiment_ui.rs"]
mod probe_ui;
#[cfg(target_os = "macos")]
pub(crate) use native::{
    apply, donor_being_created, invalidate_toolbar_colour, record_main_input, set_open_handler,
    shutdown, start, sync_toolbar,
};

#[cfg(test)]
mod tests {
    use super::*;
    // Falsifier: drop the `delivered` guard (check the grid on the tick after a press, as the check
    // did in 1.0.12's first cloud run) and the slow-machine step below fails instead of waiting.
    #[test]
    fn the_launch_check_waits_for_each_toolbar_press() {
        use SmokeStep::*;
        assert_eq!(smoke_round_trip(0, 0, false, false, 0), Press(1));
        // A slow machine: the next tick comes before press 1 has run.
        assert_eq!(smoke_round_trip(1, 0, false, false, 240), Wait);
        assert_eq!(smoke_round_trip(1, 1, true, false, 300), Press(2));
        assert_eq!(smoke_round_trip(2, 1, true, false, 320), Wait);
        assert_eq!(smoke_round_trip(2, 2, false, false, 400), Finish(true));
        // Starting from an open grid works the same way.
        assert_eq!(smoke_round_trip(1, 1, false, true, 300), Press(2));
        assert_eq!(smoke_round_trip(2, 2, true, true, 400), Finish(true));
        // Real failures still fail: a press that runs without flipping the grid, a second press
        // that leaves it flipped, and a press that never runs.
        assert_eq!(smoke_round_trip(1, 1, false, false, 300), Finish(false));
        assert_eq!(smoke_round_trip(2, 2, true, false, 400), Finish(false));
        assert_eq!(smoke_round_trip(1, 0, false, false, SMOKE_PRESS_LIMIT_MS), Finish(false));
        assert_eq!(smoke_round_trip(2, 1, true, false, SMOKE_PRESS_LIMIT_MS), Finish(false));
    }
    // O2 falsifier: route by selection alone; a failed native host would keep
    // suppressing the in-window toolbar's positioning and fullscreen observers.
    // The last two rows take the mode that still selects the title-bar slot (`candidate`); a normal build never does.
    #[test]
    fn failed_native_toolbar_routes_all_chrome_calls_to_the_fallback() {
        for (selected, failed, use_native) in [
            (false, false, false),
            (false, true, false),
            (true, false, true),
            (true, true, false),
        ] {
            assert_eq!(native_toolbar_route(selected, failed), use_native);
        }
        assert!(!native_toolbar_route(native_toolbar_for(true, Some(Mode::Candidate)), true));
        assert!(native_toolbar_route(native_toolbar_for(true, Some(Mode::Candidate)), false));
    }
    // Falsifier: clear on an attempted application, or clear all surfaces when
    // one succeeds; a temporary missing layer then loses its retry.
    #[test]
    fn colour_tag_retry_waits_for_success_on_each_surface() {
        use ColourTagResult::{Applied, SurfaceUnavailable};
        let mut retry = ColourTagRetry::default();
        retry.record(1, SurfaceUnavailable);
        retry.record(2, SurfaceUnavailable);
        retry.record(1, Applied);
        assert!(!retry.pending(1));
        assert!(retry.pending(2));
        retry.record(2, SurfaceUnavailable);
        assert!(retry.pending(2));
        retry.record(2, Applied);
        assert!(!retry.pending(2));
    }

    // Y1 falsifier: treat every non-Applied result as retryable. A rejected ICC
    // target would then be parsed again on each render/tick.
    #[test]
    fn rejected_colour_targets_stop_retrying_until_an_explicit_new_attempt() {
        use ColourTagResult::{Applied, SurfaceUnavailable, TargetRejected};
        let mut retry = ColourTagRetry::default();
        retry.record(1, SurfaceUnavailable);
        retry.record(2, SurfaceUnavailable);
        retry.record(1, TargetRejected);
        assert!(!retry.pending(1));
        assert!(retry.pending(2), "other surface keeps its own retry");
        assert!(
            !TargetRejected.needs_retry(),
            "toolbar must clear its dirty retry too"
        );
        retry.record(1, SurfaceUnavailable); // a later explicit profile/host request
        assert!(retry.pending(1));
        retry.record(1, Applied);
        assert!(!retry.pending(1));
    }
    // Which bar every build takes. Falsifier: give `bar_for` the selection as it stood until 7 December 2026 (no mode
    // took the separate bar, as `candidate` does) and the first row fails.
    #[test]
    fn a_normal_build_takes_the_bar_inside_the_window_and_each_mode_its_own() {
        use BarRoute::{Probe, Separate, Window};
        for (mode, bar) in [
            (None, Window),
            (Some(Mode::Control), Window),
            (Some(Mode::Candidate), Separate),
            (Some(Mode::NativeHost), Probe),
            (Some(Mode::NativeReference), Probe),
            (Some(Mode::CompatHost), Probe),
        ] {
            assert_eq!(bar_for(mode), bar, "{mode:?}");
            // On a Mac the title-bar slot is taken exactly when the bar is not the window's own, and the separate
            // bar's host runs exactly for the separate bar; off the Mac neither ever is.
            assert_eq!(native_toolbar_for(true, mode), bar != Window, "{mode:?}");
            assert_eq!(full_toolbar_for(true, mode), bar == Separate, "{mode:?}");
            assert!(!native_toolbar_for(false, mode) && !full_toolbar_for(false, mode), "{mode:?}");
        }
        assert!(!requires_fixture(None, false));
        assert!(requires_fixture(None, true));
    }

    /// A start that shows everything its bar's launch check asks for.
    fn launch_facts(bar: LaunchBar) -> LaunchFacts<'static> {
        LaunchFacts {
            build: LAUNCH_BUILD,
            status: "",
            started: true,
            welcome: false,
            association: false,
            photo_width: 960,
            roundtrip: !matches!(bar, LaunchBar::Slot { full: false, .. }), // a probe has no toolbar to press
            bar,
            log: None,
        }
    }
    /// Any label: the script compares the report's with the one in the bundle's Info.plist.
    const LAUNCH_BUILD: &str = "9.9.9";
    // The main view's answer about the window's mouse-down is reported and not judged: `true` here, so that a
    // report passing with it shows that.
    const WINDOW_BAR: LaunchBar = LaunchBar::Window { mounted: true, buttons: Some("ok"), mouse_down_moves_window: Some(true) };
    const SEPARATE_BAR: LaunchBar =
        LaunchBar::Slot { full: true, clipped: Some(false), titlebar_height: Some(38.0), mouse_down_moves_window: Some(false) };
    const PROBE_BAR: LaunchBar =
        LaunchBar::Slot { full: false, clipped: Some(false), titlebar_height: Some(38.0), mouse_down_moves_window: Some(false) };
    fn launch_bar_of(mode: Option<Mode>) -> LaunchBar {
        match bar_for(mode) {
            BarRoute::Window => WINDOW_BAR,
            BarRoute::Separate => SEPARATE_BAR,
            BarRoute::Probe => PROBE_BAR,
        }
    }

    // The app's own verdict, bar by bar. Falsifiers: judge the bar inside the window without `mounted` or without
    // its window buttons (the two rows named so fail); report the slot's three facts under the bar inside the window,
    // or the window's under the slot (the `null` rows fail).
    #[test]
    fn the_launch_report_judges_each_bar_by_its_own_facts() {
        use serde_json::{json, Value};
        let ready = |f: LaunchFacts| launch_report(&f)["ready"].clone();
        let window = launch_report(&launch_facts(WINDOW_BAR));
        assert_eq!(
            (&window["bar"], &window["ready"], &window["full_toolbar"], &window["window_toolbar"], &window["window_buttons"]),
            (&json!("window"), &json!(true), &json!(false), &json!(true), &json!("ok"))
        );
        assert_eq!(window["window_mouse_down_can_move_window"], json!(true));
        for key in ["toolbar_clipped", "titlebar_height", "toolbar_mouse_down_can_move_window"] {
            assert_eq!(window[key], Value::Null, "{key} is the separate bar's");
        }
        let with = |mounted, buttons| LaunchBar::Window { mounted, buttons, mouse_down_moves_window: None };
        assert_eq!(ready(launch_facts(with(true, Some("ok")))), json!(true), "the mouse-down answer is not judged");
        assert_eq!(ready(launch_facts(with(false, Some("ok")))), json!(false), "the window did not mount its bar");
        for buttons in [None, Some("refused"), Some("not-ours")] {
            assert_eq!(ready(launch_facts(with(true, buttons))), json!(false), "window buttons {buttons:?}");
        }
        let separate = launch_report(&launch_facts(SEPARATE_BAR));
        assert_eq!(
            (&separate["bar"], &separate["ready"], &separate["full_toolbar"], &separate["titlebar_height"]),
            (&json!("separate"), &json!(true), &json!(true), &json!(38.0))
        );
        assert_eq!((&separate["toolbar_clipped"], &separate["toolbar_mouse_down_can_move_window"]), (&json!(false), &json!(false)));
        for key in ["window_toolbar", "window_buttons", "window_mouse_down_can_move_window"] {
            assert_eq!(separate[key], Value::Null, "{key} is the bar inside the window's");
        }
        let slot = |clipped, mouse_down_moves_window| LaunchBar::Slot { full: true, clipped, titlebar_height: Some(38.0), mouse_down_moves_window };
        for (clipped, moves) in [(Some(true), Some(false)), (None, Some(false)), (Some(false), Some(true)), (Some(false), None)] {
            assert_eq!(ready(launch_facts(slot(clipped, moves))), json!(false), "clipped {clipped:?}, mouse-down {moves:?}");
        }
        // What every bar needs: the start reached its bar, no dialog is up, and (but for a probe) the Grid round trip.
        for bar in [WINDOW_BAR, SEPARATE_BAR] {
            let ok = launch_facts(bar);
            for broken in [
                LaunchFacts { started: false, ..ok },
                LaunchFacts { welcome: true, ..ok },
                LaunchFacts { association: true, ..ok },
                LaunchFacts { roundtrip: false, ..ok },
            ] {
                assert_eq!(ready(broken), json!(false), "{broken:?}");
            }
        }
        let probe = launch_report(&launch_facts(PROBE_BAR));
        assert_eq!((&probe["bar"], &probe["ready"], &probe["toolbar_roundtrip"]), (&json!("probe"), &json!(true), &json!(false)));
    }

    /// The launch check's cases, each with whether the check must pass: the bundle's mode, the build its Info.plist
    /// names, and what the start showed. A mode's own start shows the bar `bar_for` gives it.
    fn launch_cases() -> Vec<(String, Option<Mode>, &'static str, LaunchFacts<'static>, bool)> {
        let mut cases = Vec::new();
        let name = |mode: Option<Mode>| mode.map_or("the normal app", Mode::name);
        for mode in [None, Some(Mode::Control), Some(Mode::Candidate), Some(Mode::NativeHost), Some(Mode::NativeReference), Some(Mode::CompatHost)] {
            let ok = launch_facts(launch_bar_of(mode));
            let mut case = |what: &str, build, facts, passes| cases.push((format!("{}: {what}", name(mode)), mode, build, facts, passes));
            match bar_for(mode) {
                // A probe shows no toolbar of Falcon's: the launch check has nothing to pass.
                BarRoute::Probe => case("its probe, attached", LAUNCH_BUILD, ok, false),
                bar => {
                    case("its own bar, everything shown", LAUNCH_BUILD, ok, true);
                    case("the app judged its start not ready", LAUNCH_BUILD, LaunchFacts { started: false, ..ok }, false);
                    case("a welcome dialog is up", LAUNCH_BUILD, LaunchFacts { welcome: true, ..ok }, false);
                    case("an association dialog is up", LAUNCH_BUILD, LaunchFacts { association: true, ..ok }, false);
                    case("no photo is shown", LAUNCH_BUILD, LaunchFacts { photo_width: 0, ..ok }, false);
                    case("the Grid press did not take effect or was not undone", LAUNCH_BUILD, LaunchFacts { roundtrip: false, ..ok }, false);
                    case("the bundle names another build", "9.9.9-other", ok, false);
                    if bar == BarRoute::Window {
                        let with = |mounted, buttons| LaunchBar::Window { mounted, buttons, mouse_down_moves_window: None };
                        case("the mouse-down answer could not be read", LAUNCH_BUILD, LaunchFacts { bar: with(true, Some("ok")), ..ok }, true);
                        case("the window did not mount its bar", LAUNCH_BUILD, LaunchFacts { bar: with(false, Some("ok")), ..ok }, false);
                        case("no pass placed the window buttons", LAUNCH_BUILD, LaunchFacts { bar: with(true, None), ..ok }, false);
                        case("the window buttons' pass refused", LAUNCH_BUILD, LaunchFacts { bar: with(true, Some("refused")), ..ok }, false);
                        case("the window buttons were AppKit's to place", LAUNCH_BUILD, LaunchFacts { bar: with(true, Some("not-ours")), ..ok }, false);
                        case("the start took the separate bar", LAUNCH_BUILD, launch_facts(SEPARATE_BAR), false);
                    } else {
                        let slot = |clipped, titlebar_height, mouse_down_moves_window| LaunchBar::Slot { full: true, clipped, titlebar_height, mouse_down_moves_window };
                        case("AppKit cut the bar off", LAUNCH_BUILD, LaunchFacts { bar: slot(Some(true), Some(38.0), Some(false)), ..ok }, false);
                        case("the bar's clipping could not be read", LAUNCH_BUILD, LaunchFacts { bar: slot(None, Some(38.0), Some(false)), ..ok }, false);
                        case("AppKit also handles the bar's mouse-down", LAUNCH_BUILD, LaunchFacts { bar: slot(Some(false), Some(38.0), Some(true)), ..ok }, false);
                        case("the bar's mouse-down answer could not be read", LAUNCH_BUILD, LaunchFacts { bar: slot(Some(false), Some(38.0), None), ..ok }, false);
                        case("the title bar's height could not be read", LAUNCH_BUILD, LaunchFacts { bar: slot(Some(false), None, Some(false)), ..ok }, false);
                        case("the title bar's height read as zero", LAUNCH_BUILD, LaunchFacts { bar: slot(Some(false), Some(0.0), Some(false)), ..ok }, false);
                        // Attaching failed: the bar inside the window stands in, and the report says the start did not reach its bar.
                        case("attaching failed, the bar inside the window in use", LAUNCH_BUILD, LaunchFacts { started: false, roundtrip: false, ..launch_facts(WINDOW_BAR) }, false);
                        case("the start took the bar inside the window", LAUNCH_BUILD, launch_facts(WINDOW_BAR), false);
                    }
                }
            }
        }
        cases
    }

    // THE APP'S SIDE AND THE SCRIPT'S SIDE MEET HERE. `scripts/mac-launch-reports.json` holds the reports this code
    // builds for every mode, each with whether the launch check must pass; `scripts/test-mac-experiment-bundle.py`
    // runs each through `scripts/test-mac-chrome-smoke.py`'s own `validate_report`. This row fails when the file is
    // not what the code builds now; after a deliberate change write it again with FALCON_WRITE_MAC_LAUNCH_REPORTS=1
    // on this row, then run the scripts' test. Falsifier: rename a key in `launch_report`, or give a mode another bar.
    #[test]
    fn the_launch_reports_file_holds_what_the_report_builder_gives_for_every_mode() {
        let cases: Vec<serde_json::Value> = launch_cases()
            .into_iter()
            .map(|(name, mode, expected_build, facts, passes)| {
                serde_json::json!({
                    "name": name, "mode": mode.map(Mode::name), "expected_build": expected_build,
                    "passes": passes, "report": launch_report(&facts),
                })
            })
            .collect();
        let built = serde_json::json!({
            "about": "Written by falcon-native's test the_launch_reports_file_holds_what_the_report_builder_gives_for_every_mode (FALCON_WRITE_MAC_LAUNCH_REPORTS=1); never edited by hand. Read by scripts/test-mac-experiment-bundle.py.",
            "cases": cases,
        });
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/mac-launch-reports.json");
        if std::env::var_os("FALCON_WRITE_MAC_LAUNCH_REPORTS").is_some() {
            let text = serde_json::to_string_pretty(&built).expect("the reports as text") + "\n";
            std::fs::write(&path, text).expect("writing scripts/mac-launch-reports.json");
        }
        let text = std::fs::read_to_string(&path).expect("scripts/mac-launch-reports.json");
        let on_disk: serde_json::Value = serde_json::from_str(&text).expect("scripts/mac-launch-reports.json is JSON");
        assert_eq!(on_disk, built, "scripts/mac-launch-reports.json is not what `launch_report` builds now");
    }
    #[test]
    fn diagnostic_profiles_cannot_share_shipping_state_or_each_others_state() {
        let home = Path::new("/Users/tester");
        let control = profile_for(home, Mode::Control);
        let candidate = profile_for(home, Mode::NativeHost);
        let shipping = home.join("Library/Application Support/Falcon");
        assert_ne!(control, candidate);
        assert!(!control.starts_with(&shipping));
        assert!(!candidate.starts_with(&shipping));
        assert!(control.starts_with(home));
    }
    #[test]
    fn only_known_bundle_modes_are_accepted() {
        assert_eq!(Mode::parse("candidate"), Some(Mode::Candidate));
        assert_eq!(Mode::parse("control\n"), Some(Mode::Control));
        assert_eq!(Mode::parse("native-host"), Some(Mode::NativeHost));
        assert_eq!(Mode::parse("native-reference"), Some(Mode::NativeReference));
        assert_eq!(Mode::parse("compat-host"), Some(Mode::CompatHost));
        assert_eq!(Mode::parse("../Falcon"), None);
        assert_eq!(Mode::parse(""), None);
    }
    #[test]
    fn feature_cannot_activate_on_windows() {
        if !cfg!(target_os = "macos") {
            assert!(!active());
        }
    }
    #[test]
    fn all_modes_are_isolated_and_reference_has_no_donor() {
        let modes = [
            Mode::Candidate,
            Mode::Control,
            Mode::NativeHost,
            Mode::NativeReference,
            Mode::CompatHost,
        ];
        let paths: std::collections::HashSet<_> = modes
            .map(|m| profile_for(Path::new("/Users/tester"), m))
            .into();
        assert_eq!(paths.len(), 5);
        assert!(uses_slint_bar(Mode::Candidate));
        assert!(!uses_slint_bar(Mode::NativeReference));
        assert!(!uses_slint_bar(Mode::Control));
        assert!(uses_slint_bar(Mode::NativeHost));
        assert!(uses_slint_bar(Mode::CompatHost));
        assert_eq!(
            build_label().ends_with("-mac-full04"),
            cfg!(feature = "mac-chrome-experiment")
        );
    }
    #[test]
    fn candidate_opens_real_folders_but_smoke_and_probes_remain_fixture_only() {
        assert!(!requires_fixture(Some(Mode::Candidate), false));
        assert!(requires_fixture(Some(Mode::Candidate), true));
        assert!(requires_fixture(Some(Mode::NativeHost), false));
        assert!(requires_fixture(None, true));
    }
    #[test]
    fn isolated_open_gate_does_not_admit_sibling_photos_or_ancestors() {
        let fixture = Path::new("/Users/tester/experiment/fixture/chrome-test.png");
        assert!(is_fixture_path(fixture, fixture));
        assert!(is_fixture_path(fixture.parent().unwrap(), fixture));
        assert!(!is_fixture_path(
            Path::new("/Users/tester/experiment"),
            fixture
        ));
        assert!(!is_fixture_path(
            Path::new("/Users/tester/Pictures/photo.png"),
            fixture
        ));
        assert!(!is_fixture_path(
            Path::new("/Users/tester/experiment/fixture/other.png"),
            fixture
        ));
    }

    // full04-3 field log (macOS 27.0): window 1280×800 with contentLayoutRect 1280×762, and in Mac
    // full screen a 949 pt content view over a 911 pt layout rect, so the title bar is 38 pt both
    // ways. FALSIFIER: return `Some(44.0)` (the Windows bar height that the full04-3 build imposed)
    // and the first two rows fail.
    #[test]
    fn the_title_bar_height_is_read_from_appkit_not_imposed() {
        assert_eq!(titlebar_band(800.0, 762.0), Some(38.0));
        assert_eq!(titlebar_band(949.0, 911.0), Some(38.0));
        assert_eq!(
            titlebar_band(800.0, 800.0),
            None,
            "no title bar in the reading"
        );
        assert_eq!(
            titlebar_band(0.0, 0.0),
            None,
            "a detached view reads as zero"
        );
        assert_eq!(
            titlebar_band(762.0, 800.0),
            None,
            "layout above the content top"
        );
        assert_eq!(
            titlebar_band(900.0, 762.0),
            None,
            "138 pt is not a title bar"
        );
        assert_eq!(titlebar_band(f64::NAN, 762.0), None);
    }

    // Both the full04-3 tester log and cloud run 36111887084 (macOS 15.7.9) show the toolbar surface
    // at frame 44 / visible 38. FALSIFIER: return `false` and the first row fails.
    #[test]
    fn a_toolbar_taller_than_its_visible_slot_is_reported_as_clipped() {
        assert!(toolbar_clipped(44.0, 38.0));
        assert!(!toolbar_clipped(38.0, 38.0));
        assert!(
            !toolbar_clipped(38.0, 37.8),
            "fractional layout is not clipping"
        );
        assert!(!toolbar_clipped(f64::NAN, 0.0));
    }

    // Codex review O1 (2026-09-27): 7fa7de7 named every key outside KeyA–Z and Digit0–9 whenever
    // macOS gave no text, so a text-less Quote or Numpad1 press logged its name. Only diagnostic
    // keys may be named, and typed text never appears. FALSIFIER: make `diagnostic_key_name` return
    // `debug_name` for every key (7fa7de7's text-less fallback) and the first loop fails.
    #[test]
    fn the_field_key_log_names_only_diagnostic_keys_and_never_text() {
        let character_keys = [
            "KeyA",
            "KeyF",
            "Digit1",
            "Quote",
            "Numpad1",
            "NumpadAdd",
            "IntlBackslash",
            "IntlRo",
            "IntlYen",
            "Backquote",
            "Comma",
            "Semicolon",
            "Space",
            "Enter",
            "Backspace",
            "Tab",
        ];
        for key in character_keys {
            for text in [None, Some(""), Some("\u{0}"), Some("\u{1b}")] {
                let line = main_key_line(Some(key), text, false, false);
                assert!(
                    line.starts_with("main key pressed key=other "),
                    "{key} with text {text:?} must stay anonymous: {line}"
                );
            }
        }
        let diagnostic_keys = [
            "ControlLeft",
            "ShiftRight",
            "SuperLeft",
            "AltLeft",
            "CapsLock",
            "Fn",
            "Lang1",
            "Lang2",
            "F11",
            "F24",
            "ArrowLeft",
            "PageDown",
            "Escape",
        ];
        for key in diagnostic_keys {
            let line = main_key_line(Some(key), None, false, false);
            assert!(line.contains(&format!("key={key} ")), "{key}: {line}");
        }
        assert!(main_key_line(None, None, false, false).contains("key=unidentified "));
        // The deliberate F diagnostic survives; the text itself never appears.
        assert_eq!(
            main_key_line(Some("KeyF"), Some("f"), false, false),
            "main key pressed key=other physical_f=true text_present=true text_len=1 exact_f=true repeat=false ime_allowed=false"
        );
        let line = main_key_line(Some("KeyQ"), Some("拼"), true, true);
        assert!(!line.contains('拼') && line.contains("key=other ") && line.contains("text_len=1"));
    }

    #[test]
    fn a_deferred_native_window_waits_without_recreating_the_component() {
        use DonorReadiness::*;
        assert_eq!(donor_readiness(false, false, 0), Waiting);
        assert_eq!(donor_readiness(false, false, 100), Waiting);
        assert_eq!(donor_readiness(true, true, 100), Ready);
        assert_eq!(donor_readiness(false, false, 5_000), TimedOut);
        assert_eq!(donor_readiness(true, false, 100), WrongHandle);
    }

    #[test]
    fn every_diagnostic_settings_read_suppresses_both_first_run_surfaces() {
        for _read in 0..2 {
            let mut settings = crate::support::Settings::default();
            prepare_settings(&mut settings, true);
            assert!(!crate::support::onboarding_boot(settings.onboarding_shown).0);
            assert_eq!(
                crate::support::assoc_boot(settings.onboarding_shown, settings.assoc_prompt_shown),
                (false, false, false)
            );
        }
        let mut normal = crate::support::Settings::default();
        let before = (normal.onboarding_shown, normal.assoc_prompt_shown);
        prepare_settings(&mut normal, false);
        assert_eq!((normal.onboarding_shown, normal.assoc_prompt_shown), before);
    }
}

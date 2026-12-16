//! Falcon patch: raw Windows wheel observation and startup-selected scroll test phases.
//! Observation opts in only while Diagnostic logging is on; the scroll variant is selected at startup.
use super::event::TouchPhase;
use super::window::WindowId;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// One wheel message, just before it is forwarded to the application.
#[derive(Clone, Copy, Debug)]
pub struct RawWheel {
    pub window_id: WindowId,
    pub at: Instant,
    /// Original signed Windows WHEEL_DELTA units, before horizontal inversion or normalization.
    pub raw: i16,
    pub horizontal: bool,
    pub whole_notches: bool,
    /// The exact phase that accompanies the forwarded MouseWheel event.
    pub phase: TouchPhase,
    pub details: super::falcon_pump::WheelDetails,
}
static ENABLED: AtomicBool = AtomicBool::new(false);
thread_local! { static OBSERVER: RefCell<Option<Box<dyn FnMut(RawWheel)>>> = RefCell::new(None); }

/// Install the UI-thread observer once; the bridge allocates nothing per message.
pub fn set_observer(observer: impl FnMut(RawWheel) + 'static) {
    OBSERVER.with(|slot| *slot.borrow_mut() = Some(Box::new(observer)));
}
/// The disabled source path is one relaxed flag test, without a clock or TLS access.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
    super::falcon_pump::set_enabled(enabled);
}

#[cfg(target_os = "windows")]
pub(crate) fn observe(
    window_id: WindowId,
    raw: i16,
    horizontal: bool,
    phase: TouchPhase,
    window: isize,
    wparam: usize,
    lparam: isize,
) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let event = RawWheel {
        window_id,
        at: Instant::now(),
        raw,
        horizontal,
        whole_notches: raw % 120 == 0,
        phase,
        details: super::falcon_pump::wheel_details(
            window, if horizontal { 0x020e } else { 0x020a }, wparam, lparam,
        ),
    };
    OBSERVER.with(|slot| {
        if let Some(observer) = slot.borrow_mut().as_mut() {
            observer(event);
        }
    });
}

// Falcon patch: the Windows-only scroll test instrument is selected once before the first window.
// Mapping changes only TouchPhase, never the raw amount, axes, sign or delivery to Falcon's handlers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollMode {
    Glide,
    Touchpad,
    Direct,
}

// This is the same 300 ms without a wheel message that separates episodes in Falcon's scroll trace.
const SCROLL_GAP: Duration = Duration::from_millis(300);
thread_local! {
    static LAST_DIRECT: Cell<Option<Instant>> = const { Cell::new(None) };
}

// Only the most recent message in the immediate part of a scroll needs to be remembered.
fn touchpad_phase(raw: i16, now: Instant, last_direct: Option<Instant>) -> (TouchPhase, Option<Instant>) {
    if raw % 120 != 0 || last_direct.is_some_and(|last| now.duration_since(last) < SCROLL_GAP) {
        (TouchPhase::Cancelled, Some(now))
    } else {
        (TouchPhase::Moved, None)
    }
}

impl ScrollMode {
    fn of(value: Option<&str>) -> Self {
        match value {
            Some("touchpad") => Self::Touchpad,
            Some("direct") => Self::Direct,
            _ => Self::Glide,
        }
    }

    fn phase(self, raw: i16) -> TouchPhase {
        match self {
            Self::Direct => TouchPhase::Cancelled,
            Self::Touchpad => LAST_DIRECT.with(|last| {
                let (phase, next) = touchpad_phase(raw, Instant::now(), last.get());
                last.set(next);
                phase
            }),
            Self::Glide => TouchPhase::Moved,
        }
    }
}

struct ScrollSwitch {
    mode: ScrollMode,
    boot_line: String,
}

impl ScrollSwitch {
    fn of(value: Option<&str>) -> Self {
        let mode = ScrollMode::of(value);
        let boot_line = match value {
            None => "boot: FALCON_SCROLL unset — glide stays: Slint's wheel glide (a Windows test switch)".to_owned(),
            Some("glide") => "boot: FALCON_SCROLL=glide — Slint's wheel glide stays (a Windows test switch)".to_owned(),
            Some("touchpad") => "boot: FALCON_SCROLL=touchpad — from the first fractional notch, wheel messages apply at once until a 300 ms pause; whole-notch scrolls keep Slint's glide (a Windows test switch)".to_owned(),
            Some("direct") => "boot: FALCON_SCROLL=direct — every wheel message applies at once in Slint's scrolling lists (a Windows test switch)".to_owned(),
            Some(value) => format!("boot: FALCON_SCROLL={value:?} is not a value this switch knows (only \"glide\", \"touchpad\" and \"direct\"); Slint's wheel glide stays"),
        };
        Self { mode, boot_line }
    }
}

static SCROLL_SWITCH: std::sync::OnceLock<ScrollSwitch> = std::sync::OnceLock::new();

/// Falcon patch: call at application startup and log the returned line. Later calls keep the first value.
/// This instrument is not a saved setting. An unknown value keeps the default glide.
pub fn initialize() -> &'static str {
    &SCROLL_SWITCH.get_or_init(|| {
        let value = std::env::var_os("FALCON_SCROLL").map(|v| v.to_string_lossy().into_owned());
        ScrollSwitch::of(value.as_deref())
    }).boot_line
}

/// Falcon patch: the same mapping for WM_MOUSEWHEEL and WM_MOUSEHWHEEL, before normalization.
/// The default only reads the cached mode and returns Moved. Only Touchpad reads the clock and TLS.
pub(crate) fn phase_for_raw(raw: i16) -> TouchPhase {
    SCROLL_SWITCH.get().map_or(ScrollMode::Glide, |s| s.mode).phase(raw)
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    /// Falcon patch: mapping rows, including signs, multi-notch messages and fractional amounts.
    /// Falsifiers: return Moved always; classify raw == 120 instead of raw % 120 == 0;
    /// make an unknown/unset value Direct; make Direct use Touchpad's fractional-only branch.
    #[test]
    fn scroll_switch_maps_raw_amounts_to_the_requested_phase() {
        let amounts = [-240, -120, -60, -1, 0, 1, 60, 120, 240];
        let moved = [TouchPhase::Moved; 9];
        let direct = [TouchPhase::Cancelled; 9];
        let fractional = [
            TouchPhase::Moved, TouchPhase::Moved, TouchPhase::Cancelled,
            TouchPhase::Cancelled, TouchPhase::Moved, TouchPhase::Cancelled,
            TouchPhase::Cancelled, TouchPhase::Moved, TouchPhase::Moved,
        ];
        for (value, expected) in [
            (None, moved), (Some("glide"), moved), (Some("touchpad"), fractional),
            (Some("direct"), direct), (Some("unknown"), moved),
        ] {
            for (raw, expected) in amounts.into_iter().zip(expected) {
                LAST_DIRECT.with(|last| last.set(None)); // Each amount starts its own scroll here.
                assert_eq!(ScrollMode::of(value).phase(raw), expected, "{value:?}, raw={raw}");
            }
        }
    }

    #[test]
    fn touchpad_scroll_follows_the_gap_between_messages() {
        use TouchPhase::{Cancelled, Moved};
        let start = Instant::now();
        let check = |messages: &[(u64, i16, TouchPhase)]| {
            let mut last = None;
            for &(ms, raw, expected) in messages {
                let (phase, next) = touchpad_phase(raw, start + Duration::from_millis(ms), last);
                assert_eq!(phase, expected, "raw={raw} at {ms} ms");
                last = next;
            }
        };
        // Refresh the clock even on whole messages. Timing only the fraction loses the last notch.
        check(&[(0, -60, Cancelled), (8, -120, Cancelled), (307, 240, Cancelled)]);
        // A whole-notch mouse scroll never enters the immediate path.
        check(&[(0, 120, Moved), (8, -240, Moved)]);
        // At the boundary (and beyond it), carrying the flag over would cancel the new glide.
        for gap in [300, 301] {
            check(&[(0, 60, Cancelled), (8, 120, Cancelled), (8 + gap, 120, Moved)]);
        }
        // The first whole notch glides until the fractional message interrupts it.
        check(&[(0, 120, Moved), (8, 60, Cancelled)]);
    }

    /// Falcon patch: every startup, including the default and unknown input, names the selected path.
    /// Falsifier: remove the unknown-value warning or report direct mode as glide.
    #[test]
    fn scroll_switch_boot_lines_name_the_value_and_its_effect() {
        for (value, expected) in [
            (None, "boot: FALCON_SCROLL unset — glide stays: Slint's wheel glide (a Windows test switch)"),
            (Some("glide"), "boot: FALCON_SCROLL=glide — Slint's wheel glide stays (a Windows test switch)"),
            (Some("touchpad"), "boot: FALCON_SCROLL=touchpad — from the first fractional notch, wheel messages apply at once until a 300 ms pause; whole-notch scrolls keep Slint's glide (a Windows test switch)"),
            (Some("direct"), "boot: FALCON_SCROLL=direct — every wheel message applies at once in Slint's scrolling lists (a Windows test switch)"),
            (Some("unknown"), "boot: FALCON_SCROLL=\"unknown\" is not a value this switch knows (only \"glide\", \"touchpad\" and \"direct\"); Slint's wheel glide stays"),
        ] {
            let actual = ScrollSwitch::of(value).boot_line;
            println!("{actual}");
            assert_eq!(actual, expected);
        }
    }

    /// Falcon patch: a second startup call cannot change the live wheel path.
    /// Falsifier: read FALCON_SCROLL again in phase_for_raw instead of using the startup selection.
    #[test]
    fn scroll_switch_is_selected_once_and_used_by_dispatch() {
        std::env::set_var("FALCON_SCROLL", "touchpad");
        assert!(initialize().contains("FALCON_SCROLL=touchpad"));
        std::env::set_var("FALCON_SCROLL", "direct");
        assert!(initialize().contains("FALCON_SCROLL=touchpad"));
        assert_eq!(phase_for_raw(-120), TouchPhase::Moved);
        assert_eq!(phase_for_raw(60), TouchPhase::Cancelled);
        std::env::remove_var("FALCON_SCROLL");
    }
}

//! The glass trial (12 November 2026, branch `claude/glass-trial`): the owner's clear glass under the
//! floating panels, behind a switch in Settings -> DEVELOPER, off by default.
//!
//! Brief: `memory_archive/rounds/2026-11-12_glass_trial/BRIEF-2.md` and its two additions (the tint at the
//! edge and the shadow's strength). The owner: "yes just add a switch in the dev menus, if there's some
//! values worth adjusting then use the seg sliders that the falcon always uses, and logs that keeps
//! evidence of performance cost".
//!
//! What lives here:
//! - [`ROWS`]: the switch's rows (label, steps, starting step) and [`params_for`], which turns the chosen
//!   steps into `falcon_gpu::glass::GlassParams`.
//! - The trial's own file, `glass-trial.json` in Falcon's data folder ([`parse`], [`serialize`]). Never
//!   `settings.json`, so a released build never meets an unknown setting. A missing or unreadable file is
//!   the starting values with the switch off. Written on a thread of the trial's own, never blocking.
//! - [`Glass`]: the per-frame step run from Slint's `BeforeRendering` hook on Slint's own device and
//!   queue. It reads what lies under each panel (the photo texture, or a CPU picture such as the 256 px
//!   stand-in uploaded into a texture of its own; the zoom tile; the loading scrim as drawn this frame),
//!   decides with [`plan`]
//!   whether to draw, keep or fall back, draws into one persistent canvas, and tells each panel where its
//!   glass is ([`ui::GlassSlot`]). Nothing is drawn when nothing it depends on changed. Any GPU or setup
//!   error switches the glass off for the session and logs one line.
//! - The performance log, `glass-perf.log` in Falcon's log folder (beside `falcon.log`), written only while Falcon's
//!   logging is on (Diagnostic logging, the switch `falcon.log` follows; [`log_target`]; the owner, 3 December 2026:
//!   "only when logging is on"): one start line at the first draw with logging on
//!   (adapter, surface, scale, refresh rate, GPU timestamps or not, and at its end the log's version, its detail, the
//!   requested frame latency and the configured present mode: `log=2 detail=on|off frame_latency=N present_mode=M`.
//!   Windows normally requests one frame. macOS keeps two because one is untried there. The driver may keep more.)
//!   One line follows per 1.5 s window in which the glass draws. On a device with GPU timestamps the
//!   timestamp ring ([`Stamps`]) times the frame’s GPU drawing span, the scene's glass, the backdrop's surfaces, the soft
//!   edge's bands and THE DETAIL (every other part of a frame, the UI renderer's own passes, the frame's real work beside
//!   its span, the frame's submits, why the side band was drawn again). The ring exists only while Diagnostic logging is
//!   on (the owner, 3 December 2026: "yes glass does not time itself when logging is off, but only if nothing rely on
//!   that timing"; nothing but this log and the frame-rate judge's log lines reads a time): with logging off the glass
//!   makes no query set and writes, resolves and reads back no timestamp. Logging switched on makes the ring at the next
//!   tick; switched off, the tick drops it ([`Glass::follow_logging`]). A frame the scene model keeps or draws opens its
//!   timestamps at the start of the glass step, so `frame_gpu_ms` spans more than before the detail existed (`log=2`).
//!
//! With the switch off: no GPU object, no thread, no file write, no log file, and every panel keeps
//! today's look (`GlassPanel.glass` stays false).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use falcon_gpu::glass::{
    self, CurveShape, Frost, FrostCurve, GlassKit, GlassParams, GlassRenderer, GlassShape, GlassSource, GlassTile,
    HoverLook, RegionTile, Softness, Strength, Tint,
};
use i_slint_renderer_femtovg::backdrop as slint_backdrop;
use i_slint_backend_winit::WinitWindowAccessor;
use slint::wgpu_29::wgpu;
use slint::{ComponentHandle, Model};

use crate::frame_governor::{self, FrameSample, Governor};
use crate::glass_backdrop::{self, Backdrop, DSurface, Materials, Surface};
use crate::glass_step::{GlassQuality, GlassStep};
use crate::glass_registry::{self, GlassId, Patches, SceneHost};
use crate::i18n;
use crate::support::log_event;
use crate::ui;

// ── The rows ─────────────────────────────────────────────────────────────────────────────────────────
/// One Settings row: a stable key (the trial's file and the log line), the label a person reads, the
/// steps in order, and the starting step. The starting steps are the owner's choices; every label and
/// the other steps are the main session's picks (BRIEF-2 and its additions).
pub(crate) struct RowSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub steps: &'static [&'static str],
    pub start: usize,
}

// Step 3 (BRIEF-3): "Panels" and "Under the pointer" come first, above Rim width.
pub(crate) const LAYOUT: usize = 0;
pub(crate) const UNDER: usize = 1;
pub(crate) const GLOW: usize = 2;
pub(crate) const PILL_VALUES: usize = 3;
pub(crate) const PILL_GLASS: usize = 4;
pub(crate) const RIM: usize = 5;
pub(crate) const BEND: usize = 6;
pub(crate) const FROST: usize = 7;
pub(crate) const SOFTNESS: usize = 8;
pub(crate) const FROST_EDGE: usize = 9;
pub(crate) const FROST_CURVE: usize = 10;
pub(crate) const LIT_EDGE: usize = 11;
pub(crate) const SHEEN: usize = 12;
pub(crate) const TINT: usize = 13;
/// 13 November 2026: how the glass dims the picture under it: as the Tint row says (the older ways), or as a
/// darkened glass (each surface lets one share of the light through, at every brightness).
pub(crate) const DIMMING: usize = 14;
pub(crate) const TINT_EDGE: usize = 15;
pub(crate) const FRINGE: usize = 16;
pub(crate) const SHADOW: usize = 17;
pub(crate) const LOAD: usize = 18;
/// Brief 6 (branch `claude/glass-trial-ui`): how long the fullscreen line stays after the pointer leaves.
pub(crate) const LINE_LINGER: usize = 19;
/// Lane G, G4: Settings, the Review panel and the notifications panel on the glass ("Glass") or solid as
/// today ("Today's"), so the owner can compare.
pub(crate) const BIG_PANELS: usize = 20;
pub(crate) const N_ROWS: usize = 21;

/// The Dimming row's steps: the Tint row decides (the older ways, exactly as before the row), the fixed
/// darkened glass (40 % of the light through on panels and pills, 15 % on menus), or the adaptive darkened
/// glass (each surface as dark as the brightest part under it needs for white text to keep 3 to 1 on panels
/// and pills, 7 to 1 on menus).
pub(crate) const DIMMING_TINT_ROW: usize = 0;
#[cfg(test)]
pub(crate) const DIMMING_FIXED: usize = 1;
pub(crate) const DIMMING_ADAPTIVE: usize = 2;

/// The "Fullscreen line lingers" row's steps, in the reveal countdown's own unit (ticks of
/// `support::reveal_linger_frames`, 60 per second). The owner: "default at whatever linger time the old full
/// screen panels use"; today's card and peek use `reveal_linger_frames(reveal-linger-sec)` with the setting's
/// default 3 s, i.e. 180 ticks, so the row first started there; the two shorter and two longer steps are the
/// steps today's "Keep corner controls visible" setting offers (the builder's pick). Since revision 4 the row
/// starts at 1 s, the owner's choice (13 November 2026: "reduce the default fullscreen linger time from 3 to
/// 1s"); today's setting keeps its 3 s for today's fullscreen card, A/B Compare's fullscreen and the info button.
pub(crate) const LINE_LINGER_SECS: [i32; 5] = [1, 2, 3, 5, 10];

/// The Panels row's steps: today's corner cards (0), or the owner's two pills (BRIEF-3).
pub(crate) const LAYOUT_PILLS: usize = 1;
/// The Selection glow row's sizes (LIGHTBOX in `pill_glow.py`): (how far the lit patch reaches past the
/// count and past the last star, its half height, its corner radius, its edge's Gaussian sigma), logical
/// px. The row's name, the step names and Sketch / Largest are the main session's picks; LARGER is the
/// owner's choice, with its reach set by them: "I prefer the larger variant but bump it to 9px past the
/// marks" (12 November 2026).
pub(crate) const GLOW_SIZES: [(f32, f32, f32, f32); 3] = [(5.0, 12.0, 10.0, 2.5), (9.0, 14.0, 11.0, 4.0), (11.0, 16.0, 12.0, 6.0)];

/// The same row for the opened panel's light under its whole action row (LIGHTBOX ROW, the main session's
/// working layout): (how far it reaches past the Flag button and the last star, how far above and below
/// the 26 px row, its edge's Gaussian sigma), logical px; corner radius 12 (`panel_glow.py`).
pub(crate) const GLOW_ROW_SIZES: [(f32, f32, f32); 3] = [(5.0, 4.0, 2.5), (9.0, 6.0, 4.0), (11.0, 8.0, 6.0)];
pub(crate) const ROW_LIGHT_RADIUS: f32 = 12.0;
/// Brief 4, T6: the left pill's zoom button's backing (the darker patch under it), its level 0.30 as the owner chose
/// for that button in the Compare sketches; the rule is the owner's "C" of 16 November 2026 (a soft shoulder on brightness, `glass.wgsl` `backing`), after they found the old ceiling flattening the picture "like the 1st gen glass" (until then "ADAPTIVE, HELD BACK": a ceiling
/// at the level, never past 75 %). Its corner radius is the button's, read from the window's theme (brief 4, T7: `radius-ctrl`,
/// the JPG / RAW switch's), [`Scene::zoom_radius`].
pub(crate) const ZOOM_BACKING_V: f32 = 0.30;
/// The Flag and Reject buttons' corner radius (`Theme.radius-sm`), for their backings.
pub(crate) const BUTTON_RADIUS: f32 = 6.0;

/// The Pill values row (brief 4, T2): the right pill's three gaps round its exposure values, logical px:
/// (between two values, the name to the first value, the last value to the marks). "Sketch" is the pill
/// as built; the row name, the step names and the numbers are the main session's. The owner: "the
/// filename is cut short, see if you can make the other specs tighter so the filename has more spare
/// space". The window reads these three numbers for the width arithmetic, the pill's layout and its
/// room for the name (one source).
pub(crate) const PILL_GAPS: [(f32, f32, f32); 3] = [(18.0, 24.0, 30.0), (12.0, 16.0, 22.0), (9.0, 12.0, 16.0)];

/// The Pill glass row (brief 4, T4): the two pills' own bent rim, logical px; 0 = "As the panels" (the Rim
/// width and Bend rows). THIN n bends over n px with the edge shift 15.4 x n / 11 px (refraction
/// [`glass::THIN_REFRACTION`]); everything else of the pills' glass stays the panels'. The owner: "these
/// very thin panels/bars should use a thinner glass (less bend rim)", then "go with THIN 4", then
/// "correction: use THIN 6 instead" (12 November 2026); the row name and the other steps are the main
/// session's.
pub(crate) const PILL_RIMS: [f32; 4] = [0.0, 8.0, 6.0, 4.0];

/// The Under the pointer row's steps (the owner's codenames, `CODENAMES.md`).
pub(crate) const UNDER_SOLID: usize = 0;
pub(crate) const UNDER_CALM: usize = 1;
pub(crate) const UNDER_SNAP: usize = 2;
pub(crate) const UNDER_LIFT: usize = 3;

pub(crate) const ROWS: [RowSpec; N_ROWS] = [
    // Step 3: the two row names and Panels' starting step are the main session's picks (BRIEF-3); the
    // steps of the second row are the owner's own codenames for sketches they have seen, and its starting
    // step is the owner's choice: "for the hover, keep my snap idea" (SNAP: the tint to `glass::SNAP_TINT`,
    // 45 % since 13 November, 75 % before, under the whole surface while the pointer is on it).
    RowSpec { key: "panels", label: tr_noop!("Panels"), steps: &[tr_noop!("Today's"), tr_noop!("Pills")], start: LAYOUT_PILLS },
    RowSpec { key: "under_pointer", label: tr_noop!("Under the pointer"), steps: &[tr_noop!("Solid"), tr_noop!("Calm"), tr_noop!("Snap"), tr_noop!("Lift")], start: UNDER_SNAP },
    // The selection glow under the right pill's marks (LIGHTBOX): starts at Larger, the owner's choice.
    RowSpec { key: "selection_glow", label: tr_noop!("Selection glow"), steps: &[tr_noop!("Sketch"), tr_noop!("Larger"), tr_noop!("Largest")], start: 1 },
    // Brief 4, T2: the right pill's exposure values sit tighter so the file name has room (starts at Tighter).
    RowSpec { key: "pill_values", label: tr_noop!("Pill values"), steps: &[tr_noop!("Sketch"), tr_noop!("Tighter"), tr_noop!("Tightest")], start: 1 },
    // Brief 4, T4: the two pills wear a thinner glass; starts at Thin 6, the owner's choice.
    RowSpec { key: "pill_glass", label: tr_noop!("Pill glass"), steps: &[tr_noop!("As the panels"), tr_noop!("Thin 8"), tr_noop!("Thin 6"), tr_noop!("Thin 4")], start: 2 },
    RowSpec { key: "rim_width", label: tr_noop!("Rim width"), steps: &["8 px", "11 px", "13 px", "22 px"], start: 1 },
    RowSpec { key: "bend", label: tr_noop!("Bend"), steps: &[tr_noop!("Gentle"), tr_noop!("Strong")], start: 1 },
    RowSpec { key: "frost", label: tr_noop!("Frost"), steps: &[tr_noop!("None"), tr_noop!("Half"), tr_noop!("Two-way"), tr_noop!("Five")], start: 1 },
    RowSpec { key: "softness", label: tr_noop!("Softness"), steps: &[tr_noop!("Normal"), tr_noop!("Soft")], start: 1 },
    RowSpec {
        key: "frost_edge",
        label: tr_noop!("Frost at the edge"),
        steps: &[tr_noop!("Same"), "45%", "30%", "15%", "10%", "0%"],
        start: 4,
    },
    RowSpec {
        key: "frost_curve",
        label: tr_noop!("Frost curve"),
        steps: &[tr_noop!("Band, smooth"), tr_noop!("Band, late"), tr_noop!("Wide, smooth"), tr_noop!("Wide, early")],
        start: 3,
    },
    RowSpec { key: "lit_edge", label: tr_noop!("Lit edge"), steps: &[tr_noop!("Full"), tr_noop!("Half")], start: 1 },
    RowSpec { key: "sheen", label: tr_noop!("Sheen"), steps: &[tr_noop!("On"), tr_noop!("Off")], start: 1 },
    // Step 3: the owner, on the glass over bright foam, "the dim should happen earlier in the pipeline and
    // reacts directly to the image beneath it not a fill color", then "use dim first": "Dim first" (their
    // method, and the start by their choice) and "Dim first, thin tint" are new; the two step names and
    // offering the thin tint are the main session's; the built two stay to compare.
    RowSpec { key: "tint", label: tr_noop!("Tint"), steps: &[tr_noop!("Fixed"), tr_noop!("Follows brightness"), tr_noop!("Dim first"), tr_noop!("Dim first, thin tint")], start: 2 },
    // 13 November 2026: the owner, on the glass over bright parts, "it should dim every brightness, using the
    // correct curve, just like how a darkened glass does in real life", then "GLASS 40; GLASS 15": the
    // darkened glass (40 % of the light through on panels and pills, 15 % on menus, at every brightness). A
    // row of its own, so the Tint row keeps its four steps: "Tint row" = the Tint row decides, exactly as
    // before this row; "Fixed" = the darkened glass (the Tint row's step is then ignored: no fill). Then the
    // owner, on the sheet of window sizes: "24px with no cap", and "adaptive for menus too; backing stays as
    // it is": "Adaptive" = the darkened glass that measures the brightest part, 24 px across, under each
    // surface (the row's start). The row's name and its words are the main session's stand-ins. An older
    // file has no such key: it starts at the row's start, so no restart is needed.
    RowSpec { key: "dimming", label: tr_noop!("Dimming"), steps: &[tr_noop!("Tint row"), tr_noop!("Fixed"), tr_noop!("Adaptive")], start: DIMMING_ADAPTIVE },
    // The owner on these two (12 November): "try 30% 18%".
    RowSpec { key: "tint_edge", label: tr_noop!("Tint at the edge"), steps: &[tr_noop!("Same"), "60%", "30%", "0%"], start: 2 },
    RowSpec { key: "fringe", label: tr_noop!("Colour fringe"), steps: &[tr_noop!("Off"), tr_noop!("On")], start: 0 },
    RowSpec { key: "shadow", label: tr_noop!("Shadow"), steps: &["55%", "40%", "28%", "18%"], start: 3 },
    RowSpec { key: "load", label: tr_noop!("Load (stand-in for a weaker card)"), steps: &["x1", "x16", "x56"], start: 0 },
    // Brief 6: the fullscreen line's linger (the row's name is the brief's; the steps `LINE_LINGER_SECS`).
    // Revision 4 (13 November 2026, the owner): it starts at 1 s.
    RowSpec { key: "line_linger", label: tr_noop!("Fullscreen line lingers"), steps: &["1 s", "2 s", "3 s", "5 s", "10 s"], start: 0 },
    // Lane G, G4: the big panels on the glass, starting at Glass (the owner asked to try them); the row's name
    // and its two words are the main session's stand-ins. An older file has no such key: it starts at Glass.
    RowSpec { key: "big_panels", label: tr_noop!("Big panels"), steps: &[tr_noop!("Today's"), tr_noop!("Glass")], start: 1 },
];

/// Tint row step -> the renderer's tint.
const TINTS: [Tint; 4] = [Tint::Fixed, Tint::Dimmer, Tint::DimFirst, Tint::DimFirstThin];

/// Frost row step -> method.
const FROSTS: [Frost; 4] = [Frost::None, Frost::Half, Frost::TwoWay, Frost::Five];
/// Frost curve row step -> (width in rim depths, shape).
const CURVES: [(f32, CurveShape); 4] =
    [(1.0, CurveShape::Smooth), (1.0, CurveShape::Late), (2.0, CurveShape::Smooth), (2.0, CurveShape::Early)];
/// Load row step -> how many times the passes are drawn per update (a stand-in for a weaker card).
const LOADS: [u32; 3] = [1, 16, 56];

/// The switch, the chosen step of every row, and the right pill's pin (step 3: one value for the app,
/// not per folder; it starts off).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrialValues {
    pub on: bool,
    pub sel: [usize; N_ROWS],
    pub pin: bool,
    /// Brief 6: the fullscreen line's own pin ("pin off by default"). Kept apart from the right pill's: that
    /// one keeps a pill extended in the window, this one keeps a dark shade over the photo in fullscreen.
    pub line_pin: bool,
    /// The level the person picked by hand on the Glass quality switch (Settings > Display > Look; `glass_step`), saved in
    /// this file beside the Look's own. None while nothing is picked (a fresh install, a file without the key or with
    /// another word): the level is then the speed mode's ([`level_of_mode`]).
    pub quality: Option<GlassQuality>,
    /// The step every glass surface draws ([`params_for`] applies it). A pick's step once read from the file; otherwise
    /// Full until [`Glass::starting`] sets the speed mode's. After that [`Glass::set_step`] is the one setter.
    pub step: GlassStep,
}

impl Default for TrialValues {
    fn default() -> Self {
        let mut sel = [0; N_ROWS];
        for (i, r) in ROWS.iter().enumerate() {
            sel[i] = r.start;
        }
        // GL18 (the owner, 14 November 2026: "all 6 use your recommendation", the recommendation being "a
        // fresh install starts on the new glass"): the Look setting (Display > Look) starts on the new glass.
        // A saved choice is kept (`parse`): only a file that says `"on": false` is legacy blur.
        TrialValues { on: true, sel, pin: false, line_pin: false, quality: None, step: GlassStep::Full }
    }
}

/// The Glass quality level of the speed mode `mode` (Settings, "Turbo | Balanced | Eco | Custom"; the mode in use, as the
/// tick decides it: `browse_limits::frame_verdict`'s `mode_eff`), the level while nothing is picked by hand (the owner,
/// 6 December 2026, message 868: "B"): Efficient in Balanced and in Eco, Full in Turbo and in Custom.
pub(crate) fn level_of_mode(mode: u8) -> GlassQuality {
    match mode {
        crate::support::MODE_PERFORMANCE | crate::support::MODE_CUSTOM => GlassQuality::Full,
        _ => GlassQuality::Efficient,
    }
}

/// No speed mode handed to the glass yet (a glass made by [`Glass::with_values`]): the first one handed on sets the level
/// of a glass with nothing picked.
const MODE_NOT_SEEN: u8 = u8::MAX;

/// The level the switch shows for `v`: the one picked by hand, or the level of the step drawn.
fn shown_level(v: &TrialValues) -> GlassQuality {
    v.quality.unwrap_or(if v.step == GlassStep::Efficient { GlassQuality::Efficient } else { GlassQuality::Full })
}

/// How many rows stand off their starting step (`ROWS[i].start`), given each row's chosen step in the rows'
/// order: the card's part of the "(N changed)" of the fold "Customize new glass UI" in Settings, Developer
/// (`settings_quit::step_dev_fold_counts` reads the steps off the rows the window shows, and adds the five entries under
/// the card, `support::dev_glass_entries_changed`).
pub(crate) fn rows_changed(steps: impl IntoIterator<Item = usize>) -> i32 {
    ROWS.iter().zip(steps).filter(|(r, s)| r.start != *s).count() as i32
}

impl TrialValues {
    /// Sets one row's step, refusing a row or step that does not exist. True when it changed.
    pub fn pick(&mut self, row: usize, step: usize) -> bool {
        match ROWS.get(row) {
            Some(r) if step < r.steps.len() && self.sel[row] != step => {
                self.sel[row] = step;
                true
            }
            _ => false,
        }
    }

    /// The Panels row says Pills.
    pub fn pills(&self) -> bool {
        self.sel[LAYOUT] == LAYOUT_PILLS
    }

    /// Lane G, G4: the Big panels row says Glass.
    pub fn big_panels(&self) -> bool {
        self.sel[BIG_PANELS] == 1
    }

    /// What the glass does under the pointer, for the renderer: SNAP and LIFT change the glass; SOLID and
    /// CALM leave it alone (the panel's solid surface, or only its controls, answer instead).
    pub fn hover_look(&self) -> HoverLook {
        match self.sel[UNDER] {
            UNDER_SNAP => HoverLook::Snap { tint: glass::SNAP_TINT },
            UNDER_LIFT => HoverLook::Lift { stroke: glass::LIFT_STROKE, shadow: glass::LIFT_SHADOW },
            UNDER_SOLID | UNDER_CALM => HoverLook::None,
            _ => HoverLook::None,
        }
    }

    /// The Selection glow row's size: (reach, half height, corner radius, edge sigma), logical px.
    pub fn glow_size(&self) -> (f32, f32, f32, f32) {
        GLOW_SIZES[self.sel[GLOW].min(GLOW_SIZES.len() - 1)]
    }

    /// The Pill values row's gaps: (between values, name to the first value, last value to the marks).
    pub fn pill_gaps(&self) -> (f32, f32, f32) {
        PILL_GAPS[self.sel[PILL_VALUES].min(PILL_GAPS.len() - 1)]
    }

    /// The Pill glass row's rim for the two pills: none for "As the panels", else THIN n.
    pub fn pill_rim(&self) -> glass::ShapeRim {
        match PILL_RIMS[self.sel[PILL_GLASS].min(PILL_RIMS.len() - 1)] {
            d if d > 0.0 => glass::ShapeRim { depth: d, refraction: glass::THIN_REFRACTION },
            _ => glass::ShapeRim::default(),
        }
    }

    /// The renderer's tint: the Tint row's, or the darkened glass when the Dimming row says so (the Tint
    /// row's step is then ignored).
    pub fn tint(&self) -> Tint {
        if self.sel[DIMMING] == DIMMING_TINT_ROW {
            TINTS[self.sel[TINT]]
        } else {
            Tint::Glass
        }
    }

    /// The adaptive darkened glass's contrast for a material that keeps `ratio` (0 = the fixed glass or the
    /// older ways).
    pub fn contrast(&self, ratio: f64) -> f32 {
        if self.sel[DIMMING] == DIMMING_ADAPTIVE {
            ratio as f32
        } else {
            0.0
        }
    }

    /// Brief 6: the fullscreen line's linger, in reveal-countdown ticks.
    pub fn line_linger(&self) -> i32 {
        crate::support::reveal_linger_frames(LINE_LINGER_SECS[self.sel[LINE_LINGER].min(LINE_LINGER_SECS.len() - 1)])
    }


    /// The Selection glow row's size for the opened panel's row light: (reach, rise, edge sigma).
    pub fn row_glow_size(&self) -> (f32, f32, f32) {
        GLOW_ROW_SIZES[self.sel[GLOW].min(GLOW_ROW_SIZES.len() - 1)]
    }

    /// The values for the log line: `key=step` for every row, steps without spaces or commas.
    pub fn log_words(&self) -> String {
        ROWS.iter()
            .zip(self.sel.iter())
            .map(|(r, &s)| {
                let step: String = r.steps[s]
                    .chars()
                    .filter(|c| *c != ',')
                    .map(|c| if c == ' ' { '-' } else { c.to_ascii_lowercase() })
                    .collect();
                format!("{}={}", r.key, step)
            })
            .chain([format!("quality={} step={}", self.quality.map_or("mode", GlassQuality::word), self.step.word())])
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The renderer's parameters for the chosen steps, at a scale factor and with the tint colour already in
/// the output space. Softness applies to HALF (normal / soft) and to TWO-WAY (sigma 1.0 / 1.33 logical px). Then the
/// glass quality's step (`v.step`, [`GlassStep::apply`]): every glass surface's parameters are made here, in every frame,
/// so the step reaches them all.
pub(crate) fn params_for(v: &TrialValues, scale: f32, tint_rgb: [f32; 3]) -> GlassParams {
    let mut p = rows_params(v, scale, tint_rgb);
    v.step.apply(&mut p);
    p
}

/// SOFTEDGE (5 December 2026): the soft edge at the glass quality's step (the owner: "for the soft edge, include it if it
/// has similar performance gains in the ladder"; `agent_scratch/softedge/PRICE-SOFTEDGE.md`). Read in every frame by
/// `frame_edge`, so a pick reaches the edge in the next frame, as it reaches the glass.
pub(crate) fn edge_work(step: GlassStep) -> crate::soft_edge_wire::EdgeWork {
    use crate::soft_edge_wire::EdgeWork;
    match step {
        GlassStep::Full => EdgeWork::Full,
        GlassStep::Efficient => EdgeWork::Efficient,
    }
}

/// The rows' glass, before the glass quality's step.
fn rows_params(v: &TrialValues, scale: f32, tint_rgb: [f32; 3]) -> GlassParams {
    let s = &v.sel;
    let soft = s[SOFTNESS] == 1;
    let (width, shape) = CURVES[s[FROST_CURVE]];
    GlassParams {
        scale,
        depth: glass::RIM_DEPTHS[s[RIM]],
        strength: if s[BEND] == 0 { Strength::Gentle } else { Strength::Strong },
        frost: FROSTS[s[FROST]],
        softness: if soft { Softness::Soft } else { Softness::Normal },
        twoway_sigma: glass::TWOWAY_SIGMAS[usize::from(soft)],
        curve: FrostCurve { floor: glass::CURVE_FLOORS[s[FROST_EDGE]], width, shape },
        tint: v.tint(),
        prism: s[FRINGE] == 1,
        shadow: true,
        light: glass::LIGHTS[s[LIT_EDGE]],
        sheen: s[SHEEN] == 0,
        repeat: LOADS[s[LOAD]],
        tint_rgb,
        tint_floor: glass::TINT_FLOORS[s[TINT_EDGE]],
        shadow_a: glass::SHADOW_STRENGTHS[s[SHADOW]],
        // Set per draw from the panels drawn (the RAW / zoom panel lies under the loading scrim).
        scrim_skip: 0,
        // The look from the Under the pointer row; the amounts are set per draw from the key.
        hover_look: v.hover_look(),
        hover: [0.0; glass::MAX_SHAPES],
        // The selection glow, set per draw from the key (under the right pill while it is armed).
        lights: [glass::GlassLight::default(); glass::MAX_SHAPES],
        // The opened panel's button backings, set per draw from the key.
        backings: [glass::GlassBacking::default(); glass::MAX_SHAPES],
        // The two pills' own rim, set per draw from the key (the Pill glass row).
        rims: [glass::ShapeRim::default(); glass::MAX_SHAPES],
        // The panels' and pills' dim-first ceiling (the older Tint steps): white text keeps 3 to 1.
        ceiling: glass::E_BRIGHT_3,
        // The darkened glass (the Dimming row's "Fixed"): 40 % of the light through.
        transmission: glass::PANEL_TRANSMISSION,
        // The adaptive darkened glass (its "Adaptive"): white text keeps 3 to 1 over the brightest part.
        contrast: v.contrast(glass::PANEL_RATIO),
        ..GlassParams::default()
    }
}

/// Stage 5a: the real backdrop's two materials for the chosen rows (brief 5, A1). The pills' is the rows'
/// glass with the Pill glass row's thin rim (A/B Compare); the menus' is the same glass with frost x2 (a
/// 2.7 logical px Gaussian of the dimmed picture), the owner's choice for the menus and the floating EXIF
/// panels, and darker: on the fixed darkened glass 15 % of the light through (the owner's "GLASS 15", 13
/// November), on the adaptive one as dark as white text needs to keep 7 to 1 over the brightest part
/// under each surface, on the older Tint steps dim 7 (white text keeps 7 to 1).
pub(crate) fn materials_for(v: &TrialValues, scale: f32, tint_rgb: [f32; 3]) -> Materials {
    let pills = params_for(v, scale, tint_rgb);
    let menu = GlassParams {
        frost: Frost::TwoWay,
        twoway_sigma: glass::MENU_FROST_SIGMA,
        ceiling: glass::ceiling_for(glass::MENU_RATIO),
        transmission: glass::MENU_TRANSMISSION,
        contrast: v.contrast(glass::MENU_RATIO),
        ..pills
    };
    // The menus' glass chosen in Settings is the window's: the frame sets it (`Materials::with_menus`).
    Materials { menu, pills, pill_rim: v.pill_rim(), menus: glass_backdrop::MenuGlass::Today }
}

// ── The trial's own file ─────────────────────────────────────────────────────────────────────────────
pub(crate) const FILE_NAME: &str = "glass-trial.json";
pub(crate) const LOG_NAME: &str = "glass-perf.log";

/// The file's revision. Raised when a row's starting step becomes a new choice of the owner's, with
/// the row named in `RESTARTS`. A file written before that revision holds whatever step the earlier
/// build started at (every row is written on each save), which would hide the choice; so such a row
/// takes its starting step once. A step saved by this revision or a later one is kept.
pub(crate) const FILE_REV: u64 = 5;
/// The rows whose starting step changed, each with the revision that changed it. Revision 2
/// (12 November 2026): Tint starts at Dim first, Under the pointer at Snap. Revision 3 (13 November
/// 2026) adds the Dimming row and restarts nothing: a file without its key starts it at its start.
/// Revision 4 (13 November 2026): Fullscreen line lingers starts at 1 s (the owner: "reduce the default
/// fullscreen linger time from 3 to 1s"); a file of revision 3 or older takes 1 s once. Revision 5 (20 November 2026)
/// restarts none of today's rows.
pub(crate) const RESTARTS: &[(u64, &str)] = &[(2, "tint"), (2, "under_pointer"), (4, "line_linger")];

/// Reads the trial's file text. Anything that is not a JSON object gives the starting values (since GL18,
/// 14 November 2026, the switch on: the new glass); the switch is off (legacy blur) only for a literal `false`, the saved
/// choice, which is never changed; a row whose step is missing or unknown keeps its starting step, and so
/// does a row named in `RESTARTS` when the file is older than that revision. A key that names no row (one a removed
/// developer row wrote, such as `bars_no_photo` or `film_edge`) is ignored, and the next save leaves it out.
pub(crate) fn parse(text: &str) -> TrialValues {
    let mut v = TrialValues::default();
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(text) else {
        return v;
    };
    v.on = o.get("on").and_then(serde_json::Value::as_bool).unwrap_or(v.on);
    v.pin = o.get("pin").and_then(serde_json::Value::as_bool).unwrap_or(false);
    v.line_pin = o.get("line_pin").and_then(serde_json::Value::as_bool).unwrap_or(false);
    // The level picked by hand on the Glass quality switch: a file without it, or with any other word, has nothing
    // picked (the level follows the speed mode: `Glass::starting`).
    v.quality = o.get("quality").and_then(serde_json::Value::as_str).and_then(GlassQuality::of_word);
    if let Some(q) = v.quality {
        v.step = GlassStep::of(q);
    }
    // The builds before revisions wrote no number: revision 1.
    let rev = o.get("rev").and_then(serde_json::Value::as_u64).unwrap_or(1);
    if let Some(rows) = o.get("rows").and_then(serde_json::Value::as_object) {
        for (i, r) in ROWS.iter().enumerate() {
            if RESTARTS.iter().any(|&(since, key)| key == r.key && since > rev) {
                continue;
            }
            if let Some(k) = rows.get(r.key).and_then(serde_json::Value::as_str).and_then(|s| r.steps.iter().position(|t| *t == s))
            {
                v.sel[i] = k;
            }
        }
    }
    v
}

/// The file's text: its revision, the switch, the pins, the Glass quality level picked by hand (no `quality` key while
/// nothing is picked, so a file saved then reads as nothing picked again) and every row's step by its label.
pub(crate) fn serialize(v: &TrialValues) -> String {
    let mut rows = serde_json::Map::new();
    for (r, &s) in ROWS.iter().zip(v.sel.iter()) {
        rows.insert(r.key.to_string(), serde_json::Value::String(r.steps[s].to_string()));
    }
    let mut o = serde_json::Map::new();
    o.insert(
        "about".into(),
        serde_json::Value::String("Falcon's new glass: the Look setting and the detailed glass controls (Settings > DEVELOPER). Not part of settings.json.".into()),
    );
    o.insert("rev".into(), serde_json::Value::from(FILE_REV));
    o.insert("on".into(), serde_json::Value::Bool(v.on));
    o.insert("pin".into(), serde_json::Value::Bool(v.pin));
    o.insert("line_pin".into(), serde_json::Value::Bool(v.line_pin));
    if let Some(q) = v.quality {
        o.insert("quality".into(), serde_json::Value::String(q.word().into()));
    }
    o.insert("rows".into(), serde_json::Value::Object(rows));
    serde_json::to_string_pretty(&serde_json::Value::Object(o)).unwrap_or_default() + "\n"
}

/// The file at `path`; missing or unreadable = the starting values (GL18: the switch on, the new glass).
pub(crate) fn load_from(path: &Path) -> TrialValues {
    match std::fs::read(path) {
        Ok(b) if b.len() <= 64 * 1024 => parse(&String::from_utf8_lossy(&b)),
        _ => TrialValues::default(),
    }
}

/// The trial's file in Falcon's data folder.
pub(crate) fn file_path() -> Option<PathBuf> {
    crate::support::config_dir().map(|d| d.join(FILE_NAME))
}

// ── Launch: the file, and GPU timestamps for the log ─────────────────────────────────────────────────
struct Launch {
    values: TrialValues,
    path: Option<PathBuf>,
}

static LAUNCH: OnceLock<Launch> = OnceLock::new();
static ADAPTER: Mutex<Option<wgpu::AdapterInfo>> = Mutex::new(None);

/// Reads the trial's file once, before the GPU backend is chosen (so the window's first swapchain is
/// made copyable exactly when the new glass is chosen).
pub(crate) fn read_at_launch() {
    let l = LAUNCH.get_or_init(|| {
        let path = file_path();
        let values = path.as_deref().map(load_from).unwrap_or_default();
        Launch { values, path }
    });
    // Stage 5a: the window's swapchain is made copyable (the real backdrop's source) only while the new glass is
    // chosen; with legacy blur it is configured exactly as upstream Slint does.
    slint_backdrop::set_frame_copy_wanted(l.values.on);
}

fn launch_values() -> (TrialValues, Option<PathBuf>) {
    LAUNCH.get().map(|l| (l.values, l.path.clone())).unwrap_or((TrialValues::default(), file_path()))
}

/// GPU timestamps for the log, asked for at launch whatever the glass control and the logging switch say (lane Y, after
/// wave 5c; the laptop's first run had no GPU times all session because the new glass was chosen mid-session; logging
/// can be switched on at any time too, and asking costs nothing per frame): [`TIMESTAMPS`],
/// `TIMESTAMP_QUERY` (the ring) and `TIMESTAMP_QUERY_INSIDE_ENCODERS` (timestamps written by the encoder itself, which
/// only the ring's warm-up uses: [`warm_up`]). They are OPTIONAL features of Slint's device: the patched renderer adds
/// each one only when the adapter Slint's own selection picked offers it
/// (`slint_backdrop::set_optional_device_features`), so no adapter is probed (the stage 5a probe was a second wgpu
/// instance, about 13 ms of a Vulkan launch) and no adapter can make device creation fail. With legacy blur chosen
/// these are the one difference in the device: features nothing uses until the glass turns on. Called before the
/// backend is selected (`falcon_backend_selector`).
pub(crate) fn ask_for_timestamps() {
    slint_backdrop::set_optional_device_features(TIMESTAMPS);
}

/// Why a device has no GPU timestamps although they are asked for at every launch.
pub(crate) const NO_STAMPS: &str = "the graphics adapter does not offer GPU timestamps";

/// The optional device features Falcon asks for: the ring's timestamps, and the encoders' own for its warm-up.
pub(crate) const TIMESTAMPS: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

/// What the frame step does with the timestamp ring (REVIEW-5A finding 1): `(poll, collect)`. The device
/// is polled only while a read-back is MAPPING (`poll` takes the device's lock); the ring is collected
/// whenever any slot is not free, because wgpu also fires map callbacks inside every `queue.submit`, so
/// a slot is often MAPPED (or FAILED) by the time the frame step looks.
/// A3e (RULINGS-A3 row 9): the terms of the soft edge's condition (`Glass::edge_condition`), so each can be tested. No term
/// names a platform: a Mac whose title bar is inside the window runs the same condition as Windows (the owner, 7 December
/// 2026: "the mac must have consistent looks to the windows version, and the title bar is not an exception").
#[derive(Clone, Copy, Debug)]
pub(crate) struct EdgeTerms {
    /// the Look setting is on the new glass (the trial is on); off is legacy blur.
    pub glass: bool,
    /// The glass stopped for the session after an error.
    pub stopped: bool,
    /// The real backdrop is made and the edge has not fallen back.
    pub backdrop: bool,
    /// The window's frame can be read.
    pub readable: bool,
    /// The bars are on screen: not fullscreen, or still fading out of it or in again (`chrome-shown`).
    pub chrome_shown: bool,
    /// The window is hosted under the Mac's separate title bar (a separate window, which the window's own picture
    /// cannot reach under).
    pub mac_host: bool,
}

/// The soft edge is on exactly when every term allows it.
pub(crate) fn edge_condition_of(t: EdgeTerms) -> bool {
    t.glass && !t.stopped && t.backdrop && t.readable && t.chrome_shown && !t.mac_host
}

pub(crate) fn ring_work(states: &[u8]) -> (bool, bool) {
    (states.contains(&MAPPING), states.iter().any(|s| *s != FREE))
}

/// The ring's slot states, for tests.
#[cfg(test)]
pub(crate) const RING_STATES: [u8; 5] = [FREE, RECORDING, MAPPING, MAPPED, FAILED];

/// The adapter Slint's device was built on (named at RenderingSetup), for the log's start line.
pub(crate) fn note_adapter(info: wgpu::AdapterInfo) {
    if let Ok(mut a) = ADAPTER.lock() {
        *a = Some(info);
    }
}

fn poll_ready<F: std::future::Future>(fut: F) -> Option<F::Output> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(fut).poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

// ── The trial's writer thread ────────────────────────────────────────────────────────────────────────
enum IoMsg {
    Values { path: PathBuf, text: String },
    Log { path: PathBuf, text: String },
}

/// One background thread, started on the first write. The UI thread only sends; a failed write is
/// logged once and never reaches the app.
#[derive(Default)]
struct Io {
    tx: Option<std::sync::mpsc::Sender<IoMsg>>,
    dead: bool,
}

impl Io {
    fn send(&mut self, m: IoMsg) {
        if self.tx.is_none() && !self.dead {
            let (tx, rx) = std::sync::mpsc::channel();
            match std::thread::Builder::new().name("glass-trial-io".into()).spawn(move || io_loop(rx)) {
                Ok(_) => self.tx = Some(tx),
                Err(e) => {
                    self.dead = true;
                    log_event(&format!("new glass: could not start its writer ({e}); nothing is saved this session"));
                }
            }
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(m);
        }
    }
}

fn io_loop(rx: std::sync::mpsc::Receiver<IoMsg>) {
    let mut warned = false;
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        while let Ok(m) = rx.try_recv() {
            batch.push(m);
        }
        // Only the newest values are written; every log line is kept, in order.
        let newest = batch.iter().rposition(|m| matches!(m, IoMsg::Values { .. }));
        for (i, m) in batch.into_iter().enumerate() {
            let r = match m {
                IoMsg::Values { path, text } if Some(i) == newest => write_values(&path, &text),
                IoMsg::Values { .. } => Ok(()),
                IoMsg::Log { path, text } => append(&path, &text),
            };
            if let Err(e) = r {
                if !warned {
                    warned = true;
                    log_event(&format!("new glass: a write failed ({e}); the app is unaffected"));
                }
            }
        }
    }
}

fn write_values(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::support::write_atomic(path, text.as_bytes())
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(text.as_bytes())
}

// ── The frame plan (pure: no GPU, no Slint) ──────────────────────────────────────────────────────────
/// The floating panels that take the glass, in the canvas's packing order (step 3 adds the two pills).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    Info,
    Raw,
    Mag,
    InfoStub,
    Cull,
    LeftPill,
    RightPill,
}

pub(crate) const PANELS: [Panel; 7] =
    [Panel::Info, Panel::Raw, Panel::Mag, Panel::InfoStub, Panel::Cull, Panel::LeftPill, Panel::RightPill];

/// A panel's rectangle in stage logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The photo under the panels, as the key sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PhotoId {
    /// The stage's own GPU texture (its identity is the key).
    Gpu(wgpu::Texture),
    /// A CPU picture on the stage (the 256 px thumbnail stand-in, an animated image's frame), uploaded
    /// into the trial's own texture. The number changes on every upload, because that texture's
    /// identity does not.
    Cpu(u64),
}

/// What lies under the panels this frame, read from the window (`T` is the photo's identity:
/// [`PhotoId`] in the app, a plain number in tests).
#[derive(Clone, Debug)]
pub(crate) struct Scene<T> {
    /// Why the stage cannot be read this frame (A/B Compare, the empty state, a failed or unsupported
    /// file), or None.
    pub blocked: Option<&'static str>,
    /// The photo: a GPU texture or a CPU picture the trial uploads; None when the stage shows nothing
    /// it can read (no picture, or a picture without pixels).
    pub photo: Option<T>,
    /// The zoom detail tile, when one is drawn: its texture (None if it is not on the GPU) and its
    /// rectangle (window device px).
    pub region: Option<(Option<T>, [f32; 4])>,
    /// Where the photo is drawn (window device px).
    pub photo_rect: [f32; 4],
    /// The mounted panels and their rectangles (stage logical px).
    pub panels: Vec<(Panel, Rect)>,
    /// Step 3: each surface's hover amount as it pushes it (0..1, eased with today's hover timing; a
    /// panel missing here is at 0).
    pub hover: Vec<(Panel, f32)>,
    /// Step 3, the selection glow: the lit patch under the right pill's marks while a selection is armed
    /// (stage logical px, as the pill pushes it), or None.
    pub light: Option<Rect>,
    /// Step 3, the opened panel: the Flag and Reject buttons' rectangles for their adaptive backings
    /// (idle), and the light under its whole action row (armed); stage logical px, or None.
    pub backing: Option<[Rect; 2]>,
    pub row_light: Option<Rect>,
    /// Brief 4, T6: the left pill's zoom button (stage logical px) for its backing, or None, and its
    /// corner radius (logical px; T7: the switch's beside it).
    pub zoom_backing: Option<Rect>,
    pub zoom_radius: f32,
    /// The stage's top-left in the window (logical px).
    pub stage_origin: [f32; 2],
    pub scale: f32,
    /// The panels' corner radius (logical px).
    pub radius: f32,
    /// The stage colour and the tint colour, encoded 0..1 in the output space.
    pub outside: [f32; 3],
    pub tint: [f32; 3],
    /// The loading scrim as drawn this frame (rgb + alpha, encoded 0..1; all 0 when there is none).
    pub scrim: [f32; 4],
}

/// Everything the canvas depends on: equal keys = nothing to draw.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Key<T> {
    photo: T,
    region: Option<(T, [f32; 4])>,
    photo_rect: [f32; 4],
    shapes: Vec<(Panel, GlassShape)>,
    /// Each shape's hover amount while the Under the pointer row changes the glass (SNAP, LIFT); all 0
    /// otherwise, so SOLID and CALM never redraw for the pointer.
    hover: Vec<f32>,
    /// The selection glow's patch (window device px) while the right pill is drawn armed.
    light: Option<[f32; 4]>,
    /// The opened panel's two button backings and its row light (window device px), while it is drawn.
    backing: Option<[[f32; 4]; 2]>,
    row_light: Option<[f32; 4]>,
    /// The left pill's zoom button's backing (window device px), while the pill is drawn, and its
    /// corner radius (logical px).
    zoom_backing: Option<[f32; 4]>,
    zoom_radius: f32,
    scale: f32,
    outside: [f32; 3],
    tint: [f32; 3],
    scrim: [f32; 4],
    sel: [usize; N_ROWS],
    /// The glass quality's step (`glass_step`): a new step draws again.
    step: GlassStep,
}

// One plan per frame, made and consumed on the stack and never stored in bulk, so the size difference
// (the key grew past clippy's bar with step 3's two rows) costs nothing worth a box.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Plan<T> {
    /// No panel that takes the glass is mounted.
    Idle,
    /// Today's look for this frame, and why.
    Fallback(&'static str),
    /// The canvas already holds exactly this.
    Keep,
    /// Draw for this key.
    Draw(Key<T>),
}

/// A panel's shape in window device px.
pub(crate) fn shape_of(r: Rect, origin: [f32; 2], scale: f32, radius: f32) -> GlassShape {
    GlassShape {
        x: (origin[0] + r.x) * scale,
        y: (origin[1] + r.y) * scale,
        w: r.w * scale,
        h: r.h * scale,
        radius: radius * scale,
    }
}

#[cfg(test)]
use crate::soft_edge_wire::contain;

/// Decides this frame. `last` is the key the canvas was last drawn for.
pub(crate) fn plan<T: Clone + PartialEq>(scene: &Scene<T>, values: &TrialValues, last: Option<&Key<T>>) -> Plan<T> {
    #[cfg(test)]
    PLANS.with(|c| c.set(c.get() + 1));
    let panels: Vec<(Panel, Rect)> = scene.panels.iter().copied().filter(|(_, r)| r.w > 0.0 && r.h > 0.0).collect();
    if panels.is_empty() {
        return Plan::Idle;
    }
    if let Some(why) = scene.blocked {
        return Plan::Fallback(why);
    }
    let Some(photo) = scene.photo.clone() else {
        return Plan::Fallback("the stage shows no picture the glass can read");
    };
    let region = match &scene.region {
        None => None,
        Some((Some(t), rect)) => Some((t.clone(), *rect)),
        Some((None, _)) => return Plan::Fallback("the zoom detail tile is not a GPU texture"),
    };
    let key = Key {
        photo,
        region,
        photo_rect: scene.photo_rect,
        shapes: panels
            .iter()
            .map(|(p, r)| (*p, shape_of(*r, scene.stage_origin, scene.scale, scene.radius)))
            .collect(),
        hover: panels
            .iter()
            .map(|(p, _)| match values.hover_look() {
                HoverLook::None => 0.0,
                _ => scene.hover.iter().find(|(q, _)| q == p).map_or(0.0, |(_, h)| h.clamp(0.0, 1.0)),
            })
            .collect(),
        light: match scene.light {
            Some(r) if panels.iter().any(|(p, _)| *p == Panel::RightPill) && r.w > 0.0 && r.h > 0.0 => {
                let s = shape_of(r, scene.stage_origin, scene.scale, 0.0);
                Some([s.x, s.y, s.w, s.h])
            }
            _ => None,
        },
        backing: match scene.backing {
            Some(b) if panels.iter().any(|(p, _)| *p == Panel::Info) => Some(b.map(|r| {
                let s = shape_of(r, scene.stage_origin, scene.scale, 0.0);
                [s.x, s.y, s.w, s.h]
            })),
            _ => None,
        },
        row_light: match scene.row_light {
            Some(r) if panels.iter().any(|(p, _)| *p == Panel::Info) && r.w > 0.0 && r.h > 0.0 => {
                let s = shape_of(r, scene.stage_origin, scene.scale, 0.0);
                Some([s.x, s.y, s.w, s.h])
            }
            _ => None,
        },
        zoom_backing: match scene.zoom_backing {
            Some(r) if panels.iter().any(|(p, _)| *p == Panel::LeftPill) && r.w > 0.0 && r.h > 0.0 => {
                let s = shape_of(r, scene.stage_origin, scene.scale, 0.0);
                Some([s.x, s.y, s.w, s.h])
            }
            _ => None,
        },
        zoom_radius: scene.zoom_radius,
        scale: scene.scale,
        outside: scene.outside,
        tint: scene.tint,
        scrim: scene.scrim,
        sel: values.sel,
        step: values.step,
    };
    if last == Some(&key) {
        Plan::Keep
    } else {
        Plan::Draw(key)
    }
}

/// The renderer's parameters for one draw: the rows' ([`params_for`]) plus what the key says per shape.
pub(crate) fn params_for_key<T>(v: &TrialValues, key: &Key<T>, scale: f32, tint_rgb: [f32; 3]) -> GlassParams {
    let mut params = params_for(v, scale, tint_rgb);
    // Step 3: each shape's hover amount (all 0 unless the Under the pointer row is SNAP or LIFT).
    for (i, h) in key.hover.iter().enumerate().take(glass::MAX_SHAPES) {
        params.hover[i] = *h;
    }
    // Step 3, the selection glow, under the right pill while it is armed.
    if let (Some(l), Some(i)) = (key.light, key.shapes.iter().position(|(p, _)| *p == Panel::RightPill)) {
        if i < glass::MAX_SHAPES {
            params.lights[i] = light_for(l, v.glow_size(), scale);
        }
    }
    // Step 3, the opened panel: its buttons' adaptive backings (idle) and the light under its row (armed).
    if let Some(i) = key.shapes.iter().position(|(p, _)| *p == Panel::Info).filter(|i| *i < glass::MAX_SHAPES) {
        if let Some(rects) = key.backing {
            params.backings[i] = glass::GlassBacking {
                rects,
                v: glass::BACKING_V,
                radius: BUTTON_RADIUS * scale,
                cap: glass::BACKING_CAP,
            };
        }
        if let Some(l) = key.row_light {
            let (grow, rise, soft) = v.row_glow_size();
            params.lights[i] = light_for(l, (grow, rise, ROW_LIGHT_RADIUS, soft), scale);
        }
    }
    // Brief 4, T6: the left pill's zoom button, its held-back backing (one rectangle; the second has no size).
    if let (Some(r), Some(i)) = (key.zoom_backing, key.shapes.iter().position(|(p, _)| *p == Panel::LeftPill)) {
        if i < glass::MAX_SHAPES {
            params.backings[i] = glass::GlassBacking {
                rects: [r, [0.0; 4]],
                v: [ZOOM_BACKING_V; 2],
                radius: key.zoom_radius * scale,
                cap: glass::BACKING_CAP,
            };
        }
    }
    // Brief 4, T4: the two pills wear the Pill glass row's rim; every other shape keeps the panels'.
    let rim = v.pill_rim();
    for (i, (p, _)) in key.shapes.iter().enumerate().take(glass::MAX_SHAPES) {
        if matches!(p, Panel::LeftPill | Panel::RightPill) {
            params.rims[i] = rim;
        }
    }
    // The RAW / zoom panel is painted BEFORE the loading scrim, so the scrim lies over its glass:
    // its glass reads the stage without the scrim. Every other panel is painted after the scrim.
    for (i, (p, _)) in key.shapes.iter().enumerate() {
        if *p == Panel::Raw {
            params.scrim_skip |= 1 << i;
        }
    }
    params
}

/// Where a tile goes, as the panel's slot: drawn for `r` (the panel's report, window logical px: the markup compares the
/// slot with that very report), tile `t` of the canvas, placed in the stage (stage logical px, where the panel's picture
/// lies).
pub(crate) fn slot_for(r: Rect, t: GlassTile, origin: [f32; 2], scale: f32, gen: i32) -> ui::GlassSlot {
    ui::GlassSlot {
        on: true,
        fx: r.x,
        fy: r.y,
        fw: r.w,
        fh: r.h,
        clip_x: t.canvas[0] as i32,
        clip_y: t.canvas[1] as i32,
        clip_w: t.canvas[2] as i32,
        clip_h: t.canvas[3] as i32,
        x: t.stage_origin[0] as f32 / scale - origin[0],
        y: t.stage_origin[1] as f32 / scale - origin[1],
        w: t.canvas[2] as f32 / scale,
        h: t.canvas[3] as f32 / scale,
        gen,
    }
}

/// The canvas size for the largest state the panels take at this stage size and scale (the info panel
/// at the stage's height and its widest armed width, the RAW / zoom panel, both stubs, the fullscreen
/// card), so it is made once and reused; it only grows if a real state ever needs more.
pub(crate) fn canvas_for(stage_h: f32, scale: f32, radius: f32, current: &[GlassShape]) -> (u32, u32) {
    let s = |w: f32, h: f32| GlassShape { x: 0.0, y: 0.0, w: w * scale, h: h * scale, radius: radius * scale };
    // The info panel's widest measured state (armed, four-digit counts: 414); a wider real one is in
    // `current` and wins. Step 3: the two pills, the left one with a long converting colour tag and the
    // right one extended with a long name (a wider real one wins here too).
    let info_w = 414.0f32;
    let worst = [
        s(info_w, stage_h.max(120.0)),
        s(163.0, 200.0),
        s(40.0, 40.0),
        s(40.0, 40.0),
        s(info_w, 80.0),
        s(420.0, 34.0),
        s(760.0, 34.0),
    ];
    let a = glass::canvas_size_for(&worst, scale, PACK_W);
    let b = glass::canvas_size_for(current, scale, PACK_W);
    let round = |v: u32| v.div_ceil(64) * 64;
    (round(a.0.max(b.0)), round(a.1.max(b.1)))
}

const PACK_W: u32 = 2048;

// ── GPU timestamps for the log (only on a device that has them, only while logging is on) ───────────
const MAX_GLASS_QUERIES: u32 = 2 * 8 * 56; // passes (the adaptive glass's five measuring passes and three) x repeats, at most
/// Where a set's results start in the read-back: each set at an offset wgpu's resolve accepts.
const fn aligned(queries: u32) -> u64 {
    (queries as u64 * 8).div_ceil(wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT) * wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT
}
const RESOLVE_GLASS_AT: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;
/// Stage 5a: the real backdrop's marks (start and end per surface) and where they resolve.
const MAX_D_QUERIES: u32 = 2 * glass::MAX_SHAPES as u32;
const RESOLVE_D_AT: u64 = RESOLVE_GLASS_AT + aligned(MAX_GLASS_QUERIES);
/// The glass log's detail (18 November 2026, every part of a frame): the parts' set
/// (a big panel's frost, list fade and blocks; C2's measure and overlay; the side band's and the show edge's composer:
/// `glass_backdrop::Part`), the UI renderer's render passes (a start and an end each), and one set shared by the ring
/// for the renderer's flush before the frame's `BeforeRendering` (Slint's clear), and where each resolves.
const MAX_PART_QUERIES: u32 = 128;
const MAX_UI_QUERIES: u32 = 2 * 512;
const MAX_PRE_QUERIES: u32 = 2 * 16;
const RESOLVE_PARTS_AT: u64 = RESOLVE_D_AT + aligned(MAX_D_QUERIES);
const RESOLVE_UI_AT: u64 = RESOLVE_PARTS_AT + aligned(MAX_PART_QUERIES);
const RESOLVE_PRE_AT: u64 = RESOLVE_UI_AT + aligned(MAX_UI_QUERIES);
const RESOLVE_SIZE: u64 = RESOLVE_PRE_AT + aligned(MAX_PRE_QUERIES);
const STAMP_SLOTS: usize = 4;
const FREE: u8 = 0;
const RECORDING: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;
const FAILED: u8 = 4;

/// The glass log: one flush of the UI renderer in a measured frame: the indices of its first pass's start and of its
/// last pass's end (None: none of its passes was timed), and its render passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiFlush {
    pub first: Option<u32>,
    pub last: Option<u32>,
    pub passes: u32,
}

/// The glass log's detail (the laptop log, B1): one render pass of the UI renderer in a measured frame, beside its flush's
/// `first`/`last`: the flush it belongs to (its place in the frame's flushes; 0 for the clear's), the index of its start
/// stamp (its end is the next; None: not timed, the set was full), and what it drew (the vendored renderer's record).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PassRec {
    pub flush: u32,
    pub q: Option<u32>,
    pub info: slint_backdrop::PassInfo,
}

/// Where the pass now being recorded goes (set by `UiSource::pass`, taken by `pass_ended`).
#[derive(Clone, Copy, Debug)]
struct PassAt {
    pre: bool,
    flush: u32,
    q: Option<u32>,
}

/// The glass log: what the UI renderer's timestamp source (`UiSource`) records on this thread while a ring exists.
#[derive(Default)]
struct UiLog {
    /// The measured frame's set for the renderer's passes (None: no frame is measured now), its indices used, its
    /// flushes, and whether a pass found the set full.
    open: Option<wgpu::QuerySet>,
    n: u32,
    flushes: Vec<UiFlush>,
    overflow: bool,
    /// The ring's set for the flush that comes before a frame's `BeforeRendering` (Slint's clear), its indices used, that
    /// flush, and whether it belongs to the frame now being drawn (cleared at every frame's end).
    pre: Option<wgpu::QuerySet>,
    pre_n: u32,
    pre_flush: UiFlush,
    pre_valid: bool,
    /// A frame is running and is not measured (its `BeforeRendering` opened no slot): none of its passes takes an index
    /// until its end (`ui_frame_ended`).
    unmeasured: bool,
    /// The laptop log (B1): the measured frame's passes and the clear flush's, and the pass being recorded.
    recs: Vec<PassRec>,
    pre_recs: Vec<PassRec>,
    cur: Option<PassAt>,
}

/// The thread's [`UiLog`]. A thread that ends with the ring still set (its `Stamps` never dropped) LEAKS the log's
/// query sets instead of destroying them: a thread-local's destructor runs at the thread's exit (on Windows under the
/// loader lock), and destroying graphics objects there can hang that exit (a row whose ring was not dropped did).
/// `Stamps`'s `Drop` clears the log the ordinary way.
struct UiLogCell(RefCell<UiLog>);

impl Drop for UiLogCell {
    fn drop(&mut self) {
        std::mem::forget(std::mem::take(self.0.get_mut()));
    }
}

thread_local! {
    static UI_LOG: UiLogCell = UiLogCell(RefCell::new(UiLog::default()));
    /// Query sets the glass log made on this thread (the "no ring while logging is off" row counts them).
    static QUERY_SETS_MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Tests: Diagnostic logging as the glass log sees it on this thread (the log written at all, and the timestamp ring
    /// made), whatever the setting says (None: as it says).
    static DETAIL_FOR_TESTS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static PLANS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Query sets the glass log has made on this thread (tests).
#[cfg(test)]
pub(crate) fn query_sets_made() -> u32 {
    QUERY_SETS_MADE.with(|c| c.get())
}

/// Tests: the glass log and its timestamp ring on this thread (None: Diagnostic logging decides, as in the app).
#[cfg(test)]
pub(crate) fn set_detail_for_tests(on: Option<bool>) {
    DETAIL_FOR_TESTS.with(|c| c.set(on));
}

/// Tests: how often `plan` has run on this thread.
#[cfg(test)]
pub(crate) fn plans_worked() -> u32 {
    PLANS.with(|c| c.get())
}

/// Whether Diagnostic logging is on (the setting `falcon.log` follows): whether the glass log is written at all
/// ([`log_target`]) and whether the timestamp ring exists ([`Glass::ring_wanted`]).
pub(crate) fn detail_wanted() -> bool {
    #[cfg(test)]
    if let Some(on) = DETAIL_FOR_TESTS.with(|c| c.get()) {
        return on;
    }
    crate::support::diagnostic_logging_enabled()
}

/// Where a glass log line goes now: `glass-perf.log`, only while Falcon's logging is on (the owner, 3 December 2026:
/// "only when logging is on"); None with logging off or without a log folder. Every write to the file asks here first.
fn log_target(log: Option<&PathBuf>) -> Option<PathBuf> {
    if !detail_wanted() {
        return None;
    }
    log.cloned()
}

/// The grey line at the top of Settings, Developer, "Customize new glass UI". It says what is true: the log is written
/// only while Diagnostic logging is on (the owner, 3 December 2026, message 788: "The other way"), and after an error
/// "see the log" only when the reason was written there.
pub(crate) fn note_text(stopped: bool, stop_logged: bool) -> String {
    let mut s = tr_format!("Logs its cost to {log} in Falcon's log folder while Diagnostic logging is on.", log = LOG_NAME);
    if stopped {
        s.push_str(if stop_logged {
            i18n::tr(" Stopped for this session after an error: see the log.")
        } else {
            i18n::tr(" Stopped for this session after an error.")
        });
    }
    s
}

/// The next pass's two indices of a set of `cap` with `n` used, recorded in `flush`; None (and `overflow`) when full.
pub(crate) fn ui_take(n: &mut u32, cap: u32, flush: &mut UiFlush, overflow: &mut bool) -> Option<(u32, u32)> {
    flush.passes += 1;
    if *n + 2 > cap {
        *overflow = true;
        return None;
    }
    let at = *n;
    *n += 2;
    flush.first.get_or_insert(at);
    flush.last = Some(at + 1);
    Some((at, at + 1))
}

/// The glass log's source of timestamp writes for the UI renderer's render passes (installed with the ring, taken away
/// with it): a pass of a measured frame is written into that frame's set; the flush before
/// `BeforeRendering` (no frame open yet) into the ring's shared set, which the frame then takes; a pass of a frame that
/// is not measured, into none.
struct UiSource;

impl slint_backdrop::PassTimestamps for UiSource {
    fn flush(&mut self) {
        UI_LOG.with(|l| {
            let mut l = l.0.borrow_mut();
            if l.open.is_some() {
                l.flushes.push(UiFlush::default());
            } else if !l.unmeasured {
                l.pre_n = 0;
                l.pre_flush = UiFlush::default();
                l.pre_valid = true;
                l.pre_recs.clear();
            }
        });
    }

    fn pass(&mut self) -> Option<(wgpu::QuerySet, u32, u32)> {
        UI_LOG.with(|l| {
            let l = &mut *l.0.borrow_mut();
            l.cur = None;
            if let Some(set) = l.open.clone() {
                if l.flushes.is_empty() {
                    l.flushes.push(UiFlush::default());
                }
                let k = l.flushes.len() as u32 - 1;
                let f = l.flushes.last_mut().expect("one above");
                let taken = ui_take(&mut l.n, MAX_UI_QUERIES, f, &mut l.overflow);
                l.cur = Some(PassAt { pre: false, flush: k, q: taken.map(|(a, _)| a) });
                taken.map(|(a, b)| (set, a, b))
            } else if l.unmeasured {
                None
            } else {
                let set = l.pre.clone()?;
                let mut full = false;
                let taken = ui_take(&mut l.pre_n, MAX_PRE_QUERIES, &mut l.pre_flush, &mut full);
                l.cur = Some(PassAt { pre: true, flush: 0, q: taken.map(|(a, _)| a) });
                taken.map(|(a, b)| (set, a, b))
            }
        })
    }

    /// The laptop log (B1): the pass `pass` placed has ended; its record goes beside its flush.
    fn pass_ended(&mut self, info: &slint_backdrop::PassInfo) {
        UI_LOG.with(|l| {
            let l = &mut *l.0.borrow_mut();
            if let Some(at) = l.cur.take() {
                let rec = PassRec { flush: at.flush, q: at.q, info: *info };
                if at.pre {
                    l.pre_recs.push(rec);
                } else {
                    l.recs.push(rec);
                }
            }
        });
    }
}

/// The glass log: the UI renderer's flushes so far in the frame being measured (the ordinal the next flush will have),
/// for the backdrop's frame copies; None when no frame is measured.
pub(crate) fn ui_flush_ordinal() -> Option<u32> {
    UI_LOG.with(|l| {
        let l = l.0.borrow();
        l.open.as_ref().map(|_| l.flushes.len() as u32)
    })
}

/// The laptop log (B2): command encoders made on this thread through `falcon_gpu::submits::encoder`, and the UI
/// renderer's flushes with commands (one encoder each; only the drawing thread flushes it in the app).
fn encoders_now() -> (u64, u64) {
    (falcon_gpu::submits::encoders_mine(), slint_backdrop::ui_flushes())
}

/// The glass log: queue submits made on this thread (the app's and falcon-gpu's, and the UI renderer's own), and by
/// every other thread.
fn submits_now() -> (u64, u64) {
    let mine = falcon_gpu::submits::mine();
    (mine + slint_backdrop::submits(), falcon_gpu::submits::all() - mine)
}

struct StampSlot {
    frame: wgpu::QuerySet,
    glass: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    glass_n: u32,
    /// Stage 5a: the real backdrop's marks in this frame: the set, how many were written, and which
    /// surface each pair belongs to.
    d: wgpu::QuerySet,
    d_n: u32,
    d_marks: Vec<(Surface, u32)>,
    /// A3c: the soft edge's marks in the same set: the band markers' pairs, and the side band's when it was
    /// drawn this frame.
    e_marks: Vec<u32>,
    e_side: Option<u32>,
    /// The glass log's detail (18 November 2026): the parts' set, its indices written (`glass_backdrop::FIRST_PART` up
    /// to it) and what each part bounds; the UI renderer's set, its indices written and its flushes, whether it ran
    /// full, and the flush before `BeforeRendering` this frame took from the ring's shared set (with its indices
    /// written); the submits on this thread and on the others when the frame opened, and their counts in the frame.
    parts: wgpu::QuerySet,
    parts_n: u32,
    spans: Vec<glass_backdrop::Span>,
    ui: wgpu::QuerySet,
    ui_n: u32,
    ui_flushes: Vec<UiFlush>,
    ui_overflow: bool,
    pre: Option<UiFlush>,
    pre_n: u32,
    submits0: (u64, u64),
    submits: Option<(u64, u64)>,
    /// The laptop log (B1, B2): the frame's passes and the clear flush's, and the drawing thread's command encoders when
    /// the frame opened (the app's through `falcon_gpu::submits::encoder`, the UI renderer's flushes) and in the frame.
    ui_recs: Vec<PassRec>,
    pre_recs: Vec<PassRec>,
    encoders0: (u64, u64),
    encoders: Option<u64>,
    /// The frame-rate judge (`frame_governor`): when the frame ended and whether it was interactive at its start.
    gov: Option<(Instant, bool)>,
}

/// The timestamp ring: made only while Diagnostic logging is on (the glass log is written only then, and nothing else
/// reads a time), dropped when it goes off ([`Glass::follow_logging`]); it always carries the glass log's detail.
struct Stamps {
    period_ns: f64,
    slots: Vec<StampSlot>,
    /// The slot opened in this frame's `BeforeRendering`, closed in its `AfterRendering`.
    open: Option<usize>,
    /// The shared set of the UI renderer's flush before `BeforeRendering`.
    pre: wgpu::QuerySet,
    /// The main window's renderer on this ring's device, including its clear before BeforeRendering.
    ui_renderer: Option<slint_backdrop::PassTimestampTarget>,
    /// The frame-rate judge: the frames read back since the glass step last took them.
    gov_fed: Vec<FrameSample>,
    /// Detailed slots in draw order. A frame without a slot never enters the queue.
    read_order: VecDeque<usize>,
    /// Tests: every query set the ring made, with its capacity (the warm-up's list).
    #[cfg(test)]
    sets: Vec<(wgpu::QuerySet, u32)>,
}

impl Drop for Stamps {
    /// The ring goes (the glass off, a new device, a failed read-back, logging switched off): the UI renderer's passes
    /// carry no timestamp writes from here on.
    fn drop(&mut self) {
        if let Some(renderer) = &self.ui_renderer {
            renderer.set(None);
        }
        UI_LOG.with(|l| *l.0.borrow_mut() = UiLog::default());
    }
}

/// The ring's warm-up on a device that writes timestamps from the encoder itself (fix 1 of the measuring job's review):
/// every index of sets of these capacities exactly once, as (the set's place in `caps`, the index).
pub(crate) fn warm_writes(caps: &[u32]) -> Vec<(usize, u32)> {
    caps.iter().enumerate().flat_map(|(k, &cap)| (0..cap).map(move |i| (k, i))).collect()
}

/// The ring's warm-up on a device without the encoders' timestamps (the fall back): the empty passes that write every
/// index of sets of these capacities once, as (the set's place in `caps`, the pass's start index, its end index). wgpu
/// wants two different indices in one pass, so each pass takes the next two; an odd capacity's last index is taken by a
/// pass on its last two (the one before it written twice); a set of one by a pass that writes only its start.
pub(crate) fn warm_passes(caps: &[u32]) -> Vec<(usize, u32, Option<u32>)> {
    let mut v = Vec::new();
    for (k, &cap) in caps.iter().enumerate() {
        for i in 0..cap / 2 {
            v.push((k, 2 * i, Some(2 * i + 1)));
        }
        match cap {
            1 => v.push((k, 0, None)),
            c if c % 2 == 1 => v.push((k, c - 2, Some(c - 1))),
            _ => {}
        }
    }
    v
}

/// Tests: the capacities of the sets a ring makes, in the order it makes them (each slot's frame marks, scene glass,
/// backdrop marks, parts and the UI renderer's passes; then the shared set).
#[cfg(test)]
pub(crate) fn ring_caps() -> Vec<u32> {
    let slot = [4, MAX_GLASS_QUERIES, MAX_D_QUERIES, MAX_PART_QUERIES, MAX_UI_QUERIES];
    let mut v: Vec<u32> = (0..STAMP_SLOTS).flat_map(|_| slot).collect();
    v.push(MAX_PRE_QUERIES);
    v
}

/// Writes every index of every given set once, in one encoder and one submit: Vulkan's resolve copies with WAIT, and
/// wgpu resets a query only together with its own write, so an index never written since its set was made would be
/// waited on (the driver may stall or lose the device) if a write it was handed out for never ran (a renderer's submit
/// that failed as a whole). After this a missed write leaves a stale time, never a wait. On a device with the encoders'
/// timestamps (`TIMESTAMP_QUERY_INSIDE_ENCODERS`, asked for with [`TIMESTAMPS`]): one `write_timestamp` per index
/// ([`warm_writes`]; wgpu records each as one reset of that query and its write, no pass, so no command buffer is
/// closed and opened per write). Without them: an empty compute pass per two indices ([`warm_passes`]; each pass makes
/// wgpu close and open a command buffer, so this way costs tens to hundreds of ms for a whole ring).
fn warm_up(device: &wgpu::Device, queue: &wgpu::Queue, sets: &[(wgpu::QuerySet, u32)]) {
    let caps: Vec<u32> = sets.iter().map(|(_, c)| *c).collect();
    let mut enc = falcon_gpu::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("glass-trial-ts-warm-up") });
    if device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
        for (k, i) in warm_writes(&caps) {
            enc.write_timestamp(&sets[k].0, i);
        }
        falcon_gpu::submits::note();
        queue.submit([enc.finish()]);
        return;
    }
    for (k, a, b) in warm_passes(&caps) {
        let pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("glass-trial-ts-warm-up"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &sets[k].0,
                beginning_of_pass_write_index: Some(a),
                end_of_pass_write_index: b,
            }),
        });
        drop(pass);
    }
    falcon_gpu::submits::note();
    queue.submit([enc.finish()]);
}

impl Stamps {
    /// The ring, every index of every set it owns written once before it is used (`warm_up`; the caller holds its error
    /// scopes), and the UI renderer's passes timed from here on.
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, ui_renderer: Option<slint_backdrop::PassTimestampTarget>) -> Stamps {
        let made = RefCell::new(Vec::new());
        let set = |label: &str, count: u32| {
            QUERY_SETS_MADE.with(|c| c.set(c.get() + 1));
            let s = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some(label), ty: wgpu::QueryType::Timestamp, count });
            made.borrow_mut().push((s.clone(), count));
            s
        };
        let slots = (0..STAMP_SLOTS)
            .map(|_| StampSlot {
                frame: set("glass-trial-frame-ts", 4),
                glass: set("glass-trial-glass-ts", MAX_GLASS_QUERIES),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("glass-trial-ts-resolve"),
                    size: RESOLVE_SIZE,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("glass-trial-ts-read"),
                    size: RESOLVE_SIZE,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                glass_n: 0,
                d: set("glass-trial-backdrop-ts", MAX_D_QUERIES),
                d_n: 0,
                d_marks: Vec::new(),
                e_marks: Vec::new(),
                e_side: None,
                parts: set("glass-trial-parts-ts", MAX_PART_QUERIES),
                parts_n: 0,
                spans: Vec::new(),
                ui: set("glass-trial-ui-ts", MAX_UI_QUERIES),
                ui_n: 0,
                ui_flushes: Vec::new(),
                ui_overflow: false,
                pre: None,
                pre_n: 0,
                submits0: (0, 0),
                submits: None,
                ui_recs: Vec::new(),
                pre_recs: Vec::new(),
                encoders0: (0, 0),
                encoders: None,
                gov: None,
            })
            .collect();
        let pre = set("glass-trial-ui-pre-ts", MAX_PRE_QUERIES);
        let made = made.into_inner();
        warm_up(device, queue, &made);
        UI_LOG.with(|l| *l.0.borrow_mut() = UiLog { pre: Some(pre.clone()), ..Default::default() });
        if let Some(renderer) = &ui_renderer {
            renderer.set(Some(Box::new(UiSource)));
        }
        Stamps {
            period_ns: f64::from(queue.get_timestamp_period()),
            slots,
            open: None,
            pre,
            ui_renderer,
            gov_fed: Vec::new(),
            read_order: VecDeque::new(),
            #[cfg(test)]
            sets: made,
        }
    }

    fn in_flight(&self) -> bool {
        self.slots.iter().any(|s| matches!(s.state.load(Ordering::Acquire), RECORDING | MAPPING))
    }

    fn states(&self) -> Vec<u8> {
        self.slots.iter().map(|s| s.state.load(Ordering::Acquire)).collect()
    }

    /// This frame's slot: the one already open, or a new one with the frame's start mark submitted.
    fn open_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<usize> {
        if let Some(i) = self.open {
            return Some(i);
        }
        let i = self.open()?;
        let mut enc = falcon_gpu::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("glass-trial-frame-start") });
        Self::mark(&mut enc, &self.slots[i].frame, 0);
        falcon_gpu::submits::note();
        queue.submit([enc.finish()]);
        // The glass log's detail: the frame's submits are counted from here (the start mark's own is not one of them),
        // and its command encoders (the start mark's is not one either).
        self.slots[i].submits0 = submits_now();
        self.slots[i].encoders0 = encoders_now();
        Some(i)
    }

    /// Collects drawing spans and glass times in ms, slots in draw order. False when a
    /// read-back FAILED (a lost device): wgpu 29 keeps a buffer marked "mapped" from `map_async` until
    /// `unmap()` (`Buffer::map_context`), so that slot can never be mapped again, and `unmap()` on a
    /// buffer the device never mapped is itself an error. The caller then drops the whole ring.
    fn collect(&mut self, w: &mut Window) -> bool {
        let states: [_; STAMP_SLOTS] = std::array::from_fn(|i| self.slots[i].state.load(Ordering::Acquire));
        let failed = states.contains(&FAILED);
        // For the judge, a ready slot is held behind any earlier unfinished one. On device loss, collect the successful
        // slots in order before discarding the ring.
        for i in ready_in_draw_order(&mut self.read_order, &states, failed) {
            let s = &mut self.slots[i];
            let ticks: Vec<u64> = {
                let v = s.read.slice(..).get_mapped_range();
                v.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().expect("8 bytes"))).collect()
            };
            s.read.unmap();
            let ms = |a: u64, b: u64| b.wrapping_sub(a) as f64 * self.period_ns / 1e6;
            let frame_ms = ms(ticks[0], ticks[3]);
            w.frame_ms.push(frame_ms);
            if s.glass_n > 0 {
                let g = (RESOLVE_GLASS_AT / 8) as usize;
                w.glass_ms.push(ms(ticks[g], ticks[g + s.glass_n as usize - 1]));
            }
            if !s.d_marks.is_empty() {
                let d = (RESOLVE_D_AT / 8) as usize;
                let mut frame = 0.0;
                for (_, q) in &s.d_marks {
                    let t = ms(ticks[d + *q as usize], ticks[d + *q as usize + 1]);
                    w.d_gpu_surface_ms.push(t);
                    frame += t;
                }
                w.d_gpu_frame_ms.push(frame);
            }
            // A3c: the soft edge's bands (top and bottom summed per frame) and its side band.
            let d = (RESOLVE_D_AT / 8) as usize;
            if !s.e_marks.is_empty() {
                let frame: f64 = s.e_marks.iter().map(|q| ms(ticks[d + *q as usize], ticks[d + *q as usize + 1])).sum();
                w.e_gpu_ms.push(frame);
            }
            if let Some(q) = s.e_side {
                w.e_side_gpu_ms.push(ms(ticks[d + q as usize], ticks[d + q as usize + 1]));
            }
            // The glass log's detail: every other part, the frame's real work beside its span, and its submits.
            let parts = FrameParts::of(s, &ticks, self.period_ns);
            if let Some((at, interactive)) = s.gov.take() {
                self.gov_fed.push(parts.judge_sample(at, frame_ms, interactive));
            }
            parts.into_window(w);
            if let Some(n) = s.encoders {
                w.ui_encoders.push(n as f64);
            }
            if let Some((ui, other)) = s.submits {
                w.ui_submits.push(ui as f64);
                if other > 0 {
                    w.other_submits += other;
                    w.other_submit_frames += 1;
                }
            }
            s.d_marks.clear();
            s.e_marks.clear();
            s.e_side = None;
            s.state.store(FREE, Ordering::Release);
        }
        !failed
    }

    /// Opens a free slot for this frame (None when all four are still being read back: this frame goes
    /// unmeasured rather than waiting).
    fn open(&mut self) -> Option<usize> {
        if let Some(i) = self.open.take() {
            // The last frame never reached AfterRendering: drop its half.
            self.slots[i].state.store(FREE, Ordering::Release);
        }
        let i = self.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE)?;
        let s = &mut self.slots[i];
        s.state.store(RECORDING, Ordering::Release);
        s.glass_n = 0;
        s.d_n = 0;
        s.d_marks.clear();
        s.e_marks.clear();
        s.e_side = None;
        s.parts_n = 0;
        s.spans.clear();
        s.ui_n = 0;
        s.ui_flushes.clear();
        s.ui_overflow = false;
        s.submits = None;
        s.pre = None;
        s.pre_n = 0;
        s.ui_recs.clear();
        s.pre_recs.clear();
        s.encoders = None;
        s.gov = None;
        // The glass log's detail: the UI renderer's passes go into this frame's set from now on; the flush before this
        // frame's `BeforeRendering` (Slint's clear), if one was timed since the last frame ended, is this frame's.
        let ui = s.ui.clone();
        let (pre, pre_n, pre_recs) = UI_LOG.with(|l| {
            let mut l = l.0.borrow_mut();
            l.open = Some(ui);
            l.unmeasured = false;
            l.n = 0;
            l.flushes.clear();
            l.recs.clear();
            l.overflow = false;
            let pre = l.pre_valid.then_some((l.pre_flush, l.pre_n));
            let recs = std::mem::take(&mut l.pre_recs);
            l.pre_valid = false;
            pre.map_or((None, 0, Vec::new()), |(f, n)| (Some(f), n, recs))
        });
        s.pre = pre;
        s.pre_n = pre_n;
        s.pre_recs = pre_recs;
        self.open = Some(i);
        Some(i)
    }

    fn mark(enc: &mut wgpu::CommandEncoder, set: &wgpu::QuerySet, at: u32) {
        let pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("glass-trial-frame-mark"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(at),
                end_of_pass_write_index: Some(at + 1),
            }),
        });
        drop(pass);
    }

    /// AfterRendering: the frame's end mark, the resolve, and the read-back (never waited for).
    fn close(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(i) = self.open.take() else { return };
        self.read_order.push_back(i);
        let s = &mut self.slots[i];
        // The glass log's detail: the UI renderer's passes of this frame, and the frame's submits (the end mark's is not
        // one).
        let (n, flushes, overflow, recs) = UI_LOG.with(|l| {
            let mut l = l.0.borrow_mut();
            l.open = None;
            l.cur = None;
            (l.n, std::mem::take(&mut l.flushes), l.overflow, std::mem::take(&mut l.recs))
        });
        s.ui_n = n;
        s.ui_flushes = flushes;
        s.ui_overflow = overflow;
        s.ui_recs = recs;
        let (ui, other) = submits_now();
        s.submits = Some((ui.saturating_sub(s.submits0.0), other.saturating_sub(s.submits0.1)));
        // The laptop log (B2): the app's encoders and the UI renderer's flushes since the frame opened, and the clear
        // flush's own encoder (made before the frame opened) when the frame took it.
        let (app_enc, ui_enc) = encoders_now();
        s.encoders = Some(
            app_enc.saturating_sub(s.encoders0.0) + ui_enc.saturating_sub(s.encoders0.1) + u64::from(s.pre.is_some()),
        );
        let mut enc = falcon_gpu::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("glass-trial-frame-end") });
        Self::mark(&mut enc, &s.frame, 2);
        enc.resolve_query_set(&s.frame, 0..4, &s.resolve, 0);
        if s.glass_n > 0 {
            enc.resolve_query_set(&s.glass, 0..s.glass_n, &s.resolve, RESOLVE_GLASS_AT);
        }
        if s.d_n > 0 {
            enc.resolve_query_set(&s.d, 0..s.d_n, &s.resolve, RESOLVE_D_AT);
        }
        // The detail's sets: only indices handed out in this frame are resolved: the parts from `FIRST_PART` (none
        // below it is handed out; they land from `RESOLVE_PARTS_AT` on, an offset wgpu accepts, so part `q` is read at
        // `q - FIRST_PART`), every pass of the UI renderer, the flush before the frame. (Every index was written once
        // when the ring was made, so one whose write never ran gives a stale time, never a wait.)
        let first = glass_backdrop::FIRST_PART;
        if s.parts_n > first {
            enc.resolve_query_set(&s.parts, first..s.parts_n, &s.resolve, RESOLVE_PARTS_AT);
        }
        if s.ui_n > 0 {
            enc.resolve_query_set(&s.ui, 0..s.ui_n, &s.resolve, RESOLVE_UI_AT);
        }
        if s.pre.is_some() && s.pre_n > 0 {
            enc.resolve_query_set(&self.pre, 0..s.pre_n, &s.resolve, RESOLVE_PRE_AT);
        }
        enc.copy_buffer_to_buffer(&s.resolve, 0, &s.read, 0, s.resolve.size());
        falcon_gpu::submits::note();
        queue.submit([enc.finish()]);
        s.state.store(MAPPING, Ordering::Release);
        let st = s.state.clone();
        s.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            st.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
        });
    }
}

/// Update the main window's held-button count and decide whether this event stamps the judge's clock.
/// Losing focus ends all drags, including one whose release is delivered to another window.
pub(crate) fn judge_input_event(
    ev: &i_slint_backend_winit::winit::event::WindowEvent,
    held: u32,
    counts_as_use: bool,
) -> (u32, bool) {
    use i_slint_backend_winit::winit::event::{ElementState, WindowEvent};
    let next = match ev {
        WindowEvent::MouseInput { state: ElementState::Pressed, .. } => held.saturating_add(1),
        WindowEvent::MouseInput { state: ElementState::Released, .. } => held.saturating_sub(1),
        WindowEvent::Focused(false) => 0,
        _ => held,
    };
    let dragging = held != 0 && matches!(ev, WindowEvent::CursorMoved { .. });
    (next, counts_as_use || dragging)
}

/// Captures input and animation together at the start. Finishing a slow frame only supplies its end time.
#[derive(Default)]
struct FrameInput {
    clock: Option<Rc<Cell<Option<Instant>>>>,
    interactive: bool,
}

impl FrameInput {
    fn begin(&mut self, start: Instant, animated: bool) {
        let input = self.clock.as_ref().and_then(|clock| clock.get());
        self.interactive = animated || input.is_some_and(|at| {
            start.saturating_duration_since(at) < Duration::from_millis(frame_governor::INTERACTIVE_MS)
        });
    }

    fn finish(&self, end: Instant) -> (Instant, bool) {
        (end, self.interactive)
    }
}

/// Only a contiguous prefix is ready to be judged. A failed ring is about to be dropped, so every
/// unfinished or failed slot in it can be skipped permanently without passing a late frame to the judge.
fn ready_in_draw_order<'a>(
    order: &'a mut VecDeque<usize>,
    states: &'a [u8],
    failed: bool,
) -> impl Iterator<Item = usize> + 'a {
    let n = order.iter().take_while(|&&i| failed || states[i] == MAPPED).count();
    order.drain(..n).filter(|&i| states[i] == MAPPED)
}

/// The glass log: a frame has ended (its `AfterRendering`): a flush timed before the next frame's `BeforeRendering`
/// belongs to that frame, never to this one's; the next frame's clear may be timed again.
fn ui_frame_ended() {
    UI_LOG.with(|l| {
        let mut l = l.0.borrow_mut();
        l.pre_valid = false;
        l.unmeasured = false;
    });
}

/// The glass log: this frame's `BeforeRendering` opened no slot, so it is not measured: none of its passes takes an
/// index until it ends (only the clear's flush before a `BeforeRendering` takes the shared set's).
fn ui_frame_unmeasured() {
    UI_LOG.with(|l| l.0.borrow_mut().unmeasured = true);
}

/// The glass log (18 November 2026): one measured frame's parts, in ms, from its read-back. Each part is used only
/// when both its timestamps lie inside the frame's span (its start mark to its end mark) and in order; the flush before
/// `BeforeRendering` lies before the span and is kept apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FrameParts {
    pub span_ms: f64,
    /// Time covered by at least one glass interval, excluding the UI renderer.
    pub glass_ms: f64,
    /// Per part kind, the frame's sum (ms) and how many there were.
    pub parts: Vec<(glass_backdrop::Part, f64)>,
    /// The UI renderer: the frame's flushes' sum (first pass's start to last pass's end each, the clear's included),
    /// the clear's alone, its flushes and render passes (the clear's included), whether its set ran full.
    pub ui_ms: Option<f64>,
    pub ui_clear_ms: Option<f64>,
    pub ui_flushes: u32,
    pub ui_passes: u32,
    pub ui_overflow: bool,
    /// The real work: the time inside the span when at least one timed part ran (the union of the parts).
    pub work_ms: f64,
    /// The laptop log (B1): the UI renderer's passes in the frame, each with what it drew and its own time.
    pub ui_pass: PassParts,
}

/// The laptop log (B1): a measured frame's render passes of the UI renderer (the clear flush's first, then the frame's
/// flushes', in order), each with what it drew and its own GPU time (its start stamp to its end; None: not timed, or its
/// stamps out of order or, for the frame's own passes, outside the frame's span), and what follows from them: the
/// covered pixels and the draws of all of them, the sum of their own times (None: none timed), the pixels of the
/// clear flush's target (the window), and the most passes in one flush.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PassParts {
    pub passes: Vec<(slint_backdrop::PassInfo, Option<f64>)>,
    pub px: u64,
    pub draws: u32,
    pub pass_sum_ms: Option<f64>,
    pub clear_window_px: u64,
    pub flush_passes_max: u32,
}

impl PassParts {
    pub(crate) fn of(passes: Vec<(slint_backdrop::PassInfo, Option<f64>)>, clear_window_px: u64, flush_passes_max: u32) -> PassParts {
        let timed: Vec<f64> = passes.iter().filter_map(|(_, t)| *t).collect();
        PassParts {
            px: passes.iter().map(|(i, _)| i.pixels).sum(),
            draws: passes.iter().map(|(i, _)| i.draws).sum(),
            pass_sum_ms: (!timed.is_empty()).then(|| timed.iter().sum()),
            passes,
            clear_window_px,
            flush_passes_max,
        }
    }

    /// The three slowest timed passes, slowest first.
    pub(crate) fn slowest(&self) -> Vec<(slint_backdrop::PassInfo, f64)> {
        let mut v: Vec<(slint_backdrop::PassInfo, f64)> = self.passes.iter().filter_map(|(i, t)| t.map(|t| (*i, t))).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(3);
        v
    }
}

impl FrameParts {
    fn of(s: &StampSlot, ticks: &[u64], period_ns: f64) -> FrameParts {
        // In nanoseconds from here on.
        let ticks: Vec<u64> = ticks.iter().map(|t| (*t as f64 * period_ns) as u64).collect();
        let at = |base: u64, q: u32| ticks.get((base / 8) as usize + q as usize).copied();
        let ui_end = |k: u32| s.ui_flushes.get(k as usize).and_then(|f| f.last).and_then(|q| at(RESOLVE_UI_AT, q));
        let tick = |r: glass_backdrop::QRef| match r {
            glass_backdrop::QRef::D(q) => at(RESOLVE_D_AT, q),
            glass_backdrop::QRef::P(q) => q.checked_sub(glass_backdrop::FIRST_PART).and_then(|q| at(RESOLVE_PARTS_AT, q)),
            glass_backdrop::QRef::UiFlushEnd(k) => ui_end(k),
        };
        let mut timed: Vec<(Option<glass_backdrop::Part>, u64, u64)> = Vec::new();
        for sp in &s.spans {
            if let (Some(b), Some(e)) = (tick(sp.begin), tick(sp.end)) {
                timed.push((Some(sp.part), b, e));
            }
        }
        // The parts the earlier fields time (the scene's glass, the backdrop's surfaces, the bands, the side band), for
        // both the glass share and the total work.
        if s.glass_n > 0 {
            timed.push((None, ticks[(RESOLVE_GLASS_AT / 8) as usize], ticks[(RESOLVE_GLASS_AT / 8) as usize + s.glass_n as usize - 1]));
        }
        for q in s.d_marks.iter().map(|(_, q)| *q).chain(s.e_marks.iter().copied()).chain(s.e_side) {
            if let (Some(b), Some(e)) = (at(RESOLVE_D_AT, q), at(RESOLVE_D_AT, q + 1)) {
                timed.push((None, b, e));
            }
        }
        let flush_span = |f: &UiFlush, base: u64| match (f.first, f.last) {
            (Some(a), Some(b)) => at(base, a).zip(at(base, b)),
            _ => None,
        };
        let mut ui_flushes = 0;
        let mut ui_passes = 0;
        for f in &s.ui_flushes {
            ui_flushes += 1;
            ui_passes += f.passes;
        }
        let clear = s.pre.as_ref().and_then(|f| {
            ui_flushes += 1;
            ui_passes += f.passes;
            flush_span(f, RESOLVE_PRE_AT)
        });
        let ui_spans: Vec<(u64, u64)> = s.ui_flushes.iter().filter_map(|f| flush_span(f, RESOLVE_UI_AT)).collect();
        let mut parts = frame_parts_from(ticks[0], ticks[3], &timed, &ui_spans, clear, ui_flushes, ui_passes, s.ui_overflow);
        // The laptop log (B1): each pass's own time from the stamps already resolved.
        let (t0, t3) = (ticks[0], ticks[3]);
        let pass_ms = |base: u64, q: Option<u32>, in_span: bool| {
            q.and_then(|q| at(base, q).zip(at(base, q + 1)))
                .filter(|(b, e)| b <= e && (!in_span || (t0 <= *b && *e <= t3)))
                .map(|(b, e)| (e - b) as f64 / 1e6)
        };
        let passes: Vec<(slint_backdrop::PassInfo, Option<f64>)> = s
            .pre_recs
            .iter()
            .map(|r| (r.info, pass_ms(RESOLVE_PRE_AT, r.q, false)))
            .chain(s.ui_recs.iter().map(|r| (r.info, pass_ms(RESOLVE_UI_AT, r.q, true))))
            .collect();
        let clear_window_px = s.pre_recs.first().map_or(0, |r| u64::from(r.info.width) * u64::from(r.info.height));
        let flush_passes_max = s.ui_flushes.iter().chain(s.pre.as_ref()).map(|f| f.passes).max().unwrap_or(0);
        parts.ui_pass = PassParts::of(passes, clear_window_px, flush_passes_max);
        parts
    }

    fn judge_sample(&self, at: Instant, gpu_ms: f64, interactive: bool) -> FrameSample {
        FrameSample {
            at,
            gpu_ms,
            glass_ms: Some(self.glass_ms),
            panel: self.parts.iter().any(|(p, _)| *p == glass_backdrop::Part::PanelEncoder),
            interactive,
        }
    }

    /// Into the window's fields.
    fn into_window(self, w: &mut Window) {
        use glass_backdrop::Part as P;
        let sum = |k: &[P]| -> Option<f64> {
            let v: Vec<f64> = self.parts.iter().filter(|(p, _)| k.contains(p)).map(|(_, t)| *t).collect();
            (!v.is_empty()).then(|| v.iter().sum())
        };
        let count = |p: P| self.parts.iter().filter(|(q, _)| *q == p).count() as u32;
        if let Some(t) = sum(&[P::PanelEncoder]) {
            w.d_panel_encoder_ms.push(t);
            w.d_panel_frost_ms.push(sum(&[P::PanelFrost]).unwrap_or(0.0));
            w.d_panel_fade_ms.push(sum(&[P::PanelFade]).unwrap_or(0.0));
            w.d_panel_blocks_ms.push(sum(&[P::PanelBlocks]).unwrap_or(0.0));
            w.d_panels += count(P::PanelEncoder);
        }
        if let Some(t) = sum(&[P::PanelCopy]) {
            w.d_panel_copy_ms.push(t);
            w.d_panel_copies += count(P::PanelCopy);
        }
        if let Some(t) = sum(&[P::PanelCompare]) {
            w.d_panel_compare_ms.push(t);
        }
        for (p, v) in [(P::C2Measure, &mut w.e_c2_ms), (P::C2Overlay, &mut w.e_c2_overlay_ms), (P::SideCompose, &mut w.e_side_compose_ms), (P::ShowCompose, &mut w.e_show_compose_ms)] {
            if let Some(t) = sum(&[p]) {
                v.push(t);
            }
        }
        if let Some(t) = sum(&[P::BandCopy]) {
            w.e_copy_ms.push(t);
            w.e_copies += count(P::BandCopy);
        }
        if let Some(t) = self.ui_ms {
            w.ui_gpu_ms.push(t);
        }
        if let Some(t) = self.ui_clear_ms {
            w.ui_clear_ms.push(t);
        }
        if self.ui_flushes > 0 {
            w.ui_flushes.push(f64::from(self.ui_flushes));
            w.ui_passes.push(f64::from(self.ui_passes));
        }
        if self.ui_overflow {
            w.ui_overflow_frames += 1;
        }
        w.frame_work_ms.push(self.work_ms);
        w.frame_wait_ms.push((self.span_ms - self.work_ms).max(0.0));
        // The laptop log (B1).
        let p = &self.ui_pass;
        if let Some(t) = p.pass_sum_ms {
            w.ui_pass_sum_ms.push(t);
        }
        if let (Some(t), true) = (self.ui_ms, p.px > 0) {
            w.ui_px_ms.push(t / (p.px as f64 / 1e6));
        }
        if let (Some(t), true) = (self.ui_clear_ms, p.clear_window_px > 0) {
            w.ui_clear_px_ms.push(t / (p.clear_window_px as f64 / 1e6));
        }
        if !p.passes.is_empty() {
            w.ui_draws.push(f64::from(p.draws));
        }
        if self.ui_flushes > 0 {
            w.ui_flush_passes.push(f64::from(p.flush_passes_max));
        }
        if let Some(t) = self.ui_ms {
            if w.ui_slow.as_ref().is_none_or(|(m, _)| t > *m) {
                w.ui_slow = Some((t, p.slowest()));
            }
        }
    }
}

/// The glass log, pure (the rows drive it): a frame's parts from its start and end marks' ticks (`t0`, `t3`), every
/// other timed interval of the frame (`timed`: a part kind for the new parts, None for those the earlier fields time),
/// the UI renderer's flushes in the frame (`ui`), the clear before it, and the counts. Ticks are nanoseconds here (the
/// caller scales); an interval not inside the span, or out of order, is left out.
pub(crate) fn frame_parts_from(
    t0: u64,
    t3: u64,
    timed: &[(Option<glass_backdrop::Part>, u64, u64)],
    ui: &[(u64, u64)],
    clear: Option<(u64, u64)>,
    ui_flushes: u32,
    ui_passes: u32,
    ui_overflow: bool,
) -> FrameParts {
    let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 / 1e6;
    let inside = |b: u64, e: u64| t0 <= b && b <= e && e <= t3;
    let mut parts: Vec<(glass_backdrop::Part, f64)> = Vec::new();
    let mut spans: Vec<(u64, u64)> = Vec::new();
    for (p, b, e) in timed {
        if !inside(*b, *e) {
            continue;
        }
        spans.push((*b, *e));
        if let Some(p) = p {
            parts.push((*p, ms(*b, *e)));
        }
    }
    let ui_in: Vec<(u64, u64)> = ui.iter().copied().filter(|(b, e)| inside(*b, *e)).collect();
    let glass_ms = union_ms(&mut spans);
    spans.extend(ui_in.iter().copied());
    let clear_ms = clear.filter(|(b, e)| b <= e).map(|(b, e)| ms(b, e));
    let ui_ms = (!ui_in.is_empty() || clear_ms.is_some()).then(|| ui_in.iter().map(|(b, e)| ms(*b, *e)).sum::<f64>() + clear_ms.unwrap_or(0.0));
    FrameParts {
        span_ms: ms(t0, t3),
        glass_ms,
        parts,
        ui_ms,
        ui_clear_ms: clear_ms,
        ui_flushes,
        ui_passes,
        ui_overflow,
        work_ms: union_ms(&mut spans),
        ui_pass: PassParts::default(),
    }
}

/// Length of the union of measured, in-frame intervals in nanoseconds, returned in ms.
fn union_ms(spans: &mut [(u64, u64)]) -> f64 {
    spans.sort_unstable();
    let mut end = 0;
    let mut total = 0;
    for &(b, e) in spans.iter() {
        total += e.saturating_sub(end.max(b));
        end = end.max(e);
    }
    total as f64 / 1e6
}

// ── The performance window ───────────────────────────────────────────────────────────────────────────
const WINDOW: Duration = Duration::from_millis(1500);
/// How long a finished window waits for its last GPU read-backs before its line is written anyway.
const WINDOW_GRACE: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub(crate) struct Window {
    start: Option<Instant>,
    updates: u32,
    frames: u32,
    fallback_frames: u32,
    glass_ms: Vec<f64>,
    frame_ms: Vec<f64>,
    cpu_us: Vec<f64>,
    /// Stage 5a, the real backdrop: frames with at least one surface drawn, surfaces drawn, flushes
    /// the renderer made for them, main-thread time per frame and per surface (µs), GPU time per
    /// frame and per surface (ms), the surfaces seen, and frames a surface fell back in.
    pub d_frames: u32,
    pub d_markers: u32,
    pub d_flushes: u32,
    pub d_cpu_frame_us: Vec<f64>,
    pub d_cpu_surface_us: Vec<f64>,
    pub d_gpu_frame_ms: Vec<f64>,
    pub d_gpu_surface_ms: Vec<f64>,
    pub d_fed: std::collections::BTreeSet<String>,
    pub d_fallback_frames: u32,
    /// Lane Y (after wave 5c): the real backdrop's main-thread time per frame split into the renderer's
    /// flush, building the glass and the submit (µs; `FrameReport::split_us`), and the whole frame's
    /// main-thread time, Slint's `BeforeRendering` to its `AfterRendering`, for every frame drawn while
    /// the glass is on (µs).
    pub d_cpu_flush_us: Vec<f64>,
    pub d_cpu_build_us: Vec<f64>,
    pub d_cpu_submit_us: Vec<f64>,
    pub cpu_frame_us: Vec<f64>,
    /// A3c, the soft edge: frames it drew its bands in, band markers drawn, flushes the renderer made for them
    /// (one per frame at most is the design), the bands' main-thread time per frame and its flush part (µs), the
    /// side band's redraws and their main-thread time (µs), the bands' GPU time per frame (top and bottom) and
    /// the side band's per redraw (ms), and frames the edge fell back in.
    pub e_frames: u32,
    pub e_markers: u32,
    pub e_flushes: u32,
    pub e_cpu_us: Vec<f64>,
    pub e_flush_us: Vec<f64>,
    pub e_side_draws: u32,
    pub e_side_cpu_us: Vec<f64>,
    /// Fix 1 of the new look's review: the bottom show edge's redraws and their main-thread time (µs), drawn before
    /// the frame as the side band is; its GPU time is counted with the bands' (`e_gpu_ms`), as when it was one.
    pub e_show_draws: u32,
    pub e_show_cpu_us: Vec<f64>,
    pub e_gpu_ms: Vec<f64>,
    pub e_side_gpu_ms: Vec<f64>,
    pub e_fallback_frames: u32,
    /// The glass log's detail (18 November 2026, every part of a frame; GPU ms per measured frame): a big
    /// panel's frost, list fade, blocks and whole encoder (the frame's sum over its big panels; `glass_backdrop::Part`
    /// says what each bounds) and how many were drawn, and the copies out of the frame a flush bounds (sum, count);
    pub d_panel_frost_ms: Vec<f64>,
    pub d_panel_fade_ms: Vec<f64>,
    pub d_panel_blocks_ms: Vec<f64>,
    pub d_panel_encoder_ms: Vec<f64>,
    pub d_panels: u32,
    pub d_panel_copy_ms: Vec<f64>,
    pub d_panel_copies: u32,
    /// job 5: the kept big panels' comparison (GPU ms per measured frame), and of their frames whose flag came back how
    /// many took the kept path and how many there were;
    pub d_panel_compare_ms: Vec<f64>,
    pub d_panel_kept: [u32; 2],
    /// the soft edge's: C2's measure and overlay, the side band's and the show edge's composer, the bands' copies a
    /// flush bounds (sum, count), and why the side band was drawn again (each field of its key that differed, counted);
    pub e_c2_ms: Vec<f64>,
    pub e_c2_overlay_ms: Vec<f64>,
    pub e_side_compose_ms: Vec<f64>,
    pub e_show_compose_ms: Vec<f64>,
    pub e_copy_ms: Vec<f64>,
    pub e_copies: u32,
    pub e_side_miss: std::collections::BTreeMap<&'static str, u32>,
    /// the UI renderer's own drawing (its flushes' sum, the clear's included; the clear alone), its flushes and render
    /// passes per frame and the frames whose set ran full; the frame's real work (the union of every timed part inside
    /// its span) and the rest of the span (the waiting and what is not timed); the submits on the drawing thread per
    /// frame, and the other threads' submits inside measured frames (count, frames).
    pub ui_gpu_ms: Vec<f64>,
    pub ui_clear_ms: Vec<f64>,
    pub ui_flushes: Vec<f64>,
    pub ui_passes: Vec<f64>,
    pub ui_overflow_frames: u32,
    pub frame_work_ms: Vec<f64>,
    pub frame_wait_ms: Vec<f64>,
    pub ui_submits: Vec<f64>,
    pub other_submits: u64,
    pub other_submit_frames: u32,
    /// The laptop log (B1 to B4; with the timestamp ring only): the frame with the largest UI time and its three slowest passes;
    /// per frame, the UI time per million covered pixels, the clear flush's time per million window pixels (the
    /// yardstick), the sum of the passes' own times, the draws, and the most passes in one flush; the drawing thread's
    /// command encoders per frame (the clear flush's included); why the frames were asked for (`REDRAW_WHY`'s order);
    /// the process's CPU time as a share of the window's wall time (%).
    pub ui_slow: Option<(f64, Vec<(slint_backdrop::PassInfo, f64)>)>,
    pub ui_px_ms: Vec<f64>,
    pub ui_clear_px_ms: Vec<f64>,
    pub ui_pass_sum_ms: Vec<f64>,
    pub ui_draws: Vec<f64>,
    pub ui_flush_passes: Vec<f64>,
    pub ui_encoders: Vec<f64>,
    pub redraw_why: [u32; REDRAW_WHY.len()],
    pub cpu_busy: Option<f64>,
    pub trace_start: Option<Instant>,
    pub trace_seconds: f64,
    pub traced_frames: u32,
    pub presented_frames: u32,
    pub coalesced_requests: u64,
    pub acquire_calls: u32,
    pub surface_acquire_us: Vec<f64>,
    pub surface_present_us: Vec<f64>,
    /// The frame-rate judge (with the timestamp ring only): the window's judged (interactive) frames, of them those over each
    /// floor's budget, its idle frames, and whether the screen's rate was known.
    pub gov_judged: u32,
    pub gov_over: [u32; frame_governor::N_FLOORS],
    pub gov_idle: u32,
    pub gov_screen: bool,
}

/// Existing supplementary reasons retain their samples: animation state at frame start, the edge's
/// after-frame demand, the tick, moving layers and moving paths. The added primary classes plus
/// `other` count exactly one requester per traced frame; `other` means no request evidence explains it.
pub(crate) const REDRAW_WHY: [&str; 13] = ["anim", "edge", "tick", "layer", "path", "other", "slint_anim", "slint_property", "windows", "falcon_tick", "falcon_glass", "falcon_roll", "falcon_other"];
pub(crate) const WHY_ANIM: u8 = 1;
pub(crate) const WHY_EDGE: u8 = 2;
pub(crate) const WHY_TICK: u8 = 4;
pub(crate) const WHY_LAYER: u8 = 8;
pub(crate) const WHY_PATH: u8 = 16;

/// The laptop log (B3): counts one frame's causes (`why`, the `WHY_` bits) into `counts`; none: "other".
pub(crate) fn count_why(counts: &mut [u32; REDRAW_WHY.len()], why: u8) {
    if why == 0 {
        counts[5] += 1;
    }
    for (i, bit) in [WHY_ANIM, WHY_EDGE, WHY_TICK, WHY_LAYER, WHY_PATH].into_iter().enumerate() {
        if why & bit != 0 {
            counts[i] += 1;
        }
    }
}

impl Window {
    fn new(now: Instant) -> Window {
        Window { start: Some(now), ..Default::default() }
    }

    fn started(&self) -> Instant {
        self.start.unwrap_or_else(Instant::now)
    }
}

/// Stage 5a: the real backdrop's part of a window's line (None when it drew nothing in the window); `stamps`: the window
/// was measured with the timestamp ring.
pub(crate) fn d_words(w: &Window, stamps: bool) -> Option<String> {
    if w.d_frames == 0 && w.d_fallback_frames == 0 {
        return None;
    }
    let t = |v: &[f64], d: usize| if v.is_empty() { "-".to_string() } else { trio(v, d) };
    let gpu = if stamps {
        format!(
            "d_gpu_frame_ms p50/p95/max={} d_gpu_surface_ms p50/p95/max={} (n={})",
            t(&w.d_gpu_frame_ms, 4),
            t(&w.d_gpu_surface_ms, 4),
            w.d_gpu_surface_ms.len()
        )
    } else {
        "d_gpu=not-measured".to_string()
    };
    // Lane Y: the per-frame total's parts, median and maximum, after the total (fields added, none renamed,
    // so earlier logs read the same).
    let pm = |v: &[f64]| {
        if v.is_empty() {
            "-".to_string()
        } else {
            let s = glass::timing::stats(v);
            format!("{:.0}/{:.0}", s.p50, s.max)
        }
    };
    // The glass log's detail (18 November 2026): a big panel's parts after the group's earlier fields, only in a window
    // that drew one with GPU times.
    let panels = if stamps && !w.d_panel_encoder_ms.is_empty() {
        let mut s = format!(
            " d_panel_frost_ms p50/p95/max={} d_panel_fade_ms p50/p95/max={} d_panel_blocks_ms p50/p95/max={} d_panel_encoder_ms p50/p95/max={} (n={})",
            t(&w.d_panel_frost_ms, 4),
            t(&w.d_panel_fade_ms, 4),
            t(&w.d_panel_blocks_ms, 4),
            t(&w.d_panel_encoder_ms, 4),
            w.d_panels
        );
        if !w.d_panel_copy_ms.is_empty() {
            s.push_str(&format!(" d_panel_copy_ms p50/p95/max={} (n={})", t(&w.d_panel_copy_ms, 4), w.d_panel_copies));
        }
        // Job 5: the kept panels' comparison, and the frames on the kept path of those whose flag came back.
        s.push_str(&format!(" d_panel_compare_ms p50/p95/max={} d_panel_kept={}/{}", t(&w.d_panel_compare_ms, 4), w.d_panel_kept[0], w.d_panel_kept[1]));
        s
    } else {
        String::new()
    };
    Some(format!(
        "d_frames={} d_surfaces={} d_flushes={} d_fallback_frames={} d_cpu_frame_us p50/p95/max={} d_cpu_flush_us p50/max={} d_cpu_build_us p50/max={} d_cpu_submit_us p50/max={} d_cpu_surface_us p50/p95/max={} {gpu} d_fed={}{panels}",
        w.d_frames,
        w.d_markers,
        w.d_flushes,
        w.d_fallback_frames,
        t(&w.d_cpu_frame_us, 0),
        pm(&w.d_cpu_flush_us),
        pm(&w.d_cpu_build_us),
        pm(&w.d_cpu_submit_us),
        t(&w.d_cpu_surface_us, 0),
        if w.d_fed.is_empty() { "-".to_string() } else { w.d_fed.iter().cloned().collect::<Vec<_>>().join(",") },
    ))
}

/// A3c: the soft edge's part of a window's line (None when it drew nothing in the window): beside the real
/// backdrop's, in the same units. `e_flushes` counts the flushes the renderer made for the bands (the design is
/// one per frame for both); `e_cpu_us` is the bands' markers' main-thread time per frame, `e_flush_us` its flush
/// part; the side band is drawn before the frame only when its picture or tone changed. `stamps`: the window was
/// measured with the timestamp ring.
pub(crate) fn e_words(w: &Window, stamps: bool) -> Option<String> {
    if w.e_frames == 0 && w.e_fallback_frames == 0 && w.e_side_draws == 0 && w.e_show_draws == 0 {
        return None;
    }
    let t = |v: &[f64], d: usize| if v.is_empty() { "-".to_string() } else { trio(v, d) };
    let gpu = if stamps {
        // The glass log's detail (18 November 2026): the soft edge's other parts, after the group's earlier GPU fields,
        // and why the side band was drawn again.
        let miss = if w.e_side_miss.is_empty() {
            "-".to_string()
        } else {
            let mut m: Vec<(&&str, &u32)> = w.e_side_miss.iter().collect();
            m.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            m.iter().map(|(k, n)| format!("{k}:{n}")).collect::<Vec<_>>().join(",")
        };
        format!(
            "e_gpu_ms p50/p95/max={} e_side_gpu_ms p50/p95/max={} e_c2_ms p50/p95/max={} e_c2_overlay_ms p50/p95/max={} e_side_compose_ms p50/p95/max={} e_show_compose_ms p50/p95/max={} e_copy_ms p50/p95/max={} (n={}) e_side_miss={miss}",
            t(&w.e_gpu_ms, 4),
            t(&w.e_side_gpu_ms, 4),
            t(&w.e_c2_ms, 4),
            t(&w.e_c2_overlay_ms, 4),
            t(&w.e_side_compose_ms, 4),
            t(&w.e_show_compose_ms, 4),
            t(&w.e_copy_ms, 4),
            w.e_copies,
        )
    } else {
        "e_gpu=not-measured".to_string()
    };
    Some(format!(
        "e_frames={} e_bands={} e_flushes={} e_side_draws={} e_show_draws={} e_fallback_frames={} e_cpu_us p50/p95/max={} e_flush_us p50/p95/max={} e_side_cpu_us p50/p95/max={} e_show_cpu_us p50/p95/max={} {gpu}",
        w.e_frames,
        w.e_markers,
        w.e_flushes,
        w.e_side_draws,
        w.e_show_draws,
        w.e_fallback_frames,
        t(&w.e_cpu_us, 0),
        t(&w.e_flush_us, 0),
        t(&w.e_side_cpu_us, 0),
        t(&w.e_show_cpu_us, 0),
    ))
}

/// The glass log's detail (18 November 2026, every part of a frame): the UI renderer's own drawing, the frame's real work
/// beside its span, and the submits, after the soft edge's part (None in a window without GPU times, or with no measured
/// frame). See [`Window`]'s fields for what each says.
pub(crate) fn u_words(w: &Window, stamps: bool) -> Option<String> {
    if !stamps || w.frame_work_ms.is_empty() {
        return None;
    }
    let t = |v: &[f64], d: usize| if v.is_empty() { "-".to_string() } else { trio(v, d) };
    let pm = |v: &[f64]| {
        if v.is_empty() {
            "-".to_string()
        } else {
            let s = glass::timing::stats(v);
            format!("{:.0}/{:.0}", s.p50, s.max)
        }
    };
    let p50 = |v: &[f64]| if v.is_empty() { "-".to_string() } else { format!("{:.4}", glass::timing::stats(v).p50) };
    Some(format!(
        "ui_gpu_ms p50/p95/max={} ui_clear_ms p50/p95/max={} ui_flushes p50/max={} ui_passes p50/max={} ui_overflow_frames={} frame_work_ms p50/p95/max={} frame_wait_ms p50/p95/max={} (n={}) ui_submits p50/max={} other_submits={} (in {} frames) ui_slow={} ui_px_ms p50/p95/max={} ui_clear_px_ms p50/p95/max={} ui_pass_sum_ms p50={} ui_draws p50/max={} ui_flush_passes p50/max={} ui_encoders p50/max={}",
        t(&w.ui_gpu_ms, 4),
        t(&w.ui_clear_ms, 4),
        pm(&w.ui_flushes),
        pm(&w.ui_passes),
        w.ui_overflow_frames,
        t(&w.frame_work_ms, 3),
        t(&w.frame_wait_ms, 3),
        w.frame_work_ms.len(),
        pm(&w.ui_submits),
        w.other_submits,
        w.other_submit_frames,
        slow_words(w.ui_slow.as_ref()),
        t(&w.ui_px_ms, 4),
        t(&w.ui_clear_px_ms, 4),
        p50(&w.ui_pass_sum_ms),
        pm(&w.ui_draws),
        pm(&w.ui_flush_passes),
        pm(&w.ui_encoders),
    ))
}

/// The laptop log (B1): `[<screen|image> WxH load=<l|c> draws=N kinds=<kind:count,...> stencil=S verts=V px=<covered,
/// millions> ms=T; ...]` for the window's slowest frame's slowest passes, slowest first; `-` without one.
pub(crate) fn slow_words(slow: Option<&(f64, Vec<(slint_backdrop::PassInfo, f64)>)>) -> String {
    let Some((_, passes)) = slow.filter(|(_, v)| !v.is_empty()) else { return "-".to_string() };
    let one = |(i, ms): &(slint_backdrop::PassInfo, f64)| {
        let kinds: Vec<String> = slint_backdrop::PASS_KINDS.iter().zip(i.kinds).filter(|(_, n)| *n > 0).map(|(k, n)| format!("{k}:{n}")).collect();
        format!(
            "{} {}x{} load={} draws={} kinds={} stencil={} verts={} px={:.2} ms={:.3}",
            if i.image { "image" } else { "screen" },
            i.width,
            i.height,
            if i.clear { "c" } else { "l" },
            i.draws,
            if kinds.is_empty() { "-".to_string() } else { kinds.join(",") },
            i.stencil_draws,
            i.vertices,
            i.pixels as f64 / 1e6,
            ms
        )
    };
    format!("[{}]", passes.iter().map(one).collect::<Vec<_>>().join("; "))
}

/// The laptop log (B3, B4): why the window's frames were asked for and the process's CPU share, after the UI renderer's
/// group (None without the timestamp ring and with no traced frame). `cpu_busy` is the process's CPU time over the
/// window's wall time: above 100 when several cores were busy; `-` for the first window after the ring was made, and off
/// Windows.
pub(crate) fn r_words(w: &Window, detail: bool) -> Option<String> {
    if !detail && w.traced_frames == 0 {
        return None;
    }
    let why: Vec<String> = REDRAW_WHY.iter().zip(w.redraw_why).map(|(k, n)| format!("{k}:{n}")).collect();
    let times = |v: &[f64]| if v.is_empty() { "-".to_string() } else { trio(v, 0) };
    Some(format!("redraw_why={} cpu_busy={} trace_window_s={:.3} traced_frames={} presented_frames={} coalesced_requests={} surface_acquire_us p50/p95/max={} (n={} calls={}) surface_present_us p50/p95/max={} (n={})", why.join(" "), w.cpu_busy.map_or("-".to_string(), |c| format!("{c:.0}%")), w.trace_seconds, w.traced_frames, w.presented_frames, w.coalesced_requests, times(&w.surface_acquire_us), w.surface_acquire_us.len(), w.acquire_calls, times(&w.surface_present_us), w.surface_present_us.len()))
}

/// The glass's area in device px, in closed form (a rounded rectangle is `w * h - (4 - pi) * r^2`), so
/// the log never runs a per-pixel loop on the UI thread. It equals the count of covered pixel centres
/// to within the edge's own rounding.
pub(crate) fn glass_area(shapes: &[GlassShape]) -> u64 {
    shapes
        .iter()
        .map(|s| {
            let r = s.radius.min(s.w / 2.0).min(s.h / 2.0).max(0.0);
            (f64::from(s.w) * f64::from(s.h) - (4.0 - std::f64::consts::PI) * f64::from(r) * f64::from(r)).max(0.0)
        })
        .sum::<f64>()
        .round() as u64
}

/// `p50/p95/max` with `digits` decimals (nearest-rank, as the offscreen proof).
fn trio(v: &[f64], digits: usize) -> String {
    let s = glass::timing::stats(v);
    format!("{:.d$}/{:.d$}/{:.d$}", s.p50, s.p95, s.max, d = digits)
}

/// The window's line. `stamps`: None = the device has no GPU timestamps, with the reason.
pub(crate) fn window_line(
    when: &str,
    secs: f64,
    updates: u32,
    frames: u32,
    fallback_frames: u32,
    glass_ms: &[f64],
    frame_ms: &[f64],
    cpu_us: &[f64],
    cpu_frame_us: &[f64],
    stamps: Result<(), &str>,
    glass_area_px: u64,
    surface: (u32, u32),
    scale: f32,
    values: &TrialValues,
) -> String {
    let gpu = match stamps {
        Ok(()) => format!(
            "glass_gpu_ms p50/p95/max={} (n={}) frame_gpu_ms p50/p95/max={} (n={}) gpu_times=timestamps",
            if glass_ms.is_empty() { "-".to_string() } else { trio(glass_ms, 4) },
            glass_ms.len(),
            if frame_ms.is_empty() { "-".to_string() } else { trio(frame_ms, 3) },
            frame_ms.len(),
        ),
        Err(why) => format!("glass_gpu_ms=not-measured frame_gpu_ms=not-measured gpu_times=none ({why})"),
    };
    format!(
        "{when} pid={} window={secs:.2}s updates={updates} frames={frames} fallback_frames={fallback_frames} {gpu} cpu_glass_us p50/p95/max={} cpu_frame_us p50/p95/max={} cpu_times=wall-clock glass_area_px={glass_area_px} surface={}x{} scale={scale:.2} | {}\n",
        std::process::id(),
        if cpu_us.is_empty() { "-".to_string() } else { trio(cpu_us, 0) },
        if cpu_frame_us.is_empty() { "-".to_string() } else { trio(cpu_frame_us, 0) },
        surface.0,
        surface.1,
        values.log_words(),
    )
}

/// A window's whole line: [`window_line`], then the real backdrop's part, the soft edge's and (with the timestamp ring)
/// the UI renderer's group, each before the values. `stamps`: Ok when the window was measured with the ring (which always
/// carries the glass log's detail), else why there are no GPU times.
pub(crate) fn window_text(
    when: &str,
    secs: f64,
    w: &Window,
    stamps: Result<(), &str>,
    glass_area_px: u64,
    surface: (u32, u32),
    scale: f32,
    values: &TrialValues,
) -> String {
    let line = window_line(
        when,
        secs,
        w.updates,
        w.frames,
        w.fallback_frames,
        &w.glass_ms,
        &w.frame_ms,
        &w.cpu_us,
        &w.cpu_frame_us,
        stamps,
        glass_area_px,
        surface,
        scale,
        values,
    );
    let detail = stamps.is_ok();
    let line = match d_words(w, detail) {
        Some(d) => line.replacen(" | ", &format!(" {d} | "), 1),
        None => line,
    };
    // A3c: the soft edge's timing beside the real backdrop's.
    let line = match e_words(w, detail) {
        Some(e) => line.replacen(" | ", &format!(" {e} | "), 1),
        None => line,
    };
    // The glass log's detail: the UI renderer, the frame's real work and the submits, after the soft edge's.
    let line = match u_words(w, detail) {
        Some(u) => line.replacen(" | ", &format!(" {u} | "), 1),
        None => line,
    };
    // The laptop log: why the frames were asked for and the CPU's share, after the UI renderer's group.
    let line = match r_words(w, detail) {
        Some(r) => line.replacen(" | ", &format!(" {r} | "), 1),
        None => line,
    };
    // The frame-rate judge (with the ring only): at the line's END, after the values.
    if detail {
        let gov = frame_governor::gov_words(w.gov_judged, &w.gov_over, w.gov_idle, w.gov_screen);
        format!("{} {gov}\n", line.trim_end_matches('\n'))
    } else {
        line
    }
}

/// The laptop log (B4): the process's CPU time so far, user and kernel (`GetProcessTimes`); None off Windows.
#[cfg(windows)]
pub(crate) fn process_cpu() -> Option<Duration> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the pseudo-handle of this process and four FILETIMEs on the stack.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }.ok()?;
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    Some(Duration::from_nanos((t(k) + t(u)).saturating_mul(100)))
}

#[cfg(not(windows))]
pub(crate) fn process_cpu() -> Option<Duration> {
    None
}

/// The laptop log (B4): CPU time between two readings as a share of the wall time between them, %; None for no time.
pub(crate) fn cpu_share(before: Duration, after: Duration, wall: Duration) -> Option<f64> {
    (!wall.is_zero()).then(|| after.saturating_sub(before).as_secs_f64() / wall.as_secs_f64() * 100.0)
}

/// The screen's refresh rate (mHz) the window is on, as winit reports it.
fn refresh_mhz(app: &ui::MainWindow) -> Option<u32> {
    app.window().with_winit_window(|w| w.current_monitor().and_then(|m| m.refresh_rate_millihertz())).flatten()
}

/// UTC wall time, `2026-11-12 03:04:05.678Z` (no time-zone database in the app).
fn utc_now() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil from days (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

// ── The trial's state on the UI thread ───────────────────────────────────────────────────────────────
/// A visible scene panel needs its submitted canvas; every required backdrop surface needs an
/// encoded marker in this draw. A solid fallback and an empty scene cannot establish full glass.
pub(crate) fn full_glass_encoded(scene: bool, scene_ready: bool, surfaces: bool, backdrop_complete: bool) -> bool {
    (scene || surfaces) && (!scene || scene_ready) && backdrop_complete
}

/// The trial's own copy of a CPU picture on the stage (same format and bytes as the GPU photo
/// textures: `Rgba8Unorm`, the bytes as they are), remade only when the picture's size changes.
struct CpuPhoto {
    n: u64,
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Stage 5a: the pipelines both renderers share, compiled when the glass turned on.
    kit: Rc<GlassKit>,
    /// Stage 5a: the real backdrop (None if it could not be set up: those surfaces keep the legacy blur).
    backdrop: Option<Backdrop>,
    /// How long turning the glass on took (the pipelines, canvases, targets and bind groups).
    warm_ms: f64,
    renderer: GlassRenderer,
    photo: Option<(wgpu::Texture, wgpu::TextureView)>,
    cpu: Option<CpuPhoto>,
    region: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// The timestamp ring, only while Diagnostic logging is on ([`Glass::follow_logging`]).
    stamps: Option<Stamps>,
    /// The main window's renderer on this device, whose passes a ring times (kept for the ring made when logging is
    /// switched on).
    ui_renderer: Option<slint_backdrop::PassTimestampTarget>,
}

pub(crate) struct Glass {
    pub values: TrialValues,
    /// The speed mode in use (as the tick decides it), whose level the Glass quality is while nothing is picked by hand
    /// ([`level_of_mode`], [`Glass::follow_mode`]).
    mode: u8,
    file: Option<PathBuf>,
    log: Option<PathBuf>,
    io: Io,
    rows: Rc<slint::VecModel<ui::GlassTrialRow>>,
    /// Set by the first GPU or setup error: the glass stays off for the rest of the session.
    stopped: Option<String>,
    /// Whether that error's reason went to the logs (Diagnostic logging was on at the time), so the note says
    /// "see the log" only then.
    stop_logged: bool,
    gpu: Option<Gpu>,
    /// Why the GPU timestamps stopped this session (a failed read-back), if they did.
    stamps_lost: Option<String>,
    last: Option<Key<PhotoId>>,
    /// The CPU picture the number in `PhotoId::Cpu` stands for (`slint::Image` equality is pointer
    /// equality for a pixel buffer, so "the same picture as last frame" costs nothing), and the last
    /// number given out.
    cpu_seen: Option<(slint::Image, u64)>,
    cpu_seq: u64,
    /// The panels the canvas holds, with the rectangles their slots say they were drawn for (each panel's report, window
    /// logical px).
    drawn: Vec<(Panel, Rect, GlassTile)>,
    /// This frame's reports of the mounted panels (window logical px), from which [`Scene::panels`] is made: what each
    /// slot says it is drawn for (the markup compares it with the very report: `GlassSpot.scene-fits`).
    reported: Vec<(Panel, Rect)>,
    slots_on: bool,
    gen: i32,
    window: Window,
    /// This on-period has drawn (the screen's rate is read once for it, for the frame-rate judge).
    started: bool,
    /// This on-period's start line is in `glass-perf.log` (written at the first draw while logging is on).
    header_logged: bool,
    tint_cache: Option<(i32, [f32; 3])>,
    surface: (u32, u32),
    /// Stage 5a: the last per-frame fallback reason logged (said once until it changes).
    fallback_said: Option<&'static str>,
    /// Closing step: whether this frame shows the legacy frost on a surface drawn without its glass: the
    /// scene model's panels and the real backdrop's surfaces, each decided in `frame` (true until it says
    /// otherwise), published as `glass-legacy-shown` after it (the old compositor's gate).
    legacy_scene: bool,
    legacy_d: bool,
    /// Lane Y: when this frame's `BeforeRendering` reached the glass (the whole frame's main-thread time).
    frame_start: Option<Instant>,
    /// The laptop log (B3, with the timestamp ring only): the causes noted for the next frame (`WHY_` bits), and the item
    /// renderer's moving-layer and moving-path counters when this frame began.
    trace_epoch: Option<u64>,
    why_next: u8,
    why_layers0: u64,
    why_paths0: u64,
    /// The laptop log (B4, with the timestamp ring only): when the window began and the process's CPU time then.
    cpu_at: Option<(Instant, Duration)>,
    /// The frame-rate judge (`frame_governor`, with the timestamp ring only; it changes nothing drawn): the judge (made at the
    /// first frame it is fed), the main window's input clock, interaction captured at frame start, and the screen's rate.
    gov: Option<Governor>,
    frame_input: FrameInput,
    screen_hz: Option<f64>,
    preparation_logged: bool,
    /// Requirements and proof belong to one diagnostic draw, never a later retry or snapshot.
    startup_pending: bool,
    startup_epoch: Option<u64>,
    startup_edge: Option<crate::soft_edge_wire::Layout>,
    startup_scene: bool,
    startup_surfaces: Vec<Surface>,
    startup_full: Option<u64>,
}

/// Counts what the frame step did, for the tests (the "nothing at rest" rule).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameStats {
    pub draws: u32,
    pub keeps: u32,
    pub fallbacks: u32,
    /// CPU pictures uploaded into the trial's texture, and textures made for them.
    pub uploads: u32,
    pub cpu_textures: u32,
}

thread_local! {
    static STATS: std::cell::Cell<FrameStats> =
        const { std::cell::Cell::new(FrameStats { draws: 0, keeps: 0, fallbacks: 0, uploads: 0, cpu_textures: 0 }) };
}

/// The frame step's counters on this thread (tests).
#[cfg(test)]
pub(crate) fn frame_stats() -> FrameStats {
    STATS.with(|s| s.get())
}

#[cfg(test)]
impl Glass {
    /// The scrim the canvas was last drawn with (tests).
    pub(crate) fn last_scrim(&self) -> Option<[f32; 4]> {
        self.last.as_ref().map(|k| k.scrim)
    }

    /// Marks one timestamp read-back as failed, as a lost device would (tests). It first waits for and
    /// reads every read-back in flight, so no late map callback can overwrite the mark. True if there is
    /// a ring.
    pub(crate) fn fail_a_readback(&mut self) -> bool {
        let Some(g) = self.gpu.as_mut() else { return false };
        let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        let Some(st) = g.stamps.as_mut() else { return false };
        st.collect(&mut self.window);
        let i = st.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE).unwrap_or(0);
        st.slots[i].state.store(FAILED, Ordering::Release);
        true
    }
}

fn bump(f: impl FnOnce(&mut FrameStats)) {
    STATS.with(|s| {
        let mut v = s.get();
        f(&mut v);
        s.set(v);
    });
}

impl Glass {
    /// The trial at launch: the values read by [`read_at_launch`], published to the window, and the
    /// window's two callbacks wired. Allocates nothing on the GPU.
    pub(crate) fn boot(app: &ui::MainWindow) -> Rc<RefCell<Glass>> {
        let (values, file) = launch_values();
        // The saved speed mode (seeded from the settings before the window is made); the tick then hands on the mode in
        // use each time it changes ([`follow_mode`](Self::follow_mode)).
        Self::starting(app, values, crate::support::saved_mode(), file, crate::support::log_dir_path().map(|d| d.join(LOG_NAME)))
    }

    /// As [`boot`], with explicit values, speed mode and paths: the Glass quality level is the one picked by hand, or the
    /// speed mode's while nothing is picked ([`level_of_mode`]), and every glass surface draws its step from the start.
    pub(crate) fn starting(
        app: &ui::MainWindow,
        mut values: TrialValues,
        mode: u8,
        file: Option<PathBuf>,
        log: Option<PathBuf>,
    ) -> Rc<RefCell<Glass>> {
        values.step = GlassStep::of(values.quality.unwrap_or_else(|| level_of_mode(mode)));
        let glass = Self::with_values(app, values, file, log);
        glass.borrow_mut().mode = mode;
        glass
    }

    /// As [`boot`], with explicit values and paths, the step as `values` has it and no speed mode seen yet (tests).
    pub(crate) fn with_values(
        app: &ui::MainWindow,
        values: TrialValues,
        file: Option<PathBuf>,
        log: Option<PathBuf>,
    ) -> Rc<RefCell<Glass>> {
        let rows = Rc::new(slint::VecModel::<ui::GlassTrialRow>::default());
        for (i, r) in ROWS.iter().enumerate() {
            rows.push(row_of(i, r, values.sel[i]));
        }
        app.set_glass_rows(rows.clone().into());
        app.set_glass_on(values.on);
        app.set_glass_quality(shown_level(&values).cell());
        publish_layout(app, &values);
        let g = Rc::new(RefCell::new(Glass {
            values,
            mode: MODE_NOT_SEEN,
            file,
            log,
            io: Io::default(),
            rows,
            stopped: None,
            stop_logged: false,
            gpu: None,
            stamps_lost: None,
            last: None,
            cpu_seen: None,
            cpu_seq: 0,
            drawn: Vec::new(),
            reported: Vec::new(),
            slots_on: false,
            gen: 0,
            window: Window::new(Instant::now()),
            started: false,
            header_logged: false,
            tint_cache: None,
            surface: (0, 0),
            fallback_said: None,
            legacy_scene: true,
            legacy_d: true,
            frame_start: None,
            trace_epoch: None,
            why_next: 0,
            why_layers0: 0,
            why_paths0: 0,
            cpu_at: None,
            gov: None,
            frame_input: FrameInput::default(),
            screen_hz: None,
            preparation_logged: false,
            startup_pending: i_slint_renderer_femtovg::frame_trace::interval().is_some(),
            startup_epoch: i_slint_renderer_femtovg::frame_trace::interval(),
            startup_edge: None,
            startup_scene: false,
            startup_surfaces: Vec::new(),
            startup_full: None,
        }));
        g.borrow().publish_note(app);
        let (gt, aw) = (g.clone(), app.as_weak());
        app.on_glass_toggled(move |on| {
            if let (Ok(mut g), Some(a)) = (gt.try_borrow_mut(), aw.upgrade()) {
                g.set_on(&a, on);
            }
        });
        let (gq, aw) = (g.clone(), app.as_weak());
        app.on_glass_quality_picked(move |cell| {
            if let (Ok(mut g), Some(a), Some(q)) = (gq.try_borrow_mut(), aw.upgrade(), GlassQuality::of_cell(cell)) {
                g.set_quality(&a, q);
            }
        });
        let (gp, aw) = (g.clone(), app.as_weak());
        app.on_glass_pick(move |row, step| {
            if let (Ok(mut g), Some(a)) = (gp.try_borrow_mut(), aw.upgrade()) {
                g.pick(&a, row.max(0) as usize, step.max(0) as usize);
            }
        });
        let (gn, aw) = (g.clone(), app.as_weak());
        app.on_glass_pin_toggled(move |on| {
            if let (Ok(mut g), Some(a)) = (gn.try_borrow_mut(), aw.upgrade()) {
                g.set_pin(&a, on);
            }
        });
        let (gl, aw) = (g.clone(), app.as_weak());
        app.on_glass_line_pin_toggled(move |on| {
            if let (Ok(mut g), Some(a)) = (gl.try_borrow_mut(), aw.upgrade()) {
                g.set_line_pin(&a, on);
            }
        });
        g
    }

    /// Brief 6: the fullscreen line's pin, kept in the trial's file, one value for the app.
    pub(crate) fn set_line_pin(&mut self, app: &ui::MainWindow, on: bool) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        app.set_glass_line_pin(on);
        if self.values.line_pin != on {
            self.values.line_pin = on;
            self.save();
        }
    }

    /// The right pill's pin (step 3): kept in the trial's file, one value for the app.
    pub(crate) fn set_pin(&mut self, app: &ui::MainWindow, on: bool) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        app.set_glass_pin(on);
        if self.values.pin != on {
            self.values.pin = on;
            self.save();
        }
    }

    fn save(&mut self) {
        if let Some(path) = self.file.clone() {
            self.io.send(IoMsg::Values { path, text: serialize(&self.values) });
        }
    }

    /// One completed Windows scroll episode, in the glass log's Diagnostic-only detail.
    #[cfg(windows)]
    pub(crate) fn scroll_line(&mut self, line: String) {
        if detail_wanted() {
            self.log_line(format!("{} pid={} {line}\n", utc_now(), std::process::id()));
        }
    }

    fn log_line(&mut self, text: String) {
        if let Some(path) = log_target(self.log.as_ref()) {
            self.io.send(IoMsg::Log { path, text });
        }
    }

    /// The muted line at the top of the card of the fold "Customize new glass UI" in Settings, Developer (the fold is shown only
    /// with the new glass, so the line has a reader only then).
    pub(crate) fn note(&self) -> String {
        note_text(self.stopped.is_some(), self.stop_logged)
    }

    fn publish_note(&self, app: &ui::MainWindow) {
        app.set_glass_note(self.note().into());
    }

    /// The switch.
    pub(crate) fn set_on(&mut self, app: &ui::MainWindow, on: bool) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        if self.values.on == on {
            return;
        }
        self.values.on = on;
        self.save();
        // Closing step: nothing is drawn as glass until the first frame after the switch says so.
        app.set_glass_legacy_shown(true);
        // Stage 5a: the swapchain is copyable only while the new glass is chosen (applied before the next frame).
        slint_backdrop::set_frame_copy_wanted(on && self.stopped.is_none());
        if !on {
            self.flush_window(Instant::now(), true);
            if self.header_logged {
                let t = format!("{} pid={} new glass switched off\n", utc_now(), std::process::id());
                self.log_line(t);
            }
            self.header_logged = false;
            self.started = false;
            self.release(app);
        }
    }

    /// A pick by hand on the Glass quality switch: the level from now on, whatever the speed mode (the owner, 6 December
    /// 2026, message 868: "B"), saved in the trial's file and drawn at once (no fade, as a pick has always drawn).
    pub(crate) fn set_quality(&mut self, app: &ui::MainWindow, quality: GlassQuality) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        app.set_glass_quality(quality.cell());
        if self.values.quality != Some(quality) {
            self.values.quality = Some(quality);
            self.save();
        }
        self.set_step(app, GlassStep::of(quality));
    }

    /// The speed mode in use, handed on by the tick (`window_glass::follow_mode`, from `browse_limits::frame_verdict`'s
    /// mode in effect). While nothing is picked by hand the switch shows the mode's level ([`level_of_mode`]) and every
    /// glass surface draws it, changed at once as a pick changes it; a level picked by hand stays.
    pub(crate) fn follow_mode(&mut self, app: &ui::MainWindow, mode: u8) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        if self.values.quality.is_none() {
            let level = level_of_mode(mode);
            app.set_glass_quality(level.cell());
            self.set_step(app, GlassStep::of(level));
        }
    }

    /// THE ONE SETTER of the step every glass surface draws (`glass_step`). Every surface reads it in the next frame
    /// ([`params_for`]; the glass that reads the photo draws again, its key holding the step). A pick on the switch sets it
    /// ([`set_quality`](Self::set_quality)), and so does the speed mode's level while nothing is picked
    /// ([`follow_mode`](Self::follow_mode)).
    pub(crate) fn set_step(&mut self, app: &ui::MainWindow, step: GlassStep) {
        if self.values.step == step {
            return;
        }
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        // A line of the glass log holds one set of values: the old window closes here.
        self.flush_window(Instant::now(), true);
        self.window.start = Some(Instant::now());
        self.values.step = step;
        // A step that needs another pipeline (Efficient's frost without the tent) has it built now, for both renderers,
        // not on the next draw (as a row's pick does).
        self.prepare_pipelines(app);
        app.window().request_redraw();
    }

    /// Builds the pipelines the chosen values draw with, for both renderers (the glass that reads the photo and the
    /// real backdrop's two materials).
    fn prepare_pipelines(&mut self, app: &ui::MainWindow) {
        let scale = app.window().scale_factor();
        let tint = self.tint_cache.map_or(glass::GLASS_TINT, |(_, t)| t);
        if let Some(g) = self.gpu.as_mut() {
            g.renderer.prepare(&params_for(&self.values, scale, tint));
            let m = materials_for(&self.values, scale, tint);
            g.kit.prepare(&m.menu);
            g.kit.prepare(&m.pills);
        }
    }

    /// One row's step.
    pub(crate) fn pick(&mut self, app: &ui::MainWindow, row: usize, step: usize) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        if !self.values.pick(row, step) {
            return;
        }
        // A line holds one set of values: the old window closes here.
        self.flush_window(Instant::now(), true);
        self.window.start = Some(Instant::now());
        self.save();
        if let Some(r) = ROWS.get(row) {
            self.rows.set_row_data(row, row_of(row, r, step));
        }
        publish_layout(app, &self.values);
        self.publish_note(app);
        // Stage 5a: a row that needs another pipeline (the Frost row, the curve, the fringe) has it built
        // now, at the pick, for both renderers, not on the next draw.
        self.prepare_pipelines(app);
    }

    /// Frees everything on the GPU and puts every panel back to today's look.
    fn release(&mut self, app: &ui::MainWindow) {
        // Dropping the real backdrop unregisters its hook: every image is an ordinary image again.
        self.gpu = None;
        glass_registry::set_canvas(app, slint::Image::default());
        app.set_glass_canvas_fade(slint::Image::default()); // A7 (P2 C): the list fades' texture goes with it
        // A3c: the soft edge goes with the real backdrop: the stage clipped and the bars solid again.
        app.set_stage_under_on(false);
        crate::soft_edge_wire::publish(app, None);
        app.set_edge_canvas(slint::Image::default());
        app.set_edge_side_canvas(slint::Image::default());
        app.set_edge_show_canvas(slint::Image::default());
        app.set_edge_c2_canvas(slint::Image::default()); // A7 batch 2: C2's overlay
        // Stage 5b: every real-backdrop slot off too: those surfaces show the legacy blur.
        set_d_slots(app, &[], &[]);
        self.last = None;
        self.cpu_seen = None;
        self.drawn.clear();
        // Every slot off whatever `slots_on` says: no panel may stay "on" over an empty canvas.
        self.slots_on = true;
        self.slots_off(app);
        app.set_glass_canvas(slint::Image::default());
    }

    fn slots_off(&mut self, app: &ui::MainWindow) {
        if self.slots_on {
            for p in PANELS {
                set_slot(app, p, ui::GlassSlot::default());
            }
            self.slots_on = false;
        }
    }

    fn stop(&mut self, app: &ui::MainWindow, why: String) {
        let line = format!("new glass: stopped for this session after an error: {why}");
        log_event(&line);
        self.log_line(format!("{} pid={} {line}\n", utc_now(), std::process::id()));
        // Both writes above go nowhere while Diagnostic logging is off.
        self.stop_logged = detail_wanted();
        self.stopped = Some(why);
        slint_backdrop::set_frame_copy_wanted(false);
        self.release(app);
        self.publish_note(app);
    }

    /// Slint's `BeforeRendering`: decide, and draw when something changed.
    pub(crate) fn before_render(&mut self, app: &ui::MainWindow, device_queue: Option<(wgpu::Device, wgpu::Queue)>) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        if self.startup_tracing() {
            self.startup_full = None;
            self.startup_scene = false;
            self.startup_edge = None;
            self.startup_surfaces.clear();
        }
        if !self.values.on || self.stopped.is_some() {
            // Closing step: stopped, every shown surface has the legacy look (with legacy blur the flag is not read).
            // An unchanged value marks nothing dirty.
            app.set_glass_legacy_shown(true);
            // A3c: no soft edge without the real backdrop (an unchanged value marks nothing dirty).
            app.set_stage_under_on(false);
            return;
        }
        let t0 = detail_wanted().then(Instant::now);
        // The laptop log (B3, with the timestamp ring only): why this frame was asked for: the causes noted since the last frame,
        // and an animation active at its start; the item renderer's counters from here.
        let detail = self.detail_on();
        // Include the first frame on a new device, whose ring is created later in this callback.
        let warming = device_queue.as_ref().is_some_and(|(device, _)| self.gpu.as_ref().is_none_or(|g| g.device != *device));
        if let Some(t0) = t0.filter(|_| detail || warming) {
            let animated = app.window().has_active_animations();
            self.frame_input.begin(t0, animated);
            if detail {
                let why = std::mem::take(&mut self.why_next) | if animated { WHY_ANIM } else { 0 };
                if why != 0 { count_why(&mut self.window.redraw_why, why); }
                self.why_layers0 = i_slint_renderer_femtovg::layer_stats().resampled;
                self.why_paths0 = slint_backdrop::path_redraws();
            }
        }
        // Closing step: the legacy look until this frame proves otherwise (no device, an early error).
        self.legacy_scene = true;
        self.legacy_d = true;
        self.frame_start = t0;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.frame(app, device_queue, t0)));
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => self.stop(app, e),
            Err(_) => self.stop(app, "a panic inside the glass step".into()),
        }
        // The glass log's detail: a frame whose `BeforeRendering` opened no slot is not measured, and the UI renderer's
        // passes take no timestamps until it ends.
        if self.gpu.as_ref().and_then(|g| g.stamps.as_ref()).is_some_and(|st| st.open.is_none()) {
            ui_frame_unmeasured();
        }
        // The old compositor's gate (`blur-sampler-mounted`) reads this at the next tick: it starts the frame
        // a surface first shows the legacy frost, and pauses once none does.
        app.set_glass_legacy_shown(self.stopped.is_some() || self.legacy_scene || self.legacy_d);
    }

    fn frame(
        &mut self,
        app: &ui::MainWindow,
        device_queue: Option<(wgpu::Device, wgpu::Queue)>,
        t0: Option<Instant>,
    ) -> Result<(), String> {
        let Some((device, queue)) = device_queue else { return Ok(()) };
        let (scene, cpu_picture) = self.scene(app);
        if self.startup_tracing() { self.startup_scene = !scene.panels.is_empty(); }
        let t_scene = t0.map_or(Duration::ZERO, |t| t.elapsed());
        // Stage 5a: everything both renderers draw with is built here, in the first frame after the
        // glass turns on (or a new device), never on a surface's first frame.
        if self.gpu.as_ref().is_none_or(|g| g.device != device) {
            self.warm(app, &device, &queue, &scene)?;
        }
        self.collect_stamps();
        // A3c: the soft edge's condition decides `stage-under-on` before anything of this frame is laid out.
        if self.startup_tracing() && app.get_chrome_shown() && !app.get_mac_experiment_host() {
            // A refused edge still belongs to the requested look; its solid fallback cannot qualify.
            self.startup_edge = Some(crate::soft_edge_wire::layout_of(app));
        }
        let edge_on = self.edge_condition(app, Instant::now());
        // A3e (RULINGS-A3 row 4): what lies under the bands, read once: the edge reads its means back, and the GPU
        // timestamps' frame is opened for it, only when this changed or a tone is easing.
        let under = edge_on.then(|| crate::soft_edge_wire::under_key(app));
        // The real backdrop's surfaces this frame (the title bar's row among them).
        let (surfaces, row) = d_surfaces(app);
        // The scene model's plan for this frame, worked out once (the backdrop's and the edge's steps change none of
        // its inputs: the scene, the values, the last key).
        let planned = plan(&scene, &self.values, self.last.as_ref());
        // The glass log's detail (18 November 2026): with the timestamp ring (logging on), a frame the scene model measures
        // (kept or drawn, below) has its GPU timestamps opened here, before any of its GPU work, so every part of it is
        // timed.
        let measured = self.detail_on() && matches!(planned, Plan::Keep | Plan::Draw(_));
        self.frame_backdrop(app, &scene, surfaces, row, under.as_ref(), measured);
        self.frame_edge(app, edge_on, under);
        // Closing step: the scene model's panels show the legacy frost exactly when they are shown and this
        // frame does not light their slots (a fallback, below); idle (none shown) and kept or drawn they do not.
        let key = match planned {
            Plan::Idle => {
                self.legacy_scene = false;
                self.slots_off(app);
                return Ok(());
            }
            Plan::Fallback(_) => {
                bump(|s| s.fallbacks += 1);
                self.window.fallback_frames += 1;
                self.slots_off(app);
                return Ok(());
            }
            Plan::Keep => {
                self.legacy_scene = false;
                bump(|s| s.keeps += 1);
                if !self.slots_on {
                    // Back from a fallback or an unmount with nothing changed: the canvas still holds
                    // exactly this, so the panels are lit again without drawing.
                    self.gen = self.gen.wrapping_add(1);
                    for (p, r, t) in self.drawn.clone() {
                        set_slot(app, p, slot_for(r, t, scene.stage_origin, scene.scale, self.gen));
                    }
                    self.slots_on = true;
                }
                self.window.frames += 1;
                self.measure_frame_only();
                return Ok(());
            }
            Plan::Draw(key) => key,
        };
        let shapes: Vec<GlassShape> = key.shapes.iter().map(|(_, s)| *s).collect();
        self.ensure_gpu(app, &scene, &shapes)?;
        let t_ensure = t0.map_or(Duration::ZERO, |t| t.elapsed());
        if let PhotoId::Cpu(n) = key.photo {
            if !self.ensure_cpu_photo(n, cpu_picture.as_ref())? {
                // No pixels, or over this device's texture limit: today's look for this frame.
                bump(|s| s.fallbacks += 1);
                self.window.fallback_frames += 1;
                self.slots_off(app);
                return Ok(());
            }
        }
        let params = params_for_key(&self.values, &key, scene.scale, scene.tint);
        let tiles = match self.draw(&scene, &key, &shapes, &params)? {
            Ok(t) => t,
            Err(why) => {
                // Stage 5a: a state the canvas cannot hold (more than `glass::MAX_SHAPES` shapes, a frost wider than the
                // renderer takes) is today's look for this frame, never the end of the glass.
                bump(|s| s.fallbacks += 1);
                self.window.fallback_frames += 1;
                self.slots_off(app);
                self.last = None;
                if self.fallback_said != Some(why) {
                    self.fallback_said = Some(why);
                    log_event(&format!("new glass: one frame in today's look: {why}"));
                }
                return Ok(());
            }
        };
        // The panels' slots.
        self.gen = self.gen.wrapping_add(1);
        self.drawn.clear();
        let mut shown = [false; PANELS.len()];
        for ((panel, _), tile) in key.shapes.iter().zip(tiles.iter()) {
            let r = self.reported.iter().find(|(p, _)| p == panel).map(|(_, r)| *r).expect("a drawn panel is reported");
            set_slot(app, *panel, slot_for(r, *tile, scene.stage_origin, scene.scale, self.gen));
            shown[PANELS.iter().position(|p| p == panel).unwrap_or(0)] = true;
            self.drawn.push((*panel, r, *tile));
        }
        for (i, p) in PANELS.iter().enumerate() {
            if !shown[i] {
                set_slot(app, *p, ui::GlassSlot::default());
            }
        }
        self.slots_on = true;
        self.legacy_scene = false;
        self.last = Some(key);
        bump(|s| s.draws += 1);
        self.window.updates += 1;
        self.window.frames += 1;
        let cpu = t0.map_or(Duration::ZERO, |t| {
            let elapsed = t.elapsed();
            self.window.cpu_us.push(elapsed.as_secs_f64() * 1e6);
            elapsed
        });
        // Stage 5a (the laptop's one 21.9 ms update): a slow update says where its time went.
        if cpu.as_secs_f64() > 0.005 {
            let ms = |d: Duration| d.as_secs_f64() * 1e3;
            let line = format!(
                "new glass: slow glass update {:.1} ms (reading the window {:.1}, setting up {:.1}, drawing and submitting {:.1}; glass area {} px)",
                ms(cpu),
                ms(t_scene),
                ms(t_ensure.saturating_sub(t_scene)),
                ms(cpu.saturating_sub(t_ensure)),
                glass_area(&shapes)
            );
            log_event(&line);
            self.log_line(format!("{} pid={} {line}\n", utc_now(), std::process::id()));
        }
        if !self.started {
            self.started = true;
            // The frame-rate judge's fifth floor: the screen's rate, as the start line says it.
            self.screen_hz = refresh_mhz(app).map(|mhz| f64::from(mhz) / 1000.0);
            if let Some(g) = self.gov.as_mut() {
                g.set_screen_hz(self.screen_hz);
            }
        }
        if !self.header_logged && log_target(self.log.as_ref()).is_some() && !self.ring_pending() {
            self.header_logged = true;
            let line = self.header(app);
            self.log_line(line);
        }
        Ok(())
    }

    /// A frame that shows the glass without redrawing it is timed too (with the ring): its slot is opened here when the
    /// backdrop's step did not open it (no real backdrop).
    fn measure_frame_only(&mut self) {
        let Some(g) = self.gpu.as_mut() else { return };
        let Some(st) = g.stamps.as_mut() else { return };
        let _ = st.open_frame(&g.device, &g.queue);
    }

    /// Finishes GPU read-backs (never waits). A failed one ends the timestamps for the session. True when it polled
    /// the device (the soft edge's read-back then needs no poll of its own).
    fn collect_stamps(&mut self) -> bool {
        let Some(g) = self.gpu.as_mut() else { return false };
        // Stage 5a: `poll` takes the device's lock, which the upload thread holds while it writes a large
        // photo (a suspect for the laptop's 21.9 ms update), so only while a read-back is mapping; the
        // ring is read whenever a slot is not free (`ring_work`).
        let (poll, collect) = ring_work(&g.stamps.as_ref().map(Stamps::states).unwrap_or_default());
        if !collect {
            return false;
        }
        if poll {
            let _ = g.device.poll(wgpu::PollType::Poll);
        }
        let ok = match g.stamps.as_mut() {
            Some(s) => s.collect(&mut self.window),
            None => true,
        };
        // The frame-rate judge (with the timestamp ring only): the frames read back, in the order drawn.
        if let Some(fed) = g.stamps.as_mut().map(|s| std::mem::take(&mut s.gov_fed)).filter(|f| !f.is_empty()) {
            let gov = self.gov.get_or_insert_with(|| Governor::new(self.screen_hz));
            let w = &mut self.window;
            w.gov_screen = gov.screen_hz().is_some();
            for f in &fed {
                let r = gov.feed(f);
                if r.judged {
                    w.gov_judged += 1;
                    for (n, over) in w.gov_over.iter_mut().zip(r.over) {
                        *n += u32::from(over);
                    }
                } else {
                    w.gov_idle += 1;
                }
                for l in &r.lines {
                    log_event(l);
                }
            }
        }
        if !ok {
            g.stamps = None;
            let why = "a GPU read-back failed; GPU times stopped for this session".to_string();
            log_event(&format!("new glass: {why}"));
            self.stamps_lost = Some(why);
        }
        poll
    }

    /// Slint's `AfterRendering`. Like every entry point of the trial, a panic here stops the trial and
    /// never reaches the app.
    pub(crate) fn after_render(&mut self, app: &ui::MainWindow) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Glass);
        // Lane Y: the whole frame's main-thread time (everything Slint drew, flushed and submitted after
        // `BeforeRendering`, the glass included; not the wait for the next image, not the present).
        if let Some(t) = self.frame_start.take() {
            self.window.cpu_frame_us.push(t.elapsed().as_secs_f64() * 1e6);
        }
        if self.gpu.is_none() {
            return;
        }
        let startup = self.startup_tracing();
        let mut backdrop_complete = !startup || (self.startup_surfaces.is_empty() && self.startup_edge.is_none());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut redraw = false;
            if let Some(g) = self.gpu.as_mut() {
                if let Some(b) = g.backdrop.as_mut() {
                    let mut rep = b.end_frame(Instant::now());
                    if startup {
                        let edge_ok = self.startup_edge.is_none_or(|l| {
                            use crate::soft_edge_wire::BANDS;
                            let required = BANDS.map(|band| l.rect(band).is_some());
                            let markers = BANDS.into_iter().filter(|band| l.marker(*band) && l.rect(*band).is_some()).count();
                            rep.edge.len() >= markers && b.edge_frame().is_some_and(|f| f.failed.is_empty()
                                && required.into_iter().zip(f.drawn).all(|(need, drew)| !need || drew))
                        });
                        backdrop_complete = rep.failed.is_empty() && edge_ok
                            && self.startup_surfaces.iter().all(|s| rep.drawn.iter().any(|d| d.0 == *s));
                    }
                    if let Some(i) = g.stamps.as_ref().and_then(|st| st.open) {
                        let marks: Vec<(Surface, u32)> = rep.drawn.iter().filter_map(|(s, _, _, q)| q.map(|q| (*s, q))).collect();
                        // Fix 1: the bottom show edge's GPU time is counted with the bands' (it was one of their markers).
                        let e_marks: Vec<u32> = rep.edge.iter().filter_map(|e| e.3).chain(rep.edge_show_q).collect();
                        let slot = &mut g.stamps.as_mut().expect("open").slots[i];
                        slot.d_n = marks
                            .iter()
                            .map(|(_, q)| *q)
                            .chain(e_marks.iter().copied())
                            .chain(rep.edge_side_q)
                            .map(|q| q + 2)
                            .max()
                            .unwrap_or(0);
                        slot.d_marks = marks;
                        slot.e_marks = e_marks;
                        slot.e_side = rep.edge_side_q;
                        // The glass log: the frame's other parts.
                        slot.parts_n = rep.parts_n;
                        slot.spans = std::mem::take(&mut rep.spans);
                    }
                    // A3c: the soft edge's bands this frame.
                    if !rep.edge.is_empty() {
                        let w = &mut self.window;
                        w.e_frames += 1;
                        w.e_markers += rep.edge.len() as u32;
                        w.e_flushes += rep.edge.iter().filter(|e| e.1).count() as u32;
                        w.e_cpu_us.push(rep.edge.iter().map(|e| f64::from(e.0)).sum());
                        w.e_flush_us.push(rep.edge.iter().map(|e| f64::from(e.2)).sum());
                    }
                    b.edge_end();
                    if b.edge_easing() {
                        redraw = true;
                    }
                    // LGLASS: an eased surface's darkness still moving, or a read on its way that may show it moving, keeps the
                    // frames coming (`glass_backdrop::ease`, "which reads ask").
                    if b.ease_asks_next() {
                        redraw = true;
                    }
                    self.window.d_panel_kept[0] += rep.kept.0;
                    self.window.d_panel_kept[1] += rep.kept.1;
                    if !rep.drawn.is_empty() {
                        let w = &mut self.window;
                        w.d_frames += 1;
                        w.d_markers += rep.drawn.len() as u32;
                        w.d_flushes += rep.drawn.iter().filter(|d| d.2).count() as u32;
                        w.d_cpu_frame_us.push(rep.drawn.iter().map(|d| f64::from(d.1)).sum());
                        let [flush, build, submit] = rep.split_us.map(f64::from);
                        w.d_cpu_flush_us.push(flush);
                        w.d_cpu_build_us.push(build);
                        w.d_cpu_submit_us.push(submit);
                        for (s, us, _, _) in &rep.drawn {
                            w.d_cpu_surface_us.push(f64::from(*us));
                            w.d_fed.insert(s.name());
                        }
                    }
                    if let Some((w, h)) = rep.atlas_grew {
                        log_event(&format!("new glass: the backdrop's frost targets grew to {w}x{h} (no pipeline rebuilt)"));
                    }
                    if let Some((w, h)) = rep.copy_grew {
                        log_event(&format!("new glass: the backdrop's frame copy grew to {w}x{h}"));
                    }
                    for (s, line) in &rep.failed {
                        redraw = true;
                        if *s == Surface::Edge {
                            self.window.e_fallback_frames += 1;
                        } else {
                            self.window.d_fallback_frames += 1;
                        }
                        let line = format!("new glass: {line}");
                        log_event(&line);
                        if let Some(path) = log_target(self.log.as_ref()) {
                            self.io.send(IoMsg::Log { path, text: format!("{} pid={} {line}\n", utc_now(), std::process::id()) });
                        }
                    }
                    // IDLEDRAW: a frame the glass asks for itself is not a change under the eased surfaces (`ease`,
                    // "which reads ask").
                    if redraw {
                        b.ease_no_change();
                    }
                }
                if let Some(st) = g.stamps.as_mut() {
                    if let Some(i) = st.open {
                        st.slots[i].gov = Some(self.frame_input.finish(Instant::now()));
                    }
                    st.close(&g.device, &g.queue);
                    ui_frame_ended();
                }
            }
            redraw
        }));
        if startup && r.is_ok() && self.stopped.is_none()
            && full_glass_encoded(self.startup_scene, !self.legacy_scene && self.slots_on,
                !self.startup_surfaces.is_empty(), backdrop_complete) {
            self.startup_full = i_slint_renderer_femtovg::frame_trace::current_frame();
        }
        // The laptop log (B3): a moving layer or path in this frame asked for the next one; so does the edge, below.
        if self.detail_on() {
            if i_slint_renderer_femtovg::layer_stats().resampled > self.why_layers0 {
                self.why_next |= WHY_LAYER;
            }
            if slint_backdrop::path_redraws() > self.why_paths0 {
                self.why_next |= WHY_PATH;
            }
            if matches!(r, Ok(true)) {
                self.why_next |= WHY_EDGE;
            }
        }
        match r {
            // A surface that failed shows the legacy blur from the next frame: ask for that frame now.
            Ok(true) => app.window().request_redraw(),
            Ok(false) => {}
            Err(_) => self.stop(app, "a panic after the frame (GPU timestamps)".into()),
        }
    }

    /// Only a presented draw with this identity can claim the full glass milestone.
    pub(crate) fn full_glass_frame(&self) -> Option<u64> { self.startup_full }

    fn startup_tracing(&self) -> bool {
        self.startup_pending && detail_wanted() && self.startup_epoch == i_slint_renderer_femtovg::frame_trace::interval()
    }

    /// The one real full-glass present ends startup evidence collection for this session.
    pub(crate) fn startup_presented(&mut self) {
        self.startup_pending = false;
        self.startup_full = None;
        self.startup_surfaces.clear();
        self.startup_edge = None;
    }

    /// Main-window input as recorded by the event filter. None until the person first acts.
    pub(crate) fn set_input_clock(&mut self, clock: Rc<Cell<Option<Instant>>>) {
        self.frame_input.clock = Some(clock);
    }

    /// The frame-rate judge's summary into the app log, at shutdown (only while Diagnostic logging is on, and only
    /// when it judged anything this session).
    pub(crate) fn governor_summary(&self) {
        if let (Some(g), true) = (self.gov.as_ref(), detail_wanted()) {
            log_event(&g.summary());
        }
    }

    /// The laptop log: whether the timestamp ring is there (it always carries the glass log's detail; what B1 to B5
    /// follow).
    fn detail_on(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| g.stamps.is_some())
    }

    /// Whether the timestamp ring should exist on `device`: Diagnostic logging is on (the glass log is written only then,
    /// and nothing else reads a GPU time), the device has GPU timestamps, and no ring failed this session (a failed one
    /// stays failed: `stamps_lost`).
    fn ring_wanted(&self, device: &wgpu::Device) -> bool {
        detail_wanted() && self.stamps_lost.is_none() && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
    }

    /// Logging is on and the ring is wanted, but the tick has not made it yet: what was gathered so far belongs to the
    /// time logging was off, so it writes no line ([`flush_window`](Self::flush_window)) and no start line yet.
    fn ring_pending(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| g.stamps.is_none() && self.ring_wanted(&g.device))
    }

    /// The diagnostic interval owns only requester and surface-call aggregates.
    fn sync_trace_interval_at(&mut self, now: Instant, epoch: Option<u64>) {
        if self.trace_epoch == epoch { return; }
        self.trace_epoch = epoch;
        let w = &mut self.window;
        w.redraw_why[5..].fill(0);
        w.traced_frames = 0;
        w.presented_frames = 0;
        w.coalesced_requests = 0;
        w.acquire_calls = 0;
        w.surface_acquire_us.clear();
        w.surface_present_us.clear();
        w.trace_start = epoch.map(|_| now);
        w.trace_seconds = 0.;
        // An empty ordinary-glass window has no measurement interval to preserve.
        if !self.values.on && w.updates == 0 && w.frames == 0 && w.d_frames == 0 && w.d_fallback_frames == 0
            && w.e_frames == 0 && w.e_fallback_frames == 0 && w.e_side_draws == 0 && w.e_show_draws == 0 {
            w.start = Some(now);
        }
    }

    /// One drawn frame's primary demand and actual surface calls, even with ordinary glass off.
    pub(crate) fn completed_frame(&mut self, frame: &i_slint_renderer_femtovg::frame_trace::Frame) {
        self.completed_frame_at(frame, Instant::now(), i_slint_renderer_femtovg::frame_trace::interval());
    }
    fn completed_frame_at(&mut self, frame: &i_slint_renderer_femtovg::frame_trace::Frame, now: Instant, epoch: Option<u64>) {
        use i_slint_renderer_femtovg::frame_trace::Cause;
        self.sync_trace_interval_at(now, epoch);
        let w = &mut self.window;
        w.trace_start.get_or_insert(now);
        w.traced_frames += 1;
        w.presented_frames += u32::from(frame.presented);
        w.coalesced_requests += u64::from(frame.coalesced);
        let index = if frame.cause == Cause::Other { 5 } else { 6 + frame.cause as usize };
        w.redraw_why[index] += 1;
        if !frame.acquire_us.is_empty() {
            w.acquire_calls += frame.acquire_us.len() as u32;
            w.surface_acquire_us.push(frame.acquire_us.iter().sum());
        }
        if let Some(us) = frame.present_us { w.surface_present_us.push(us); }
    }

    /// The tick (every 16 to 125 ms): finishes GPU read-backs and writes a window's line when it is due.
    pub(crate) fn on_tick(&mut self, app: &ui::MainWindow, now: Instant) {
        if !self.values.on || self.stopped.is_some() {
            if detail_wanted() { self.flush_window(now, false); }
            return;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let polled = self.collect_stamps();
            // The tick wakes the edge when a mean moves its tone, a slot frees for a missed measurement, or the edge can
            // turn on; and (LGLASS) when a read of the eased surfaces' darkness shows one still moving. These reasons
            // together ask for one frame.
            let read = self.gpu.as_mut().and_then(|g| g.backdrop.as_mut()).is_some_and(|b| b.edge_collect(polled));
            let eased = self.gpu.as_mut().and_then(|g| g.backdrop.as_mut()).is_some_and(|b| b.ease_collect(polled));
            let turn_on = !app.get_stage_under_on() && self.edge_condition(app, now);
            if read || eased || turn_on {
                // IDLEDRAW: the glass's own frame (`ease`, "which reads ask").
                if let Some(b) = self.gpu.as_ref().and_then(|g| g.backdrop.as_ref()) {
                    b.ease_no_change();
                }
                app.window().request_redraw();
                if self.detail_on() {
                    self.why_next |= WHY_TICK;
                }
            }
            self.flush_window(now, false);
            self.follow_logging(now);
        }));
        if r.is_err() {
            self.stop(app, "a panic in the new glass's tick".into());
        }
    }

    /// The timestamp ring follows Diagnostic logging (between frames: this runs on the tick). Logging switched off: the
    /// window so far is closed (no line: glass-perf.log is written only while logging is on) and the ring is dropped, so
    /// no frame makes, writes, resolves or reads back a timestamp. Logging switched on: the window gathered while it was
    /// off is closed without a line, and the ring is made (with its detail, on the main window's renderer), so the next
    /// window's line carries GPU times. A ring that cannot be made ends the GPU times for the session, as a failed
    /// read-back does; "off because logging is off" is not a failure and says nothing.
    fn follow_logging(&mut self, now: Instant) {
        let Some(g) = self.gpu.as_ref() else { return };
        let want = self.ring_wanted(&g.device);
        if g.stamps.is_some() == want {
            return;
        }
        self.flush_window(now, true);
        let Some(g) = self.gpu.as_mut() else { return };
        if !want {
            // Its `Drop` takes the UI renderer's timestamp source away.
            g.stamps = None;
            return;
        }
        let ui_renderer = g.ui_renderer.clone();
        let scope_oom = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let scope_val = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let stamps = Stamps::new(&g.device, &g.queue, ui_renderer);
        let e_val = poll_ready(scope_val.pop()).flatten();
        let e_oom = poll_ready(scope_oom.pop()).flatten();
        match e_val.or(e_oom) {
            None => g.stamps = Some(stamps),
            Some(e) => {
                drop(stamps);
                let why = format!("the GPU timestamps could not be set up ({e}); GPU times stopped for this session");
                log_event(&format!("new glass: {why}"));
                self.stamps_lost = Some(why);
            }
        }
    }

    /// Writes the window's line when it is due (or now, `force`), if the glass drew in it.
    fn flush_window(&mut self, now: Instant, force: bool) {
        self.sync_trace_interval_at(now, i_slint_renderer_femtovg::frame_trace::interval());
        let age = now.saturating_duration_since(self.window.started());
        if !force && age < WINDOW {
            return;
        }
        let in_flight = self.gpu.as_ref().and_then(|g| g.stamps.as_ref()).is_some_and(Stamps::in_flight);
        if !force && in_flight && age < WINDOW + WINDOW_GRACE {
            return;
        }
        let mut w = std::mem::replace(&mut self.window, Window::new(now));
        w.trace_seconds = w.trace_start.map_or(0., |start| now.saturating_duration_since(start).as_secs_f64());
        // The laptop log (B4, with the timestamp ring only): the process's CPU time over the window's wall time, from the
        // CPU time at the window's start (none for the first window after the ring was made).
        if self.detail_on() {
            let cpu = process_cpu();
            if let (Some((t, c0)), Some(c)) = (self.cpu_at, cpu) {
                w.cpu_busy = cpu_share(c0, c, now.saturating_duration_since(t));
            }
            self.cpu_at = cpu.map(|c| (now, c));
        } else {
            self.cpu_at = None;
        }
        if w.traced_frames == 0 && w.updates == 0 && w.d_frames == 0 && w.d_fallback_frames == 0 && w.e_frames == 0 && w.e_fallback_frames == 0 && w.e_side_draws == 0 && w.e_show_draws == 0 {
            return;
        }
        // With logging off the window is closed above and its line is not even made; nor while the ring is still to be
        // made (logging just switched on: the window was gathered while it was off).
        if log_target(self.log.as_ref()).is_none() || self.ring_pending() {
            return;
        }
        let shapes: Vec<GlassShape> = self.last.as_ref().map(|k| k.shapes.iter().map(|(_, s)| *s).collect()).unwrap_or_default();
        let stamps = if self.detail_on() {
            Ok(())
        } else {
            Err(self.stamps_lost.clone().unwrap_or_else(|| NO_STAMPS.to_string()))
        };
        let line = window_text(
            &utc_now(),
            age.as_secs_f64(),
            &w,
            stamps.as_ref().map(|_| ()).map_err(String::as_str),
            glass_area(&shapes),
            self.surface,
            self.last.as_ref().map_or(0.0, |k| k.scale),
            &self.values,
        );
        self.log_line(line);
    }

    fn header(&self, app: &ui::MainWindow) -> String {
        let adapter = ADAPTER.lock().ok().and_then(|a| a.clone());
        let a = match adapter {
            Some(i) => format!(
                "adapter='{}' type={:?} vendor=0x{:04x} device=0x{:04x} backend={:?} driver='{}' driver_info='{}'",
                i.name, i.device_type, i.vendor, i.device, i.backend, i.driver, i.driver_info
            ),
            None => "adapter=unknown".to_string(),
        };
        let refresh = refresh_mhz(app).map_or("unknown".to_string(), |mhz| format!("{:.3}Hz", f64::from(mhz) / 1000.0));
        let size = app.window().size();
        let ts = if self.gpu.as_ref().is_some_and(|g| g.stamps.is_some()) {
            "yes".to_string()
        } else {
            format!("no ({})", self.stamps_lost.as_deref().unwrap_or(NO_STAMPS))
        };
        let canvas = self.gpu.as_ref().map_or((0, 0), |g| g.renderer.canvas_size());
        // The log's version and its detail at its end (`log=2`: `frame_gpu_ms` opens at the start of the glass step and
        // spans the UI renderer's stamped passes, so it is not compared with logs before this; `detail=on` with the
        // timestamp ring, `off` on a device without GPU timestamps or after the ring failed), then
        // the number of queued frames requested (`oom_watch::frame_latency`, normally one on Windows and two on macOS), so
        // two runs' logs can be told apart; then (the laptop log, B5) the present mode in force (`unknown` before the
        // window's surface is configured).
        let detail = if self.detail_on() { "on" } else { "off" };
        format!(
            "{} pid={} new glass started: Falcon {} {a} surface={}x{} scale={:.2} refresh={refresh} gpu_timestamps={ts} canvas={}x{} warm_ms={:.1} backdrop={} log=2 detail={detail} frame_latency={} present_mode={}\n",
            utc_now(),
            std::process::id(),
            env!("CARGO_PKG_VERSION"),
            size.width,
            size.height,
            app.window().scale_factor(),
            canvas.0,
            canvas.1,
            self.gpu.as_ref().map_or(0.0, |g| g.warm_ms),
            match self.gpu.as_ref().and_then(|g| g.backdrop.as_ref()) {
                Some(b) => {
                    let c = b.canvas_size();
                    format!("{}x{}{}", c.0, c.1, if slint_backdrop::frame_readable() { "" } else { "-frame-not-readable" })
                }
                None => "none".to_string(),
            },
            crate::oom_watch::frame_latency(),
            slint_backdrop::present_mode().map_or("unknown".to_string(), |m| format!("{m:?}")),
        )
    }

    /// Reads what lies under the panels from the window, and the CPU picture on the stage when there is
    /// one (its pixels are read only if it has to be uploaded).
    fn scene(&mut self, app: &ui::MainWindow) -> (Scene<PhotoId>, Option<slint::Image>) {
        let scale = app.window().scale_factor();
        let size = app.window().size();
        self.surface = (size.width, size.height);
        let origin = [app.get_stage_x(), app.get_content_top()];
        let blocked = if app.get_compare() {
            Some("A/B Compare")
        } else if app.get_empty_state() {
            Some("no photo")
        } else if app.get_cur_failed() || app.get_cur_unsupported() {
            Some("a failed or unsupported file")
        } else {
            None
        };
        // While a photo loads the stage shows its 256 px stand-in (a CPU picture) or the previous photo
        // under the scrim; both are read like any photo. `img-*` describe the picture on stage: the
        // aspect is set when it is presented (`render_display::step_display`), and kept while the stage is stale.
        let mut photo_px = (0, 0);
        let (photo, cpu_picture) = if blocked.is_some() {
            (None, None)
        } else {
            let img = app.get_photo();
            photo_px = (img.size().width, img.size().height);
            if let Some(t) = img.to_wgpu_29_texture() {
                (Some(PhotoId::Gpu(t)), None)
            } else if img.size().width > 0 && img.size().height > 0 {
                let n = match &self.cpu_seen {
                    Some((seen, n)) if *seen == img => *n,
                    _ => self.cpu_seq + 1,
                };
                (Some(PhotoId::Cpu(n)), Some(img))
            } else {
                (None, None)
            }
        };
        let s = app.get_glass_scrim().color();
        let scrim = if s.alpha() == 0 {
            [0.0; 4]
        } else {
            [s.red(), s.green(), s.blue(), s.alpha()].map(|c| f32::from(c) / 255.0)
        };
        let (ix, iy, iw, ih) = (app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h());
        let photo_rect = crate::soft_edge_wire::photo_rect(app.get_photo_registered(),
            [(origin[0] + ix) * scale, (origin[1] + iy) * scale, iw * scale, ih * scale], photo_px);
        let region = app.get_region_active().then(|| {
            let (u0, v0, u1, v1) = (app.get_region_u0(), app.get_region_v0(), app.get_region_u1(), app.get_region_v1());
            let rect = [
                (origin[0] + ix + u0 * iw) * scale,
                (origin[1] + iy + v0 * ih) * scale,
                (u1 - u0) * iw * scale,
                (v1 - v0) * ih * scale,
            ];
            (app.get_region_photo().to_wgpu_29_texture().map(PhotoId::Gpu), rect)
        });
        let (panels, hover, reported) = scene_panels(app, origin);
        self.reported = reported;
        let light = app.get_glass_light_on().then(|| {
            let g = app.get_glass_light_rpill();
            Rect { x: g.x, y: g.y, w: g.w, h: g.h }
        });
        let rect = |g: ui::GlassRect| Rect { x: g.x, y: g.y, w: g.w, h: g.h };
        let backing = app.get_glass_back_on().then(|| [rect(app.get_glass_back_flag()), rect(app.get_glass_back_rej())]);
        let row_light = app.get_glass_rowlight_on().then(|| rect(app.get_glass_rowlight()));
        let zoom_backing = app.get_glass_zoomback_on().then(|| rect(app.get_glass_zoomback()));
        let theme = app.global::<ui::Theme>();
        let st = theme.get_stage();
        let gamut = app.get_output_gamut();
        let tint = match self.tint_cache {
            Some((g, t)) if g == gamut => t,
            _ => {
                let [r, g, b] = falcon_color::transform_rgb8(
                    [16, 16, 16],
                    falcon_color::Gamut::Srgb,
                    falcon_color::Gamut::from_i32(gamut),
                );
                let t = [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0];
                self.tint_cache = Some((gamut, t));
                t
            }
        };
        let scene = Scene {
            blocked,
            photo,
            region,
            photo_rect,
            panels,
            hover,
            light,
            backing,
            row_light,
            zoom_backing,
            // Brief 4, T7: the zoom button's radius is the switch's (`SegPill`): the same theme token.
            zoom_radius: theme.get_radius_ctrl(),
            stage_origin: origin,
            scale,
            radius: theme.get_radius(),
            outside: [f32::from(st.red()) / 255.0, f32::from(st.green()) / 255.0, f32::from(st.blue()) / 255.0],
            tint,
            scrim,
        };
        (scene, cpu_picture)
    }

    /// Makes the trial's texture hold CPU picture `n`. Uploads only when it does not already (a new
    /// picture, or a new device); remakes the texture only when the picture's size changed. False when
    /// the picture has no pixels or is over this device's texture limit.
    ///
    /// THIS WRITE STAYS ON THE INTERFACE THREAD, AND WHY (the drag-smoothness round, stage 5, 15 November
    /// 2026; the review asked). What comes here is a picture the stage shows from CPU pixels: the 256 px
    /// stand-in while a photo loads (at most 256 KiB, once per photo), and a frame of a playing animated
    /// GIF (`render_display::step_gif_advance`: one new picture per GIF frame, so this runs once per GIF frame
    /// while a glass panel is drawn over it, and a GIF of 512 x 512 or more is 1 MiB or more). Measured
    /// on a real device without a window (release build, 40 writes each, the write and its submit):
    /// 0.05 ms at 512 x 512, 0.07 ms at 800 x 600, 0.14 ms at 1280 x 720, 0.38 ms at 1920 x 1080 (worst
    /// single write 0.6 ms). The same frames through a pooled staging buffer (`falcon_gpu::stage`)
    /// measured the same (0.05, 0.08, 0.14, 0.35 ms): at these sizes the time is the copy of the pixels,
    /// which either way is made here. The defect that round removed was different in kind: the UPLOAD
    /// thread held wgpu's locks for 16 to 50 ms per full-size photo and this thread waited behind it.
    /// Moving this write to the upload thread would put the glass a frame behind the GIF under it, which
    /// a person would see. Slint uploads the same picture for the stage itself, on this thread too.
    fn ensure_cpu_photo(&mut self, n: u64, picture: Option<&slint::Image>) -> Result<bool, String> {
        let g = self.gpu.as_mut().expect("warm ran");
        if g.cpu.as_ref().is_some_and(|c| c.n == n) {
            return Ok(true);
        }
        let Some(px) = picture.and_then(slint::Image::to_rgba8) else { return Ok(false) };
        let (w, h) = (px.width(), px.height());
        let limit = g.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > limit || h > limit {
            return Ok(false);
        }
        let scope_oom = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let scope_val = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
        if g.cpu.as_ref().is_none_or(|c| c.size != (w, h)) {
            let texture = g.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("glass-trial-cpu-photo"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            g.cpu = Some(CpuPhoto { n: 0, size: (w, h), texture, view });
            bump(|s| s.cpu_textures += 1);
        }
        let c = g.cpu.as_mut().expect("made above");
        g.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &c.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            px.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let e_val = poll_ready(scope_val.pop()).flatten();
        let e_oom = poll_ready(scope_oom.pop()).flatten();
        if let Some(e) = e_val.or(e_oom) {
            return Err(format!("uploading the stage's picture: {e}"));
        }
        c.n = n;
        bump(|s| s.uploads += 1);
        if let Some(p) = picture {
            self.cpu_seen = Some((p.clone(), n));
        }
        self.cpu_seq = self.cpu_seq.max(n);
        Ok(true)
    }

    /// Stage 5a: turning the glass on. The shared kit with BOTH materials' pipelines (the panels' and
    /// pills', the menus'), the panels' canvas and frost targets, the real backdrop's canvas, frost
    /// targets, frame copy and bind groups, and the timestamp ring: all built now, timed, and logged.
    /// Nothing of this is built again on a surface's first frame; a bigger state only grows a canvas.
    fn warm(&mut self, app: &ui::MainWindow, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene<PhotoId>) -> Result<(), String> {
        let t0 = detail_wanted().then(Instant::now);
        #[cfg(windows)]
        let trace = (t0.is_some() && !self.preparation_logged).then(wgpu::hal::dx12::startup_trace::Scope::begin);
        self.gpu = None;
        self.last = None;
        let shapes: Vec<GlassShape> =
            scene.panels.iter().map(|(_, r)| shape_of(*r, scene.stage_origin, scene.scale, scene.radius)).collect();
        let size = canvas_for(app.get_stage_h(), scene.scale, scene.radius, &shapes);
        let limit = device.limits().max_texture_dimension_2d;
        if size.0 > limit || size.1 > limit {
            return Err(format!("the glass canvas would be {}x{}, over this device's {limit}", size.0, size.1));
        }
        let scope_oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let scope_val = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let kit = GlassKit::new(device);
        let params = params_for(&self.values, scene.scale, scene.tint);
        let made = GlassRenderer::with_kit(kit.clone(), size.0, size.1).map(|mut r| {
            r.prepare(&params);
            r
        });
        let m = materials_for(&self.values, scene.scale, scene.tint);
        let win = app.window().size().to_logical(scene.scale);
        let (dc, da) = glass_backdrop::sizes_for((win.width, win.height), scene.scale, glass::twoway_radius(m.menu.twoway_sigma_device()));
        let fits = |c: (u32, u32)| c.0 <= limit && c.1 <= limit;
        let backdrop = if fits(dc) && fits(da) { Some(Backdrop::new(kit.clone(), dc, da, &m)) } else { None };
        // The timestamp ring, only while Diagnostic logging is on (`follow_logging` takes a change at the tick).
        let ui_renderer = slint_backdrop::pass_timestamp_target(app.window(), device);
        let stamps = self.ring_wanted(device).then(|| Stamps::new(device, queue, ui_renderer.clone()));
        let e_val = poll_ready(scope_val.pop()).flatten();
        let e_oom = poll_ready(scope_oom.pop()).flatten();
        if let Some(e) = e_val.or(e_oom) {
            return Err(format!("setting up the glass: {e}"));
        }
        let renderer = made.map_err(|e| format!("{e:#}"))?;
        let backdrop = match backdrop {
            Some(Ok(b)) => Some(b),
            Some(Err(e)) => {
                log_event(&format!("new glass: the real backdrop could not be set up ({e}); its surfaces keep the legacy blur"));
                None
            }
            None => {
                log_event("new glass: the real backdrop's canvas would exceed this device's texture limit; its surfaces keep the legacy blur");
                None
            }
        };
        let image = slint::Image::try_from(renderer.canvas_texture().clone())
            .map_err(|e| format!("Slint refused the glass canvas: {e}"))?;
        app.set_glass_canvas(image);
        glass_registry::set_canvas(app, backdrop.as_ref().map(Backdrop::image).unwrap_or_default());
        #[allow(unused_mut)]
        let mut split = crate::glass_startup::Split::default();
        #[cfg(windows)]
        if let Some(trace) = trace {
            let stats = trace.finish();
            // A scope also runs on Vulkan, but only DX12 enters its HAL hooks.
            if stats.compiler.is_some() {
                split = crate::glass_startup::Split {
                    compiler: stats.compiler, stages: Some(stats.stages), shipped: Some(stats.shipped),
                    hits: Some(stats.cache_hits), psos: Some(stats.psos),
                    translate: stats.translate, compile: stats.compile, pso: stats.pso,
                };
            }
        }
        let warm_ms = t0.map_or(0.0, |t| {
            let warm_time = t.elapsed();
            let warm_ms = warm_time.as_secs_f64() * 1e3;
            if !self.preparation_logged {
                log_event(&crate::glass_startup::summary(&format!("{:?}", device.adapter_info().backend), warm_time, split));
                self.preparation_logged = true;
            }
            log_event(&format!(
                "new glass: turned on in {warm_ms:.1} ms ({} pipelines, panels' canvas {}x{}, backdrop canvas {}, frame {})",
                kit.pipeline_count(),
                size.0,
                size.1,
                backdrop.as_ref().map_or("none".to_string(), |b| format!("{}x{}", b.canvas_size().0, b.canvas_size().1)),
                if slint_backdrop::frame_format().is_some() { "known" } else { "not yet known" },
            ));
            warm_ms
        });
        self.gpu = Some(Gpu {
            device: device.clone(),
            queue: queue.clone(),
            kit,
            backdrop,
            warm_ms,
            renderer,
            photo: None,
            cpu: None,
            region: None,
            stamps,
            ui_renderer,
        });
        self.publish_note(app);
        Ok(())
    }

    /// The panels' canvas grows when a state needs more (a new texture; the kit's pipelines are kept).
    fn ensure_gpu(&mut self, app: &ui::MainWindow, scene: &Scene<PhotoId>, shapes: &[GlassShape]) -> Result<(), String> {
        let rows = glass::twoway_radius(params_for(&self.values, scene.scale, scene.tint).twoway_sigma_device());
        let g = self.gpu.as_mut().expect("warm ran");
        let needed = match glass::layout(shapes, scene.scale, [scene.photo_rect[0], scene.photo_rect[1]], g.renderer.canvas_size(), rows) {
            Err(glass::LayoutError::CanvasTooSmall { .. }) => true,
            // Fits, or cannot fit any canvas (too many shapes, too wide a frost): `draw` falls back.
            _ => false,
        };
        if !needed {
            return Ok(());
        }
        let old = g.renderer.canvas_size();
        let mut size = canvas_for(app.get_stage_h(), scene.scale, scene.radius, shapes);
        size = (size.0.max(old.0), size.1.max(old.1));
        let limit = g.device.limits().max_texture_dimension_2d;
        if size.0 > limit || size.1 > limit {
            return Err(format!("the glass canvas would be {}x{}, over this device's {limit}", size.0, size.1));
        }
        let t0 = detail_wanted().then(Instant::now);
        g.renderer.resize_canvas(size.0, size.1).map_err(|e| format!("{e:#}"))?;
        g.renderer.prepare(&params_for(&self.values, scene.scale, scene.tint));
        let image = slint::Image::try_from(g.renderer.canvas_texture().clone())
            .map_err(|e| format!("Slint refused the glass canvas: {e}"))?;
        app.set_glass_canvas(image);
        if let Some(t0) = t0 {
            log_event(&format!(
                "new glass: canvas grown to {}x{} in {:.1} ms (no pipeline rebuilt)",
                size.0, size.1, t0.elapsed().as_secs_f64() * 1e3
            ));
        }
        self.last = None;
        Ok(())
    }

    /// Stage 5a: the real backdrop's part of the frame, before Slint renders: this frame's surfaces laid
    /// out on its canvas and handed to the hook. A surface that failed earlier this session, a frame that
    /// cannot be read, or a state the canvas cannot hold falls back to the legacy blur (its slot off).
    fn frame_backdrop(
        &mut self,
        app: &ui::MainWindow,
        scene: &Scene<PhotoId>,
        surfaces: Vec<DSurface>,
        row: Option<glass_backdrop::ShapeRow>,
        under: Option<&crate::soft_edge_wire::UnderKey>,
        measured: bool,
    ) {
        let row_state = app.global::<ui::GlassRow>();
        let row_revision = row_state.get_revision();
        if self.startup_tracing() { self.startup_surfaces.extend(surfaces.iter().map(|s| s.surf)); }
        let Some(g) = self.gpu.as_mut() else { return };
        let Some(b) = g.backdrop.as_mut() else {
            self.legacy_d = d_legacy_frost(&surfaces, &[]);
            set_d_slots(app, &[], &surfaces);
            return;
        };
        let now = Instant::now();
        for line in b.rearm(now) {
            log_event(&line);
        }
        let live: Vec<DSurface> = surfaces.iter().copied().filter(|s| !b.blocked(s.surf, now)).collect();
        // LGLASS2: with the menus' glass Settings, DEVELOPER, "Menus' glass" chooses this frame.
        let m = materials_for(&self.values, scene.scale, scene.tint).with_menus(glass_backdrop::MenuGlass::of(app));
        let mut tiles = Vec::new();
        if !live.is_empty() {
            if !slint_backdrop::frame_readable() {
                self.window.d_fallback_frames += 1;
                for s in &live {
                    if b.say_once(s.surf, "frame-unreadable") {
                        log_event(&format!("new glass: {} shows {}: this window's frame cannot be read (no COPY_SRC)", s.surf.name(), s.surf.fallback_name()));
                    }
                }
            } else {
                // REVIEW-G4 finding 1: the surfaces go into the places the canvas keeps for the usual worst
                // state at this window size first, so opening any of them never grows the canvas.
                let win = app.window().size().to_logical(scene.scale);
                let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
                let reserve = glass_backdrop::reserve((win.width, win.height), scene.scale, rows);
                let mut planned = glass_backdrop::plan_in(&live, scene.scale, &m, b.canvas_size(), &reserve);
                if let Err(glass_backdrop::PlanError::Grow(needed)) = planned {
                    let (dc, da) = glass_backdrop::sizes_for((win.width, win.height), scene.scale, rows);
                    let want = glass_backdrop::grown_canvas(needed, dc);
                    let t0 = detail_wanted().then(Instant::now);
                    match b.grow(want, da, &m) {
                        Ok(image) => {
                            glass_registry::set_canvas(app, image);
                            if let Some(t0) = t0 {
                                log_event(&format!(
                                    "new glass: backdrop canvas grown to {}x{} in {:.1} ms (no pipeline rebuilt)",
                                    want.0, want.1, t0.elapsed().as_secs_f64() * 1e3
                                ));
                            }
                            planned = glass_backdrop::plan_in(&live, scene.scale, &m, b.canvas_size(), &reserve);
                        }
                        Err(e) => log_event(&format!("new glass: the backdrop canvas could not grow ({e})")),
                    }
                }
                match planned {
                    Ok(mut t) => {
                        if let Some(row) = &row {
                            if let Some(tile) = t.iter_mut().find(|t| t.surf == Surface::ShapeRow) {
                                row.apply_title_bar(tile, scene.scale, &m);
                            }
                        }
                        tiles = t;
                    }
                    Err(e) => {
                        self.window.d_fallback_frames += 1;
                        log_event(&format!("new glass: the real backdrop falls back for a frame: {e:?}"));
                    }
                }
            }
        }
        // Time a soft-edge reading when its background changes, a tone is easing, an earlier
        // reading is owed, or a band has reappeared. EdgeGpu::wants_read also covers GPU photos.
        let edge_reads = under.is_some_and(|u| b.edge_wants_read(u));
        // The glass log's detail (only with the timestamp ring, i.e. while logging is on): with the backdrop's marks,
        // the parts' set; `measured` opens the frame here for every frame the scene model keeps or draws.
        let (stamp, parts) = match g.stamps.as_mut() {
            Some(st) if !tiles.is_empty() || edge_reads || measured => match st.open_frame(&g.device, &g.queue) {
                Some(i) => (
                    Some((st.slots[i].d.clone(), 0, MAX_D_QUERIES)),
                    Some((st.slots[i].parts.clone(), glass_backdrop::FIRST_PART, MAX_PART_QUERIES)),
                ),
                None => (None, None),
            },
            _ => (None, None),
        };
        self.legacy_d = d_legacy_frost(&surfaces, &tiles);
        set_d_slots(app, &tiles, &surfaces);
        if let Some(row) = &row {
            if let Some(tile) = tiles.iter().find(|t| t.surf == Surface::ShapeRow) {
                let mut slot = d_slot_for(row.surface().rect, tile, scene.scale);
                slot.gen = row_revision;
                row_state.set_slot(slot);
            }
        }
        // A7 (P2 C): each big panel's list fade, for a panel whose glass is planned this frame (its rectangle, window
        // logical px, pushed by the fade's image); the texture is published the first time one is asked for.
        let fades: Vec<(Surface, [f32; 4])> = [
            (Surface::Settings, app.get_settings_open(), app.get_glass_geo_setfade()),
            (Surface::Review, app.get_sel_open(), app.get_glass_geo_selfade()),
            (Surface::Events, app.get_notif_open(), app.get_glass_geo_evfade()),
            (Surface::FoldersPanel, app.get_folders_panel_mounted(), app.get_glass_geo_fpfade()),
        ]
        .into_iter()
        .filter(|(s, open, g)| *open && g.w > 0.0 && g.h > 0.0 && tiles.iter().any(|t| t.surf == *s))
        .map(|(s, _, g)| (s, [g.x, g.y, g.w, g.h]))
        .collect();
        if let Some(image) = b.set_fades(&fades, scene.scale) {
            app.set_glass_canvas_fade(image);
        }
        // B4 (19 November 2026; the owner: "use a soft falloff for the top too"): each such list's TOP edge while it shows
        // (its image pushes an empty rectangle otherwise), written in the same pass as the panel's bottom edge.
        let tops: Vec<(Surface, [f32; 4])> = [
            (Surface::Settings, app.get_settings_open(), app.get_glass_geo_settopfade()),
            (Surface::Review, app.get_sel_open(), app.get_glass_geo_seltopfade()),
            (Surface::Events, app.get_notif_open(), app.get_glass_geo_evtopfade()),
            (Surface::FoldersPanel, app.get_folders_panel_mounted(), app.get_glass_geo_fptopfade()),
        ]
        .into_iter()
        .filter(|(s, open, g)| *open && g.w > 0.0 && g.h > 0.0 && tiles.iter().any(|t| t.surf == *s))
        .map(|(s, _, g)| (s, [g.x, g.y, g.w, g.h]))
        .collect();
        b.set_top_fades(&tops, scene.scale);
        // A7 batch 2 (K2b): each big panel's blocks this frame.
        b.set_blocks(&big_blocks(app, &tiles), scene.scale);
        // IDLEDRAW: a paint nobody asked for (Windows delivers one after a present) is no change under the eased surfaces
        // (`glass_backdrop::ease`, "which reads ask").
        if !i_slint_backend_winit::falcon_draw_requested() {
            b.ease_no_change();
        }
        b.begin_frame(tiles, stamp, parts);
    }

    /// A3c: THE SOFT EDGE'S CONDITION, `stage-under-on` (one derived condition, never a setting; PLAN-A3 3.5 and
    /// section 8, ruling 1): the Look setting is on the new glass (the trial on and not stopped), the real backdrop is working
    /// (made, the edge not fallen back, the window's frame readable), the window's bars are on screen (not fullscreen,
    /// or still fading out of it or in again: `chrome-shown`, A3e row 1), and it is not hosted under the Mac's separate
    /// title bar. The same on Windows and on a Mac whose title bar is inside the window. Everything else that reads it
    /// reads the window's `stage-under`, which is this and the same two window states again.
    pub(crate) fn edge_condition(&self, app: &ui::MainWindow, now: Instant) -> bool {
        edge_condition_of(EdgeTerms {
            glass: self.values.on,
            stopped: self.stopped.is_some(),
            backdrop: self.gpu.as_ref().and_then(|g| g.backdrop.as_ref()).is_some_and(|b| !b.blocked(Surface::Edge, now)),
            readable: slint_backdrop::frame_readable(),
            chrome_shown: app.get_chrome_shown(),
            mac_host: app.get_mac_experiment_host(),
        })
    }

    /// LGLASS (25 November 2026): THE SOFT EDGE'S SWITCH, decided first in the frame's work (`window_render::
    /// before_drawing`), before the Library's roll reads the reach it is drawn for (`under-top`, which `stage-under-on`
    /// gives): the same condition `frame_edge` applies after it (which then finds it set). Before the glass has its
    /// device (the first frame after it turns on) or once it stopped, it is left to `before_render`.
    pub(crate) fn edge_switch(&self, app: &ui::MainWindow) {
        if self.stopped.is_some() || self.gpu.is_none() {
            return;
        }
        let on = self.edge_condition(app, Instant::now());
        if app.get_stage_under_on() != on {
            app.set_stage_under_on(on);
        }
    }

    /// A3c: the soft edge's part of the frame, before Slint renders: `stage-under-on`, the bands' layout and
    /// slots, their canvases, and the side band drawn from the photo's own texture. A failure here turns the
    /// edge off from the next frame (the bars solid again), never the glass.
    fn frame_edge(
        &mut self, app: &ui::MainWindow, on: bool, under: Option<crate::soft_edge_wire::UnderKey>,
    ) {
        if app.get_stage_under_on() != on {
            app.set_stage_under_on(on);
        }
        let Some(g) = self.gpu.as_mut() else { return };
        let Some(b) = g.backdrop.as_mut() else {
            crate::soft_edge_wire::publish(app, None);
            return;
        };
        let now = Instant::now();
        let layout = on.then(|| crate::soft_edge_wire::layout_of(app));
        let tone = layout.as_ref().and_then(|l| crate::soft_edge_wire::tone_scene(app, l));
        let mut why: Option<String> = None;
        // The glass log's detail: while it is on, the side band's redraws say why.
        b.set_explain(detail_wanted() && g.stamps.is_some());
        let work = edge_work(self.values.step);
        match b.edge_begin(&g.device, &g.queue, layout, under, tone, work, now) {
            Ok((canvas, side, show, c2)) => {
                if let Some(i) = canvas {
                    app.set_edge_canvas(i);
                }
                if let Some(i) = side {
                    app.set_edge_side_canvas(i);
                }
                if let Some(i) = show {
                    app.set_edge_show_canvas(i);
                }
                if let Some(i) = c2 {
                    app.set_edge_c2_canvas(i);
                }
            }
            Err(e) => why = Some(e),
        }
        if let (None, Some(l)) = (&why, layout.filter(|l| l.rect(crate::soft_edge_wire::Band::Side).is_some())) {
            let scene = crate::soft_edge_wire::side_scene(app, &l);
            let scope = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.edge_draw_side(&scene)));
            let err = poll_ready(scope.pop()).flatten();
            match (r, err) {
                (Ok(Ok(drawn)), None) => {
                    if drawn {
                        self.window.e_side_draws += 1;
                        if let Some(f) = b.edge_frame() {
                            self.window.e_side_cpu_us.push(f64::from(f.side_us));
                            // The glass log's detail: why it was drawn again (said only with the detail).
                            for m in f.side_miss {
                                *self.window.e_side_miss.entry(m).or_default() += 1;
                            }
                        }
                    }
                }
                (Ok(Err(e)), _) => why = Some(e),
                (_, Some(e)) => why = Some(format!("a GPU error drawing the side band: {e}")),
                (Err(_), _) => why = Some("a panic drawing the side band".into()),
            }
        }
        // Fix 1 of the new look's review: the bottom show edge, drawn like the side band (after it: its picture holds the
        // side band's image where the two meet).
        if let (None, Some(l)) = (&why, layout.filter(|l| l.is_show(crate::soft_edge_wire::Band::Bottom))) {
            let side = l.rect(crate::soft_edge_wire::Band::Side).is_some();
            let scene = crate::soft_edge_wire::show_scene(app, side, &l);
            let scope = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.edge_draw_show(&scene)));
            let err = poll_ready(scope.pop()).flatten();
            match (r, err) {
                (Ok(Ok(drawn)), None) => {
                    if drawn {
                        self.window.e_show_draws += 1;
                        if let Some(f) = b.edge_frame().filter(|f| f.show_redrawn) {
                            self.window.e_show_cpu_us.push(f64::from(f.show_us));
                        }
                    }
                }
                (Ok(Err(e)), _) => why = Some(e),
                (_, Some(e)) => why = Some(format!("a GPU error drawing the show handle's edge: {e}")),
                (Err(_), _) => why = Some("a panic drawing the show handle's edge".into()),
            }
        }
        if let Some(why) = why {
            let line = format!("new glass: {}", b.fail(Surface::Edge, &why, false, now));
            log_event(&line);
            self.window.e_fallback_frames += 1;
            app.set_stage_under_on(false);
            crate::soft_edge_wire::publish(app, None);
            return;
        }
        crate::soft_edge_wire::publish(app, layout.as_ref());
    }

    /// Draws the panels' glass. `Ok(Err(why))`: a state the canvas cannot hold, today's look for this
    /// frame; `Err`: a GPU error, which stops the glass for the session.
    fn draw(
        &mut self,
        scene: &Scene<PhotoId>,
        key: &Key<PhotoId>,
        shapes: &[GlassShape],
        params: &GlassParams,
    ) -> Result<Result<Vec<GlassTile>, &'static str>, String> {
        let g = self.gpu.as_mut().expect("warm ran");
        // Every GPU call of the update runs inside these two scopes (they are this thread's own), so an
        // error comes back here and stops the trial instead of reaching the app's handler.
        let scope_oom = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let scope_val = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
        // One view per texture, kept while the texture stays (the renderer's bind groups key on it).
        if let PhotoId::Gpu(t) = &key.photo {
            if g.photo.as_ref().is_none_or(|(pt, _)| pt != t) {
                g.photo = Some((t.clone(), t.create_view(&Default::default())));
            }
        }
        match &key.region {
            Some((PhotoId::Gpu(t), _)) => {
                if g.region.as_ref().is_none_or(|(rt, _)| rt != t) {
                    g.region = Some((t.clone(), t.create_view(&Default::default())));
                }
            }
            // The zoom tile is only ever a GPU texture (`plan` falls back otherwise).
            _ => g.region = None,
        }
        let photo_view = match &key.photo {
            PhotoId::Gpu(_) => &g.photo.as_ref().expect("set above").1,
            PhotoId::Cpu(_) => &g.cpu.as_ref().expect("ensure_cpu_photo ran").view,
        };
        let region = match (&key.region, &g.region) {
            (Some((_, rect)), Some((_, v))) => Some(RegionTile { view: v, rect: *rect }),
            _ => None,
        };
        let src = GlassSource { photo: photo_view, photo_rect: key.photo_rect, region, outside: scene.outside, scrim: key.scrim };
        let mut enc = falcon_gpu::submits::encoder(&g.device, &wgpu::CommandEncoderDescriptor { label: Some("glass-trial") });
        let mut slot = None;
        if let Some(st) = g.stamps.as_mut() {
            if let Some(i) = st.open_frame(&g.device, &g.queue) {
                st.slots[i].glass_n = 2 * params.passes() * params.repeat;
                slot = Some(i);
            }
        }
        let ts = match (slot, g.stamps.as_ref()) {
            (Some(i), Some(st)) => Some(&st.slots[i].glass),
            _ => None,
        };
        let tiles = g.renderer.encode(&g.queue, &mut enc, &src, shapes, params, ts);
        falcon_gpu::submits::note();
        g.queue.submit([enc.finish()]);
        let e_val = poll_ready(scope_val.pop()).flatten();
        let e_oom = poll_ready(scope_oom.pop()).flatten();
        if let Some(e) = e_val.or(e_oom) {
            return Err(format!("drawing the glass: {e}"));
        }
        match tiles {
            Ok(t) => Ok(Ok(t)),
            Err(e) => match e.downcast_ref::<glass::LayoutError>() {
                Some(glass::LayoutError::TooManyShapes(_)) => Ok(Err("more glass surfaces than one draw holds")),
                Some(glass::LayoutError::FrostTooWide(_)) => Ok(Err("a frost wider than the renderer takes")),
                Some(glass::LayoutError::CanvasTooSmall { .. }) => Ok(Err("the canvas could not hold the surfaces")),
                None => Err(format!("drawing the glass: {e:#}")),
            },
        }
    }
}

/// A step as its cell shows it. The Frost curve row's four two-word steps ("Band, smooth" is 80 px in
/// Inter 12 semibold) cannot fit four cells of the 296 px Settings card (70 px each), and `Seg` neither
/// elides nor wraps, so those steps break after their comma onto two lines; every word stays. The file
/// and the log keep the one-line step. A translation supplies its own line breaks where needed.
pub(crate) fn display_step(row: usize, step: &'static str) -> String {
    let translated = i18n::tr(step);
    if translated != step {
        return translated.to_string();
    }
    if row == FROST_CURVE {
        step.replace(", ", ",\n")
    } else if row == TINT {
        // Step 3: the Tint row has four cells now, so its two long steps break onto two lines too
        // ("Follows brightness" after its first word, "Dim first, thin tint" after its comma).
        step.replace(", ", ",\n").replace("Follows brightness", "Follows\nbrightness")
    } else if row == PILL_GLASS {
        // Brief 4, T4: "As the panels" is too wide for one of four cells; it breaks before its last word.
        step.replace("As the panels", "As the\npanels")
    } else {
        step.to_string()
    }
}

fn row_of(row: usize, r: &RowSpec, sel: usize) -> ui::GlassTrialRow {
    let opts: Vec<slint::SharedString> = r.steps.iter().map(|s| display_step(row, s).into()).collect();
    ui::GlassTrialRow {
        label: i18n::tr(r.label).into(),
        opts: Rc::new(slint::VecModel::from(opts)).into(),
        sel: sel as i32,
    }
}

fn set_slot(app: &ui::MainWindow, p: Panel, s: ui::GlassSlot) {
    match p {
        Panel::Info => app.set_glass_info(s),
        Panel::Raw => app.set_glass_raw(s),
        Panel::Mag => app.set_glass_mag(s),
        Panel::InfoStub => app.set_glass_istub(s),
        Panel::Cull => app.set_glass_cull(s),
        Panel::LeftPill => app.set_glass_lpill(s),
        Panel::RightPill => app.set_glass_rpill(s),
    }
}

/// Step 3: the window's copy of the Panels row (Pills or today's), the Under the pointer row's step and
/// the pin. The window applies them only while the switch is on (`glass-on` gates every use).
fn publish_layout(app: &ui::MainWindow, v: &TrialValues) {
    app.set_glass_pills(v.pills());
    app.set_glass_big(v.big_panels()); // lane G, G4
    app.set_glass_under(v.sel[UNDER] as i32);
    app.set_glass_pin(v.pin);
    let (grow, half_h, rad, _) = v.glow_size();
    app.set_glass_glow_grow(grow);
    app.set_glass_glow_half(half_h);
    app.set_glass_glow_rad(rad);
    let (grow, rise, soft) = v.row_glow_size();
    app.set_glass_rowglow_grow(grow);
    app.set_glass_rowglow_rise(rise);
    app.set_glass_rowglow_soft(soft); // A9: the real backdrop draws the armed row's light too (the full view)
    let (vals, name, marks) = v.pill_gaps();
    app.set_glass_gap_vals(vals);
    app.set_glass_gap_name(name);
    app.set_glass_gap_marks(marks);
    // Brief 6: the fullscreen line's pin and linger.
    app.set_glass_line_pin(v.line_pin);
    app.set_glass_line_linger(v.line_linger());
}

/// The selection glow's light for the renderer: the patch (window device px, as the key holds it) with
/// the row's corner radius and edge sigma at this scale, at the owner's strength (82 %).
pub(crate) fn light_for(rect: [f32; 4], size: (f32, f32, f32, f32), scale: f32) -> glass::GlassLight {
    glass::GlassLight {
        x: rect[0],
        y: rect[1],
        w: rect[2],
        h: rect[3],
        radius: size.2 * scale,
        sigma: size.3 * scale,
        strength: glass::LIGHT_STRENGTH,
    }
}

/// The right pill's photo count while a selection is armed. `n` matches the count on the
/// armed action labels (`count-selected`).
pub(crate) fn count_label(n: usize) -> String {
    tr_plural!(n, "1 photo", "{n} photos")
}

/// Step 3, the i key while the Pills layout shows (`operation_notices::apply_info_key`): it toggles between the pill
/// and the opened panel, and from the pill it always opens the panel. In this layout the pill stands for
/// "minimised" and for the Simple view, the panel for Standard and Full (nothing new is saved). Returns
/// the new (`info-min`, `info-view`).
pub(crate) fn pills_info_key(min: bool, view: i32) -> (bool, i32) {
    if !min && view >= 1 {
        (true, view) // the panel -> the pill (minimised, as today's "-")
    } else {
        (false, view.max(1)) // the pill -> the panel (Standard when the view was Simple)
    }
}

/// Stage 5b: the window's rounded corners. With the new glass `winroot` drops its rounded clip (which drew the
/// whole window into a Slint layer, where no real-backdrop surface can read what lies beneath it) and the
/// renderer erases the same corners at the end of the frame instead. Called from `BeforeRendering`
/// every frame, whatever the trial's state, so the erase is on exactly while the clip is off.
pub(crate) fn window_corners(app: &ui::MainWindow) {
    let corners = app.get_win_corner_erase().then(|| {
        let theme = app.global::<ui::Theme>();
        // `winroot`'s own rounded background, which lies under its content at the edge.
        let b = theme.get_base();
        (theme.get_radius_window() * app.window().scale_factor(), [b.red(), b.green(), b.blue(), b.alpha()])
    });
    slint_backdrop::set_window_corner_erase(corners);
}

/// Each of [`PANELS`]' row in the glass registry's reports (the clean-up's step 1.3, job C): the three it shares with the
/// real backdrop (the opened info panel, its "i" stub, the right pill) report once, in their table row, for both engines;
/// the other four are the photo-fed engine's own hosts.
pub(crate) const PANEL_REPORTS: [usize; PANELS.len()] = [
    GlassId::Info.index(),
    SceneHost::Raw.index(),
    SceneHost::MagStub.index(),
    GlassId::InfoStub.index(),
    SceneHost::Cull.index(),
    SceneHost::LeftPill.index(),
    GlassId::RightPill.index(),
];

/// The scene model's mounted panels this frame, from their hosts' reports (window logical px, the reports list read
/// once): each one's rectangle in the stage (stage logical px, `origin` the stage's place in the window: the plan's
/// space), its hover amount as pushed, and the rectangle it reported (what its slot says it is drawn for).
pub(crate) type ScenePanels = (Vec<(Panel, Rect)>, Vec<(Panel, f32)>, Vec<(Panel, Rect)>);
pub(crate) fn scene_panels(app: &ui::MainWindow, origin: [f32; 2]) -> ScenePanels {
    let mounted = scene_panels_mounted(app);
    let reports = glass_registry::reports(app, PANEL_REPORTS);
    let (mut panels, mut hover, mut reported) = (Vec::new(), Vec::new(), Vec::new());
    for ((p, m), r) in PANELS.iter().zip(mounted).zip(reports.iter()) {
        if m {
            let g = &r.rect;
            panels.push((*p, Rect { x: g.x - origin[0], y: g.y - origin[1], w: g.w, h: g.h }));
            hover.push((*p, r.hover));
            reported.push((*p, Rect { x: g.x, y: g.y, w: g.w, h: g.h }));
        }
    }
    (panels, hover, reported)
}

/// The scene model's panels mounted this frame, in [`PANELS`]' order. Lane G: a panel the real backdrop
/// has this frame is not the scene model's (no double glass, no double shadow): the opened panel's Full
/// view (`info-d`), and in A/B Compare (`scene-d`) the opened panel, the "i" stub and the right pill. (The
/// other four never mount in A/B Compare: the develop panel and its stub, the fullscreen card and the left
/// pill all carry `!compare`; the rig pins it.) So in A/B Compare with the new glass the scene model is idle and
/// never falls back to the old blur.
pub(crate) fn scene_panels_mounted(app: &ui::MainWindow) -> [bool; PANELS.len()] {
    let scene_d = app.get_scene_d();
    [
        app.get_info_panel_mounted() && !app.get_info_d(),
        app.get_raw_panel_mounted(),
        app.get_raw_stub_mounted(),
        app.get_info_stub_mounted() && !scene_d,
        app.get_cull_card_mounted(),
        app.get_lpill_mounted(),
        app.get_rpill_mounted() && !scene_d,
    ]
}

/// Stage 5b: the glass registry has a host id for each floating EXIF panel that can be open at once
/// (`GlassId::FloatExif0` to `FloatExif3`).
const _: () = assert!(crate::support::FLOAT_EXIF_MAX == 4);

/// The real backdrop's surfaces this frame ([`d_scene`]), with the title bar's row of pills among them while there is room
/// for it beside the others (`glass_backdrop::ShapeRow::fits_beside`), and the row.
pub(crate) fn d_surfaces(app: &ui::MainWindow) -> (Vec<DSurface>, Option<glass_backdrop::ShapeRow>) {
    let mut surfaces = d_scene(app);
    let row = if app.get_glass_on() && glass_backdrop::ShapeRow::fits_beside(surfaces.len()) {
        glass_backdrop::ShapeRow::from_pieces(app.global::<ui::GlassRow>().get_pieces().iter())
    } else {
        None
    };
    if let Some(row) = &row {
        surfaces.push(row.surface());
    }
    (surfaces, row)
}

/// Stage 5a: the surfaces that take the real backdrop this frame, as their hosts report them (window logical px), in
/// paint order. Nothing with legacy blur chosen. The clean-up's steps 1.2 and 1.3: every host of the real backdrop's
/// glass is a row of the glass registry's table (`glass_registry::TABLE`, in the window's paint order), so the scene is
/// the table's walk: each row whose host is there this frame (its look gate, its mount, a reported rectangle). (The
/// title bar's grouped glass, `ShapeRow`, is added after it: [`d_surfaces`].)
pub(crate) fn d_scene(app: &ui::MainWindow) -> Vec<DSurface> {
    let mut v = Vec::new();
    if !app.get_glass_on() {
        return v;
    }
    glass_registry::spots(&glass_registry::Frame::new(app), |s| v.push(d_surface(app, s)));
    v
}

/// A registry host's surface as the planner takes it: the corner and level of its patches and the corner and strength of
/// its row's light, as the photo-fed engine draws them.
fn d_surface(app: &ui::MainWindow, s: glass_registry::Spot) -> DSurface {
    let backing = s.backing.map(|p| match p {
        // Stage 5d: A/B Compare's Fit and Center, at the controls' corner and the zoom button's level.
        Patches::Bar(rects) => glass_backdrop::Backing {
            rects,
            radius: app.global::<ui::Theme>().get_radius_ctrl(),
            level: [glass_backdrop::BACKING_LEVEL; 2],
        },
        // Lane G: the info panel's Flag and Reject, as the scene model draws them (idle).
        Patches::Buttons(rects) => glass_backdrop::Backing { rects, radius: BUTTON_RADIUS, level: glass::BACKING_V },
    });
    let light = s.light.map(|l| glass::GlassLight {
        x: l.rect[0],
        y: l.rect[1],
        w: l.rect[2],
        h: l.rect[3],
        radius: ROW_LIGHT_RADIUS,
        sigma: l.soft,
        strength: glass::LIGHT_STRENGTH,
    });
    DSurface { surf: s.surface, rect: s.rect, radius: s.radius, hover: s.hover, backing, hole: s.hole, light }
}

/// The title bar's pieces at the window's level (structs.slint, `TbGlass`): one piece per slot, 0 to 6 the view buttons,
/// "where am I" and the numbers, 7 the Photo | Library switch's track, 8 the front page's Back button.
pub(crate) const TB_SLOTS: usize = 9;

/// The title bar's pieces (`TbGlass.pieces`), made once with the window, before any piece can push; the window turns them
/// into the shapes of its one grouped glass surface (main_window.slint, `tbrow`; planned as `Surface::ShapeRow`).
pub(crate) fn init_tb_glass(app: &ui::MainWindow) {
    let tb = app.global::<ui::TbGlass>();
    if tb.get_pieces().row_count() < TB_SLOTS {
        tb.set_pieces(slint::ModelRc::new(slint::VecModel::from(vec![ui::TbPiece::default(); TB_SLOTS])));
    }
}

/// A surface's slot for its planned tile: drawn for `rect` (window logical px, as pushed); the tile's part
/// of the canvas, and where the `Image` goes (window logical px: the tile's top-left lies on a whole device
/// pixel, so the image lands 1:1). `gen` stays 0: a slot that did not change must not mark the window dirty
/// (a new value each frame would ask for frames for ever).
pub(crate) fn d_slot_for(rect: [f32; 4], t: &glass_backdrop::Tile, scale: f32) -> ui::GlassSlot {
    ui::GlassSlot {
        on: true,
        fx: rect[0],
        fy: rect[1],
        fw: rect[2],
        fh: rect[3],
        clip_x: t.canvas[0] as i32,
        clip_y: t.canvas[1] as i32,
        clip_w: t.canvas[2] as i32,
        clip_h: t.canvas[3] as i32,
        x: t.org[0] as f32 / scale,
        y: t.org[1] as f32 / scale,
        w: t.canvas[2] as f32 / scale,
        h: t.canvas[3] as f32 / scale,
        gen: 0,
    }
}

/// Closing step: does a real-backdrop surface shown this frame show the legacy frost? Every surface `d_scene`
/// lists that `set_d_slots` will give no slot (no tile planned: blocked, an unreadable frame, a plan that
/// failed, no backdrop), except the notification toast: without its glass it is today's solid card, which
/// reads no frost. (A surface whose hook fails inside the render has its slot this frame and is blocked from
/// the next, which this then counts.)
pub(crate) fn d_legacy_frost(surfaces: &[DSurface], tiles: &[glass_backdrop::Tile]) -> bool {
    // The clean-up's steps 1.2 and 1.3: a host on the glass registry says it in its row (`Fallback`, and the sheet of a
    // view-picked row). The one surface of the frame not on the registry is the title bar's grouped glass (`ShapeRow`,
    // which `Glass::frame_backdrop` adds after `d_scene`): its pieces keep their own look without it, no frost.
    surfaces.iter().any(|s| {
        glass_registry::row_for(s.surf).map_or(s.surf != Surface::ShapeRow, |row| !row.solid_without_glass(s.surf))
            && !tiles.iter().any(|t| t.surf == s.surf)
    })
}

/// A7 batch 2 (K2b): the big panels' block slots (`BigGlass.blocks` in structs.slint: Settings 0 to 63, the Review
/// panel 64 to 71, the notifications' rows 72 to 199), made once with the window, before any panel can push into them.
/// A8: the export sheet 216 to 279, the welcome panel 280 to 287, the confirmation 288 to 291; stage 6: the Folders
/// panel's tree 292; the browse-speed panel's Ultrafast switch row 293 (7 December 2026).
pub(crate) const BLOCK_SLOTS: usize = 294;
pub(crate) fn init_big_glass(app: &ui::MainWindow) {
    let bg = app.global::<ui::BigGlass>();
    if bg.get_blocks().row_count() < BLOCK_SLOTS {
        bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![ui::GlassRect::default(); BLOCK_SLOTS])));
    }
}

/// A7 batch 2 (K2b): this frame's blocks of each big panel whose glass is planned, (surface, rectangles, the list's
/// view), window logical px: the slots its blocks pushed (the notifications' rows only up to the list's length, the
/// copy list's rows up to its own).
pub(crate) fn big_blocks(app: &ui::MainWindow, tiles: &[glass_backdrop::Tile]) -> Vec<glass_backdrop::BigBlocks> {
    let bg = app.global::<ui::BigGlass>();
    let m = bg.get_blocks();
    let get = |i: usize| m.row_data(i).filter(|g| g.w > 0.0 && g.h > 0.0).map(|g| [g.x, g.y, g.w, g.h]);
    let copy_rows = app.get_copy_pref_model().row_count();
    let notif_rows = app.get_notif_model().row_count();
    // A8 (S1): the export sheet's blocks that are mounted in its mode (a slot keeps the rectangle its block last pushed
    // after the block goes: the list's runs card 216 and preset cards 220 on, or the editor's three groups 217 to 219,
    // its placement group only with a watermark).
    let (editor, wm_type, presets) = (app.get_export_mode() == 1, app.get_wm_type(), app.get_wm_preset_names().row_count().min(60));
    let export_keeps = |i: usize| if editor { i == 217 || i == 219 || (i == 218 && wm_type != 0) } else { i == 216 || (220..220 + presets).contains(&i) };
    // The confirmation's switch card is mounted for the copy sheet with rejects only (the Library's copy: its own count
    // of rejects, as the markup reads it).
    let rejects = if app.get_confirm_words().library { app.get_lib_out_reject_count() } else { app.get_out_reject_count() };
    let confirm_card = app.get_confirm_kind() == 1 && rejects > 0;
    let r = |g: ui::GlassRect| [g.x, g.y, g.w, g.h];
    let theme = app.global::<ui::Theme>();
    let (ctrl, sm) = (theme.get_radius_ctrl(), theme.get_radius_sm());
    let mut out = Vec::new();
    for (surf, slots, view, radius) in [
        (Surface::Settings, 0..64usize, r(bg.get_set_view()), ctrl),
        (Surface::Review, 64..72, r(bg.get_sel_view()), ctrl),
        (Surface::Events, 72..(72 + notif_rows.min(128)), r(bg.get_ev_view()), sm),
        // A8 (S1): the dialogs with blocks.
        (Surface::Export, 216..280, r(bg.get_exp_view()), ctrl),
        (Surface::Welcome, 280..288, r(bg.get_wel_view()), ctrl),
        // The confirm dialog's card scrolls nothing: its view is its card, as its host reports it.
        (Surface::Confirm, 288..292, r(glass_registry::report(app, GlassId::Confirm).rect), ctrl),
        // Stage 6: the Folders panel's one block, its tree's (the list scrolls inside the block, which stays).
        (Surface::FoldersPanel, 292..293, r(bg.get_fp_view()), ctrl),
        // The browse-speed panel's one block, the Ultrafast switch row's (7 December 2026, a lone switch row in its block
        // as in Settings): the panel scrolls nothing, so its view is the panel, as its host reports it.
        (Surface::Speed, 293..294, r(glass_registry::report(app, GlassId::Speed).rect), ctrl),
    ] {
        if surf.material() != glass_backdrop::Material::BigPanel || !tiles.iter().any(|t| t.surf == surf) || view[2] <= 0.0 || view[3] <= 0.0 {
            continue;
        }
        // The copy list's rows: slots 6 to 12 by row, 13 the dragged row (`b2_slint.py`'s `blk-base: 6`).
        let rects: Vec<[f32; 4]> = slots
            .filter(|&i| !(surf == Surface::Settings && (6..13).contains(&i) && i - 6 >= copy_rows))
            .filter(|&i| surf != Surface::Export || export_keeps(i))
            .filter(|_| surf != Surface::Confirm || confirm_card)
            .filter_map(get)
            .collect();
        out.push(glass_backdrop::BigBlocks { surf, rects, view, radius });
    }
    out
}

/// Stage 5a: each surface's slot for this frame: its tile where planned, off (the legacy blur) for every other surface,
/// shown or not: the title bar's row's own slot, each glass registry row's, and each row's `BigGlass` flag.
pub(crate) fn set_d_slots(app: &ui::MainWindow, tiles: &[glass_backdrop::Tile], surfaces: &[DSurface]) {
    // This also runs when the backdrop turns off, cannot read the frame or fails to plan.
    if !tiles.iter().any(|t| t.surf == Surface::ShapeRow) {
        let row = app.global::<ui::GlassRow>();
        if row.get_slot().on {
            row.set_slot(ui::GlassSlot::default());
        }
    }
    let scale = app.window().scale_factor();
    let slot = |surf: Surface| {
        let s = surfaces.iter().find(|s| s.surf == surf)?;
        let t = tiles.iter().find(|t| t.surf == surf)?;
        Some(d_slot_for(s.rect, t, scale))
    };
    // The clean-up's steps 1.2 and 1.3: the hosts on the glass registry, each row written only where it changes: the
    // slot of its surface this frame (the info panel's, in either view; the colour space's note's two hosts, which never
    // show together, take the one note's).
    glass_registry::write_slots(app, |row| row.surface.surfaces().find_map(&slot).unwrap_or_default());
    // A7 batch 2: which big panel's glass is drawn this frame (its inks and its blocks follow).
    let bg = app.global::<ui::BigGlass>();
    // (Only for a panel in the big panels' glass, the material of every big panel and dialog, on every platform.)
    let planned = |s: Surface| s.material() == glass_backdrop::Material::BigPanel && tiles.iter().any(|t| t.surf == s);
    // A registry host's own flag, where its row has one (Settings, the Review panel, the notifications panel, the dialogs).
    for (row, (get, set)) in glass_registry::TABLE.iter().filter_map(|r| r.big.map(|f| (r, f))) {
        let want = row.surface.surfaces().any(&planned);
        if want != get(&bg) {
            set(&bg, want);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod quality_tests; // the Glass quality switch (6 December 2026), its default and saved words, and the Efficient look (`glass_step`)

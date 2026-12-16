//! THE GLASS QUALITY. The owner asked for cheaper glass on weak computers (5 December 2026, message 798: "go get an agent
//! to explore cheaper glass or alternative materials on weak machines") and picked the exploration's "Same glass, less
//! work" for Efficient (message 801). After the sheet of Full beside Efficient (6 December 2026, message 867): "the
//! difference is marginal, so efficient becomes the default, and auto and fastest gets dropped and removed, the logic is
//! now a simple switch for full and efficient"; and of the two readings of the default (message 868): "B", Efficient in
//! Balanced and Eco, Full in Turbo and Custom, a level picked by hand staying. The exploration:
//! `agent_scratch/glasslite/REPORT-GLASSLITE.md` and its maths `gl_core.py`.
//!
//! Two values:
//! - [`GlassQuality`], a level of the switch (Settings > Display > Look, "Glass quality": "Full | Efficient"). The trial's
//!   file (`glass-trial.json`, beside the Look's own choice) keeps the level the person picked by hand
//!   (`TrialValues::quality`, `Some` from the first pick on). While nothing is picked the level is the speed mode's
//!   (`glass_trial::level_of_mode`, followed by `glass_trial::Glass::follow_mode`).
//! - [`GlassStep`], the step every glass surface draws, ONE value for the app with ONE setter,
//!   `glass_trial::Glass::set_step`. Every glass surface reads it in every frame, through the one place the glass's
//!   parameters are made from the rows (`glass_trial::params_for`, which both the glass that reads the photo and the glass
//!   that reads the window use, and from which every material is made: `Materials::of`). The level in use sets it
//!   through [`GlassStep::of`].
//!
//! Legacy blur is outside the steps: with Look on Legacy blur no glass is drawn at all, and the switch is hidden.

use falcon_gpu::glass::{GlassParams, Softness};

/// The switch's two cells, in their order (the cell index is the level's place).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassQuality {
    /// "Full": today's glass.
    Full,
    /// "Efficient": the same glass with less work ([`GlassStep::Efficient`]).
    Efficient,
}

impl GlassQuality {
    /// The cells in the switch's order.
    pub(crate) const ALL: [GlassQuality; 2] = [GlassQuality::Full, GlassQuality::Efficient];

    /// The level of switch cell `cell`; None for a cell that does not exist.
    pub(crate) fn of_cell(cell: i32) -> Option<Self> {
        usize::try_from(cell).ok().and_then(|i| Self::ALL.get(i).copied())
    }

    /// Its cell in the switch (the window's `glass-quality`).
    pub(crate) fn cell(self) -> i32 {
        Self::ALL.iter().position(|q| *q == self).unwrap_or(0) as i32
    }

    /// The word the trial's file keeps for a level picked by hand (its `quality` key) and the glass log writes.
    pub(crate) fn word(self) -> &'static str {
        match self {
            GlassQuality::Full => "full",
            GlassQuality::Efficient => "efficient",
        }
    }

    /// The level a saved word names; None for any other word (nothing picked: the level follows the speed mode).
    pub(crate) fn of_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|q| q.word() == word)
    }
}

/// The step every glass surface draws, ordered from highest quality to lowest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum GlassStep {
    /// Today's glass, unchanged.
    #[default]
    Full,
    /// The exploration's "Same glass, less work" (`gl_core.py`'s `frost="half"` and `measure_half=True`): the small
    /// pieces' frost made in one step (the half-size pass, no tent), and every surface's darkness measured on a
    /// half-size picture.
    Efficient,
}

impl GlassStep {
    /// The step a level of the switch draws.
    pub(crate) fn of(quality: GlassQuality) -> Self {
        match quality {
            GlassQuality::Full => GlassStep::Full,
            GlassQuality::Efficient => GlassStep::Efficient,
        }
    }

    /// The word the glass log writes.
    pub(crate) fn word(self) -> &'static str {
        match self {
            GlassStep::Full => "full",
            GlassStep::Efficient => "efficient",
        }
    }

    /// What this step changes in the rows' glass (`glass_trial::params_for`'s result, the base of every material).
    /// - Full: nothing.
    /// - Efficient: the half-size frost is read once, without the 3 x 3 tent (Softness Normal), which reaches the
    ///   materials that frost what they read with that frost: the corner pills' and panels' glass and the tooltips'
    ///   (the title bar's pills, the right pill, the info panel and the other panels that read the photo, the Library's
    ///   bar, label, reading line and note, A/B Compare's bar and labels, the tooltips and the colour-space note). The
    ///   big panels' and the menus' frost is made before the glass, and the menus' darker glass (the floating EXIF
    ///   panels, the toast) has a frost of its own: those stay as they are. And every surface's darkness is measured
    ///   on a half-size picture (`measure_half`).
    pub(crate) fn apply(self, p: &mut GlassParams) {
        match self {
            GlassStep::Full => {}
            GlassStep::Efficient => {
                p.softness = Softness::Normal;
                p.measure_half = true;
            }
        }
    }
}

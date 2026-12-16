//! THE BAND AT A TILE'S EDGE AND ITS GLOW (stage 5, the second job): the roll's tiles draw `GridThumb`'s selection rim
//! (part A) in the roll's own pass, with `GridThumb`'s states and timing:
//!
//! - **The states** ([`look`]): `GridThumb.sel-real` (the photo is chosen, or Shift is held and it is the current
//!   photo: the origin preview) and `sel-ghost` (Ctrl held and the tile hovered). Either: the rim, `Theme.border-select`
//!   at `border-select-w`, glow `Theme.glow-select`; chosen-or-previewed AND hovered: `border-select-hi-w` and
//!   `glow-select-hi`. The rim wins over the current photo's accent line (the line yields while the rim shows).
//! - **The timing** ([`Frames`]): `GridThumb` eases its frame's colour and its shadow with `Theme.anim` (`ease`), at once
//!   while the tile is hovered; the width changes at once. Only tiles in the picture are followed; a tile that comes
//!   into view takes its state at once.
//! - **The rejected frame** (part C): `GridThumb.frame-c`'s third arm, `Theme.danger-soft` at `border-identity-w` on a
//!   rejected tile that is neither shown with the rim nor the current photo (the accent line wins there), laid over the
//!   reference's ground as `GridThumb` shows it: `TileFrame.over(danger-soft, Theme.block)` with legacy blur, over the
//!   slot's `Theme.tile-side` with the new glass. No glow. The hover overlay leaves its white frame off a rejected tile
//!   (`roll.slint`), as `GridThumb` does.
//! - **The blue glow on new photos** ([`with_new`], the clock in `roll_new_glow.rs`): a photo added while Falcon was
//!   away draws the selected tile's rim and glow in `Theme.glow-new`, the glow breathing as both fade away. Laid over
//!   what the states above draw: the selection's white wins; the rejected frame and the current photo's accent line
//!   keep their place and the blue glow shows round them.
//! - **What the pass is handed**: `Instance.band` (the colour laid over the reference's ground, so the pass draws exactly
//!   the band `GridThumb` shows) and `Instance.edge` (width, presence, glow), with `Instance.glows`' bit 0 when the glow
//!   is a new photo's blue. The glow is a HALO instance drawn under every tile (`falcon_gpu::roll::HALO`).
use super::*;

/// What one tile should draw at its edge: the band's colour (straight alpha, display space, over the reference's
/// ground; alpha 0: no band), its width in logical px, and its glow's alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub(crate) band: [f32; 4],
    pub(crate) width: f32,
    pub(crate) glow: f32,
}

/// The values the instance carries, mid-fade or at rest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) band: [f32; 4],
    pub(crate) width: f32,
    pub(crate) presence: f32,
    pub(crate) glow: f32,
    /// The glow is the new photos' blue ([`with_new`]), not white.
    pub(crate) blue: bool,
}

impl Drawn {
    fn of(look: Look) -> Self {
        let on = look.width > 0.0 && look.band[3] > 0.0;
        Self { band: look.band, width: if on { look.width } else { 0.0 }, presence: if on { 1.0 } else { 0.0 }, glow: look.glow, blue: false }
    }
    /// Into an instance: `band`, `edge` (the halo margin is set where halos are made) and the glow's colour (`glows`'
    /// bit 0; the neighbours' bits are `with_glows`').
    pub(crate) fn put(self, i: &mut Instance) {
        i.band = self.band;
        i.edge = [self.width, self.presence, self.glow, 0.0];
        i.glows = (i.glows & !1) | u32::from(self.blue);
    }
}

/// The reference's colours and widths for the band (read from `Theme` once a frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tokens {
    pub(crate) rim: [f32; 4],
    pub(crate) rim_w: f32,
    pub(crate) rim_hi_w: f32,
    pub(crate) glow: f32,
    pub(crate) glow_hi: f32,
    /// Part C: `danger-soft` over the reference's ground, and `border-identity-w`.
    pub(crate) reject: [f32; 4],
    pub(crate) identity_w: f32,
    /// The new photos' rim: `glow-new` at `border-select`'s alpha; and their glow's colour, `glow-new` (its alpha is
    /// the selection's, `glow`).
    pub(crate) new_rim: [f32; 4],
    pub(crate) glow_new: [f32; 4],
}

impl Tokens {
    pub(crate) fn theme(app: &MainWindow) -> Self {
        use slint::ComponentHandle;
        let t = app.global::<crate::ui::Theme>();
        Self {
            rim: rgba(t.get_border_select()),
            rim_w: t.get_border_select_w(),
            rim_hi_w: t.get_border_select_hi_w(),
            glow: f32::from(t.get_glow_select().alpha()) / 255.0,
            glow_hi: f32::from(t.get_glow_select_hi().alpha()) / 255.0,
            reject: over(rgba(t.get_danger_soft()), if app.get_glass_on() { rgba(t.get_tile_side()) } else { rgba(t.get_block()) }),
            identity_w: t.get_border_identity_w(),
            new_rim: { let [r, g, b, _] = rgba(t.get_glow_new()); [r, g, b, rgba(t.get_border_select())[3]] },
            glow_new: rgba(t.get_glow_new()),
        }
    }
}

/// `c` laid over `ground` (straight alpha in and out): `TileFrame.over` when the ground is opaque.
fn over(c: [f32; 4], ground: [f32; 4]) -> [f32; 4] {
    let a = c[3] + ground[3] * (1.0 - c[3]);
    if a <= 0.0 { return [0.0; 4]; }
    let ch = |n: usize| (c[n] * c[3] + ground[n] * ground[3] * (1.0 - c[3])) / a;
    [ch(0), ch(1), ch(2), a]
}

/// A tile's facts, as `GridThumb`'s properties have them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Facts {
    pub(crate) chosen: bool,
    pub(crate) current: bool,
    pub(crate) hot: bool,
    /// The window's `sel-ctrl-preview` (Ctrl held, gestures live).
    pub(crate) ctrl: bool,
    /// The window's `sel-preview` (Shift held, gestures live).
    pub(crate) shift: bool,
    /// The photo is rejected (part C).
    pub(crate) rejected: bool,
}

impl Facts {
    /// `GridThumb.sel-vis`: the rim shows.
    pub(crate) fn sel_vis(self) -> bool {
        self.sel_real() || (self.ctrl && self.hot)
    }
    fn sel_real(self) -> bool {
        self.chosen || (self.shift && self.current)
    }
}

/// `GridThumb.frame-w`, `frame-c` and `shade` for the selection, as one [`Look`].
pub(crate) fn look(f: Facts, t: &Tokens) -> Look {
    if f.sel_vis() {
        let hi = f.sel_real() && f.hot;
        return Look { band: t.rim, width: if hi { t.rim_hi_w } else { t.rim_w }, glow: if hi { t.glow_hi } else { t.glow } };
    }
    if f.rejected && !f.current {
        return Look { band: t.reject, width: t.identity_w, glow: 0.0 };
    }
    Look::default()
}

/// Where a new photo's glow stands (`roll_new_glow.rs`): its rim's presence and its glow's share of the selection's
/// alpha, each 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glow {
    pub(crate) rim: f32,
    pub(crate) glow: f32,
}

/// THE BLUE GLOW ON A NEW PHOTO'S TILE, laid over what the tile's states draw (`base`). The owner, 30 November 2026,
/// asked how a new photo should differ from the current photo's blue outline: "have a blue glow (similar to select,
/// but blue) breath and fade in like 3 seconds". So the selected tile's rim and glow (its rest widths and alphas) in
/// `glow-new`, at `g`'s strengths. On one tile with another frame: the selection's white rim and glow stay, no blue;
/// the rejected frame keeps its band and the blue glow shows round it; on the current photo the accent line is the
/// frame (the pass draws it over the band) and only the blue glow is added round it.
pub(crate) fn with_new(base: Drawn, f: Facts, g: Glow, t: &Tokens) -> Drawn {
    if f.sel_vis() {
        return base;
    }
    let glow = t.glow * g.glow;
    if base.presence > 0.0 {
        return Drawn { glow, blue: true, ..base };
    }
    if f.current {
        return Drawn { glow, blue: true, ..Drawn::default() };
    }
    Drawn { band: t.new_rim, width: t.rim_w, presence: g.rim, glow, blue: true }
}

#[derive(Clone, Copy)]
struct Fade {
    from: Drawn,
    to: Drawn,
    start: u64,
    duration: u64,
}

impl Fade {
    fn value(self, now: u64) -> Drawn {
        let progress = if self.duration == 0 { 1.0 } else { (now.saturating_sub(self.start) as f32 / self.duration as f32).min(1.0) };
        let e = i_slint_core::animations::easing_curve(&i_slint_core::animations::EasingCurve::CubicBezier([0.25, 0.1, 0.25, 1.0]), progress);
        let (a, b) = (self.from, self.to);
        let band = if a.presence == 0.0 { b.band } else if b.presence == 0.0 { a.band } else {
            std::array::from_fn(|n| a.band[n] + (b.band[n] - a.band[n]) * e)
        };
        Drawn {
            band,
            width: if b.presence > 0.0 { b.width } else { a.width },
            presence: a.presence + (b.presence - a.presence) * e,
            glow: a.glow + (b.glow - a.glow) * e,
            blue: false,
        }
    }
}

/// The tiles in the picture and their bands, with the reference's fades.
#[derive(Default)]
pub(super) struct Frames {
    targets: HashMap<PhotoKey, Look>,
    fades: HashMap<PhotoKey, Fade>,
}

impl Frames {
    pub(super) fn pending(&self) -> bool {
        !self.fades.is_empty()
    }
    /// What `key`'s instance carries now.
    pub(super) fn value(&self, key: PhotoKey, now: u64) -> Drawn {
        self.fades.get(&key).map_or_else(|| Drawn::of(self.targets.get(&key).copied().unwrap_or_default()), |f| f.value(now))
    }
    /// Once a frame while something it reads changed or a fade runs: the tiles `visible` take their look (`look_of`);
    /// a changed look fades from where it stands (at once on the hovered tile). The answer: the tiles whose drawn values
    /// changed, with them.
    pub(super) fn update(&mut self, visible: &[PhotoKey], look_of: impl Fn(PhotoKey) -> Look, hot: Option<PhotoKey>, now: u64, duration: u64) -> Vec<(PhotoKey, Drawn)> {
        let mut targets = HashMap::with_capacity(visible.len());
        let mut changed = Vec::new();
        for &key in visible {
            let target = look_of(key);
            match self.targets.get(&key) {
                Some(&old) if old != target => {
                    let from = self.value(key, now);
                    let to = Drawn::of(target);
                    let duration = if hot == Some(key) { 0 } else { duration };
                    self.fades.insert(key, Fade { from, to, start: now, duration });
                }
                Some(_) => {}
                None => {
                    self.fades.remove(&key);
                    changed.push((key, Drawn::of(target)));
                }
            }
            targets.insert(key, target);
        }
        self.targets = targets;
        let targets = &self.targets;
        self.fades.retain(|key, fade| {
            if !targets.contains_key(key) { return false; }
            let finished = now.saturating_sub(fade.start) >= fade.duration || hot == Some(*key);
            changed.push((*key, if finished { fade.to } else { fade.value(now) }));
            !finished
        });
        changed
    }
}

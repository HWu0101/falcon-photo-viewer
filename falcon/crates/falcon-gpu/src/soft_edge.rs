//! The soft edge (step A3a of the big round, 15 November 2026): where photos pass under a bar, a band in
//! which the picture is blurred by a Gaussian whose strength eases with the distance from the edge, then
//! shaded towards a dark tone. Brief: `memory_archive/rounds/2026-11-15_library_build/BRIEF-A3a-engine.md`
//! (the plan is `PLAN-A3.md` there, sections 2, 3.2 and 3.4). The app draws it through `native/src/soft_edge_wire.rs`.
//!
//! **The definition** (what the owner's chosen pictures were computed with; `RECON-A3.md` 1.0). For a
//! band of length `L` from an edge, row `i` (counted from the edge, device px) has its centre at
//! `d = (i + 0.5) / scale` logical px. Where `d < L`:
//! - `sigma(d) = sigma_edge * Eb` (logical px; device px are logical x scale), and the row is that row of a
//!   full two-dimensional isotropic Gaussian blur of the picture (the discrete Gaussian, sampled at whole
//!   pixel offsets and normalised). Beyond the window's own edge the picture is mirrored about the edge
//!   pixel's centre (`... c b | a b c ...`, as the sketches' `render.py` mirrors).
//! - `out = blurred * (1 - a) + tone * a`, `a(d) = shade_edge * Es`.
//!
//! Rows with `d >= L` are an exact copy of the source. `Eb` and `Es` are [`Curve`]s. All values are the
//! display's encoded values, never linearised (as the glass works).
//!
//! **How it is drawn** (the architect's design, `PLAN-A3.md` 3.2; measured in
//! `agent_scratch/library_build/a3a/proto.py` before it was built):
//! 1. One sigma per output row makes the 2-D Gaussian of that row exactly separable: a vertical 1-D
//!    Gaussian of the picture with that row's sigma, evaluated at the row's own position, then a
//!    horizontal 1-D Gaussian of that result with the same sigma. The output keeps full resolution along
//!    the fade: no row borrows another row's strength, so nothing can form a line.
//! 2. A small pyramid of the picture: level `k` is level `k - 1` halved with the binomial filter
//!    `[1, 3, 3, 1] / 8` in each axis (four bilinear reads at exact quarter offsets), whose variance is
//!    0.75 of a finer texel squared, so level `k` holds the picture pre-blurred by
//!    `pre(k) = (4^k - 1) / 4` device px squared ([`pre_var`]). A row with sigma `s` works on level `k`
//!    with `sigma_v = sqrt(s^2 - pre(k)) / 2^k` (in level texels, evaluated at the row's exact position
//!    in the level), then horizontally at the level's width with `sigma_h = sqrt(sigma_v^2 - 1/3)`, and
//!    is brought back to full width by a cubic B-spline, whose own variance is that 1/3 of a level texel
//!    squared. Level 0 is the picture itself, with `sigma_v = sigma_h = s` and no upsampling.
//! 3. Level `k` is used from `s = level_start(k)` (where its `sigma_v` is [`SMIN`] = 1 level texel, the
//!    smallest at which the measured error stays under 0.25 of 255) upwards; over
//!    `[level_start(k), FADE * level_start(k)]` a row cross-fades from level `k - 1` to level `k`
//!    (smoothstep in log sigma). Both levels are accurate over that range, so there is no seam by
//!    construction. Kernels end at [`REACH`] = 3.5 sigmas, so a pass reads at most about 25 texels per
//!    output texel whatever the sigma.
//! 4. The pyramid is built over the band's own extended domain from the MIRRORED source, so every level
//!    equals the pyramid of the mirrored picture exactly; no level ever mirrors again.
//! 5. The side bands are the same in the band's local frame (rows along the depth, columns across): the
//!    pyramid, the passes and the tables never know which side a band is on; only the source reads and
//!    the final write map local pixels to the frame.
//!
//! **The passes** of one [`SoftEdgeRenderer::encode`], every band's draws in each: the pyramid's
//! reductions (one pass per level, ping-ponging between two atlases), one vertical pass (all levels of
//! all bands into one atlas), one horizontal pass (into another), the compose pass into the caller's
//! target (blur mix, shade, and the exact copy past the fade; a changed row whose sigma is 0 reads the
//! source too, so a shade alone is exactly its formula), and the mean pass (each band's mean colour over
//! its changed area, from its smallest pyramid level, each texel weighted by its cell's overlap with the
//! area, into [`SoftEdgeRenderer::means_texture`], for the tone).
//!
//! **Measured** (`tests/soft_edge.rs`, RTX 5090): against the definition the largest difference is
//! under 0.9 of 255 in an 8-bit target (0.5 of it the output's own rounding) and under 0.5 in a
//! half-float one; a hard switch between levels instead of the cross-fade measured no seam above the
//! half-float floor (0.35 of 255), so the cross-fade is a guarantee rather than a measured need.
//!
//! **Formats.** The source is any filterable float colour format (the frame copy: `Bgra8Unorm` or
//! `Rgba8Unorm`, read without sRGB conversion). The intermediates are `Rgba16Float` (their rounding is
//! about 0.1 of 255). The target is any non-sRGB colour format the caller names (one compose pipeline
//! per format); every texel of each band's rectangle is written, alpha included (the blurred alpha, so
//! an opaque frame stays opaque). The target must not be the source texture.
//!
//! **The glass quality's steps** (SOFTEDGE, 5 December 2026): every number above is [`Work::FULL`]; a renderer set to
//! [`Work::EFFICIENT`] ([`SoftEdgeRenderer::set_work`]) uses a coarser level a little earlier (`SMIN` 0.7), kernels to
//! 3.0 sigmas, and reads a reduced level's B-spline in the compose pass as two bilinear reads. Measured against the
//! definition (`tests/soft_edge.rs` `definition_at_efficient`): largest 1.27 of 255 in an 8-bit target, 1.02 in a
//! half-float one. Bands whose pictures lie in different places of one source (the title bar's and the filmstrip's,
//! copied one under the other) are drawn in one encode by [`SoftEdgeRenderer::encode_parts`], sharing every pass.
//!
//! **Allocation.** Pipelines are compiled at [`SoftEdgeRenderer::prepare`] (or first use); the atlases,
//! the uniform buffer and the tables' texture grow to the largest call seen and are kept (no storage buffer: the
//! app's device has none, `crate::app_device_limits`); bind groups are rebuilt only
//! when the source view or an atlas changes. One uniform buffer: an encode's values apply at its
//! submit, so each encode must be submitted before the next one is recorded (as the glass's backdrop).

use anyhow::{bail, Result};

const WGSL: &str = include_str!("soft_edge/soft_edge.wgsl");
/// Job 5: the gated vertex stage, appended to [`WGSL`] for [`SoftEdgeRenderer::new_gated`].
const GATED_WGSL: &str = include_str!("soft_edge/gated.wgsl");

/// The smallest vertical sigma (in level texels) at which a reduced level is used. 1.0 kept the
/// prototype's largest error at 0.24 of 255 on fine noise; 0.7 gave 0.57 (`a3a/proto.py`).
pub const SMIN: f64 = 1.0;
/// The cross-fade between two levels runs over sigmas `[a, FADE * a]`, `a` = the upper level's start.
pub const FADE: f64 = 1.5;
/// Kernel radius in sigmas. The truncated tail is `exp(-REACH^2 / 2)` = 0.2 % of the centre weight, so
/// the step a row's support makes when a sharp edge enters it is about 0.1 of 255 at most.
pub const REACH: f64 = 3.5;
/// The highest pyramid level (a texel of 128 x 128 device px).
pub const MAX_LEVEL: usize = 7;
/// Bands per encode (the means texture's width).
pub const MAX_BANDS: usize = 8;
/// The largest device sigma accepted (level 7 then reads about 30 texels per pass).
pub const MAX_SIGMA_DEVICE: f64 = 512.0;
/// The mean pass averages at most this many texels of a band's smallest level (a smaller level is built
/// for the mean when the blur's own levels would leave more).
pub const MEAN_TEXELS: i64 = 1024;
/// The mean runs in two stages so no fragment loops long: up to this many fragments per band each average
/// a block of the footprint (the partials), then one fragment averages those. 32 x 32 covers
/// [`MEAN_TEXELS`].
const MEAN_PARTS: u32 = 32;
/// The cubic B-spline's variance in its own texels squared.
const UPSAMPLE_VAR: f64 = 1.0 / 3.0;

/// SOFTEDGE (5 December 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-SOFTEDGE-the-soft-edge-in-the-glass-
/// steps.md`, the main session's answer to batch 1): HOW MUCH WORK a renderer's bands take, one value per renderer
/// ([`SoftEdgeRenderer::set_work`]). [`Work::FULL`] is the edge as built (every number above, every pixel as before);
/// [`Work::EFFICIENT`] is the glass quality's Efficient step ("Efficient+" in `agent_scratch/softedge/PRICE-SOFTEDGE.md`):
/// the pyramid moves to a coarser level a little earlier, the kernels end a little sooner, and the compose pass reads
/// the B-spline as two bilinear reads. Its largest difference from the definition is measured by the GPU row
/// `definition_at_efficient` (`tests/soft_edge.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Work {
    /// The smallest vertical sigma (level texels) at which a reduced level is used (see [`SMIN`]).
    pub smin: f64,
    /// The kernels' radius in sigmas (see [`REACH`]).
    pub reach: f64,
    /// The compose pass reads a reduced level's cubic B-spline as two bilinear reads (the weights' sums at the right
    /// fractions) instead of four loads: the same filter, its weights rounded by the chip's filtering (about 1/256 of a
    /// texel).
    pub bspline_bilinear: bool,
}

impl Work {
    /// The edge as built.
    pub const FULL: Work = Work { smin: SMIN, reach: REACH, bspline_bilinear: false };
    /// The glass quality's Efficient step: `SMIN` 0.7 (the prototype measured 0.57 of 255 there, against 0.24 at 1.0),
    /// `REACH` 3.0 (the cut tail is 1.1 % of the centre weight instead of 0.2 %), the B-spline as two bilinear reads.
    pub const EFFICIENT: Work = Work { smin: 0.7, reach: 3.0, bspline_bilinear: true };
}

impl Default for Work {
    fn default() -> Self {
        Work::FULL
    }
}

const WORK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Fix 0 of the new look's review (16 November 2026): the level and mix tables live in a 32-bit float texture of this
/// many entries a row (the shader's `ROWS_W`), read exactly by `textureLoad`. They were a storage buffer, and the
/// app's device (`crate::app_device_limits`, the lowest set every adapter gives) allows no storage buffer, so the
/// pass could not be made in the app at all. A uniform block would hold 1,024 entries at most (16 KB in that set);
/// the tables of eight bands at 200 % run past that, while a texture of 1,024 x n holds any of them (n up to 2,048
/// even in the lowest set) and is read with the same exact values.
const ROWS_W: u32 = 1024;
const ROWS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const MEAN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const DRAW_STRIDE: u64 = std::mem::size_of::<DrawRaw>() as u64;
/// A margin in texels round each region a pass reads through a computed tap range, so an f32 rounding of
/// a range end on the GPU can never reach outside the region.
const SAFE: i64 = 1;

/// The shape of a fade: the share of the edge value at distance `d` (logical px) from the edge of a band
/// of length `L`, 1 at the edge and 0 at `L`. `u = 1 - d / L`, `d' = L - d`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// `u^3`: the long tail (the title bar's curve B, the show handle's edge).
    Cubic,
    /// `g(min(d' / t, 1), p)` with `g(x, p) = x^p * (1 + p - p * x)`: full strength until `t` logical px
    /// before the end (`1198:6`'s shape; `t` = 85.04, `p` = 2.5).
    Plateau { t: f32, p: f32 },
    /// `u * u * (3 - 2u)`.
    Smoothstep,
}

impl Curve {
    /// The curve at distance `d` (logical px) in a band of length `l`; 0 at and past `l`.
    pub fn at(self, d: f64, l: f64) -> f64 {
        if l <= 0.0 || d >= l {
            return 0.0;
        }
        let u = (1.0 - d / l).clamp(0.0, 1.0);
        match self {
            Curve::Cubic => u * u * u,
            Curve::Smoothstep => u * u * (3.0 - 2.0 * u),
            Curve::Plateau { t, p } => {
                let (t, p) = (t as f64, p as f64);
                let x = ((l - d) / t).clamp(0.0, 1.0);
                x.powf(p) * (1.0 + p - p * x)
            }
        }
    }
}

/// Which side of its rectangle a band's edge is on (the side the fade starts from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// One soft edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeBand {
    /// Where the band is drawn, in device px of the FRAME (the window): x, y, w, h. Its `from` side is the
    /// edge (d = 0). Every texel of it is written: the fade where `d < length`, the source past it.
    pub rect: [u32; 4],
    pub from: EdgeSide,
    /// The fade's length `L`, logical px.
    pub length: f32,
    /// Device px per logical px.
    pub scale: f32,
    /// The Gaussian sigma at the edge, logical px (a Figma blur value is twice this).
    pub sigma_edge: f32,
    pub blur: Curve,
    /// The tone's opacity at the edge.
    pub shade_edge: f32,
    pub shade: Curve,
    /// The tone, encoded RGB 0..1 (see [`tone_of_mean`]).
    pub tone: [f32; 3],
}

impl EdgeBand {
    /// Rows along the depth (from the edge inwards) and columns across.
    pub fn local_size(&self) -> (i64, i64) {
        let (w, h) = (self.rect[2] as i64, self.rect[3] as i64);
        match self.from {
            EdgeSide::Top | EdgeSide::Bottom => (h, w),
            EdgeSide::Left | EdgeSide::Right => (w, h),
        }
    }

    /// The frame pixel of local pixel (0, 0), and the frame steps of one row (depth) and one column
    /// (across): `frame = origin + i * row + a * col`.
    pub fn local_map(&self) -> ([i64; 2], [i64; 2], [i64; 2]) {
        let [x, y, w, h] = self.rect.map(|v| v as i64);
        match self.from {
            EdgeSide::Top => ([x, y], [0, 1], [1, 0]),
            EdgeSide::Bottom => ([x, y + h - 1], [0, -1], [1, 0]),
            EdgeSide::Left => ([x, y], [1, 0], [0, 1]),
            EdgeSide::Right => ([x + w - 1, y], [-1, 0], [0, 1]),
        }
    }

    /// Row `i`'s distance from the edge, logical px (its centre).
    pub fn distance(&self, i: i64) -> f64 {
        (i as f64 + 0.5) / self.scale as f64
    }

    /// The rows the fade changes: rows `0..n` have `d < L` (clamped to the rectangle).
    pub fn changed_rows(&self) -> i64 {
        let (rows, cols) = self.local_size();
        if cols <= 0 || self.length <= 0.0 {
            return 0;
        }
        let l = self.length as f64;
        let mut n = ((l * self.scale as f64 - 0.5).ceil().max(0.0) as i64).min(rows);
        while n > 0 && self.distance(n - 1) >= l {
            n -= 1;
        }
        while n < rows && self.distance(n) < l {
            n += 1;
        }
        n
    }

    /// Row `i`'s sigma, device px.
    pub fn sigma_device(&self, i: i64) -> f64 {
        let s = self.sigma_edge as f64 * self.scale as f64 * self.blur.at(self.distance(i), self.length as f64);
        if s < 1e-6 {
            0.0
        } else {
            s
        }
    }

    /// Row `i`'s shade opacity.
    pub fn alpha(&self, i: i64) -> f64 {
        self.shade_edge as f64 * self.shade.at(self.distance(i), self.length as f64)
    }

    fn check(&self) -> Result<()> {
        let finite = [self.length, self.scale, self.sigma_edge, self.shade_edge].iter().all(|v| v.is_finite())
            && self.tone.iter().all(|v| v.is_finite());
        if !finite || self.scale <= 0.0 || self.length < 0.0 || self.sigma_edge < 0.0 {
            bail!("soft edge: invalid band values {self:?}");
        }
        if !(0.0..=1.0).contains(&self.shade_edge) {
            bail!("soft edge: shade_edge {} outside 0..1", self.shade_edge);
        }
        for c in [self.blur, self.shade] {
            if let Curve::Plateau { t, p } = c {
                if !(t > 0.0 && t.is_finite() && p > 0.0 && p.is_finite()) {
                    bail!("soft edge: plateau needs t > 0 and p > 0, got {c:?}");
                }
            }
        }
        if self.sigma_edge as f64 * self.scale as f64 > MAX_SIGMA_DEVICE {
            bail!("soft edge: sigma {} device px is over {MAX_SIGMA_DEVICE}", self.sigma_edge * self.scale);
        }
        Ok(())
    }
}

/// What level `k` of the pyramid has already blurred, device px squared: the sum of the binomial
/// filter's variance 0.75 at each halving, `0.75 * (1 + 4 + ... + 4^(k-1)) = (4^k - 1) / 4`.
pub fn pre_var(k: usize) -> f64 {
    (4f64.powi(k as i32) - 1.0) / 4.0
}

/// The device sigma from which level `k` is accurate (its `sigma_v` reaches [`SMIN`]); 0 for level 0.
pub fn level_start(k: usize) -> f64 {
    level_start_with(k, SMIN)
}

/// [`level_start`] for a smallest vertical sigma of `smin` ([`Work::smin`]).
pub fn level_start_with(k: usize, smin: f64) -> f64 {
    if k == 0 {
        return 0.0;
    }
    let r = (1u64 << k) as f64;
    ((smin * r).powi(2) + pre_var(k)).sqrt()
}

/// The levels a row of device sigma `s` works on: `(k, w_k, w_k+1)`; `w_k + w_k+1 = 1`, and
/// `w_k+1 > 0` only inside a cross-fade.
pub fn level_mix(s: f64) -> (usize, f64, f64) {
    level_mix_with(s, SMIN)
}

/// [`level_mix`] for a smallest vertical sigma of `smin` ([`Work::smin`]).
pub fn level_mix_with(s: f64, smin: f64) -> (usize, f64, f64) {
    let level_start = |k: usize| level_start_with(k, smin);
    let mut k = 0;
    while k < MAX_LEVEL && s >= level_start(k + 1) {
        k += 1;
    }
    if k >= 1 && s < FADE * level_start(k) {
        let t = ((s / level_start(k)).ln() / FADE.ln()).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        return (k - 1, 1.0 - t, t);
    }
    (k, 1.0, 0.0)
}

/// The vertical sigma at level `k` for a device sigma `s`, in level texels.
pub fn sigma_v(k: usize, s: f64) -> f64 {
    (s * s - pre_var(k)).max(0.0).sqrt() / (1u64 << k) as f64
}

/// The horizontal sigma at level `k` (less the upsampling's own variance above level 0), level texels.
pub fn sigma_h(k: usize, s: f64) -> f64 {
    if k == 0 {
        return s;
    }
    let v = sigma_v(k, s);
    (v * v - UPSAMPLE_VAR).max(0.0).sqrt()
}

/// A half-open interval of integers.
type Span = (i64, i64);

fn span_union(a: Span, b: Span) -> Span {
    if a.0 >= a.1 {
        return b;
    }
    if b.0 >= b.1 {
        return a;
    }
    (a.0.min(b.0), a.1.max(b.1))
}

fn span_len(a: Span) -> i64 {
    (a.1 - a.0).max(0)
}

/// One level's part of a band's plan.
#[derive(Clone, Debug)]
pub struct LevelPlan {
    pub k: usize,
    /// The band rows that work on this level (empty when none).
    pub rows: Span,
    /// Level `k >= 1`: the texel rows (along the depth) and columns of the level that are built.
    pub prows: Span,
    pub pcols: Span,
    /// The vertical pass's level columns, and the horizontal pass's.
    pub vcols: Span,
    pub hcols: Span,
    /// Per row of `rows`: `sigma_v`, the vertical reach (`reach * sigma_v`, the [`Work`]'s reach), `sigma_h`, the
    /// horizontal radius (`ceil(reach * sigma_h)`, whole texels); all in level texels. Level 0's vertical taps run
    /// to `ceil` of the reach too; a reduced level's run over the texels within the reach of the row's
    /// position.
    pub table: Vec<[f32; 4]>,
}

impl LevelPlan {
    fn has_rows(&self) -> bool {
        self.rows.0 < self.rows.1
    }

    fn y_of(&self, i: i64) -> f64 {
        if self.k == 0 {
            i as f64
        } else {
            (i as f64 + 0.5) / (1u64 << self.k) as f64 - 0.5
        }
    }

    /// The vertical taps of band row `i` (level texel rows, inclusive), as the shader computes them.
    fn taps(&self, i: i64) -> (i64, i64) {
        let t = self.table[(i - self.rows.0) as usize];
        if t[0] <= 0.0 {
            let y = self.y_of(i).round() as i64;
            return (y, y);
        }
        if self.k == 0 {
            // Whole-pixel offsets out to the next whole pixel past the reach: a sigma of 0.3 px still
            // takes its neighbours, whose weight (0.4 % each) is visible on noise.
            let n = t[1].ceil() as i64;
            return (i - n, i + n);
        }
        let (y, r) = (self.y_of(i) as f32, t[1]);
        ((y - r).ceil() as i64, (y + r).floor() as i64)
    }
}

/// Everything one band's draws need, computed on the CPU (pure; the tests and the cost count read it).
#[derive(Clone, Debug)]
pub struct BandPlan {
    /// Rows along the depth, columns across, rows the fade changes.
    pub rows: i64,
    pub cols: i64,
    pub changed: i64,
    /// The highest level built (at least 1: the mean reads a reduced level).
    pub top: usize,
    /// Per changed row: the lower level (-1: no blur, the source itself), its weight, the next level's
    /// weight, the shade's opacity.
    pub mix: Vec<[f32; 4]>,
    /// Levels `0..=top`.
    pub levels: Vec<LevelPlan>,
    /// The local pixels the band reads from the source (rows, columns), before mirroring.
    pub need_rows: Span,
    pub need_cols: Span,
    /// The texels of level `top` the mean averages, each weighted by its cell's overlap with the changed
    /// area (rows, columns).
    pub mean_rows: Span,
    pub mean_cols: Span,
}

/// The texels of level `k` whose cells overlap the band's changed area (the mean weights each by its
/// overlap).
fn footprint(k: usize, changed: i64, cols: i64) -> (Span, Span) {
    let r = 1i64 << k;
    let n = |len: i64| ((len + r - 1) / r).max(1);
    ((0, n(changed)), (0, n(cols)))
}

/// The band's plan, or None when it draws nothing (no changed row, or an empty rectangle).
pub fn plan(band: &EdgeBand) -> Result<Option<BandPlan>> {
    plan_with(band, &Work::FULL)
}

/// [`plan`] at a renderer's [`Work`].
pub fn plan_with(band: &EdgeBand, work: &Work) -> Result<Option<BandPlan>> {
    // A7 batch 2: the last few bands' plans are kept (a plan is a pure function of its band and its work): a band drawn
    // every frame (the bars' at rest, a big panel's frost) is planned once, not once per call (the big panels' blocks
    // measured 0.1 ms of the main thread per plan at 4K and 150 %, four plans a frame).
    thread_local! {
        static MEMO: std::cell::RefCell<Vec<(EdgeBand, Work, Option<BandPlan>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    if let Some(hit) = MEMO.with(|m| m.borrow().iter().find(|(b, w, _)| b == band && w == work).map(|(_, _, p)| p.clone())) {
        return Ok(hit);
    }
    let p = plan_uncached(band, work)?;
    MEMO.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 12 {
            m.remove(0);
        }
        m.push((*band, *work, p.clone()));
    });
    Ok(p)
}

fn plan_uncached(band: &EdgeBand, work: &Work) -> Result<Option<BandPlan>> {
    band.check()?;
    if !(work.smin > 0.0 && work.smin.is_finite() && work.reach > 0.0 && work.reach.is_finite()) {
        bail!("soft edge: invalid work {work:?}");
    }
    let (rows, cols) = band.local_size();
    let changed = band.changed_rows();
    if rows <= 0 || cols <= 0 || changed <= 0 {
        return Ok(None);
    }
    let sig: Vec<f64> = (0..changed).map(|i| band.sigma_device(i)).collect();
    let mixes: Vec<(usize, f64, f64)> = sig.iter().map(|&s| level_mix_with(s, work.smin)).collect();
    // A row with no blur reads the source itself (level -1), so a shade alone is exactly the formula.
    let mix: Vec<[f32; 4]> = mixes
        .iter()
        .enumerate()
        .map(|(i, &(k, w0, w1))| {
            let k = if sig[i] > 0.0 { k as f32 } else { -1.0 };
            [k, w0 as f32, w1 as f32, band.alpha(i as i64) as f32]
        })
        .collect();
    let blur_top = mixes.iter().map(|&(k, _, w1)| if w1 > 0.0 { k + 1 } else { k }).max().unwrap_or(0);
    // The mean's level: the blur's smallest, or a smaller one if that still has too many texels.
    let mut top = blur_top.max(1);
    while top < MAX_LEVEL {
        let (fr, fc) = footprint(top, changed, cols);
        if span_len(fr) * span_len(fc) <= MEAN_TEXELS {
            break;
        }
        top += 1;
    }
    let (mean_rows, mean_cols) = footprint(top, changed, cols);

    let mut levels: Vec<LevelPlan> = Vec::with_capacity(top + 1);
    for k in 0..=top {
        let used: Vec<i64> = (0..changed)
            .filter(|&i| {
                let (k0, w0, w1) = mixes[i as usize];
                sig[i as usize] > 0.0 && ((k0 == k && w0 > 0.0) || (k0 + 1 == k && w1 > 0.0))
            })
            .collect();
        let rows_k = match (used.first(), used.last()) {
            (Some(&a), Some(&b)) => (a, b + 1),
            _ => (0, 0),
        };
        let table: Vec<[f32; 4]> = (rows_k.0..rows_k.1)
            .map(|i| {
                let s = sig[i as usize];
                let (sv, sh) = (sigma_v(k, s), sigma_h(k, s));
                let sv = if sv < 1e-4 { 0.0 } else { sv };
                let sh = if sh < 1e-4 { 0.0 } else { sh };
                [sv as f32, (work.reach * sv) as f32, sh as f32, (work.reach * sh).ceil() as f32]
            })
            .collect();
        let rh_max = table.iter().map(|t| t[3] as i64).max().unwrap_or(0);
        let hcols = if k == 0 {
            (0, cols)
        } else {
            let r = (1u64 << k) as f64;
            let x0 = 0.5 / r - 0.5;
            let x1 = (cols as f64 - 0.5) / r - 0.5;
            (x0.floor() as i64 - 1, x1.floor() as i64 + 3)
        };
        let vcols = (hcols.0 - rh_max, hcols.1 + rh_max);
        levels.push(LevelPlan { k, rows: rows_k, prows: (0, 0), pcols: (0, 0), vcols, hcols, table });
    }
    // The pyramid's domains, from the top level down: each level covers its own vertical reads, the
    // mean (top level) and what the level above reads from it ([2p - 1, 2p + 2] per texel p).
    for k in (1..=top).rev() {
        let mut pr: Span = (0, 0);
        let mut pc: Span = (0, 0);
        let lv = &levels[k];
        if lv.has_rows() {
            for i in lv.rows.0..lv.rows.1 {
                let (m0, m1) = lv.taps(i);
                pr = span_union(pr, (m0 - SAFE, m1 + 1 + SAFE));
            }
            pc = span_union(pc, lv.vcols);
        }
        if k == top {
            pr = span_union(pr, mean_rows);
            pc = span_union(pc, mean_cols);
        } else {
            let up = &levels[k + 1];
            pr = span_union(pr, (2 * up.prows.0 - 1, 2 * up.prows.1 + 1));
            pc = span_union(pc, (2 * up.pcols.0 - 1, 2 * up.pcols.1 + 1));
        }
        levels[k].prows = pr;
        levels[k].pcols = pc;
    }
    // What the band reads from the source, in local pixels.
    let mut nr: Span = (0, 0);
    let mut nc: Span = (0, cols);
    let l0 = &levels[0];
    if l0.has_rows() {
        for i in l0.rows.0..l0.rows.1 {
            let (m0, m1) = l0.taps(i);
            nr = span_union(nr, (m0, m1 + 1));
        }
        nc = span_union(nc, l0.vcols);
    }
    let l1 = &levels[1];
    nr = span_union(nr, (2 * l1.prows.0 - 1, 2 * l1.prows.1 + 1));
    nc = span_union(nc, (2 * l1.pcols.0 - 1, 2 * l1.pcols.1 + 1));
    nr = span_union(nr, (0, rows));
    Ok(Some(BandPlan {
        rows,
        cols,
        changed,
        top,
        mix,
        levels,
        need_rows: nr,
        need_cols: nc,
        mean_rows,
        mean_cols,
    }))
}

/// The mean's block of footprint texels per partial, and the number of partials.
fn mean_blocks(p: &BandPlan) -> (u32, u32) {
    let count = (span_len(p.mean_rows) * span_len(p.mean_cols)).max(1) as u32;
    let block = ((count as f64).sqrt().ceil() as u32).max(count.div_ceil(MEAN_PARTS));
    (block, count.div_ceil(block).min(MEAN_PARTS))
}

/// A local box (rows, columns) in frame px: x, y, w, h (not clamped).
fn local_box_to_frame(band: &EdgeBand, rows: Span, cols: Span) -> [i64; 4] {
    let (o, di, da) = band.local_map();
    let corner = |i: i64, a: i64| [o[0] + i * di[0] + a * da[0], o[1] + i * di[1] + a * da[1]];
    let p = corner(rows.0, cols.0);
    let q = corner(rows.1 - 1, cols.1 - 1);
    let (x0, x1) = (p[0].min(q[0]), p[0].max(q[0]) + 1);
    let (y0, y1) = (p[1].min(q[1]), p[1].max(q[1]) + 1);
    [x0, y0, x1 - x0, y1 - y0]
}

/// The part of a frame of `frame` px the band reads (its rectangle with the blur's reach and the
/// pyramid's, clamped to the frame): what the caller copies from the frame to make the source. Past the
/// frame's own edges the pass mirrors the source, which is the definition. None when the band draws
/// nothing (or lies outside the frame).
pub fn band_read_rect(band: &EdgeBand, frame: (u32, u32)) -> Result<Option<[u32; 4]>> {
    band_read_rect_with(band, frame, &Work::FULL)
}

/// [`band_read_rect`] at a renderer's [`Work`] (what that renderer's pass reads).
pub fn band_read_rect_with(band: &EdgeBand, frame: (u32, u32), work: &Work) -> Result<Option<[u32; 4]>> {
    let Some(p) = plan_with(band, work)? else { return Ok(None) };
    Ok(clamp_rect(local_box_to_frame(band, p.need_rows, p.need_cols), frame))
}

/// SOFTEDGE: the render passes ONE encode of `bands` records at `work` ([`EncodeInfo::passes`]): one for each pyramid
/// level any band builds, then the vertical, the horizontal, the compose and the mean's two; none when no band draws.
/// Bands drawn in one encode share every pass, so the title bar's and the filmstrip's bands drawn together take the
/// passes of one.
pub fn passes_for(bands: &[EdgeBand], work: &Work) -> Result<u32> {
    let mut top = 0usize;
    let mut any = false;
    for b in bands {
        if let Some(p) = plan_with(b, work)? {
            any = true;
            top = top.max(p.top);
        }
    }
    Ok(if any { top as u32 + 5 } else { 0 })
}

/// Whole-sample mirror into `[0, n)` (as `soft_edge.wgsl`'s `mirror`).
fn mirror(i: i64, n: i64) -> i64 {
    if n <= 1 {
        return 0;
    }
    let p = 2 * (n - 1);
    let m = i.abs() % p;
    if m >= n {
        p - m
    } else {
        m
    }
}

fn clamp_rect(r: [i64; 4], frame: (u32, u32)) -> Option<[u32; 4]> {
    let x0 = r[0].max(0);
    let y0 = r[1].max(0);
    let x1 = (r[0] + r[2]).min(frame.0 as i64);
    let y1 = (r[1] + r[3]).min(frame.1 as i64);
    (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// The tone for a band whose mean colour is `rgb` (encoded 0..1): the same hue and HSL saturation, HSL
/// lightness 12 % (the rule that fits the sketches' four tones within 1 of 255; `RECON-A3.md` 1.1).
pub fn tone_of_mean(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| v.clamp(0.0, 1.0) as f64);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = 0.12;
    if max - min <= 1e-12 {
        return [l as f32; 3];
    }
    let lm = (max + min) / 2.0;
    let s = if lm <= 0.5 { (max - min) / (max + min) } else { (max - min) / (2.0 - max - min) };
    let (rc, gc, bc) = ((max - r) / (max - min), (max - g) / (max - min), (max - b) / (max - min));
    let h = if r == max {
        bc - gc
    } else if g == max {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    let h = (h / 6.0).rem_euclid(1.0);
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let m1 = 2.0 * l - m2;
    let v = |hh: f64| {
        let hh = hh.rem_euclid(1.0);
        if hh < 1.0 / 6.0 {
            m1 + (m2 - m1) * hh * 6.0
        } else if hh < 0.5 {
            m2
        } else if hh < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hh) * 6.0
        } else {
            m1
        }
    };
    [v(h + 1.0 / 3.0) as f32, v(h) as f32, v(h - 1.0 / 3.0) as f32]
}

/// Texture samples (reads) one band costs per frame, by pass, counted from the plan's level sizes and
/// tap counts exactly as the shaders read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Samples {
    pub reduce: u64,
    pub vertical: u64,
    pub horizontal: u64,
    pub compose: u64,
    pub mean: u64,
}

impl Samples {
    pub fn total(&self) -> u64 {
        self.reduce + self.vertical + self.horizontal + self.compose + self.mean
    }
}

/// [`Samples`] for one band in a frame of `frame` px, with the source being its [`band_read_rect`].
pub fn samples(band: &EdgeBand, frame: (u32, u32)) -> Result<Samples> {
    samples_with(band, frame, &Work::FULL)
}

/// [`samples`] at a renderer's [`Work`] (a B-spline read as two bilinear reads counts two).
pub fn samples_with(band: &EdgeBand, frame: (u32, u32), work: &Work) -> Result<Samples> {
    let Some(p) = plan_with(band, work)? else { return Ok(Samples::default()) };
    let read = band_read_rect_with(band, frame, work)?.unwrap_or([0, 0, 0, 0]).map(|v| v as i64);
    let mut s = Samples::default();
    // Level 1 reads the source with four bilinear samples where the four mirrored indices of its
    // footprint are consecutive on both axes (inside the source, or wholly past an edge), sixteen loads
    // where a footprint straddles an edge (as `fs_reduce1`).
    let (o, di, da) = band.local_map();
    let axis = |j: i64, step: [i64; 2]| -> i64 {
        if step[0] != 0 {
            mirror(o[0] + j * step[0] - read[0], read[2])
        } else {
            mirror(o[1] + j * step[1] - read[1], read[3])
        }
    };
    let linear = |t: i64, step: [i64; 2]| {
        let m: Vec<i64> = (0..4).map(|k| axis(2 * t - 1 + k, step)).collect();
        let d = m[1] - m[0];
        d.abs() == 1 && m[2] - m[1] == d && m[3] - m[2] == d
    };
    for lv in &p.levels[1..] {
        let n = (span_len(lv.prows) * span_len(lv.pcols)) as u64;
        if lv.k == 1 {
            let rin = (lv.prows.0..lv.prows.1).filter(|&t| linear(t, di)).count() as u64;
            let cin = (lv.pcols.0..lv.pcols.1).filter(|&t| linear(t, da)).count() as u64;
            let inside = rin * cin;
            s.reduce += 4 * inside + 16 * (n - inside);
        } else {
            s.reduce += 4 * n;
        }
    }
    for lv in &p.levels {
        if !lv.has_rows() {
            continue;
        }
        let vw = span_len(lv.vcols) as u64;
        let hw = span_len(lv.hcols) as u64;
        for i in lv.rows.0..lv.rows.1 {
            let (m0, m1) = lv.taps(i);
            s.vertical += vw * (m1 - m0 + 1) as u64;
            let t = lv.table[(i - lv.rows.0) as usize];
            s.horizontal += hw * if t[2] <= 0.0 { 1 } else { 2 * t[3] as u64 + 1 };
        }
    }
    for m in &p.mix {
        let spline = if work.bspline_bilinear { 2 } else { 4 };
        let per = |k: usize| if k == 0 { 1 } else { spline };
        let n = if m[0] < 0.0 {
            1
        } else {
            (if m[1] > 0.0 { per(m[0] as usize) } else { 0 }) + if m[2] > 0.0 { per(m[0] as usize + 1) } else { 0 }
        };
        s.compose += p.cols as u64 * n;
    }
    s.compose += ((p.rows - p.changed) * p.cols) as u64;
    s.mean = (span_len(p.mean_rows) * span_len(p.mean_cols)) as u64 + mean_blocks(&p).1 as u64;
    Ok(s)
}

/// The picture a call reads: a texture holding the frame rectangle `frame_rect` (frame px x, y, w, h)
/// from its texel (0, 0). Outside `frame_rect` the pass mirrors, so `frame_rect` must be what was copied
/// (at least the union of the bands' [`band_read_rect`]s); its sides that are not the frame's own edges
/// are never reached.
#[derive(Clone, Copy, Debug)]
pub struct EdgeSource<'a> {
    pub view: &'a wgpu::TextureView,
    /// The texture's full size (for sampling).
    pub size: (u32, u32),
    pub frame_rect: [u32; 4],
}

/// SOFTEDGE: one band of [`SoftEdgeRenderer::encode_parts`]: the band; the frame rect (x, y, w, h) its part of the
/// source holds (outside it the pass mirrors, as [`EdgeSource::frame_rect`]); the source's texel where that part
/// starts; and the frame px of the target's texel (0, 0) for this band (as [`EdgeTarget::origin`]).
#[derive(Clone, Copy, Debug)]
pub struct EdgePart {
    pub band: EdgeBand,
    pub frame_rect: [u32; 4],
    pub texel: [u32; 2],
    pub origin: [i32; 2],
}

/// Where the bands are written: a texture whose texel (0, 0) is frame px `origin` (so a canvas tile at
/// another place works the same as the frame's own size).
#[derive(Clone, Copy, Debug)]
pub struct EdgeTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: (u32, u32),
    pub origin: [i32; 2],
}

/// The uniforms of one draw (one band in one pass). See `soft_edge.wgsl`'s `Draw`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DrawRaw {
    map_o: [i32; 4],
    map_m: [i32; 4],
    src_r: [i32; 4],
    out_r: [i32; 4],
    in_r: [i32; 4],
    info: [i32; 4],
    frame_o: [i32; 4],
    span: [i32; 4],
    tone: [f32; 4],
    sizes: [f32; 4],
    hreg: [[i32; 4]; 8],
    /// A7 batch 2 (C2), compose only: x the cell (device px), y the rows (from the edge) that take the whole C2 formula,
    /// z l1 (logical), w s1; `c2b`: x device px per logical px, y 1 when this band takes C2, z the cells.
    c2: [f32; 4],
    c2b: [f32; 4],
    /// SOFTEDGE: xy the source's texel of the band's frame rect's corner ([`EdgePart::texel`]); z 1 when the compose pass
    /// reads the B-spline as two bilinear reads ([`Work::bspline_bilinear`]).
    opts: [i32; 4],
    _pad: [[i32; 4]; 11],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    Reduce1,
    Reduce,
    Vert0,
    Vert,
    Horiz,
    Compose,
    MeanParts,
    Mean,
}

impl Pass {
    fn entry(self) -> &'static str {
        match self {
            Pass::Reduce1 => "fs_reduce1",
            Pass::Reduce => "fs_reduce",
            Pass::Vert0 => "fs_vert0",
            Pass::Vert => "fs_vert",
            Pass::Horiz => "fs_horiz",
            Pass::Compose => "fs_compose",
            Pass::MeanParts => "fs_mean_parts",
            Pass::Mean => "fs_mean",
        }
    }
}

struct Atlas {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Which texture a draw reads as `inp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    None,
    PyrA,
    PyrB,
    V,
    H,
    Parts,
}

/// Each region's place in an atlas, and the atlas's size.
type Packing = (Vec<(u32, u32)>, (u32, u32));

/// Shelf packing: positions for `sizes` (w, h) and the atlas size.
fn pack(sizes: &[(u32, u32)], max_dim: u32) -> Result<Packing> {
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1).max(1);
    if widest > max_dim {
        bail!("soft edge: a region {widest} px wide is over the device's {max_dim}");
    }
    let width = widest.max(1024).min(max_dim);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));
    let mut at = vec![(0, 0); sizes.len()];
    let (mut x, mut y, mut shelf, mut used_w) = (0u32, 0u32, 0u32, 1u32);
    for i in order {
        let (w, h) = sizes[i];
        if w == 0 || h == 0 {
            continue;
        }
        if x + w > width {
            y += shelf;
            x = 0;
            shelf = 0;
        }
        at[i] = (x, y);
        x += w;
        used_w = used_w.max(x);
        shelf = shelf.max(h);
    }
    let height = (y + shelf).max(1);
    if height > max_dim {
        bail!("soft edge: the atlas would be {height} px tall, over the device's {max_dim}");
    }
    Ok((at, (used_w, height)))
}

/// What one encode drew (for the tests and the wiring's log).
#[derive(Clone, Debug, Default)]
pub struct EncodeInfo {
    /// Per band in call order: whether it drew (a band that changes no row draws nothing).
    pub drawn: Vec<bool>,
    /// The render passes recorded.
    pub passes: u32,
}

/// The soft edge's renderer: built once per device, reused for every call.
pub struct SoftEdgeRenderer {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: Vec<(Pass, wgpu::TextureFormat, wgpu::RenderPipeline)>,
    draws: wgpu::Buffer,
    rows: Atlas,
    pyr_a: Option<Atlas>,
    pyr_b: Option<Atlas>,
    vatlas: Option<Atlas>,
    hatlas: Option<Atlas>,
    means: Atlas,
    parts: Atlas,
    dummy: Atlas,
    /// The bind groups made for each source read lately (job 5, 18 November 2026: a big panel whose glass is kept reads
    /// its two frame copies in turn): at most `max_sources` sets, the oldest let go first; a regrown texture or buffer
    /// drops them all. One set (`new`) is the behaviour of before: a new source makes the set again.
    sets: Vec<(wgpu::TextureView, Vec<(Input, wgpu::BindGroup)>)>,
    set: usize,
    max_sources: usize,
    /// Job 5: when on, every number the last encode drew from (its draws' and tables' bytes) is kept in `recorded`.
    record: bool,
    recorded: Vec<u8>,
    /// Job 5: the gate's bind group (group 1) of the gated variant ([`new_gated`](Self::new_gated)).
    gate: Option<wgpu::BindGroup>,
    /// A7 batch 2: C2 for the title bar's band (its compose pass reads the shown w), or none.
    c2: Option<C2Compose>,
    /// SOFTEDGE: how much work this renderer's bands take ([`set_work`](Self::set_work)); [`Work::FULL`] when made.
    work: Work,
}

/// A7 batch 2 (C2): what the title bar's band's compose pass needs: the shown w (`c2::C2Row::shown_view`) and where
/// the whole formula applies (above the title bar's bottom; from there down the band keeps today's shade).
#[derive(Clone, Debug)]
pub struct C2Compose {
    pub view: wgpu::TextureView,
    pub scale: f32,
    /// Rows from the window's top that take the whole formula (`rows_for(44, scale)`).
    pub split_rows: u32,
    pub cells: u32,
}

fn make_tex(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> Atlas {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Atlas { tex, view }
}

fn make_buffer(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(256),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl SoftEdgeRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::build(device, None)
    }

    /// Job 5 (18 November 2026): THE GATED VARIANT, for the frosts of a big panel whose glass is kept
    /// (`crate::panel_glass`): every pass's vertex stage reads the gate's flag (group 1: `gate_layout`, `gate`), and a
    /// pass draws nothing when it says nothing beneath changed. A constructor of its own, so the bands (which use
    /// [`new`](Self::new)) keep their module, layout, pipelines and bind groups exactly: nothing they run changes.
    pub fn new_gated(device: &wgpu::Device, gate_layout: &wgpu::BindGroupLayout, gate: &wgpu::BindGroup) -> Self {
        Self::build(device, Some((gate_layout, gate)))
    }

    fn build(device: &wgpu::Device, gated: Option<(&wgpu::BindGroupLayout, &wgpu::BindGroup)>) -> Self {
        let module = match gated {
            None => device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("falcon-soft-edge"),
                source: wgpu::ShaderSource::Wgsl(WGSL.into()),
            }),
            Some(_) => device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("falcon-soft-edge-gated"),
                source: wgpu::ShaderSource::Wgsl(format!("{WGSL}{GATED_WGSL}").into()),
            }),
        };
        let tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-soft-edge-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(DRAW_STRIDE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(3),
                tex(4),
                // A7 batch 2 (C2): the shown w along the bar (`R32Float`, read with `textureLoad`).
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-soft-edge-pl"),
            bind_group_layouts: &match gated {
                None => vec![Some(&bgl)],
                Some((g, _)) => vec![Some(&bgl), Some(g)],
            },
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-soft-edge-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let work = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        let means = make_tex(
            device,
            "falcon-soft-edge-means",
            (MAX_BANDS as u32, 1),
            MEAN_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let dummy = make_tex(device, "falcon-soft-edge-dummy", (1, 1), WORK_FORMAT, work);
        let parts = make_tex(device, "falcon-soft-edge-mean-parts", (MEAN_PARTS, MAX_BANDS as u32), WORK_FORMAT, work);
        SoftEdgeRenderer {
            device: device.clone(),
            module,
            bgl,
            layout,
            sampler,
            pipelines: Vec::new(),
            draws: make_buffer(device, "falcon-soft-edge-draws", DRAW_STRIDE * 64, wgpu::BufferUsages::UNIFORM),
            rows: make_tex(device, "falcon-soft-edge-rows", (ROWS_W, 4), ROWS_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST),
            pyr_a: None,
            pyr_b: None,
            vatlas: None,
            hatlas: None,
            means,
            parts,
            dummy,
            sets: Vec::new(),
            set: 0,
            max_sources: 1,
            record: false,
            recorded: Vec::new(),
            gate: gated.map(|(_, g)| g.clone()),
            c2: None,
            work: Work::FULL,
        }
    }

    /// SOFTEDGE: the work the next encodes' bands take (the glass quality's step; [`Work::FULL`] draws the edge as
    /// built). It changes only the plans and the compose pass's reads: no texture or bind group is made again.
    pub fn set_work(&mut self, work: Work) {
        self.work = work;
    }

    /// The work this renderer's bands take now.
    pub fn work(&self) -> Work {
        self.work
    }

    /// A7 batch 2: C2 for the next encodes' top band (None: as built). A new view rebinds once.
    pub fn set_c2(&mut self, c2: Option<C2Compose>) {
        let view_changed = match (&self.c2, &c2) {
            (Some(a), Some(b)) => a.view != b.view,
            (None, None) => false,
            _ => true,
        };
        if view_changed {
            self.sets.clear();
        }
        self.c2 = c2;
    }

    /// Compiles every pipeline, the compose pass's for `target_format` (when the edge turns on, so no
    /// frame pays for it).
    pub fn prepare(&mut self, target_format: wgpu::TextureFormat) {
        for p in [Pass::Reduce1, Pass::Reduce, Pass::Vert0, Pass::Vert, Pass::Horiz, Pass::MeanParts, Pass::Mean] {
            self.pipeline(p, WORK_FORMAT);
        }
        self.pipeline(Pass::Compose, target_format);
    }

    /// A3c: the graphics memory the pass's own textures hold now (bytes): the pyramid, the vertical and horizontal
    /// atlases (as large as the largest call seen), the means and their partials.
    pub fn texture_bytes(&self) -> u64 {
        let px = |a: &Atlas| u64::from(a.tex.width()) * u64::from(a.tex.height());
        let work: u64 = [&self.pyr_a, &self.pyr_b, &self.vatlas, &self.hatlas].iter().filter_map(|a| a.as_ref()).map(px).sum();
        work * 8 + px(&self.parts) * 8 + px(&self.means) * 16 + px(&self.dummy) * 8
    }

    /// A3e: the graphics memory of the work textures alone (the pyramid and the two atlases, bytes): what
    /// [`release_work`](Self::release_work) lets go.
    pub fn work_bytes(&self) -> u64 {
        let px = |a: &Atlas| u64::from(a.tex.width()) * u64::from(a.tex.height());
        [&self.pyr_a, &self.pyr_b, &self.vatlas, &self.hatlas].iter().filter_map(|a| a.as_ref()).map(px).sum::<u64>() * 8
    }

    /// A3e: lets go of the work textures and the bind groups that hold the last source (the pipelines stay); the
    /// next encode makes them again, at the size it needs.
    pub fn release_work(&mut self) {
        self.pyr_a = None;
        self.pyr_b = None;
        self.vatlas = None;
        self.hatlas = None;
        self.sets.clear();
    }

    /// Job 5: how many sources' bind groups are kept (at least 1).
    pub fn keep_sources(&mut self, n: usize) {
        self.max_sources = n.max(1);
        while self.sets.len() > self.max_sources {
            self.sets.remove(0);
        }
    }

    /// Job 5: keep what each encode draws from ([`recorded`](Self::recorded)), or not.
    pub fn record_uniforms(&mut self, on: bool) {
        self.record = on;
        self.recorded.clear();
    }

    /// Job 5: every number the last encode drew from (with [`record_uniforms`](Self::record_uniforms) on): its draws'
    /// bytes and its tables', and its passes' targets. Two encodes with the same bytes and the same source draw the same.
    pub fn recorded(&self) -> &[u8] {
        &self.recorded
    }

    /// Job 5: lets go of the bind groups made for `view` (its texture is given back).
    pub fn forget_source(&mut self, view: &wgpu::TextureView) {
        self.sets.retain(|(v, _)| v != view);
        self.set = 0;
    }

    /// How many pipelines are compiled.
    pub fn pipeline_count(&self) -> usize {
        self.pipelines.len()
    }

    /// Each band's mean colour after the last encode: texel `b` (`Rgba32Float`, [`MAX_BANDS`] x 1) holds
    /// band `b`'s mean (encoded RGB; alpha 1) over its changed area, read from its smallest pyramid level, so it
    /// costs no extra read of the frame. A band that drew nothing leaves 0. The caller copies it to a
    /// buffer and maps it a frame later, then eases the tone ([`tone_of_mean`]) towards it.
    pub fn means_texture(&self) -> &wgpu::Texture {
        &self.means.tex
    }

    fn pipeline(&mut self, pass: Pass, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let format = match pass {
            Pass::Compose => format,
            Pass::Mean => MEAN_FORMAT,
            _ => WORK_FORMAT,
        };
        if let Some((_, _, p)) = self.pipelines.iter().find(|(k, f, _)| *k == pass && *f == format) {
            return p.clone();
        }
        let pipe = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-soft-edge-pipeline"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(if self.gate.is_some() { "vs_gated" } else { "vs" }),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(pass.entry()),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((pass, format, pipe.clone()));
        pipe
    }

    fn ensure_atlas(slot: &mut Option<Atlas>, device: &wgpu::Device, label: &str, size: (u32, u32)) -> bool {
        if slot.as_ref().is_some_and(|a| a.tex.width() >= size.0 && a.tex.height() >= size.1) {
            return false;
        }
        let (ow, oh) = slot.as_ref().map_or((0, 0), |a| (a.tex.width(), a.tex.height()));
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        *slot = Some(make_tex(device, label, (size.0.max(ow), size.1.max(oh)), WORK_FORMAT, usage));
        true
    }

    fn bind(&self, input: Input) -> &wgpu::BindGroup {
        &self.sets[self.set].1.iter().find(|(i, _)| *i == input).expect("bind groups are made before the passes").1
    }

    /// Draws `bands` from `source` into `target`, recording into `enc`. Uniforms and tables go through
    /// `queue.write_buffer`, so they apply at this encoder's submit (submit before the next encode).
    /// With `timestamps` (set, first index), the first pass writes its start at `first` and the last pass
    /// its end at `first + 1`. A band that changes no row draws nothing.
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        source: &EdgeSource,
        bands: &[EdgeBand],
        target: &EdgeTarget,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<EncodeInfo> {
        let parts: Vec<EdgePart> =
            bands.iter().map(|b| EdgePart { band: *b, frame_rect: source.frame_rect, texel: [0, 0], origin: target.origin }).collect();
        self.encode_parts(queue, enc, source.view, source.size, &parts, target, timestamps)
    }

    /// SOFTEDGE: [`encode`](Self::encode) for bands whose pictures lie in different places of one source texture (the
    /// title bar's and the filmstrip's bands copied one under the other in one copy, so both are drawn in one set of
    /// passes, from one hand-over): each [`EdgePart`] says which frame rect its part holds, where that part starts in the
    /// source, and where the band is written (`target.origin` is not read; each part's `origin` is).
    #[expect(clippy::too_many_arguments, reason = "encode's arguments with the source split into its view and size, as the parts carry the rest")]
    pub fn encode_parts(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        source_view: &wgpu::TextureView,
        source_size: (u32, u32),
        parts: &[EdgePart],
        target: &EdgeTarget,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<EncodeInfo> {
        if parts.len() > MAX_BANDS {
            bail!("soft edge: {} bands, at most {MAX_BANDS}", parts.len());
        }
        if target.format.is_srgb() {
            bail!("soft edge: the target must be a non-sRGB view (the pass writes encoded values)");
        }
        for part in parts {
            let [_, _, sw, sh] = part.frame_rect;
            let [tx, ty] = part.texel.map(u64::from);
            if sw == 0 || sh == 0 || tx + u64::from(sw) > u64::from(source_size.0) || ty + u64::from(sh) > u64::from(source_size.1) {
                bail!("soft edge: the source's frame rect {:?} at texel {:?} does not fit its texture {:?}", part.frame_rect, part.texel, source_size);
            }
        }
        let work = self.work;
        let mut plans: Vec<Option<BandPlan>> = Vec::with_capacity(parts.len());
        for part in parts {
            let b = &part.band;
            let p = plan_with(b, &work)?;
            if p.is_some() {
                let t = [b.rect[0] as i64 - part.origin[0] as i64, b.rect[1] as i64 - part.origin[1] as i64];
                if t[0] < 0
                    || t[1] < 0
                    || t[0] + b.rect[2] as i64 > target.size.0 as i64
                    || t[1] + b.rect[3] as i64 > target.size.1 as i64
                {
                    bail!("soft edge: band {:?} lies outside the target", b.rect);
                }
            }
            plans.push(p);
        }
        let drawn: Vec<bool> = plans.iter().map(|p| p.is_some()).collect();
        if self.record {
            self.recorded.clear();
        }
        if !drawn.iter().any(|d| *d) {
            return Ok(EncodeInfo { drawn, passes: 0 });
        }
        let max_dim = self.device.limits().max_texture_dimension_2d;

        // Regions: pyramid levels (odd levels in A, even in B), the vertical and horizontal results.
        let mut a_sizes = Vec::new();
        let mut b_sizes = Vec::new();
        let mut v_sizes = Vec::new();
        let mut h_sizes = Vec::new();
        // Indices into those per (band, level).
        let mut pidx: Vec<Vec<Option<usize>>> = Vec::new();
        let mut vidx: Vec<Vec<Option<usize>>> = Vec::new();
        for p in &plans {
            let (mut pi, mut vi) = (Vec::new(), Vec::new());
            if let Some(p) = p {
                for lv in &p.levels {
                    if lv.k >= 1 {
                        let s = (span_len(lv.pcols) as u32, span_len(lv.prows) as u32);
                        let list = if lv.k % 2 == 1 { &mut a_sizes } else { &mut b_sizes };
                        list.push(s);
                        pi.push(Some(list.len() - 1));
                    } else {
                        pi.push(None);
                    }
                    if lv.has_rows() {
                        let n = span_len(lv.rows) as u32;
                        v_sizes.push((span_len(lv.vcols) as u32, n));
                        h_sizes.push((span_len(lv.hcols) as u32, n));
                        vi.push(Some(v_sizes.len() - 1));
                    } else {
                        vi.push(None);
                    }
                }
            }
            pidx.push(pi);
            vidx.push(vi);
        }
        let (a_at, a_size) = pack(&a_sizes, max_dim)?;
        let (b_at, b_size) = pack(&b_sizes, max_dim)?;
        let (v_at, v_size) = pack(&v_sizes, max_dim)?;
        let (h_at, h_size) = pack(&h_sizes, max_dim)?;
        let dev = self.device.clone();
        let mut grew = false;
        grew |= Self::ensure_atlas(&mut self.pyr_a, &dev, "falcon-soft-edge-pyr-a", a_size);
        grew |= Self::ensure_atlas(&mut self.pyr_b, &dev, "falcon-soft-edge-pyr-b", b_size);
        grew |= Self::ensure_atlas(&mut self.vatlas, &dev, "falcon-soft-edge-v", v_size);
        grew |= Self::ensure_atlas(&mut self.hatlas, &dev, "falcon-soft-edge-h", h_size);
        let size_of = |a: &Option<Atlas>| a.as_ref().map_or([1.0, 1.0], |a| [a.tex.width() as f32, a.tex.height() as f32]);
        let (pa_size, pb_size, v_tex, h_tex) = (size_of(&self.pyr_a), size_of(&self.pyr_b), size_of(&self.vatlas), size_of(&self.hatlas));

        // Tables and draws.
        let mut table: Vec<[f32; 4]> = Vec::new();
        let mut draws: Vec<DrawRaw> = Vec::new();
        // Per pass: (band index, level, draw slot, input, viewport rect in the pass's target).
        #[derive(Clone, Copy)]
        struct Dr {
            slot: u32,
            input: Input,
            rect: [u32; 4],
            pass: Pass,
        }
        let mut reduce: Vec<(usize, Dr)> = Vec::new();
        let mut vert: Vec<Dr> = Vec::new();
        let mut horiz: Vec<Dr> = Vec::new();
        let mut compose: Vec<Dr> = Vec::new();
        let mut mean_parts: Vec<Dr> = Vec::new();
        let mut mean: Vec<Dr> = Vec::new();
        for (bi, (part, p)) in parts.iter().zip(&plans).enumerate() {
            let Some(p) = p else { continue };
            let band = &part.band;
            let [sx, sy, sw, sh] = part.frame_rect;
            let (o, di, da) = band.local_map();
            let base = DrawRaw {
                map_o: [o[0] as i32, o[1] as i32, p.changed as i32, p.cols as i32],
                map_m: [di[0] as i32, di[1] as i32, da[0] as i32, da[1] as i32],
                src_r: [sx as i32, sy as i32, sw as i32, sh as i32],
                out_r: [0; 4],
                in_r: [0; 4],
                info: [0; 4],
                frame_o: [part.origin[0], part.origin[1], 0, 0],
                span: [0; 4],
                tone: [band.tone[0], band.tone[1], band.tone[2], 1.0],
                sizes: [source_size.0 as f32, source_size.1 as f32, 1.0, 1.0],
                hreg: [[0; 4]; 8],
                c2: [0.0; 4],
                c2b: [0.0; 4],
                opts: [part.texel[0] as i32, part.texel[1] as i32, i32::from(work.bspline_bilinear), 0],
                _pad: [[0; 4]; 11],
            };
            // Where level k's pyramid region is: (x0, y0, first column, first row) and its atlas size.
            let preg = |k: usize| -> ([i32; 4], [f32; 2], Input) {
                let lv = &p.levels[k];
                let idx = pidx[bi][k].expect("levels >= 1 have a pyramid region");
                let (at, size, input) = if k % 2 == 1 { (a_at[idx], pa_size, Input::PyrA) } else { (b_at[idx], pb_size, Input::PyrB) };
                ([at.0 as i32, at.1 as i32, lv.pcols.0 as i32, lv.prows.0 as i32], size, input)
            };
            // The pyramid.
            for k in 1..=p.top {
                let (out, _, _) = preg(k);
                let lv = &p.levels[k];
                let mut d = base;
                d.out_r = out;
                d.info = [k as i32, 0, 0, 0];
                d.tone[3] = (1u64 << k) as f32;
                let (input, pass) = if k == 1 {
                    (Input::None, Pass::Reduce1)
                } else {
                    let (inr, isz, input) = preg(k - 1);
                    d.in_r = inr;
                    d.sizes[2] = isz[0];
                    d.sizes[3] = isz[1];
                    (input, Pass::Reduce)
                };
                let rect = [out[0] as u32, out[1] as u32, span_len(lv.pcols) as u32, span_len(lv.prows) as u32];
                draws.push(d);
                reduce.push((k, Dr { slot: draws.len() as u32 - 1, input, rect, pass }));
            }
            // The two blur passes, and the H regions the compose pass reads.
            let mut hreg = [[0i32; 4]; 8];
            for lv in &p.levels {
                let Some(vi) = vidx[bi][lv.k] else { continue };
                let off = table.len() as i32;
                table.extend_from_slice(&lv.table);
                let n = span_len(lv.rows) as u32;
                let vat = v_at[vi];
                let hat = h_at[vi];
                let vreg = [vat.0 as i32, vat.1 as i32, lv.vcols.0 as i32, 0];
                let hr = [hat.0 as i32, hat.1 as i32, lv.hcols.0 as i32, lv.rows.0 as i32];
                hreg[lv.k] = hr;
                let mut d = base;
                d.out_r = vreg;
                d.info = [lv.k as i32, off, 0, lv.rows.0 as i32];
                d.tone[3] = (1u64 << lv.k) as f32;
                let (input, pass) = if lv.k == 0 {
                    (Input::None, Pass::Vert0)
                } else {
                    let (inr, isz, input) = preg(lv.k);
                    d.in_r = inr;
                    d.sizes[2] = isz[0];
                    d.sizes[3] = isz[1];
                    (input, Pass::Vert)
                };
                draws.push(d);
                let rect = [vat.0, vat.1, span_len(lv.vcols) as u32, n];
                vert.push(Dr { slot: draws.len() as u32 - 1, input, rect, pass });
                let mut d = base;
                d.out_r = [hat.0 as i32, hat.1 as i32, lv.hcols.0 as i32, 0];
                d.in_r = vreg;
                d.info = [lv.k as i32, off, 0, lv.rows.0 as i32];
                d.sizes[2] = v_tex[0];
                d.sizes[3] = v_tex[1];
                draws.push(d);
                let rect = [hat.0, hat.1, span_len(lv.hcols) as u32, n];
                horiz.push(Dr { slot: draws.len() as u32 - 1, input: Input::V, rect, pass: Pass::Horiz });
            }
            // Compose.
            let moff = table.len() as i32;
            table.extend_from_slice(&p.mix);
            let mut d = base;
            d.info = [0, 0, moff, 0];
            d.hreg = hreg;
            // A7 batch 2: C2 on the title bar's band (rows from the window's top: the band's `from` is the top).
            if let (Some(c), EdgeSide::Top) = (&self.c2, band.from) {
                d.c2 = [c2::CELL * c.scale, c.split_rows as f32, c2::L1, c2::S1];
                d.c2b = [c.scale, 1.0, c.cells as f32, 0.0];
            }
            d.sizes[2] = h_tex[0];
            d.sizes[3] = h_tex[1];
            draws.push(d);
            let rect = [
                (band.rect[0] as i64 - part.origin[0] as i64) as u32,
                (band.rect[1] as i64 - part.origin[1] as i64) as u32,
                band.rect[2],
                band.rect[3],
            ];
            compose.push(Dr { slot: draws.len() as u32 - 1, input: Input::H, rect, pass: Pass::Compose });
            // Mean: the partials (each a block of the footprint), then their weighted mean.
            let (inr, isz, input) = preg(p.top);
            let (block, nparts) = mean_blocks(p);
            let mut d = base;
            d.in_r = inr;
            d.span = [p.mean_rows.0 as i32, p.mean_rows.1 as i32, p.mean_cols.0 as i32, p.mean_cols.1 as i32];
            d.info = [block as i32, 0, 0, 0];
            d.tone[3] = (1u64 << p.top) as f32;
            d.sizes[2] = isz[0];
            d.sizes[3] = isz[1];
            draws.push(d);
            mean_parts.push(Dr { slot: draws.len() as u32 - 1, input, rect: [0, bi as u32, nparts, 1], pass: Pass::MeanParts });
            let mut d = base;
            d.info = [nparts as i32, bi as i32, 0, 0];
            draws.push(d);
            mean.push(Dr { slot: draws.len() as u32 - 1, input: Input::Parts, rect: [bi as u32, 0, 1, 1], pass: Pass::Mean });
        }
        if table.is_empty() {
            table.push([0.0; 4]);
        }

        // Buffers (grown when needed; a new buffer makes the bind groups stale).
        let dbytes = draws.len() as u64 * DRAW_STRIDE;
        if self.draws.size() < dbytes {
            self.draws = make_buffer(&dev, "falcon-soft-edge-draws", dbytes.next_power_of_two(), wgpu::BufferUsages::UNIFORM);
            grew = true;
        }
        // The tables: whole texture rows of ROWS_W entries (the last one padded).
        let trows = (table.len() as u32).div_ceil(ROWS_W).max(1);
        if trows > self.rows.tex.height() {
            if trows > dev.limits().max_texture_dimension_2d {
                bail!("soft edge: {} table entries, more than this device's texture holds", table.len());
            }
            self.rows = make_tex(&dev, "falcon-soft-edge-rows", (ROWS_W, trows.next_power_of_two()), ROWS_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            grew = true;
        }
        table.resize((trows * ROWS_W) as usize, [0.0; 4]);
        queue.write_buffer(&self.draws, 0, bytemuck::cast_slice(&draws));
        if self.record {
            self.recorded.extend_from_slice(bytemuck::cast_slice(&draws));
            self.recorded.extend_from_slice(bytemuck::cast_slice(&table));
            for (n, (r, sz)) in [(pa_size, a_size), (pb_size, b_size), (v_tex, v_size), (h_tex, h_size)].iter().enumerate() {
                self.recorded.extend_from_slice(&[n as u8]);
                self.recorded.extend_from_slice(bytemuck::cast_slice(&r[..]));
                self.recorded.extend_from_slice(&sz.0.to_le_bytes());
                self.recorded.extend_from_slice(&sz.1.to_le_bytes());
            }
            for d in reduce.iter().map(|(_, d)| d).chain(&vert).chain(&horiz).chain(&compose).chain(&mean_parts).chain(&mean) {
                self.recorded.extend_from_slice(bytemuck::cast_slice(&d.rect[..]));
            }
            for v in [target.size.0, target.size.1, source_size.0, source_size.1] {
                self.recorded.extend_from_slice(&v.to_le_bytes());
            }
            for part in parts {
                for v in [part.origin[0] as u32, part.origin[1] as u32, part.texel[0], part.texel[1]].into_iter().chain(part.frame_rect) {
                    self.recorded.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.rows.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(&table),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ROWS_W * 16), rows_per_image: Some(trows) },
            wgpu::Extent3d { width: ROWS_W, height: trows, depth_or_array_layers: 1 },
        );

        // Bind groups.
        if grew {
            self.sets.clear();
        }
        if let Some(i) = self.sets.iter().position(|(v, _)| v == source_view) {
            self.set = i;
        } else {
            if self.sets.len() >= self.max_sources {
                self.sets.remove(0);
            }
            let mut binds = Vec::new();
            for input in [Input::None, Input::PyrA, Input::PyrB, Input::V, Input::H, Input::Parts] {
                let view = match input {
                    Input::None => &self.dummy.view,
                    Input::PyrA => self.pyr_a.as_ref().map_or(&self.dummy.view, |a| &a.view),
                    Input::PyrB => self.pyr_b.as_ref().map_or(&self.dummy.view, |a| &a.view),
                    Input::V => self.vatlas.as_ref().map_or(&self.dummy.view, |a| &a.view),
                    Input::H => self.hatlas.as_ref().map_or(&self.dummy.view, |a| &a.view),
                    Input::Parts => &self.parts.view,
                };
                let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("falcon-soft-edge-bind"),
                    layout: &self.bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.draws,
                                offset: 0,
                                size: wgpu::BufferSize::new(DRAW_STRIDE),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.rows.view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(source_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(view) },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(self.c2.as_ref().map_or(&self.dummy.view, |c| &c.view)),
                        },
                    ],
                });
                binds.push((input, bg));
            }
            self.sets.push((source_view.clone(), binds));
            self.set = self.sets.len() - 1;
        }

        // The passes: (target view, load-clear?, draws).
        let mut seq: Vec<(wgpu::TextureView, bool, Vec<Dr>, wgpu::TextureFormat)> = Vec::new();
        let (mut a_cleared, mut b_cleared) = (false, false);
        for k in 1..=MAX_LEVEL {
            let list: Vec<Dr> = reduce.iter().filter(|(l, _)| *l == k).map(|(_, d)| *d).collect();
            if list.is_empty() {
                continue;
            }
            let (view, clear) = if k % 2 == 1 {
                let c = !a_cleared;
                a_cleared = true;
                (self.pyr_a.as_ref().expect("pyramid A").view.clone(), c)
            } else {
                let c = !b_cleared;
                b_cleared = true;
                (self.pyr_b.as_ref().expect("pyramid B").view.clone(), c)
            };
            seq.push((view, clear, list, WORK_FORMAT));
        }
        seq.push((self.vatlas.as_ref().expect("v atlas").view.clone(), true, vert, WORK_FORMAT));
        seq.push((self.hatlas.as_ref().expect("h atlas").view.clone(), true, horiz, WORK_FORMAT));
        seq.push((target.view.clone(), false, compose, target.format));
        seq.push((self.parts.view.clone(), true, mean_parts, WORK_FORMAT));
        seq.push((self.means.view.clone(), true, mean, MEAN_FORMAT));
        let last = seq.len() - 1;
        let mut passes = 0u32;
        for (n, (view, clear, list, format)) in seq.into_iter().enumerate() {
            let tw = timestamps.and_then(|(set, first)| {
                let b = (n == 0).then_some(first);
                let e = (n == last).then_some(first + 1);
                (b.is_some() || e.is_some()).then_some(wgpu::RenderPassTimestampWrites {
                    query_set: set,
                    beginning_of_pass_write_index: b,
                    end_of_pass_write_index: e,
                })
            });
            // Pipelines first (they borrow self mutably).
            let pipes: Vec<wgpu::RenderPipeline> = list.iter().map(|d| self.pipeline(d.pass, format)).collect();
            let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("falcon-soft-edge-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: tw,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            passes += 1;
            for (d, pipe) in list.iter().zip(&pipes) {
                if d.rect[2] == 0 || d.rect[3] == 0 {
                    continue;
                }
                rp.set_pipeline(pipe);
                rp.set_bind_group(0, self.bind(d.input), &[(d.slot as u64 * DRAW_STRIDE) as u32]);
                if let Some(g) = &self.gate {
                    rp.set_bind_group(1, g, &[]);
                }
                rp.set_viewport(d.rect[0] as f32, d.rect[1] as f32, d.rect[2] as f32, d.rect[3] as f32, 0.0, 1.0);
                rp.set_scissor_rect(d.rect[0], d.rect[1], d.rect[2], d.rect[3]);
                rp.draw(0..3, 0..1);
            }
        }
        Ok(EncodeInfo { drawn, passes })
    }
}

/// A3c: the grid's side band's picture, composed from the photo's own texture (no flush of the frame).
pub mod scene;
// A7 batch 2 (16 November 2026): C2, the title bar's brightness-dependent shade.
pub mod c2;
// B4 (19 November 2026): the mean colour of the part of the photo nearest each bar, for the tone.
pub mod near;

#[cfg(test)]
mod tests;

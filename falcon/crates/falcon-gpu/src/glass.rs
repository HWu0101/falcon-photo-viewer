//! Glass for the info pills and panel (trial, 12 November 2026): a self-contained GPU renderer.
//!
//! Brief: `memory_archive/rounds/2026-11-12_glass_trial/BRIEF-1.md` and its additions (frost softness
//! and TWOWAY's sigma; the frost curve). The per-point arithmetic is a port of `frost_methods.glass()`
//! and `frost_curve.glass_curve()` (`memory_archive/rounds/2026-11-11_corner_cards_sketches/`),
//! with the frost made by one of four methods ([`Frost`]). Nothing here is wired into the app yet: step 2
//! calls it from Slint's `BeforeRendering` hook.
//!
//! **Why this crate.** `falcon-native` already depends on `falcon-gpu` and both name the same `wgpu`
//! 29, so the `wgpu::Device` and `wgpu::Queue` Slint hands over in `RenderingSetup` are the types this
//! module takes. The renderer is created once on Slint's own device and writes into a texture on that
//! device; the photo texture it reads is on that device too. No texture ever crosses devices.
//!
//! **What it draws.** Each single [`GlassShape`] (a rounded rectangle in stage device pixels) gets a tile in
//! one persistent canvas texture ([`GlassRenderer::canvas_texture`], `Rgba8Unorm`,
//! `TEXTURE_BINDING | RENDER_ATTACHMENT`, the two usages Slint's import requires). The tile covers the
//! shape plus a margin for its soft shadow, and holds the finished glass with STRAIGHT alpha: Slint 1.17
//! imports a wgpu texture without `ImageFlags::PREMULTIPLIED`, so FemtoVG multiplies by alpha itself
//! (`vendor/femtovg/src/renderer/params.rs`, `tex_type`). Drawn over the stage at the tile's
//! [`GlassTile::stage_origin`], 1:1, it gives the previews' `base * (1 - cov) * (1 - sh * (1 - cov)) +
//! glass * cov`. A grouped backdrop gives each piece private measurement and frost tiles and writes
//! all the finished pieces into one straight-alpha canvas tile.
//!
//! **Allocation.** The canvas is made at [`GlassRenderer::new`]. The frost targets of a method are made
//! the first time that method is used, sized from the canvas, and kept; pipelines likewise. Bind groups
//! are rebuilt only when the photo or region texture changes. Nothing is created per frame.

use anyhow::{bail, Result};

pub mod timing;

const WGSL: &str = include_str!("glass/glass.wgsl");
/// Job 5: the gated vertex stages, appended to [`WGSL`] for the gated pipelines ([`GlassKit::prepare_gated`]).
const GATED_WGSL: &str = include_str!("glass/gated.wgsl");
// ── The look's constants (glass_previews.py, lens_dimmer.py, frost_methods.py, the brief) ─────────────
/// Lit-edge strength (`glass_previews.LIGHT_INT`).
pub const LIGHT_INT: f32 = 0.45;
/// The faint broad lit bevel, as a share of [`LIGHT_INT`] (`0.10 * gp.LIGHT_INT` in `glass()`).
pub const BROAD: f32 = 0.10;
/// Width of the lit edge band, logical px (`2.5 * S`).
pub const RIM_BAND: f32 = 2.5;
/// Width of the inner stroke, logical px (`1.0 * S`).
pub const STROKE_W: f32 = 1.0;
/// Inner stroke, white at this alpha (`glass_previews.STROKE_A`).
pub const STROKE_A: f32 = 0.14;
/// Colour fringe spread (`glass_previews.DISPERSION`).
pub const DISPERSION: f32 = 0.12;
/// `lens_dimmer.E_BRIGHT_3`: the encoded backdrop brightness at which `#f7f7f7` text keeps 3:1. The
/// Python computes it in float32 (0.562673032…); `e_bright_3_is_the_python_value` recomputes it.
pub const E_BRIGHT_3: f32 = 0.562_673_03;

/// The encoded grey on which `#f7f7f7` text keeps `ratio` to 1 (`menu_glass.enc_for`): the dim-first
/// ceiling for that contrast. `ceiling_for(3.0)` is [`E_BRIGHT_3`].
pub fn ceiling_for(ratio: f64) -> f32 {
    let lin = |e: f64| if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) };
    let enc = |l: f64| if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    enc(((lin(247.0 / 255.0) + 0.05) / ratio - 0.05).max(0.0)) as f32
}

/// The menus' material (stage 5a; the owner's choice for the menus and the floating EXIF panels, 12
/// November: "frost x2" and "dim 7", `menu_glass.py`): the frost is a true Gaussian of 2.7 logical px of
/// the dimmed picture, at every display scaling. The 7 to 1 (white text keeps 7 to 1 over the dimmed
/// picture) is the ceiling of the older Tint steps, kept on the trial card to compare; since 13 November
/// the card starts at the darkened glass, which lets [`MENU_TRANSMISSION`] of the light through instead.
pub const MENU_RATIO: f64 = 7.0;
pub const MENU_FROST_SIGMA: f32 = 2.7;
/// THE DARKENED GLASS ([`Tint::Glass`]; the owner, 13 November 2026: "it should dim every brightness,
/// using the correct curve, just like how a darkened glass does in real life", then "GLASS 40; GLASS 15"
/// from the sheets of `dim_glass.py`): the share of the light the panels' and pills' glass lets through,
/// the same at every brightness, in linear light per channel.
pub const PANEL_TRANSMISSION: f32 = 0.40;
/// The same for the menus' material (the menus, the floating and full EXIF panels, the toast, the big
/// panels, the speed popup, the lists' cards, the hover preview's frame).
pub const MENU_TRANSMISSION: f32 = 0.15;
/// LGLASS3 (26 November 2026; the owner's pick for the menus, "frost 5 px at 5 : 1"): the contrast white text keeps over
/// the menus' frosted glass (`crate::panel_glass::MENU_FROST`).
pub const MENU_FROST_RATIO: f64 = 5.0;
/// The fixed darkened glass's counterpart of [`MENU_FROST_RATIO`]. The two owner-picked fixed values are each the adaptive
/// rule's T over a reference brightness: [`PANEL_TRANSMISSION`] = Yc(3) / 0.692 and [`MENU_TRANSMISSION`] = Yc(7) /
/// 0.600 (Yc(r) = (Y(#f7f7f7) + 0.05) / r - 0.05). 5 : 1 lies midway between 3 and 7, so the reference midway, 0.646:
/// T = Yc(5) / 0.646 = 0.226.
pub const MENU_FROST_TRANSMISSION: f32 = 0.226;

/// The sRGB transfer, encoded to linear (f64; the curve `ceiling_for` uses).
fn srgb_lin(e: f64) -> f64 {
    if e <= 0.04045 {
        e / 12.92
    } else {
        ((e + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB transfer, linear to encoded (f64).
fn srgb_enc(l: f64) -> f64 {
    if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

// ── THE ADAPTIVE DARKENED GLASS (13 November 2026; the owner, shown the sheet of window sizes: "24px with no
// cap", and "adaptive for menus too; backing stays as it is") ─────────────────────────────────────────────
// Each surface takes the lightest transmission at which white text keeps its material's contrast over the
// BRIGHTEST PART under it, 24 logical px across:
//     L(p)  = relative luminance of the picture the glass reads at device pixel p (Rec.709 weights on the
//             linearised sRGB channels), what `stage()` gives before any dimming and before the scrim
//     P     = by default, the largest mean of L over a square window 24 x scale device px across inside
//             the shape (the window shrinks to fit). An explicit text line takes the brightest horizontal
//             mean on any row of that line, using the chosen logical width.
//     Yc(r) = (Yw + 0.05) / r - 0.05, Yw = the luminance of #f7f7f7
//     T     = min(1, Yc(r) / max(P, 1e-4)), no cap below: over a dark picture the glass is clear.
// r = 3 for the panels' and pills' material, 7 for the menus'. The GPU measures the target in the frame it
// draws. For opted-in surfaces the owner chose: "It eases: it darkens quickly and clears slowly."
// The renderer keeps the shown T and distance to the target per surface slot. Drawing needs no readback.

/// The contrast white text keeps over the panels' and pills' adaptive darkened glass (3 to 1).
pub const PANEL_RATIO: f64 = 3.0;
/// The adaptive window's side in logical px (the owner's "24px").
pub const ADAPT_WINDOW: f32 = 24.0;

/// A logical-pixel text line inside a shape. Horizontal windows slide along each individual row
/// of this band: averaging vertically would hide the brighter rows on a steep gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureWindow {
    pub width: f32,
    pub height: f32,
    /// Distance from the shape's top to the line's centre.
    pub center_y: f32,
}
/// A floor under P, so a black picture gives T = 1 and never a division by 0.
pub const ADAPT_P_MIN: f64 = 1e-4;

/// The luminance of the text's white, #f7f7f7 (linearised, f64).
pub fn text_white() -> f64 {
    srgb_lin(247.0 / 255.0)
}

/// `Yc(r)`: the largest luminance under the glass at which white text keeps `ratio` to 1.
pub fn text_floor(ratio: f64) -> f64 {
    (text_white() + 0.05) / ratio - 0.05
}

/// Reserve rounding headroom for text rows measured against the final 8-bit pixels. A nearest
/// UNORM8 write adds at most half a code to any channel. Each of the two possible binary16 frost
/// writes below 1 adds at most 1/4096. The steepest sRGB decoding slope is 2.4/1.055, at white.
/// The luminance weights sum to one, so the same bound holds for a coloured pixel.
fn text_window_ceiling(ceiling: f32) -> f32 {
    let output_error = (0.5 / 255.0 + 2.0 / 4096.0) * (2.4 / 1.055);
    // L and its horizontal mean can each round down; their row maximum is an existing binary16
    // value. The final T can round up. A binary16 normal rounds within 1/2048 relative.
    let u = 1.0 / 2048.0;
    (ceiling - output_error).max(0.0) * (1.0 - u) * (1.0 - u) / (1.0 + u)
}

/// `T` for a brightest part `p` at `ratio`: `min(1, Yc(r) / max(p, 1e-4))`.
pub fn adaptive_transmission(p: f64, ratio: f64) -> f64 {
    (text_floor(ratio) / p.max(ADAPT_P_MIN)).min(1.0)
}

/// The window's side in device px at a scale factor: 24 logical px, rounded to whole device px.
pub fn adapt_window(scale: f32) -> u32 {
    (ADAPT_WINDOW * scale).round().max(1.0) as u32
}

/// The block the GPU groups its window positions in (one fragment of the block pass each): a quarter of
/// the window, `max(1, round(6 x scale))` device px. A grouping of the work only: the result is the exact
/// sliding window at every whole device pixel.
pub fn adapt_block(scale: f32) -> u32 {
    (ADAPT_WINDOW / 4.0 * scale).round().max(1.0) as u32
}

// ── THE HALF-SIZE MEASURE (the glass quality's Efficient step, 5 December 2026; the exploration
// `agent_scratch/glasslite/REPORT-GLASSLITE.md`, "Same glass, less work", and its maths `gl_core.py`'s
// `measure_half=True`) ─────────────────────────────────────────────────────────────────────────────────
// With [`GlassParams::measure_half`] the five measuring passes run on a half-size picture of L: each texel of
// the measure grid is the mean of L over 2 x 2 device pixels of the shape, from its first whole pixel (an
// explicit text line takes 2 x 1, so its rows stay apart and its brightest row is still seen on its own), and
// the window is half as many texels. The grid is pinned to the shape's pixels, so a picture moving under a still
// surface changes P only by where the window can stand (every second device pixel instead of every one).

/// The measure grid's step per axis, device px a texel: 1 x 1 at full size; 2 x 2 for the half-size measure, 2 x 1
/// on an explicit text line. The shader's `mstep` is its twin.
pub fn measure_step(half: bool, text_line: bool) -> [u32; 2] {
    match (half, text_line) {
        (false, _) => [1, 1],
        (true, false) => [2, 2],
        (true, true) => [2, 1],
    }
}

/// The measure grid's size for a shape `dims` whole device pixels at `step` ([`measure_step`]): each side
/// divided and rounded down (`gl_core.py`'s `h // 2`), at least one texel where the side has a pixel. The
/// shader's `grid` is its twin; the measuring passes draw this many texels (the luminance pass) and slide the
/// window over them.
pub fn measure_grid(dims: [u32; 2], step: [u32; 2]) -> [u32; 2] {
    [0, 1].map(|i| if dims[i] == 0 { 0 } else { (dims[i] / step[i].max(1)).max(1) })
}

/// A window of `n` device px on the half-size grid: half as many texels, rounded half to even
/// (`gl_core.py`'s `int(round(win / 2))`), at least one.
pub fn half_window(n: u32) -> u32 {
    ((n as f32) / 2.0).round_ties_even().max(1.0) as u32
}

/// THE REFERENCE for the half-size measure's picture (the tests hold the GPU to it): L of `rect` (`[x, y, w, h]`
/// in `lum`, row-major, `stride` wide) averaged over blocks of `step` device px ([`measure_step`]), the grid
/// [`measure_grid`] gives; a block's pixel past the rectangle's last reads its last. Row-major, with its width and
/// height. P is then [`brightest_part`] over it with the window halved ([`half_window`]).
pub fn half_lum(lum: &[f64], stride: usize, rect: [usize; 4], step: [u32; 2]) -> (Vec<f64>, usize, usize) {
    let [x, y, w, h] = rect;
    let g = measure_grid([w as u32, h as u32], step);
    let (gw, gh) = (g[0] as usize, g[1] as usize);
    let (sx, sy) = (step[0].max(1) as usize, step[1].max(1) as usize);
    let mut out = Vec::with_capacity(gw * gh);
    for j in 0..gh {
        for i in 0..gw {
            let mut s = 0.0;
            for dy in 0..sy {
                for dx in 0..sx {
                    let px = (i * sx + dx).min(w - 1);
                    let py = (j * sy + dy).min(h - 1);
                    s += lum[(y + py) * stride + x + px];
                }
            }
            out.push(s / (sx * sy) as f64);
        }
    }
    (out, gw, gh)
}

/// The relative luminance of an encoded sRGB colour (0..1 per channel; f64).
pub fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * srgb_lin(rgb[0]) + 0.7152 * srgb_lin(rgb[1]) + 0.0722 * srgb_lin(rgb[2])
}

/// The whole device pixels a shape's rectangle covers (those whose centre lies inside it): `[x0, y0, w, h]`.
pub fn shape_pixels(s: &GlassShape) -> [i64; 4] {
    let x0 = (s.x - 0.5).ceil() as i64;
    let y0 = (s.y - 0.5).ceil() as i64;
    let x1 = (s.x + s.w - 0.5).ceil() as i64;
    let y1 = (s.y + s.h - 0.5).ceil() as i64;
    [x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)]
}

/// THE REFERENCE for P (the tests hold the GPU to it): the largest mean of `lum` (row-major, `stride` wide)
/// over a square window of `win` px, shrunk to the rectangle where it is narrower or shorter, at every whole
/// pixel position inside `rect` (`[x, y, w, h]`), by an integral image. 0 for an empty rectangle.
pub fn brightest_part(lum: &[f64], stride: usize, rect: [usize; 4], win: usize) -> f64 {
    let [x, y, w, h] = rect;
    if w == 0 || h == 0 {
        return 0.0;
    }
    let (wx, wy) = (win.min(w).max(1), win.min(h).max(1));
    // ii[(j)(w+1) + i] = the sum over the rectangle's first j rows and i columns.
    let mut ii = vec![0.0f64; (w + 1) * (h + 1)];
    for j in 0..h {
        let mut row = 0.0;
        for i in 0..w {
            row += lum[(y + j) * stride + x + i];
            ii[(j + 1) * (w + 1) + i + 1] = ii[j * (w + 1) + i + 1] + row;
        }
    }
    let at = |i: usize, j: usize| ii[j * (w + 1) + i];
    let mut best = 0.0f64;
    for j in 0..=h - wy {
        for i in 0..=w - wx {
            let s = at(i + wx, j + wy) - at(i, j + wy) - at(i + wx, j) + at(i, j);
            best = best.max(s);
        }
    }
    best / (wx * wy) as f64
}

/// The darkened glass on one encoded channel `x` (0..1), the direct formula: `enc(lin(x) * t)`, in f64.
/// The reference the shader's three pieces ([`darken_pieces`]) are held to.
pub fn darken(x: f64, t: f64) -> f64 {
    srgb_enc(srgb_lin(x) * t)
}

/// The darkened glass's three numbers for a transmission `t`, computed once in f64 and handed to the
/// shader: `[t, k, x_t]` with `k = t^(1/2.4)` and `x_t = enc(0.0031308 / t)`, the encoded value above
/// which the darkened value is on the curve's power part (the affine piece).
pub fn darken_consts(t: f32) -> [f32; 3] {
    let t = f64::from(t);
    [t as f32, t.powf(1.0 / 2.4) as f32, srgb_enc(0.0031308 / t) as f32]
}

/// The shader's form of [`darken`], exact and cheap (`darken` in glass.wgsl, per channel, f32): with `c` =
/// [`darken_consts`]`(t)`,
/// - `x >= x_t`: `k (x + 0.055) - 0.055` (the encoded curve's power part, where `lin` and `enc` cancel to
///   a straight line),
/// - `x <= 0.04045`: `x t` (both on the linear toe),
/// - between (a thin band of dark values): `12.92 t ((x + 0.055) / 1.055)^2.4`.
///
/// The pieces meet, so this is the function itself, not an approximation.
pub fn darken_pieces(x: f32, c: [f32; 3]) -> f32 {
    let [t, k, xt] = c;
    if x >= xt {
        k * (x + 0.055) - 0.055
    } else if x <= 0.04045 {
        x * t
    } else {
        12.92 * t * ((x + 0.055) / 1.055).powf(2.4)
    }
}
/// DIMMER's clamp (`lens_dimmer` row 6).
pub const TINT_MIN: f32 = 0.14;
pub const TINT_MAX: f32 = 0.45;
/// FIXED tint (`glass_previews.GLASS_TINT_A`).
pub const TINT_FIXED: f32 = 0.14;
/// `glass_previews.GLASS_TINT`, `#101010`, as encoded 0..1.
pub const GLASS_TINT: [f32; 3] = [16.0 / 255.0, 16.0 / 255.0, 16.0 / 255.0];

/// A coloured fill on the frosted glass, independent of the material's response to hover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeTint {
    /// Encoded output-space colour, each channel 0..1.
    pub rgb: [f32; 3],
    pub amount: f32,
}
/// GENTLE refraction; STRONG is `REFRACTION * STRONG_DEPTH / depth` (the first previews' total bend).
pub const REFRACTION: f32 = 0.7;
pub const STRONG_DEPTH: f32 = 22.0;
/// The rim depths the trial offers, logical px.
pub const RIM_DEPTHS: [f32; 4] = [8.0, 11.0, 13.0, 22.0];
/// Shadow (`glass_previews.SH_A, SH_BLUR, SH_DY`): 55 % black, sigma `SH_BLUR / 2` logical px, 4 down.
pub const SH_A: f32 = 0.55;
pub const SH_BLUR: f32 = 12.0;
pub const SH_DY: f32 = 4.0;
/// The shadow's y integration: midpoint samples over +-SH_SPAN sigma. Measured against the exact
/// integral for the 323 x 243 panel at 1.5x: largest error 0.25 of 255 in the shadow's alpha.
pub const SH_SPAN: f32 = 3.0;
pub const SH_STEPS: u32 = 12;
/// FIVE's diagonal offset at scale 1.5, device px (`frost_methods.f_five`, `1.6 * S / 1.5`).
pub const FIVE_OFFSET: f32 = 1.6;
/// TWOWAY's sigmas the trial offers, logical px: the previews' 1.0, then 1.33 and 1.67 taken as 4/3 and
/// 5/3 so that at 1.5x they are exactly the 2.0 and 2.5 device px of `frost_soften.py`.
pub const TWOWAY_SIGMAS: [f32; 3] = [1.0, 4.0 / 3.0, 5.0 / 3.0];
/// Linear-sampling pairs per side TWOWAY can use (49 taps, sigma up to 16 device px: the menus' frost x2,
/// 2.7 logical px, up to about 590 % display scaling; stage 5a raised it from 8).
pub const MAX_PAIRS: usize = 24;
/// Shapes per call: the WGSL's `MAX_SHAPES` (the uniform array's length, the strength row's width), so this many glass
/// surfaces at once keep the new glass (the owner, 3 December 2026: "do not give up when there's >16 glass components,
/// increase it to a impossible number like 32"). The uniform block is then 30 + 32 x 17 vec4s, 9184 bytes: inside the
/// 16384 bytes of a uniform binding every device Falcon asks for guarantees (`app_base_limits`, WebGL2's downlevel
/// limits; DX12 and Metal take 65536, Vulkan's own floor is 16384).
pub const MAX_SHAPES: usize = 32;
/// The number of stable surface slots in each renderer's ease state.
pub const EASE_SLOTS: usize = 64;
/// Empty canvas pixels between tiles.
pub const GUTTER: u32 = 2;

const FROST_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const CANVAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The adaptive glass's luminance, window means, blocks and columns: one channel, filterable (the window
/// pass reads two texels per bilinear read).
const ADAPT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// Each shape's T and P (`MAX_SHAPES` x 1).
const STRENGTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const EASE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

// ── Parameters ───────────────────────────────────────────────────────────────────────────────────────
/// How the frost is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Frost {
    /// Shrink the stage under each shape to half size (4 reads per half texel at pixel corners, each half
    /// texel the mean of a 4 x 4 device-pixel block), then one read of that at the bent point.
    Half,
    /// An exact Gaussian (sigma [`GlassParams::twoway_sigma`]), across then down; one read after.
    TwoWay,
    /// The research's single-pass 5 reads (kept to compare cost and look).
    Five,
    /// No frost: one read at the bent point.
    None,
}

impl Frost {
    pub const ALL: [Frost; 4] = [Frost::Half, Frost::TwoWay, Frost::Five, Frost::None];

    pub fn name(self) -> &'static str {
        match self {
            Frost::Half => "HALF",
            Frost::TwoWay => "TWOWAY",
            Frost::Five => "FIVE",
            Frost::None => "NONE",
        }
    }

    /// The WGSL `FROST` constant.
    fn code(self) -> u32 {
        match self {
            Frost::Half => 0,
            Frost::TwoWay => 1,
            Frost::Five => 2,
            Frost::None => 3,
        }
    }
}

/// HALF's softness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Softness {
    /// The half-size picture read once (about a true blur of sigma 1.5 device px at 1.5x).
    Normal,
    /// The half-size picture with a 3 x 3 tent over it (`frost_soften.half_soft`, about sigma 2.0).
    Soft,
}

/// The rise of the frost curve from the edge to its full strength.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurveShape {
    /// `k * k * (3 - 2k)`.
    Smooth,
    /// `k^3`: stays weak for most of the width, then rises.
    Late,
    /// `1 - (1 - k)^3`: rises quickly at the edge, levels off slowly.
    Early,
}

impl CurveShape {
    pub const ALL: [CurveShape; 3] = [CurveShape::Smooth, CurveShape::Late, CurveShape::Early];

    pub fn name(self) -> &'static str {
        match self {
            CurveShape::Smooth => "SMOOTH",
            CurveShape::Late => "LATE",
            CurveShape::Early => "EARLY",
        }
    }

    pub fn eval(self, k: f32) -> f32 {
        let k = k.clamp(0.0, 1.0);
        match self {
            CurveShape::Smooth => k * k * (3.0 - 2.0 * k),
            CurveShape::Late => k * k * k,
            CurveShape::Early => 1.0 - (1.0 - k).powi(3),
        }
    }

    /// The WGSL `CURVE` constant (0 is "no curve").
    fn code(self) -> u32 {
        match self {
            CurveShape::Smooth => 1,
            CurveShape::Late => 2,
            CurveShape::Early => 3,
        }
    }
}

/// The frost's strength by the distance `t` inside the edge (`frost_curve.with_floor`):
/// `w(t) = floor + (1 - floor) * shape(clamp(t / (width * depth), 0, 1))`, and the frosted value is
/// `mix(clear, frost, w)`. A floor of 1 is a uniform frost (no curve).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrostCurve {
    /// The strength at the very edge, 0..1.
    pub floor: f32,
    /// Where the full strength is reached, in rim depths (1.0 or 2.0 in the trial).
    pub width: f32,
    pub shape: CurveShape,
}

impl FrostCurve {
    /// Uniform frost up to the edge (the default until the owner picks).
    pub const UNIFORM: FrostCurve = FrostCurve { floor: 1.0, width: 1.0, shape: CurveShape::Smooth };
}

/// The floors and widths the trial offers (the main session's picks).
pub const CURVE_FLOORS: [f32; 6] = [1.0, 0.45, 0.30, 0.15, 0.10, 0.0];
/// The lit-edge strengths the trial offers (0.5 is the main session's pick).
pub const LIGHTS: [f32; 2] = [1.0, 0.5];
pub const CURVE_WIDTHS: [f32; 2] = [1.0, 2.0];
/// The tint's strength at the very edge, as a share of the tint the Dimmer (or FIXED) computed: 1.0 is
/// "Same" (today's glass), then 60 %, 30 % and 0 % (the main session's picks, step 2, after the owner's
/// "the dark tint seems to be a bit strong on the edges"; reference `tint_shadow.py`).
pub const TINT_FLOORS: [f32; 4] = [1.0, 0.6, 0.3, 0.0];
/// The outside shadow's strength (`SH_A`): today's 55 %, then 40 %, 28 % and 18 % (the main session's
/// picks, step 2, after the owner's "the shadows seems a bit strong too on the bright background").
pub const SHADOW_STRENGTHS: [f32; 4] = [SH_A, 0.40, 0.28, 0.18];

/// What a surface's glass does under the pointer (step 3, the trial's "Under the pointer" row), reached by
/// each shape's own hover amount ([`GlassParams::hover`], 0 = at rest, 1 = fully under the pointer, eased
/// by the app with today's hover timing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoverLook {
    /// The glass is never changed (SOLID and CALM: the panel's solid surface or its controls answer).
    None,
    /// SNAP: the tint goes to `tint` (alpha) over the whole surface, edge included.
    Snap { tint: f32 },
    /// LIFT: the glass is untouched; the inner stroke (the bright edge line) goes to `stroke` white and
    /// the outside shadow to `shadow`.
    Lift { stroke: f32, shadow: f32 },
}

/// SNAP's tint, "the dark fill": what the glass takes under the pointer, and what the big panels and the
/// opened panel's Full view wear at rest (their hover amount held at 1). 75 % until 13 November, then 45 %
/// (the owner: "the current glass for the big panels are too dark that the buttons on it like picks
/// rejects has very low contrast", chose FILL 45, and "the 75%->45% applies to all so including for example
/// the exif panel hover"). Not [`BACKING_CAP`], which stays at 75 %.
pub const SNAP_TINT: f32 = 0.45;
/// LIFT's edge line, white at this alpha, and its shadow (today's panel shadow, 55 %).
pub const LIFT_STROKE: f32 = 0.32;
pub const LIFT_SHADOW: f32 = SH_A;

/// A light UNDER one shape's glass (step 3, the selection glow the owner chose, LIGHTBOX in
/// `pill_glow.py`): a rounded rectangle with a Gaussian-soft edge, screened onto the glass colour after
/// the tint and before the lit edge, `g = 1 - (1 - g) * (1 - L)`, `L = strength x` the rectangle blurred
/// by a Gaussian of `sigma`. Only inside the shape (the glass is only drawn there). `strength` 0 = no
/// light (the default): the shape is exactly as before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlassLight {
    /// The rectangle, stage device px.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Its corner radius and the Gaussian's sigma, device px.
    pub radius: f32,
    pub sigma: f32,
    /// The light at the rectangle's middle, 0..1 (the owner's look: 0.82).
    pub strength: f32,
}

/// The selection glow's strength (`pill_glow.lights`, LIGHTBOX: `* 0.82`).
pub const LIGHT_STRENGTH: f32 = 0.82;

/// The darker patch under up to two button faces on one shape (the info panel's Flag and Reject, A/B Compare's Fit
/// and Center, the left pill's zoom button). A9 (16 November 2026), the owner's "C": a soft shoulder on brightness
/// ([`backing_shoulder`], the shader's `backing`): inside each rounded rectangle the glass colour `g` is scaled by
/// `f(m) / m`, `m` the mean of its three encoded channels (after the tint, before the lit edge). The darker tones are
/// untouched, the brighter ones bend toward a level they never reach; nothing is mixed toward the grey fill. `cap` 0 =
/// no backing (the default). (Until then the owner's "Adaptive, held back": a ceiling at `v` per pixel with a mix
/// toward the tint, which flattened the picture under the buttons.)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlassBacking {
    /// The two rectangles, stage device px: x, y, w, h.
    pub rects: [[f32; 4]; 2],
    /// The grey level each rectangle brings the glass down to.
    pub v: [f32; 2],
    /// The rectangles' corner radius, device px.
    pub radius: f32,
    pub cap: f32,
}

/// A shape's own rim (brief 4, T4, the owner's "go with THIN 4", then "use THIN 6 instead"): its bent rim's
/// depth in logical px and its refraction, in place of [`GlassParams::depth`] and
/// [`GlassParams::refraction`] for this shape alone. Only the bend changes; the frost curve, the tint's
/// easing and the sheen band keep the params' (the panels') geometry (`thin_glass.py`). `depth` 0 = the
/// params' own (the default).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapeRim {
    pub depth: f32,
    pub refraction: f32,
}

/// THIN n's refraction: the STRONG bend at the panels' 11 px rim, 0.7 x 22 / 11 = 1.4, so the edge shift
/// shrinks with the rim (15.4 x n / 11 logical px at the very edge).
pub const THIN_REFRACTION: f32 = REFRACTION * STRONG_DEPTH / 11.0;

/// The backing's strength numbers (the owner kept today's with "C"): `cap` sets how high the shoulder's level lies
/// (`v + (1 - cap) * 0.55`).
pub const BACKING_CAP: f32 = 0.75;
/// The levels under Flag and Reject (the main session's numbers from the sketch).
pub const BACKING_V: [f32; 2] = [0.18, 0.10];

/// THE BACKING'S RULE (the owner's "C", 16 November 2026), the shader's `backing` for one brightness `m` (the mean of
/// the three encoded channels): untouched up to `0.75 v`, then a smooth shoulder toward `v + (1 - cap) * 0.55`, never
/// reached, so the result rises with `m` everywhere. The glass colour is scaled by `backing_shoulder(m) / m`.
pub fn backing_shoulder(m: f32, v: f32, cap: f32) -> f32 {
    if cap <= 0.0 {
        return m;
    }
    let knee = 0.75 * v;
    let top = v + (1.0 - cap) * 0.55;
    if m <= knee {
        m
    } else {
        knee + (top - knee) * (1.0 - (-(m - knee) / (top - knee)).exp())
    }
}

/// How far the rim bends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    /// `refraction = 0.7`.
    Gentle,
    /// `refraction = 0.7 * 22 / depth`: the same total bend as the first previews at any depth.
    Strong,
}

/// How dark the tint is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// `clamp(1 - E_BRIGHT_3 / lum(frosted value at the bent point), 0.14, 0.45)`.
    Dimmer,
    /// Always 0.14.
    Fixed,
    /// Step 3, the owner's "the dim should happen earlier in the pipeline and reacts directly to the image
    /// beneath it not a fill color": every read of the stage inside the glass has its highlights
    /// compressed first ([`dim_luma`]), then the bend and the frost work on that; no fill colour at all.
    DimFirst,
    /// The same, plus the fixed 0.14 fill (eased at the edge like the others).
    DimFirstThin,
    /// The darkened glass (13 November 2026, the owner's "GLASS 40; GLASS 15"): every read of the stage
    /// inside the glass lets the material's share of the light through ([`GlassParams::transmission`]),
    /// per channel in linear light ([`darken`]), at every brightness; then the bend and the frost work on
    /// that. No fill colour, no ceiling, not eased toward the edge.
    Glass,
}

impl Tint {
    /// Whether the stage's highlights are compressed before the glass reads them (the two older steps).
    pub fn dims_first(self) -> bool {
        matches!(self, Tint::DimFirst | Tint::DimFirstThin)
    }

    /// Whether the stage is darkened as a darkened glass before the glass reads it.
    pub fn darkens(self) -> bool {
        self == Tint::Glass
    }
}

/// The highlight compression's knee, as a share of [`E_BRIGHT_3`] (the main session's 0.60).
pub const DIM_KNEE: f32 = 0.60;

/// The highlight compression on a luma `l` (`dim_first.compress`): untouched up to `knee = DIM_KNEE x
/// E_BRIGHT_3`, then `knee + (ceil - knee) (1 - exp(-(l - knee) / (ceil - knee)))`, which approaches
/// `ceil = E_BRIGHT_3` (the grey on which white text keeps 3:1) and never passes it. The shader scales
/// each pixel's colour by `dim_luma(l) / l`, so its hue stays.
pub fn dim_luma(l: f32) -> f32 {
    let ceil = E_BRIGHT_3;
    let knee = DIM_KNEE * ceil;
    if l <= knee {
        l
    } else {
        knee + (ceil - knee) * (1.0 - (-(l - knee) / (ceil - knee)).exp())
    }
}

/// One frame's ease request for a shape using adaptive glass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeEase {
    /// The surface's stable slot, less than [`EASE_SLOTS`] and unique within the draw.
    pub slot: u16,
    /// The darkening step, `1 - exp(-dt / tau_dark)` in 0..=1. Falling T darkens the glass.
    pub k_dark: f32,
    /// The clearing step, `1 - exp(-dt / tau_clear)` in 0..=1. A step of 1 snaps.
    pub k_clear: f32,
    /// Take this frame's target immediately, including on first use or when reusing a slot.
    pub snap: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct GlassParams {
    /// Device pixels per logical pixel.
    pub scale: f32,
    /// Rim depth in logical px (8, 11, 13 or 22 in the trial).
    pub depth: f32,
    pub strength: Strength,
    pub frost: Frost,
    /// HALF only.
    pub softness: Softness,
    /// TWOWAY only: the Gaussian's sigma in logical px (see [`TWOWAY_SIGMAS`]).
    pub twoway_sigma: f32,
    /// The frost's strength from the edge inward.
    pub curve: FrostCurve,
    pub tint: Tint,
    /// The colour fringe in the rim band.
    pub prism: bool,
    /// The soft shadow outside the shape.
    pub shadow: bool,
    /// The lit edge's strength: a factor on [`LIGHT_INT`] and on the inner stroke's [`STROKE_A`] (1 = as
    /// previewed, 0.5 = half).
    pub light: f32,
    /// The faint sheen across the bend band (`BROAD`); on = as previewed.
    pub sheen: bool,
    /// Draw the passes this many times per update (a stand-in for a weaker card when timing; 1 normally).
    pub repeat: u32,
    /// The tint colour, encoded 0..1 (step 2 passes the output-space token).
    pub tint_rgb: [f32; 3],
    /// The tint's strength at the very edge, as a share of the computed tint (1 = the same all the way
    /// to the edge, as before step 2). It rises to the full tint with the frost curve's geometry: its
    /// `width` and `shape`, whatever the frost's own floor ([`GlassParams::tint_strength`]).
    pub tint_floor: f32,
    /// The outside shadow's strength (alpha at its darkest; [`SH_A`] = as previewed).
    pub shadow_a: f32,
    /// Shapes that lie UNDER the scrim ([`GlassSource::scrim`]): bit `i` set = the scrim is drawn over
    /// shape `i` (the app's RAW / zoom panel, which is painted before the loading scrim), so its glass
    /// reads the stage without the scrim and is darkened once, by the scrim itself. 0 = every shape
    /// reads the scrim (step 1's behaviour).
    pub scrim_skip: u32,
    /// Step 3: what the glass does under the pointer, and how far each shape is under it (index = the
    /// shape's index, 0..1). [`HoverLook::None`] or all amounts 0 = exactly steps 1 and 2.
    pub hover_look: HoverLook,
    pub hover: [f32; MAX_SHAPES],
    /// Opacity of each piece, including its edge and shadow, on a grouped backdrop marker.
    pub fade: [f32; MAX_SHAPES],
    /// None measures the brightest 24 × 24 logical-pixel mean anywhere in the shape.
    pub windows: [Option<MeasureWindow>; MAX_SHAPES],
    /// Easing by shape index. None uses the measured transmission immediately.
    pub ease: [Option<ShapeEase>; MAX_SHAPES],
    /// Resting colour of each piece; None leaves the material's usual tint untouched.
    pub tints: [Option<ShapeTint>; MAX_SHAPES],
    /// Step 3, the selection glow: a light under shape `i`'s glass (strength 0 = none, the default).
    pub lights: [GlassLight; MAX_SHAPES],
    /// Step 3, the opened panel's button backings (cap 0 = none, the default).
    pub backings: [GlassBacking; MAX_SHAPES],
    /// Brief 4, T4: a shape's own rim (depth 0 = the params' own, the default).
    pub rims: [ShapeRim; MAX_SHAPES],
    /// Stage 5a: the dim-first ceiling (and DIMMER's limit), encoded: [`E_BRIGHT_3`] for the panels and
    /// pills, [`ceiling_for`]`(`[`MENU_RATIO`]`)` for the menus. Data, not a pipeline constant, so every
    /// material shares the pipelines.
    pub ceiling: f32,
    /// The darkened glass's share of the light ([`Tint::Glass`] only): [`PANEL_TRANSMISSION`] for the
    /// panels and pills, [`MENU_TRANSMISSION`] for the menus. Data like the ceiling (the shader's `dim`
    /// lane, [`darken_consts`]), so every material shares the pipelines. Above 0, at most 1.
    pub transmission: f32,
    /// The adaptive darkened glass ([`Tint::Glass`] only): the contrast white text keeps over the
    /// brightest part under each surface ([`PANEL_RATIO`] for the panels and pills, [`MENU_RATIO`] for the
    /// menus). The GPU measures each surface's target transmission in the frame it draws. 0 = the fixed
    /// [`transmission`](Self::transmission). Data, like the transmission: the measuring passes are the same
    /// for every ratio. 0, or at least 1.
    pub contrast: f32,
    /// The adaptive glass measures on a half-size picture (the glass quality's Efficient step; see "THE HALF-SIZE
    /// MEASURE" above): the same five passes over a quarter of the texels, with the window halved. Data like the
    /// contrast (`adapt.w`), so every material shares the pipelines. False = every device pixel, as before.
    pub measure_half: bool,
}

impl Default for GlassParams {
    fn default() -> Self {
        GlassParams {
            scale: 1.5,
            depth: 11.0,
            strength: Strength::Strong,
            frost: Frost::Half,
            softness: Softness::Normal,
            twoway_sigma: 1.0,
            curve: FrostCurve::UNIFORM,
            tint: Tint::Dimmer,
            prism: false,
            shadow: true,
            light: 1.0,
            sheen: true,
            repeat: 1,
            tint_rgb: GLASS_TINT,
            tint_floor: 1.0,
            shadow_a: SH_A,
            scrim_skip: 0,
            hover_look: HoverLook::None,
            hover: [0.0; MAX_SHAPES],
            fade: [1.0; MAX_SHAPES],
            windows: [None; MAX_SHAPES],
            ease: [None; MAX_SHAPES],
            tints: [None; MAX_SHAPES],
            lights: [GlassLight::default(); MAX_SHAPES],
            backings: [GlassBacking::default(); MAX_SHAPES],
            rims: [ShapeRim::default(); MAX_SHAPES],
            ceiling: E_BRIGHT_3,
            transmission: PANEL_TRANSMISSION,
            contrast: 0.0,
            measure_half: false,
        }
    }
}

impl GlassParams {
    pub fn refraction(&self) -> f32 {
        match self.strength {
            Strength::Gentle => REFRACTION,
            Strength::Strong => REFRACTION * STRONG_DEPTH / self.depth,
        }
    }

    /// Rim depth in device px.
    pub fn depth_device(&self) -> f32 {
        self.depth * self.scale
    }

    /// HALF's softness as it applies (always normal for other methods).
    pub fn soft(&self) -> bool {
        self.frost == Frost::Half && self.softness == Softness::Soft
    }

    /// The frost curve as it applies: none when the floor is 1 (the frost is uniform anyway) or there is
    /// no frost (clear and frost are the same read), so no second read is paid for an identical value.
    pub fn curve_shape(&self) -> Option<CurveShape> {
        if self.curve.floor >= 1.0 || self.frost == Frost::None {
            None
        } else {
            Some(self.curve.shape)
        }
    }

    /// The frost's strength at depth `t` (device px inside the edge).
    pub fn frost_strength(&self, t: f32) -> f32 {
        match self.curve_shape() {
            None => 1.0,
            Some(shape) => {
                let f = self.curve.floor.clamp(0.0, 1.0);
                f + (1.0 - f) * shape.eval(t / (self.curve.width * self.depth_device()))
            }
        }
    }

    /// The share of the computed tint kept at depth `t` (device px inside the edge) (`tint_shadow.glass`):
    /// `tint_floor + (1 - tint_floor) * shape(clamp(t / (width * depth), 0, 1))` with the frost curve's
    /// width and shape. Exactly 1 everywhere when `tint_floor` is 1, which the shader skips outright.
    pub fn tint_strength(&self, t: f32) -> f32 {
        let f = self.tint_floor.clamp(0.0, 1.0);
        if f >= 1.0 {
            return 1.0;
        }
        f + (1.0 - f) * self.curve.shape.eval(t / (self.curve.width * self.depth_device()))
    }

    /// TWOWAY's sigma in device px.
    pub fn twoway_sigma_device(&self) -> f32 {
        self.twoway_sigma * self.scale
    }

    /// Shape `i`'s SNAP and LIFT weights (the shader's `misc.z` and `misc.w`): its hover amount on the
    /// look that is chosen, 0 on the other and for [`HoverLook::None`].
    pub fn hover_weights(&self, i: usize) -> (f32, f32) {
        let h = self.hover.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        match self.hover_look {
            HoverLook::None => (0.0, 0.0),
            HoverLook::Snap { .. } => (h, 0.0),
            HoverLook::Lift { .. } => (0.0, h),
        }
    }

    /// The hover targets for the shader's `hover` lane: SNAP's tint, LIFT's stroke and shadow (0 for the
    /// looks not chosen; they are only read where their weight is above 0).
    fn hover_targets(&self) -> [f32; 4] {
        match self.hover_look {
            HoverLook::None => [0.0; 4],
            HoverLook::Snap { tint } => [tint.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            HoverLook::Lift { stroke, shadow } => [0.0, stroke.clamp(0.0, 1.0), shadow.clamp(0.0, 1.0), 0.0],
        }
    }

    /// Render pass count for one repeat, including the optional ease pass. Each draw eases at most once
    /// across its repeats, and only if it draws a shape with an ease request.
    pub fn passes(&self) -> u32 {
        kinds_for(self).len() as u32 + u32::from(self.adaptive() && self.ease.iter().any(Option::is_some))
    }

    /// Whether each surface's transmission is measured (the adaptive darkened glass).
    pub fn adaptive(&self) -> bool {
        self.tint == Tint::Glass && self.contrast > 0.0
    }
}

/// A rounded rectangle in stage device pixels (snap it to whole device pixels, as the previews do).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Corner radius, device px.
    pub radius: f32,
}

/// The zoomed detail tile drawn over part of the photo (`region-photo`, image-fit fill).
pub struct RegionTile<'a> {
    pub view: &'a wgpu::TextureView,
    /// Where it is drawn on the stage: x, y, w, h (device px).
    pub rect: [f32; 4],
}

/// What lies under the glass, as Slint draws it (GLASS-FEASIBILITY section A).
pub struct GlassSource<'a> {
    /// The photo texture (`Rgba8Unorm`, encoded values in the output space).
    pub photo: &'a wgpu::TextureView,
    /// Where the photo is drawn on the stage: x, y, w, h (device px, fractional allowed: `img-*` x scale).
    pub photo_rect: [f32; 4],
    pub region: Option<RegionTile<'a>>,
    /// The stage colour around the photo, encoded 0..1.
    pub outside: [f32; 3],
    /// A colour laid over the whole stage at an alpha (the stale-photo scrim); alpha 0 for none.
    pub scrim: [f32; 4],
}
/// Where one shape's glass ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassTile {
    /// Its rectangle in the canvas: x, y, w, h (canvas px).
    pub canvas: [u32; 4],
    /// The stage device pixel where the tile's top-left goes when drawn 1:1.
    pub stage_origin: [i32; 2],
}

// ── Shape maths (CPU mirrors of the WGSL; the tests pin them) ─────────────────────────────────────────
/// `glass_previews.sdf_round_rect`: signed distance to a rounded rectangle (centre `c`, half size `hs`).
pub fn sd_round_rect(p: [f32; 2], c: [f32; 2], hs: [f32; 2], r: f32) -> f32 {
    let qx = (p[0] - c[0]).abs() - (hs[0] - r);
    let qy = (p[1] - c[1]).abs() - (hs[1] - r);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn sign0(v: f32) -> f32 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// `glass_previews.sdf_normal`: the outward unit normal, with the Python's tie-break (`qx > qy`).
pub fn sd_normal(p: [f32; 2], c: [f32; 2], hs: [f32; 2], r: f32) -> [f32; 2] {
    let (sx, sy) = (sign0(p[0] - c[0]), sign0(p[1] - c[1]));
    let qx = (p[0] - c[0]).abs() - (hs[0] - r);
    let qy = (p[1] - c[1]).abs() - (hs[1] - r);
    let (nx, ny) = if qx > 0.0 && qy > 0.0 {
        (qx, qy)
    } else if qx > qy {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let ln = (nx * nx + ny * ny).sqrt().max(1e-6);
    [sx * nx / ln, sy * ny / ln]
}

/// Rec.709 weights on encoded values (`glass_previews.lum`).
pub fn lum(c: [f32; 3]) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// The lit edge at a point: `(highlight alpha before the clamp, stroke alpha)` for the normal's
/// `ndl = n . (-sqrt 0.5, -sqrt 0.5)`, depth `t` and bend profile `prof` (`frost_curve.glass_curve`).
/// The stroke is an area-weighted ring (`d` is the pixel centre's signed distance, device px): the share of
/// the pixel not past the line's inner side, as the shader takes it; the shape's coverage is its outer side.
pub fn lit_edge(p: &GlassParams, ndl: f32, t: f32, d: f32, prof: f32) -> (f32, f32) {
    let li = LIGHT_INT * p.light;
    let band = (1.0 - t / (RIM_BAND * p.scale)).clamp(0.0, 1.0);
    let (lit, unlit) = (ndl.max(0.0), (-ndl).max(0.0));
    let sheen = if p.sheen { BROAD * li * lit * prof } else { 0.0 };
    let spec = li * (lit * lit + 0.5 * unlit * unlit) * band + sheen;
    let inner = (0.5 - (d + STROKE_W * p.scale)).clamp(0.0, 1.0);
    let stroke = STROKE_A * p.light * (1.0 - inner);
    (spec, stroke)
}

/// The tint alpha for a frosted value of luminance `b`.
pub fn tint_alpha(tint: Tint, b: f32) -> f32 {
    match tint {
        Tint::Dimmer => (1.0 - E_BRIGHT_3 / b.max(1e-3)).clamp(TINT_MIN, TINT_MAX),
        Tint::Fixed | Tint::DimFirstThin => TINT_FIXED,
        Tint::DimFirst | Tint::Glass => 0.0,
    }
}

/// The bend at depth `t` (device px inside the edge): displacement in device px, inward.
pub fn displacement(p: &GlassParams, t: f32) -> f32 {
    let depth = p.depth_device();
    let pr = (1.0 - t / depth).clamp(0.0, 1.0);
    p.refraction() * depth * pr * pr
}

/// The canvas tile's margin around the shape, device px: the shadow's reach (3 sigma plus the drop; at 3
/// sigma the alpha is under 0.2 of 255), and never less than the frost tiles need inside it (1 + the
/// widest TWOWAY kernel's radius), so a frost tile always lies inside its canvas tile.
pub fn shadow_margin(scale: f32) -> u32 {
    let sigma = SH_BLUR / 2.0 * scale;
    // 17 = 1 + the widest kernel before stage 5a (8 pairs); `tile_margin` covers a wider one.
    ((3.0 * sigma + SH_DY * scale).ceil() as u32).max(17)
}

/// The canvas tile's margin for a TWOWAY kernel of `twoway_rows` (its radius in taps): the shadow's
/// reach, and never less than the across tile needs (1 + the radius).
pub fn tile_margin(scale: f32, twoway_rows: usize) -> u32 {
    shadow_margin(scale).max(1 + twoway_rows.min(2 * MAX_PAIRS) as u32)
}

/// FIVE's diagonal offset, device px.
pub fn five_offset(scale: f32) -> f32 {
    FIVE_OFFSET * scale / 1.5
}

/// TWOWAY's kernel radius in taps for a sigma in device px: `ceil(3 sigma)` rounded down to an even
/// number, so the taps beyond the centre form whole linear-sampling pairs. That is `f_twoway`'s 9 taps
/// at sigma 1.5 (it drops `gauss`'s 11th, weight 0.4 %) and `frost_soften.gauss`'s 13 and 17 taps at
/// 2.0 and 2.5. At least one pair.
pub fn twoway_radius(sigma_device: f32) -> usize {
    let r = (3.0 * sigma_device as f64 - 1e-6).ceil().max(2.0) as usize;
    r / 2 * 2
}

/// TWOWAY's normalised kernel, taps 0..=radius (symmetric), normalised over the taps kept, as both
/// Python functions do.
pub fn twoway_kernel(sigma_device: f32) -> Vec<f32> {
    let r = twoway_radius(sigma_device);
    let s = sigma_device as f64;
    let k: Vec<f64> = (0..=r).map(|i| (-((i * i) as f64) / (2.0 * s * s)).exp()).collect();
    let total = k[0] + 2.0 * k[1..].iter().sum::<f64>();
    k.iter().map(|v| (v / total) as f32).collect()
}

/// TWOWAY as linear-sampling reads: `(centre weight, [(pair weight, pair offset)])`, one pair per two
/// taps (i, i+1). A read at the pair's offset returns the two taps' weighted mean whenever it lands
/// between two pixel centres. Reads per pass: 1 + 2 x pairs (5, 7, 9 at sigma 1.5, 2.0, 2.5).
pub fn twoway_pairs(sigma_device: f32) -> (f32, Vec<(f32, f32)>) {
    let k = twoway_kernel(sigma_device);
    let pairs = (1..k.len())
        .step_by(2)
        .map(|i| {
            let w = k[i] + k[i + 1];
            (w, (i as f32 * k[i] + (i + 1) as f32 * k[i + 1]) / w)
        })
        .collect();
    (k[0], pairs)
}

/// The number of device pixels the glass covers (`cov > 0` at the pixel centre), for the timing log.
pub fn glass_pixels(shapes: &[GlassShape]) -> u64 {
    let mut n = 0u64;
    for s in shapes {
        let c = [s.x + s.w / 2.0, s.y + s.h / 2.0];
        let hs = [s.w / 2.0, s.h / 2.0];
        for y in (s.y - 1.0).floor() as i64..(s.y + s.h + 1.0).ceil() as i64 {
            for x in (s.x - 1.0).floor() as i64..(s.x + s.w + 1.0).ceil() as i64 {
                let d = sd_round_rect([x as f32 + 0.5, y as f32 + 0.5], c, hs, s.radius);
                if 0.5 - d > 0.0 {
                    n += 1;
                }
            }
        }
    }
    n
}

// ── Layout: where each shape's tiles go ──────────────────────────────────────────────────────────────
/// One shape's tiles. Every frost tile lies inside the stage area of the shape's canvas tile, and sits
/// at the same place in its own atlas as in the canvas (halved for the half atlas), so frost atlases
/// sized from the canvas always fit and never overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeLayout {
    /// Canvas tile, canvas px, and its stage origin.
    pub canvas: [u32; 4],
    pub canvas_org: [i32; 2],
    /// HALF tile in the half atlas (half texels) and its stage origin (on the half grid, see
    /// [`half_grid`]). The tent tile (HALF SOFT) is the same rectangle inset by one texel.
    pub half: [u32; 4],
    pub half_org: [f32; 2],
    /// TWOWAY across tile and down tile (full-size atlases) and their stage origins.
    pub htile: [u32; 4],
    pub h_org: [i32; 2],
    pub vtile: [u32; 4],
    pub v_org: [i32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub enum LayoutError {
    TooManyShapes(usize),
    /// The canvas is too small; `needed` is the size the same packing would need at this width.
    CanvasTooSmall { needed: (u32, u32) },
    /// TWOWAY's kernel needs more pairs than [`MAX_PAIRS`].
    FrostTooWide(usize),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutError::TooManyShapes(n) => write!(f, "{n} glass shapes (at most {MAX_SHAPES})"),
            LayoutError::CanvasTooSmall { needed } => {
                write!(f, "glass canvas too small: needs {} x {}", needed.0, needed.1)
            }
            LayoutError::FrostTooWide(n) => write!(f, "the frost needs {n} pairs (at most {MAX_PAIRS})"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// The half grid's start on the stage, along one axis: half texel k of a tile starting at `org` has its
/// centre at `org + 2k + 1`. The grid is anchored to the photo's position (`anchor` = photo x or y), so
/// a pan moves the frost with the photo instead of re-sampling it on a fixed grid. Returns the tile's
/// stage start and its size in half texels, covering `[lo - 4, hi + 4]`: 2 device px for the glass's
/// bilinear read near the edge, and one more half texel for HALF SOFT's tent.
pub fn half_grid(lo: f32, hi: f32, anchor: f32) -> (f32, u32) {
    let a = anchor.rem_euclid(2.0);
    let start = a + 2.0 * ((lo - 4.0 - a) / 2.0).floor();
    let end = a + 2.0 * ((hi + 4.0 - a) / 2.0).ceil();
    (start, ((end - start) / 2.0).round() as u32)
}

/// Lays the shapes out in a canvas of `canvas` px: one tile per shape (shape + shadow margin), packed
/// left to right in rows, in the given order. `twoway_rows` is the TWOWAY kernel's radius (the across
/// tile's extra rows above and below).
pub fn layout(
    shapes: &[GlassShape],
    scale: f32,
    anchor: [f32; 2],
    canvas: (u32, u32),
    twoway_rows: usize,
) -> std::result::Result<Vec<ShapeLayout>, LayoutError> {
    if shapes.len() > MAX_SHAPES {
        return Err(LayoutError::TooManyShapes(shapes.len()));
    }
    let m = tile_margin(scale, twoway_rows) as f32;
    let mut out = Vec::with_capacity(shapes.len());
    let (mut cx, mut cy, mut row_h) = (0u32, 0u32, 0u32);
    let (mut need_w, mut need_h) = (0u32, 0u32);
    let mut fits = true;
    for s in shapes {
        let org = [(s.x - m).floor() as i32, (s.y - m).floor() as i32];
        let tw = ((s.x + s.w + m).ceil() as i32 - org[0]) as u32;
        let th = ((s.y + s.h + m).ceil() as i32 - org[1]) as u32;
        if cx > 0 && cx + tw > canvas.0 {
            cy += row_h + GUTTER;
            cx = 0;
            row_h = 0;
        }
        let (tx, ty) = (cx, cy);
        cx += tw + GUTTER;
        row_h = row_h.max(th);
        need_w = need_w.max(tx + tw);
        need_h = need_h.max(ty + th);
        if tx + tw > canvas.0 || ty + th > canvas.1 {
            fits = false;
        }
        out.push(place(s, scale, anchor, [tx, ty], twoway_rows));
    }
    if fits {
        Ok(out)
    } else {
        Err(LayoutError::CanvasTooSmall { needed: (need_w, need_h) })
    }
}

/// One shape's tiles with its canvas tile at `at` (canvas px). [`layout`] packs with it; the
/// backdrop-fed glass uses it for the caller's canvas tile, which can enclose a whole group.
pub fn place(s: &GlassShape, scale: f32, anchor: [f32; 2], at: [u32; 2], twoway_rows: usize) -> ShapeLayout {
    let m = tile_margin(scale, twoway_rows) as f32;
    let rows = twoway_rows.min(2 * MAX_PAIRS) as i32;
    let org = [(s.x - m).floor() as i32, (s.y - m).floor() as i32];
    let tw = ((s.x + s.w + m).ceil() as i32 - org[0]) as u32;
    let th = ((s.y + s.h + m).ceil() as i32 - org[1]) as u32;
    let (tx, ty) = (at[0], at[1]);
    // TWOWAY: the down tile covers the shape's pixels plus one (the bilinear read at the bent point),
    // the across tile adds the kernel's rows above and below.
    let v_org = [s.x.floor() as i32 - 1, s.y.floor() as i32 - 1];
    let vw = ((s.x + s.w).ceil() as i32 + 1 - v_org[0]) as u32;
    let vh = ((s.y + s.h).ceil() as i32 + 1 - v_org[1]) as u32;
    let h_org = [v_org[0], v_org[1] - rows];
    let place = |o: [i32; 2]| [tx + (o[0] - org[0]) as u32, ty + (o[1] - org[1]) as u32];
    let vp = place(v_org);
    let hp = place(h_org);
    // HALF: the tile's canvas-space start, halved.
    let (hx0, hw) = half_grid(s.x, s.x + s.w, anchor[0]);
    let (hy0, hh) = half_grid(s.y, s.y + s.h, anchor[1]);
    let half_pos = [
        ((tx as f32 + (hx0 - org[0] as f32)) / 2.0).floor() as u32,
        ((ty as f32 + (hy0 - org[1] as f32)) / 2.0).floor() as u32,
    ];
    ShapeLayout {
        canvas: [tx, ty, tw, th],
        canvas_org: org,
        half: [half_pos[0], half_pos[1], hw, hh],
        half_org: [hx0, hy0],
        htile: [hp[0], hp[1], vw, vh + 2 * rows as u32],
        h_org,
        vtile: [vp[0], vp[1], vw, vh],
        v_org,
    }
}

/// The canvas size the packing needs for these shapes at this width (use the largest sizes the shapes
/// take, so the canvas never has to grow). The canvas layout does not depend on the frost settings.
pub fn canvas_size_for(shapes: &[GlassShape], scale: f32, width: u32) -> (u32, u32) {
    match layout(shapes, scale, [0.0, 0.0], (width, u32::MAX / 2), 0) {
        Ok(l) => l.iter().fold((0, 0), |(w, h), t| (w.max(t.canvas[0] + t.canvas[2]), h.max(t.canvas[1] + t.canvas[3]))),
        Err(LayoutError::CanvasTooSmall { needed }) => needed,
        Err(LayoutError::TooManyShapes(_) | LayoutError::FrostTooWide(_)) => (0, 0),
    }
}

/// The half atlas's size for a canvas (the tent atlas is the same size).
pub fn half_atlas_size(canvas: (u32, u32)) -> (u32, u32) {
    (canvas.0.div_ceil(2) + 1, canvas.1.div_ceil(2) + 1)
}

// ── Uniform packing (mirrors `Globals`, `Shape` and `Uniforms` in glass.wgsl; every member is a vec4) ─
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GlobalsRaw {
    pub photo_rect: [f32; 4],
    pub region_rect: [f32; 4],
    pub outside: [f32; 4],
    pub scrim: [f32; 4],
    pub tint: [f32; 4],
    pub look: [f32; 4],
    pub frost_k: [f32; 4],
    pub taps: [f32; 8],
    pub weights: [f32; 8],
    pub shadow: [f32; 4],
    pub sizes: [f32; 4],
    pub sizes2: [f32; 4],
    pub extra: [f32; 4],
    /// Step 3: the hover targets (x SNAP tint, y LIFT stroke, z LIFT shadow), read only where a shape's
    /// weight (`misc.z` / `misc.w`) is above 0.
    pub hover: [f32; 4],
    /// Stage 5a: TWOWAY's pairs 8 to 23 (offsets, then weights).
    pub taps_hi: [f32; MAX_PAIRS - 8],
    pub weights_hi: [f32; MAX_PAIRS - 8],
    /// Stage 5a: x the dim-first ceiling, y 1 = the picture is a copy of the frame (the backdrop:
    /// `photo` is that copy and `region_rect` the part copied), 0 = the stage model.
    pub mat: [f32; 4],
    /// The darkened glass ([`Tint::Glass`]): x the transmission t, y k = t^(1/2.4), z x_t (encoded), as
    /// [`darken_consts`] gives them; read only while `hover.w` is 2. w: the adaptive glass's `Yc(r)`
    /// ([`text_floor`]); 0 = the fixed transmission in xyz.
    pub dim: [f32; 4],
    /// The adaptive glass: x the window (device px), y the block (device px), z the ceiling
    /// allowing for display rounding when a shape requests a text line.
    pub adapt: [f32; 4],
    /// The adaptive glass's small targets: xy the block atlas's size, zw the column target's.
    pub adapt2: [f32; 4],
    /// The grouped marker's destination tile (canvas px) and top-left on the frame.
    pub group_tile: [f32; 4],
    pub group_origin: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ShapeRaw {
    pub geo: [f32; 4],
    pub misc: [f32; 4],
    pub canvas: [f32; 4],
    pub org: [f32; 4],
    pub half: [f32; 4],
    pub htile: [f32; 4],
    pub vtile: [f32; 4],
    pub hv_org: [f32; 4],
    /// Step 3, the selection glow: the light's centre and half size (device px), then its radius, sigma
    /// and strength (strength 0 = no light, read nowhere).
    pub light: [f32; 4],
    pub light2: [f32; 4],
    /// Step 3, the button backings: each rectangle's centre and half size (device px), then the two
    /// levels, the corner radius and the cap (cap 0 = no backing, read nowhere).
    pub back_a: [f32; 4],
    pub back_b: [f32; 4],
    pub back_k: [f32; 4],
    /// Brief 4, T4: x the shape's own rim depth (device px), y its refraction; x 0 = the globals'.
    pub rim: [f32; 4],
    /// The adaptive glass: the whole device pixels the shape covers ([`shape_pixels`]): x0, y0, w, h.
    pub meas: [f32; 4],
    /// The adaptive glass: xy where pixel (x0, y0) sits in the luminance and window atlases, zw where the
    /// shape's first block sits in the block atlas.
    pub mtile: [f32; 4],
    pub tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct UniformsRaw {
    pub g: GlobalsRaw,
    pub shapes: [ShapeRaw; MAX_SHAPES],
}

fn f4(v: [u32; 4]) -> [f32; 4] {
    [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]
}

pub(crate) fn pack(
    src_photo_rect: [f32; 4],
    region_rect: Option<[f32; 4]>,
    outside: [f32; 3],
    scrim: [f32; 4],
    shapes: &[GlassShape],
    lay: &[ShapeLayout],
    p: &GlassParams,
    canvas: (u32, u32),
) -> UniformsRaw {
    let half = half_atlas_size(canvas);
    let (w0, pairs) = twoway_pairs(p.twoway_sigma_device());
    let mut taps = [0.0; 8];
    let mut weights = [0.0; 8];
    let mut taps_hi = [0.0; MAX_PAIRS - 8];
    let mut weights_hi = [0.0; MAX_PAIRS - 8];
    for (i, (w, o)) in pairs.iter().take(MAX_PAIRS).enumerate() {
        if i < 8 {
            taps[i] = *o;
            weights[i] = *w;
        } else {
            taps_hi[i - 8] = *o;
            weights_hi[i - 8] = *w;
        }
    }
    let g = GlobalsRaw {
        photo_rect: src_photo_rect,
        region_rect: region_rect.unwrap_or([0.0; 4]),
        outside: [outside[0], outside[1], outside[2], if region_rect.is_some() { 1.0 } else { 0.0 }],
        scrim,
        // tint.w: 1 DIMMER, 0 the fixed 14 % (FIXED and DIM FIRST, THIN TINT), 2 no fill (DIM FIRST and
        // the darkened glass).
        tint: [
            p.tint_rgb[0],
            p.tint_rgb[1],
            p.tint_rgb[2],
            match p.tint {
                Tint::Dimmer => 1.0,
                Tint::DimFirst | Tint::Glass => 2.0,
                Tint::Fixed | Tint::DimFirstThin => 0.0,
            },
        ],
        look: [p.depth_device(), p.refraction(), p.scale, if p.shadow { 1.0 } else { 0.0 }],
        frost_k: [five_offset(p.scale), w0, pairs.len().min(MAX_PAIRS) as f32, if p.sheen { 1.0 } else { 0.0 }],
        taps,
        weights,
        // shadow.w and sizes2.zw were free; step 2's tint-at-the-edge rides in them so the uniform
        // layout (and step 1's layout test) stays as it was. shadow.w = 1 - tint floor (0 = the tint
        // is the same up to the edge, the shader's skip), sizes2.z = the frost curve's shape code,
        // sizes2.w = its width in device px.
        shadow: [SH_BLUR / 2.0 * p.scale, SH_DY * p.scale, p.shadow_a.clamp(0.0, 1.0), 1.0 - p.tint_floor.clamp(0.0, 1.0)],
        sizes: [canvas.0 as f32, canvas.1 as f32, half.0 as f32, half.1 as f32],
        sizes2: [canvas.0 as f32, canvas.1 as f32, p.curve.shape.code() as f32, p.curve.width * p.depth_device()],
        extra: [shapes.len() as f32, p.curve.floor.clamp(0.0, 1.0), p.curve.width * p.depth_device(), p.light.max(0.0)],
        hover: {
            // hover.w was free: 1 = the stage's highlights are compressed before the glass reads them (dim
            // first), 2 = the stage is darkened as a darkened glass (`dim`), 0 = neither.
            let mut h = p.hover_targets();
            h[3] = if p.tint.darkens() {
                2.0
            } else if p.tint.dims_first() {
                1.0
            } else {
                0.0
            };
            h
        },
        taps_hi,
        weights_hi,
        mat: [p.ceiling, 0.0, 0.0, 0.0],
        dim: {
            let [t, k, xt] = darken_consts(p.transmission);
            [t, k, xt, if p.adaptive() { text_floor(f64::from(p.contrast)) as f32 } else { 0.0 }]
        },
        // Set by `pack_adapt` for the adaptive glass.
        adapt: [0.0; 4],
        adapt2: [0.0; 4],
        group_tile: [0.0; 4],
        group_origin: [0.0; 4],
    };
    let mut raw = UniformsRaw { g, shapes: [ShapeRaw::default(); MAX_SHAPES] };
    for (i, (s, l)) in shapes.iter().zip(lay).enumerate() {
        // misc.zw were free: step 3's SNAP and LIFT weights (0 = the shape as before).
        let (snap, lift) = p.hover_weights(i);
        raw.shapes[i] = ShapeRaw {
            geo: [s.x + s.w / 2.0, s.y + s.h / 2.0, s.w / 2.0, s.h / 2.0],
            misc: [s.radius, if p.scrim_skip >> i & 1 == 1 { 1.0 } else { 0.0 }, snap, lift],
            canvas: f4(l.canvas),
            org: [l.canvas_org[0] as f32, l.canvas_org[1] as f32, l.half_org[0], l.half_org[1]],
            half: f4(l.half),
            htile: f4(l.htile),
            vtile: f4(l.vtile),
            hv_org: [l.h_org[0] as f32, l.h_org[1] as f32, l.v_org[0] as f32, l.v_org[1] as f32],
            light: {
                let g = p.lights[i];
                [g.x + g.w / 2.0, g.y + g.h / 2.0, g.w / 2.0, g.h / 2.0]
            },
            light2: {
                let g = p.lights[i];
                let on = g.strength > 0.0 && g.w > 0.0 && g.h > 0.0;
                let r = g.radius.clamp(0.0, (g.w / 2.0).min(g.h / 2.0).max(0.0));
                [r, g.sigma.max(0.01), if on { g.strength.min(1.0) } else { 0.0 }, 0.0]
            },
            back_a: {
                let b = p.backings[i].rects[0];
                [b[0] + b[2] / 2.0, b[1] + b[3] / 2.0, b[2] / 2.0, b[3] / 2.0]
            },
            back_b: {
                let b = p.backings[i].rects[1];
                [b[0] + b[2] / 2.0, b[1] + b[3] / 2.0, b[2] / 2.0, b[3] / 2.0]
            },
            back_k: {
                let b = p.backings[i];
                [b.v[0], b.v[1], b.radius.max(0.0), b.cap.clamp(0.0, 1.0)]
            },
            rim: {
                let r = p.rims[i];
                if r.depth > 0.0 { [r.depth * p.scale, r.refraction, 0.0, 0.0] } else { [0.0; 4] }
            },
            // Set by `pack_adapt` for the adaptive glass.
            meas: [0.0; 4],
            mtile: [0.0; 4],
            tint: p.tints[i].map_or([0.0; 4], |t| [t.rgb[0], t.rgb[1], t.rgb[2], t.amount.clamp(0.0, 1.0)]),
        };
    }
    raw
}

/// The adaptive glass's lanes (after [`pack`]): the window and block, the small targets' sizes, and each
/// shape's pixels and where they sit in the atlases. `at` = where each shape's canvas tile starts in the
/// atlases (the canvas position for scene-fed glass, origin for single backdrop shapes, a private
/// packed position for each piece in a grouped backdrop).
fn pack_adapt(raw: &mut UniformsRaw, shapes: &[GlassShape], lay: &[ShapeLayout], at: &[[u32; 2]], p: &GlassParams, a: &AdaptSizes) {
    // The window in texels of the measure grid, and whether that grid is the half-size one (`adapt.w`, the shader's
    // `mstep` and `grid`). The block groups the grid's positions, whatever their size.
    let texels = |n: u32| if p.measure_half { half_window(n) } else { n };
    raw.g.adapt = [texels(adapt_window(p.scale)) as f32, a.block as f32, 0.0, if p.measure_half { 1.0 } else { 0.0 }];
    raw.g.adapt2 = [a.blocks.0 as f32, a.blocks.1 as f32, a.cols.0 as f32, a.cols.1 as f32];
    for (i, ((s, l), at)) in shapes.iter().zip(lay).zip(at).enumerate() {
        let mut px = shape_pixels(s);
        if let Some(window) = p.windows[i].filter(|w| w.width > 0.0 && w.height > 0.0 && w.center_y.is_finite()) {
            // Match the same pixel-centre convention as shape_pixels; keep at least one row
            // for a subpixel line on a nonempty shape. A line outside is clamped to the shape.
            if px[3] > 0 {
                let center = s.y + window.center_y * p.scale;
                let half = window.height * p.scale * 0.5;
                let end = px[1] + px[3];
                let y0 = ((center - half - 0.5).ceil() as i64).clamp(px[1], end - 1);
                let y1 = ((center + half - 0.5).ceil() as i64).clamp(y0 + 1, end);
                px[1] = y0;
                px[3] = y1 - y0;
            }
            raw.shapes[i].rim[3] = texels((window.width * p.scale).round().max(1.0) as u32) as f32;
            raw.g.adapt[2] = text_window_ceiling(raw.g.dim[3]);
        }
        // Pixel (x0, y0) in the atlases: its place in the canvas tile, from where that tile starts.
        let lx = (i64::from(at[0]) + px[0] - i64::from(l.canvas_org[0])).max(0) as u32;
        let ly = (i64::from(at[1]) + px[1] - i64::from(l.canvas_org[1])).max(0) as u32;
        raw.shapes[i].meas = [px[0] as f32, px[1] as f32, px[2] as f32, px[3] as f32];
        raw.shapes[i].mtile = [lx as f32, ly as f32, (lx / a.block) as f32, (ly / a.block) as f32];
    }
}

/// The adaptive glass's target sizes for an atlas (see [`GlassRenderer`]'s adaptive passes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AdaptSizes {
    block: u32,
    /// The block atlas: a shape's blocks start at its atlas position divided by the block, so the block
    /// tiles never overlap while the canvas tiles' margins are at least half a block (they are 17 px or
    /// more: a block of up to 35 px).
    blocks: (u32, u32),
    /// One row per shape, one texel per block column.
    cols: (u32, u32),
}

impl AdaptSizes {
    fn for_atlas(atlas: (u32, u32), scale: f32) -> AdaptSizes {
        let block = adapt_block(scale);
        let blocks = (atlas.0.div_ceil(block) + 1, atlas.1.div_ceil(block) + 1);
        AdaptSizes { block, blocks, cols: (blocks.0, MAX_SHAPES as u32) }
    }
}

/// The glass pipeline's variant: method, HALF softness (a different `aux`, same shader), frost curve
/// (as it applies) and fringe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GlassKey {
    frost: Frost,
    soft: bool,
    curve: Option<CurveShape>,
    prism: bool,
}

/// The pipeline constants: one source for every look constant the WGSL uses.
fn constants(k: GlassKey) -> Vec<(&'static str, f64)> {
    let b = |v: bool| if v { 1.0 } else { 0.0 };
    vec![
        ("FROST", k.frost.code() as f64),
        ("CURVE", k.curve.map_or(0, |c| c.code()) as f64),
        ("PRISM", b(k.prism)),
        ("LIGHT_INT", LIGHT_INT as f64),
        ("BROAD", BROAD as f64),
        ("RIM_BAND", RIM_BAND as f64),
        ("STROKE_W", STROKE_W as f64),
        ("STROKE_A", STROKE_A as f64),
        ("DISPERSION", DISPERSION as f64),
        ("TINT_MIN", TINT_MIN as f64),
        ("TINT_MAX", TINT_MAX as f64),
        ("TINT_FIXED", TINT_FIXED as f64),
        ("SH_SPAN", SH_SPAN as f64),
        ("SH_STEPS", SH_STEPS as f64),
    ]
}

// ── The renderer ─────────────────────────────────────────────────────────────────────────────────────
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassKind {
    /// The adaptive glass's measuring passes: the luminance of every pixel under each shape, its means over
    /// the window's width, the brightest window of each block of positions, the brightest of each block
    /// column, and each shape's P and T.
    Lum,
    HSum,
    VBlock,
    Cols,
    Strength,
    Half,
    Tent,
    Across,
    Down,
    Glass(GlassKey),
    Group(GlassKey),
}

/// Which frost target a bind group's `aux` holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindKind {
    /// aux = the 1 x 1 dummy (prepasses that read the stage; FIVE and NONE glass).
    Stage,
    /// aux = half (the tent pass; HALF normal glass).
    Half,
    /// aux = tent (HALF SOFT glass).
    Tent,
    /// aux = across (the down pass).
    Across,
    /// aux = down (TWOWAY glass).
    Down,
    /// The adaptive passes: aux = the luminance (the window-width pass), the window-width means (the
    /// block pass), the blocks (the column pass), the columns (the strength pass, whose `strength` is the
    /// dummy: it writes the strength target).
    Lum,
    HSum,
    Blocks,
    Cols,
}

struct Target {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
}

/// The adaptive glass's targets, sized from the atlas and the block (see the passes in glass.wgsl).
struct AdaptTargets {
    sizes: AdaptSizes,
    /// L of every pixel under each shape (atlas size).
    lum: Target,
    /// The mean of L over the window's width from each position (atlas size).
    hsum: Target,
    /// The brightest window of each block of positions.
    blocks: Target,
    /// The brightest block of each block column, one row per shape.
    cols: Target,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct EaseRaw {
    /// Slot + 1 (0 means no request), darkening step, clearing step, snap flag.
    requests: [[f32; 4]; MAX_SHAPES],
    gated: [u32; 4],
}

impl EaseRaw {
    fn for_draw(p: &GlassParams, count: usize, gated: bool) -> Result<Option<Self>> {
        if !p.adaptive() {
            return Ok(None);
        }
        let mut raw = Self { requests: [[0.0; 4]; MAX_SHAPES], gated: [u32::from(gated), 0, 0, 0] };
        let mut used = [false; EASE_SLOTS];
        for (i, request) in p.ease.iter().take(count).enumerate() {
            if let Some(e) = request {
                let slot = usize::from(e.slot);
                if slot >= EASE_SLOTS || used[slot] || !(0.0..=1.0).contains(&e.k_dark) || !(0.0..=1.0).contains(&e.k_clear) {
                    bail!("invalid glass ease request for shape {i}: {e:?}");
                }
                used[slot] = true;
                raw.requests[i] = [f32::from(e.slot + 1), e.k_dark, e.k_clear, u32::from(e.snap) as f32];
            }
        }
        Ok(used.into_iter().any(|on| on).then_some(raw))
    }
}

struct EasePipeline {
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// Renderer-owned rows. The two per-slot textures outlive the canvas and the adaptive atlases.
struct EaseRows {
    state: wgpu::Texture,
    resid: wgpu::Texture,
    next: [(wgpu::Texture, wgpu::TextureView); 3],
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    ungated: wgpu::BindGroup,
}

impl EaseRows {
    fn new(kit: &GlassKit, strength: &wgpu::TextureView, dummy: &wgpu::TextureView) -> Self {
        let device = kit.device();
        let kept = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let scratch = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let state = make_row(device, "falcon-glass-ease-state", EASE_SLOTS, EASE_FORMAT, kept);
        let resid = make_row(device, "falcon-glass-ease-resid", EASE_SLOTS, EASE_FORMAT, kept);
        let next = [
            ("falcon-glass-ease-next-strength", STRENGTH_FORMAT),
            ("falcon-glass-ease-next-state", EASE_FORMAT),
            ("falcon-glass-ease-next-resid", EASE_FORMAT),
        ].map(|(label, format)| {
            let tex = make_row(device, label, MAX_SHAPES, format, scratch);
            let view = tex.create_view(&Default::default());
            (tex, view)
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-glass-ease-uniforms"),
            size: std::mem::size_of::<EaseRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-glass-ease-bind"),
            layout: &kit.ease_pipeline().bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(strength) },
                wgpu::BindGroupEntry { binding: 6, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&state.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&resid.create_view(&Default::default())) },
            ],
        });
        let ungated = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-glass-ease-ungated"),
            layout: kit.gate_layout(),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(dummy) }],
        });
        Self { state, resid, next, uniform, bind, ungated }
    }
}

/// The compiled half of the glass, shared by every renderer on one device (stage 5a): the shader, the
/// layouts, the sampler and the pipelines. A pipeline differs only by the frost method, HALF's softness,
/// the frost curve's shape and the fringe; everything else (the dim-first ceiling, the darkened glass's
/// transmission, the material's sigma, a shape's rim) is data in the uniforms, so the panels' glass, the
/// menus' and A/B Compare's share these. Built once per device; [`GlassKit::prepare`] compiles a material's pipelines ahead of their
/// first use (the moment the glass turns on, never a menu's first frame).
pub struct GlassKit {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: std::cell::RefCell<Vec<(PassKind, wgpu::RenderPipeline)>>,
    ease: std::cell::OnceCell<EasePipeline>,
    /// Job 5 (18 November 2026): the layout of the gate (`crate::panel_glass::Gate`), made at its first use; the gated
    /// pipelines' module and layout (made at the first gated pipeline) and the gated pipelines.
    gate: std::cell::OnceCell<wgpu::BindGroupLayout>,
    gated: std::cell::OnceCell<(wgpu::ShaderModule, wgpu::PipelineLayout)>,
    gated_pipelines: std::cell::RefCell<Vec<(PassKind, wgpu::RenderPipeline)>>,
}

impl GlassKit {
    pub fn new(device: &wgpu::Device) -> std::rc::Rc<GlassKit> {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("falcon-glass"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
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
            label: Some("falcon-glass-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<UniformsRaw>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(2),
                tex(3),
                tex(4),
                tex(5),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-glass-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-glass-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        std::rc::Rc::new(GlassKit {
            device: device.clone(),
            module,
            bgl,
            layout,
            sampler,
            pipelines: std::cell::RefCell::new(Vec::new()),
            ease: std::cell::OnceCell::new(),
            gate: std::cell::OnceCell::new(),
            gated: std::cell::OnceCell::new(),
            gated_pipelines: std::cell::RefCell::new(Vec::new()),
        })
    }

    /// Job 5 (18 November 2026): THE GATE'S LAYOUT, group 1 of every gated pipeline on this device: one texture (the
    /// 1 x 1 flag of `crate::panel_glass::Gate`) read with `textureLoad` in the vertex stage, or in the ease
    /// pass's fragment stage. One per kit, so every gated pipeline and every gate's bind group share it.
    pub fn gate_layout(&self) -> &wgpu::BindGroupLayout {
        self.gate.get_or_init(|| {
            self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("falcon-gate-bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            })
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Compiles every pipeline the material `p` draws with (its prepasses and its glass), if not yet.
    pub fn prepare(&self, p: &GlassParams) {
        for k in kinds_for(p) {
            self.pipeline(k);
        }
    }

    /// How many material draw pipelines this kit has compiled (tests: "nothing is built on first use").
    /// The renderer's shared ease pipeline is built separately.
    pub fn pipeline_count(&self) -> usize {
        self.pipelines.borrow().len()
    }

    /// One ease pipeline for all materials, built when the renderer makes its kept rows.
    fn ease_pipeline(&self) -> &EasePipeline {
        self.ease.get_or_init(|| {
            let tex = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let bgl = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("falcon-glass-ease-bgl"),
                entries: &[
                    tex(5),
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<EaseRaw>() as u64),
                        },
                        count: None,
                    },
                    tex(7),
                    tex(8),
                ],
            });
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("falcon-glass-ease-layout"),
                bind_group_layouts: &[Some(&bgl), Some(self.gate_layout())],
                immediate_size: 0,
            });
            let (_, _, _, key) = Self::entries(PassKind::Strength);
            let consts = constants(key);
            let opts = wgpu::PipelineCompilationOptions { constants: &consts, ..Default::default() };
            let targets = [STRENGTH_FORMAT, EASE_FORMAT, EASE_FORMAT].map(|format| {
                Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })
            });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("falcon-glass-ease-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs_strength"), buffers: &[], compilation_options: opts.clone() },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState { module: &self.module, entry_point: Some("fs_ease"), targets: &targets, compilation_options: opts }),
                multiview_mask: None,
                cache: None,
            });
            EasePipeline { bgl, pipeline }
        })
    }

    /// Job 5: compiles the gated pipelines of material `p` (a kept big panel's: [`GlassRenderer::encode_backdrop_given_gated`]).
    pub fn prepare_gated(&self, p: &GlassParams) {
        for k in kinds_for(p) {
            self.pipeline_gated(k);
        }
    }

    /// Job 5: how many gated pipelines have been compiled (tests).
    pub fn gated_pipeline_count(&self) -> usize {
        self.gated_pipelines.borrow().len()
    }

    /// Job 5: pass `k`'s GATED pipeline: its namesake's, with the vertex stage that reads the gate's flag (group 1) and
    /// draws nothing when it is 0, from a module of its own (`glass.wgsl` and `gated.wgsl`): the ungated module, layout and
    /// pipelines (the menus', the pills', the stage's) are untouched.
    fn pipeline_gated(&self, k: PassKind) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.gated_pipelines.borrow().iter().find(|(kk, _)| *kk == k) {
            return p.clone();
        }
        let (module, layout) = self.gated.get_or_init(|| {
            let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("falcon-glass-gated"),
                source: wgpu::ShaderSource::Wgsl(format!("{WGSL}{GATED_WGSL}").into()),
            });
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("falcon-glass-gated-pl"),
                bind_group_layouts: &[Some(&self.bgl), Some(self.gate_layout())],
                immediate_size: 0,
            });
            (module, layout)
        });
        let (vs, fs, format, key) = Self::entries(k);
        let vs = format!("{vs}_gated");
        let consts = constants(key);
        let opts = wgpu::PipelineCompilationOptions { constants: &consts, ..Default::default() };
        let pipe = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-glass-gated-pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState { module, entry_point: Some(&vs), buffers: &[], compilation_options: opts.clone() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: opts,
            }),
            multiview_mask: None,
            cache: None,
        });
        self.gated_pipelines.borrow_mut().push((k, pipe.clone()));
        pipe
    }

    /// Pass `k`'s entry points, target format and pipeline constants' key.
    fn entries(k: PassKind) -> (&'static str, &'static str, wgpu::TextureFormat, GlassKey) {
        // Prepasses do not read FROST, CURVE or PRISM; they still need values (naga requires one for
        // every override without a default).
        let pre = GlassKey { frost: Frost::Half, soft: false, curve: None, prism: false };
        match k {
            PassKind::Lum => ("vs_lum", "fs_lum", ADAPT_FORMAT, pre),
            PassKind::HSum => ("vs_hsum", "fs_hsum", ADAPT_FORMAT, pre),
            PassKind::VBlock => ("vs_vblock", "fs_vblock", ADAPT_FORMAT, pre),
            PassKind::Cols => ("vs_cols", "fs_cols", ADAPT_FORMAT, pre),
            PassKind::Strength => ("vs_strength", "fs_strength", STRENGTH_FORMAT, pre),
            PassKind::Half => ("vs_half", "fs_half", FROST_FORMAT, pre),
            PassKind::Tent => ("vs_tent", "fs_tent", FROST_FORMAT, pre),
            PassKind::Across => ("vs_h", "fs_h", FROST_FORMAT, pre),
            PassKind::Down => ("vs_v", "fs_v", FROST_FORMAT, pre),
            PassKind::Glass(g) => ("vs_canvas", "fs_glass", CANVAS_FORMAT, g),
            PassKind::Group(g) => ("vs_group", "fs_group", CANVAS_FORMAT, g),
        }
    }

    fn pipeline(&self, k: PassKind) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.pipelines.borrow().iter().find(|(kk, _)| *kk == k) {
            return p.clone();
        }
        let (vs, fs, format, key) = Self::entries(k);
        let consts = constants(key);
        let opts = wgpu::PipelineCompilationOptions { constants: &consts, ..Default::default() };
        let pipe = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-glass-pipeline"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(vs),
                buffers: &[],
                compilation_options: opts.clone(),
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: opts,
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.borrow_mut().push((k, pipe.clone()));
        pipe
    }
}

/// The glass pipeline's key for a material.
fn glass_key(p: &GlassParams) -> GlassKey {
    GlassKey { frost: p.frost, soft: p.soft(), curve: p.curve_shape(), prism: p.prism }
}

/// The passes a material draws, in order: the adaptive glass measures first (every later pass that reads
/// the stage reads its shape's T).
fn kinds_for(p: &GlassParams) -> Vec<PassKind> {
    let key = glass_key(p);
    let glass = PassKind::Glass(key);
    let mut kinds = if p.adaptive() {
        vec![PassKind::Lum, PassKind::HSum, PassKind::VBlock, PassKind::Cols, PassKind::Strength]
    } else {
        Vec::new()
    };
    kinds.extend(match p.frost {
        Frost::Half if key.soft => vec![PassKind::Half, PassKind::Tent, glass],
        Frost::Half => vec![PassKind::Half, glass],
        Frost::TwoWay => vec![PassKind::Across, PassKind::Down, glass],
        Frost::Five | Frost::None => vec![glass],
    });
    kinds
}

/// How far outside a shape (device px) the passes of material `p` read the picture beneath: the half
/// grid's 4 px margin plus the tent's half texel, or the TWOWAY kernel's radius, plus a pixel each for
/// the bilinear reads. The bend reads only inward.
pub fn backdrop_reach(p: &GlassParams) -> f32 {
    let frost = match p.frost {
        Frost::Half => 6.0,
        Frost::TwoWay => twoway_radius(p.twoway_sigma_device()) as f32 + 2.0,
        Frost::Five => five_offset(p.scale).ceil() + 2.0,
        Frost::None => 2.0,
    };
    frost.max(2.0)
}

/// Lane H, H5 (the Review panel's hover preview): the part of a backdrop-fed shape that an OPAQUE surface
/// drawn over its glass covers (the preview's photo box), device px of the frame, the shape's space. Its
/// glass is never seen there, so [`GlassRenderer::encode_backdrop_with_hole`] leaves it out of every
/// pass: each pass draws only the ring round it, grown inward by the reach of the passes that read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassHole {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A rectangle of whole pixels, `[x0, y0, x1, y1)` (end exclusive); empty when `x1 <= x0` or `y1 <= y0`.
pub type PxRect = [i64; 4];

fn px_empty(r: PxRect) -> bool {
    r[2] <= r[0] || r[3] <= r[1]
}

/// `r` with `dx` taken off its left and right and `dy` off its top and bottom.
fn px_shrink(r: PxRect, dx: i64, dy: i64) -> PxRect {
    [r[0] + dx, r[1] + dy, r[2] - dx, r[3] - dy]
}

/// What each step of one backdrop-fed shape's glass may leave undrawn under a [`GlassHole`] (frame device px):
/// the glass pass the pixels wholly inside the hole; every earlier step only what no pixel a later step draws
/// reads. An empty rectangle = that step draws its whole tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingSkips {
    /// The glass pass (the canvas).
    pub glass: PxRect,
    /// TWOWAY's down pass (what the glass reads at the bent point).
    pub down: PxRect,
    /// TWOWAY's across pass (what the down pass reads).
    pub across: PxRect,
    /// The copy of the frame (what the across pass, FIVE or NONE, and the frost curve's clear read take).
    pub copy: PxRect,
}

/// How far inward (device px) the glass pass of material `p` reads from a pixel of shape slot 0: the largest
/// bend (`refraction x depth` at the very edge, the fringe's wider red read when on), plus the bilinear read
/// and a pixel of rounding.
pub fn bend_reach(p: &GlassParams) -> i64 {
    let r = p.rims[0];
    let (depth, refr) = if r.depth > 0.0 { (r.depth * p.scale, r.refraction) } else { (p.depth_device(), p.refraction()) };
    let spread = if p.prism { 1.0 + 2.0 * DISPERSION } else { 1.0 };
    (refr * depth * spread).max(0.0).ceil() as i64 + 2
}

/// What each step may skip under `hole` (see [`RingSkips`]). The glass pass skips the hole's whole pixels;
/// the frost it reads (TWOWAY's down target) skips that less [`bend_reach`]; the across target less the down
/// pass's vertical reach (the kernel's radius and the bilinear read); the frame copy less the across pass's
/// horizontal reach. FIVE and NONE read the copy straight from the glass pass (less the bend, and FIVE's
/// offset). HALF's prepasses and its copy are drawn whole (only its glass pass skips): the menus' material,
/// the one a hole is used with, is TWOWAY.
pub fn ring_skips(hole: &GlassHole, p: &GlassParams) -> RingSkips {
    let glass: PxRect = [hole.x.ceil() as i64, hole.y.ceil() as i64, (hole.x + hole.w).floor() as i64, (hole.y + hole.h).floor() as i64];
    let none: PxRect = [0; 4];
    let bend = bend_reach(p);
    let (down, across, copy) = match p.frost {
        Frost::TwoWay => {
            let k = twoway_radius(p.twoway_sigma_device()).min(2 * MAX_PAIRS) as i64 + 1;
            let down = px_shrink(glass, bend, bend);
            let across = px_shrink(down, 0, k);
            (down, across, px_shrink(across, k, 0))
        }
        Frost::Five => {
            let k = bend + five_offset(p.scale).ceil() as i64 + 1;
            (none, none, px_shrink(glass, k, k))
        }
        Frost::None => (none, none, px_shrink(glass, bend, bend)),
        Frost::Half => (none, none, none),
    };
    let tidy = |r: PxRect| if px_empty(r) { none } else { r };
    RingSkips { glass: tidy(glass), down: tidy(down), across: tidy(across), copy: tidy(copy) }
}

/// The parts of `tile` (`[x, y, w, h]`, target px) outside `skip` (`[x0, y0, x1, y1)`, target px): up to four
/// strips (above, below, left, right of the skip), or the whole tile when the skip misses it or is empty.
pub fn strips(tile: [u32; 4], skip: PxRect) -> Vec<[u32; 4]> {
    let t = [tile[0] as i64, tile[1] as i64, (tile[0] + tile[2]) as i64, (tile[1] + tile[3]) as i64];
    let s = [skip[0].max(t[0]), skip[1].max(t[1]), skip[2].min(t[2]), skip[3].min(t[3])];
    if px_empty(skip) || px_empty(s) {
        return vec![tile];
    }
    let r = |x0: i64, y0: i64, x1: i64, y1: i64| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32];
    let mut out = Vec::with_capacity(4);
    for (x0, y0, x1, y1) in [(t[0], t[1], t[2], s[1]), (t[0], s[3], t[2], t[3]), (t[0], s[1], s[0], s[3]), (s[2], s[1], t[2], s[3])] {
        if x1 > x0 && y1 > y0 {
            out.push(r(x0, y0, x1, y1));
        }
    }
    out
}

/// A skip in frame px moved into a target whose tile starts at `tile` and holds frame px from `org` on.
fn px_into(skip: PxRect, org: [i32; 2], tile: [u32; 4]) -> PxRect {
    let (dx, dy) = (tile[0] as i64 - org[0] as i64, tile[1] as i64 - org[1] as i64);
    [skip[0] + dx, skip[1] + dy, skip[2] + dx, skip[3] + dy]
}

/// What a backdrop-fed shape's passes read: a copy of the frame made in the encode, a picture the caller made at the
/// frame's own pixels.
#[derive(Clone, Copy)]
enum BackdropSrc<'a> {
    Frame(&'a wgpu::Texture),
    Given { view: &'a wgpu::TextureView, texel0: [u32; 2], size: (u32, u32), valid: [u32; 4] },
}

/// What one renderer has recorded since it was made: render passes and copies of the frame (the glass quality's pass
/// counts; each draw adds its own, so a caller takes the difference round one surface's encode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    pub passes: u64,
    pub copies: u64,
}

/// Where a backdrop-fed shape read its picture from (device px of the frame, whole pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropRead {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// The part of a frame of `frame` px a shape's glass reads (the shape grown by [`backdrop_reach`],
/// clamped to the frame), or None when nothing of it lies in the frame.
pub fn backdrop_read(shape: &GlassShape, p: &GlassParams, frame: (u32, u32)) -> Option<BackdropRead> {
    let r = backdrop_reach(p);
    let x0 = (shape.x - r).floor().max(0.0);
    let y0 = (shape.y - r).floor().max(0.0);
    let x1 = (shape.x + shape.w + r).ceil().min(frame.0 as f32);
    let y1 = (shape.y + shape.h + r).ceil().min(frame.1 as f32);
    (x1 > x0 && y1 > y0).then_some(BackdropRead { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

pub struct GlassRenderer {
    kit: std::rc::Rc<GlassKit>,
    ubuf: wgpu::Buffer,
    canvas: wgpu::Texture,
    canvas_view: wgpu::TextureView,
    canvas_size: (u32, u32),
    /// The frost targets' size: the canvas's for the scene-fed glass (each shape's frost tiles sit
    /// where its canvas tile does). Backdrop markers share these targets: a single shape uses the
    /// origin and a group packs one private working tile per shape.
    atlas_size: (u32, u32),
    dummy: Target,
    half: Option<Target>,
    tent: Option<Target>,
    across: Option<Target>,
    down: Option<Target>,
    /// The photo and region the bind groups were made for, and the bind groups made so far.
    bound: Option<(wgpu::TextureView, Option<wgpu::TextureView>)>,
    binds: Vec<(BindKind, wgpu::BindGroup)>,
    /// Stage 5a: the copy of the frame a backdrop-fed shape reads (the frame's own format, without
    /// sRGB), made at [`GlassRenderer::prepare_backdrop`] and grown only when a read needs more.
    backdrop: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// The adaptive glass's measuring targets: made when an adaptive material is prepared (or, after a row
    /// pick, at its first draw), sized from the atlas like the frost targets.
    adapt: Option<AdaptTargets>,
    /// Each shape's T and P after measurement and any easing, `MAX_SHAPES` x 1. The passes that read
    /// the stage bind this row as `strength`.
    strength: (wgpu::Texture, wgpu::TextureView),
    ease: EaseRows,
    /// Job 5: every number the last [`encode_backdrop_given`](Self::encode_backdrop_given) drew from (its uniforms'
    /// bytes, its pipeline's and passes' choice): part of a kept big panel's key.
    given: Vec<u8>,
    /// The render passes and frame copies recorded so far ([`recorded`](Self::recorded)).
    recorded: std::cell::Cell<Recorded>,
}

impl GlassRenderer {
    /// Creates the renderer, its own kit and its canvas (`canvas_w` x `canvas_h`; see [`canvas_size_for`]).
    pub fn new(device: &wgpu::Device, canvas_w: u32, canvas_h: u32) -> Result<Self> {
        Self::with_kit(GlassKit::new(device), canvas_w, canvas_h)
    }

    /// Creates a renderer and its canvas on a shared kit (its pipelines are reused, never rebuilt).
    pub fn with_kit(kit: std::rc::Rc<GlassKit>, canvas_w: u32, canvas_h: u32) -> Result<Self> {
        if canvas_w == 0 || canvas_h == 0 {
            bail!("glass canvas must not be empty");
        }
        let device = kit.device.clone();
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-glass-uniforms"),
            size: std::mem::size_of::<UniformsRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (canvas, canvas_view) = make_canvas(&device, canvas_w, canvas_h);
        let dummy = make_target(&device, "falcon-glass-dummy", (1, 1), CANVAS_FORMAT);
        let strength_usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let strength = make_row(&device, "falcon-glass-strength", MAX_SHAPES, STRENGTH_FORMAT, strength_usage);
        let strength_view = strength.create_view(&Default::default());
        let ease = EaseRows::new(&kit, &strength_view, &dummy.view);
        Ok(GlassRenderer {
            kit,
            ubuf,
            canvas,
            canvas_view,
            canvas_size: (canvas_w, canvas_h),
            atlas_size: (canvas_w, canvas_h),
            dummy,
            half: None,
            tent: None,
            across: None,
            down: None,
            bound: None,
            binds: Vec::new(),
            backdrop: None,
            adapt: None,
            strength: (strength, strength_view),
            ease,
            given: Vec::new(),
            recorded: std::cell::Cell::new(Recorded::default()),
        })
    }

    /// The render passes and copies of the frame this renderer has recorded since it was made (the glass quality's pass
    /// counts: take the difference round one encode).
    pub fn recorded(&self) -> Recorded {
        self.recorded.get()
    }

    fn note(&self, passes: u64, copies: u64) {
        let r = self.recorded.get();
        self.recorded.set(Recorded { passes: r.passes + passes, copies: r.copies + copies });
    }

    /// The adaptive glass's result after a draw: texel `i` holds shape `i`'s T (red) and P (green)
    /// (`Rgba16Float`, `MAX_SHAPES` x 1). For the tests; nothing reads it back in the app.
    pub fn strength_texture(&self) -> &wgpu::Texture {
        &self.strength.0
    }

    /// The shown transmission for each ease slot (`R32Float`, [`EASE_SLOTS`] × 1).
    pub fn ease_state_texture(&self) -> &wgpu::Texture {
        &self.ease.state
    }

    /// The remaining distance to the target for each ease slot (`R32Float`, [`EASE_SLOTS`] × 1).
    pub fn ease_resid_texture(&self) -> &wgpu::Texture {
        &self.ease.resid
    }

    pub fn kit(&self) -> &std::rc::Rc<GlassKit> {
        &self.kit
    }

    /// A new, empty canvas of another size (stage 5a: "the canvas resizes without rebuilding
    /// pipelines"). The frost targets and bind groups follow it; the kit's pipelines are kept. The
    /// canvas is a new texture, so whoever shows it imports it again.
    pub fn resize_canvas(&mut self, canvas_w: u32, canvas_h: u32) -> Result<()> {
        if canvas_w == 0 || canvas_h == 0 {
            bail!("glass canvas must not be empty");
        }
        let (canvas, view) = make_canvas(&self.kit.device, canvas_w, canvas_h);
        let follows = self.atlas_size == self.canvas_size;
        self.canvas = canvas;
        self.canvas_view = view;
        self.canvas_size = (canvas_w, canvas_h);
        // The frost targets follow the canvas only where they are sized from it (the scene-fed glass);
        // a renderer with its own atlas size keeps them, and its bind groups (none binds the canvas).
        if follows {
            self.set_atlas_size(canvas_w, canvas_h);
        }
        Ok(())
    }

    /// Reserve working atlas space for backdrop markers. A larger single tile or group packing
    /// grows it at draw time. Targets are made at the next prepare or draw; pipelines are kept.
    pub fn set_atlas_size(&mut self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        if size != self.atlas_size {
            self.atlas_size = size;
            self.half = None;
            self.tent = None;
            self.across = None;
            self.down = None;
            self.adapt = None;
            self.binds.clear();
        }
    }

    pub fn atlas_size(&self) -> (u32, u32) {
        self.atlas_size
    }

    /// The canvas, for `slint::Image::try_from` (step 2) or a readback.
    pub fn canvas_texture(&self) -> &wgpu::Texture {
        &self.canvas
    }

    pub fn canvas_view(&self) -> &wgpu::TextureView {
        &self.canvas_view
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        self.canvas_size
    }

    /// Builds everything material `p` draws with on this canvas: the kit's pipelines and this
    /// renderer's frost targets (stage 5a: at the moment the glass turns on, not on first use).
    pub fn prepare(&mut self, p: &GlassParams) {
        self.kit.prepare(p);
        self.ensure_targets(p.frost, p.soft());
        self.ensure_adapt(p);
    }

    /// Draws the glass for `shapes` into the canvas and submits it. Returns each shape's tile.
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        src: &GlassSource,
        shapes: &[GlassShape],
        p: &GlassParams,
    ) -> Result<Vec<GlassTile>> {
        let mut enc = crate::submits::encoder(&self.kit.device, &wgpu::CommandEncoderDescriptor { label: Some("falcon-glass") });
        let tiles = self.encode(queue, &mut enc, src, shapes, p, None)?;
        crate::submits::note(); // the glass log's submit count
        queue.submit([enc.finish()]);
        Ok(tiles)
    }

    /// As [`render`](Self::render), recording into `enc` (the uniforms go through `queue.write_buffer`,
    /// so they apply to this encoder's submit). With `timestamps`, pass k of the update writes its start
    /// and end at queries 2k and 2k+1; `2 * p.passes() * p.repeat` entries suffice. A layout the
    /// canvas cannot hold, or a frost wider than the renderer takes, is an `Err` carrying a
    /// [`LayoutError`] (the caller falls back for that frame; nothing was recorded).
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        src: &GlassSource,
        shapes: &[GlassShape],
        p: &GlassParams,
        timestamps: Option<&wgpu::QuerySet>,
    ) -> Result<Vec<GlassTile>> {
        if shapes.is_empty() {
            bail!("no glass shapes");
        }
        check_params(p)?;
        let rows = twoway_radius(p.twoway_sigma_device());
        if p.frost == Frost::TwoWay && rows / 2 > MAX_PAIRS {
            return Err(LayoutError::FrostTooWide(rows / 2).into());
        }
        let anchor = [src.photo_rect[0], src.photo_rect[1]];
        let lay = layout(shapes, p.scale, anchor, self.canvas_size, rows)?;
        let ease = EaseRaw::for_draw(p, shapes.len(), false)?;
        let kinds = kinds_for(p);
        self.ensure_targets(p.frost, p.soft());
        self.ensure_adapt(p);
        self.reset_binds_for(src.photo, src.region.as_ref().map(|r| r.view));
        for k in &kinds {
            self.ensure_bind(src.photo, src.region.as_ref().map(|r| r.view), self.bind_kind(*k));
        }
        let mut raw = pack(
            src.photo_rect,
            src.region.as_ref().map(|r| r.rect),
            src.outside,
            src.scrim,
            shapes,
            &lay,
            p,
            self.canvas_size,
        );
        if let Some(a) = self.adapt.as_ref().filter(|_| p.adaptive()) {
            // The scene-fed glass's atlases are the canvas's size and place: each shape's canvas tile.
            let at: Vec<[u32; 2]> = lay.iter().map(|l| [l.canvas[0], l.canvas[1]]).collect();
            pack_adapt(&mut raw, shapes, &lay, &at, p, &a.sizes);
        }
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&raw));
        let n = shapes.len() as u32;
        let mut q = 0;
        let mut stamp = || {
            let at = q;
            q += 2;
            timestamps.map(|set| wgpu::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(at),
                end_of_pass_write_index: Some(at + 1),
            })
        };
        for repeat in 0..p.repeat {
            let remeasure = repeat > 0 && ease.is_some();
            for k in &kinds {
                self.pass_in(enc, *k, self.target_of(*k, remeasure), wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), stamp(), 0..n, None, None);
                if let (0, PassKind::Strength, Some(raw)) = (repeat, *k, &ease) {
                    self.pass_ease(queue, enc, raw, p, n, stamp(), None);
                }
            }
        }
        Ok(lay.iter().map(|l| GlassTile { canvas: l.canvas, stage_origin: l.canvas_org }).collect())
    }

    /// Stage 5a: makes the copy texture a backdrop-fed shape reads, for a frame of `format`, at least
    /// the canvas's size (a shape's read never exceeds its canvas tile), and its bind groups. Called
    /// when the glass turns on, so no frame pays for it.
    pub fn prepare_backdrop(&mut self, format: wgpu::TextureFormat) {
        let (w, h) = self.atlas_size;
        self.ensure_backdrop(format, w, h);
    }

    /// The backdrop copy's format and size, if made.
    pub fn backdrop_texture(&self) -> Option<&wgpu::Texture> {
        self.backdrop.as_ref().map(|(t, _)| t)
    }

    fn ensure_backdrop(&mut self, format: wgpu::TextureFormat, w: u32, h: u32) -> bool {
        let format = format.remove_srgb_suffix();
        let fits = self
            .backdrop
            .as_ref()
            .is_some_and(|(t, _)| t.format() == format && t.width() >= w && t.height() >= h);
        if fits {
            return false;
        }
        let (ow, oh) = self.backdrop.as_ref().map_or((0, 0), |(t, _)| (t.width(), t.height()));
        let tex = self.kit.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("falcon-glass-backdrop"),
            size: wgpu::Extent3d { width: w.max(ow).max(1), height: h.max(oh).max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        self.backdrop = Some((tex, view));
        // The backdrop is bound where the photo is: every bind group made for it is stale.
        self.bound = None;
        self.binds.clear();
        true
    }

    /// Stage 5a, the real backdrop: one shape's glass made from what lies beneath it in `target` (the
    /// frame Slint is drawing, with everything beneath the shape already in it), written into the
    /// canvas tile that starts at `tile_at`. The shape is in device px of `target`; `p` is its
    /// material, with its own values (hover, rim, backing, light) in slot 0. Records a copy of the
    /// region it reads ([`backdrop_read`]) and the material's passes, each loading the canvas so every
    /// other tile is kept. `timestamps`: (set, first index): the first pass's start and the last
    /// pass's end. Returns the tile's layout, or an `Err` carrying a [`LayoutError`] when the tile does
    /// not fit the canvas or the frost is too wide (nothing recorded).
    pub fn encode_backdrop(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        shape: &GlassShape,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<ShapeLayout> {
        self.encode_backdrop_with_hole(queue, enc, target, shape, None, tile_at, p, timestamps)
    }

    /// One marker over several pieces. `surface` encloses all shape bodies, in the same frame device
    /// pixels. Copy that region once, measure and frost private tiles per piece, then composite them
    /// in slice order in one pass into the marker's straight-alpha tile. Submit before the next marker.
    pub fn encode_backdrop_group(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        shapes: &[GlassShape],
        surface: &GlassShape,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<ShapeLayout> {
        if shapes.is_empty() {
            bail!("no glass shapes");
        }
        self.encode_backdrop_src_in(queue, enc, BackdropSrc::Frame(target), surface, None, tile_at, p, timestamps, None, Some(shapes))
    }

    /// Lane H, H5: [`encode_backdrop`](Self::encode_backdrop) for a shape whose interior an opaque surface
    /// covers (`hole`, frame device px; None = the whole tile, exactly as before). Every step works only on
    /// the ring round the hole, each with the reach the later steps read through ([`ring_skips`]): the frame
    /// copy as up to four strips, each pass as up to four scissored draws of its usual quad. The ring's
    /// pixels are those of the whole tile (the pixel shaders are untouched, and every texel a ring pixel
    /// reads is drawn); inside the hole the canvas tile keeps whatever it held (never seen: covered).
    /// The targets and the copy are still sized for the whole tile, so their growth is as before.
    pub fn encode_backdrop_with_hole(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        shape: &GlassShape,
        hole: Option<&GlassHole>,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<ShapeLayout> {
        self.encode_backdrop_src(queue, enc, BackdropSrc::Frame(target), shape, hole, tile_at, p, timestamps)
    }

    /// A7 batch 2 (Q7-G, the big panels' glass): one shape's glass made from a picture the caller has already made
    /// from the frame (the panel's 12 px frost, `crate::panel_glass`), not from a copy of the frame: `view` is that
    /// picture, its texel (0, 0) frame px `texel0`, `size` its texture's size, and `valid` the frame rectangle it holds
    /// (every read clamps to it). The material reads it as "the stage" (its frost NONE: the picture is the frost), so
    /// the adaptive darkened glass measures the brightest part of the frosted picture, as the sketch does. Nothing of
    /// the frame is copied here.
    pub fn encode_backdrop_given(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        texel0: [u32; 2],
        size: (u32, u32),
        valid: [u32; 4],
        shape: &GlassShape,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<ShapeLayout> {
        self.encode_backdrop_src(queue, enc, BackdropSrc::Given { view, texel0, size, valid }, shape, None, tile_at, p, timestamps)
    }

    /// Job 5 (18 November 2026): [`encode_backdrop_given`](Self::encode_backdrop_given) for a big panel whose glass is
    /// kept: every pass gated by `gate` (group 1, `crate::panel_glass::Gate`): with its flag at 1 it draws exactly what
    /// the ungated encode draws; at 0 it draws nothing (the measuring targets and the canvas tile keep what they held).
    pub fn encode_backdrop_given_gated(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        texel0: [u32; 2],
        size: (u32, u32),
        valid: [u32; 4],
        shape: &GlassShape,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
        gate: &wgpu::BindGroup,
    ) -> Result<ShapeLayout> {
        self.encode_backdrop_src_in(queue, enc, BackdropSrc::Given { view, texel0, size, valid }, shape, None, tile_at, p, timestamps, Some(gate), None)
    }

    /// Job 5: what the last [`encode_backdrop_given`](Self::encode_backdrop_given) drew from: its uniforms' bytes and
    /// its passes' choice (the pipeline's key, the repeats, the adaptive passes and any ease request). An eased draw
    /// also depends on the slot's saved transmission, so its gate must be open while the ease is moving.
    pub fn given_uniforms(&self) -> &[u8] {
        &self.given
    }

    fn encode_backdrop_src(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        src: BackdropSrc<'_>,
        shape: &GlassShape,
        hole: Option<&GlassHole>,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) -> Result<ShapeLayout> {
        self.encode_backdrop_src_in(queue, enc, src, shape, hole, tile_at, p, timestamps, None, None)
    }

    fn encode_backdrop_src_in(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        src: BackdropSrc<'_>,
        shape: &GlassShape,
        hole: Option<&GlassHole>,
        tile_at: [u32; 2],
        p: &GlassParams,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
        gate: Option<&wgpu::BindGroup>,
        group: Option<&[GlassShape]>,
    ) -> Result<ShapeLayout> {
        check_params(p)?;
        if let BackdropSrc::Frame(target) = src {
            if target.sample_count() != 1 || target.dimension() != wgpu::TextureDimension::D2 {
                bail!("the frame cannot be copied (sample count {}, {:?})", target.sample_count(), target.dimension());
            }
        }
        let rows = twoway_radius(p.twoway_sigma_device());
        if p.frost == Frost::TwoWay && rows / 2 > MAX_PAIRS {
            return Err(LayoutError::FrostTooWide(rows / 2).into());
        }
        let read = match src {
            BackdropSrc::Frame(target) => match backdrop_read(shape, p, (target.width(), target.height())) {
                Some(r) => r,
                None => bail!("the glass lies outside the frame"),
            },
            BackdropSrc::Given { valid, .. } => {
                if valid[2] == 0 || valid[3] == 0 {
                    bail!("the glass's picture is empty");
                }
                BackdropRead { x: valid[0], y: valid[1], w: valid[2], h: valid[3] }
            }
        };
        // The one tile Slint will draw. A single shape has its private working tiles at the origin;
        // grouped pieces need independent working tiles, including where two frame rectangles overlap.
        let mut lay = place(shape, p.scale, [0.0, 0.0], tile_at, rows);
        let at0 = place(shape, p.scale, [0.0, 0.0], [0, 0], rows);
        lay.half = at0.half;
        lay.htile = at0.htile;
        lay.vtile = at0.vtile;
        let (cw, ch) = self.canvas_size;
        if lay.canvas[0] + lay.canvas[2] > cw || lay.canvas[1] + lay.canvas[3] > ch {
            return Err(LayoutError::CanvasTooSmall { needed: (lay.canvas[0] + lay.canvas[2], lay.canvas[1] + lay.canvas[3]) }.into());
        }
        let private = group.map(|shapes| {
            let limit = self.kit.device.limits().max_texture_dimension_2d;
            let width = self.atlas_size.0.max(at0.canvas[2]);
            layout(shapes, p.scale, [0.0; 2], (width, limit), rows)
        }).transpose()?;
        let shapes = group.unwrap_or(std::slice::from_ref(shape));
        let tiles = private.as_deref().unwrap_or(std::slice::from_ref(&lay));
        let ease = EaseRaw::for_draw(p, shapes.len(), gate.is_some())?;
        let needed = private.as_deref().map_or((at0.canvas[2], at0.canvas[3]), |tiles| {
            tiles.iter().fold((0, 0), |(w, h), t| (w.max(t.canvas[0] + t.canvas[2]), h.max(t.canvas[1] + t.canvas[3])))
        });
        self.set_atlas_size(needed.0.max(self.atlas_size.0), needed.1.max(self.atlas_size.1));
        self.ensure_targets(p.frost, p.soft());
        self.ensure_adapt(p);
        let skips = hole.map(|h| ring_skips(h, p));
        // The picture the passes read: the copy of the frame (made here), or the caller's own.
        let (photo_view, photo_rect) = match src {
            BackdropSrc::Frame(target) => {
                self.ensure_backdrop(target.format(), read.w, read.h);
                let (bd_tex, bd_view) = self.backdrop.clone().expect("made above");
                // The copy: the read rectangle, less the part no ring pixel reads (frame px, so its own space). The
                // adaptive glass measures the whole surface, the part under the hole included: all of it is copied.
                let copy_skip = skips.filter(|_| !p.adaptive()).map_or([0; 4], |s| s.copy);
                for c in strips([read.x, read.y, read.w, read.h], copy_skip) {
                    self.note(0, 1);
                    enc.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: target,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: c[0], y: c[1], z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &bd_tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: c[0] - read.x, y: c[1] - read.y, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d { width: c[2], height: c[3], depth_or_array_layers: 1 },
                    );
                }
                // The copy's texels: texel i of the backdrop is frame pixel read.x + i.
                (bd_view, [read.x as f32, read.y as f32, bd_tex.width() as f32, bd_tex.height() as f32])
            }
            BackdropSrc::Given { view, texel0, size, .. } => (view.clone(), [texel0[0] as f32, texel0[1] as f32, size.0 as f32, size.1 as f32]),
        };
        self.reset_binds_for(&photo_view, None);
        let mut kinds = kinds_for(p);
        if group.is_some() {
            *kinds.last_mut().expect("a material has a glass pass") = PassKind::Group(glass_key(p));
        }
        for k in &kinds {
            self.ensure_bind(&photo_view, None, self.bind_kind(*k));
        }
        let mut raw = pack(
            photo_rect,
            // In backdrop mode the region lanes hold the part that was copied (reads clamp to it).
            Some([read.x as f32, read.y as f32, read.w as f32, read.h as f32]),
            [0.0; 3],
            [0.0; 4],
            shapes,
            tiles,
            p,
            self.canvas_size,
        );
        raw.g.mat[1] = 1.0;
        if group.is_some() {
            raw.g.group_tile = f4(lay.canvas);
            raw.g.group_origin = [lay.canvas_org[0] as f32, lay.canvas_org[1] as f32, 0.0, 0.0];
            for (i, s) in raw.shapes[..shapes.len()].iter_mut().enumerate() {
                s.rim[2] = p.fade[i].clamp(0.0, 1.0);
            }
        }
        if let Some(a) = self.adapt.as_ref().filter(|_| p.adaptive()) {
            if group.is_some() {
                let at: Vec<_> = tiles.iter().map(|t| [t.canvas[0], t.canvas[1]]).collect();
                pack_adapt(&mut raw, shapes, tiles, &at, p, &a.sizes);
            } else {
                pack_adapt(&mut raw, shapes, tiles, &[[0, 0]], p, &a.sizes);
            }
        }
        // ONE uniform buffer serves every backdrop surface: correct only because the renderer submits
        // each marker's commands (`queue.write_buffer` lands at that submit) before the next marker's
        // are encoded (the patched renderer's one submit per marker). Two markers in one submit would
        // both read the second one's values.
        let half = half_atlas_size(self.atlas_size);
        raw.g.sizes[2] = half.0 as f32;
        raw.g.sizes[3] = half.1 as f32;
        raw.g.sizes2[0] = self.atlas_size.0 as f32;
        raw.g.sizes2[1] = self.atlas_size.1 as f32;
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&raw));
        if let BackdropSrc::Given { .. } = src {
            let k = glass_key(p);
            self.given.clear();
            self.given.extend_from_slice(bytemuck::bytes_of(&raw));
            self.given.extend_from_slice(&[k.frost.code() as u8, k.soft as u8, k.curve.map_or(0, |c| c.code()) as u8, k.prism as u8, p.adaptive() as u8]);
            self.given.extend_from_slice(&p.repeat.to_le_bytes());
            if let Some(raw) = &ease {
                self.given.extend_from_slice(bytemuck::bytes_of(raw));
            }
        }
        // Each pass's parts to draw (target px): its tile less its skip; None = the whole quad, as before.
        let parts = |k: PassKind| -> Option<Vec<[u32; 4]>> {
            let s = skips?;
            let (skip, org, tile) = match k {
                PassKind::Glass(_) | PassKind::Group(_) => (s.glass, lay.canvas_org, lay.canvas),
                PassKind::Down => (s.down, lay.v_org, lay.vtile),
                PassKind::Across => (s.across, lay.h_org, lay.htile),
                // HALF's prepasses are drawn whole; so are the adaptive glass's measuring passes (the
                // surface is measured whole, the hole included).
                PassKind::Half | PassKind::Tent => return None,
                PassKind::Lum | PassKind::HSum | PassKind::VBlock | PassKind::Cols | PassKind::Strength => return None,
            };
            (!px_empty(skip)).then(|| strips(tile, px_into(skip, org, tile)))
        };
        let last = kinds.len() as u32 * p.repeat - 1;
        let mut i = 0u32;
        let n = shapes.len() as u32;
        for repeat in 0..p.repeat {
            let remeasure = repeat > 0 && ease.is_some();
            for k in &kinds {
                let tw = timestamps.filter(|_| i == 0 || i == last).map(|(set, at)| wgpu::RenderPassTimestampWrites {
                    query_set: set,
                    beginning_of_pass_write_index: (i == 0).then_some(at),
                    end_of_pass_write_index: (i == last).then_some(at + 1),
                });
                let instances = if matches!(k, PassKind::Group(_)) { 1 } else { n };
                self.pass_in(enc, *k, self.target_of(*k, remeasure), wgpu::LoadOp::Load, tw, 0..instances, parts(*k).as_deref(), gate);
                if let (0, PassKind::Strength, Some(raw)) = (repeat, *k, &ease) {
                    self.pass_ease(queue, enc, raw, p, n, None, gate);
                }
                i += 1;
            }
        }
        Ok(lay)
    }

    /// Read the measured row and saved slot values into three scratch attachments. Copy back only the
    /// opted-in texels before any frost or glass pass reads the strength row.
    fn pass_ease(
        &self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        raw: &EaseRaw,
        p: &GlassParams,
        count: u32,
        tw: Option<wgpu::RenderPassTimestampWrites<'_>>,
        gate: Option<&wgpu::BindGroup>,
    ) {
        queue.write_buffer(&self.ease.uniform, 0, bytemuck::bytes_of(raw));
        let attachments = self.ease.next.each_ref().map(|(_, view)| Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        }));
        self.note(1, 0);
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("falcon-glass-ease"),
                color_attachments: &attachments,
                timestamp_writes: tw,
                ..Default::default()
            });
            rp.set_pipeline(&self.kit.ease_pipeline().pipeline);
            rp.set_bind_group(0, &self.ease.bind, &[]);
            rp.set_bind_group(1, gate.unwrap_or(&self.ease.ungated), &[]);
            rp.draw(0..6, 0..count);
        }
        let destinations = [&self.strength.0, &self.ease.state, &self.ease.resid];
        for (i, request) in p.ease.iter().take(count as usize).enumerate() {
            if let Some(e) = request {
                let shape = i as u32;
                for (((source, _), destination), x) in self.ease.next.iter().zip(destinations).zip([shape, u32::from(e.slot), u32::from(e.slot)]) {
                    enc.copy_texture_to_texture(row_texel(source, shape), row_texel(destination, x), wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 });
                }
            }
        }
    }

    /// One pass; with `parts`, its quad drawn once per part (target px), scissored to it; with `gate` (job 5), the
    /// pass's gated pipeline and the gate as group 1.
    fn pass_in(
        &self,
        enc: &mut wgpu::CommandEncoder,
        k: PassKind,
        view: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
        tw: Option<wgpu::RenderPassTimestampWrites<'_>>,
        instances: std::ops::Range<u32>,
        parts: Option<&[[u32; 4]]>,
        gate: Option<&wgpu::BindGroup>,
    ) {
        let bind = self.bind_of(self.bind_kind(k));
        let pipe = if gate.is_some() { self.kit.pipeline_gated(k) } else { self.kit.pipeline(k) };
        self.note(1, 0);
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-glass-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: tw,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&pipe);
        rp.set_bind_group(0, bind, &[]);
        if let Some(g) = gate {
            rp.set_bind_group(1, g, &[]);
        }
        match parts {
            None => rp.draw(0..6, instances),
            Some(parts) => {
                for r in parts {
                    rp.set_scissor_rect(r[0], r[1], r[2], r[3]);
                    rp.draw(0..6, instances.clone());
                }
            }
        }
    }

    fn ensure_targets(&mut self, frost: Frost, soft: bool) {
        let half = half_atlas_size(self.atlas_size);
        let device = self.kit.device.clone();
        if frost == Frost::Half && self.half.is_none() {
            self.half = Some(make_target(&device, "falcon-glass-half", half, FROST_FORMAT));
            self.binds.clear();
        }
        if frost == Frost::Half && soft && self.tent.is_none() {
            self.tent = Some(make_target(&device, "falcon-glass-tent", half, FROST_FORMAT));
            self.binds.clear();
        }
        if frost == Frost::TwoWay && self.across.is_none() {
            self.across = Some(make_target(&device, "falcon-glass-across", self.atlas_size, FROST_FORMAT));
            self.down = Some(make_target(&device, "falcon-glass-down", self.atlas_size, FROST_FORMAT));
            self.binds.clear();
        }
    }

    /// The adaptive glass's targets for this atlas and scale (the block follows the scale), made when an
    /// adaptive material needs them and kept while the sizes hold.
    fn ensure_adapt(&mut self, p: &GlassParams) {
        if !p.adaptive() {
            return;
        }
        let sizes = AdaptSizes::for_atlas(self.atlas_size, p.scale);
        if self.adapt.as_ref().is_some_and(|a| a.sizes == sizes) {
            return;
        }
        let device = self.kit.device.clone();
        self.adapt = Some(AdaptTargets {
            sizes,
            lum: make_target(&device, "falcon-glass-lum", self.atlas_size, ADAPT_FORMAT),
            hsum: make_target(&device, "falcon-glass-hsum", self.atlas_size, ADAPT_FORMAT),
            blocks: make_target(&device, "falcon-glass-blocks", sizes.blocks, ADAPT_FORMAT),
            cols: make_target(&device, "falcon-glass-cols", sizes.cols, ADAPT_FORMAT),
        });
        self.binds.clear();
    }

    /// Forgets the bind groups when the photo or region texture changed.
    fn reset_binds_for(&mut self, photo: &wgpu::TextureView, region: Option<&wgpu::TextureView>) {
        let region = region.cloned();
        let same = self.bound.as_ref().is_some_and(|(ph, rg)| ph == photo && *rg == region);
        if !same {
            self.bound = Some((photo.clone(), region));
            self.binds.clear();
        }
    }

    fn bind_kind(&self, k: PassKind) -> BindKind {
        match k {
            PassKind::Lum | PassKind::Half | PassKind::Across => BindKind::Stage,
            PassKind::HSum => BindKind::Lum,
            PassKind::VBlock => BindKind::HSum,
            PassKind::Cols => BindKind::Blocks,
            PassKind::Strength => BindKind::Cols,
            PassKind::Tent => BindKind::Half,
            PassKind::Down => BindKind::Across,
            PassKind::Glass(g) | PassKind::Group(g) => match g.frost {
                Frost::Half if g.soft => BindKind::Tent,
                Frost::Half => BindKind::Half,
                Frost::TwoWay => BindKind::Down,
                Frost::Five | Frost::None => BindKind::Stage,
            },
        }
    }

    fn ensure_bind(&mut self, photo: &wgpu::TextureView, region: Option<&wgpu::TextureView>, kind: BindKind) {
        if self.binds.iter().any(|(k, _)| *k == kind) {
            return;
        }
        let view = |t: &Option<Target>| t.as_ref().expect("frost target made before its bind group").view.clone();
        let adapt = |f: fn(&AdaptTargets) -> &Target| f(self.adapt.as_ref().expect("adaptive targets made before their bind group")).view.clone();
        let dummy = self.dummy.view.clone();
        let aux = match kind {
            BindKind::Stage => dummy.clone(),
            BindKind::Half => view(&self.half),
            BindKind::Tent => view(&self.tent),
            BindKind::Across => view(&self.across),
            BindKind::Down => view(&self.down),
            BindKind::Lum => adapt(|a| &a.lum),
            BindKind::HSum => adapt(|a| &a.hsum),
            BindKind::Blocks => adapt(|a| &a.blocks),
            BindKind::Cols => adapt(|a| &a.cols),
        };
        // The strength pass writes the strength target, so its own bind group holds the dummy there.
        let strength = if kind == BindKind::Cols { dummy.clone() } else { self.strength.1.clone() };
        let region = region.cloned().unwrap_or(dummy);
        let bg = self.kit.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-glass-bg"),
            layout: &self.kit.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.kit.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(photo) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&region) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&aux) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&strength) },
            ],
        });
        self.binds.push((kind, bg));
    }

    /// Stage 5a: makes the backdrop's bind groups for material `p` now (after
    /// [`prepare_backdrop`](Self::prepare_backdrop) and [`prepare`](Self::prepare)).
    pub fn prepare_backdrop_binds(&mut self, p: &GlassParams) {
        let Some((_, bd_view)) = self.backdrop.clone() else { return };
        self.ensure_targets(p.frost, p.soft());
        self.ensure_adapt(p);
        self.reset_binds_for(&bd_view, None);
        for k in kinds_for(p) {
            self.ensure_bind(&bd_view, None, self.bind_kind(k));
        }
    }

    /// How many bind groups this renderer holds (tests).
    pub fn bind_count(&self) -> usize {
        self.binds.len()
    }

    fn bind_of(&self, kind: BindKind) -> &wgpu::BindGroup {
        &self.binds.iter().find(|(k, _)| *k == kind).expect("bind group").1
    }

    /// The target a pass writes.
    fn target_of(&self, k: PassKind, remeasure: bool) -> &wgpu::TextureView {
        fn v(t: &Option<Target>) -> &wgpu::TextureView {
            &t.as_ref().expect("frost target").view
        }
        let a = || self.adapt.as_ref().expect("adaptive targets");
        match k {
            PassKind::Lum => &a().lum.view,
            PassKind::HSum => &a().hsum.view,
            PassKind::VBlock => &a().blocks.view,
            PassKind::Cols => &a().cols.view,
            // Benchmark repeats still measure, while the frost and glass keep using the first repeat's eased T.
            PassKind::Strength if remeasure => &self.ease.next[0].1,
            PassKind::Strength => &self.strength.1,
            PassKind::Half => v(&self.half),
            PassKind::Tent => v(&self.tent),
            PassKind::Across => v(&self.across),
            PassKind::Down => v(&self.down),
            PassKind::Glass(_) | PassKind::Group(_) => &self.canvas_view,
        }
    }
}

fn check_params(p: &GlassParams) -> Result<()> {
    // The transmission: above 0 (x_t would be infinite) and at most 1 (a glass gives no light); NaN fails
    // both comparisons, so it is refused too.
    let t_ok = p.transmission > 0.0 && p.transmission <= 1.0;
    // The contrast: 0 (the fixed transmission) or a ratio of at least 1 (NaN fails both).
    let c_ok = p.contrast == 0.0 || p.contrast >= 1.0;
    if p.repeat == 0 || p.scale <= 0.0 || p.depth <= 0.0 || p.twoway_sigma <= 0.0 || p.ceiling.is_nan() || p.ceiling <= 0.0 || !t_ok || !c_ok {
        bail!(
            "glass parameters out of range: repeat {}, scale {}, depth {}, sigma {}, ceiling {}, transmission {}, contrast {}",
            p.repeat,
            p.scale,
            p.depth,
            p.twoway_sigma,
            p.ceiling,
            p.transmission,
            p.contrast
        );
    }
    Ok(())
}

fn make_canvas(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let canvas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("falcon-glass-canvas"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CANVAS_FORMAT,
        // COPY_SRC only so a test or the offscreen proof can read it back.
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = canvas.create_view(&Default::default());
    (canvas, view)
}

fn make_target(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat) -> Target {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Target { _tex: tex, view }
}

fn make_row(device: &wgpu::Device, label: &str, width: usize, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: width as u32, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn row_texel(texture: &wgpu::Texture, x: u32) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x, y: 0, z: 0 }, ..texture.as_image_copy() }
}

#[cfg(test)]
mod tests;

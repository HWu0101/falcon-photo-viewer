// Falcon glass (trial, 12 November 2026): the per-point arithmetic of
// memory_archive/rounds/2026-11-11_corner_cards_sketches/frost_methods.py `glass()` (and
// `frost_curve.glass_curve` for the frost curve), ported to the GPU.
//
// Colours are composed in encoded space (0..1, as in FemtoVG). Adaptive measurement linearises the
// source colour for luminance. Positions are stage device pixels with pixel centres at i + 0.5
// (Python's `px = xs + 0.5`). The canvas is written with STRAIGHT alpha, because Slint 1.17 imports a
// wgpu texture without `ImageFlags::PREMULTIPLIED` and FemtoVG then multiplies colour by alpha itself
// (vendor/femtovg/src/renderer/params.rs `tex_type`).
//
// Passes (each draws one quad per shape, instanced, into that shape's tile of the pass's target):
//   fs_half   HALF: each half-size texel averages the 4 x 4 device pixels around it, four bilinear stage
//             reads at pixel corners (frost_methods.half_down).
//   fs_tent   HALF SOFT: a 3 x 3 tent over the half-size picture, four bilinear reads at the corners
//             between half-size texels (frost_soften.half_soft's conv_sep(d, [0.25, 0.5, 0.25])).
//   fs_h/fs_v TWOWAY: a Gaussian across, then down, as a centre read plus linear-sampling pairs
//             (frost_methods.f_twoway / frost_soften.gauss).
//   fs_glass  the glass, written into the canvas (frost_methods.glass), plus the outside shadow.
// The adaptive darkened glass measures first (13 November 2026; see "THE ADAPTIVE DARKENED GLASS" below):
//   fs_lum, fs_hsum, fs_vblock, fs_cols, fs_strength, then fs_ease for opted-in shapes.
// FROST, CURVE and PRISM are pipeline constants, so each pipeline carries only its own branches.

struct Globals {
  photo_rect: vec4<f32>,   // where the source texture is drawn on the stage: x, y, w, h (device px)
  region_rect: vec4<f32>,  // the region tile's rectangle, same units (used when outside.w == 1)
  outside: vec4<f32>,      // rgb: the stage colour around the photo; w: 1 when a region tile is bound
  scrim: vec4<f32>,        // rgb + alpha laid over the whole stage (the stale-photo scrim); a = 0 for none
  tint: vec4<f32>,         // rgb: the glass tint (#101010); w: 1 = DIMMER, 0 = the fixed 14 % (FIXED, DIM FIRST + THIN), 2 = no fill (DIM FIRST, the darkened glass)
  look: vec4<f32>,         // x: rim depth (device px), y: refraction, z: scale factor, w: 1 = shadow on
  frost_k: vec4<f32>,      // x: FIVE offset, y: TWOWAY centre weight, z: TWOWAY pair count, w: 1 = sheen
  taps0: vec4<f32>,        // TWOWAY pair offsets 0..3 (device px)
  taps1: vec4<f32>,        // TWOWAY pair offsets 4..7
  weights0: vec4<f32>,     // TWOWAY pair weights 0..3
  weights1: vec4<f32>,     // TWOWAY pair weights 4..7
  shadow: vec4<f32>,       // x: sigma, y: drop (device px), z: strength (alpha), w: 1 - tint floor (step 2)
  sizes: vec4<f32>,        // xy: canvas size, zw: half atlas size (texels; the tent atlas is the same)
  sizes2: vec4<f32>,       // xy: TWOWAY atlas size; z: tint curve shape (1 SMOOTH, 2 LATE, 3 EARLY), w: its width (device px)
  extra: vec4<f32>,         // x: number of shapes, y: frost curve floor, z: curve width (device px), w: light
  hover: vec4<f32>,         // step 3, under the pointer: x SNAP tint, y LIFT stroke, z LIFT shadow (read only where a weight > 0);
                            // w: 1 = DIM FIRST, the stage's highlights compressed on every read (`dim_first`);
                            //    2 = the darkened glass, the stage darkened on every read (`darken`)
  taps2: vec4<f32>,         // stage 5a: TWOWAY pair offsets 8..23
  taps3: vec4<f32>,
  taps4: vec4<f32>,
  taps5: vec4<f32>,
  weights2: vec4<f32>,      // TWOWAY pair weights 8..23
  weights3: vec4<f32>,
  weights4: vec4<f32>,
  weights5: vec4<f32>,
  mat: vec4<f32>,           // stage 5a: x the dim-first ceiling (E_BRIGHT); y 1 = the picture is a copy of the frame
                            // (`photo` = the copy, photo_rect maps its texels, region_rect = the part copied)
  dim: vec4<f32>,           // the darkened glass: x the transmission t, y k = t^(1/2.4), z x_t (glass.rs `darken_consts`);
                            // w: the adaptive glass's Yc(r) (0 = the fixed t in xyz)
  adapt: vec4<f32>,         // x window, y block (device px); z display-rounding ceiling for explicit text lines
  adapt2: vec4<f32>,        // xy: the block atlas's size; zw: the column target's size
  group_tile: vec4<f32>,    // grouped backdrop only: the marker's canvas tile
  group_origin: vec4<f32>,  // xy: frame device pixel at the tile's top-left
};

struct Shape {
  geo: vec4<f32>,          // centre x, y, half width, half height (stage device px)
  misc: vec4<f32>,         // x: corner radius (device px); y: 1 = this shape lies UNDER the scrim (its glass reads the stage without it);
                           // z, w: step 3's SNAP and LIFT weights (this shape's hover amount; 0 = untouched)
  canvas: vec4<f32>,       // the shape's tile in the canvas: x, y, w, h (canvas px)
  org: vec4<f32>,          // xy: stage position of the canvas tile's top-left; zw: same for the half tile
  half: vec4<f32>,         // the half tile in the half atlas (half texels); the tent tile is it inset by 1
  htile: vec4<f32>,        // the TWOWAY across-pass tile in its atlas
  vtile: vec4<f32>,        // the TWOWAY down-pass tile in its atlas
  hv_org: vec4<f32>,       // xy: stage position of htile's top-left; zw: of vtile's
  light: vec4<f32>,        // step 3, the selection glow: the light's centre and half size (stage device px)
  light2: vec4<f32>,       // x: its corner radius, y: its Gaussian sigma (device px), z: strength (0 = none)
  back_a: vec4<f32>,       // step 3, the button backings: the first rectangle's centre and half size (device px)
  back_b: vec4<f32>,       // the second's
  back_k: vec4<f32>,       // x, y: the two levels v; z: the corner radius; w: the cap (0 = no backing)
  rim: vec4<f32>,          // brief 4, T4: x the shape's own rim depth (device px), y its refraction; x 0 = the globals'
                           // z: opacity in a grouped backdrop marker; w: text window width in device px (0: default)
  meas: vec4<f32>,         // the adaptive glass: the whole device pixels the shape covers: x0, y0, w, h
  mtile: vec4<f32>,        // xy: pixel (x0, y0) in the luminance and window atlases; zw: the first block in the block atlas
  tint: vec4<f32>,         // resting tint: encoded rgb and amount; 0 = the original material
};

// The darker patch under a button on the glass (the info panel's Flag and Reject, A/B Compare's Fit and Center, the
// left pill's zoom button: ONE rule for all). A9 (16 November 2026), the owner's "C", after they found the old rule
// flattening the picture under the buttons "like the 1st gen glass": A SOFT SHOULDER ON BRIGHTNESS. The darker tones
// (up to 0.75 v) are untouched; above them the brightness bends smoothly toward a level it never reaches,
// `v + (1 - cap) * 0.55`, so it keeps rising all the way (never one flat level); the three channels are scaled by one
// ratio (the colour kept, no mix toward the grey fill). `glass::backing_shoulder` is its Rust twin. (Until then:
// "Adaptive, held back", a ceiling at v per pixel with a mix toward the tint, `panel_faces.py` mode "adapt".)
fn backing(g: vec3<f32>, p: vec2<f32>, b: vec4<f32>, v: f32, r: f32, cap: f32) -> vec3<f32> {
  if (b.z <= 0.0 || b.w <= 0.0) {
    return g;                                  // a rectangle of no size: no backing (an ON button, brief 4 T3)
  }
  let cov = clamp(0.5 - sd_round_rect(p, b.xy, b.zw, r), 0.0, 1.0);
  if (cov <= 0.0 || cap <= 0.0) {
    return g;
  }
  let l = max((g.r + g.g + g.b) / 3.0, 1e-4);
  let knee = 0.75 * v;
  let top = v + (1.0 - cap) * 0.55;
  var f = l;
  if (l > knee) {
    f = knee + (top - knee) * (1.0 - exp(-(l - knee) / (top - knee)));
  }
  return g * mix(1.0, f / l, cov);
}

// Shapes per draw: glass.rs `MAX_SHAPES` (one value, pinned by `uniform_layout_matches_the_wgsl`). It sizes the shape
// array, the ease requests and the strength row (texel i = shape i).
const MAX_SHAPES: u32 = 32u;

struct Uniforms {
  g: Globals,
  shapes: array<Shape, MAX_SHAPES>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var smp: sampler;          // linear, clamp to edge
@group(0) @binding(2) var photo: texture_2d<f32>;
@group(0) @binding(3) var region: texture_2d<f32>;
@group(0) @binding(4) var aux: texture_2d<f32>;  // the frost the glass reads, or the previous prepass
@group(0) @binding(5) var strength: texture_2d<f32>;  // the adaptive glass: texel i = shape i's (T, P)

// Set from Rust (glass.rs) so each value has one source; none has a default here on purpose.
override FROST: u32;          // 0 HALF, 1 TWOWAY, 2 FIVE, 3 NONE
override CURVE: u32;          // the frost curve: 0 none (uniform frost), 1 SMOOTH, 2 LATE, 3 EARLY
override PRISM: bool;
override LIGHT_INT: f32;      // glass_previews.LIGHT_INT
override BROAD: f32;          // the 0.10 of the faint broad lit bevel
override RIM_BAND: f32;       // 2.5 (logical px) of the lit edge band
override STROKE_W: f32;       // 1.0 (logical px) of the inner stroke
override STROKE_A: f32;       // glass_previews.STROKE_A
override DISPERSION: f32;     // glass_previews.DISPERSION
override TINT_MIN: f32;
override TINT_MAX: f32;
override TINT_FIXED: f32;
override SH_SPAN: f32;        // shadow integration window, in sigmas
override SH_STEPS: u32;       // shadow integration samples

const PI: f32 = 3.141592653589793;
const LUM: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) @interpolate(flat) idx: u32,
};

// Two triangles covering `tile` (target px) of a target of `size` texels.
fn quad(vid: u32, idx: u32, tile: vec4<f32>, size: vec2<f32>) -> VOut {
  let cx = select(0.0, 1.0, vid == 1u || vid == 4u || vid == 5u);
  let cy = select(0.0, 1.0, vid == 2u || vid == 3u || vid == 5u);
  let p = tile.xy + vec2<f32>(cx, cy) * tile.zw;
  var o: VOut;
  o.pos = vec4<f32>(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0);
  o.idx = idx;
  return o;
}

@vertex fn vs_canvas(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, u.shapes[i].canvas, u.g.sizes.xy);
}
@vertex fn vs_group(@builtin(vertex_index) v: u32) -> VOut {
  return quad(v, 0u, u.g.group_tile, u.g.sizes.xy);
}
@vertex fn vs_half(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, u.shapes[i].half, u.g.sizes.zw);
}
@vertex fn vs_tent(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, u.shapes[i].half + vec4<f32>(1.0, 1.0, -2.0, -2.0), u.g.sizes.zw);
}
@vertex fn vs_h(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, u.shapes[i].htile, u.g.sizes2.xy);
}
@vertex fn vs_v(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, u.shapes[i].vtile, u.g.sizes2.xy);
}

// ---------------------------------------------------------------------------------------------
// The stage as Slint draws it under the glass (GLASS-FEASIBILITY section A): the stage colour, the
// photo over it, the region tile over that, then the scrim. Each layer's edge is anti-aliased by the
// pixel-sized box coverage of its rectangle (how FemtoVG's filled rectangle edge looks at 1:1).
fn box_cov(p: vec2<f32>, r: vec4<f32>) -> f32 {
  let lo = clamp(p - r.xy + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
  let hi = clamp(r.xy + r.zw - p + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
  let c = min(lo, hi);
  return c.x * c.y;
}

// The scrim's share for the shape being drawn (1, or 0 for a shape the scrim is laid OVER, so its glass
// must not darken twice); set from the shape at the top of each entry point that reads the stage.
var<private> SCRIM_K: f32;

// Step 3, DIM FIRST (the owner: "the dim should happen earlier in the pipeline and reacts directly to the image
// beneath it not a fill color"; dim_first.py `compress`): the luma (the tint's own weights) is untouched up to
// the knee, then approaches E_BRIGHT (the grey on which white text keeps 3:1) and never passes it; the colour
// is scaled as a whole, so each pixel keeps its hue. Not eased toward the edge.
fn dim_first(col: vec3<f32>) -> vec3<f32> {
  let ceil = u.g.mat.x;
  let l = dot(col, LUM);
  let knee = 0.60 * ceil;
  if (l <= knee) {
    return col;
  }
  let l2 = knee + (ceil - knee) * (1.0 - exp(-(l - knee) / (ceil - knee)));
  return col * (l2 / max(l, 1e-4));
}

// THE DARKENED GLASS (13 November 2026; the owner: "it should dim every brightness, using the correct curve,
// just like how a darkened glass does in real life", and "GLASS 40; GLASS 15"): each channel lets the share t
// of its LIGHT through, enc(lin(x) * t), at every brightness. Exact and cheap, in three pieces that meet
// (glass.rs `darken_pieces`, its CPU twin): above x_t, where lin and enc cancel to a straight line,
// k (x + 0.055) - 0.055; on the linear toe (x <= 0.04045) x t; between them, a thin band of dark values, the
// one place a pow is paid, and only when a channel lies in it. Not eased toward the edge.
// The transmission of the shape being drawn: the material's fixed t, or the adaptive glass's shown T for
// this shape, read ONCE per fragment (`set_dim`, at the top of each entry point that reads the stage, as
// SCRIM_K) with k and x_t derived there, so no read of the stage pays a pow for them.
var<private> DIM_T: f32;
var<private> DIM_K: f32;
var<private> DIM_XT: f32;

fn set_dim(i: u32) {
  if (u.g.dim.w > 0.0) {
    let t = clamp(textureLoad(strength, vec2<i32>(i32(i), 0), 0).r, 1e-4, 1.0);
    DIM_T = t;
    DIM_K = pow(t, 1.0 / 2.4);
    DIM_XT = 1.055 * pow(0.0031308 / t, 1.0 / 2.4) - 0.055;   // enc(0.0031308 / t); t <= 1, so on the power part
  } else {
    DIM_T = u.g.dim.x;
    DIM_K = u.g.dim.y;
    DIM_XT = u.g.dim.z;
  }
}

fn darken(col: vec3<f32>) -> vec3<f32> {
  let t = DIM_T;
  let k = DIM_K;
  let xt = vec3<f32>(DIM_XT);
  var r = select(col * t, k * (col + 0.055) - 0.055, col >= xt);
  let mid = (col > vec3<f32>(0.04045)) & (col < xt);
  if (any(mid)) {
    r = select(r, 12.92 * t * pow((col + 0.055) / 1.055, vec3<f32>(2.4)), mid);
  }
  return r;
}

// The stage's dimming on one read, as the Tint row says (hover.w): the darkened glass, dim first, or none.
fn dim_read(col: vec3<f32>) -> vec3<f32> {
  if (u.g.hover.w > 1.5) {
    return darken(col);
  } else if (u.g.hover.w > 0.5) {
    return dim_first(col);
  }
  return col;
}

// The picture under the glass before any dimming and before the scrim: what the adaptive glass measures.
fn stage_raw(p: vec2<f32>) -> vec3<f32> {
  // Stage 5a, the real backdrop: the picture is a copy of what Slint drew beneath the surface in this
  // frame. Reads clamp to the part that was copied (the frame's edge).
  if (u.g.mat.y > 0.5) {
    let rr = u.g.region_rect;
    let q = clamp(p, rr.xy + vec2<f32>(0.5), rr.xy + rr.zw - vec2<f32>(0.5));
    return textureSampleLevel(photo, smp, (q - u.g.photo_rect.xy) / u.g.photo_rect.zw, 0.0).rgb;
  }
  var col = u.g.outside.rgb;
  let pr = u.g.photo_rect;
  let cp = box_cov(p, pr);
  var cr = 0.0;
  if (u.g.outside.w > 0.5) {
    cr = box_cov(p, u.g.region_rect);
  }
  if (cp > 0.0 && cr < 1.0) {
    col = mix(col, textureSampleLevel(photo, smp, (p - pr.xy) / pr.zw, 0.0).rgb, cp);
  }
  if (cr > 0.0) {
    let rr = u.g.region_rect;
    col = mix(col, textureSampleLevel(region, smp, (p - rr.xy) / rr.zw, 0.0).rgb, cr);
  }
  return col;
}

fn stage(p: vec2<f32>) -> vec3<f32> {
  // The darkened glass or DIM FIRST: on the composed photo / zoom tile / stage colour (or the frame's copy),
  // before the scrim and before any bend or frost (every pass reads the stage through here).
  let col = dim_read(stage_raw(p));
  if (u.g.mat.y > 0.5) {
    return col;                                // the real backdrop: the scrim is in the frame already
  }
  return mix(col, u.g.scrim.rgb, u.g.scrim.a * SCRIM_K);
}

// ---------------------------------------------------------------------------------------------
// THE ADAPTIVE DARKENED GLASS (13 November 2026; the owner: "24px with no cap", "adaptive for menus too").
// Each shape takes the lightest T at which white text keeps its material's contrast r over the BRIGHTEST
// PART under it:
//   L(p)  = relative luminance of stage_raw(p) (Rec.709 weights on the linearised channels)
//   P     = the largest mean of L over a square window of `adapt.x` device px (24 logical px) at every whole
//           pixel position inside the shape's pixels (`meas`); narrower or shorter than the window, the window
//           shrinks to it in that direction. A shape with a text line measures the brightest horizontal
//           window on any row of that line instead (win2).
//   T     = min(1, Yc(r) / max(P, 1e-4)), Yc(r) = (Y(#f7f7f7) + 0.05) / r - 0.05 (`dim.w`); no cap below.
// Exact (the sliding window at every position; glass.rs `brightest_part` is its reference), in the same frame
// as the glass. An opted-in shape eases from its slot's saved T. For a kept big panel (`crate::panel_glass`),
// a closed gate preserves the tile and the slot's values.
//   fs_lum      L of each pixel (light first, then the weights; never an average of encoded values)
//   fs_hsum     the mean of L over the window's width from each position (pairs of texels per bilinear read)
//   fs_vblock   per block of `adapt.y` x `adapt.y` positions, the brightest window (the window's height slid
//               down each column, two reads a step)
//   fs_cols     per block column, the brightest block
//   fs_strength per shape, the brightest column: P, and T into the strength target's texel i
//   fs_ease     per requested shape, the shown T and residual for its slot; drawing needs no readback
// Reads stay inside the shape's pixels, so nothing outside the rectangle and no empty texel enters a mean.
// THE HALF-SIZE MEASURE (the glass quality's Efficient step, 5 December 2026; glass.rs "THE HALF-SIZE MEASURE"):
// with `adapt.w` = 1 the passes work on a measure grid of half the size: each texel the mean of L over 2 x 2 device
// pixels of the shape (2 x 1 on an explicit text line, whose rows stay apart), the window (`adapt.x`, `rim.w`) in
// texels of that grid. `adapt.w` = 0: the grid is the shape's device pixels, exactly as before.
fn lin3(c: vec3<f32>) -> vec3<f32> {
  return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045));
}

// The measure grid's step (device px a texel) and size for shape `sh` (glass.rs `measure_step`, `measure_grid`).
fn mstep(sh: Shape) -> vec2<f32> {
  if (u.g.adapt.w < 0.5) { return vec2<f32>(1.0); }
  return vec2<f32>(2.0, select(2.0, 1.0, sh.rim.w > 0.0));
}
fn grid(sh: Shape) -> vec2<f32> {
  if (u.g.adapt.w < 0.5) { return sh.meas.zw; }
  return select(max(floor(sh.meas.zw / mstep(sh)), vec2<f32>(1.0)), vec2<f32>(0.0), sh.meas.zw <= vec2<f32>(0.0));
}

// The window in each direction for shape `sh`, and how many window positions there are (texels of the grid).
fn win2(sh: Shape) -> vec2<f32> {
  // For an explicit text band, meas covers only its rows. Take the brightest horizontal mean
  // on any of them. The square sliding window remains the default.
  if (sh.rim.w > 0.0) { return min(vec2<f32>(sh.rim.w, 1.0), grid(sh)); }
  return min(vec2<f32>(u.g.adapt.x), grid(sh));
}
fn positions(sh: Shape) -> vec2<f32> {
  return max(grid(sh) - win2(sh) + 1.0, vec2<f32>(0.0));
}
fn blocks_of(sh: Shape) -> vec2<f32> {
  return ceil(positions(sh) / u.g.adapt.y);
}

@vertex fn vs_lum(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return quad(v, i, vec4<f32>(sh.mtile.xy, grid(sh)), u.g.sizes2.xy);
}
@fragment fn fs_lum(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  if (u.g.adapt.w < 0.5) {
    let c = stage_raw(sh.meas.xy + (in.pos.xy - sh.mtile.xy));
    return vec4<f32>(dot(lin3(c), LUM), 0.0, 0.0, 1.0);
  }
  // The half-size grid: the mean of L (each pixel's own, never of encoded values) over this texel's block; a
  // block's pixel past the shape's last (a side of one pixel) reads the last (glass.rs `half_lum`).
  let st = mstep(sh);
  let o = sh.meas.xy + floor(in.pos.xy - sh.mtile.xy) * st + 0.5;
  let last = sh.meas.xy + sh.meas.zw - 0.5;
  var s = 0.0;
  for (var y = 0u; y < u32(st.y); y = y + 1u) {
    for (var x = 0u; x < 2u; x = x + 1u) {
      s = s + dot(lin3(stage_raw(min(o + vec2<f32>(f32(x), f32(y)), last))), LUM);
    }
  }
  return vec4<f32>(s / (2.0 * st.y), 0.0, 0.0, 1.0);
}

@vertex fn vs_hsum(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return quad(v, i, vec4<f32>(sh.mtile.xy, positions(sh).x, grid(sh).y), u.g.sizes2.xy);
}
@fragment fn fs_hsum(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  let wx = u32(win2(sh).x);
  let x0 = floor(in.pos.x);                     // this position's first texel
  let size = u.g.sizes2.xy;
  var s = 0.0;
  for (var j = 0u; j + 1u < wx; j = j + 2u) {
    // Between texels x0 + j and x0 + j + 1: their mean.
    s = s + 2.0 * textureSampleLevel(aux, smp, vec2<f32>(x0 + f32(j) + 1.0, in.pos.y) / size, 0.0).r;
  }
  if ((wx & 1u) == 1u) {
    s = s + textureLoad(aux, vec2<i32>(i32(x0) + i32(wx) - 1, i32(in.pos.y)), 0).r;
  }
  return vec4<f32>(s / f32(wx), 0.0, 0.0, 1.0);
}

@vertex fn vs_vblock(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return quad(v, i, vec4<f32>(sh.mtile.zw, blocks_of(sh)), u.g.adapt2.xy);
}
@fragment fn fs_vblock(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  let b = i32(u.g.adapt.y);
  let wy = i32(win2(sh).y);
  let n = vec2<i32>(positions(sh));
  let blk = vec2<i32>(floor(in.pos.xy - sh.mtile.zw));
  let lo = blk * b;
  let hi = min(lo + vec2<i32>(b), n);
  let base = vec2<i32>(sh.mtile.xy);
  var best = 0.0;
  for (var x = lo.x; x < hi.x; x = x + 1) {
    var s = 0.0;
    for (var k = 0; k < wy; k = k + 1) {
      s = s + textureLoad(aux, base + vec2<i32>(x, lo.y + k), 0).r;
    }
    best = max(best, s);
    for (var y = lo.y + 1; y < hi.y; y = y + 1) {
      s = s + textureLoad(aux, base + vec2<i32>(x, y + wy - 1), 0).r - textureLoad(aux, base + vec2<i32>(x, y - 1), 0).r;
      best = max(best, s);
    }
  }
  return vec4<f32>(best / f32(wy), 0.0, 0.0, 1.0);
}

@vertex fn vs_cols(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return quad(v, i, vec4<f32>(0.0, f32(i), blocks_of(sh).x, 1.0), u.g.adapt2.zw);
}
@fragment fn fs_cols(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  let bx = i32(floor(in.pos.x));
  let ny = i32(blocks_of(sh).y);
  let base = vec2<i32>(sh.mtile.zw);
  var m = 0.0;
  for (var by = 0; by < ny; by = by + 1) {
    m = max(m, textureLoad(aux, base + vec2<i32>(bx, by), 0).r);
  }
  return vec4<f32>(m, 0.0, 0.0, 1.0);
}

@vertex fn vs_strength(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return quad(v, i, vec4<f32>(f32(i), 0.0, 1.0, 1.0), vec2<f32>(f32(MAX_SHAPES), 1.0));
}
@fragment fn fs_strength(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  let nx = i32(blocks_of(sh).x);
  var p = 0.0;
  for (var bx = 0; bx < nx; bx = bx + 1) {
    p = max(p, textureLoad(aux, vec2<i32>(bx, i32(in.idx)), 0).r);
  }
  let ceiling = select(u.g.dim.w, u.g.adapt.z, sh.rim.w > 0.0);
  let t = min(1.0, ceiling / max(p, 1e-4));
  return vec4<f32>(t, p, 0.0, 1.0);
}

// The ease pipeline samples the measured T and the old slot values. The three outputs go to scratch
// attachments at the shape's index, then the encoder copies each result to its shape or surface slot.
struct EaseParams {
  requests: array<vec4<f32>, MAX_SHAPES>,   // slot + 1 (0: none), k_dark, k_clear, snap
  gated: vec4<u32>,                // x: apply the caller's gate
};

@group(0) @binding(6) var<uniform> ease: EaseParams;
@group(0) @binding(7) var ease_state: texture_2d<f32>;
@group(0) @binding(8) var ease_resid: texture_2d<f32>;
// Same binding as the gated vertex entries, used here only by fs_ease.
@group(1) @binding(0) var ease_gate: texture_2d<f32>;

struct Eased {
  @location(0) strength: vec4<f32>,
  @location(1) shown: f32,
  @location(2) residual: f32,
};

@fragment fn fs_ease(in: VOut) -> Eased {
  let request = ease.requests[in.idx];
  if (request.x == 0.0) { discard; }
  let slot = vec2<i32>(i32(request.x) - 1, 0);
  let measured = textureLoad(strength, vec2<i32>(i32(in.idx), 0), 0);
  let shown = textureLoad(ease_state, slot, 0).r;
  if (ease.gated.x != 0u && textureLoad(ease_gate, vec2<i32>(0), 0).r < 0.5) {
    return Eased(measured, shown, textureLoad(ease_resid, slot, 0).r);
  }
  let t = measured.r;
  let k = select(request.z, request.y, t < shown);
  let stepped = shown + (t - shown) * k;
  let snap = 1.0 / 1024.0;
  let next = select(stepped, t, request.w != 0.0 || abs(t - stepped) <= snap);
  return Eased(vec4<f32>(next, measured.gba), next, abs(t - next));
}

// ---------------------------------------------------------------------------------------------
// Prepasses.

// HALF: the half texel whose centre is at stage `c` (= tile origin + 2 x local centre) averages the 4 x 4
// device pixels around `c`: four bilinear reads at the pixel corners c +- (1, 1).
@fragment fn fs_half(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  SCRIM_K = 1.0 - sh.misc.y;
  set_dim(in.idx);
  let c = sh.org.zw + 2.0 * (in.pos.xy - sh.half.xy);
  let v = 0.25 * (stage(c + vec2<f32>(-1.0, -1.0)) + stage(c + vec2<f32>(1.0, -1.0))
                + stage(c + vec2<f32>(-1.0, 1.0)) + stage(c + vec2<f32>(1.0, 1.0)));
  return vec4<f32>(v, 1.0);
}

// HALF SOFT: the tent atlas uses the half atlas's coordinates; four reads at the corners around this
// texel (+- half a texel) give [0.25, 0.5, 0.25] on each axis.
@fragment fn fs_tent(in: VOut) -> @location(0) vec4<f32> {
  let s = u.g.sizes.zw;
  let c = in.pos.xy;
  let v = 0.25 * (textureSampleLevel(aux, smp, (c + vec2<f32>(-0.5, -0.5)) / s, 0.0).rgb
                + textureSampleLevel(aux, smp, (c + vec2<f32>(0.5, -0.5)) / s, 0.0).rgb
                + textureSampleLevel(aux, smp, (c + vec2<f32>(-0.5, 0.5)) / s, 0.0).rgb
                + textureSampleLevel(aux, smp, (c + vec2<f32>(0.5, 0.5)) / s, 0.0).rgb);
  return vec4<f32>(v, 1.0);
}

fn pair_offset(i: u32) -> f32 {
  if (i < 4u) {
    return u.g.taps0[i];
  } else if (i < 8u) {
    return u.g.taps1[i - 4u];
  } else if (i < 12u) {
    return u.g.taps2[i - 8u];
  } else if (i < 16u) {
    return u.g.taps3[i - 12u];
  } else if (i < 20u) {
    return u.g.taps4[i - 16u];
  }
  return u.g.taps5[i - 20u];
}
fn pair_weight(i: u32) -> f32 {
  if (i < 4u) {
    return u.g.weights0[i];
  } else if (i < 8u) {
    return u.g.weights1[i - 4u];
  } else if (i < 12u) {
    return u.g.weights2[i - 8u];
  } else if (i < 16u) {
    return u.g.weights3[i - 12u];
  } else if (i < 20u) {
    return u.g.weights4[i - 16u];
  }
  return u.g.weights5[i - 20u];
}

// TWOWAY, across: the centre read plus `frost_k.z` linear-sampling pairs on each side.
@fragment fn fs_h(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  SCRIM_K = 1.0 - sh.misc.y;
  set_dim(in.idx);
  let p = sh.hv_org.xy + (in.pos.xy - sh.htile.xy);
  var v = u.g.frost_k.y * stage(p);
  let n = u32(u.g.frost_k.z);
  for (var i = 0u; i < n; i = i + 1u) {
    let o = vec2<f32>(pair_offset(i), 0.0);
    v = v + pair_weight(i) * (stage(p - o) + stage(p + o));
  }
  return vec4<f32>(v, 1.0);
}

// TWOWAY, down: the same kernel over the across result (bound as `aux`).
fn hread(sh: Shape, p: vec2<f32>) -> vec3<f32> {
  let t = (p - sh.hv_org.xy + sh.htile.xy) / u.g.sizes2.xy;
  return textureSampleLevel(aux, smp, t, 0.0).rgb;
}
@fragment fn fs_v(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  let p = sh.hv_org.zw + (in.pos.xy - sh.vtile.xy);
  var v = u.g.frost_k.y * hread(sh, p);
  let n = u32(u.g.frost_k.z);
  for (var i = 0u; i < n; i = i + 1u) {
    let o = vec2<f32>(0.0, pair_offset(i));
    v = v + pair_weight(i) * (hread(sh, p - o) + hread(sh, p + o));
  }
  return vec4<f32>(v, 1.0);
}

// ---------------------------------------------------------------------------------------------
// The frost, read at any stage point.
fn half_uv(sh: Shape, q: vec2<f32>) -> vec2<f32> {
  // half texel k's centre sits at stage org + 2k + 1
  return ((q - sh.org.zw) * 0.5 + sh.half.xy) / u.g.sizes.zw;
}

// The frost of the chosen method and softness.
fn frost(sh: Shape, q: vec2<f32>) -> vec3<f32> {
  if (FROST == 0u) {
    return textureSampleLevel(aux, smp, half_uv(sh, q), 0.0).rgb;   // the half (or tent) picture
  } else if (FROST == 1u) {
    let t = (q - sh.hv_org.zw + sh.vtile.xy) / u.g.sizes2.xy;
    return textureSampleLevel(aux, smp, t, 0.0).rgb;
  } else if (FROST == 2u) {
    let o = u.g.frost_k.x;
    return 0.2 * (stage(q) + stage(q + vec2<f32>(-o, -o)) + stage(q + vec2<f32>(o, -o))
                + stage(q + vec2<f32>(-o, o)) + stage(q + vec2<f32>(o, o)));
  }
  return stage(q);
}

// The frost's strength at depth t inside the edge (frost_curve.with_floor): the floor at the edge,
// rising along the curve's shape to 1 at `width`, then uniform.
fn frost_strength(t: f32) -> f32 {
  let k = clamp(t / u.g.extra.z, 0.0, 1.0);
  var s = 1.0;
  if (CURVE == 1u) {
    s = k * k * (3.0 - 2.0 * k);
  } else if (CURVE == 2u) {
    s = k * k * k;
  } else if (CURVE == 3u) {
    let j = 1.0 - k;
    s = 1.0 - j * j * j;
  }
  let f = u.g.extra.y;
  return f + (1.0 - f) * s;
}

// Step 2: the share of the computed tint kept at depth t (tint_shadow.glass): the floor at the edge, rising
// along the frost curve's shape over its width, whatever the frost's own floor. Only called when the floor
// is below 1 (shadow.w > 0); at "Same" the tint is exactly step 1's.
fn tint_strength(t: f32) -> f32 {
  let k = clamp(t / u.g.sizes2.w, 0.0, 1.0);
  var s = k * k * (3.0 - 2.0 * k);
  if (u.g.sizes2.z > 2.5) {
    let j = 1.0 - k;
    s = 1.0 - j * j * j;
  } else if (u.g.sizes2.z > 1.5) {
    s = k * k * k;
  }
  return 1.0 - u.g.shadow.w * (1.0 - s);
}

// The frosted value at q for a point of frost strength w: mix(clear, frost, w), where clear is the stage
// itself at q, read only where w < 1.
fn frosted(sh: Shape, q: vec2<f32>, w: f32) -> vec3<f32> {
  let f = frost(sh, q);
  if (CURVE != 0u) {
    if (w < 1.0) {
      return mix(stage(q), f, w);
    }
  }
  return f;
}

// ---------------------------------------------------------------------------------------------
// Shape maths (glass_previews.sdf_round_rect / sdf_normal).
fn sd_round_rect(p: vec2<f32>, c: vec2<f32>, hs: vec2<f32>, r: f32) -> f32 {
  let q = abs(p - c) - (hs - r);
  let o = max(q, vec2<f32>(0.0));
  return length(o) + min(max(q.x, q.y), 0.0) - r;
}

fn sd_normal(p: vec2<f32>, c: vec2<f32>, hs: vec2<f32>, r: f32) -> vec2<f32> {
  let s = sign(p - c);
  let q = abs(p - c) - (hs - r);
  var n: vec2<f32>;
  if (q.x > 0.0 && q.y > 0.0) {
    n = q;
  } else if (q.x > q.y) {
    n = vec2<f32>(1.0, 0.0);
  } else {
    n = vec2<f32>(0.0, 1.0);
  }
  return s * n / max(length(n), 1e-6);
}

// The soft shadow: a Gaussian (sigma) blur of the filled rounded box, by formula. Exact along x (erf,
// Abramowitz-Stegun 7.1.27); along y a midpoint sum over +-SH_SPAN sigma clipped to the box.
fn erf2(x: vec2<f32>) -> vec2<f32> {
  let s = sign(x);
  let a = abs(x);
  var t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
  t = t * t;
  return s - s / (t * t);
}

fn box_shadow(p: vec2<f32>, c: vec2<f32>, hs: vec2<f32>, r: f32, sigma: f32) -> f32 {
  let pt = p - c;
  let start = clamp(-SH_SPAN * sigma, pt.y - hs.y, pt.y + hs.y);
  let end = clamp(SH_SPAN * sigma, pt.y - hs.y, pt.y + hs.y);
  let step = (end - start) / f32(SH_STEPS);
  let k = sqrt(0.5) / sigma;
  var y = start + step * 0.5;
  var v = 0.0;
  for (var i = 0u; i < SH_STEPS; i = i + 1u) {
    let delta = min(hs.y - r - abs(pt.y - y), 0.0);
    let curved = hs.x - r + sqrt(max(0.0, r * r - delta * delta));
    let e = erf2((pt.x + vec2<f32>(-curved, curved)) * k);
    v = v + 0.5 * (e.y - e.x) * exp(-(y * y) / (2.0 * sigma * sigma)) * step;
    y = y + step;
  }
  return v / (sqrt(2.0 * PI) * sigma);
}

// ---------------------------------------------------------------------------------------------
// The glass (frost_methods.glass), one canvas pixel.
@fragment fn fs_glass(in: VOut) -> @location(0) vec4<f32> {
  let sh = u.shapes[in.idx];
  return glass_at(in.idx, sh, in.pos.xy - sh.canvas.xy + sh.org.xy);
}

// Pieces share one copy of the underlying frame. Each shades its own frost and strength. The marker
// is straight RGBA, so accumulate coverage in premultiplied form and unpremultiply once at the end.
// Every pixel of the marker is written, including gaps newly uncovered by a moving piece.
@fragment fn fs_group(in: VOut) -> @location(0) vec4<f32> {
  let p = in.pos.xy - u.g.group_tile.xy + u.g.group_origin.xy;
  var accum = vec4<f32>(0.0);
  for (var i = 0u; i < u32(u.g.extra.x); i++) {
    let sh = u.shapes[i];
    if (sh.rim.z > 0.0 && all(p >= sh.org.xy) && all(p < sh.org.xy + sh.canvas.zw)) {
      let piece = glass_at(i, sh, p);
      let alpha = piece.a * sh.rim.z;
      accum = vec4<f32>(piece.rgb * alpha, alpha) + accum * (1.0 - alpha);
    }
  }
  if (accum.a > 0.0) { return vec4<f32>(accum.rgb / accum.a, accum.a); }
  return accum;
}

fn glass_at(i: u32, sh: Shape, p: vec2<f32>) -> vec4<f32> {
  SCRIM_K = 1.0 - sh.misc.y;
  set_dim(i);
  let c = sh.geo.xy;
  let hs = sh.geo.zw;
  let r = sh.misc.x;
  let scale = u.g.look.z;
  let d = sd_round_rect(p, c, hs, r);
  let cov = clamp(0.5 - d, 0.0, 1.0);

  // The shadow lies only outside the glass: the previews' `base * (1 - sh * (1 - cov))`.
  var shade = 0.0;
  if (u.g.look.w > 0.5 && cov < 1.0) {
    var strength = u.g.shadow.z;
    if (sh.misc.w > 0.0) {
      strength = mix(strength, u.g.hover.z, sh.misc.w);   // LIFT: the shadow eases to its target
    }
    shade = strength * box_shadow(p - vec2<f32>(0.0, u.g.shadow.y), c, hs, r, u.g.shadow.x);
  }
  if (cov <= 0.0) {
    return vec4<f32>(0.0, 0.0, 0.0, shade);
  }

  // The bend, only in the rim band, inward along the outward normal.
  let t = max(-d, 0.0);
  let n = sd_normal(p, c, hs, r);
  // Brief 4, T4: a shape may have its own (thinner) rim: only the BEND follows it. The frost curve and the
  // tint's easing keep the globals' widths, and the sheen band the panels' rim (`prof_panel`).
  var depth = u.g.look.x;
  var refr = u.g.look.y;
  if (sh.rim.x > 0.0) {
    depth = sh.rim.x;
    refr = sh.rim.y;
  }
  let pr = clamp(1.0 - t / depth, 0.0, 1.0);
  let prof = pr * pr;
  let disp = refr * depth * prof;
  let prp = clamp(1.0 - t / u.g.look.x, 0.0, 1.0);
  let prof_panel = prp * prp;
  var w = 1.0;
  if (CURVE != 0u) {
    w = frost_strength(t);
  }
  let fq = frosted(sh, p - n * disp, w);

  var col = fq;
  if (PRISM) {
    if (prof > 0.0) {
      col.r = frosted(sh, p - n * (disp * (1.0 + 2.0 * DISPERSION)), w).r;
      col.b = frosted(sh, p - n * (disp * (1.0 - 2.0 * DISPERSION)), w).b;
    }
  }

  // The tint: DIMMER sets it from the frosted value at the bent point and nothing else.
  if (sh.tint.w > 0.0) {
    col = mix(col, sh.tint.rgb, sh.tint.w);
  }
  var a = TINT_FIXED;
  if (u.g.tint.w > 1.5) {
    a = 0.0;                                   // DIM FIRST, the darkened glass: no fill colour at all
  } else if (u.g.tint.w > 0.5) {
    a = clamp(1.0 - u.g.mat.x / max(dot(fq, LUM), 1e-3), TINT_MIN, TINT_MAX);
  }
  if (u.g.shadow.w > 0.0) {
    a = a * tint_strength(t);
  }
  if (sh.misc.z > 0.0) {
    a = mix(a, u.g.hover.x, sh.misc.z);   // SNAP: the tint eases to its target over the whole surface
  }
  var g = col * (1.0 - a) + u.g.tint.rgb * a;

  // Step 3, the opened panel's button backings (idle only: never together with the light).
  if (sh.back_k.w > 0.0) {
    g = backing(g, p, sh.back_a, sh.back_k.x, sh.back_k.z, sh.back_k.w);
    g = backing(g, p, sh.back_b, sh.back_k.y, sh.back_k.z, sh.back_k.w);
  }

  // Step 3, the selection glow: a white light UNDER the glass, screened onto its colour (pill_glow.py,
  // LIGHTBOX). The light is the rounded rectangle blurred by a true Gaussian, the same exact-in-x,
  // integrated-in-y formula as the shadow (`box_shadow`), so its soft edge is the sketch's GaussianBlur.
  if (sh.light2.z > 0.0) {
    let lt = sh.light2.z * box_shadow(p, sh.light.xy, sh.light.zw, sh.light2.x, sh.light2.y);
    g = vec3<f32>(1.0) - (vec3<f32>(1.0) - g) * (1.0 - lt);
  }

  // The lit edge and the inner stroke: arithmetic only. `light` scales both (1 = as previewed); the
  // faint sheen across the bend band can be switched off (frost_curve.glass_curve's light and sheen).
  let li = LIGHT_INT * u.g.extra.w;
  let ndl = dot(n, vec2<f32>(-sqrt(0.5), -sqrt(0.5)));
  let band = clamp(1.0 - t / (RIM_BAND * scale), 0.0, 1.0);
  let lit = max(ndl, 0.0);
  let unlit = max(-ndl, 0.0);
  let spec = li * (lit * lit + 0.5 * unlit * unlit) * band + u.g.frost_k.w * BROAD * li * lit * prof_panel;
  // The inner stroke is an area-weighted ring, the formula the blocks' line uses (`panel_glass.wgsl`): the pixel's
  // share that is not past the line's inner side takes the line, so the line weighs the same wherever the edge falls
  // between real pixels (125, 150, 175 %: every side of a panel alike) and its inner side has in-between pixels round
  // a corner. Its outer side is the shape's own coverage (`cov`, below). On whole pixels at 100 % this is the sketch's
  // 1 px row exactly.
  let inner = clamp(0.5 - (d + STROKE_W * scale), 0.0, 1.0);
  var stroke = STROKE_A * u.g.extra.w;
  if (sh.misc.w > 0.0) {
    stroke = mix(stroke, u.g.hover.y, sh.misc.w);   // LIFT: the bright edge line eases to its target
  }
  stroke = stroke * (1.0 - inner);
  let hl = clamp(spec + stroke, 0.0, 1.0);
  g = g * (1.0 - hl) + vec3<f32>(hl);

  // Over the photo this must give the previews' `base * (1 - cov) * (1 - sh * (1 - cov)) + g * cov`.
  let alpha = 1.0 - (1.0 - cov) * (1.0 - shade * (1.0 - cov));
  return vec4<f32>(g * (cov / alpha), alpha);
}

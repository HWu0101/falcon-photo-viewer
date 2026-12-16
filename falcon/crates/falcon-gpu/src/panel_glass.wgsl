// A7 batch 2 (16 November 2026): THE BIG PANELS' BLOCKS (K2b, the owner's pick; the reference is the sketch's
// `tb_blocks.py`). Inside the panel's own encode, after its glass:
//
//   fs_comp   the picture the blocks frost: the frame copy with the panel's glass tile laid over it (straight alpha,
//             as the window shows it: the shadow outside, the glass inside);
//   (the frost: the soft edge's pyramid, sigma 24 logical px, into `fb`; `panel_glass.rs`)
//   fs_lgrid  the frost's relative luminance (light first, Rec.709 weights) at the centre of each cell of 3 logical px
//             over the blocks' area;
//   fs_hgrid  per cell, the sum of the 8 cells to its right (24 logical px);
//   fs_bgrid  per cell, the mean of the 8 x 8 cells from it: the mean over the 24 px window whose top-left corner is
//             that cell's corner (`B`; between cells, bilinear);
//   fs_rows   per block and row of window positions inside its rectangle (whole cells, and the rectangle's own top and
//             bottom rows between cells), the largest B along the row (whole cells, and the rectangle's own left and
//             right ends between cells): the largest of a bilinear surface over a rectangle is at a corner of one of
//             its cells, so these are all the candidates, and the result moves continuously with the rectangle;
//   fs_final  per block, the largest row: P, and T = min(1, Y_cc / P) (`#cccccc` keeps 4.5 : 1 over it);
//   fs_block  each block, instanced, into the canvas tile: its rounded rectangle (8 px corners) cut to the list's
//             view, the frost darkened as a darkened glass at its T, its 1 px white 14 % line just inside the edge.
//
// The app's device has no storage buffers: every table is a texture read with textureLoad.

const MAX_BLOCKS: u32 = 64u;
const ROWS_W: i32 = 1024;

struct U {
  comp_r: vec4<i32>,  // the composite's frame rect (texel 0 = frame px xy)
  copy_o: vec4<i32>,  // xy: the copy's frame origin; zw: the canvas tile's canvas origin
  tile: vec4<i32>,    // the canvas tile's frame rect
  fb_r: vec4<i32>,    // the frost's frame rect (texel 0 = frame px xy)
  grid: vec4<f32>,    // xy: the grid's frame origin; z: a cell (device px); w: cells across
  grid2: vec4<f32>,   // x: cells down; y: the window in cells (8); z: Y_cc; w: blocks
  clip: vec4<f32>,    // the list's view, frame px: x0, y0, x1, y1
  look: vec4<f32>,    // x: corner radius; y: the line's width (device px); z: the line's alpha; w: unused
  cs: vec4<f32>,      // xy: the canvas's size
  blocks: array<vec4<f32>, 64>,  // frame px x, y, w, h
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var t_a: texture_2d<f32>;   // fs_comp: the copy; lgrid: the frost; block: the frost
@group(0) @binding(3) var t_b: texture_2d<f32>;   // fs_comp: the canvas; block: T per block
@group(0) @binding(4) var t_c: texture_2d<f32>;   // the grids (non-filtered reads)

@vertex fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn lin3(c: vec3<f32>) -> vec3<f32> {
  return select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045));
}

fn enc3(l: vec3<f32>) -> vec3<f32> {
  let c = clamp(l, vec3<f32>(0.0), vec3<f32>(1.0));
  return select(c * 12.92, 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c > vec3<f32>(0.0031308));
}

const LUM = vec3<f32>(0.2126, 0.7152, 0.0722);

// ── The composite ─────────────────────────────────────────────────────────────────────────────────
@fragment fn fs_comp(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let f = u.comp_r.xy + vec2<i32>(floor(pos.xy));
  let base = textureLoad(t_a, f - u.copy_o.xy, 0);
  let tl = f - u.tile.xy;
  if (tl.x >= 0 && tl.y >= 0 && tl.x < u.tile.z && tl.y < u.tile.w) {
    let c = textureLoad(t_b, u.copy_o.zw + tl, 0);
    return vec4<f32>(base.rgb * (1.0 - c.a) + c.rgb * c.a, 1.0);
  }
  return vec4<f32>(base.rgb, 1.0);
}

// ── The measure ───────────────────────────────────────────────────────────────────────────────────
fn fb_at(f: vec2<f32>) -> vec3<f32> {
  let size = vec2<f32>(textureDimensions(t_a, 0));
  let q = clamp(f - vec2<f32>(u.fb_r.xy), vec2<f32>(0.5), vec2<f32>(u.fb_r.zw) - vec2<f32>(0.5));
  return textureSampleLevel(t_a, smp, q / size, 0.0).rgb;
}

@fragment fn fs_lgrid(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = floor(pos.xy);
  let f = u.grid.xy + (c + 0.5) * u.grid.z;
  return vec4<f32>(dot(lin3(fb_at(f)), LUM), 0.0, 0.0, 1.0);
}

fn cell(i: i32, j: i32) -> f32 {
  let n = vec2<i32>(i32(u.grid.w), i32(u.grid2.x));
  return textureLoad(t_c, clamp(vec2<i32>(i, j), vec2<i32>(0), n - 1), 0).r;
}

@fragment fn fs_hgrid(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(floor(pos.xy));
  let wn = i32(u.grid2.y);
  var s = 0.0;
  for (var a = 0; a < wn; a = a + 1) {
    s = s + cell(c.x + a, c.y);
  }
  return vec4<f32>(s, 0.0, 0.0, 1.0);
}

@fragment fn fs_bgrid(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = vec2<i32>(floor(pos.xy));
  let wn = i32(u.grid2.y);
  var s = 0.0;
  for (var b = 0; b < wn; b = b + 1) {
    s = s + cell(c.x, c.y + b);
  }
  return vec4<f32>(s / f32(wn * wn), 0.0, 0.0, 1.0);
}

// The window positions a block allows, in cells from the grid's origin: x0, y0, x1, y1 (a window's top-left corner,
// the window inside the block's rectangle cut to the list's view; a rectangle shorter or narrower than the window
// keeps the one position at its start).
fn allowed(k: u32) -> vec4<f32> {
  let b = u.blocks[k];
  let r0 = max(b.xy, u.clip.xy);
  let r1 = min(b.xy + b.zw, u.clip.zw);
  let win = u.grid2.y * u.grid.z;
  let lo = (r0 - u.grid.xy) / u.grid.z;
  let hi = (max(r0, r1 - vec2<f32>(win)) - u.grid.xy) / u.grid.z;
  let top = vec2<f32>(u.grid.w, u.grid2.x) - u.grid2.y;   // the last whole window inside the grid
  return vec4<f32>(clamp(lo, vec2<f32>(0.0), max(top, vec2<f32>(0.0))), clamp(max(lo, hi), vec2<f32>(0.0), max(top, vec2<f32>(0.0))));
}

// B at window position (x, y), cells, bilinear between whole cells (t_c = the B grid).
fn b_at_row(x: f32, j0: i32, fy: f32) -> f32 {
  let i0 = i32(floor(x));
  let fx = x - f32(i0);
  let r0 = mix(cell(i0, j0), cell(i0 + 1, j0), fx);
  if (fy <= 0.0) { return r0; }
  let r1 = mix(cell(i0, j0 + 1), cell(i0 + 1, j0 + 1), fx);
  return mix(r0, r1, fy);
}

// Output texel (r, k): row r of block k's window positions (r = 0 its top, r = n + 1 its bottom, between whole
// cells; 1..n the whole rows between). -1 where there is no such row.
@fragment fn fs_rows(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let r = i32(floor(pos.x));
  let k = u32(floor(pos.y));
  let a = allowed(k);
  let j0 = i32(ceil(a.y));
  let j1 = i32(floor(a.w));
  let n = max(j1 - j0 + 1, 0);
  var y = a.y;
  if (r == n + 1) {
    y = a.w;
  } else if (r >= 1 && r <= n) {
    y = f32(j0 + r - 1);
  } else if (r != 0) {
    return vec4<f32>(-1.0, 0.0, 0.0, 1.0);
  }
  let jy = i32(floor(y));
  let fy = y - f32(jy);
  var m = max(b_at_row(a.x, jy, fy), b_at_row(a.z, jy, fy));
  for (var i = i32(ceil(a.x)); f32(i) <= a.z; i = i + 1) {
    m = max(m, b_at_row(f32(i), jy, fy));
  }
  return vec4<f32>(m, 0.0, 0.0, 1.0);
}

@fragment fn fs_final(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let k = i32(floor(pos.x));
  var p = 0.0;
  let rows = min(i32(u.grid2.x) + 3, ROWS_W);
  for (var r = 0; r < rows; r = r + 1) {
    let v = textureLoad(t_c, vec2<i32>(r, k), 0).r;
    if (v < 0.0) { break; }
    p = max(p, v);
  }
  let t = min(1.0, u.grid2.z / max(p, 1e-4));
  return vec4<f32>(t, p, 0.0, 1.0);
}

// ── The blocks ────────────────────────────────────────────────────────────────────────────────────
struct BOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) @interpolate(flat) k: u32,
};

// Canvas px of frame px f.
fn to_canvas(f: vec2<f32>) -> vec2<f32> {
  return f - vec2<f32>(u.tile.xy) + vec2<f32>(u.copy_o.zw);
}

@vertex fn vs_block(@builtin(vertex_index) v: u32, @builtin(instance_index) k: u32) -> BOut {
  let b = u.blocks[k];
  // The block cut to the list's view and to the tile, whole pixels (the clip is whole pixels too).
  let lo = floor(max(max(b.xy, u.clip.xy), vec2<f32>(u.tile.xy)));
  let hi = ceil(min(min(b.xy + b.zw, u.clip.zw), vec2<f32>(u.tile.xy + u.tile.zw)));
  // Two triangles: (0,0) (1,0) (0,1) / (1,0) (1,1) (0,1)
  let tri = array<vec2<f32>, 6>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
                                vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0));
  let q = tri[v % 6u];
  let f = mix(lo, max(hi, lo), q);
  let cp = to_canvas(f);
  var o: BOut;
  o.pos = vec4<f32>(cp / u.cs.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
  o.k = k;
  return o;
}

fn sd_round_rect(p: vec2<f32>, c: vec2<f32>, hs: vec2<f32>, r: f32) -> f32 {
  let q = abs(p - c) - (hs - r);
  return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment fn fs_block(in: BOut) -> @location(0) vec4<f32> {
  let b = u.blocks[in.k];
  let f = in.pos.xy - vec2<f32>(u.copy_o.zw) + vec2<f32>(u.tile.xy);   // the frame pixel's centre
  let r = min(u.look.x, min(b.z, b.w) * 0.5);
  let d = sd_round_rect(f, b.xy + b.zw * 0.5, b.zw * 0.5, r);
  let cov = clamp(0.5 - d, 0.0, 1.0);
  if (cov <= 0.0) { discard; }
  let t = max(textureLoad(t_b, vec2<i32>(i32(in.k), 0), 0).r, 1e-4);
  var g = enc3(lin3(fb_at(f)) * t);
  // The line just inside the edge, its weight the same wherever the edge falls between device pixels (a block scrolls,
  // and at 125 or 150 % its edge lies on fractions of a pixel): the share of the pixel inside the shape but not past the
  // line is the line; the outer edge keeps the shape's own coverage (`cov`). On whole pixels at 100 % this is exactly the
  // sketch's 1 px row.
  let inner = clamp(0.5 - (d + u.look.y), 0.0, 1.0);
  let a = u.look.z * (1.0 - inner);
  g = g * (1.0 - a) + vec3<f32>(a);
  return vec4<f32>(g, cov);
}

// Falcon's soft edge (A3a, 15 November 2026): a blur whose sigma changes per row, then a shade.
// The definition and the design are in soft_edge.rs's header; this file is the per-texel arithmetic.
//
// Space: every value is an ENCODED colour read as 0..1, never linearised (as glass.wgsl). Each draw
// covers one region (a band's level in an atlas, or the band's rectangle in the target), set by the
// viewport and scissor; the fragment's integer position is its texel. A band's LOCAL frame: row i along
// the depth (0 at the edge), column a across; frame px = map_o.xy + i * map_m.xy + a * map_m.zw.
// Pyramid texel (p, q) of level k covers local rows [p 2^k, (p + 1) 2^k) and columns likewise.
//
//   fs_reduce1  level 1 from the source: [1, 3, 3, 1] / 8 in each axis, as four bilinear reads at exact
//               quarter offsets (mirrored stretches too), or sixteen loads where a footprint straddles
//               the source's edge.
//   fs_reduce   level k from level k - 1 (both regions in an atlas): four bilinear reads.
//   fs_vert0    level 0's vertical Gaussian, from the source (mirrored), at whole-pixel offsets.
//   fs_vert     level k's vertical Gaussian at the row's exact position in the level.
//   fs_horiz    the horizontal Gaussian of a level's vertical result, at whole-texel offsets.
//   fs_compose  per target texel: the rows' level mix (level 0 directly, a reduced level through a cubic
//               B-spline), then the shade; past the fade's end, the source texel itself.
//   fs_mean_parts, fs_mean  a band's mean colour over its changed area, from its smallest pyramid level
//               (each texel weighted by its cell's overlap with the area), in two stages so no fragment
//               loops over more than about 32 texels.

struct Draw {
  map_o: vec4<i32>,    // xy: frame px of local pixel (0, 0); z: the rows the fade changes; w: columns across
  map_m: vec4<i32>,    // xy: frame step of one local row; zw: of one local column
  src_r: vec4<i32>,    // the source's frame rect x, y, w, h (texel = frame px - xy; mirrored outside)
  out_r: vec4<i32>,    // the region drawn: x0, y0 of its first texel; the level column (z) and row (w) that texel is
  in_r: vec4<i32>,     // the region read, the same
  info: vec4<i32>,     // x: level k; y: this level's row-table offset; z: the mix table's offset; w: first band row
  frame_o: vec4<i32>,  // compose: xy = frame px of the target's texel (0, 0)
  span: vec4<i32>,     // mean: level rows [x, y), level columns [z, w)
  tone: vec4<f32>,     // rgb: the tone; w: 2^k
  sizes: vec4<f32>,    // xy: the source texture's size; zw: the input texture's size (for bilinear reads)
  hreg: array<vec4<i32>, 8>, // compose: level k's region in the H atlas (x0, y0, first column, first band row)
  c2: vec4<f32>,       // A7 batch 2 (C2), compose: x a cell (device px); y the rows that take the whole formula; z l1; w s1
  c2b: vec4<f32>,      // x device px per logical px; y 1 when this band takes C2; z the cells
  // SOFTEDGE (5 December 2026): xy the source's texel of the band's frame rect's corner (bands copied to different places
  // of one source, `encode_parts`); z 1 when the compose pass reads a reduced level's B-spline as two bilinear reads.
  opts: vec4<i32>,
};

@group(0) @binding(0) var<uniform> D: Draw;
// Level tables: per row (sigma_v, reach_v, sigma_h, radius_h) in level texels; the mix table: per changed
// row (lower level, its weight, the next level's weight, shade opacity). Fix 0 of the new look's review (16 November
// 2026): held in a 32-bit float texture, ROWS_W entries a texture row (entry n at (n % ROWS_W, n / ROWS_W)), read
// exactly with `textureLoad`, not in a storage buffer: the app's device is asked for the lowest set of limits
// (`falcon_gpu::app_device_limits`), which allows no storage buffer at all.
@group(0) @binding(1) var rows_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var src: texture_2d<f32>;
@group(0) @binding(4) var inp: texture_2d<f32>;
// A7 batch 2 (C2): the shown w along the bar, one texel per 6 px cell (`soft_edge/c2.rs`).
@group(0) @binding(5) var c2w: texture_2d<f32>;

fn c2_cell(c: i32) -> f32 {
  return textureLoad(c2w, vec2<i32>(clamp(c, 0, i32(D.c2b.z) - 1), 0), 0).r;
}

// A7 batch 2 (C2): row i's shade with C2: today's a0 + (a1 - a0) w, above the title bar's bottom only (from there the
// overlay under the stage's controls carries the rest). w = 0 gives a0 exactly.
fn c2_alpha(a0: f32, i: i32, fx: i32) -> f32 {
  if (D.c2b.y < 0.5 || f32(i) >= D.c2.y) { return a0; }
  let d = (f32(i) + 0.5) / D.c2b.x;
  var a1 = 0.0;
  if (d < D.c2.z) {
    let v = 1.0 - d / D.c2.z;
    a1 = D.c2.w * v * v * v;
  }
  let q = (f32(fx) + 0.5) / D.c2.x - 0.5;
  let c0 = i32(floor(q));
  let w = mix(c2_cell(c0), c2_cell(c0 + 1), q - f32(c0));
  return a0 + (a1 - a0) * w;
}

@vertex fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// Whole-sample mirror into [0, n): ... c b | a b c ... (period 2n - 2; n = 1 is constant). It is even
// about 0, so a negative index folds by its magnitude, and `%` only ever sees non-negative operands
// (with a negative dividend this PC's GPU returned wrong texels, measured 15 November).
fn mirror(i: i32, n: i32) -> i32 {
  if (n <= 1) { return 0; }
  let p = 2 * (n - 1);
  var m = abs(i) % p;
  if (m >= n) { m = p - m; }
  return m;
}

const ROWS_W: i32 = 1024;

fn row_at(n: i32) -> vec4<f32> {
  return textureLoad(rows_tex, vec2<i32>(n % ROWS_W, n / ROWS_W), 0);
}

fn frame_of(i: i32, a: i32) -> vec2<i32> {
  return D.map_o.xy + i * D.map_m.xy + a * D.map_m.zw;
}

fn src_at(f: vec2<i32>) -> vec4<f32> {
  let t = vec2<i32>(mirror(f.x - D.src_r.x, D.src_r.z), mirror(f.y - D.src_r.y, D.src_r.w));
  return textureLoad(src, t + D.opts.xy, 0);
}

fn texel(pos: vec4<f32>) -> vec2<i32> {
  return vec2<i32>(floor(pos.xy));
}

fn tap_w(t: i32) -> f32 {
  return select(3.0, 1.0, t == 0 || t == 3);
}

// The source texel index, along the frame axis local axis `step` runs on, of local index j on that axis
// (mirrored). `step` is map_m.xy (the depth axis) or map_m.zw (across); `o` is the frame coordinate of
// local index 0 on that axis.
fn axis_index(j: i32, step: vec2<i32>) -> i32 {
  if (step.x != 0) {
    return mirror(D.map_o.x + j * step.x - D.src_r.x, D.src_r.z);
  }
  return mirror(D.map_o.y + j * step.y - D.src_r.y, D.src_r.w);
}

// Four mirrored indices that are consecutive (in either order) can be read as two bilinear pairs.
fn consecutive(m: vec4<i32>) -> bool {
  let d = m.y - m.x;
  return abs(d) == 1 && m.z - m.y == d && m.w - m.z == d;
}

@fragment fn fs_reduce1(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let px = texel(pos);
  let q = px.x - D.out_r.x + D.out_r.z;
  let p = px.y - D.out_r.y + D.out_r.w;
  // The 4 x 4 local pixels [2p - 1, 2p + 2] x [2q - 1, 2q + 2], as source texel indices along each axis.
  let mi = vec4<i32>(axis_index(2 * p - 1, D.map_m.xy), axis_index(2 * p, D.map_m.xy), axis_index(2 * p + 1, D.map_m.xy), axis_index(2 * p + 2, D.map_m.xy));
  let ma = vec4<i32>(axis_index(2 * q - 1, D.map_m.zw), axis_index(2 * q, D.map_m.zw), axis_index(2 * q + 1, D.map_m.zw), axis_index(2 * q + 2, D.map_m.zw));
  let depth_on_x = D.map_m.x != 0;
  if (consecutive(mi) && consecutive(ma)) {
    // Weights 1 : 3 on (m0, m1) are one bilinear read at m0 + 0.75 (m1 - m0) (texel centres at + 0.5),
    // 3 : 1 on (m2, m3) one at m2 + 0.25 (m3 - m2). Exact: the fractions are quarters. Inside the
    // source, and in a mirrored stretch wholly past an edge, alike.
    // SOFTEDGE: the part's place in the source (`opts.xy`), on the depth's frame axis (oi) and across (oa).
    let oi = select(f32(D.opts.y), f32(D.opts.x), depth_on_x);
    let oa = select(f32(D.opts.x), f32(D.opts.y), depth_on_x);
    let ci = vec2<f32>(f32(mi.x) + 0.75 * f32(mi.y - mi.x), f32(mi.z) + 0.25 * f32(mi.w - mi.z)) + 0.5 + oi;
    let ca = vec2<f32>(f32(ma.x) + 0.75 * f32(ma.y - ma.x), f32(ma.z) + 0.25 * f32(ma.w - ma.z)) + 0.5 + oa;
    var acc = vec4<f32>(0.0);
    for (var s = 0; s < 4; s = s + 1) {
      let a = ci[s & 1];
      let b = ca[(s >> 1u) & 1];
      let xy = select(vec2<f32>(b, a), vec2<f32>(a, b), depth_on_x);
      acc = acc + textureSampleLevel(src, samp, xy / D.sizes.xy, 0.0);
    }
    return acc * 0.25;
  }
  // A texel whose footprint straddles the source's edge: sixteen loads.
  var acc = vec4<f32>(0.0);
  for (var di = 0; di < 4; di = di + 1) {
    for (var da = 0; da < 4; da = da + 1) {
      let xy = select(vec2<i32>(ma[da], mi[di]), vec2<i32>(mi[di], ma[da]), depth_on_x);
      acc = acc + tap_w(di) * tap_w(da) * textureLoad(src, xy + D.opts.xy, 0);
    }
  }
  return acc / 64.0;
}

@fragment fn fs_reduce(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let px = texel(pos);
  let q = px.x - D.out_r.x + D.out_r.z;
  let p = px.y - D.out_r.y + D.out_r.w;
  var acc = vec4<f32>(0.0);
  for (var s = 0; s < 4; s = s + 1) {
    let cq = f32(2 * q) + select(0.25, 1.75, (s & 1) == 1);
    let cp = f32(2 * p) + select(0.25, 1.75, (s & 2) == 2);
    let x = f32(D.in_r.x - D.in_r.z) + cq;
    let y = f32(D.in_r.y - D.in_r.w) + cp;
    acc = acc + textureSampleLevel(inp, samp, vec2<f32>(x, y) / D.sizes.zw, 0.0);
  }
  return acc * 0.25;
}

@fragment fn fs_vert0(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let px = texel(pos);
  let a = px.x - D.out_r.x + D.out_r.z;
  let r = px.y - D.out_r.y;
  let i = D.info.w + r;
  let t = row_at(D.info.y + r);
  if (t.x <= 0.0) { return src_at(frame_of(i, a)); }
  let n = i32(ceil(t.y));
  let inv = 0.5 / (t.x * t.x);
  var acc = vec4<f32>(0.0);
  var ws = 0.0;
  for (var m = -n; m <= n; m = m + 1) {
    let w = exp(-f32(m * m) * inv);
    acc = acc + w * src_at(frame_of(i + m, a));
    ws = ws + w;
  }
  return acc / ws;
}

@fragment fn fs_vert(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let px = texel(pos);
  let q = px.x - D.out_r.x + D.out_r.z;
  let r = px.y - D.out_r.y;
  let i = D.info.w + r;
  let t = row_at(D.info.y + r);
  let y = (f32(i) + 0.5) / D.tone.w - 0.5;
  let m0 = i32(ceil(y - t.y));
  let m1 = i32(floor(y + t.y));
  let inv = 0.5 / (t.x * t.x);
  let x = D.in_r.x + q - D.in_r.z;
  var acc = vec4<f32>(0.0);
  var ws = 0.0;
  for (var m = m0; m <= m1; m = m + 1) {
    let o = y - f32(m);
    let w = exp(-o * o * inv);
    acc = acc + w * textureLoad(inp, vec2<i32>(x, D.in_r.y + m - D.in_r.w), 0);
    ws = ws + w;
  }
  return acc / ws;
}

@fragment fn fs_horiz(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let px = texel(pos);
  let q = px.x - D.out_r.x + D.out_r.z;
  let r = px.y - D.out_r.y;
  let t = row_at(D.info.y + r);
  let y = D.in_r.y + r;
  let x = D.in_r.x + q - D.in_r.z;
  if (t.z <= 0.0) { return textureLoad(inp, vec2<i32>(x, y), 0); }
  let n = i32(t.w);
  let inv = 0.5 / (t.z * t.z);
  var acc = vec4<f32>(0.0);
  var ws = 0.0;
  for (var o = -n; o <= n; o = o + 1) {
    let w = exp(-f32(o * o) * inv);
    acc = acc + w * textureLoad(inp, vec2<i32>(x + o, y), 0);
    ws = ws + w;
  }
  return acc / ws;
}

// Level k's horizontal result at band row i, local column a (k >= 1 through the cubic B-spline).
fn level_at(k: i32, i: i32, a: i32) -> vec4<f32> {
  let g = D.hreg[k];
  let y = g.y + i - g.w;
  if (k == 0) { return textureLoad(inp, vec2<i32>(g.x + a - g.z, y), 0); }
  let x = (f32(a) + 0.5) / f32(1 << u32(k)) - 0.5;
  let n0 = i32(floor(x));
  let f = x - f32(n0);
  let f2 = f * f;
  let f3 = f2 * f;
  let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
  let w1 = (3.0 * f3 - 6.0 * f2 + 4.0) / 6.0;
  let w2 = (-3.0 * f3 + 3.0 * f2 + 3.0 * f + 1.0) / 6.0;
  let w3 = f3 / 6.0;
  let x0 = g.x + n0 - 1 - g.z;
  if (D.opts.z == 1) {
    // SOFTEDGE, the glass quality's Efficient: the same B-spline as two bilinear reads, each pair of weights read at
    // the fraction that gives their ratio (texel centres at + 0.5).
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let yc = (f32(y) + 0.5) / D.sizes.w;
    let a = textureSampleLevel(inp, samp, vec2<f32>((f32(x0) + w1 / g0 + 0.5) / D.sizes.z, yc), 0.0);
    let b = textureSampleLevel(inp, samp, vec2<f32>((f32(x0) + 2.0 + w3 / g1 + 0.5) / D.sizes.z, yc), 0.0);
    return g0 * a + g1 * b;
  }
  return w0 * textureLoad(inp, vec2<i32>(x0, y), 0)
       + w1 * textureLoad(inp, vec2<i32>(x0 + 1, y), 0)
       + w2 * textureLoad(inp, vec2<i32>(x0 + 2, y), 0)
       + w3 * textureLoad(inp, vec2<i32>(x0 + 3, y), 0);
}

@fragment fn fs_compose(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let f = texel(pos) + D.frame_o.xy;
  let rel = f - D.map_o.xy;
  let i = rel.x * D.map_m.x + rel.y * D.map_m.y;
  let a = rel.x * D.map_m.z + rel.y * D.map_m.w;
  if (i >= D.map_o.z) { return src_at(f); }
  let mx = row_at(D.info.z + i);
  var c = vec4<f32>(0.0);
  if (mx.x < 0.0) {
    c = src_at(f);   // no blur on this row: the source itself
  } else {
    let k0 = i32(mx.x);
    if (mx.y > 0.0) { c = mx.y * level_at(k0, i, a); }
    if (mx.z > 0.0) { c = c + mx.z * level_at(k0 + 1, i, a); }
  }
  return vec4<f32>(mix(c.rgb, D.tone.rgb, c2_alpha(mx.w, i, f.x)), c.a);
}

// The share of texel j's cell [j r, (j + 1) r) inside [0, len).
fn overlap(j: i32, r: f32, len: i32) -> f32 {
  let lo = max(f32(j) * r, 0.0);
  let hi = min(f32(j + 1) * r, f32(len));
  return max(hi - lo, 0.0);
}

// Partial j of a band's mean: the footprint's texels t in [j B, (j + 1) B) (row-major over the span; B =
// info.x), each weighted by its cell's share of the area. Out: rgb = their weighted mean, a = the weight
// (shares in 0..1, so a half float holds both).
@fragment fn fs_mean_parts(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let j = texel(pos).x;
  let r = D.tone.w;
  let cols = D.span.w - D.span.z;
  let count = (D.span.y - D.span.x) * cols;
  var acc = vec3<f32>(0.0);
  var n = 0.0;
  for (var t = j * D.info.x; t < min((j + 1) * D.info.x, count); t = t + 1) {
    let p = D.span.x + t / cols;
    let q = D.span.z + t % cols;
    let w = overlap(p, r, D.map_o.z) * overlap(q, r, D.map_o.w) / (r * r);
    acc = acc + w * textureLoad(inp, vec2<i32>(D.in_r.x + q - D.in_r.z, D.in_r.y + p - D.in_r.w), 0).rgb;
    n = n + w;
  }
  if (n <= 0.0) { return vec4<f32>(0.0); }
  return vec4<f32>(acc / n, n);
}

// A band's mean: its partials (info.x of them, in row info.y) weighted by their weights.
@fragment fn fs_mean(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  var acc = vec3<f32>(0.0);
  var n = 0.0;
  for (var j = 0; j < D.info.x; j = j + 1) {
    let v = textureLoad(inp, vec2<i32>(j, D.info.y), 0);
    acc = acc + v.rgb * v.a;
    n = n + v.a;
  }
  return vec4<f32>(acc / max(n, 1e-6), 1.0);
}

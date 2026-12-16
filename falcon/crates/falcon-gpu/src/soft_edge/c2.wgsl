// A7 batch 2 (16 November 2026): C2, the title bar's soft edge deeper and stronger only over bright pictures (the
// owner's pick; the reference is the sketch's `tb_smooth.py`). The brightness along the bar and its eased weight w:
//
//   fs_hbox    per cell c and row y of the bar: the mean of the linear luminance (Rec.709 of the linearised sRGB
//              channels) over a box-wide run of the frame copy centred on the cell's centre;
//   fs_col     per cell: the largest mean over a box x box window inside the bar's rows (a sliding sum down fs_hbox);
//   fs_maxf    the largest of those within `max_r` cells either side (the script's maximum within 48 px);
//   fs_target  their Gaussian along the bar (sigma in cells; the script's 48 px), encoded to 0..255, and the
//              smoothstep from e0 (143.5, where bare #f7f7f7 keeps 3 : 1) to 255: the target w;
//   fs_ease    the shown w eased towards the target with the tone's time constant (k = 1 - exp(-dt / tau)), and
//              snapped to it within `snap` (1/1024), so a dark picture ends at exactly 0 (bit-equal to the built edge);
//   fs_resid   one texel: the largest |target - next| (read back with the tone's mean: a w still easing asks for a
//              frame);
//   fs_overlay the shade from the title bar's bottom (44 px) down to 103 px, as a straight-alpha texture drawn under
//              the stage's controls: alpha (T - a0) / (1 - a0) with T = a0 + (a1 - a0) w, so that with the band's own
//              a0 over it the two give T exactly.
//
// Every target is a 32-bit float texture read with `textureLoad` (the app's device has no storage buffers).

struct U {
  src_r: vec4<i32>,   // the source's frame rect: texel = frame px - xy; w, h its size
  geo: vec4<i32>,     // x: cells; y: the bar's rows (device); z: the box (device px); w: the frame's width (device)
  par: vec4<f32>,     // x: a cell (device px); y: max-filter radius (cells); z: sigma (cells); w: e0 (0..255)
  ease: vec4<f32>,    // x: k; y: snap
  ov: vec4<f32>,      // x: device px per logical px; y: the overlay's first row (device); z: l1 (logical); w: s1
  ov2: vec4<f32>,     // x: the built shade at the edge (0.75); y: the built length (logical, 55)
  tone: vec4<f32>,    // rgb: the tone (encoded)
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var a_tex: texture_2d<f32>;
@group(0) @binding(3) var b_tex: texture_2d<f32>;
// SOFTEDGE: the half-size measure's bilinear reads of `src`.
@group(0) @binding(4) var smp: sampler;

@vertex fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn texel(pos: vec4<f32>) -> vec2<i32> {
  return vec2<i32>(floor(pos.xy));
}

fn lin(e: f32) -> f32 {
  if (e <= 0.04045) { return e / 12.92; }
  return pow((e + 0.055) / 1.055, 2.4);
}

fn enc(l: f32) -> f32 {
  let c = clamp(l, 0.0, 1.0);
  if (c <= 0.0031308) { return c * 12.92; }
  return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn lum_at(x: i32, y: i32) -> f32 {
  let t = vec2<i32>(clamp(x - u.src_r.x, 0, u.src_r.z - 1), clamp(y - u.src_r.y, 0, u.src_r.w - 1));
  let c = textureLoad(src, t, 0).rgb;
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

fn cell_at(t: texture_2d<f32>, c: i32) -> f32 {
  return textureLoad(t, vec2<i32>(clamp(c, 0, u.geo.x - 1), 0), 0).r;
}

@fragment fn fs_hbox(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = texel(pos);
  let b = u.geo.z;
  let cx = i32(round((f32(p.x) + 0.5) * u.par.x));
  let x0 = clamp(cx - b / 2, 0, max(u.geo.w - b, 0));
  var s = 0.0;
  for (var x = x0; x < x0 + b; x = x + 1) {
    s = s + lum_at(x, p.y);
  }
  return vec4<f32>(s / f32(b), 0.0, 0.0, 1.0);
}

// SOFTEDGE (5 December 2026), the glass quality's Efficient: fs_hbox on a half-size picture. Row p.y holds the bar's rows
// 2 p.y and 2 p.y + 1; the box is geo.z points 2 px apart, each the light of a 2 x 2 block's mean colour (ONE bilinear
// read at the block's corner), so the box spans 2 geo.z px as fs_hbox's spans geo.z.
@fragment fn fs_hbox_half(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = texel(pos);
  let b = u.geo.z;
  let cx = i32(round((f32(p.x) + 0.5) * u.par.x));
  let x0 = clamp(cx - b, 0, max(u.geo.w - 2 * b, 0));
  let size = vec2<f32>(textureDimensions(src));
  let lo = vec2<f32>(1.0);
  let hi = vec2<f32>(f32(u.src_r.z), f32(u.src_r.w)) - 1.0;
  var s = 0.0;
  for (var j = 0; j < b; j = j + 1) {
    let t = clamp(vec2<f32>(f32(x0 + 2 * j + 1 - u.src_r.x), f32(2 * p.y + 1 - u.src_r.y)), lo, max(hi, lo));
    let c = textureSampleLevel(src, smp, t / size, 0.0).rgb;
    s = s + 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
  }
  return vec4<f32>(s / f32(b), 0.0, 0.0, 1.0);
}

@fragment fn fs_col(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = texel(pos).x;
  let b = min(u.geo.z, u.geo.y);
  var s = 0.0;
  for (var y = 0; y < b; y = y + 1) {
    s = s + textureLoad(a_tex, vec2<i32>(c, y), 0).r;
  }
  var best = s;
  for (var y = b; y < u.geo.y; y = y + 1) {
    s = s + textureLoad(a_tex, vec2<i32>(c, y), 0).r - textureLoad(a_tex, vec2<i32>(c, y - b), 0).r;
    best = max(best, s);
  }
  return vec4<f32>(best / f32(b), 0.0, 0.0, 1.0);
}

@fragment fn fs_maxf(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = texel(pos).x;
  let r = i32(u.par.y);
  var m = 0.0;
  for (var j = -r; j <= r; j = j + 1) {
    m = max(m, cell_at(a_tex, c + j));
  }
  return vec4<f32>(m, 0.0, 0.0, 1.0);
}

@fragment fn fs_target(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = texel(pos).x;
  let sg = u.par.z;
  let r = i32(ceil(3.0 * sg));
  var acc = 0.0;
  var n = 0.0;
  for (var j = -r; j <= r; j = j + 1) {
    let g = exp(-f32(j * j) / (2.0 * sg * sg));
    acc = acc + g * cell_at(a_tex, c + j);
    n = n + g;
  }
  let e = enc(acc / n) * 255.0;
  let t = clamp((e - u.par.w) / (255.0 - u.par.w), 0.0, 1.0);
  return vec4<f32>(t * t * (3.0 - 2.0 * t), 0.0, 0.0, 1.0);
}

// a_tex: the shown w; b_tex: the target.
@fragment fn fs_ease(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let c = texel(pos).x;
  let s = cell_at(a_tex, c);
  let t = cell_at(b_tex, c);
  var n = s + (t - s) * u.ease.x;
  if (abs(t - n) < u.ease.y) { n = t; }
  return vec4<f32>(n, 0.0, 0.0, 1.0);
}

// a_tex: the target; b_tex: the next w.
@fragment fn fs_resid(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  var m = 0.0;
  for (var c = 0; c < u.geo.x; c = c + 1) {
    m = max(m, abs(cell_at(a_tex, c) - cell_at(b_tex, c)));
  }
  return vec4<f32>(m, 0.0, 0.0, 1.0);
}

// w at frame column x (cells' centres at (c + 0.5) cell; linear between them). a_tex: the shown w.
fn w_at(x: f32) -> f32 {
  let q = (x + 0.5) / u.par.x - 0.5;
  let c0 = i32(floor(q));
  let f = q - f32(c0);
  return mix(cell_at(a_tex, c0), cell_at(a_tex, c0 + 1), f);
}

fn cube(d: f32, len: f32) -> f32 {
  if (d >= len) { return 0.0; }
  let v = 1.0 - d / len;
  return v * v * v;
}

@fragment fn fs_overlay(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = texel(pos);
  let d = (u.ov.y + f32(p.y) + 0.5) / u.ov.x;
  let w = w_at(f32(p.x));
  let a0 = u.ov2.x * cube(d, u.ov2.y);
  let a1 = u.ov.w * cube(d, u.ov.z);
  let t = a0 + (a1 - a0) * w;
  let ao = (t - a0) / max(1.0 - a0, 1e-6);
  return vec4<f32>(u.tone.rgb, clamp(ao, 0.0, 1.0));
}

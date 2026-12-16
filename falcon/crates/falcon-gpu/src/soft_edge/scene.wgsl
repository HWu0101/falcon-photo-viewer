// Falcon's soft edge, the grid's side band's picture (A3c, 15 November 2026): the stage as Slint draws it under
// the grid dock, composed from the photo's own texture (as the scene-fed glass reads it, glass.wgsl's
// `stage_raw`), so the side band needs no flush of the frame. Encoded values throughout (never linearised).
//
// Per target texel: the window's background, the viewing area's stage colour over it, the photo over that and
// its zoomed region tile over the photo, each edge anti-aliased by the pixel-sized box coverage of its
// rectangle (how FemtoVG's filled rectangle edge looks at 1:1); the photo and the tile only inside `clip`
// (the window, or A/B Compare's half A carried under the dock). The bottom show edge's picture (16 November 2026)
// adds Compare's half B and the side band's image over them.

struct U {
  frame_o: vec4<f32>,     // xy: the frame pixel of the target's texel (0, 0)
  base: vec4<f32>,        // rgb: the window's background
  stage: vec4<f32>,       // rgb: the viewing area's colour
  stage_rect: vec4<f32>,  // the viewing area, frame device px: x, y, w, h
  photo_rect: vec4<f32>,  // where the photo is drawn (its own pixels, `contain` placed): x, y, w, h
  region_rect: vec4<f32>, // the zoomed region tile's rectangle
  clip: vec4<f32>,        // the photo and tile are drawn only inside this rectangle
  flags: vec4<f32>,       // x: 1 = a photo; y: 1 = a region tile
  // Fix 1 of the new look's review (16 November 2026): the bottom show edge's picture. A/B Compare's half B, drawn
  // after half A inside its own clip, and a picture laid over the composed stage (the side band as the window shows
  // it there), 1:1 from `overlay_rect`'s corner, at an opacity. Zero for the side band's own picture.
  photo_b_rect: vec4<f32>,
  region_b_rect: vec4<f32>,
  clip_b: vec4<f32>,
  overlay_rect: vec4<f32>, // frame px x, y, w, h of the overlay's texels (0, 0) .. (w, h)
  flags_b: vec4<f32>,      // x: 1 = half B; y: 1 = its region tile; z: 1 = the overlay; w: its opacity
  // B4 (19 November 2026): the bars' ground ramps (`scene::GroundRamp`). ground: x = device px per logical px, y = the
  // frame's height, z = 1 when any ramp is on. Per ramp (0 the title bar's, from the top; 1 the filmstrip's, from the
  // bottom; 2 the grid's, from the left): a = (on, from, len, the curve: 0 cubic, 1 plateau, 2 smoothstep), b = (t, p).
  ground: vec4<f32>,
  ramp_a: array<vec4<f32>, 3>,
  ramp_b: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var smp: sampler;   // linear, clamp to edge
@group(0) @binding(2) var photo: texture_2d<f32>;
@group(0) @binding(3) var region: texture_2d<f32>;
@group(0) @binding(4) var photo_b: texture_2d<f32>;
@group(0) @binding(5) var region_b: texture_2d<f32>;
@group(0) @binding(6) var overlay: texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// `soft_edge::Curve::at`: the share of the edge value at distance d of a band of length l.
fn curve_at(kind: f32, t: f32, p: f32, d: f32, l: f32) -> f32 {
  if (l <= 0.0 || d >= l) {
    return 0.0;
  }
  let w = clamp(1.0 - d / l, 0.0, 1.0);
  if (kind < 0.5) {
    return w * w * w;
  }
  if (kind < 1.5) {
    let x = clamp((l - d) / t, 0.0, 1.0);
    return pow(x, p) * (1.0 + p - p * x);
  }
  return w * w * (3.0 - 2.0 * w);
}

// `scene::GroundRamp::at`, then to the 8 bits the window's ramp image holds.
fn ramp_at(i: u32, d: f32) -> f32 {
  let a = u.ramp_a[i];
  let b = u.ramp_b[i];
  if (a.x < 0.5 || d >= a.z) {
    return 0.0;
  }
  var f = 1.0;
  if (d > a.y) {
    f = curve_at(a.w, b.x, b.y, (d - a.y) * a.z / (a.z - a.y), a.z);
  }
  return round(f * 255.0) / 255.0;
}

fn box_cov(p: vec2<f32>, r: vec4<f32>) -> f32 {
  let lo = clamp(p - r.xy + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
  let hi = clamp(r.xy + r.zw - p + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
  let c = min(lo, hi);
  return c.x * c.y;
}

@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  // The frame pixel's centre.
  let p = u.frame_o.xy + floor(pos.xy) + vec2<f32>(0.5);
  var col = u.base.rgb;
  col = mix(col, u.stage.rgb, box_cov(p, u.stage_rect));
  if (u.ground.z > 0.5) {
    // B4: the bars fade out: the stage's colour with each bar's ground over it at its ramp's opacity.
    let s = u.ground.x;
    let keep = (1.0 - ramp_at(0u, p.y / s)) * (1.0 - ramp_at(1u, (u.ground.y - p.y) / s)) * (1.0 - ramp_at(2u, p.x / s));
    col = mix(u.stage.rgb, u.base.rgb, 1.0 - keep);
  }
  let k = box_cov(p, u.clip);
  if (u.flags.x > 0.5 && k > 0.0) {
    let pr = u.photo_rect;
    var cr = 0.0;
    if (u.flags.y > 0.5) {
      cr = box_cov(p, u.region_rect);
    }
    let cp = box_cov(p, pr);
    if (cp > 0.0 && cr < 1.0) {
      col = mix(col, textureSampleLevel(photo, smp, (p - pr.xy) / pr.zw, 0.0).rgb, cp * k);
    }
    if (cr > 0.0) {
      let rr = u.region_rect;
      col = mix(col, textureSampleLevel(region, smp, (p - rr.xy) / rr.zw, 0.0).rgb, cr * k);
    }
  }
  // Half B, as half A above (its own photo, tile and clip).
  let kb = box_cov(p, u.clip_b);
  if (u.flags_b.x > 0.5 && kb > 0.0) {
    let pb = u.photo_b_rect;
    var crb = 0.0;
    if (u.flags_b.y > 0.5) {
      crb = box_cov(p, u.region_b_rect);
    }
    let cpb = box_cov(p, pb);
    if (cpb > 0.0 && crb < 1.0) {
      col = mix(col, textureSampleLevel(photo_b, smp, (p - pb.xy) / pb.zw, 0.0).rgb, cpb * kb);
    }
    if (crb > 0.0) {
      let rb = u.region_b_rect;
      col = mix(col, textureSampleLevel(region_b, smp, (p - rb.xy) / rb.zw, 0.0).rgb, crb * kb);
    }
  }
  // The overlay, texel for pixel (the window draws it 1:1, `image-rendering: pixelated`).
  if (u.flags_b.z > 0.5) {
    let t = floor(p) - u.overlay_rect.xy;
    if (t.x >= 0.0 && t.y >= 0.0 && t.x < u.overlay_rect.z && t.y < u.overlay_rect.w) {
      col = mix(col, textureLoad(overlay, vec2<i32>(t), 0).rgb, u.flags_b.w);
    }
  }
  return vec4<f32>(col, 1.0);
}

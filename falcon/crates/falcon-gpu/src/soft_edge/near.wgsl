// Falcon's soft edge, B4 (19 November 2026): THE PART OF THE PHOTO NEAREST EACH BAR, its mean colour. One output texel
// per strip (the title bar's, the filmstrip's, the grid's side), each the mean of an even grid of bilinear reads of the
// photo's own texture over the strip's rectangle (texture coordinates). Encoded values throughout (never linearised), as
// the bands' own means. A strip that is off writes 0.

struct U {
  // Per strip: its rectangle in texture coordinates (u0, v0, u1, v1).
  rect: array<vec4<f32>, 3>,
  // Per strip: x = 1 when on, y and z = the grid's columns and rows.
  grid: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var smp: sampler;   // linear, clamp to edge
@group(0) @binding(2) var photo: texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let i = u32(floor(pos.x));
  if (i > 2u) {
    return vec4<f32>(0.0);
  }
  let g = u.grid[i];
  if (g.x < 0.5) {
    return vec4<f32>(0.0);
  }
  let r = u.rect[i];
  let nx = u32(g.y);
  let ny = u32(g.z);
  var sum = vec3<f32>(0.0);
  for (var y = 0u; y < ny; y = y + 1u) {
    let v = mix(r.y, r.w, (f32(y) + 0.5) / f32(ny));
    for (var x = 0u; x < nx; x = x + 1u) {
      let uu = mix(r.x, r.z, (f32(x) + 0.5) / f32(nx));
      sum = sum + textureSampleLevel(photo, smp, vec2<f32>(uu, v), 0.0).rgb;
    }
  }
  return vec4<f32>(sum / f32(nx * ny), 1.0);
}

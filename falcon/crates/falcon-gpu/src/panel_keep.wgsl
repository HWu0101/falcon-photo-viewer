// Job 5 of the laptop work (18 November 2026): A BIG PANEL'S GLASS IS KEPT WHILE NOTHING BENEATH IT CHANGES.
//
// THE COMPARISON. The frame beneath the panel is copied every frame, into one of the surface's two copies in turn;
// this pass compares the new copy with the last frame's over exactly the read rectangle (texel (0, 0) of both is its
// corner) and writes the 1 x 1 flag the gated passes read in their vertex stage: 1 = changed (the panel's glass is made
// again), 0 = unchanged (what was kept is used). Nothing is read back: the CPU never learns the answer.
//
// One vertex (a point) per block of BX x BY texels: it emits a point onto the flag's one pixel when any texel of its
// block differs in any bit (each channel compared as its bits, so no two different values ever compare equal), and
// otherwise a point outside the target, which draws nothing. The flag is cleared to 0 first. `k.r.z` (the CPU key, set
// after every pass of the panel's encoder is recorded and before its submit) forces "changed": vertex 0 then always
// writes, and no block is read.
//
// The app's device has no storage buffers and no compute: a render pass of points is the reduction.

struct K {
  r: vec4<u32>,  // x, y: the read's width and height; z: 1 = changed whatever the pixels; w: unused
};

@group(0) @binding(0) var<uniform> k: K;
@group(0) @binding(1) var now: texture_2d<f32>;
@group(0) @binding(2) var kept: texture_2d<f32>;

const BX: u32 = 8u;
const BY: u32 = 4u;
const ON: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);
const OFF: vec4<f32> = vec4<f32>(-2.0, -2.0, 0.0, 1.0);

@vertex fn vs_cmp(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  if (k.r.z != 0u) {
    return select(OFF, ON, v == 0u);
  }
  let nx = (k.r.x + BX - 1u) / BX;
  let b = vec2<u32>(v % nx, v / nx) * vec2<u32>(BX, BY);
  let e = min(b + vec2<u32>(BX, BY), k.r.xy);
  for (var y = b.y; y < e.y; y = y + 1u) {
    for (var x = b.x; x < e.x; x = x + 1u) {
      let p = vec2<i32>(i32(x), i32(y));
      if (any(bitcast<vec4<u32>>(textureLoad(now, p, 0)) != bitcast<vec4<u32>>(textureLoad(kept, p, 0)))) {
        return ON;
      }
    }
  }
  return OFF;
}

@fragment fn fs_cmp() -> @location(0) vec4<f32> {
  return vec4<f32>(1.0, 1.0, 1.0, 1.0);
}

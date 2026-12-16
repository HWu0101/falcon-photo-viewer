// Job 5 of the laptop work (18 November 2026): A BIG PANEL'S GLASS IS KEPT WHILE NOTHING BENEATH IT CHANGES.
//
// THE CLEAN TILE'S SAVE AND RESTORE. The panel's glass before its blocks (its canvas tile right after the glass pass)
// is kept per surface in a texture of its own, the clean tile. A copy command cannot be skipped on the GPU, so both
// directions are draws whose vertex stage reads the flag (`panel_keep.wgsl`): the save runs when the frame beneath
// CHANGED (the glass was just made again), the restore when it did NOT (the glass passes drew nothing, and the tile
// still holds last frame's blocks over it). Each texel is read with `textureLoad` and written to a target of the same
// format (`Rgba8Unorm`), which gives back exactly the same bytes.

struct B {
  r: vec4<i32>,  // xy: added to the target texel to give the source texel; zw: unused
};

@group(0) @binding(0) var<uniform> b: B;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(1) @binding(0) var gate: texture_2d<f32>;

const OFF: vec4<f32> = vec4<f32>(-2.0, -2.0, 0.0, 1.0);

fn tri(v: u32) -> vec4<f32> {
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// The save: runs when the flag says changed.
@vertex fn vs_changed(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  if (textureLoad(gate, vec2<i32>(0, 0), 0).r < 0.5) {
    return OFF;
  }
  return tri(v);
}

// The restore: runs when the flag says unchanged.
@vertex fn vs_unchanged(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  if (textureLoad(gate, vec2<i32>(0, 0), 0).r >= 0.5) {
    return OFF;
  }
  return tri(v);
}

@fragment fn fs_blit(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  return textureLoad(src, vec2<i32>(floor(pos.xy)) + b.r.xy, 0);
}

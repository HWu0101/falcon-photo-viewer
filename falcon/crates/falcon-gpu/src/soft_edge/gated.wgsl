
// Job 5 of the laptop work (18 November 2026): THE GATED VERTEX STAGE. Appended to this file's text to make a second
// module (`SoftEdgeRenderer::new_gated`, the frosts of a big panel whose glass is kept: `crate::panel_glass`); the bands
// use `SoftEdgeRenderer::new`, whose module, layout, pipelines and bind groups are untouched. `vs`, unless the flag in
// group 1 (`panel_keep.wgsl`: 1 = what lies beneath changed) is 0: then the triangle lands outside the target and the
// draw writes nothing.

@group(1) @binding(0) var gate: texture_2d<f32>;

@vertex fn vs_gated(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
  if (textureLoad(gate, vec2<i32>(0, 0), 0).r < 0.5) {
    return vec4<f32>(-2.0, -2.0, 0.0, 1.0);
  }
  let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
  return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

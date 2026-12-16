
// ---------------------------------------------------------------------------------------------
// Job 5 of the laptop work (18 November 2026): THE GATED VERTEX STAGES. Appended to this file's text to make a second
// module (`GlassKit`'s gated pipelines, for a big panel whose glass is kept: `crate::panel_glass`); the module above
// and every pipeline made from it alone are untouched. Each `_gated` entry is its namesake's quad, unless the flag in
// group 1 (`panel_keep.wgsl`: 1 = what lies beneath changed) is 0: then every vertex lands on one point outside the
// target and the pass draws nothing (its target keeps what it held, unless the pass clears it).

@group(1) @binding(0) var gate: texture_2d<f32>;

fn gated(o: VOut) -> VOut {
  var r = o;
  if (textureLoad(gate, vec2<i32>(0, 0), 0).r < 0.5) {
    r.pos = vec4<f32>(-2.0, -2.0, 0.0, 1.0);
  }
  return r;
}

@vertex fn vs_canvas_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, u.shapes[i].canvas, u.g.sizes.xy));
}
@vertex fn vs_half_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, u.shapes[i].half, u.g.sizes.zw));
}
@vertex fn vs_tent_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, u.shapes[i].half + vec4<f32>(1.0, 1.0, -2.0, -2.0), u.g.sizes.zw));
}
@vertex fn vs_h_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, u.shapes[i].htile, u.g.sizes2.xy));
}
@vertex fn vs_v_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, u.shapes[i].vtile, u.g.sizes2.xy));
}
@vertex fn vs_lum_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return gated(quad(v, i, vec4<f32>(sh.mtile.xy, grid(sh)), u.g.sizes2.xy));
}
@vertex fn vs_hsum_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return gated(quad(v, i, vec4<f32>(sh.mtile.xy, positions(sh).x, grid(sh).y), u.g.sizes2.xy));
}
@vertex fn vs_vblock_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return gated(quad(v, i, vec4<f32>(sh.mtile.zw, blocks_of(sh)), u.g.adapt2.xy));
}
@vertex fn vs_cols_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  let sh = u.shapes[i];
  return gated(quad(v, i, vec4<f32>(0.0, f32(i), blocks_of(sh).x, 1.0), u.g.adapt2.zw));
}
@vertex fn vs_strength_gated(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
  return gated(quad(v, i, vec4<f32>(f32(i), 0.0, 1.0, 1.0), vec2<f32>(f32(MAX_SHAPES), 1.0)));
}

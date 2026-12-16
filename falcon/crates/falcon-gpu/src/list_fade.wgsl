// A7 (16 November 2026; P2 C, the owner's pick: a big panel's list fades out by itself, nothing painted on the glass).
// A row-ramp blit: the panel's own glass under the list's last rows (copied out of the canvas into `src`), written
// into the fade texture with a straight alpha that rises linearly from the fade's top to the list's bottom, at each
// row's centre: (row + 0.5) / rows. Drawn by Slint over the list, it gives, per real pixel, exactly
// glass * (1 - keep) + list * keep. Straight alpha: Slint imports the texture without PREMULTIPLIED (glass.wgsl).
// B4 (19 November 2026; the owner: "use a soft falloff for the top too"): the same pass also writes the list's TOP
// edge when it is shown, the glass under the list's first rows with the same ramp mirrored (rising toward the strip's
// first row). Each strip is one draw in the same pass, under its own scissor; a fragment takes the strip whose rows
// hold it (the strips lie in different bands of the fade texture).

struct Strip {
    // x, y: the strip's origin in the fade texture (px); z: its rows (0: no strip); w: its first row in `src`.
    dst: vec4<f32>,
    // x: 1 for a top edge (the alpha rises toward the strip's first row), 0 for a bottom edge (toward its last).
    mode: vec4<f32>,
};

struct U {
    s: array<Strip, 2>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: U;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let b = u.s[1].dst;
    let s = u.s[select(0u, 1u, b.z > 0.0 && pos.y >= b.y && pos.y < b.y + b.z)];
    let p = vec2<i32>(floor(pos.xy - s.dst.xy));
    let c = textureLoad(src, p + vec2<i32>(0, i32(s.dst.w)), 0);
    let r = select(f32(p.y), s.dst.z - 1.0 - f32(p.y), s.mode.x > 0.5);
    let a = (r + 0.5) / s.dst.z;
    return vec4<f32>(c.rgb, c.a * a);
}

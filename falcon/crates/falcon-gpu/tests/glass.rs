//! The glass trial's shaders on a real GPU: every pipeline variant builds and renders (wgpu's default
//! error handler panics on any validation error), and interior and shadow pixels equal a CPU
//! reworking of the Python's arithmetic (step 3: and the hover looks). Skips, saying so, when the machine has no GPU adapter.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{
    self, CurveShape, Frost, FrostCurve, GlassParams, GlassRenderer, GlassShape, GlassSource, Softness, Tint,
};

const W: usize = 300;
const H: usize = 200;

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

/// A gradient with speckle, as 0..1 floats (rgb) and as the RGBA8 texture.
fn source() -> (Vec<[f32; 3]>, Vec<u8>) {
    let mut s = 99u32;
    let mut px = Vec::with_capacity(W * H);
    let mut bytes = Vec::with_capacity(W * H * 4);
    for y in 0..H {
        for x in 0..W {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (s >> 24) as u8;
            let c = [(x * 255 / W) as u8 ^ (n & 0x3f), (y * 255 / H) as u8, n];
            bytes.extend_from_slice(&[c[0], c[1], c[2], 255]);
            px.push([c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]);
        }
    }
    (px, bytes)
}

fn at(img: &[[f32; 3]], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    let xc = (x - 0.5).clamp(0.0, (w - 1) as f32);
    let yc = (y - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (xc.floor() as usize, yc.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (xc - x0 as f32, yc - y0 as f32);
    let mut o = [0.0; 3];
    for k in 0..3 {
        let r0 = img[y0 * w + x0][k] * (1.0 - fx) + img[y0 * w + x1][k] * fx;
        let r1 = img[y1 * w + x0][k] * (1.0 - fx) + img[y1 * w + x1][k] * fx;
        o[k] = r0 * (1.0 - fy) + r1 * fy;
    }
    o
}

/// frost_methods.half_down (anchor 0): half texel m averages device pixels 2m-1 ..= 2m+2.
fn half_down(a: &[[f32; 3]]) -> (Vec<[f32; 3]>, usize, usize) {
    let (hw, hh) = (W / 2, H / 2);
    let mut d = vec![[0.0; 3]; hw * hh];
    for my in 0..hh {
        for mx in 0..hw {
            let mut s = [0.0; 3];
            for yy in (2 * my as i64 - 1)..=(2 * my as i64 + 2) {
                for xx in (2 * mx as i64 - 1)..=(2 * mx as i64 + 2) {
                    let p = a[(yy.clamp(0, H as i64 - 1) as usize) * W + xx.clamp(0, W as i64 - 1) as usize];
                    for k in 0..3 {
                        s[k] += p[k] / 16.0;
                    }
                }
            }
            d[my * hw + mx] = s;
        }
    }
    (d, hw, hh)
}

fn tent(d: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let k = [0.25f32, 0.5, 0.25];
    let mut o = vec![[0.0; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            for (b, kb) in k.iter().enumerate() {
                for (a, ka) in k.iter().enumerate() {
                    let yy = (y as i64 + b as i64 - 1).clamp(0, h as i64 - 1) as usize;
                    let xx = (x as i64 + a as i64 - 1).clamp(0, w as i64 - 1) as usize;
                    for c in 0..3 {
                        o[y * w + x][c] += ka * kb * d[yy * w + xx][c];
                    }
                }
            }
        }
    }
    o
}

fn read_canvas(device: &wgpu::Device, queue: &wgpu::Queue, r: &GlassRenderer) -> Vec<u8> {
    let (w, h) = r.canvas_size();
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: r.canvas_texture(), mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        out[(y * w * 4) as usize..((y + 1) * w * 4) as usize].copy_from_slice(&data[(y * row) as usize..(y * row + w * 4) as usize]);
    }
    out
}

#[test]
fn glass_renders_every_variant_and_matches_the_python_arithmetic() {
    if !hw_child::run_here(module_path!(), "glass_renders_every_variant_and_matches_the_python_arithmetic") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass: no GPU adapter - skipping");
        return;
    };
    let (img, bytes) = source();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W as u32 * 4), rows_per_image: Some(H as u32) },
        wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
    );
    let view = tex.create_view(&Default::default());
    let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let shapes = [GlassShape { x: 60.0, y: 50.0, w: 180.0, h: 100.0, radius: 18.0 }];
    let cs = glass::canvas_size_for(&shapes, 1.5, 1024);
    let mut r = GlassRenderer::new(&device, cs.0, cs.1).expect("renderer");

    // Every variant builds its pipelines and renders.
    for frost in Frost::ALL {
        for softness in [Softness::Normal, Softness::Soft] {
            for curve in [None, Some(CurveShape::Smooth), Some(CurveShape::Late), Some(CurveShape::Early)] {
                for prism in [false, true] {
                    let p = GlassParams {
                        frost,
                        softness,
                        prism,
                        twoway_sigma: 5.0 / 3.0,
                        curve: curve.map_or(FrostCurve::UNIFORM, |shape| FrostCurve { floor: 0.1, width: 2.0, shape }),
                        ..Default::default()
                    };
                    r.render(&queue, &src, &shapes, &p).expect("render");
                }
            }
        }
    }
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");

    // Interior pixel, far from the rim: no bend, no lit edge, no stroke; only frost and tint.
    let (px, py) = (150usize, 100usize);
    let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
    let tint = glass::GLASS_TINT;
    let (half, hw, hh) = half_down(&img);
    let soft = tent(&half, hw, hh);
    let k = glass::twoway_kernel(1.5);
    let twoway = {
        // separable 9-tap on the pixel grid
        let mut o = [0.0f32; 3];
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let p = img[(py as i32 + dy) as usize * W + (px as i32 + dx) as usize];
                let wgt = k[dx.unsigned_abs() as usize] * k[dy.unsigned_abs() as usize];
                for c in 0..3 {
                    o[c] += wgt * p[c];
                }
            }
        }
        o
    };
    let o = glass::five_offset(1.5);
    let five = {
        let mut f = img[py * W + px];
        for (sx, sy) in [(-o, -o), (o, -o), (-o, o), (o, o)] {
            let s = at(&img, W, H, cx + sx, cy + sy);
            for c in 0..3 {
                f[c] += s[c];
            }
        }
        f.map(|v| v * 0.2)
    };
    let cases: Vec<(&str, GlassParams, [f32; 3])> = vec![
        ("NONE", GlassParams { frost: Frost::None, tint: Tint::Fixed, ..Default::default() }, img[py * W + px]),
        ("HALF", GlassParams { frost: Frost::Half, tint: Tint::Fixed, ..Default::default() }, at(&half, hw, hh, cx / 2.0, cy / 2.0)),
        (
            "HALF SOFT",
            GlassParams { frost: Frost::Half, softness: Softness::Soft, tint: Tint::Fixed, ..Default::default() },
            at(&soft, hw, hh, cx / 2.0, cy / 2.0),
        ),
        ("TWOWAY", GlassParams { frost: Frost::TwoWay, tint: Tint::Fixed, ..Default::default() }, twoway),
        ("FIVE", GlassParams { frost: Frost::Five, tint: Tint::Fixed, ..Default::default() }, five),
        ("NONE DIMMER", GlassParams { frost: Frost::None, tint: Tint::Dimmer, ..Default::default() }, img[py * W + px]),
    ];
    for (name, p, frosted) in cases {
        let tiles = r.render(&queue, &src, &shapes, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r);
        let t = tiles[0];
        let at_canvas = |sx: usize, sy: usize| {
            let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
            let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
            let i = ((y as u32 * cs.0 + x as u32) * 4) as usize;
            [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]]
        };
        let got = at_canvas(px, py);
        let a = glass::tint_alpha(p.tint, glass::lum(frosted));
        for c in 0..3 {
            let want = (frosted[c] * (1.0 - a) + tint[c] * a) * 255.0;
            assert!((got[c] as f32 - want).abs() <= 1.5, "{name}: channel {c} is {} , the arithmetic gives {want:.2}", got[c]);
        }
        assert_eq!(got[3], 255, "{name}: inside is opaque");

        // The shadow 10 px below the bottom edge, in the middle: the box shifted down 6 px ends at
        // y = 156, so the point is 4.5 px past it; along x the box is far wider than sigma 9:
        // alpha = 0.55 x (1 - Phi(4.5 / 9)) = 0.55 x 0.30854.
        let below = at_canvas(px, 160);
        let want = 0.55 * 0.308_537_5 * 255.0;
        assert!((below[3] as f32 - want).abs() <= 1.5, "{name}: shadow alpha {} vs {want:.2}", below[3]);
        assert_eq!(&below[..3], &[0, 0, 0], "{name}: the shadow is black");
        // The tile's corner, far outside the shape: nothing.
        let corner = canvas[((t.canvas[1] * cs.0 + t.canvas[0]) * 4 + 3) as usize];
        assert!(corner <= 1, "{name}: the tile corner's alpha is {corner}");
    }

    // Step 2: the tint at the edge and the shadow's strength reach the shader.
    // FALSIFIER: drop the `a = a * tint_strength(t)` line from fs_glass (or read the floor from the wrong
    // slot) and the rim pixel keeps the full tint; pack `SH_A` instead of `p.shadow_a` and the shadow
    // keeps 55 %.
    // The bottom edge's middle, 6.5 px inside: normal (0, 1), unlit side, outside the 2.5 px lit band and
    // the 1 px stroke, so g = mix(stage(q), tint, a * strength(t)) with q bent upward.
    let (px, py) = (150usize, 143usize);
    let t_in = 150.0 - (py as f32 + 0.5);
    for (floor, sh_a) in [(0.0f32, 0.18f32), (0.3, 0.28), (1.0, glass::SH_A)] {
        let p = GlassParams {
            frost: Frost::None,
            tint: Tint::Fixed,
            curve: FrostCurve { floor: 1.0, width: 2.0, shape: CurveShape::Early },
            tint_floor: floor,
            shadow_a: sh_a,
            ..Default::default()
        };
        let tiles = r.render(&queue, &src, &shapes, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r);
        let t = tiles[0];
        let at_canvas = |sx: usize, sy: usize| {
            let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
            let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
            let i = ((y as u32 * cs.0 + x as u32) * 4) as usize;
            [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]]
        };
        let q = at(&img, W, H, px as f32 + 0.5, py as f32 + 0.5 - glass::displacement(&p, t_in));
        let a = glass::TINT_FIXED * p.tint_strength(t_in);
        if floor < 1.0 {
            assert!(p.tint_strength(t_in) < 0.9, "premise: the point is inside the easing ({})", p.tint_strength(t_in));
        }
        let got = at_canvas(px, py);
        for c in 0..3 {
            let want = (q[c] * (1.0 - a) + tint[c] * a) * 255.0;
            assert!((got[c] as f32 - want).abs() <= 1.5, "tint floor {floor}: channel {c} is {}, the arithmetic gives {want:.2}", got[c]);
        }
        let below = at_canvas(px, 160);
        let want = sh_a * 0.308_537_5 * 255.0;
        assert!((below[3] as f32 - want).abs() <= 1.5, "shadow {sh_a}: alpha {} vs {want:.2}", below[3]);
    }

    // Follow-up: the scrim (the stale-photo state) reaches the glass, and a shape marked as lying under
    // it reads the stage without it. FALSIFIER: drop `* SCRIM_K` from `stage()` (the marked shape is
    // darkened too), or forget to set SCRIM_K in fs_glass (no shape reads the scrim).
    let (px, py) = (150usize, 100usize);
    let scrim = [10.0 / 255.0, 10.0 / 255.0, 10.0 / 255.0, 0.75];
    let src_s = GlassSource { scrim, ..src };
    for (skip, k) in [(0u32, 1.0f32), (1, 0.0)] {
        let p = GlassParams { frost: Frost::None, tint: Tint::Fixed, scrim_skip: skip, ..Default::default() };
        let tiles = r.render(&queue, &src_s, &shapes, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r);
        let t = tiles[0];
        let x = t.canvas[0] as i64 + px as i64 - t.stage_origin[0] as i64;
        let y = t.canvas[1] as i64 + py as i64 - t.stage_origin[1] as i64;
        let i = ((y as u32 * cs.0 + x as u32) * 4) as usize;
        let a = glass::TINT_FIXED;
        for c in 0..3 {
            let stage = img[py * W + px][c] * (1.0 - scrim[3] * k) + scrim[c] * scrim[3] * k;
            let want = (stage * (1.0 - a) + tint[c] * a) * 255.0;
            assert!((canvas[i + c] as f32 - want).abs() <= 1.5, "skip {skip}: channel {c} is {}, want {want:.2}", canvas[i + c]);
        }
    }

    // Step 3, under the pointer: SNAP eases the tint to its target over the whole surface (the interior
    // and the rim alike), LIFT eases the bright edge line and the shadow and leaves the glass itself
    // alone, and a hover amount of 0 (or the NONE look) is byte for byte the glass without them.
    // FALSIFIER: drop the `mix(a, u.g.hover.x, sh.misc.z)` line (SNAP keeps the computed tint), read
    // the shadow's target from the wrong lane (LIFT keeps 18 %), mix the stroke without its weight test
    // (an amount of 0 changes the canvas), or pack a weight into the wrong shape (the second shape
    // reacts instead of the first).
    let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let two = [shapes[0], GlassShape { x: 60.0, y: 160.0, w: 60.0, h: 30.0, radius: 9.0 }];
    let cs2 = glass::canvas_size_for(&two, 1.5, 1024);
    let mut r2 = GlassRenderer::new(&device, cs2.0, cs2.1).expect("renderer");
    let base = GlassParams {
        frost: Frost::None,
        tint: Tint::Fixed,
        curve: FrostCurve { floor: 1.0, width: 2.0, shape: CurveShape::Early },
        tint_floor: 0.3,
        shadow_a: 0.18,
        ..Default::default()
    };
    let shot = |r2: &mut GlassRenderer, p: &GlassParams| {
        let tiles = r2.render(&queue, &src, &two, p).expect("render");
        (tiles, read_canvas(&device, &queue, r2))
    };
    let px_of = |tiles: &[glass::GlassTile], canvas: &[u8], k: usize, sx: usize, sy: usize| {
        let t = tiles[k];
        let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
        let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
        let i = ((y as u32 * cs2.0 + x as u32) * 4) as usize;
        [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]]
    };
    let (rest_tiles, rest) = shot(&mut r2, &base);
    for look in [glass::HoverLook::None, glass::HoverLook::Snap { tint: glass::SNAP_TINT }, glass::HoverLook::Lift { stroke: glass::LIFT_STROKE, shadow: glass::LIFT_SHADOW }] {
        let (_, c0) = shot(&mut r2, &GlassParams { hover_look: look, ..base });
        assert!(c0 == rest, "{look:?} at amount 0 is the glass at rest, byte for byte");
    }
    let mut hover = [0.0; glass::MAX_SHAPES];
    for amount in [1.0f32, 0.5] {
        hover[0] = amount;
        let snap = GlassParams { hover_look: glass::HoverLook::Snap { tint: glass::SNAP_TINT }, hover, ..base };
        let (tiles, canvas) = shot(&mut r2, &snap);
        // The interior: a = mix(0.14, SNAP_TINT, amount).
        let a = glass::TINT_FIXED + (glass::SNAP_TINT - glass::TINT_FIXED) * amount;
        let got = px_of(&tiles, &canvas, 0, 150, 100);
        for c in 0..3 {
            let want = (img[100 * W + 150][c] * (1.0 - a) + tint[c] * a) * 255.0;
            assert!((got[c] as f32 - want).abs() <= 1.5, "SNAP {amount}: channel {c} is {}, want {want:.2}", got[c]);
        }
        // The rim (the tint at the edge eases to 30 % there at rest): the same target at full hover.
        let (rx, ry) = (150usize, 143usize);
        let t_in = 150.0 - (ry as f32 + 0.5);
        let q = at(&img, W, H, rx as f32 + 0.5, ry as f32 + 0.5 - glass::displacement(&base, t_in));
        let a_rest = glass::TINT_FIXED * base.tint_strength(t_in);
        let a = a_rest + (glass::SNAP_TINT - a_rest) * amount;
        let got = px_of(&tiles, &canvas, 0, rx, ry);
        for c in 0..3 {
            let want = (q[c] * (1.0 - a) + tint[c] * a) * 255.0;
            assert!((got[c] as f32 - want).abs() <= 1.5, "SNAP {amount} at the rim: channel {c} is {}, want {want:.2}", got[c]);
        }
        // Only the first shape is under the pointer: the second is as at rest.
        assert_eq!(px_of(&tiles, &canvas, 1, 90, 175), px_of(&rest_tiles, &rest, 1, 90, 175), "SNAP reaches only its own shape");

        let lift = GlassParams { hover_look: glass::HoverLook::Lift { stroke: glass::LIFT_STROKE, shadow: glass::LIFT_SHADOW }, hover, ..base };
        let (tiles, canvas) = shot(&mut r2, &lift);
        assert_eq!(px_of(&tiles, &canvas, 0, 150, 100), px_of(&rest_tiles, &rest, 0, 150, 100), "LIFT leaves the glass alone");
        // The shadow 10 px below the first shape's bottom edge, as in step 1's check (each tile draws only
        // its own shape, so the second shape's shadow never mixes in).
        let sh = 0.18 + (glass::LIFT_SHADOW - 0.18) * amount;
        let below = px_of(&tiles, &canvas, 0, 150, 160);
        let want = sh * 0.308_537_5 * 255.0;
        assert!((below[3] as f32 - want).abs() <= 1.5, "LIFT {amount}: shadow alpha {} vs {want:.2}", below[3]);
        // The bright edge line: the top edge's middle, inside the 1 px stroke (t = 0.5 device px).
        let edge = px_of(&tiles, &canvas, 0, 150, 50);
        let rest_edge = px_of(&rest_tiles, &rest, 0, 150, 50);
        assert!(edge[0] > rest_edge[0] && edge[1] > rest_edge[1] && edge[2] > rest_edge[2], "LIFT {amount}: the edge line brightens: {edge:?} vs {rest_edge:?}");
    }

    // Step 3, the selection glow: a light under the first shape, where its rectangle says. Well inside it
    // the light is the full strength (the Gaussian edge is far away): g = 1 - (1 - glass) * (1 - 0.82);
    // well outside it (but inside the glass) nothing changes; the second shape never lights; and a
    // light of strength 0 is byte for byte the glass without one.
    // FALSIFIER: screen with `g * L` (the middle is darkened, not lit), drop the light's blur (the edge
    // pixel is all or nothing), read the rectangle from the wrong lane (the light lands elsewhere), or
    // test the strength in the wrong shape (the second shape lights).
    let mut lights = [glass::GlassLight::default(); glass::MAX_SHAPES];
    lights[0] = glass::GlassLight { x: 120.0, y: 80.0, w: 90.0, h: 40.0, radius: 15.0, sigma: 3.0, strength: glass::LIGHT_STRENGTH };
    let (lit_tiles, lit) = shot(&mut r2, &GlassParams { lights, ..base });
    let screen = |rest: [u8; 4]| rest.map(|c| (1.0 - (1.0 - c as f32 / 255.0) * (1.0 - glass::LIGHT_STRENGTH)) * 255.0);
    let (mx, my) = (165usize, 100usize); // the light's middle: 45 px from its sides, 20 from top and bottom
    let want = screen(px_of(&rest_tiles, &rest, 0, mx, my));
    let got = px_of(&lit_tiles, &lit, 0, mx, my);
    for c in 0..3 {
        assert!((got[c] as f32 - want[c]).abs() <= 2.0, "the light's middle: channel {c} is {}, want {:.1}", got[c], want[c]);
    }
    assert_eq!(px_of(&lit_tiles, &lit, 0, 80, 100), px_of(&rest_tiles, &rest, 0, 80, 100), "far left of the light: unlit");
    assert_eq!(px_of(&lit_tiles, &lit, 1, 90, 175), px_of(&rest_tiles, &rest, 1, 90, 175), "the other shape: unlit");
    // On the left edge, at its middle: the pixel centre is 0.5 px inside the rectangle, so a Gaussian of
    // sigma 3 gives Phi(0.5 / 3) = 0.5662 of the light there (the far edges are 89.5 px and 20 px away).
    let edge = px_of(&lit_tiles, &lit, 0, 120, 100);
    let part = px_of(&rest_tiles, &rest, 0, 120, 100).map(|c| (1.0 - (1.0 - c as f32 / 255.0) * (1.0 - glass::LIGHT_STRENGTH * 0.5662)) * 255.0);
    for c in 0..3 {
        assert!((edge[c] as f32 - part[c]).abs() <= 2.0, "the light's soft edge: channel {c} is {}, want {:.1}", edge[c], part[c]);
    }
    lights[0].strength = 0.0;
    let (_, none) = shot(&mut r2, &GlassParams { lights, ..base });
    assert!(none == rest, "strength 0 is no light, byte for byte");

    // The buttons' backings (A9, 16 November 2026, the owner's "C": a soft shoulder on brightness): over a stage of
    // three uniform bands (dark, middle, bright), the glass (no frost, a fixed 14 % tint, no curve) under each of two
    // backings becomes `g * f(m) / m`, `f` = `glass::backing_shoulder` with the rectangle's level (0.18, 0.10), `m`
    // the mean of g: the dark band untouched (under the knee), the middle and the bright band bent down with their
    // colour kept (one ratio for the three channels), the bright band still brighter than the middle one. Outside the
    // rectangles nothing changes, and a cap of 0 is byte for byte no backing.
    // FALSIFIER (run): the old ceiling (`a = clamp((m - v) / (m - 16/255), 0, cap)`, mixed toward the tint) put back.
    let bands: [f32; 3] = [0.05, 0.22, 0.95];
    let band_bytes: Vec<u8> = (0..H)
        .flat_map(|_| (0..W).flat_map(move |x| { let c = (bands[x * 3 / W] * 255.0).round() as u8; [c, c, c, 255] }))
        .collect();
    let btex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &btex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &band_bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W as u32 * 4), rows_per_image: Some(H as u32) },
        wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
    );
    let bview = btex.create_view(&Default::default());
    let bsrc = GlassSource { photo: &bview, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let panel = [GlassShape { x: 20.0, y: 20.0, w: 260.0, h: 160.0, radius: 18.0 }];
    let cs3 = glass::canvas_size_for(&panel, 1.5, 1024);
    let mut r3 = GlassRenderer::new(&device, cs3.0, cs3.1).expect("renderer");
    let flat = GlassParams { frost: Frost::None, tint: Tint::Fixed, curve: FrostCurve::UNIFORM, ..Default::default() };
    let shot3 = |r3: &mut GlassRenderer, p: &GlassParams| {
        let tiles = r3.render(&queue, &bsrc, &panel, p).expect("render");
        (tiles, read_canvas(&device, &queue, r3))
    };
    let at3 = |tiles: &[glass::GlassTile], canvas: &[u8], sx: usize, sy: usize| {
        let t = tiles[0];
        let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
        let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
        let i = ((y as u32 * cs3.0 + x as u32) * 4) as usize;
        [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]]
    };
    let (rt, rest3) = shot3(&mut r3, &flat);
    let mut backings = [glass::GlassBacking::default(); glass::MAX_SHAPES];
    backings[0] = glass::GlassBacking {
        rects: [[40.0, 50.0, 220.0, 40.0], [40.0, 110.0, 220.0, 40.0]],
        v: glass::BACKING_V,
        radius: 9.0,
        cap: glass::BACKING_CAP,
    };
    let (bt, backed) = shot3(&mut r3, &GlassParams { backings, ..flat });
    for (row_y, v) in [(70usize, 0.18f32), (130, 0.10)] {
        let mut last = -1.0f32;
        for (bx, what) in [(65usize, "dark"), (150, "middle"), (235, "bright")] {
            let g = px_of_rgb(at3(&rt, &rest3, bx, row_y));
            let m = (g[0] + g[1] + g[2]) / 3.0;
            let k = glass::backing_shoulder(m, v, glass::BACKING_CAP) / m;
            let got = at3(&bt, &backed, bx, row_y);
            for c in 0..3 {
                let want = g[c] * k * 255.0;
                assert!((got[c] as f32 - want).abs() <= 1.5, "backing v {v}, {what} band: channel {c} is {}, want {want:.1} (k {k:.3})", got[c]);
            }
            let gm = (got[0] as f32 + got[1] as f32 + got[2] as f32) / 3.0;
            assert!(gm > last + 2.0, "backing v {v}: the {what} band is not brighter than the band before it ({gm} after {last})");
            last = gm;
            match what {
                "dark" => assert_eq!(k, 1.0, "premise: the dark band lies under the knee"),
                _ => assert!(k < 0.97, "premise: the {what} band is bent down ({k})"),
            }
        }
    }
    assert_eq!(at3(&bt, &backed, 150, 30), at3(&rt, &rest3, 150, 30), "outside the rectangles: unchanged");
    // Brief 4, T4: a shape with its own THIN rim (6 logical px = 9 device px at 1.5x, refraction 1.4) bends
    // over those 9 px and not beyond: 3.5 device px inside its bottom edge the bend is the thin profile's
    // (4.7 px; the panels' rim would bend 14.3 px there); 10.5 px inside there is no bend at all (the panels'
    // 11 px rim, 16.5 device px, would still bend 3.1 px there). Nothing else changes: frost none, fixed tint.
    // FALSIFIER: keep the globals' depth for the bend (10.5 px in still bends), or apply the thin depth to
    // the refraction alone.
    {
        let thin_shape = [GlassShape { x: 60.0, y: 50.0, w: 180.0, h: 100.0, radius: 18.0 }];
        let cs4 = glass::canvas_size_for(&thin_shape, 1.5, 1024);
        let mut r4 = GlassRenderer::new(&device, cs4.0, cs4.1).expect("renderer");
        let mut rims = [glass::ShapeRim::default(); glass::MAX_SHAPES];
        rims[0] = glass::ShapeRim { depth: 6.0, refraction: glass::THIN_REFRACTION };
        let p = GlassParams { frost: Frost::None, tint: Tint::Fixed, curve: FrostCurve::UNIFORM, light: 0.0, sheen: false, rims, ..Default::default() };
        let tiles = r4.render(&queue, &src, &thin_shape, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r4);
        let t = tiles[0];
        let at4 = |sx: usize, sy: usize| {
            let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
            let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
            let i = ((y as u32 * cs4.0 + x as u32) * 4) as usize;
            [canvas[i], canvas[i + 1], canvas[i + 2]]
        };
        let a = glass::TINT_FIXED;
        for (py, bent) in [(146usize, true), (139, false)] {
            let t_in = 150.0 - (py as f32 + 0.5);
            // the thin profile: refraction 1.4 x depth 9 x (1 - t / 9)^2, inward (up from the bottom edge)
            let disp = if bent { let pr = (1.0 - t_in / 9.0).max(0.0); 1.4 * 9.0 * pr * pr } else { 0.0 };
            let q = at(&img, W, H, 150.5, py as f32 + 0.5 - disp);
            // premise: the panels' bend reads a clearly different pixel here
            let pp = (1.0 - t_in / 16.5f32).max(0.0);
            let q_panel = at(&img, W, H, 150.5, py as f32 + 0.5 - 1.4 * 16.5 * pp * pp);
            assert!((0..3).any(|c| ((q[c] - q_panel[c]) * (1.0 - a) * 255.0).abs() > 6.0), "premise at {t_in} px: {q:?} vs {q_panel:?}");
            let got = at4(150, py);
            for c in 0..3 {
                let want = (q[c] * (1.0 - a) + tint[c] * a) * 255.0;
                assert!((got[c] as f32 - want).abs() <= 1.5, "THIN 6, {t_in} px in: channel {c} is {}, want {want:.1}", got[c]);
            }
        }
    }

    // Brief 4, T3: a rectangle of no width (an ON button's) is no backing: the other one alone is drawn.
    // FALSIFIER: drop the size test in `backing()` (a zero-width rectangle still darkens round its middle).
    let mut one_off = backings;
    one_off[0].rects[0] = [150.5, 70.0, 0.0, 26.0]; // its middle on a pixel centre (150.5)
    let (ot, only) = shot3(&mut r3, &GlassParams { backings: one_off, ..flat });
    for (sx, sy) in [(150usize, 70usize), (150, 83), (151, 83), (149, 83)] {
        assert_eq!(at3(&ot, &only, sx, sy), at3(&rt, &rest3, sx, sy), "no backing at the empty rectangle ({sx}, {sy})");
    }
    assert_eq!(at3(&ot, &only, 235, 130), at3(&bt, &backed, 235, 130), "the other rectangle keeps its backing");
    backings[0].cap = 0.0;
    let (_, none3) = shot3(&mut r3, &GlassParams { backings, ..flat });
    assert!(none3 == rest3, "cap 0 is no backing, byte for byte");

    // Step 3, DIM FIRST: over the bright band (0.95 grey, above the ceiling) the glass comes out at or under
    // E_BRIGHT_3 in the middle AND in the bent rim band (the lit edge is set to 0 here so that only the
    // dimming is measured; the rim reads the stage through the same compressed reads); over the dark band
    // (under the knee) the glass is the stage itself: no fill colour. DIM FIRST, THIN TINT adds the 14 %.
    // FALSIFIER: dim after the frost instead of in `stage()` (the half pass reads undimmed values), ease the
    // compression toward the edge (the rim passes the ceiling), or keep a fill in DIM FIRST (the dark band
    // darkens).
    let dim = GlassParams { frost: Frost::Half, softness: Softness::Soft, tint: Tint::DimFirst, light: 0.0, curve: FrostCurve::UNIFORM, ..Default::default() };
    let (dt, dimmed) = shot3(&mut r3, &dim);
    let lum8 = |p: [u8; 4]| glass::lum(px_of_rgb(p));
    let ceil = glass::E_BRIGHT_3 + 1.5 / 255.0;
    for (sx, sy, what) in [(250usize, 100usize, "the middle"), (275, 100, "the rim band (right edge, 4.5 px in)"), (250, 22, "the rim band (top edge, 2.5 px in)")] {
        let l = lum8(at3(&dt, &dimmed, sx, sy));
        assert!(l <= ceil, "DIM FIRST over white, {what}: luma {l:.4} above {:.4}", glass::E_BRIGHT_3);
        assert!(l > glass::E_BRIGHT_3 - 0.08, "DIM FIRST over white, {what}: still light ({l:.4})");
    }
    let dark = at3(&dt, &dimmed, 70, 100);
    let stage_dark = (0.05f32 * 255.0).round();
    for c in 0..3 {
        assert!((dark[c] as f32 - stage_dark).abs() <= 1.0, "DIM FIRST over the dark band: the stage itself, no fill ({dark:?})");
    }
    let (tt, thin) = shot3(&mut r3, &GlassParams { tint: Tint::DimFirstThin, ..dim });
    let dark_thin = at3(&tt, &thin, 70, 100);
    let want = (0.05 * 0.86 + glass::GLASS_TINT[0] * 0.14) * 255.0;
    assert!((dark_thin[0] as f32 - want).abs() <= 1.5, "DIM FIRST, THIN TINT: the 14 % fill ({dark_thin:?} vs {want:.1})");
    // The owner's pair, DIM FIRST with SNAP: at rest no fill (above), and fully under the pointer the dark fill
    // (`SNAP_TINT`, 45 % since 13 November) over the dimmed picture: dark band 0.05 * (1 - a) + tint * a; bright
    // band its dimmed value likewise.
    // FALSIFIER: let DIM FIRST's "no fill" also cancel SNAP (the hovered glass stays unfilled).
    let mut hover = [0.0; glass::MAX_SHAPES];
    hover[0] = 1.0;
    let snap = GlassParams { hover_look: glass::HoverLook::Snap { tint: glass::SNAP_TINT }, hover, ..dim };
    let (st, snapped) = shot3(&mut r3, &snap);
    let d = at3(&st, &snapped, 70, 100);
    let fill = glass::SNAP_TINT;
    let want = (0.05 * (1.0 - fill) + glass::GLASS_TINT[0] * fill) * 255.0;
    assert!((d[0] as f32 - want).abs() <= 1.5, "DIM FIRST + SNAP, dark band: the dark fill ({d:?} vs {want:.1})");
    let rest_b = px_of_rgb(at3(&dt, &dimmed, 250, 100));
    let b = at3(&st, &snapped, 250, 100);
    let want = (rest_b[0] * (1.0 - fill) + glass::GLASS_TINT[0] * fill) * 255.0;
    assert!((b[0] as f32 - want).abs() <= 1.5, "DIM FIRST + SNAP, bright band: the dark fill over the dimmed glass ({b:?} vs {want:.1})");

    // THE DARKENED GLASS (13 November, "GLASS 40; GLASS 15"), the scene-fed route. Over three flat greys
    // (20/255, inside both strengths' band of dark values, where the straight line or the toe's would be off
    // by 1.2 to 2 levels; 128/255; 230/255) the trial's glass (HALF SOFT,
    // no fill, the lit edge off so that only the darkening is measured) is f(grey) = enc(lin(grey) t) to
    // within one 8-bit step, in the middle and in the bent rim band, for t 0.40 and 0.15. Then over a bright
    // ramp (140/255 to white, all above x_t) every interior pixel is f of the stage under it and the ramp's
    // spread inside is the outside's times k (light and shade kept), where DIM FIRST squeezes it flat.
    // FALSIFIER: break a piece of the shader's `darken` (0.04045 as the upper joint, the straight line
    // without its - 0.055), darken only the frame-copy route, ease it toward the edge, or keep a fill.
    let greys = [20u8, 128, 230];
    let grey_bytes: Vec<u8> = (0..H)
        .flat_map(|_| (0..W).flat_map(move |x| { let c = greys[x * 3 / W]; [c, c, c, 255] }))
        .collect();
    let ramp = |x: usize| (140 + x * 115 / (W - 1)) as u8;
    let ramp_bytes: Vec<u8> = (0..H).flat_map(|_| (0..W).flat_map(move |x| { let c = ramp(x); [c, c, c, 255] })).collect();
    let upload = |bytes: &[u8]| {
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W as u32 * 4), rows_per_image: Some(H as u32) },
            wgpu::Extent3d { width: W as u32, height: H as u32, depth_or_array_layers: 1 },
        );
        t
    };
    let (gtex, rtex) = (upload(&grey_bytes), upload(&ramp_bytes));
    let (gview, rview) = (gtex.create_view(&Default::default()), rtex.create_view(&Default::default()));
    let gsrc = GlassSource { photo: &gview, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let rsrc = GlassSource { photo: &rview, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    for t in [glass::PANEL_TRANSMISSION, glass::MENU_TRANSMISSION] {
        let p = GlassParams { tint: Tint::Glass, transmission: t, ..dim };
        let tiles = r3.render(&queue, &gsrc, &panel, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r3);
        for (sx, sy, g, what) in [
            (60usize, 100usize, greys[0], "dark grey (the band of dark values), the middle"),
            (150, 100, greys[1], "middle grey, the middle"),
            (235, 100, greys[2], "bright grey, the middle"),
            (150, 22, greys[1], "middle grey, the rim band (top edge, 2.5 px in)"),
            (275, 100, greys[2], "bright grey, the rim band (right edge, 4.5 px in)"),
        ] {
            let got = at3(&tiles, &canvas, sx, sy);
            let want = glass::darken(f64::from(g) / 255.0, f64::from(t)) * 255.0;
            for (c, v) in got.iter().take(3).enumerate() {
                assert!((f64::from(*v) - want).abs() <= 1.0, "darkened glass {t}, {what}: channel {c} is {v}, want {want:.2}");
            }
            assert_eq!(got[3], 255, "darkened glass {t}, {what}: inside the glass");
        }
        // The bright ramp: every interior pixel of the middle row, and the spread.
        let tiles = r3.render(&queue, &rsrc, &panel, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r3);
        let k = glass::darken_consts(t)[1];
        let (x0, x1) = (45usize, 255usize);
        for x in x0..=x1 {
            let got = at3(&tiles, &canvas, x, 100)[1];
            let want = glass::darken(f64::from(ramp(x)) / 255.0, f64::from(t)) * 255.0;
            assert!((f64::from(got) - want).abs() <= 1.5, "darkened glass {t} over the ramp at x {x}: {got}, want {want:.2}");
        }
        let inside = f32::from(at3(&tiles, &canvas, x1, 100)[1]) - f32::from(at3(&tiles, &canvas, x0, 100)[1]);
        let outside = f32::from(ramp(x1)) - f32::from(ramp(x0));
        assert!((inside - k * outside).abs() <= 2.0, "darkened glass {t}: the spread inside {inside} is k {k} x the outside's {outside}");
        let dtiles = r3.render(&queue, &rsrc, &panel, &GlassParams { tint: Tint::DimFirst, ..p }).expect("render");
        let dcanvas = read_canvas(&device, &queue, &r3);
        let squeezed = f32::from(at3(&dtiles, &dcanvas, x1, 100)[1]) - f32::from(at3(&dtiles, &dcanvas, x0, 100)[1]);
        assert!(squeezed * 2.0 < inside, "premise: DIM FIRST squeezes the same ramp ({squeezed} levels against {inside})");
        eprintln!("darkened glass {t}: ramp spread outside {outside}, inside {inside} (k x outside = {:.1}), dim first {squeezed}", k * outside);
    }

    // THE DARK FILL AT 45 % (13 November, the owner chose FILL 45: "the 75%->45% applies to all"), the
    // scene-fed route. A surface with its hover amount held at 1 under SNAP (the big panels and the opened
    // panel's Full view at rest; any glass fully under the pointer) reads, in its interior, the darkened glass
    // under it times 0.55 plus the fill colour times 0.45, within one 8-bit level, over the three greys, for
    // both materials' darkening.
    // FALSIFIER (run): `SNAP_TINT` back at 0.75 and this fails.
    let mut held = [0.0; glass::MAX_SHAPES];
    held[0] = 1.0;
    for t in [glass::PANEL_TRANSMISSION, glass::MENU_TRANSMISSION] {
        let p = GlassParams { tint: Tint::Glass, transmission: t, hover_look: glass::HoverLook::Snap { tint: glass::SNAP_TINT }, hover: held, ..dim };
        let tiles = r3.render(&queue, &gsrc, &panel, &p).expect("render");
        let canvas = read_canvas(&device, &queue, &r3);
        for (sx, g) in [(60usize, greys[0]), (150, greys[1]), (235, greys[2])] {
            let got = at3(&tiles, &canvas, sx, 100);
            let dimmed = glass::darken(f64::from(g) / 255.0, f64::from(t));
            for (c, v) in got.iter().take(3).enumerate() {
                let want = (dimmed * 0.55 + f64::from(glass::GLASS_TINT[c]) * 0.45) * 255.0;
                assert!((f64::from(*v) - want).abs() <= 1.0, "the dark fill over grey {g} ({t}): channel {c} is {v}, want {want:.2}");
            }
        }
    }
}

fn px_of_rgb(p: [u8; 4]) -> [f32; 3] {
    [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]
}

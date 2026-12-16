//! Stage 5a of the glass trial (`memory_archive/rounds/2026-11-12_glass_trial/BRIEF-5.md`, C1): the
//! backdrop-fed glass on a real GPU. One shape over the same photo through both paths (the scene model,
//! which reads the photo texture, and the real backdrop, which copies the frame Slint drew) gives the
//! same pixels; the menus' material and the pills' share one kit, built ahead of their first draw; a
//! backdrop draw keeps every other tile of the canvas. Skips, saying so, when the machine has no GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{
    self, CurveShape, Frost, FrostCurve, GlassKit, GlassParams, GlassRenderer, GlassShape, GlassSource, Softness, Tint,
};

const W: u32 = 300;
const H: u32 = 200;

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

/// A gradient with speckle (RGBA8): enough detail that a misplaced read shows.
fn photo_bytes() -> Vec<u8> {
    let mut s = 7u32;
    let mut bytes = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (s >> 24) as u8;
            bytes.extend_from_slice(&[(x * 255 / W) as u8 ^ (n & 0x3f), (y * 255 / H) as u8, n | 0x80, 255]);
        }
    }
    bytes
}

fn texture(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, usage: wgpu::TextureUsages, rgba: &[u8]) -> wgpu::Texture {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = if format == wgpu::TextureFormat::Bgra8Unorm {
        rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    } else {
        rgba.to_vec()
    };
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W * 4), rows_per_image: Some(H) },
        wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
    );
    tex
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

fn tile(px: &[u8], canvas_w: u32, t: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    for y in t[1]..t[1] + t[3] {
        let at = ((y * canvas_w + t[0]) * 4) as usize;
        out.extend_from_slice(&px[at..at + (t[2] * 4) as usize]);
    }
    out
}

/// The panels' and pills' glass as the trial starts it (HALF SOFT, the wide early curve to 10 %, lit
/// edge half, no sheen, the darkened glass at 40 % (13 November; DIM FIRST before), tint 30 % at the
/// edge, shadow 18 %).
fn panels() -> GlassParams {
    GlassParams {
        frost: Frost::Half,
        softness: Softness::Soft,
        curve: FrostCurve { floor: 0.10, width: 2.0, shape: CurveShape::Early },
        light: 0.5,
        sheen: false,
        tint: Tint::Glass,
        tint_floor: 0.3,
        shadow_a: 0.18,
        transmission: glass::PANEL_TRANSMISSION,
        ..Default::default()
    }
}

/// The menus' material: the same glass with frost x2 (a 2.7 logical px Gaussian) and the darker glass
/// (15 % of the light; dim 7 on the older steps).
fn menus() -> GlassParams {
    GlassParams {
        frost: Frost::TwoWay,
        twoway_sigma: glass::MENU_FROST_SIGMA,
        ceiling: glass::ceiling_for(glass::MENU_RATIO),
        transmission: glass::MENU_TRANSMISSION,
        ..panels()
    }
}

/// THE TWO-PATH PROOF (brief 5, C0). The same shape over the same photo, through the scene model (the
/// photo texture, drawn 1:1 at the stage's origin) and through the real backdrop (the frame holding
/// exactly those pixels, copied), must give the same tile. Tolerance: one level in 255 per channel,
/// on at most 1 % of the tile's pixels. Why any: the two paths address the same texels through
/// different arithmetic (texel = p / 300 in one, (p - 54) / copy width in the other), which can move a
/// bilinear weight by about 1e-4 of a texel; a misplaced or misread picture differs by tens of levels
/// over thousands of pixels. Both materials; the frame in both window formats. Fails if the backdrop
/// path reads the wrong place, the wrong channel order, or another material's numbers.
#[test]
fn one_shape_through_both_paths_gives_the_same_glass() {
    if !hw_child::run_here(module_path!(), "one_shape_through_both_paths_gives_the_same_glass") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass backdrop: no GPU adapter - skipping");
        return;
    };
    let rgba = photo_bytes();
    let photo = texture(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING, &rgba);
    let view = photo.create_view(&Default::default());
    let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, W as f32, H as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let shape = GlassShape { x: 60.0, y: 50.0, w: 180.0, h: 100.0, radius: 18.0 };
    let cs = glass::canvas_size_for(&[shape], 1.5, 1024);
    let kit = GlassKit::new(&device);
    let mut scene = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    let mut real = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm] {
        let frame = texture(&device, &queue, format, wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT, &rgba);
        let older = |p: GlassParams| GlassParams { tint: Tint::DimFirst, ..p };
        for (name, p) in
            [("panels", panels()), ("menus", menus()), ("panels, dim first", older(panels())), ("menus, dim first", older(menus()))]
        {
            let tiles = scene.render(&queue, &src, &[shape], &p).expect("scene render");
            let a = read_canvas(&device, &queue, &scene);
            let mut enc = device.create_command_encoder(&Default::default());
            let lay = real.encode_backdrop(&queue, &mut enc, &frame, &shape, [0, 0], &p, None).expect("backdrop");
            queue.submit([enc.finish()]);
            let b = read_canvas(&device, &queue, &real);
            assert_eq!(lay.canvas, tiles[0].canvas, "{name}: the same tile");
            let (ta, tb) = (tile(&a, cs.0, tiles[0].canvas), tile(&b, cs.0, lay.canvas));
            let px = ta.len() / 4;
            let (mut differ, mut max) = (0usize, 0u8);
            for (x, y) in ta.chunks_exact(4).zip(tb.chunks_exact(4)) {
                let d = x.iter().zip(y).map(|(m, n)| m.abs_diff(*n)).max().unwrap_or(0);
                if d > 0 {
                    differ += 1;
                }
                max = max.max(d);
            }
            eprintln!("{name} {format:?}: {px} px, {differ} differ, max {max}");
            assert!(max <= 1 && differ * 100 <= px, "{name} {format:?}: {differ} of {px} px differ, max {max}");
            // The check has teeth: the tile holds the opaque glass (the shape is about 40 % of it).
            assert!(ta.chunks_exact(4).filter(|q| q[3] == 255).count() > px / 4, "{name}: the tile holds glass");
        }
        // Teeth across materials: the two materials differ (frost x2 and dim 7 are really applied).
        let t1 = {
            let mut enc = device.create_command_encoder(&Default::default());
            let l = real.encode_backdrop(&queue, &mut enc, &frame, &shape, [0, 0], &panels(), None).expect("backdrop");
            queue.submit([enc.finish()]);
            tile(&read_canvas(&device, &queue, &real), cs.0, l.canvas)
        };
        let t2 = {
            let mut enc = device.create_command_encoder(&Default::default());
            let l = real.encode_backdrop(&queue, &mut enc, &frame, &shape, [0, 0], &menus(), None).expect("backdrop");
            queue.submit([enc.finish()]);
            tile(&read_canvas(&device, &queue, &real), cs.0, l.canvas)
        };
        let lum = |t: &[u8]| t.chunks_exact(4).map(|q| q[0] as u64 + q[1] as u64 + q[2] as u64).sum::<u64>();
        assert!(lum(&t2) < lum(&t1), "the menus' 15 % glass is darker than the panels' 40 %");
    }
}

/// THE DARKENED GLASS THROUGH THE FRAME COPY (13 November, "GLASS 40; GLASS 15"): the real backdrop's route
/// (`stage()`'s first branch, which reads the copy of the frame). A frame of three flat greys (20/255, inside
/// both strengths' band of dark values; 128/255; 230/255) in the window's format: inside the glass (the lit
/// edge off, so only the darkening is measured) each is f(grey) = enc(lin(grey) t) to within one 8-bit step,
/// in the middle and in the bent rim band, through the panels' material (t 0.40) and the menus' (t 0.15).
/// Then a bright ramp (140/255 to white): every interior pixel is f of the frame under it and the spread
/// inside is the outside's times k, not a flat plate. And the hover held at 1 under SNAP reads the darkened
/// glass times 0.55 plus the fill times 0.45 (the dark fill at 45 %, 13 November).
/// FALSIFIER: darken only the scene-fed route (the copy's reads undimmed), or apply DIM FIRST's switch to
/// the copy, or put `SNAP_TINT` back at 0.75, and this fails.
#[test]
fn the_darkened_glass_through_the_frame_copy() {
    if !hw_child::run_here(module_path!(), "the_darkened_glass_through_the_frame_copy") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass backdrop: no GPU adapter - skipping");
        return;
    };
    let greys = [20u8, 128, 230];
    let grey_rgba: Vec<u8> =
        (0..H).flat_map(|_| (0..W).flat_map(move |x| { let c = greys[(x * 3 / W) as usize]; [c, c, c, 255] })).collect();
    let ramp = |x: u32| (140 + x * 115 / (W - 1)) as u8;
    let ramp_rgba: Vec<u8> = (0..H).flat_map(|_| (0..W).flat_map(move |x| { let c = ramp(x); [c, c, c, 255] })).collect();
    let usage = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT;
    let grey_frame = texture(&device, &queue, wgpu::TextureFormat::Bgra8Unorm, usage, &grey_rgba);
    let ramp_frame = texture(&device, &queue, wgpu::TextureFormat::Bgra8Unorm, usage, &ramp_rgba);
    let shape = GlassShape { x: 20.0, y: 20.0, w: 260.0, h: 160.0, radius: 18.0 };
    let kit = GlassKit::new(&device);
    let mut real = GlassRenderer::with_kit(kit, 1024, 512).expect("renderer");
    let mut draw = |frame: &wgpu::Texture, p: &GlassParams| {
        let mut enc = device.create_command_encoder(&Default::default());
        let lay = real.encode_backdrop(&queue, &mut enc, frame, &shape, [0, 0], p, None).expect("backdrop");
        queue.submit([enc.finish()]);
        let canvas = read_canvas(&device, &queue, &real);
        let (dx, dy) = (lay.canvas[0] as i64 - lay.canvas_org[0] as i64, lay.canvas[1] as i64 - lay.canvas_org[1] as i64);
        move |sx: u32, sy: u32| {
            let i = (((sy as i64 + dy) as u32 * 1024 + (sx as i64 + dx) as u32) * 4) as usize;
            [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]]
        }
    };
    for (name, base) in [("panels", panels()), ("menus", menus())] {
        let p = GlassParams { light: 0.0, ..base };
        let t = p.transmission;
        let at = draw(&grey_frame, &p);
        for (sx, sy, g, what) in [
            (60u32, 100u32, greys[0], "dark grey (the band of dark values), the middle"),
            (150, 100, greys[1], "middle grey, the middle"),
            (235, 100, greys[2], "bright grey, the middle"),
            (150, 22, greys[1], "middle grey, the rim band (top edge, 2.5 px in)"),
            (275, 100, greys[2], "bright grey, the rim band (right edge, 4.5 px in)"),
        ] {
            let got = at(sx, sy);
            let want = glass::darken(f64::from(g) / 255.0, f64::from(t)) * 255.0;
            for (c, v) in got.iter().take(3).enumerate() {
                assert!((f64::from(*v) - want).abs() <= 1.0, "{name} ({t}), {what}: channel {c} is {v}, want {want:.2}");
            }
            assert_eq!(got[3], 255, "{name}, {what}: inside the glass");
        }
        let at = draw(&ramp_frame, &p);
        let k = glass::darken_consts(t)[1];
        let (x0, x1) = (45u32, 255u32);
        for x in x0..=x1 {
            let got = at(x, 100)[1];
            let want = glass::darken(f64::from(ramp(x)) / 255.0, f64::from(t)) * 255.0;
            assert!((f64::from(got) - want).abs() <= 1.5, "{name} ({t}) over the ramp at x {x}: {got}, want {want:.2}");
        }
        let inside = f32::from(at(x1, 100)[1]) - f32::from(at(x0, 100)[1]);
        let outside = f32::from(ramp(x1)) - f32::from(ramp(x0));
        assert!((inside - k * outside).abs() <= 2.0, "{name} ({t}): the spread inside {inside} is k {k} x the outside's {outside}");
        eprintln!("{name} ({t}) through the frame copy: ramp spread outside {outside}, inside {inside} (k x outside = {:.1})", k * outside);
        // THE DARK FILL AT 45 % through the frame copy (13 November, FILL 45, "applies to all"): the hover amount
        // held at 1 under SNAP (the big panels at rest, any glass fully under the pointer): the interior reads
        // the darkened glass times 0.55 plus the fill colour times 0.45, within one 8-bit level.
        // FALSIFIER (run): `SNAP_TINT` back at 0.75 and this fails.
        let mut held = p;
        held.hover_look = glass::HoverLook::Snap { tint: glass::SNAP_TINT };
        held.hover[0] = 1.0;
        let at = draw(&grey_frame, &held);
        for (sx, g) in [(60u32, greys[0]), (150, greys[1]), (235, greys[2])] {
            let got = at(sx, 100);
            let dimmed = glass::darken(f64::from(g) / 255.0, f64::from(t));
            for (c, v) in got.iter().take(3).enumerate() {
                let want = (dimmed * 0.55 + f64::from(glass::GLASS_TINT[c]) * 0.45) * 255.0;
                assert!((f64::from(*v) - want).abs() <= 1.0, "{name}: the dark fill over grey {g} ({t}): channel {c} is {v}, want {want:.2}");
            }
        }
    }
}

/// Fails if a material's first draw builds a pipeline or a bind group (the laptop's 91.5 ms first draw;
/// "a menu's first frame must not pay a pipeline build"), if resizing a canvas rebuilds pipelines, or
/// if a backdrop draw clears another surface's tile (each pass loads the canvas).
#[test]
fn everything_is_built_ahead_and_a_backdrop_draw_keeps_the_other_tiles() {
    if !hw_child::run_here(module_path!(), "everything_is_built_ahead_and_a_backdrop_draw_keeps_the_other_tiles") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass backdrop: no GPU adapter - skipping");
        return;
    };
    let rgba = photo_bytes();
    let frame = texture(&device, &queue, wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT, &rgba);
    let a = GlassShape { x: 20.0, y: 20.0, w: 100.0, h: 60.0, radius: 12.0 };
    let b = GlassShape { x: 150.0, y: 110.0, w: 120.0, h: 70.0, radius: 12.0 };
    let kit = GlassKit::new(&device);
    let mut real = GlassRenderer::with_kit(kit.clone(), 1024, 512).expect("renderer");
    real.set_atlas_size(400, 300);
    // What the trial does when the glass turns on.
    for p in [panels(), menus()] {
        real.prepare(&p);
    }
    real.prepare_backdrop(wgpu::TextureFormat::Bgra8Unorm);
    for p in [panels(), menus()] {
        real.prepare_backdrop_binds(&p);
    }
    let (pipes, binds) = (kit.pipeline_count(), real.bind_count());
    assert_eq!(pipes, 6, "HALF, tent, its glass; across, down, their glass");
    let mut enc = device.create_command_encoder(&Default::default());
    let la = real.encode_backdrop(&queue, &mut enc, &frame, &a, [0, 0], &menus(), None).expect("a");
    queue.submit([enc.finish()]);
    let first = read_canvas(&device, &queue, &real);
    let mut enc = device.create_command_encoder(&Default::default());
    let lb = real.encode_backdrop(&queue, &mut enc, &frame, &b, [la.canvas[2] + 2, 0], &panels(), None).expect("b");
    queue.submit([enc.finish()]);
    let second = read_canvas(&device, &queue, &real);
    assert_eq!((kit.pipeline_count(), real.bind_count()), (pipes, binds), "nothing built on first use");
    assert_eq!(tile(&first, 1024, la.canvas), tile(&second, 1024, la.canvas), "tile a kept when b is drawn");
    assert_ne!(tile(&second, 1024, lb.canvas), vec![0u8; (lb.canvas[2] * lb.canvas[3] * 4) as usize], "tile b drawn");
    // The scene-fed renderer on the same kit compiles nothing new for the panels' material, and a new
    // canvas size keeps every pipeline.
    let mut scene = GlassRenderer::with_kit(kit.clone(), 512, 256).expect("renderer");
    scene.prepare(&panels());
    scene.resize_canvas(900, 700).expect("resize");
    assert_eq!(kit.pipeline_count(), pipes);
    real.resize_canvas(2048, 1024).expect("resize");
    let mut enc = device.create_command_encoder(&Default::default());
    real.encode_backdrop(&queue, &mut enc, &frame, &a, [0, 0], &menus(), None).expect("after resize");
    queue.submit([enc.finish()]);
    assert_eq!(kit.pipeline_count(), pipes, "a resized canvas draws with the same pipelines");
    // A tile past the canvas is an error the caller falls back on, never a draw.
    let mut enc = device.create_command_encoder(&Default::default());
    let e = real.encode_backdrop(&queue, &mut enc, &frame, &a, [2040, 0], &menus(), None).expect_err("past the canvas");
    assert!(e.downcast_ref::<glass::LayoutError>().is_some(), "{e}");
}

/// A frame of `w` x `h` (Bgra8Unorm, as a window's): a speckled gradient, or its negative.
fn big_frame(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, negative: bool) -> wgpu::Texture {
    let mut s = 11u32;
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (s >> 24) as u8;
            let px = [(x * 255 / w) as u8 ^ (n & 0x3f), (y * 255 / h) as u8, n | 0x80];
            let px = if negative { px.map(|v| 255 - v) } else { px };
            bytes.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    tex
}

/// LANE H, H5: THE RING ROUND A HOLE IS THE WHOLE TILE'S RING, PIXEL FOR PIXEL. The Review panel's hover
/// preview at 150 % (its frame's 6 px rim = 9 device px round the photo box, which covers the rest): the
/// menus' material held under the pointer (Snap), drawn once whole and once with the photo box as its hole.
/// Every canvas pixel the glass pass draws for the ring (the tile less the hole's whole pixels: the rim, the
/// corners and the shadow outside) must be EXACTLY the whole tile's. Twice: with fresh frost targets that grow
/// inside the call (the first preview's growth), and after the ring's renderer drew the frame's negative whole
/// (so every target, the frame copy and the canvas hold another picture wherever a step skipped: a ring pixel
/// that read one skipped texel would differ). Teeth: inside the hole the second canvas keeps the negative's
/// glass (the hole was really left out), and both renderers' frost targets grew to the same size.
/// Then the same with a ring of one pixel and the glass at rest (no Snap tint over the frost): there the outer
/// edge's bent reads come within about two pixels of the down target's skip, so the kernel's reach behind it
/// is what every step must keep (the 9 px ring alone leaves the bend's reach slack enough to hide it).
///
/// FALSIFIER: take the bend's reach (`bend_reach`) or the kernel's (`+ 1` and the radius in `ring_skips`) out
/// of a step's skip, or draw the whole tile (ignore the hole), and this fails.
#[test]
fn a_ring_round_a_hole_is_the_whole_tiles_ring() {
    if !hw_child::run_here(module_path!(), "a_ring_round_a_hole_is_the_whole_tiles_ring") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass backdrop: no GPU adapter - skipping");
        return;
    };
    let (fw, fh) = (640u32, 420u32);
    let frame = big_frame(&device, &queue, fw, fh, false);
    let negative = big_frame(&device, &queue, fw, fh, true);
    // The preview's corner is its rim (13 November 2026): 6 px at 150 % = 9 device px.
    let shape = GlassShape { x: 48.0, y: 36.0, w: 540.0, h: 345.0, radius: 9.0 };
    let kit = GlassKit::new(&device);
    for (inset, snap) in [(9.0f32, true), (1.0, false)] {
    let hole = glass::GlassHole { x: shape.x + inset, y: shape.y + inset, w: shape.w - 2.0 * inset, h: shape.h - 2.0 * inset };
    let mut p = menus();
    if snap {
        p.hover_look = glass::HoverLook::Snap { tint: glass::SNAP_TINT };
        p.hover[0] = 1.0;
    }
    let cs = (1024u32, 512u32);
    let mut whole = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    let mut ring = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    // Frost targets smaller than the tile: each grows to the tile inside its first call (the same size, so
    // both address their targets with the same arithmetic).
    whole.set_atlas_size(64, 64);
    ring.set_atlas_size(64, 64);
    let draw = |r: &mut GlassRenderer, f: &wgpu::Texture, h: Option<&glass::GlassHole>| {
        let mut enc = device.create_command_encoder(&Default::default());
        let lay = r.encode_backdrop_with_hole(&queue, &mut enc, f, &shape, h, [0, 0], &p, None).expect("drawn");
        queue.submit([enc.finish()]);
        (lay, read_canvas(&device, &queue, r))
    };
    let (lay, a) = draw(&mut whole, &frame, None);
    let skips = glass::ring_skips(&hole, &p);
    assert!(skips.glass[2] > skips.glass[0] && skips.down[2] > skips.down[0] && skips.copy[2] > skips.copy[0], "premise: every step skips: {skips:?}");
    // The hole's whole pixels, canvas px.
    let (dx, dy) = (lay.canvas[0] as i64 - lay.canvas_org[0] as i64, lay.canvas[1] as i64 - lay.canvas_org[1] as i64);
    let in_hole = |x: u32, y: u32| {
        let (x, y) = (x as i64 - dx, y as i64 - dy);
        x >= skips.glass[0] && x < skips.glass[2] && y >= skips.glass[1] && y < skips.glass[3]
    };
    let compare = |b: &[u8], what: &str| {
        let t = lay.canvas;
        let (mut ring_px, mut glass_px, mut hole_px, mut hole_differ) = (0usize, 0usize, 0usize, 0usize);
        for y in t[1]..t[1] + t[3] {
            for x in t[0]..t[0] + t[2] {
                let at = ((y * cs.0 + x) * 4) as usize;
                let (pa, pb) = (&a[at..at + 4], &b[at..at + 4]);
                if in_hole(x, y) {
                    hole_px += 1;
                    hole_differ += usize::from(pa != pb);
                } else {
                    ring_px += 1;
                    glass_px += usize::from(pa[3] == 255);
                    assert_eq!(pa, pb, "{what}: ring pixel ({x}, {y}) differs from the whole tile's");
                }
            }
        }
        eprintln!("ring {inset} px, {what}: {ring_px} ring px equal ({glass_px} opaque glass), {hole_differ} of {hole_px} hole px keep another picture");
        assert!(glass_px as f32 > 2.5 * inset * 500.0, "{what}: the ring holds the glass ({glass_px} px)");
        hole_differ * 2 > hole_px
    };
    let (lay_r, b) = draw(&mut ring, &frame, Some(&hole));
    assert_eq!(lay_r.canvas, lay.canvas, "the same tile");
    assert_eq!(ring.atlas_size(), whole.atlas_size(), "both grew their frost targets to the tile");
    assert!(ring.atlas_size().0 >= lay.canvas[2] && ring.atlas_size().1 >= lay.canvas[3], "grown inside the call: {:?}", ring.atlas_size());
    compare(&b, "fresh targets");
    draw(&mut ring, &negative, None);
    let (_, c) = draw(&mut ring, &frame, Some(&hole));
    assert!(compare(&c, "after the negative"), "inside the hole the canvas keeps the negative's glass: the hole was left out");
    // The work each step does, whole and ring (device px), for the log.
    let area = |v: &[[u32; 4]]| v.iter().map(|r| r[2] as u64 * r[3] as u64).sum::<u64>();
    let skip_in = |s: glass::PxRect, org: [i32; 2], t: [u32; 4]| {
        let (dx, dy) = (t[0] as i64 - org[0] as i64, t[1] as i64 - org[1] as i64);
        [s[0] + dx, s[1] + dy, s[2] + dx, s[3] + dy]
    };
    for (what, t, s, org) in [
        ("across", lay.htile, skips.across, lay.h_org),
        ("down", lay.vtile, skips.down, lay.v_org),
        ("glass", lay.canvas, skips.glass, lay.canvas_org),
    ] {
        eprintln!("ring {inset} px, {what}: whole {} px, ring {} px", t[2] as u64 * t[3] as u64, area(&glass::strips(t, skip_in(s, org, t))));
    }
    }
}

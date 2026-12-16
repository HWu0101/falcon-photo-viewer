//! The adaptive darkened glass on a real GPU (13 November 2026; the owner: "24px with no cap", and "adaptive
//! for menus too; backing stays as it is"; `memory_archive/rounds/2026-11-12_glass_trial/BRIEF-GLASS-ADAPTIVE.md`).
//! Each surface measures the picture under it in the same frame and takes the lightest T at which white text
//! keeps its material's contrast over the brightest part 24 logical px across. These rows hold the GPU's P and
//! T to the definition's reference (`glass::brightest_part`, an integral image) in BOTH routes (the scene-fed
//! glass, which reads the photo texture, and the real backdrop, which copies the frame), and the glass's
//! interior to `f` with the measured T. Skips, saying so, when the machine has no GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{self, CurveShape, Frost, FrostCurve, GlassKit, GlassParams, GlassRenderer, GlassShape, GlassSource, Softness, Tint};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

/// An RGBA8 picture.
struct Pic {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

impl Pic {
    /// `bg` everywhere and each rectangle in its grey.
    fn spots(w: u32, h: u32, bg: u8, spots: &[([u32; 4], u8)]) -> Pic {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = spots
                    .iter()
                    .rev()
                    .find(|(r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
                    .map_or(bg, |s| s.1);
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        Pic { w, h, rgba }
    }

    /// Smooth colour gradients with a little speckle: a photo-like picture.
    fn smooth(w: u32, h: u32) -> Pic {
        let mut s = 11u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (s >> 28) as i32 - 8;
                let r = (40 + x * 200 / w) as i32 + n;
                let g = (230 - y * 180 / h) as i32 + n;
                let b = (90 + (x + y) * 120 / (w + h)) as i32;
                rgba.extend_from_slice(&[r.clamp(0, 255) as u8, g.clamp(0, 255) as u8, b.clamp(0, 255) as u8, 255]);
            }
        }
        Pic { w, h, rgba }
    }

    fn lum(&self) -> Vec<f64> {
        self.rgba.chunks_exact(4).map(|p| glass::luminance([p[0], p[1], p[2]].map(|c| f64::from(c) / 255.0))).collect()
    }

    fn texture(&self, device: &wgpu::Device, queue: &wgpu::Queue, usage: wgpu::TextureUsages) -> wgpu::Texture {
        let size = wgpu::Extent3d { width: self.w, height: self.h, depth_or_array_layers: 1 };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: usage | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &self.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.w * 4), rows_per_image: Some(self.h) },
            size,
        );
        tex
    }

    /// The reference P under a shape (its whole device pixels).
    fn p_ref(&self, lum: &[f64], s: &GlassShape, scale: f32) -> f64 {
        let px = glass::shape_pixels(s);
        glass::brightest_part(lum, self.w as usize, [px[0] as usize, px[1] as usize, px[2] as usize, px[3] as usize], glass::adapt_window(scale) as usize)
    }

    /// The reference P under a shape for the half-size measure (`gl_core.py`'s `measure_half=True`): L averaged
    /// over 2 x 2 device pixels from the shape's first whole pixel, the window halved.
    fn p_ref_half(&self, lum: &[f64], s: &GlassShape, scale: f32) -> f64 {
        let px = glass::shape_pixels(s);
        let rect = [px[0] as usize, px[1] as usize, px[2] as usize, px[3] as usize];
        let (half, gw, gh) = glass::half_lum(lum, self.w as usize, rect, glass::measure_step(true, false));
        glass::brightest_part(&half, gw, [0, 0, gw, gh], glass::half_window(glass::adapt_window(scale)) as usize)
    }
}

fn f16(b: u16) -> f32 {
    let (s, e, m) = ((b >> 15) & 1, (b >> 10) & 0x1f, b & 0x3ff);
    let v = if e == 0 { f32::from(m) * 2f32.powi(-24) } else { (1.0 + f32::from(m) / 1024.0) * 2f32.powi(i32::from(e) - 15) };
    if s == 1 { -v } else { v }
}

fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, bpp: u32) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * bpp).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    let mut out = vec![0u8; (w * h * bpp) as usize];
    for y in 0..h {
        out[(y * w * bpp) as usize..((y + 1) * w * bpp) as usize].copy_from_slice(&data[(y * row) as usize..(y * row + w * bpp) as usize]);
    }
    out
}

/// Each shape's (T, P) after a draw.
fn strengths(device: &wgpu::Device, queue: &wgpu::Queue, r: &GlassRenderer) -> Vec<(f64, f64)> {
    let px = read_texture(device, queue, r.strength_texture(), 8);
    px.chunks_exact(8)
        .map(|c| (f64::from(f16(u16::from_le_bytes([c[0], c[1]]))), f64::from(f16(u16::from_le_bytes([c[2], c[3]])))))
        .collect()
}

/// The panels' and pills' glass as the trial starts it, on the adaptive darkened glass (3 to 1).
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
        contrast: glass::PANEL_RATIO as f32,
        ..Default::default()
    }
}

/// The menus' material on the adaptive darkened glass (7 to 1).
fn menus() -> GlassParams {
    GlassParams {
        frost: Frost::TwoWay,
        twoway_sigma: glass::MENU_FROST_SIGMA,
        ceiling: glass::ceiling_for(glass::MENU_RATIO),
        transmission: glass::MENU_TRANSMISSION,
        contrast: glass::MENU_RATIO as f32,
        ..panels()
    }
}

/// Each shape's (T, P), one list per route.
type Measured = (Vec<(f64, f64)>, Vec<(f64, f64)>);

/// The window has already painted its ground. Read the actual glass tile and the GPU's strength texels.
struct SurfaceRead {
    rgba: Vec<u8>,
    size: (u32, u32),
    origin: [i32; 2],
    strength: Vec<(f64, f64)>,
}

impl SurfaceRead {
    fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let i = ((y - self.origin[1]) as usize * self.size.0 as usize + (x - self.origin[0]) as usize) * 4;
        self.rgba[i..i + 4].try_into().unwrap()
    }
}

fn surface_read(device: &wgpu::Device, queue: &wgpu::Queue, pic: &Pic, surface: GlassShape, shapes: &[GlassShape], p: &GlassParams) -> SurfaceRead {
    let target = pic.texture(device, queue, wgpu::TextureUsages::COPY_SRC);
    let size = glass::canvas_size_for(&[surface], p.scale, 1024);
    let mut r = GlassRenderer::new(device, size.0, size.1).unwrap();
    let mut enc = device.create_command_encoder(&Default::default());
    let layout = r.encode_backdrop_group(queue, &mut enc, &target, shapes, &surface, [0, 0], p, None).unwrap();
    queue.submit([enc.finish()]);
    SurfaceRead {
        rgba: read_texture(device, queue, r.canvas_texture(), 4), size, origin: layout.canvas_org,
        strength: strengths(device, queue, &r),
    }
}

#[test]
fn grouped_backdrop_keeps_independent_strength_texels() {
    if !hw_child::run_here(module_path!(), "grouped_backdrop_keeps_independent_strength_texels") { return; }
    let Some((device, queue)) = device() else { eprintln!("no GPU adapter - skipping"); return };
    let pic = Pic::spots(200, 100, 48, &[([0, 0, 95, 100], 244)]);
    let left = GlassShape { x: 18.0, y: 25.0, w: 65.0, h: 46.0, radius: 6.0 };
    let right = GlassShape { x: 115.0, ..left };
    let surface = GlassShape { w: right.x + right.w - left.x, ..left };
    let read = surface_read(&device, &queue, &pic, surface, &[left, right], &panels());
    for (i, grey) in [244, 48].into_iter().enumerate() {
        let lum = glass::luminance([f64::from(grey) / 255.0; 3]);
        let t = glass::adaptive_transmission(lum, glass::PANEL_RATIO);
        let (actual_t, actual_lum) = read.strength[i];
        eprintln!("glass shape {i}: T {actual_t:.4}, P {actual_lum:.4}");
        assert!((actual_t - t).abs() < 0.002 && (actual_lum - lum).abs() < 0.002);
        let interior = read.pixel([50, 147][i], 48);
        let expected = (glass::darken(f64::from(grey) / 255.0, t) * 255.0).round() as u8;
        assert_eq!(interior[3], 255);
        assert!(interior[..3].iter().all(|v| v.abs_diff(expected) <= 1), "piece {i} uses its measured T");
    }
}

#[test]
fn grouped_backdrop_text_window_protects_the_brightest_text_row() {
    if !hw_child::run_here(module_path!(), "grouped_backdrop_text_window_protects_the_brightest_text_row") { return; }
    let Some((device, queue)) = device() else { eprintln!("no GPU adapter - skipping"); return };
    let mut pic = Pic::spots(130, 80, 0, &[]);
    for (y, row) in pic.rgba.chunks_exact_mut(130 * 4).enumerate() {
        let linear = (0.085 + (y as f64 - 20.0) * 0.012).clamp(0.0, 1.0);
        let encoded = ((1.055 * linear.powf(1.0 / 2.4) - 0.055).max(0.0) * 255.0).round() as u8;
        for pixel in row.chunks_exact_mut(4) { pixel[..3].fill(encoded); }
    }
    let shape = GlassShape { x: 15.0, y: 20.0, w: 100.0, h: 26.0, radius: 8.0 };
    let mut p = GlassParams { scale: 1.0, ..panels() };
    p.rims[0] = glass::ShapeRim { depth: 6.0, refraction: glass::THIN_REFRACTION };
    let sample = |p: &GlassParams| {
        let read = surface_read(&device, &queue, &pic, shape, &[shape], p);
        (26..40).map(|y| glass::luminance([f64::from(read.pixel(65, y)[0]) / 255.0; 3])).fold(0.0, f64::max)
    };
    let old = sample(&p);
    p.windows[0] = Some(glass::MeasureWindow { width: 24.0, height: 14.0, center_y: 13.0 });
    let text = sample(&p);
    let unlit = sample(&GlassParams { light: 0.0, sheen: false, ..p });
    let ratio = |lum: f64| (glass::text_white() + 0.05) / (lum + 0.05);
    eprintln!("text ground: old {old:.4} ({:.3}:1), text {text:.4} ({:.3}:1), light contribution {:.3} contrast", ratio(old), ratio(text), ratio(unlit) - ratio(text));
    assert!(ratio(old) < 2.9, "the original window must miss on this fall");
    assert!(text <= glass::text_floor(glass::PANEL_RATIO), "brightest text row {text}");
    // The half-size measure (the glass quality's Efficient step) keeps a text line's rows apart (2 x 1 device pixels a
    // texel), so its brightest row is still guarded. FALSIFIER: 2 x 2 on a text line too (two rows averaged).
    let half = sample(&GlassParams { measure_half: true, ..p });
    eprintln!("text ground, half-size measure: {half:.4} ({:.3}:1)", ratio(half));
    assert!(half <= glass::text_floor(glass::PANEL_RATIO), "brightest text row, half-size measure {half}");
}

#[test]
fn grouped_backdrop_tint_at_rest_matches_encoded_composition() {
    if !hw_child::run_here(module_path!(), "grouped_backdrop_tint_at_rest_matches_encoded_composition") { return; }
    let Some((device, queue)) = device() else { eprintln!("no GPU adapter - skipping"); return };
    let pic = Pic::spots(130, 80, 83, &[]);
    let shape = GlassShape { x: 15.0, y: 20.0, w: 100.0, h: 32.0, radius: 6.0 };
    let mut p = GlassParams { scale: 1.0, ..panels() };
    p.tints[0] = Some(glass::ShapeTint { rgb: [51.0 / 255.0, 141.0 / 255.0, 1.0], amount: 41.0 / 255.0 });
    let read = surface_read(&device, &queue, &pic, shape, &[shape], &p);
    let got = read.pixel(65, 36);
    let expected = [51u8, 141, 255].map(|c| (83.0 + (f64::from(c) - 83.0) * 41.0 / 255.0).round() as u8);
    eprintln!("rest tint: got {got:?}, expected {expected:?}");
    assert!(got[..3].iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1));
}

/// Both routes' (T, P) for `shapes` over `pic` at 1:1 (scale 1.5): the scene-fed glass in one draw of every
/// shape, the real backdrop one shape at a time.
fn both_routes(device: &wgpu::Device, queue: &wgpu::Queue, kit: &std::rc::Rc<GlassKit>, pic: &Pic, shapes: &[GlassShape], p: &GlassParams) -> Measured {
    let photo = pic.texture(device, queue, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
    let view = photo.create_view(&Default::default());
    let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, pic.w as f32, pic.h as f32], region: None, outside: [0.0; 3], scrim: [0.0; 4] };
    let cs = glass::canvas_size_for(shapes, p.scale, 4096);
    let mut scene = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    scene.render(queue, &src, shapes, p).expect("scene render");
    let a = strengths(device, queue, &scene)[..shapes.len()].to_vec();
    let mut real = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
    let mut b = Vec::new();
    for s in shapes {
        let mut enc = device.create_command_encoder(&Default::default());
        real.encode_backdrop(queue, &mut enc, &photo, s, [0, 0], p, None).expect("backdrop");
        queue.submit([enc.finish()]);
        b.push(strengths(device, queue, &real)[0]);
    }
    (a, b)
}

/// P within 0.5 % of the reference (the brief asks 3 %; the passes are exact up to their 16-bit floats, about
/// 0.15 % here, and a window one pixel off already reads up to 2.8 % low, so 3 % would let a stride of 2 px
/// pass), and 0.0005 absolute near black; T from it.
fn check(what: &str, got: (f64, f64), p_ref: f64, ratio: f64) -> f64 {
    let (t, p) = got;
    let err = (p - p_ref).abs() / p_ref.max(1e-3);
    assert!(err <= 0.005 || (p - p_ref).abs() <= 0.0005, "{what}: P {p:.5}, the reference {p_ref:.5} ({:.2} %)", 100.0 * err);
    let t_ref = glass::adaptive_transmission(p_ref, ratio);
    assert!((t - t_ref).abs() <= 0.001 + 0.005 * t_ref, "{what}: T {t:.4}, the reference {t_ref:.4}");
    err
}

/// THE MEASURED P AND T AGAINST THE DEFINITION, in both routes: a flat field; one bright block smaller than,
/// equal to and larger than the window; a window-sized bright block at several offsets (the case a coarse
/// stride gets wrong: at half a quarter-window off, a quarter-window stride reads 23 % low); a rectangle
/// shorter than the window; a photo-like picture; a dark picture (T clamped at 1); both ratios. And two
/// shapes over different parts of one stage get different T in one draw.
/// FALSIFIER: slide the window at the block's stride, average encoded values and linearise after, read
/// outside the rectangle (the shorter rectangle's window square again), drop the clamp at 1, read T for
/// shape 0 in every shape, or give the backdrop route a stale copy under a hole, and this fails.
#[test]
fn p_and_t_follow_the_definition_in_both_routes() {
    if !hw_child::run_here(module_path!(), "p_and_t_follow_the_definition_in_both_routes") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass adaptive: no GPU adapter - skipping");
        return;
    };
    let kit = GlassKit::new(&device);
    let (w, h) = (420u32, 300u32);
    let shape = |x: f32, y: f32, sw: f32, sh: f32| GlassShape { x, y, w: sw, h: sh, radius: 12.0 };
    let main = shape(60.0, 50.0, 300.0, 200.0);
    let mut worst = 0.0f64;
    let mut cases: Vec<(String, Pic, Vec<GlassShape>)> = vec![
        ("a flat field".into(), Pic::spots(w, h, 200, &[]), vec![main]),
        ("a bright block smaller than the window".into(), Pic::spots(w, h, 30, &[([150, 100, 20, 20], 255)]), vec![main]),
        ("a bright block equal to the window".into(), Pic::spots(w, h, 30, &[([151, 103, 36, 36], 250)]), vec![main]),
        ("a bright block larger than the window".into(), Pic::spots(w, h, 30, &[([140, 90, 70, 60], 240)]), vec![main]),
        (
            "a rectangle shorter than the window".into(),
            Pic::spots(w, h, 60, &[([0, 120, w, 9], 255)]),
            vec![shape(40.0, 113.0, 300.0, 20.0)],
        ),
        (
            "a rectangle narrower than the window, of an odd width".into(),
            Pic::spots(w, h, 50, &[([160, 0, 9, h], 255), ([150, 140, 25, 30], 200)]),
            vec![shape(150.0, 40.0, 25.0, 200.0)],
        ),
        ("a photo-like picture".into(), Pic::smooth(w, h), vec![main, shape(20.0, 20.0, 120.0, 30.0)]),
        ("a dark picture".into(), Pic::spots(w, h, 12, &[([150, 100, 40, 40], 40)]), vec![main]),
    ];
    for (dx, dy) in [(0u32, 0u32), (1, 0), (3, 5), (4, 4), (5, 2), (7, 8), (9, 9), (13, 4)] {
        cases.push((format!("a window-sized block at +{dx}, +{dy}"), Pic::spots(w, h, 20, &[([150 + dx, 100 + dy, 36, 36], 255)]), vec![main]));
    }
    for (what, pic, shapes) in &cases {
        let lum = pic.lum();
        for (name, p) in [("panels, 3 to 1", panels()), ("menus, 7 to 1", menus())] {
            let ratio = f64::from(p.contrast);
            let (a, b) = both_routes(&device, &queue, &kit, pic, shapes, &p);
            for (i, s) in shapes.iter().enumerate() {
                let p_ref = pic.p_ref(&lum, s, p.scale);
                worst = worst.max(check(&format!("{what}, {name}, shape {i}, scene-fed"), a[i], p_ref, ratio));
                worst = worst.max(check(&format!("{what}, {name}, shape {i}, real backdrop"), b[i], p_ref, ratio));
            }
            if what == "a dark picture" {
                assert_eq!((a[0].0, b[0].0), (1.0, 1.0), "{name}: over a dark picture the glass is clear");
            }
        }
    }
    // Two shapes over different parts of one stage, in one draw: different T, each its own.
    let pic = Pic::spots(w, h, 25, &[([0, 0, 200, h], 235)]);
    let two = [shape(30.0, 40.0, 140.0, 60.0), shape(240.0, 40.0, 140.0, 60.0)];
    let (a, _) = both_routes(&device, &queue, &kit, &pic, &two, &panels());
    assert!(a[0].0 < 0.5 && a[1].0 == 1.0, "the bright side's glass is darker, the dark side's clear: {a:?}");
    // The real backdrop under an opaque hole (the hover preview's photo box): the surface is measured whole,
    // the part under the hole included, so its T is the one without the hole.
    let pic = Pic::spots(w, h, 30, &[([170, 120, 40, 40], 250)]);
    let s = main;
    let hole = glass::GlassHole { x: 120.0, y: 80.0, w: 160.0, h: 120.0 };
    let frame = pic.texture(&device, &queue, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
    let p_ref = pic.p_ref(&pic.lum(), &s, 1.5);
    for (name, p) in [("panels", panels()), ("menus", menus())] {
        let cs = glass::canvas_size_for(&[s], p.scale, 2048);
        let mut real = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
        let mut enc = device.create_command_encoder(&Default::default());
        real.encode_backdrop_with_hole(&queue, &mut enc, &frame, &s, Some(&hole), [0, 0], &p, None).expect("backdrop");
        queue.submit([enc.finish()]);
        check(&format!("{name}, under a hole"), strengths(&device, &queue, &real)[0], p_ref, f64::from(p.contrast));
    }
    eprintln!("adaptive P against the reference: the worst error {:.3} % over {} cases", 100.0 * worst, cases.len());
}

/// 32 SURFACES IN ONE DRAW (the owner, 3 December 2026: "do not give up when there's >16 glass components, increase it to
/// a impossible number like 32"): 32 shapes, each over its own flat grey, drawn together; every one, the 17th to the
/// 32nd too, has its own P and T, in both materials.
/// THE HALF-SIZE MEASURE (the glass quality's Efficient step, 5 December 2026) AGAINST ITS REFERENCE, in both routes
/// and both materials: P is the brightest mean over the half-size picture (`glass::half_lum`, `gl_core.py`'s
/// `measure_half=True`), on the same cases as the full measure's row, with window-sized blocks at odd offsets (where the
/// half-size grid reads a bright edge as half bright, so the two measures differ by several per cent). The same
/// pictures at full size still follow the full reference (the step off changes nothing).
/// FALSIFIER: the shader ignoring `adapt.w` (every grid the full one: the window then 18 texels of full size, P
/// several per cent off at the odd offsets), or averaging encoded colours before linearising, and this fails.
#[test]
fn the_half_size_measure_follows_its_reference_in_both_routes() {
    if !hw_child::run_here(module_path!(), "the_half_size_measure_follows_its_reference_in_both_routes") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass adaptive: no GPU adapter - skipping");
        return;
    };
    let kit = GlassKit::new(&device);
    let (w, h) = (420u32, 300u32);
    let shape = |x: f32, y: f32, sw: f32, sh: f32| GlassShape { x, y, w: sw, h: sh, radius: 12.0 };
    let main = shape(60.0, 50.0, 300.0, 200.0);
    let mut cases: Vec<(String, Pic, Vec<GlassShape>)> = vec![
        ("a flat field".into(), Pic::spots(w, h, 200, &[]), vec![main]),
        ("a bright block smaller than the window".into(), Pic::spots(w, h, 30, &[([151, 101, 20, 20], 255)]), vec![main]),
        ("a rectangle shorter than the window".into(), Pic::spots(w, h, 60, &[([0, 120, w, 9], 255)]), vec![shape(40.0, 113.0, 300.0, 20.0)]),
        (
            "a rectangle narrower than the window, of an odd width".into(),
            Pic::spots(w, h, 50, &[([160, 0, 9, h], 255), ([150, 140, 25, 30], 200)]),
            vec![shape(150.0, 40.0, 25.0, 201.0)],
        ),
        ("a photo-like picture".into(), Pic::smooth(w, h), vec![main, shape(21.0, 20.0, 121.0, 31.0)]),
        ("a dark picture".into(), Pic::spots(w, h, 12, &[([150, 100, 40, 40], 40)]), vec![main]),
    ];
    for (dx, dy) in [(0u32, 0u32), (1, 1), (3, 5), (7, 8)] {
        cases.push((format!("a window-sized block at +{dx}, +{dy}"), Pic::spots(w, h, 20, &[([150 + dx, 100 + dy, 36, 36], 255)]), vec![main]));
    }
    let mut apart = 0.0f64;
    for (what, pic, shapes) in &cases {
        let lum = pic.lum();
        for (name, p) in [("panels, 3 to 1", panels()), ("menus, 7 to 1", menus())] {
            let ratio = f64::from(p.contrast);
            let half = GlassParams { measure_half: true, ..p };
            let (a, b) = both_routes(&device, &queue, &kit, pic, shapes, &half);
            for (i, s) in shapes.iter().enumerate() {
                let p_half = pic.p_ref_half(&lum, s, p.scale);
                check(&format!("{what}, {name}, shape {i}, half, scene-fed"), a[i], p_half, ratio);
                check(&format!("{what}, {name}, shape {i}, half, real backdrop"), b[i], p_half, ratio);
                let p_full = pic.p_ref(&lum, s, p.scale);
                apart = apart.max((p_half - p_full).abs() / p_full.max(1e-3));
            }
            let (a, _) = both_routes(&device, &queue, &kit, pic, shapes, &p);
            for (i, s) in shapes.iter().enumerate() {
                check(&format!("{what}, {name}, shape {i}, full"), a[i], pic.p_ref(&lum, s, p.scale), ratio);
            }
        }
    }
    eprintln!("half-size measure: the cases' references stand up to {:.2} % apart from the full measure's", 100.0 * apart);
    assert!(apart > 0.02, "a case must tell the two measures apart (the falsifier's reach): {apart}");
}

/// FALSIFIER: the WGSL's `MAX_SHAPES` at 16 (the shapes past the 16th read another shape), or the strength row 16
/// texels wide again (`vec2<f32>(16.0, 1.0)`: the 17th to 32nd results are never written).
#[test]
fn thirty_two_shapes_in_one_draw_each_measure_their_own_ground() {
    if !hw_child::run_here(module_path!(), "thirty_two_shapes_in_one_draw_each_measure_their_own_ground") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass adaptive: no GPU adapter - skipping");
        return;
    };
    assert_eq!(glass::MAX_SHAPES, 32);
    let kit = GlassKit::new(&device);
    let cell = 50u32;
    let grey = |i: u32| (40 + i * 6) as u8;
    let spots: Vec<([u32; 4], u8)> = (0..32).map(|i| ([(i % 8) * cell, (i / 8) * cell, cell, cell], grey(i))).collect();
    let pic = Pic::spots(8 * cell, 4 * cell, 0, &spots);
    let shapes: Vec<GlassShape> = (0..32)
        .map(|i| GlassShape { x: ((i % 8) * cell + 8) as f32, y: ((i / 8) * cell + 8) as f32, w: 34.0, h: 34.0, radius: 6.0 })
        .collect();
    let photo = pic.texture(&device, &queue, wgpu::TextureUsages::TEXTURE_BINDING);
    let view = photo.create_view(&Default::default());
    let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, pic.w as f32, pic.h as f32], region: None, outside: [0.0; 3], scrim: [0.0; 4] };
    let lum = pic.lum();
    for (name, p) in [("panels, 3 to 1", panels()), ("menus, 7 to 1", menus())] {
        let cs = glass::canvas_size_for(&shapes, p.scale, 4096);
        let mut scene = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
        scene.render(&queue, &src, &shapes, &p).expect("32 shapes in one draw");
        let got = strengths(&device, &queue, &scene);
        assert_eq!(got.len(), 32, "the strength row holds 32 shapes");
        for (i, s) in shapes.iter().enumerate() {
            check(&format!("{name}, shape {} of 32", i + 1), got[i], pic.p_ref(&lum, s, p.scale), f64::from(p.contrast));
        }
    }
}

/// THE GLASS IS `f` WITH THE MEASURED T: over a flat grey the interior (lit edge off) is enc(lin(grey) T) with
/// T = min(1, Yc(r) / L(grey)), within one 8-bit step, in both routes and both materials; over a dark grey
/// the glass is clear (the interior equals the grey).
/// FALSIFIER: read the fixed transmission in the glass pass, or derive k or x_t from the fixed lanes, and
/// this fails.
#[test]
fn the_glass_is_f_with_the_measured_t() {
    if !hw_child::run_here(module_path!(), "the_glass_is_f_with_the_measured_t") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("glass adaptive: no GPU adapter - skipping");
        return;
    };
    let kit = GlassKit::new(&device);
    let s = GlassShape { x: 40.0, y: 40.0, w: 240.0, h: 140.0, radius: 16.0 };
    for grey in [235u8, 180, 40] {
        let pic = Pic::spots(320, 220, grey, &[]);
        let photo = pic.texture(&device, &queue, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        let view = photo.create_view(&Default::default());
        let src = GlassSource { photo: &view, photo_rect: [0.0, 0.0, 320.0, 220.0], region: None, outside: [0.0; 3], scrim: [0.0; 4] };
        for (name, base) in [("panels", panels()), ("menus", menus())] {
            let p = GlassParams { light: 0.0, ..base };
            let g = f64::from(grey) / 255.0;
            let t = glass::adaptive_transmission(glass::luminance([g; 3]), f64::from(p.contrast));
            let want = glass::darken(g, t) * 255.0;
            let cs = glass::canvas_size_for(&[s], p.scale, 2048);
            let mut scene = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
            let tiles = scene.render(&queue, &src, &[s], &p).expect("render");
            let canvas = read_texture(&device, &queue, scene.canvas_texture(), 4);
            let mut real = GlassRenderer::with_kit(kit.clone(), cs.0, cs.1).expect("renderer");
            let mut enc = device.create_command_encoder(&Default::default());
            let lay = real.encode_backdrop(&queue, &mut enc, &photo, &s, [0, 0], &p, None).expect("backdrop");
            queue.submit([enc.finish()]);
            let canvas_b = read_texture(&device, &queue, real.canvas_texture(), 4);
            for (route, px, tile, org) in [("scene-fed", &canvas, tiles[0].canvas, tiles[0].stage_origin), ("real backdrop", &canvas_b, lay.canvas, lay.canvas_org)] {
                for (sx, sy) in [(160i32, 110i32), (60, 60), (260, 160)] {
                    let (cx, cy) = (tile[0] as i32 + sx - org[0], tile[1] as i32 + sy - org[1]);
                    let i = ((cy as u32 * cs.0 + cx as u32) * 4) as usize;
                    for c in 0..3 {
                        let v = f64::from(px[i + c]);
                        assert!((v - want).abs() <= 1.0, "{name}, grey {grey}, {route} at {sx},{sy}: {v}, want {want:.2} (T {t:.4})");
                    }
                }
            }
            if grey == 40 {
                assert_eq!(t, 1.0, "a dark grey: clear glass");
            }
            // Two shapes in one draw, the first over a dark grey (clear glass), the second over this grey: each
            // glass reads its own T.
            let half = Pic::spots(640, 220, grey, &[([0, 0, 320, 220], 40)]);
            let ph = half.texture(&device, &queue, wgpu::TextureUsages::TEXTURE_BINDING);
            let vh = ph.create_view(&Default::default());
            let src2 = GlassSource { photo: &vh, photo_rect: [0.0, 0.0, 640.0, 220.0], region: None, outside: [0.0; 3], scrim: [0.0; 4] };
            let s2 = GlassShape { x: 360.0, ..s };
            let cs2 = glass::canvas_size_for(&[s, s2], p.scale, 2048);
            let mut two = GlassRenderer::with_kit(kit.clone(), cs2.0, cs2.1).expect("renderer");
            let tiles = two.render(&queue, &src2, &[s, s2], &p).expect("render");
            let px = read_texture(&device, &queue, two.canvas_texture(), 4);
            for (k, (sx, want)) in [(160i32, 40.0), (480, want)].into_iter().enumerate() {
                let (tile, org) = (tiles[k].canvas, tiles[k].stage_origin);
                let i = (((tile[1] as i32 + 110 - org[1]) as u32 * cs2.0 + (tile[0] as i32 + sx - org[0]) as u32) * 4) as usize;
                let v = f64::from(px[i]);
                assert!((v - want).abs() <= 1.0, "{name}, grey {grey}, two shapes, shape {k}: {v}, want {want:.2}");
            }
            eprintln!("{name}, grey {grey}: T {t:.4}, the glass {want:.2} of 255");
        }
    }
}


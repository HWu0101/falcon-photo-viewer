//! A3c (15 November 2026): the grid's side band's picture (`falcon_gpu::soft_edge::scene`), drawn offscreen on a real
//! GPU and read back. Generated pictures only. Its agreement with Slint's own drawing of the photo is measured in the
//! real window by `native/platform-tests/stage_look.rs` (FALCON_LOOK_EDGE); here, what it composes and where.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::soft_edge::scene::{GroundRamp, SceneComposer, SceneOverlay, ScenePhoto, SceneSource};
use falcon_gpu::soft_edge::Curve;

/// Every adapter this machine offers, on every backend wgpu is built with (A3e, 15 November 2026: on the owner's PC
/// Vulkan, DX12 and GL on the graphics card, and DX12 on Microsoft's software renderer), each with its device, and
/// the line that names it. A test that asked only for the default adapter said nothing about the others, nor which
/// one it had run on.
fn devices() -> Vec<(String, wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::all(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
    pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        .into_iter()
        .filter_map(|a| {
            let i = a.get_info();
            let name = format!("{:?} on {} ({:?}, driver {} {})", i.backend, i.name, i.device_type, i.driver, i.driver_info);
            match pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&a.limits()), ..Default::default() })) {
                Ok((d, q)) => Some((name, d, q)),
                Err(e) => {
                    eprintln!("soft_edge_scene: {name}: no device ({e}), not run there");
                    None
                }
            }
        })
        .collect()
}

fn texture(device: &wgpu::Device, w: u32, h: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage,
        view_formats: &[],
    })
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let m = buf.slice(..).get_mapped_range();
    (0..h as usize).flat_map(|r| m[r * row as usize..r * row as usize + (w * 4) as usize].to_vec()).collect()
}

/// The picture is the window's background, the viewing area's colour over it, the photo over that and the region
/// tile over the photo, the photo only inside its clip, all at the frame position the target's texel (0, 0) stands
/// for. Flat colours make each layer's texels exact.
///
/// Run on every adapter the machine offers ([`devices`]), each named on the test's output.
///
/// FALSIFIER (L28, run): drop the clip's coverage from the photo in `scene.wgsl` (`k` from its guard and its mix: the
/// photo shows right of the clip); or
/// forget `frame_o` (every layer lands 10 px off). A3e: after a falsifier, restore the file so its modification time is
/// NEW (an editor's save, `git checkout`, `touch`), never a copy that keeps the old time (`cp -p`, `copy2`): Cargo then
/// keeps the falsified build for that crate selection, and this test fails on clean code, as it did on 15 November
/// for `-p falcon-gpu` (`docs/development/pitfalls.md`, "A falsifier's build left behind").
#[test]
fn the_side_band_s_picture_is_the_stage_as_slint_lays_it() {
    if !hw_child::in_child() {
        // The adapters it ran on, shown in an ordinary run too (libtest keeps a passing row's `eprint!` to itself).
        let err = hw_child::run_in_child(module_path!(), "the_side_band_s_picture_is_the_stage_as_slint_lays_it");
        let _ = std::io::Write::write_all(&mut std::io::stderr(), err.as_bytes());
        return;
    }
    let devices = devices();
    if devices.is_empty() {
        println!("SKIP: no GPU");
        return;
    }
    for (name, device, queue) in &devices {
        eprintln!("soft_edge_scene: {name}");
        draw_and_check(name, device, queue);
    }
}

fn draw_and_check(name: &str, device: &wgpu::Device, queue: &wgpu::Queue) {
    let solid = |rgba: [u8; 4]| {
        let t = texture(device, 4, 4, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(
            t.as_image_copy(),
            &rgba.repeat(16),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(16), rows_per_image: Some(4) },
            wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
        );
        t.create_view(&Default::default())
    };
    let (photo, region) = (solid([200, 40, 10, 255]), solid([10, 220, 30, 255]));
    // The review's fix 1 (the bottom show edge's picture): A/B Compare's half B and an overlay laid on at an opacity.
    let (photo_b, overlay) = (solid([10, 30, 200, 255]), solid([255, 255, 255, 255]));
    let target = texture(device, 100, 80, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let view = target.create_view(&Default::default());
    let mut c = SceneComposer::new(device);
    let src = SceneSource {
        photo: Some(ScenePhoto { view: &photo, rect: [20.0, 0.0, 60.0, 90.0], region: Some((&region, [40.0, 30.0, 20.0, 20.0])), clip: [0.0, 0.0, 70.0, 90.0] }),
        photo_b: Some(ScenePhoto { view: &photo_b, rect: [80.0, 0.0, 15.0, 90.0], region: None, clip: [78.0, 0.0, 32.0, 90.0] }),
        overlay: Some(SceneOverlay { view: &overlay, rect: [12, 40, 4, 4], alpha: 0.5 }),
        base: [23.0 / 255.0; 3],
        stage: [10.0 / 255.0; 3],
        stage_rect: [50.0, 0.0, 60.0, 90.0],
        ramps: Default::default(),
        scale: 1.0,
        frame_h: 0.0,
    };
    let mut enc = device.create_command_encoder(&Default::default());
    // The target's texel (0, 0) is frame pixel (10, 5).
    c.encode(queue, &mut enc, &src, &view, wgpu::TextureFormat::Rgba8Unorm, (100, 80), [10, 5, 100, 80]).expect("encode");
    queue.submit([enc.finish()]);
    let px = read(device, queue, &target);
    let at = |fx: u32, fy: u32| -> [u8; 3] {
        let i = (((fy - 5) * 100 + (fx - 10)) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    assert_eq!(at(12, 10), [23, 23, 23], "{name}: the window's background left of the photo");
    assert_eq!(at(30, 10), [200, 40, 10], "{name}: the photo");
    assert_eq!(at(45, 40), [10, 220, 30], "{name}: the region tile over the photo");
    assert_eq!(at(65, 10), [200, 40, 10], "{name}: the photo over the viewing area, inside the clip");
    assert_eq!(at(75, 10), [10, 10, 10], "{name}: past the clip: the viewing area's colour");
    assert_eq!(at(85, 10), [10, 30, 200], "{name}: half B, inside its own clip");
    assert_eq!(at(97, 10), [10, 10, 10], "{name}: past half B's photo: the viewing area's colour");
    assert_eq!(at(13, 41), [139, 139, 139], "{name}: the overlay at half opacity over the background (23 and 255)");
    assert_eq!(at(16, 41), [23, 23, 23], "{name}: past the overlay's last texel");
}

/// B4 (19 November 2026): THE BARS' GROUND WHEN THEY FADE OUT, and THE PART OF THE PHOTO NEAREST EACH BAR. With ramps on, the
/// composed ground is the stage's colour with each bar's ground over it at its ramp's opacity, the ramp the band's own
/// curve compressed into its fade (`GroundRamp::at`), to the 8 bits the window's ramp image holds: down the title bar's
/// ramp (cubic, 36 to 55 px), up the filmstrip's (the plateau, 91 to 108 px) and along the grid's (smoothstep), every pixel
/// within one level of the formula; where two ramps meet, the two layered. The near pass's three means are the strips'
/// own colours (to 1 of 255).
///
/// FALSIFIER (scene.wgsl): the ramps' product as a sum, or the fade's distance not compressed into `from .. len`, and the
/// rows fail; (near.wgsl) a strip's reads outside its rectangle, and its mean takes the other colour.
#[test]
fn the_ground_ramps_and_the_nearest_strips() {
    if !hw_child::in_child() {
        let err = hw_child::run_in_child(module_path!(), "the_ground_ramps_and_the_nearest_strips");
        let _ = std::io::Write::write_all(&mut std::io::stderr(), err.as_bytes());
        return;
    }
    let devices = devices();
    if devices.is_empty() {
        println!("SKIP: no GPU");
        return;
    }
    for (name, device, queue) in &devices {
        eprintln!("soft_edge_scene ramps: {name}");
        ramps_and_strips(name, device, queue);
    }
}

fn ramps_and_strips(name: &str, device: &wgpu::Device, queue: &wgpu::Queue) {
    let (w, h, scale) = (300u32, 260u32, 1.0f32);
    let target = texture(device, w, h, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let view = target.create_view(&Default::default());
    let ramps = [
        GroundRamp { on: true, from: 36.0, len: 55.0, curve: Some(Curve::Cubic) },
        GroundRamp { on: true, from: 91.0, len: 108.0, curve: Some(Curve::Plateau { t: 85.0366, p: 2.5 }) },
        GroundRamp { on: true, from: 120.0, len: 136.0, curve: Some(Curve::Smoothstep) },
    ];
    let (base, stage) = (23.0f64, 10.0f64);
    let src = SceneSource {
        photo: None,
        photo_b: None,
        overlay: None,
        base: [base as f32 / 255.0; 3],
        stage: [stage as f32 / 255.0; 3],
        stage_rect: [136.0, 44.0, 164.0, 114.0],
        ramps,
        scale,
        frame_h: h as f32,
    };
    let mut c = SceneComposer::new(device);
    let mut enc = device.create_command_encoder(&Default::default());
    c.encode(queue, &mut enc, &src, &view, wgpu::TextureFormat::Rgba8Unorm, (w, h), [0, 0, w, h]).expect("encode");
    queue.submit([enc.finish()]);
    let px = read(device, queue, &target);
    let at = |x: u32, y: u32| f64::from(px[((y * w + x) * 4) as usize]);
    let q = |f: f64| (f * 255.0).round() / 255.0;
    let want = |x: u32, y: u32| {
        let d = [(f64::from(y) + 0.5) / f64::from(scale), (f64::from(h - y) - 0.5) / f64::from(scale), (f64::from(x) + 0.5) / f64::from(scale)];
        let keep: f64 = (0..3).map(|i| 1.0 - q(ramps[i].at(d[i]))).product();
        stage + (base - stage) * (1.0 - keep)
    };
    for (x, y) in (0..h).map(|y| (220, y)).chain((0..w).map(|x| (x, 120))).chain([(10, 10), (130, 30), (125, 240)]) {
        let (got, w) = (at(x, y), want(x, y));
        assert!((got - w).abs() <= 1.0, "{name}: the ground at ({x}, {y}) is {got}, want {w:.2}");
    }
    assert_eq!(at(220, 20), base, "{name}: under the title bar's controls, the bar's own ground");
    assert_eq!(at(220, 60), stage, "{name}: past the title bar's band, the stage");
    // The near pass: a photo of two colours, the top half red, the bottom half blue; the top strip, the bottom strip and
    // the left half's column.
    let (pw, ph) = (64u32, 64u32);
    let photo = texture(device, pw, ph, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let mut rgba = Vec::new();
    for y in 0..ph {
        for _ in 0..pw {
            rgba.extend_from_slice(if y < ph / 2 { &[200, 40, 10, 255] } else { &[10, 30, 200, 255] });
        }
    }
    queue.write_texture(
        photo.as_image_copy(),
        &rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw * 4), rows_per_image: Some(ph) },
        wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
    );
    let pv = photo.create_view(&Default::default());
    let near = falcon_gpu::soft_edge::near::NearMean::new(device);
    let strips = [Some(([0.0, 0.0, 1.0, 0.25], (64.0, 16.0))), Some(([0.0, 0.75, 1.0, 1.0], (64.0, 16.0))), None];
    let mut enc = device.create_command_encoder(&Default::default());
    near.encode(queue, &mut enc, &pv, &strips).expect("the near pass");
    queue.submit([enc.finish()]);
    let means = read_f32(device, queue, near.texture());
    for (i, want) in [(0usize, [200.0, 40.0, 10.0]), (1, [10.0, 30.0, 200.0]), (2, [0.0; 3])] {
        for c in 0..3 {
            assert!((means[i * 4 + c] * 255.0 - want[c]).abs() <= 1.0, "{name}: strip {i}'s mean {:?}, want {want:?}", &means[i * 4..i * 4 + 3]);
        }
    }
}

fn read_f32(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<f32> {
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 256, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: None, rows_per_image: None } },
        wgpu::Extent3d { width: tex.width(), height: 1, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let v = buf.slice(..).get_mapped_range();
    v.chunks(4).take((tex.width() * 4) as usize).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

//! A9 (16 November 2026; the owner's "C", after they found the buttons' darker patch flattening the picture under
//! them "like the 1st gen glass"): THE BACKING NEVER FLATTENS. Under a button the glass is a soft shoulder on
//! brightness (`glass::backing_shoulder`, the shader's `backing`): over a ramp of brightness under one backing the
//! result rises all the way (the rule strictly; the drawn 8-bit pixels at every step where the rule rises by a level,
//! and they never fall); the darker tones are untouched; the drawn pixels are the Rust twin's.
//! FALSIFIER (run): the old ceiling put back in the shader's `backing` (`a = clamp((m - v) / (m - 16/255), 0, cap)`,
//! mixed toward the tint): "the backing is flat ...".

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{self, Frost, FrostCurve, GlassParams, GlassRenderer, GlassShape, GlassSource, Tint};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

fn read_canvas(device: &wgpu::Device, queue: &wgpu::Queue, r: &GlassRenderer) -> Vec<u8> {
    let (w, h) = r.canvas_size();
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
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
fn the_rule_rises_everywhere_and_leaves_the_darker_tones_alone() {
    for v in glass::BACKING_V.into_iter().chain([0.30]) {
        let mut last = -1.0;
        for i in 0..=1000 {
            let m = i as f32 / 1000.0;
            let f = glass::backing_shoulder(m, v, glass::BACKING_CAP);
            assert!(f > last, "v {v}: the rule is flat at {m} ({f} after {last})");
            if m <= 0.75 * v {
                assert_eq!(f, m, "v {v}: a darker tone ({m}) is changed");
            }
            last = f;
        }
        assert_eq!(glass::backing_shoulder(0.6, v, 0.0), 0.6, "cap 0 is no backing");
    }
}

#[test]
fn the_backing_never_flattens_a_ramp_under_a_button() {
    if !hw_child::run_here(module_path!(), "the_backing_never_flattens_a_ramp_under_a_button") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    const W: usize = 400;
    const H: usize = 120;
    // a ramp of brightness from black to white across the stage, grey (no colour), so the glass's mean is the ramp's
    let bytes: Vec<u8> = (0..H).flat_map(|_| (0..W).flat_map(|x| { let c = (x * 255 / (W - 1)) as u8; [c, c, c, 255] })).collect();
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
    let panel = [GlassShape { x: 10.0, y: 10.0, w: 380.0, h: 100.0, radius: 18.0 }];
    let cs = glass::canvas_size_for(&panel, 1.5, 1024);
    let mut r = GlassRenderer::new(&device, cs.0, cs.1).expect("renderer");
    let flat = GlassParams { frost: Frost::None, tint: Tint::Fixed, curve: FrostCurve::UNIFORM, light: 0.0, sheen: false, ..Default::default() };
    let mut backings = [glass::GlassBacking::default(); glass::MAX_SHAPES];
    backings[0] = glass::GlassBacking { rects: [[24.0, 40.0, 352.0, 40.0], [0.0; 4]], v: [glass::BACKING_V[0], 0.0], radius: 9.0, cap: glass::BACKING_CAP };
    let shot = |r: &mut GlassRenderer, p: &GlassParams| {
        let tiles = r.render(&queue, &src, &panel, p).expect("render");
        (tiles[0], read_canvas(&device, &queue, r))
    };
    let (t0, rest) = shot(&mut r, &flat);
    let (t1, backed) = shot(&mut r, &GlassParams { backings, ..flat });
    let at = |t: glass::GlassTile, c: &[u8], sx: usize, sy: usize| {
        let x = t.canvas[0] as i64 + sx as i64 - t.stage_origin[0] as i64;
        let y = t.canvas[1] as i64 + sy as i64 - t.stage_origin[1] as i64;
        let i = ((y as u32 * cs.0 + x as u32) * 4) as usize;
        [c[i] as f32, c[i + 1] as f32, c[i + 2] as f32]
    };
    let mean = |p: [f32; 3]| (p[0] + p[1] + p[2]) / 3.0;
    let (v, y) = (glass::BACKING_V[0], 60usize);
    let (mut last, mut worst, mut untouched, mut strict, mut last_want) = (-1.0f32, 0.0f32, 0, 0, -10.0f32);
    // every 6th stage pixel across the backing's inside (34 .. 364)
    for x in (34..=364).step_by(6) {
        let g = at(t0, &rest, x, y);
        let m = mean(g) / 255.0;
        let got = mean(at(t1, &backed, x, y));
        let want = glass::backing_shoulder(m, v, glass::BACKING_CAP) * 255.0;
        worst = worst.max((got - want).abs());
        if m < 0.75 * v - 0.01 {
            untouched += 1;
            assert!((got - mean(g)).abs() <= 1.0, "a darker tone under the button is changed at {x}: {got} from {}", mean(g));
        }
        // where the rule rises by a whole level or more between two samples, the drawn result rises too (8-bit output);
        // nowhere does it fall
        let step = want - last_want;
        if step >= 1.0 {
            strict += 1;
            assert!(got > last, "the backing is flat at stage x {x}: {got} after {last} (glass {m:.3}; the rule rises {step:.2})");
        }
        assert!(got >= last - 0.5, "the backing falls at stage x {x}: {got} after {last}");
        last = got;
        last_want = want;
    }
    assert!(worst <= 1.5, "the drawn backing is not the rule: {worst:.2} levels off");
    assert!(untouched >= 3, "premise: some of the ramp lies under the knee ({untouched})");
    assert!(strict >= 15, "premise: the ramp crosses the shoulder in whole-level steps ({strict})");
    println!("BACKING-RAMP: rises at every step where the rule rises a level ({strict} steps), never falls; the darker tones untouched ({untouched} samples); drawn within {worst:.2} levels of the rule; brightest sample {last}");
}

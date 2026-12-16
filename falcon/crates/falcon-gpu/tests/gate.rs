//! Job 5 of the laptop work (18 November 2026): THE GATED PASSES DRAW WHAT THEIR UNGATED NAMESAKES DRAW, OR NOTHING. A
//! big panel whose glass is kept records its heavy passes in every frame; their vertex stage reads the gate's flag
//! (`panel_glass::Gate`) and draws nothing when nothing beneath changed. Here, on a device with the app's limits: with
//! the flag at 1 a gated encode writes exactly the bytes the ungated one writes; with the flag at 0 its target keeps
//! every byte it held.

use falcon_gpu::glass::GlassKit;
use falcon_gpu::panel_glass::Gate;
use falcon_gpu::soft_edge::{Curve, EdgeBand, EdgeSide, EdgeSource, EdgeTarget, SoftEdgeRenderer};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let limits = falcon_gpu::app_device_limits(&adapter.limits());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })).ok()?;
    device.on_uncaptured_error(std::sync::Arc::new(|e| panic!("a validation error: {e}")));
    Some((device, queue))
}

fn texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gate-test"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn pattern(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let mut v = vec![0u8; (w * h * 4) as usize];
    for (i, px) in v.chunks_mut(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed).rotate_left(5);
        px.copy_from_slice(&[(x * 255 / w) as u8 ^ (n as u8 & 31), (y * 255 / h) as u8, (n >> 8) as u8, 255]);
    }
    v
}

fn write(queue: &wgpu::Queue, t: &wgpu::Texture, px: &[u8]) {
    queue.write_texture(
        t.as_image_copy(),
        px,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.width() * 4), rows_per_image: Some(t.height()) },
        wgpu::Extent3d { width: t.width(), height: t.height(), depth_or_array_layers: 1 },
    );
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, t: &wgpu::Texture) -> Vec<u8> {
    let row = (t.width() * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * t.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(t.height()) } },
        wgpu::Extent3d { width: t.width(), height: t.height(), depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let d = buf.slice(..).get_mapped_range();
    (0..t.height() as usize).flat_map(|y| d[y * row as usize..y * row as usize + t.width() as usize * 4].to_vec()).collect()
}

/// THE SOFT EDGE'S GATED VARIANT (step 3). Two bands (a flat 12 px frost as a big panel's, and a band whose blur grows
/// toward the edge as the window's) from one picture, drawn by `SoftEdgeRenderer::new` and by `new_gated`: with the
/// flag at 1 the same bytes; with it at 0 the gated encode leaves its target as it was.
/// FALSIFIERS: `vs_gated` without its test (it draws whatever the flag); the test inverted (`>= 0.5`).
#[test]
fn the_soft_edges_gated_passes_draw_the_same_or_nothing() {
    let Some((device, queue)) = device() else {
        eprintln!("skip: no adapter");
        return;
    };
    let kit = GlassKit::new(&device);
    let gate = Gate::new(&kit);
    let (w, h) = (640u32, 400u32);
    let src = texture(&device, w, h);
    write(&queue, &src, &pattern(w, h, 1));
    let sv = src.create_view(&Default::default());
    let bands = [
        EdgeBand { rect: [40, 30, 300, 280], from: EdgeSide::Top, length: 280.0 / 1.5 + 1.0, scale: 1.5, sigma_edge: 12.0, blur: Curve::Plateau { t: 0.5, p: 1.0 }, shade_edge: 0.0, shade: Curve::Cubic, tone: [0.0; 3] },
        EdgeBand { rect: [0, 300, w, 100], from: EdgeSide::Bottom, length: 60.0, scale: 1.5, sigma_edge: 40.0, blur: Curve::Plateau { t: 85.0366, p: 2.5 }, shade_edge: 0.75, shade: Curve::Cubic, tone: [0.1; 3] },
    ];
    let before = pattern(w, h, 7);
    let draw = |r: &mut SoftEdgeRenderer, flag: Option<bool>| -> Vec<u8> {
        let target = texture(&device, w, h);
        write(&queue, &target, &before);
        let tv = target.create_view(&Default::default());
        let mut enc = device.create_command_encoder(&Default::default());
        if let Some(f) = flag {
            gate.set(&mut enc, f);
        }
        r.encode(&queue, &mut enc, &EdgeSource { view: &sv, size: (w, h), frame_rect: [0, 0, w, h] }, &bands, &EdgeTarget { view: &tv, format: wgpu::TextureFormat::Rgba8Unorm, size: (w, h), origin: [0, 0] }, None)
            .expect("encoded");
        queue.submit([enc.finish()]);
        read(&device, &queue, &target)
    };
    let mut plain = SoftEdgeRenderer::new(&device);
    let mut gated = SoftEdgeRenderer::new_gated(&device, gate.layout(), gate.bind());
    plain.prepare(wgpu::TextureFormat::Rgba8Unorm);
    gated.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let want = draw(&mut plain, None);
    assert!(want != before, "premise: the bands change their target");
    assert!(draw(&mut gated, Some(true)) == want, "flag 1: the gated encode draws the ungated one's bytes");
    assert!(draw(&mut gated, Some(false)) == before, "flag 0: the gated encode leaves its target as it was");
    assert!(draw(&mut gated, Some(true)) == want, "flag 1 again");
}

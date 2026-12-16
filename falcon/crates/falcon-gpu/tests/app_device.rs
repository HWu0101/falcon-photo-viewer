//! The review of the new look's fix 0 (16 November 2026): **EVERY PIPELINE FALCON MAKES ON THE APP'S DEVICE IS MADE
//! ON A DEVICE WITH EXACTLY THE APP'S LIMITS.** The window's renderer asks for the lowest set every adapter gives
//! (`falcon_gpu::app_device_limits`: no storage buffers, no storage textures, 16 KB uniform blocks), and the soft
//! edge's first build read a storage buffer: it passed every offscreen proof on a device with the adapter's own
//! limits and was never drawn in the app. Here each pass that runs on that device is built, and the soft edge and its
//! picture are also drawn once, on such a device; any validation error panics (wgpu's handler, made explicit below),
//! so this class of mistake fails a test.
//!
//! On the app's device: the glass (the scene-fed panels and the real backdrop's, both materials, both frame
//! formats), the soft edge (its seven passes and the compose pass), the soft edge's picture (with Compare's half B
//! and the side band's overlay), the big panels' list fade (A7, `list_fade`), the title bar's C2 (A7 batch 2: the
//! compose pass reading the bar's weight, the weight's six passes and the overlay below the bar), and the photo's YUV
//! upload pass. The photo's colour pass is built in
//! `shader_compile.rs` on the same limits (its layout lives in the app crate). Not on it, and so not here: the RAW
//! developer and the HEIC assembler (each makes a device of its own with the adapter's limits), and the staged
//! uploads (copies only, no pipeline).
//!
//! FALSIFIER (run): put the soft edge's tables back in a storage buffer (`var<storage, read> rows` in
//! `soft_edge.wgsl` and a `Storage` binding in `SoftEdgeRenderer::new`): "Too many bindings of type StorageBuffers
//! in Stage FRAGMENT, limit is 0".

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use std::sync::Arc;

use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer};
use falcon_gpu::soft_edge::scene::{SceneComposer, SceneOverlay, ScenePhoto, SceneSource};
use falcon_gpu::soft_edge::{Curve, EdgeBand, EdgeSide, EdgeSource, EdgeTarget, SoftEdgeRenderer};

fn app_device() -> Option<(wgpu::Device, wgpu::Queue, wgpu::Limits)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let limits = falcon_gpu::app_device_limits(&adapter.limits());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits.clone(), ..Default::default() })).ok()?;
    device.on_uncaptured_error(Arc::new(|e| panic!("a validation error on the app's device limits: {e}")));
    Some((device, queue, limits))
}

fn texture(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("app-device-test"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

#[test]
fn every_pipeline_is_made_on_the_apps_device_limits() {
    if !hw_child::run_here(module_path!(), "every_pipeline_is_made_on_the_apps_device_limits") {
        return;
    }
    let Some((device, queue, limits)) = app_device() else {
        eprintln!("app_device: no GPU adapter - skipping");
        return;
    };
    assert_eq!(limits.max_storage_buffers_per_shader_stage, 0, "premise: the app's set has no storage buffer");
    assert_eq!(limits.max_uniform_buffer_binding_size, 16 << 10, "premise: 16 KB uniform blocks");

    // The glass: both materials' pipelines, the real backdrop's in both window formats.
    let kit = GlassKit::new(&device);
    let mut glass_r = GlassRenderer::with_kit(kit, 512, 256).expect("the glass renderer");
    let panels = GlassParams { transmission: glass::PANEL_TRANSMISSION, ..Default::default() };
    let menus = GlassParams { twoway_sigma: glass::MENU_FROST_SIGMA, transmission: glass::MENU_TRANSMISSION, ..panels };
    for p in [&panels, &menus] {
        glass_r.prepare(p);
    }
    for format in [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm] {
        glass_r.prepare_backdrop(format);
        for p in [&panels, &menus] {
            glass_r.prepare_backdrop_binds(p);
        }
    }

    // The soft edge's picture: the photo, half B, a region tile, the side band's overlay.
    let photo = texture(&device, 64, 48, wgpu::TextureFormat::Rgba8Unorm);
    let side = texture(&device, 128, 600, wgpu::TextureFormat::Rgba8Unorm);
    let pv = photo.create_view(&Default::default());
    let sv = side.create_view(&Default::default());
    let (w, h) = (1200u32, 600u32);
    let pic = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
    let picv = pic.create_view(&Default::default());
    let mut composer = SceneComposer::new(&device);
    composer.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let src = SceneSource {
        photo: Some(ScenePhoto { view: &pv, rect: [0.0, 0.0, 600.0, 600.0], region: Some((&pv, [100.0, 100.0, 50.0, 50.0])), clip: [0.0, 0.0, 600.0, 600.0] }),
        photo_b: Some(ScenePhoto { view: &pv, rect: [602.0, 0.0, 598.0, 600.0], region: Some((&pv, [700.0, 100.0, 50.0, 50.0])), clip: [602.0, 0.0, 598.0, 600.0] }),
        overlay: Some(SceneOverlay { view: &sv, rect: [0, 0, 128, 600], alpha: 0.5 }),
        base: [0.1; 3],
        stage: [0.04; 3],
        stage_rect: [0.0, 0.0, w as f32, h as f32],
        ramps: Default::default(),
        scale: 1.0,
        frame_h: 0.0,
    };
    let mut enc = device.create_command_encoder(&Default::default());
    composer.encode(&queue, &mut enc, &src, &picv, wgpu::TextureFormat::Rgba8Unorm, (w, h), [0, 0, w, h]).expect("the picture");
    queue.submit([enc.finish()]);

    // The soft edge: every pass compiled, then eight bands drawn at once (the most one call takes, the tables at
    // their largest) from that picture, at 200 %.
    let mut edge = SoftEdgeRenderer::new(&device);
    edge.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let target = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
    let tv = target.create_view(&Default::default());
    let band = |rect: [u32; 4], from: EdgeSide, length: f32| EdgeBand {
        rect,
        from,
        length,
        scale: 2.0,
        sigma_edge: 40.0,
        blur: Curve::Plateau { t: 85.0366, p: 2.5 },
        shade_edge: 0.75,
        shade: Curve::Cubic,
        tone: [0.1; 3],
    };
    let bands = [
        band([0, 0, w, 110], EdgeSide::Top, 55.0),
        band([0, h - 216, w / 2, 216], EdgeSide::Bottom, 108.0),
        band([w / 2, h - 216, w / 2, 216], EdgeSide::Bottom, 108.0),
        band([0, 0, 300, h / 2], EdgeSide::Left, 150.0),
        band([0, h / 2, 300, h / 2], EdgeSide::Left, 150.0),
        band([w - 300, 0, 300, h / 2], EdgeSide::Right, 150.0),
        band([w - 300, h / 2, 300, h / 2], EdgeSide::Right, 150.0),
        band([400, 0, 400, 110], EdgeSide::Top, 55.0),
    ];
    let esrc = EdgeSource { view: &picv, size: (w, h), frame_rect: [0, 0, w, h] };
    let tgt = EdgeTarget { view: &tv, format: wgpu::TextureFormat::Rgba8Unorm, size: (w, h), origin: [0, 0] };
    let mut enc = device.create_command_encoder(&Default::default());
    edge.encode(&queue, &mut enc, &esrc, &bands, &tgt, None).expect("eight bands");
    queue.submit([enc.finish()]);

    // A7 batch 2 (C2): the bar's weight measured from that picture (its six passes), the title bar's band composed
    // with it (the compose pass's sixth binding), and the overlay below the bar drawn in both window formats.
    use falcon_gpu::soft_edge::c2::{C2Overlay, C2Params, C2Row};
    let mut row = C2Row::new(&device);
    row.prepare(wgpu::TextureFormat::Rgba8Unorm);
    row.prepare(wgpu::TextureFormat::Bgra8Unorm);
    let p = C2Params { scale: 2.0, frame_w: w, k: 0.3 };
    let mut enc = device.create_command_encoder(&Default::default());
    row.encode(&queue, &mut enc, &picv, [0, 0, w as i32, h as i32], &p).expect("the bar's weight");
    queue.submit([enc.finish()]);
    edge.set_c2(Some(falcon_gpu::soft_edge::C2Compose { view: row.shown_view().clone(), scale: 2.0, split_rows: 88, cells: p.cells() }));
    let mut enc = device.create_command_encoder(&Default::default());
    edge.encode(&queue, &mut enc, &esrc, &bands[..1], &tgt, None).expect("the title bar's band with C2");
    queue.submit([enc.finish()]);
    let ov = C2Overlay { first_row: 88, rows: 118, shade_edge: 0.75, length: 55.0, tone: [0.1; 3] };
    for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm] {
        let o = texture(&device, w, ov.rows, format);
        let mut enc = device.create_command_encoder(&Default::default());
        row.encode_overlay(&queue, &mut enc, &o, &p, &ov).expect("the overlay below the bar");
        queue.submit([enc.finish()]);
    }
    // SOFTEDGE (5 December 2026): the glass quality's Efficient, on the same limits: C2's measure on a half-size picture
    // (its own first pass and a sampler in the layout), and the bands at Efficient's work (the compose pass's bilinear
    // B-spline).
    row.set_half(true);
    let mut enc = device.create_command_encoder(&Default::default());
    row.encode(&queue, &mut enc, &picv, [0, 0, w as i32, h as i32], &p).expect("the bar's weight on a half-size picture");
    queue.submit([enc.finish()]);
    edge.set_work(falcon_gpu::soft_edge::Work::EFFICIENT);
    let mut enc = device.create_command_encoder(&Default::default());
    edge.encode(&queue, &mut enc, &esrc, &bands[..1], &tgt, None).expect("the title bar's band at Efficient");
    queue.submit([enc.finish()]);
    edge.set_work(falcon_gpu::soft_edge::Work::FULL);
    assert_eq!(row.pipeline_count(), 9, "seven passes (including the half-size measure's first pass) and the overlay in two formats");
    // A7 batch 2 (Q7-G, K2b): the big panels' frost (the soft edge's pyramid at one sigma), their glass from it, and the
    // blocks' composite, frost, measure and draw, on the app's limits, once.
    {
        use falcon_gpu::panel_glass::{PanelBlocks, PanelGlass};
        let mut pg = PanelGlass::new(&device);
        pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
        pg.prepare(wgpu::TextureFormat::Bgra8Unorm);
        let frame = texture(&device, w, h, wgpu::TextureFormat::Bgra8Unorm);
        let shape = falcon_gpu::glass::GlassShape { x: 30.0, y: 40.0, w: 540.0, h: 500.0, radius: 18.0 };
        let blocks = PanelBlocks { rects: vec![[60.0, 120.0, 480.0, 160.0], [60.0, 300.0, 480.0, 66.0]], clip: [30.0, 100.0, 570.0, 520.0], radius: 0.0 };
        let big = GlassParams { frost: falcon_gpu::glass::Frost::None, tint: falcon_gpu::glass::Tint::Glass, contrast: 3.0, scale: 1.5, ..panels };
        let mut glass_r = GlassRenderer::with_kit(GlassKit::new(&device), 1024, 1024).expect("a glass renderer for the panel");
        glass_r.set_atlas_size(1024, 1024);
        glass_r.prepare(&big);
        let bend = falcon_gpu::glass::bend_reach(&big);
        let read = PanelGlass::read_rect(&shape, 1.5, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&blocks), (w, h)).expect("read").expect("inside");
        let mut enc = device.create_command_encoder(&Default::default());
        let lay = {
            let f = pg.frost(&queue, &mut enc, &frame, read, &shape, 1.5, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("the panel's frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            glass_r.encode_backdrop_given(&queue, &mut enc, &v, t0, sz, valid, &shape, [0, 0], &big, None).expect("the panel's glass")
        };
        let canvas = glass_r.canvas_texture().clone();
        pg.blocks(&queue, &mut enc, &canvas, lay.canvas, lay.canvas_org, &shape, &blocks, 1.5).expect("the blocks");
        queue.submit([enc.finish()]);
        assert_eq!(pg.pipeline_count(), 8, "the blocks' six passes and their draw in two formats");
    }

    // Job 5 (18 November 2026): a big panel whose glass is kept: the comparison of the frame beneath with the last frame's
    // into the gate's flag (a pass of points), two frames, on the app's limits.
    {
        use falcon_gpu::panel_glass::{PanelBlocks, PanelGlass, PanelKept};
        let kit = GlassKit::new(&device);
        let mut pg = PanelGlass::with_keeping(&kit);
        pg.prepare(wgpu::TextureFormat::Bgra8Unorm);
        let frame = texture(&device, w, h, wgpu::TextureFormat::Bgra8Unorm);
        let shape = falcon_gpu::glass::GlassShape { x: 30.0, y: 40.0, w: 540.0, h: 500.0, radius: 18.0 };
        let blocks = PanelBlocks { rects: vec![[60.0, 120.0, 480.0, 160.0]], clip: [30.0, 100.0, 570.0, 520.0], radius: 0.0 };
        let big = GlassParams { frost: falcon_gpu::glass::Frost::None, tint: falcon_gpu::glass::Tint::Glass, contrast: 3.0, scale: 1.5, ..panels };
        let mut glass_r = GlassRenderer::with_kit(kit.clone(), 1024, 1024).expect("a glass renderer for the panel");
        glass_r.set_atlas_size(1024, 1024);
        glass_r.prepare(&big);
        let bend = falcon_gpu::glass::bend_reach(&big);
        let read = PanelGlass::read_rect(&shape, 1.5, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&blocks), (w, h)).expect("read").expect("inside");
        let mut kept = PanelKept::default();
        for _ in 0..2 {
            let mut enc = device.create_command_encoder(&Default::default());
            let lay = {
                let f = pg.frost_kept(&queue, &mut enc, &frame, read, &shape, 1.5, falcon_gpu::panel_glass::PANEL_FROST, bend, &mut kept).expect("the panel's frost");
                let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
                glass_r.encode_backdrop_given(&queue, &mut enc, &v, t0, sz, valid, &shape, [0, 0], &big, None).expect("the panel's glass")
            };
            let canvas = glass_r.canvas_texture().clone();
            pg.blocks_kept(&queue, &mut enc, &canvas, lay.canvas, lay.canvas_org, &shape, &blocks, 1.5, &mut kept).expect("the blocks");
            pg.finish(&queue, &mut kept);
            queue.submit([enc.finish()]);
            pg.kept_drawn(&mut kept);
        }
    }

    // A7 (P2 C): the big panels' list fade: its pass, drawn once from a canvas into a fade texture.
    let mut fade = falcon_gpu::list_fade::ListFade::new(&device);
    let canvas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("app-device-fade-canvas"),
        size: wgpu::Extent3d { width: 256, height: 128, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let fade_tex = texture(&device, 512, 384, wgpu::TextureFormat::Rgba8Unorm);
    let mut enc = device.create_command_encoder(&Default::default());
    fade.encode(&queue, &mut enc, &canvas, [10, 20, 200, 56], &fade_tex, [0, 256]).expect("the list fade");
    queue.submit([enc.finish()]);

    // The photo's YUV upload pass.
    falcon_gpu::YuvConvert::new(&device).expect("the YUV pass");

    // Library roll: vertex instances, sampled array pages, no storage or compute. Its frame and
    // throughput rows live in roll_pass.rs. Falsifier: change its uniform binding to Storage.
    falcon_gpu::roll::RollRenderer::new(&device);

    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    eprintln!("app_device: every pipeline made and the soft edge drawn on the app's limits");
}

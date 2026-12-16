//! The adaptive glass keeps its shown transmission and residual per surface on the GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{self, EASE_SLOTS, Frost, GlassParams, GlassRenderer, GlassShape, GlassSource, MAX_SHAPES, ShapeEase, Tint};

const SIZE: (u32, u32) = (96, 64);
const SHAPE: GlassShape = GlassShape { x: 16.0, y: 12.0, w: 64.0, h: 40.0, radius: 6.0 };
const SNAP: f32 = 1.0 / 1024.0;

struct Scene {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: GlassRenderer,
    bright: wgpu::TextureView,
    dark: wgpu::TextureView,
}

fn material() -> GlassParams {
    GlassParams {
        scale: 1.0,
        frost: Frost::None,
        tint: Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        light: 0.0,
        shadow: false,
        sheen: false,
        ..Default::default()
    }
}

impl Scene {
    fn new(row: &str) -> Option<Self> {
        if !hw_child::run_here(module_path!(), row) {
            return None;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            eprintln!("glass ease: no GPU adapter - skipping");
            return None;
        };
        let required_features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features,
            required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
            ..Default::default()
        }))
        .expect("glass device");
        let size = glass::canvas_size_for(&[SHAPE], 1.0, 1024);
        let mut renderer = GlassRenderer::new(&device, size.0, size.1).unwrap();
        renderer.prepare(&material());
        let bright = picture(&device, &queue, 243);
        let dark = picture(&device, &queue, 32);
        Some(Self { device, queue, renderer, bright, dark })
    }

    fn draw(&mut self, bright: bool, params: &GlassParams) {
        self.draw_with_gate(bright, params, None);
    }

    fn draw_with_gate(&mut self, bright: bool, params: &GlassParams, gate: Option<bool>) {
        let view = if bright { &self.bright } else { &self.dark };
        let valid = [0, 0, SIZE.0, SIZE.1];
        let mut enc = self.device.create_command_encoder(&Default::default());
        if let Some(open) = gate {
            let gate = falcon_gpu::panel_glass::Gate::new(self.renderer.kit());
            gate.set(&mut enc, open);
            self.renderer.encode_backdrop_given_gated(&self.queue, &mut enc, view, [0, 0], SIZE, valid, &SHAPE, [0, 0], params, None, gate.bind()).unwrap();
        } else {
            self.renderer.encode_backdrop_given(&self.queue, &mut enc, view, [0, 0], SIZE, valid, &SHAPE, [0, 0], params, None).unwrap();
        }
        self.queue.submit([enc.finish()]);
    }

    fn strength(&self) -> [f32; 2] {
        let data = self.read(self.renderer.strength_texture(), 8);
        [f16(&data[..2]), f16(&data[2..4])]
    }

    fn slots(&self, slot: u16) -> (f32, f32) {
        let state = self.renderer.ease_state_texture();
        let resid = self.renderer.ease_resid_texture();
        assert_eq!(state.format(), wgpu::TextureFormat::R32Float);
        assert_eq!(resid.format(), wgpu::TextureFormat::R32Float);
        assert_eq!((state.width(), state.height()), (EASE_SLOTS as u32, 1));
        assert_eq!(state.size(), resid.size());
        let at = usize::from(slot) * 4;
        let value = |tex| f32::from_le_bytes(self.read(tex, 4)[at..at + 4].try_into().unwrap());
        (value(state), value(resid))
    }

    fn read(&self, texture: &wgpu::Texture, bpp: u32) -> Vec<u8> {
        let used = texture.width() * bpp;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let row = used.div_ceil(align) * align;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(texture.height()),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            texture.size(),
        );
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("map readback"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        buf.slice(..).get_mapped_range().chunks_exact(row as usize).flat_map(|r| r[..used as usize].iter().copied()).collect()
    }
}

fn picture(device: &wgpu::Device, queue: &wgpu::Queue, grey: u8) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        &[grey, grey, grey, 255].repeat((SIZE.0 * SIZE.1) as usize),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.0 * 4), rows_per_image: None },
        tex.size(),
    );
    tex.create_view(&Default::default())
}

// Transmission and luminance are nonnegative finite half floats.
fn f16(data: &[u8]) -> f32 {
    let bits = u16::from_le_bytes(data.try_into().unwrap());
    let exponent = i32::from(bits >> 10);
    let fraction = f32::from(bits & 1023);
    if exponent == 0 { fraction * 2.0f32.powi(-24) } else { (1.0 + fraction / 1024.0) * 2.0f32.powi(exponent - 15) }
}

fn easing(slot: u16, snap: bool) -> GlassParams {
    let mut p = material();
    p.ease[0] = Some(ShapeEase { slot, k_dark: 0.5, k_clear: 0.1, snap });
    p
}

#[test]
fn transmission_darkens_fast_and_clears_slowly() {
    let Some(mut s) = Scene::new("transmission_darkens_fast_and_clears_slowly") else { return };
    let slot = 11;
    s.draw(true, &material());
    let [bright_t, bright_p] = s.strength();
    s.draw(false, &material());
    let [dark_t, dark_p] = s.strength();
    assert!(bright_t < 0.5 && dark_t == 1.0);
    s.draw(true, &easing(slot, true));
    let mut expected = bright_t;
    for (bright, t, p, k) in [(false, dark_t, dark_p, 0.1); 3].into_iter().chain([(true, bright_t, bright_p, 0.5); 3]) {
        s.draw(bright, &easing(slot, false));
        expected += (t - expected) * k;
        let (shown, residual) = s.slots(slot);
        let [drawn, measured] = s.strength();
        assert!((shown - expected).abs() <= 1e-3, "shown {shown}, expected {expected} over bright={bright}");
        assert!((drawn - shown).abs() <= 1e-3, "strength must carry the eased transmission");
        assert_eq!(measured, p, "easing must preserve P");
        assert!((residual - (t - shown).abs()).abs() <= 1e-6);
    }

    let params = GlassParams { repeat: 3, ..easing(slot, false) };
    s.draw(false, &params);
    expected += (dark_t - expected) * 0.1;
    let (shown, _) = s.slots(slot);
    assert!((shown - expected).abs() <= 1e-3, "benchmark repeats must take one ease step per frame");
    assert!((s.strength()[0] - shown).abs() <= 1e-3, "repeats must keep using the eased T");
}

#[test]
fn snap_and_settle_at_the_target() {
    let Some(mut s) = Scene::new("snap_and_settle_at_the_target") else { return };
    let slot = 4;
    s.draw(true, &material());
    let [bright_t, _] = s.strength();
    s.draw(true, &easing(slot, true));
    assert_eq!(s.slots(slot), (bright_t, 0.0), "explicit snap uses the target immediately");
    let mut params = easing(slot, false);
    let ease = params.ease[0].as_mut().unwrap();
    ease.k_clear = 1.0 - 0.5 * SNAP / (1.0 - bright_t);
    let candidate = bright_t + (1.0 - bright_t) * ease.k_clear;
    assert!(candidate < 1.0 && 1.0 - candidate < SNAP);
    s.draw(false, &params);
    assert_eq!(s.slots(slot), (1.0, 0.0), "settling near the target must land on it");
    s.draw(true, &easing(slot, false));
    let (shown, residual) = s.slots(slot);
    assert!(shown > bright_t && shown < 1.0 && residual > SNAP);
    assert!((residual - (bright_t - shown).abs()).abs() <= 1e-6);
}

#[test]
fn alternating_surfaces_keep_their_own_slots() {
    let Some(mut s) = Scene::new("alternating_surfaces_keep_their_own_slots") else { return };
    let (a, b) = (3, 63);
    s.draw(true, &easing(a, true));
    s.draw(false, &easing(b, true));
    s.draw(false, &easing(a, false));
    let a_before = s.slots(a);
    assert!(a_before.0 < 1.0 && a_before.1 > SNAP);
    s.draw(true, &easing(b, false));
    assert_eq!(s.slots(a), a_before);
    let b_before = s.slots(b);
    assert!(b_before.0 < 1.0 && b_before.1 > SNAP);
    s.draw_with_gate(false, &easing(a, false), Some(false));
    assert_eq!(s.slots(a), a_before, "a closed gate keeps the shown T and residual");
    s.draw_with_gate(false, &easing(a, false), Some(true));
    assert_eq!(s.slots(b), b_before);
    assert!(s.slots(a).0 > a_before.0);
}

#[test]
fn all_none_preserves_the_canvas_strength_and_pass_count() {
    let Some(mut s) = Scene::new("all_none_preserves_the_canvas_strength_and_pass_count") else { return };
    let params = material();
    let all_none = GlassParams { ease: [None; MAX_SHAPES], ..params };
    s.draw(true, &params);
    let canvas = s.read(s.renderer.canvas_texture(), 4);
    let strength = s.read(s.renderer.strength_texture(), 8);
    s.draw(true, &all_none);
    assert!(s.read(s.renderer.canvas_texture(), 4) == canvas, "all None must match the default canvas bytes");
    assert_eq!(s.read(s.renderer.strength_texture(), 8), strength);
    assert_eq!(all_none.passes(), 6, "five measuring passes and one glass pass");

    // An exact-size timestamp set detects an extra recorded pass on the scene-fed path.
    if s.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        let queries = s.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 12 });
        let src = GlassSource {
            photo: &s.bright,
            photo_rect: [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
            region: None,
            outside: [0.0; 3],
            scrim: [0.0; 4],
        };
        let mut enc = s.device.create_command_encoder(&Default::default());
        s.renderer.encode(&s.queue, &mut enc, &src, &[SHAPE], &all_none, Some(&queries)).unwrap();
        s.queue.submit([enc.finish()]);
    }

    let eased = easing(0, false);
    s.draw(false, &easing(0, true));
    s.draw(true, &eased);
    assert!(s.read(s.renderer.canvas_texture(), 4) != canvas, "the canvas test can distinguish eased transmission");
    assert_eq!(eased.passes(), all_none.passes() + 1);
    let slots = s.slots(0);
    s.draw(true, &all_none);
    assert!(s.read(s.renderer.canvas_texture(), 4) == canvas, "a later all-None draw must use the measured T");
    assert_eq!(s.read(s.renderer.strength_texture(), 8), strength);
    assert_eq!(s.slots(0), slots);
}

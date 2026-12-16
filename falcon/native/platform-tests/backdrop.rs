//! Stage 5a of the glass trial (`memory_archive/rounds/2026-11-12_glass_trial/BRIEF-5.md`, C1 item 6):
//! Falcon's patched FemtoVG renderer (`vendor/i-slint-renderer-femtovg`, the backdrop hook) on a real
//! GPU, headless. The stage 5 spike's checks, moved into the repository: a marker reads what Slint drew
//! beneath it in the SAME frame (one render of a fresh scene equals a staged oracle, byte for byte);
//! items before it are untouched and items after it are drawn on top; an upper marker sees a lower
//! one's result; a marker in a translated, clipped parent lands where it should; a marker in a Slint
//! layer is reported and never drawn for (the layer guard); the second of two markers side by side
//! costs no flush (the flush lever); and with no marker the patched renderer's pictures are the
//! unpatched renderer's, byte for byte (the spike's 28 pictures, by hash, on the adapter they came
//! from). A process of its own, because it installs its own Slint platform.

#[path = "../../crates/test-support/hw_child.rs"]
mod hw_child;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

// The scenes, verbatim from the spike (`agent_scratch/step5_spike/spike/src/scenes.rs`), so the
// pictures can be compared with its unpatched renderer's. All coordinates are even logical pixels,
// so they are whole device pixels at 150 %.
slint::slint! {
    export struct Tile { x: int, y: int, w: int, h: int }
    export component SceneFrameTrace inherits Window {
        in property <bool> go;
        in property <color> tone: #102030;
        Rectangle {
            x: root.go ? 100px : 0px; y: 10px; width: 20px; height: 20px;
            background: root.tone;
            animate x { duration: 180ms; }
        }
    }

    // Everything "beneath": a gradient, a hard-edged checker, a bordered rounded rectangle, a disc, text.
    component Backdrop inherits Rectangle {
        width: 640px;
        height: 400px;
        Rectangle {
            x: 0; y: 0; width: 640px; height: 400px;
            background: @linear-gradient(90deg, #ff2000 0%, #20ff40 50%, #2040ff 100%);
        }
        for row in 12: Rectangle {
            x: 40px; y: 30px + row * 16px; width: 320px; height: 16px;
            for col in 20: Rectangle {
                x: col * 16px; y: 0; width: 16px; height: 16px;
                background: Math.mod(row + col, 2) == 0 ? #ffffff : #000000;
            }
        }
        Rectangle {
            x: 380px; y: 220px; width: 140px; height: 90px;
            border-radius: 12px; border-width: 4px; border-color: #102040; background: #e0e0ff;
        }
        Rectangle { x: 60px; y: 250px; width: 80px; height: 80px; border-radius: 40px; background: #ff8800; }
        Text { x: 380px; y: 330px; text: "Beneath text 0123"; font-size: 24px; color: #000000; }
    }

    export component ScenePlain inherits Window {
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Rectangle { x: 180px; y: 100px; width: 80px; height: 60px; background: #ffcc00; }
        Text { x: 30px; y: 20px; text: "Over the glass"; font-size: 20px; color: #ffffff; }
    }

    // One marker, then an opaque rectangle and a text over it.
    export component SceneBasic inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Image {
            visible: root.stage >= 1;
            x: 20px; y: 10px; width: 200px; height: 120px;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
            source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
        }
        Rectangle { visible: root.stage >= 1; x: 180px; y: 100px; width: 80px; height: 60px; background: #ffcc00; }
        Text { visible: root.stage >= 1; x: 30px; y: 20px; text: "Over the glass"; font-size: 20px; color: #ffffff; }
    }

    // Two markers at different depths; the upper overlaps the lower, the rectangle and the text.
    export component SceneTwo inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Image {
            visible: root.stage >= 1;
            x: 20px; y: 10px; width: 200px; height: 120px;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
            source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
        }
        Rectangle { visible: root.stage >= 1; x: 180px; y: 100px; width: 80px; height: 60px; background: #ffcc00; }
        Text { visible: root.stage >= 1; x: 30px; y: 20px; text: "Over the glass"; font-size: 20px; color: #ffffff; }
        Image {
            visible: root.stage >= 2;
            x: 140px; y: 70px; width: 160px; height: 100px;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[1].x; source-clip-y: root.tiles[1].y;
            source-clip-width: root.tiles[1].w; source-clip-height: root.tiles[1].h;
        }
        Rectangle { visible: root.stage >= 2; x: 270px; y: 150px; width: 50px; height: 40px; background: #00ccff; }
        Text { visible: root.stage >= 2; x: 150px; y: 140px; text: "Second"; font-size: 18px; color: #000000; }
    }

    // A marker inside a translated parent inside a clipping parent: window position (280, 64),
    // 200 x 120, of which the clip (300, 40, 160, 100) lets x 300..460, y 64..140 show.
    export component SceneClip inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Rectangle {
            x: 300px; y: 40px; width: 160px; height: 100px;
            clip: true;
            Rectangle {
                x: -30px; y: 20px; width: 260px; height: 200px;
                Image {
                    visible: root.stage >= 1;
                    x: 10px; y: 4px; width: 200px; height: 120px;
                    source: root.canvas; image-fit: fill;
                    source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
                    source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
                }
                Text { visible: root.stage >= 1; x: 40px; y: 30px; text: "Clipped"; font-size: 20px; color: #ffff00; }
            }
        }
    }

    // The naive fading pill: a parent with opacity 0.6 holding the marker and its contents. Slint
    // renders such a subtree into a layer.
    export component SceneLayer inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Rectangle { x: 80px; y: 200px; width: 240px; height: 100px; background: root.under; }
        Rectangle {
            visible: root.stage >= 1;
            x: 100px; y: 180px; width: 200px; height: 120px;
            opacity: 0.6;
            Image {
                x: 0; y: 0; width: 200px; height: 120px;
                source: root.canvas; image-fit: fill;
                source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
                source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
            }
            Text { x: 10px; y: 10px; text: "pill"; font-size: 20px; color: #ffffff; }
            Rectangle { x: 150px; y: 80px; width: 40px; height: 30px; background: #00ff88; }
        }
    }

    // The same pill with the fade split: the marker image carries its own opacity (a lone item:
    // no layer), and the contents fade as a sibling group.
    export component SceneSplit inherits Window {
        in property <float> fade: 0.6;
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Rectangle { x: 80px; y: 200px; width: 240px; height: 100px; background: root.under; }
        if root.stage >= 1: Image {
            x: 100px; y: 180px; width: 200px; height: 120px;
            opacity: root.fade;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
            source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
        }
        if root.stage >= 1: Rectangle {
            x: 100px; y: 180px; width: 200px; height: 120px;
            opacity: 0.6;
            Text { x: 10px; y: 10px; text: "pill"; font-size: 20px; color: #ffffff; }
            Rectangle { x: 150px; y: 80px; width: 40px; height: 30px; background: #00ff88; }
        }
    }

    // As SceneSplit, but the marker image has a `visible` binding as well as its own opacity.
    export component SceneSplitVisible inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Rectangle { x: 80px; y: 200px; width: 240px; height: 100px; background: root.under; }
        Image {
            visible: root.stage >= 1;
            x: 100px; y: 180px; width: 200px; height: 120px;
            opacity: 0.6;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
            source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
        }
        Rectangle {
            visible: root.stage >= 1;
            x: 100px; y: 180px; width: 200px; height: 120px;
            opacity: 0.6;
            Text { x: 10px; y: 10px; text: "pill"; font-size: 20px; color: #ffffff; }
            Rectangle { x: 150px; y: 80px; width: 40px; height: 30px; background: #00ff88; }
        }
    }

    // Stage 5b: a frameless window's rounded corners (Falcon's `winroot`, 16 px). `round-clip` true is
    // today's (a rounded clip: a Slint layer holding everything); false is the glass's (no clip; the
    // renderer erases the corners, `backdrop::set_window_corner_erase`). A marker sits inside it.
    export component SceneCorners inherits Window {
        in property <bool> round-clip: true;
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        // The clipping element's background, and whether anything covers it: a translucent background
        // with nothing over it only in the erase's footprint check.
        in property <color> edge-fill: #202830;
        in property <bool> backdrop-shown: true;
        background: transparent;
        Rectangle {
            width: 100%; height: 100%;
            border-radius: 16px;
            clip: root.round-clip;
            background: root.edge-fill;
            Backdrop { x: 0; y: 0; visible: root.backdrop-shown; }
            Image {
                x: 20px; y: 10px; width: 200px; height: 120px;
                opacity: root.stage >= 1 ? 1 : 0;
                source: root.canvas; image-fit: fill;
                source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
                source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
            }
        }
    }

    // Stage 5a: two markers side by side (the two pills, panels apart): the second one's read does not
    // meet anything drawn after the first flush, so the renderer must not flush again for it.
    export component SceneApart inherits Window {
        in property <int> stage: 99;
        in property <image> canvas;
        in property <[Tile]> tiles;
        in property <color> under: #808080;
        background: #101820;
        Backdrop { x: 0; y: 0; }
        Image {
            visible: root.stage >= 1;
            x: 20px; y: 250px; width: 200px; height: 100px;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[0].x; source-clip-y: root.tiles[0].y;
            source-clip-width: root.tiles[0].w; source-clip-height: root.tiles[0].h;
        }
        Text { visible: root.stage >= 1; x: 30px; y: 270px; text: "Left"; font-size: 20px; color: #ffffff; }
        Image {
            visible: root.stage >= 2;
            x: 400px; y: 250px; width: 200px; height: 100px;
            source: root.canvas; image-fit: fill;
            source-clip-x: root.tiles[1].x; source-clip-y: root.tiles[1].y;
            source-clip-width: root.tiles[1].w; source-clip-height: root.tiles[1].h;
        }
        Text { visible: root.stage >= 2; x: 410px; y: 270px; text: "Right"; font-size: 20px; color: #ffffff; }
    }

    // The fewer-passes job (18 November 2026, change A): an element with children at an opacity (a grid tile's hidden
    // corner badge, `native/ui/grid.slint`): with children it is a Slint layer at any opacity but 1.
    component Badge inherits Rectangle {
        in property <color> inner;
        width: 120px; height: 80px;
        background: #ffcc00;
        border-radius: 6px;
        Rectangle { x: 10px; y: 10px; width: 50px; height: 40px; background: root.inner; }
        Text { x: 66px; y: 40px; text: "B"; font-size: 20px; color: #000000; }
    }

    export component SceneHidden inherits Window {
        in property <float> badge-opacity: 0;
        in property <color> inner: #ff0000;
        background: #101820;
        Rectangle { x: 20px; y: 20px; width: 300px; height: 200px; background: #2060a0; }
        Badge { x: 60px; y: 40px; opacity: root.badge-opacity; inner: root.inner; }
        Rectangle { x: 200px; y: 150px; width: 80px; height: 40px; background: #40c060; }
    }

    // SceneHidden without the hidden element: what an opacity-0 subtree must leave on the target, byte for byte.
    export component SceneHiddenNone inherits Window {
        background: #101820;
        Rectangle { x: 20px; y: 20px; width: 300px; height: 200px; background: #2060a0; }
        Rectangle { x: 200px; y: 150px; width: 80px; height: 40px; background: #40c060; }
    }
}

trait SceneApi: slint::ComponentHandle {
    fn api_stage(&self, stage: i32);
    fn api_canvas(&self, image: slint::Image);
    fn api_tiles(&self, tiles: slint::ModelRc<Tile>);
    fn api_under(&self, colour: slint::Color);
}

macro_rules! scene_api {
    ($($t:ident),*) => {$(
        impl SceneApi for $t {
            fn api_stage(&self, stage: i32) { self.set_stage(stage) }
            fn api_canvas(&self, image: slint::Image) { self.set_canvas(image) }
            fn api_tiles(&self, tiles: slint::ModelRc<Tile>) { self.set_tiles(tiles) }
            fn api_under(&self, colour: slint::Color) { self.set_under(colour) }
        }
    )*};
}

scene_api!(SceneBasic, SceneTwo, SceneClip, SceneLayer, SceneSplit, SceneSplitVisible, SceneApart, SceneCorners);

// ── GPU and pictures ───────────────────────────────────────────────────────────────────────────────

struct Gpu {
    label: &'static str,
    instance: wgpu::Instance,
    adapter_name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu_for(label: &'static str, backends: wgpu::Backends) -> Option<Gpu> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let adapter_name = adapter.get_info().name;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()), // the app's own device limits (the review's fix 0)
        ..Default::default()
    }))
    .ok()?;
    Some(Gpu { label, instance, adapter_name, device, queue })
}

fn texture(gpu: &Gpu, w: u32, h: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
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

fn write_rgba(gpu: &Gpu, tex: &wgpu::Texture, r: [u32; 4], data: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 }, aspect: wgpu::TextureAspect::All },
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(r[2] * 4), rows_per_image: None },
        wgpu::Extent3d { width: r[2], height: r[3], depth_or_array_layers: 1 },
    );
}

fn fill(gpu: &Gpu, tex: &wgpu::Texture, rgba: [u8; 4]) {
    let (w, h) = (tex.width(), tex.height());
    let data: Vec<u8> = std::iter::repeat_n(rgba, (w * h) as usize).flatten().collect();
    write_rgba(gpu, tex, [0, 0, w, h], &data);
}

fn read_rgba(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h as usize {
        let at = r * row as usize;
        out.extend_from_slice(&mapped[at..at + (w * 4) as usize]);
    }
    out
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3))
}

// ── A headless Slint platform: one window adapter per scene, rendering into a texture ───────────────

struct Headless {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    redraws: Cell<u32>,
    size: Cell<slint::PhysicalSize>,
}

impl WindowAdapter for Headless {
    fn request_redraw(&self) {
        // The offscreen adapter uses the same real request classifier as the winit adapter.
        i_slint_renderer_femtovg::frame_trace::slint_request(&self.window, || false);
        self.redraws.set(self.redraws.get() + 1);
    }
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
}

thread_local! {
    static NEXT: RefCell<Option<Rc<Headless>>> = const { RefCell::new(None) };
}

struct HeadlessPlatform;
impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(NEXT.with(|n| n.borrow_mut().take()).expect("a prepared window adapter"))
    }
}

struct Inst<C> {
    ui: C,
    adapter: Rc<Headless>,
    target: wgpu::Texture,
}

fn inst<C: ComponentHandle>(gpu: &Gpu, scale: f32, ctor: fn() -> Result<C, slint::PlatformError>) -> Inst<C> {
    let (w, h) = ((LOGICAL.0 as f32 * scale).round() as u32, (LOGICAL.1 as f32 * scale).round() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, redraws: Cell::new(0), size: Cell::new(slint::PhysicalSize::new(w, h)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = ctor().expect("component");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(LOGICAL.0 as f32, LOGICAL.1 as f32) });
    ui.show().expect("show");
    let target = texture(gpu, w, h, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING);
    Inst { ui, adapter, target }
}

impl<C> Inst<C> {
    fn render(&self, gpu: &Gpu) -> Vec<u8> {
        slint::platform::update_timers_and_animations();
        self.adapter.renderer.render_to_texture(&self.target).expect("render");
        read_rgba(gpu, &self.target)
    }
}

// ── The stand-in glass: exact in integers, so every check is exact (the spike's) ────────────────────

const RIM: i32 = 12;
const BEND: i32 = 6;
const LOGICAL: (u32, u32) = (640, 400);

fn bend(i: i32, n: i32) -> i32 {
    if i < RIM {
        i + BEND
    } else if i >= n - RIM {
        i - BEND
    } else {
        i
    }
}

fn transform_cpu(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let s = ((bend(y, h as i32) as u32 * w + bend(x, w as i32) as u32) * 4) as usize;
            let d = ((y as u32 * w + x as u32) * 4) as usize;
            out[d] = src[s] / 2;
            out[d + 1] = src[s + 1] / 2;
            out[d + 2] = src[s + 2] / 2;
            out[d + 3] = 255;
        }
    }
    out
}

fn crop(img: &[u8], img_w: u32, r: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity((r[2] * r[3] * 4) as usize);
    for y in r[1]..r[1] + r[3] {
        let at = ((y * img_w + r[0]) * 4) as usize;
        out.extend_from_slice(&img[at..at + (r[2] * 4) as usize]);
    }
    out
}

const WGSL: &str = r#"
struct U { tile: vec4<i32>, rim_bend: vec4<i32> };
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: U;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
fn bend(i: i32, n: i32) -> i32 {
    if (i < u.rim_bend.x) { return i + u.rim_bend.y; }
    if (i >= n - u.rim_bend.x) { return i - u.rim_bend.y; }
    return i;
}
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(pos.xy)) - u.tile.xy;
    let q = vec2<i32>(bend(p.x, u.tile.z), bend(p.y, u.tile.w)) + u.tile.xy;
    let c = textureLoad(src, q, 0);
    let h = vec3<u32>(round(c.rgb * 255.0)) / vec3<u32>(2u);
    return vec4<f32>(vec3<f32>(h) / 255.0, 1.0);
}
"#;

#[derive(Clone, Debug)]
struct Call {
    rect: [f32; 4],
    clip: [f32; 4],
    in_layer: bool,
    encoded: bool,
}

struct StandIn {
    /// Declines every marker (a failing surface).
    decline: bool,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    scratch: Option<(wgpu::Texture, wgpu::BindGroup)>,
    calls: Rc<RefCell<Vec<Call>>>,
}

impl StandIn {
    fn install(gpu: &Gpu, canvas: &wgpu::Texture) -> Rc<RefCell<Vec<Call>>> {
        Self::install_as(gpu, canvas, false)
    }

    fn install_as(gpu: &Gpu, canvas: &wgpu::Texture, decline: bool) -> Rc<RefCell<Vec<Call>>> {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                }),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let calls = Rc::new(RefCell::new(Vec::new()));
        let hook = StandIn { decline, pipeline, bgl, uniform, scratch: None, calls: calls.clone() };
        backdrop::set_backdrop_hook(vec![canvas.clone()], Box::new(hook));
        calls
    }
}

impl BackdropHook for StandIn {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        self.calls.borrow_mut().push(Call { rect: req.rect, clip: req.clip, in_layer: req.in_layer, encoded: false });
        // The Falcon rule: a marker in a layer is declined (it would go stale).
        (!req.in_layer && !self.decline).then_some(req.rect)
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        if let Some(c) = self.calls.borrow_mut().last_mut() {
            c.encoded = true;
        }
        let [tx, ty, tw, th] = req.source_clip.map(|v| v.max(0) as u32);
        let (fx, fy) = (req.rect[0].round() as i64, req.rect[1].round() as i64);
        let (fw, fh) = (req.target.width() as i64, req.target.height() as i64);
        let (x0, y0) = (fx.max(0), fy.max(0));
        let (x1, y1) = ((fx + tw as i64).min(fw), (fy + th as i64).min(fh));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let stale = self.scratch.as_ref().is_none_or(|(t, _)| t.size() != req.marker.size() || t.format() != req.target.format());
        if stale {
            let t = req.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: req.marker.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: req.target.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let bg = req.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&t.create_view(&Default::default())) },
                    wgpu::BindGroupEntry { binding: 1, resource: self.uniform.as_entire_binding() },
                ],
            });
            self.scratch = Some((t, bg));
        }
        let (beneath, bind) = self.scratch.as_ref().expect("made");
        let u: [i32; 8] = [tx as i32, ty as i32, tw as i32, th as i32, RIM, BEND, 0, 0];
        req.queue.write_buffer(&self.uniform, 0, &bytemuck_bytes(&u));
        let mut enc = req.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: req.target, mip_level: 0, origin: wgpu::Origin3d { x: x0 as u32, y: y0 as u32, z: 0 }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo {
                texture: beneath,
                mip_level: 0,
                origin: wgpu::Origin3d { x: tx + (x0 - fx) as u32, y: ty + (y0 - fy) as u32, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width: (x1 - x0) as u32, height: (y1 - y0) as u32, depth_or_array_layers: 1 },
        );
        {
            let view = req.marker.create_view(&Default::default());
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.set_scissor_rect(tx, ty, tw, th);
            pass.draw(0..3, 0..1);
        }
        Some(enc.finish())
    }
}

fn bytemuck_bytes(v: &[i32; 8]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

// ── The staged oracle (the spike's): the frame each marker must see, computed without the hook ───────

struct Canvas {
    tex: wgpu::Texture,
    image: slint::Image,
    tiles: Vec<[u32; 4]>,
}

fn canvas_for(gpu: &Gpu, sizes: &[(u32, u32)]) -> Canvas {
    let mut tiles = Vec::new();
    let mut x = 0;
    for &(w, h) in sizes {
        tiles.push([x, 0, w, h]);
        x += w + 8;
    }
    let h = sizes.iter().map(|s| s.1).max().unwrap_or(1);
    let tex = texture(
        gpu,
        x.max(1),
        h,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
    );
    let image = slint::Image::try_from(tex.clone()).expect("canvas as a Slint image");
    Canvas { tex, image, tiles }
}

fn tiles_model(c: &Canvas) -> slint::ModelRc<Tile> {
    let v: Vec<Tile> = c.tiles.iter().map(|t| Tile { x: t[0] as i32, y: t[1] as i32, w: t[2] as i32, h: t[3] as i32 }).collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

struct Oracle {
    stages: Vec<Vec<u8>>,
    full: Vec<u8>,
}

fn oracle<C: SceneApi>(gpu: &Gpu, canvas: &Canvas, scale: f32, ctor: fn() -> Result<C, slint::PlatformError>, markers: &[[u32; 4]], under: slint::Color) -> Oracle {
    backdrop::clear_backdrop_hook();
    fill(gpu, &canvas.tex, [0, 0, 0, 255]);
    let i = inst(gpu, scale, ctor);
    i.ui.api_canvas(canvas.image.clone());
    i.ui.api_tiles(tiles_model(canvas));
    i.ui.api_under(under);
    let w = i.target.width();
    let mut stages = Vec::new();
    for (k, m) in markers.iter().enumerate() {
        i.ui.api_stage(k as i32);
        let beneath = i.render(gpu);
        let t = canvas.tiles[k];
        write_rgba(gpu, &canvas.tex, t, &transform_cpu(&crop(&beneath, w, *m), m[2], m[3]));
        stages.push(beneath);
    }
    i.ui.api_stage(99);
    let full = i.render(gpu);
    Oracle { stages, full }
}

fn scaled(r: [u32; 4], s: f32) -> [u32; 4] {
    r.map(|v| (v as f32 * s).round() as u32)
}

fn inside(r: [u32; 4], x: u32, y: u32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// (pixels compared, pixels that differ)
fn diff(a: &[u8], b: &[u8], w: u32, keep: impl Fn(u32, u32) -> bool) -> (usize, usize) {
    let mut n = (0, 0);
    for (i, (pa, pb)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if keep(i as u32 % w, i as u32 / w) {
            n.0 += 1;
            if pa != pb {
                n.1 += 1;
            }
        }
    }
    n
}

struct Report {
    fails: Vec<String>,
}

impl Report {
    fn check(&mut self, ok: bool, what: String) {
        eprintln!("  {} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.fails.push(what);
        }
    }
}

/// Markers drawn straight into the frame: one render of a FRESH scene equals the staged oracle, byte
/// for byte; the hook was told the laid-out rectangles; and `flushes` says which markers flushed.
fn check_direct<C: SceneApi>(
    rep: &mut Report,
    gpu: &Gpu,
    name: &str,
    scale: f32,
    ctor: fn() -> Result<C, slint::PlatformError>,
    markers_logical: &[[u32; 4]],
    clip_logical: Option<[u32; 4]>,
    flushes: &[bool],
) -> Vec<u8> {
    let markers: Vec<[u32; 4]> = markers_logical.iter().map(|m| scaled(*m, scale)).collect();
    let canvas = canvas_for(gpu, &markers.iter().map(|m| (m[2], m[3])).collect::<Vec<_>>());
    let o = oracle(gpu, &canvas, scale, ctor, &markers, slint::Color::from_rgb_u8(128, 128, 128));
    fill(gpu, &canvas.tex, [255, 0, 255, 255]);
    let calls = StandIn::install(gpu, &canvas.tex);
    let _ = backdrop::take_marker_stats();
    let i = inst(gpu, scale, ctor);
    i.ui.api_canvas(canvas.image.clone());
    i.ui.api_tiles(tiles_model(&canvas));
    i.ui.api_stage(99);
    backdrop::set_marker_timing(Some(true));
    let h = i.render(gpu);
    backdrop::set_marker_timing(None);
    let stats = backdrop::take_marker_stats();
    let first = calls.borrow_mut().drain(..).collect::<Vec<_>>();
    let h2 = i.render(gpu);
    let _ = backdrop::take_marker_stats();
    backdrop::clear_backdrop_hook();
    let w = i.target.width();
    let tag = format!("[{} {name} {scale}]", gpu.label);
    let rects_ok = first.len() == markers.len()
        && first.iter().zip(&markers).all(|(c, m)| c.rect == [m[0] as f32, m[1] as f32, m[2] as f32, m[3] as f32] && !c.in_layer && c.encoded);
    rep.check(rects_ok, format!("{tag} one hook call per marker at its laid-out device rectangle: {:?}", first.iter().map(|c| c.rect).collect::<Vec<_>>()));
    if let (Some(c), Some(call)) = (clip_logical.map(|c| scaled(c, scale)), first.first()) {
        rep.check(call.clip == [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32], format!("{tag} the clip told is the parent's: {:?}", call.clip));
    }
    let (n, d) = diff(&h, &o.full, w, |_, _| true);
    rep.check(d == 0, format!("{tag} a single render of a fresh scene == the oracle ({d} of {n} px differ)"));
    let (_, d2) = diff(&h2, &o.full, w, |_, _| true);
    rep.check(d2 == 0, format!("{tag} a second render == the oracle ({d2} differ)"));
    // Teeth: under each marker the picture is not what lay beneath it.
    for (k, m) in markers.iter().enumerate() {
        let (n, d) = diff(&o.stages[k], &o.full, w, |x, y| inside(*m, x, y));
        rep.check(d * 4 > n, format!("{tag} marker {} changes what lay beneath it ({d} of {n} px)", k + 1));
    }
    let got: Vec<bool> = stats.iter().map(|s| s.flushed).collect();
    rep.check(got == flushes, format!("{tag} flushed before each marker: {got:?}, expected {flushes:?}"));
    // Lane Y: each marker's main-thread time is split into the flush (only when it flushed), building the
    // glass and the submit, all three inside the marker's total (each is timed within it).
    let split_ok = stats.iter().all(|s| {
        (s.flush_micros > 0.0) == s.flushed
            && s.build_micros > 0.0
            && s.submit_micros > 0.0
            && s.flush_micros + s.build_micros + s.submit_micros <= s.micros + 1.0
    });
    let split: Vec<[f32; 4]> = stats.iter().map(|s| [s.flush_micros, s.build_micros, s.submit_micros, s.micros]).collect();
    rep.check(split_ok, format!("{tag} each marker's time splits into flush, build and submit within its total: {split:?}"));
    h
}

/// A fading marker: frame 1 on a fresh scene, frame 2 after only the colour BENEATH it changed.
fn check_fading<C: SceneApi>(rep: &mut Report, gpu: &Gpu, name: &str, scale: f32, ctor: fn() -> Result<C, slint::PlatformError>, direct: bool) {
    let m = scaled([100, 180, 200, 120], scale);
    let canvas = canvas_for(gpu, &[(m[2], m[3])]);
    let (ca, cb) = (slint::Color::from_rgb_u8(200, 40, 40), slint::Color::from_rgb_u8(40, 200, 40));
    let oa = oracle(gpu, &canvas, scale, ctor, &[m], ca);
    let ob = oracle(gpu, &canvas, scale, ctor, &[m], cb);
    fill(gpu, &canvas.tex, [255, 0, 255, 255]);
    let calls = StandIn::install(gpu, &canvas.tex);
    let i = inst(gpu, scale, ctor);
    i.ui.api_canvas(canvas.image.clone());
    i.ui.api_tiles(tiles_model(&canvas));
    i.ui.api_under(ca);
    i.ui.api_stage(99);
    let ha = i.render(gpu);
    let calls_a = calls.borrow_mut().drain(..).collect::<Vec<_>>();
    i.ui.api_under(cb);
    let hb = i.render(gpu);
    let calls_b = calls.borrow_mut().drain(..).collect::<Vec<_>>();
    let stats = backdrop::take_marker_stats();
    backdrop::clear_backdrop_hook();
    let w = i.target.width();
    let tag = format!("[{} {name} {scale}]", gpu.label);
    if direct {
        rep.check(
            calls_a.len() == 1 && calls_b.len() == 1 && !calls_a[0].in_layer && !calls_b[0].in_layer,
            format!("{tag} the hook ran once in each frame, straight into the frame"),
        );
        let (_, da) = diff(&ha, &oa.full, w, |_, _| true);
        let (_, db) = diff(&hb, &ob.full, w, |_, _| true);
        rep.check(da == 0 && db == 0, format!("{tag} both frames == their oracles ({da}, {db} differ)"));
    } else {
        // THE LAYER GUARD: the renderer tells the hook the marker is in a layer, and never flushes or
        // records for it (the hook declines). Falcon's glass then falls back for that surface.
        rep.check(
            calls_a.len() == 1 && calls_a[0].in_layer && !calls_a[0].encoded && calls_b.iter().all(|c| c.in_layer && !c.encoded),
            format!("{tag} a marker in a layer is reported in_layer and nothing is drawn for it: {calls_a:?} then {calls_b:?}"),
        );
        rep.check(stats.iter().all(|s| s.in_layer && !s.flushed && !s.encoded), format!("{tag} its stats say in_layer, no flush: {stats:?}"));
    }
}

/// A marker that fades in (the toast slides and fades in): at opacity 0 nothing is flushed or drawn for
/// it; at every opacity above 0 the hook runs in that frame, straight into the frame (never a layer), and
/// is told the opacity. Built as the trial builds it: the glass `Image` carries only its own opacity.
fn check_fade_in(rep: &mut Report, gpu: &Gpu, scale: f32) {
    let m = scaled([100, 180, 200, 120], scale);
    let canvas = canvas_for(gpu, &[(m[2], m[3])]);
    let calls = StandIn::install(gpu, &canvas.tex);
    let i = inst(gpu, scale, SceneSplit::new);
    i.ui.set_canvas(canvas.image.clone());
    i.ui.set_tiles(tiles_model(&canvas));
    i.ui.set_stage(99);
    let tag = format!("[{} fade-in {scale}]", gpu.label);
    let _ = backdrop::take_marker_stats();
    let mut seen = Vec::new();
    for fade in [0.0f32, 0.1, 0.35, 0.7, 1.0] {
        i.ui.set_fade(fade);
        let _ = i.render(gpu);
        let c = calls.borrow_mut().drain(..).collect::<Vec<_>>();
        let st = backdrop::take_marker_stats();
        seen.push((fade, c.len(), st.len(), c.iter().all(|c| !c.in_layer && c.encoded)));
    }
    backdrop::clear_backdrop_hook();
    let ok = seen[0].1 == 0 && seen[0].2 == 0 && seen[1..].iter().all(|s| s.1 == 1 && s.2 == 1 && s.3);
    rep.check(ok, format!("{tag} no hook at opacity 0, one per frame straight into the frame above it: {seen:?}"));
}

/// REVIEW-5A finding 2: in the frame a surface fails (the hook declines it), nothing is drawn for its
/// glass: not the tile's old contents (here a magenta sentinel), not another surface's glass. The frame
/// equals the one drawn with a fully transparent tile. FALSIFIER: draw a declined marker anyway.
fn check_declined_draws_nothing(rep: &mut Report, gpu: &Gpu, scale: f32) {
    let m = [scaled([20, 10, 200, 120], scale)];
    let canvas = canvas_for(gpu, &[(m[0][2], m[0][3])]);
    backdrop::clear_backdrop_hook();
    fill(gpu, &canvas.tex, [0, 0, 0, 0]);
    let i = inst(gpu, scale, SceneBasic::new);
    i.ui.set_canvas(canvas.image.clone());
    i.ui.set_tiles(tiles_model(&canvas));
    i.ui.set_stage(99);
    let empty = i.render(gpu);
    fill(gpu, &canvas.tex, [255, 0, 255, 255]);
    let calls = StandIn::install_as(gpu, &canvas.tex, true);
    let declined = i.render(gpu);
    backdrop::clear_backdrop_hook();
    let w = i.target.width();
    let (n, d) = diff(&declined, &empty, w, |_, _| true);
    let tag = format!("[{} declined {scale}]", gpu.label);
    rep.check(
        calls.borrow().len() == 1 && d == 0,
        format!("{tag} a declined marker draws nothing ({d} of {n} px differ from a transparent tile)"),
    );
}

/// How far the erase's anti-aliased arc may differ from the clip's, in 8-bit levels (`check_corners`).
/// The erase keeps the frame on the arc by `1 - c` of the corner's outside (a concave fill: its fringe
/// strip is two fringes wide and masked to one by the stencil) where the clip multiplies by `c`, the
/// rounded rectangle's own coverage (a convex fill, a strip one fringe wide): the same flattened arc and
/// the same linear ramp, interpolated over differently shaped triangles, and the blender rounds the two
/// products differently. Measured (DX12 and Vulkan, RTX 5090): at most 1 level at 100 to 200 %, 2 levels
/// on a few pixels at 225 % (see the report line for the counts). Two levels in 255 on a one-pixel edge
/// cannot be seen.
const CORNER_TOL: u8 = 2;

/// Stage 5b: THE WINDOW'S ROUNDED CORNERS WITHOUT A LAYER. Falcon's whole window sits under one rounded
/// clip (`winroot`), and a rounded clip draws everything inside it into a Slint layer, where every marker
/// is refused (`in_layer`): in a window that is not maximised no surface would get its glass. With the new glass
/// the clip goes and the renderer erases the same corners at the end of the frame. Here: with the clip,
/// the marker lies in a layer; without it and with the erase, the marker goes straight into the frame and
/// the picture is the clip's: the four corners cleared (transparent), every pixel away from the four
/// arcs byte-identical, the arcs' anti-aliased edge within `CORNER_TOL` levels; and the erase paints the
/// four corners only. At 100, 125, 150, 175, 200 and 225 %.
/// FALSIFIER: skip the erase (the corners stay painted); leave out either pass, or orient the corner's
/// outside the other way (the edge differs by tens of levels); fill the whole rounded rectangle again
/// (the footprint check: every pixel of a translucent window changes).
fn check_corners(rep: &mut Report, gpu: &Gpu, scale: f32) {
    let radius = 16.0 * scale;
    let m = [scaled([20, 10, 200, 120], scale)];
    let canvas = canvas_for(gpu, &[(m[0][2], m[0][3])]);
    let calls = StandIn::install(gpu, &canvas.tex);
    let i = inst(gpu, scale, SceneCorners::new);
    i.ui.set_canvas(canvas.image.clone());
    i.ui.set_tiles(tiles_model(&canvas));
    let tag = format!("[{} corners {scale}]", gpu.label);
    // The pictures with the marker not drawn (opacity 0: no hook), so they compare the corners alone.
    let shot = |round: bool, erase: bool, stage: i32| {
        i.ui.set_round_clip(round);
        backdrop::set_window_corner_erase(erase.then_some((radius, [0x20, 0x28, 0x30, 0xff])));
        i.ui.set_stage(stage);
        let px = i.render(gpu);
        (px, calls.borrow_mut().drain(..).collect::<Vec<_>>())
    };
    let (clipped, _) = shot(true, false, 0);
    let (erased, _) = shot(false, true, 0);
    let (open, _) = shot(false, false, 0);
    let (_, in_clip) = shot(true, false, 99);
    let (_, in_erase) = shot(false, true, 99);
    backdrop::set_window_corner_erase(None);
    backdrop::clear_backdrop_hook();
    let (w, h) = (i.target.width(), i.target.height());
    let alpha = |px: &[u8], x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    rep.check(
        corners.iter().all(|&(x, y)| alpha(&clipped, x, y) == 0 && alpha(&erased, x, y) == 0 && alpha(&open, x, y) == 255),
        format!("{tag} the corner pixels: cleared by the clip and by the erase, painted with neither"),
    );
    // Away from the arcs (outside the four corner squares, with 2 px to spare) the erase changes no byte
    // of the frame; on them, the anti-aliased edge is the clip's within CORNER_TOL.
    let band = radius.ceil() as u32 + 2;
    let near_arc = |x: u32, y: u32| (x < band || x >= w - band) && (y < band || y >= h - band);
    let biggest = |a: &[u8], b: &[u8], k: usize| (0..4).map(|c| a[k + c].abs_diff(b[k + c])).max().unwrap_or(0);
    let (mut far, mut far_clip, mut far_clip_worst, mut worst, mut levels) = (0usize, 0usize, 0u8, 0u8, [0usize; 4]);
    for y in 0..h {
        for x in 0..w {
            let k = ((y * w + x) * 4) as usize;
            if near_arc(x, y) {
                let d = biggest(&clipped, &erased, k);
                worst = worst.max(d);
                levels[usize::from(d.min(3))] += 1;
            } else {
                far += usize::from(biggest(&open, &erased, k) > 0);
                // A10 (R1, 16 November 2026): within one level, not byte for byte: with the shapes' fringe one real pixel
                // wide, more of the scene's own edge pixels (the disc's) are part-covered, and one blended in the clip's
                // layer and then composited can round one level off the same pixel blended straight into the frame (3 px
                // at 150 %, each 1 level, all on the disc's edge).
                let d = biggest(&open, &clipped, k);
                far_clip += usize::from(d > 1);
                far_clip_worst = far_clip_worst.max(d);
            }
        }
    }
    rep.check(far == 0, format!("{tag} away from the arcs the erase changes nothing: {far} px differ from the frame without it"));
    rep.check(
        worst <= CORNER_TOL,
        format!(
            "{tag} on the arcs the erase gives the clip's picture: at most {worst} level(s) apart ({} px by 1, {} by 2, {} by more)",
            levels[1], levels[2], levels[3]
        ),
    );
    // The clip's own layer redraws the scene's half-pixel edges (the checker at 37.5 px at 125 %, text)
    // slightly differently from the frame; that is Slint's layer, not the erase, and the scene is on whole
    // pixels at 100 % and 150 % only.
    if far_clip > 0 {
        eprintln!(
            "  NOTE {tag} the clip's layer itself differs from the unclipped frame by more than a level on {far_clip} px away from the arcs (at most {far_clip_worst} levels)"
        );
    }
    // At 150 % the comparison is made where it was measured (A10: DirectX 12 and Vulkan on one card: 3 px, each one
    // level): how a part-covered pixel rounds when Slint's own layer is composited is the graphics system's. Metal on
    // the Mac build's machine (14 December 2026) puts 3 px at 150 % more than a level apart, and none at 100 %; the
    // line above gives its numbers. This is the clip's layer against the plain frame, not the erase: the erase is held
    // to the clip's picture on every system by the checks above.
    if scale == 1.0 || (scale == 1.5 && matches!(gpu.label, "dx12" | "vulkan")) {
        rep.check(far_clip == 0, format!("{tag} on whole pixels the clip's frame away from the arcs is the unclipped one within a level ({far_clip} px differ by more)"));
    }
    rep.check(
        !in_clip.is_empty() && in_clip.iter().all(|c| c.in_layer && !c.encoded),
        format!("{tag} under the rounded clip the marker lies in a layer: {in_clip:?}"),
    );
    rep.check(
        in_erase.len() == 1 && !in_erase[0].in_layer && in_erase[0].encoded,
        format!("{tag} with the erase instead the marker goes straight into the frame: {in_erase:?}"),
    );
    // THE FOOTPRINT: the erase paints the four corners only. Over a translucent background with nothing
    // on it (where a fill across the window would show: `DestinationOver` puts the background under every
    // pixel it covers), every pixel outside the four corner squares is the frame without the erase.
    i.ui.set_edge_fill(slint::Color::from_argb_u8(0x80, 0x20, 0x28, 0x30));
    i.ui.set_backdrop_shown(false);
    let (bare, _) = shot(false, false, 0);
    let (bare_erased, _) = shot(false, true, 0);
    backdrop::set_window_corner_erase(None);
    backdrop::clear_backdrop_hook();
    i.ui.set_edge_fill(slint::Color::from_rgb_u8(0x20, 0x28, 0x30));
    i.ui.set_backdrop_shown(true);
    let (n, d) = diff(&bare, &bare_erased, w, |x, y| !near_arc(x, y));
    let translucent = alpha(&bare, w / 2, h / 2);
    rep.check(
        n > 0 && d == 0 && translucent == 0x80,
        format!("{tag} the erase paints the corners only: {d} of {n} px outside the corner squares differ (middle alpha {translucent})"),
    );
}

/// Lane Y (after wave 5c): GPU TIMESTAMPS AS AN OPTIONAL DEVICE FEATURE. Falcon asks for them at every
/// launch (so a switch to the new glass mid-session is GPU-timed) through the patched renderer's optional
/// features: the device gets each optional feature the adapter offers and no other, so an adapter without
/// one can never make device creation fail (Slint's required features panic there), and with nothing
/// optional the request is Slint's own exactly. Also measures what the feature costs at device creation
/// (a NOTE line: medians of alternating creations with and without it).
/// FALSIFIER: request the optional features without masking them by the adapter's (device creation fails
/// on the feature the adapter lacks), or drop them (no timestamps).
fn check_optional_features(rep: &mut Report, gpu: &Gpu) {
    let tag = format!("[{} optional features]", gpu.label);
    let Ok(adapter) = pollster::block_on(gpu.instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    })) else {
        rep.check(false, format!("{tag} no adapter"));
        return;
    };
    let settings = slint::wgpu_29::WGPUSettings::default();
    let has = adapter.features();
    let ts = wgpu::Features::TIMESTAMP_QUERY;
    let (plain, _) = backdrop::request_device_with_optional(&adapter, &settings, wgpu::Features::empty());
    rep.check(
        plain.features() == settings.device_required_features,
        format!("{tag} nothing optional: the device has the required features only ({:?})", plain.features()),
    );
    drop(plain);
    // A feature this adapter does not offer, asked for as optional beside the timestamps.
    let lacking = (wgpu::Features::all_native_mask() - wgpu::Features::all_experimental_mask() - has).iter().next();
    let optional = ts | lacking.unwrap_or(wgpu::Features::empty());
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        backdrop::request_device_with_optional(&adapter, &settings, optional).0.features()
    }));
    rep.check(
        matches!(&got, Ok(f) if f.contains(ts) == has.contains(ts) && lacking.is_none_or(|l| !f.contains(l))),
        format!("{tag} timestamps when the adapter offers them ({}), a lacking feature ({lacking:?}) left out, no failure: {got:?}", has.contains(ts)),
    );
    // What the optional timestamps cost when the device is made (the only launch work they add).
    let mut with = Vec::new();
    let mut without = Vec::new();
    for _ in 0..5 {
        for (asked, times) in [(wgpu::Features::empty(), &mut without), (ts, &mut with)] {
            let t = std::time::Instant::now();
            let d = backdrop::request_device_with_optional(&adapter, &settings, asked);
            times.push(t.elapsed().as_secs_f64() * 1e3);
            drop(d);
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    eprintln!(
        "  NOTE {tag} device creation on '{}': {:.2} ms without the timestamps, {:.2} ms with them (medians of 5)",
        adapter.get_info().name,
        median(&mut without),
        median(&mut with)
    );
}

#[test]
fn a_glass_surface_reads_what_slint_drew_beneath_it_in_the_same_frame() {
    if !hw_child::run_here(module_path!(), "a_glass_surface_reads_what_slint_drew_beneath_it_in_the_same_frame") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    let mut rep = Report { fails: Vec::new() };
    let mut ran = 0;
    for (label, backends) in [("dx12", wgpu::Backends::DX12), ("vulkan", wgpu::Backends::VULKAN), ("metal", wgpu::Backends::METAL)] {
        let Some(gpu) = gpu_for(label, backends) else {
            eprintln!("[{label}] no adapter - skipped");
            continue;
        };
        ran += 1;
        eprintln!("[{label}] adapter {}", gpu.adapter_name);
        let mut pictures: Vec<(String, Vec<u8>)> = Vec::new();
        for scale in [1.0f32, 1.5] {
            let sc = if scale == 1.0 { "1".to_string() } else { "1.5".to_string() };
            // No marker registered: the patched renderer draws exactly as the unpatched one.
            let i = inst(&gpu, scale, ScenePlain::new);
            let plain = i.render(&gpu);
            // A registered hook, a scene with no marker: still the same bytes, and the hook never runs.
            let canvas = canvas_for(&gpu, &[(8, 8)]);
            let calls = StandIn::install(&gpu, &canvas.tex);
            let armed = i.render(&gpu);
            backdrop::clear_backdrop_hook();
            rep.check(armed == plain && calls.borrow().is_empty(), format!("[{label} plain {scale}] a hook with no marker in the scene changes nothing"));
            pictures.push((format!("plain_{sc}"), plain));

            let basic = [[20, 10, 200, 120]];
            check_direct(&mut rep, &gpu, "basic", scale, SceneBasic::new, &basic, None, &[true]);
            let two = [[20, 10, 200, 120], [140, 70, 160, 100]];
            check_direct(&mut rep, &gpu, "two", scale, SceneTwo::new, &two, None, &[true, true]);
            let clip = [[280, 64, 200, 120]];
            check_direct(&mut rep, &gpu, "clip", scale, SceneClip::new, &clip, Some([300, 40, 160, 100]), &[true]);
            // THE FLUSH LEVER: the second of two markers side by side needs no flush.
            let apart = [[20, 250, 200, 100], [400, 250, 200, 100]];
            check_direct(&mut rep, &gpu, "apart", scale, SceneApart::new, &apart, None, &[true, false]);
            check_fading(&mut rep, &gpu, "split", scale, SceneSplit::new, true);
            check_fade_in(&mut rep, &gpu, scale);
            check_declined_draws_nothing(&mut rep, &gpu, scale);
            check_fading(&mut rep, &gpu, "layer", scale, SceneLayer::new, false);
            check_fading(&mut rep, &gpu, "splitvisible", scale, SceneSplitVisible::new, false);

            // The oracle renders (no hook installed) for the identity proof below.
            for (name, ctor_markers) in [("basic", basic.to_vec()), ("two", two.to_vec()), ("clip", clip.to_vec())] {
                let m: Vec<[u32; 4]> = ctor_markers.iter().map(|r| scaled(*r, scale)).collect();
                let canvas = canvas_for(&gpu, &m.iter().map(|r| (r[2], r[3])).collect::<Vec<_>>());
                let grey = slint::Color::from_rgb_u8(128, 128, 128);
                let o = match name {
                    "basic" => oracle(&gpu, &canvas, scale, SceneBasic::new, &m, grey),
                    "two" => oracle(&gpu, &canvas, scale, SceneTwo::new, &m, grey),
                    _ => oracle(&gpu, &canvas, scale, SceneClip::new, &m, grey),
                };
                pictures.push((format!("{name}_{sc}_oracle"), o.full));
            }
            let fm = [scaled([100, 180, 200, 120], scale)];
            let red = slint::Color::from_rgb_u8(200, 40, 40);
            for name in ["layer", "split", "splitvisible"] {
                let canvas = canvas_for(&gpu, &[(fm[0][2], fm[0][3])]);
                let o = match name {
                    "layer" => oracle(&gpu, &canvas, scale, SceneLayer::new, &fm, red),
                    "split" => oracle(&gpu, &canvas, scale, SceneSplit::new, &fm, red),
                    _ => oracle(&gpu, &canvas, scale, SceneSplitVisible::new, &fm, red),
                };
                pictures.push((format!("{name}_{sc}_oracle_a"), o.full));
            }
        }
        // The window's corners at every scaling Windows offers up to 225 % (REVIEW-5B finding 2). femtovg's
        // device pixel ratio is the scaling rounded up, so the fringe is 1, 1/2 or 1/3 of a pixel wide
        // and lands differently on the pixel grid at each of them.
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.25] {
            check_corners(&mut rep, &gpu, scale);
        }
        check_optional_features(&mut rep, &gpu);
        // THE NO-MARKER IDENTITY PROOF: the 14 pictures this backend drew with no hook installed are
        // byte-identical to the ones the UNPATCHED renderer (the registry's i-slint-renderer-femtovg
        // 1.17.0 with Falcon's femtovg as it was) drew in the stage 5 spike on the owner's RTX 5090
        // (`agent_scratch/step5_spike/out/baseline_*.rgba`; DX12 and Vulkan gave the same bytes). The
        // references are that adapter's, so another adapter only reports.
        let comparable = gpu.adapter_name.contains("RTX 5090");
        // A10 (the rendering round): `FALCON_BACKDROP_DUMP=<folder>` keeps the pictures (640 x 400 times the scale, raw
        // RGBA), so a change that redraws every shape's edge can be shown to touch only the edges (the edge rule).
        if let Some(d) = std::env::var_os("FALCON_BACKDROP_DUMP") {
            std::fs::create_dir_all(&d).expect("FALCON_BACKDROP_DUMP");
            for (name, px) in &pictures {
                std::fs::write(std::path::Path::new(&d).join(format!("{label}_{name}.rgba")), px).expect("a picture");
            }
        }
        for (name, px) in &pictures {
            let want = BASELINE.iter().find(|(n, _)| n == name).map(|(_, h)| *h).expect("a reference");
            let got = fnv(px);
            if comparable {
                rep.check(got == want, format!("[{label} {name}] identical to the reference picture (the unpatched renderer's, with A10's R1 and R2) ({got:#018x} vs {want:#018x})"));
            } else {
                eprintln!("  NOTE [{label} {name}] {got:#018x} (the references are an RTX 5090's; not compared)");
            }
        }
    }
    assert!(ran > 0 || std::env::var_os("CI").is_some(), "no GPU adapter on this machine");
    assert!(rep.fails.is_empty(), "{} check(s) failed:\n{}", rep.fails.len(), rep.fails.join("\n"));
}

/// A10 (the rendering round, 16 November 2026): every entry is the picture Falcon's renderer draws now (marked `A10 R2`):
/// R1 (the shapes' fringe one real pixel wide, above 100 %) and R2 (rounded rectangles by their exact coverage, at every
/// scale). Each was checked against the picture before the round by its edge rule (every changed pixel within 2 real pixels
/// of an edge: 416 / 314 pixels at 100 %, 640 / 482 at 150 %, up to 45 of 255, none further; DX12 and Vulkan identical), so
/// the proof still says the hook changes nothing when no marker is drawn, against Falcon's renderer as it now draws shapes.
/// FNV-1a 64 of the spike's unpatched-renderer pictures (`baseline_<backend>_<name>.rgba`; the DX12 and
/// Vulkan files are byte-identical, so one list serves both).
const BASELINE: [(&str, u64); 14] = [
    ("basic_1.5_oracle", 0xe904_512d_aa38_7fb4), // A10 R2
    ("basic_1_oracle", 0x6f42_826a_9407_e105), // A10 R2
    ("clip_1.5_oracle", 0x79b5_fea7_1929_b778), // A10 R2
    ("clip_1_oracle", 0x5cba_23bd_e6f3_d4fe), // A10 R2
    ("layer_1.5_oracle_a", 0xc992_1900_3256_a6fd), // A10 R2
    ("layer_1_oracle_a", 0xf619_2a4f_4d6e_9fc4), // A10 R2
    ("plain_1.5", 0x1707_a632_f1e3_1d7e), // A10 R2
    ("plain_1", 0xd68d_b984_3636_136b), // A10 R2
    ("split_1.5_oracle_a", 0x9567_6015_a7e8_9697), // A10 R2
    ("split_1_oracle_a", 0xc1f7_12fc_8ede_c629), // A10 R2
    ("splitvisible_1.5_oracle_a", 0x9567_6015_a7e8_9697), // A10 R2
    ("splitvisible_1_oracle_a", 0xc1f7_12fc_8ede_c629), // A10 R2
    ("two_1.5_oracle", 0x2766_bb10_727a_e4fa), // A10 R2
    ("two_1_oracle", 0x7104_2bec_050f_70d9), // A10 R2
];

// ── A lost graphics device (18 November 2026, the crash on the owner's laptop) ──────────────────────────────────────
//
// The laptop's driver answered "out of memory" to one request; wgpu then marked the whole device lost, and the frame
// being drawn reached the renderer's flush, which made its vertex buffer mapped at creation: on a lost device that
// buffer is invalid and wgpu PANICS reading its mapping. These rows drive the vendored FemtoVG renderer (`femtovg`,
// re-exported by the vendored Slint renderer for them) and Slint's renderer headless on a real device.

use i_slint_renderer_femtovg::femtovg;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Counts the device's uncaptured errors instead of wgpu's default handler, which panics: as the app's own handler
/// (`window_render.rs`, `on_uncaptured_error`) does, so a row sees what the app sees.
fn count_errors(gpu: &Gpu) -> Arc<AtomicUsize> {
    let n = Arc::new(AtomicUsize::new(0));
    let seen = n.clone();
    gpu.device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        if seen.fetch_add(1, Ordering::Relaxed) < 3 {
            eprintln!("  (uncaptured, as the app's handler would log it) {e}");
        }
    }));
    n
}

fn fv_canvas(gpu: &Gpu, w: u32, h: u32) -> femtovg::Canvas<femtovg::renderer::WGPURenderer> {
    let r = femtovg::renderer::WGPURenderer::new(gpu.device.clone(), gpu.queue.clone());
    let mut c = femtovg::Canvas::new(r).expect("a canvas");
    c.set_size(w, h, 1.0);
    c
}

fn fv_rect(c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, r: [f32; 4], rgb: [u8; 3]) {
    let mut p = femtovg::Path::new();
    p.rect(r[0], r[1], r[2], r[3]);
    c.fill_path(&p, &femtovg::Paint::color(femtovg::Color::rgb(rgb[0], rgb[1], rgb[2])));
}

fn pixel(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * w + x) * 4) as usize;
    [img[at], img[at + 1], img[at + 2], img[at + 3]]
}

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [30, 200, 60];
const FV: (u32, u32) = (64, 32);

fn fv_target(gpu: &Gpu, w: u32, h: u32) -> wgpu::Texture {
    texture(gpu, w, h, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING)
}

fn adapters() -> Vec<Gpu> {
    let mut out = Vec::new();
    for (label, backends) in [("dx12", wgpu::Backends::DX12), ("vulkan", wgpu::Backends::VULKAN), ("metal", wgpu::Backends::METAL)] {
        match gpu_for(label, backends) {
            Some(g) => {
                eprintln!("[{label}] adapter {}", g.adapter_name);
                out.push(g);
            }
            None => eprintln!("[{label}] no adapter - skipped"),
        }
    }
    assert!(!out.is_empty() || std::env::var_os("CI").is_some(), "no GPU adapter on this machine");
    out
}

// Vulkan's HAL returns OutOfMemory for exactly one buffer creation. wgpu-core makes the invalid
// buffer and delivers the actual error to this device's uncaptured handler, as in the app.
#[cfg(windows)]
fn refused_buffer_recovers(label: &'static str) {
    let Some(gpu) = gpu_for("vulkan", wgpu::Backends::VULKAN) else {
        eprintln!("No Vulkan adapter for the HAL refusal injection; skipped");
        return;
    };
    let errors = Arc::new(AtomicUsize::new(0));
    let ooms = Arc::new(AtomicUsize::new(0));
    let (seen, refused) = (errors.clone(), ooms.clone());
    gpu.device.on_uncaptured_error(Arc::new(move |e| {
        seen.fetch_add(1, Ordering::Relaxed);
        if matches!(e, wgpu::Error::OutOfMemory { .. }) {
            refused.fetch_add(1, Ordering::Relaxed);
        }
    }));
    let (w, h) = FV;
    let draw = |canvas: &mut femtovg::Canvas<_>, target: &wgpu::Texture| {
        canvas.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        fv_rect(canvas, [0., 0., 32., 32.], RED);
        fv_rect(canvas, [32., 0., 32., 32.], GREEN);
        canvas.flush_to_output(target)
    };
    let reference = fv_target(&gpu, w, h);
    gpu.queue.submit(draw(&mut fv_canvas(&gpu, w, h), &reference));
    let reference = read_rgba(&gpu, &reference);
    assert_eq!(pixel(&reference, w, 16, 16), [RED[0], RED[1], RED[2], 255]);
    let mut canvas = fv_canvas(&gpu, w, h);
    let target = fv_target(&gpu, w, h);
    wgpu_hal::vulkan::falcon_diag::refuse_next_buffer(label);
    let first = draw(&mut canvas, &target);
    let skipped = first.is_none();
    gpu.queue.submit(first);
    gpu.queue.submit(draw(&mut canvas, &target));
    let recovered = reference == read_rgba(&gpu, &target);
    for _ in 0..8 {
        gpu.queue.submit(draw(&mut canvas, &target));
    }
    let _ = read_rgba(&gpu, &target); // waits for all eight submits
    let (oom, total) = (ooms.load(Ordering::Relaxed), errors.load(Ordering::Relaxed));
    assert!(skipped && recovered && oom == 1 && total == 1,
        "{label}: failed flush skipped={skipped}, next frame matches={recovered}, OOMs={oom}, all errors through eight more frames={total}");
}

#[cfg(windows)]
#[test]
fn a_refused_vertex_buffer_recovers() {
    if !hw_child::run_here(module_path!(), "a_refused_vertex_buffer_recovers") {
        return;
    }
    refused_buffer_recovers("Main Vertex Buffer");
}

#[cfg(windows)]
#[test]
fn a_refused_fragment_uniform_buffer_recovers() {
    if !hw_child::run_here(module_path!(), "a_refused_fragment_uniform_buffer_recovers") {
        return;
    }
    refused_buffer_recovers("Fragment Uniform Buffer");
}

#[cfg(windows)]
#[test]
fn a_refused_viewport_buffer_recovers() {
    if !hw_child::run_here(module_path!(), "a_refused_viewport_buffer_recovers") {
        return;
    }
    refused_buffer_recovers("Vertex Uniform Buffer for Viewport");
}

#[cfg(windows)]
struct ClockedHeadlessPlatform(Rc<Cell<u64>>);

#[cfg(windows)]
impl Platform for ClockedHeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        HeadlessPlatform.create_window_adapter()
    }
    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.0.get())
    }
}

// In Slint's real frame, force a refusal either in its initial clear or inside a layer after the
// successful clear. The whole draw must ask for a retry even if the last flush succeeded.
#[cfg(windows)]
#[test]
fn a_refused_slint_frame_requests_a_redraw_and_rebuilds_its_layer() {
    if !hw_child::run_here(module_path!(), "a_refused_slint_frame_requests_a_redraw_and_rebuilds_its_layer") {
        return;
    }
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(ClockedHeadlessPlatform(clock.clone()))).expect("platform");
    let Some(gpu) = gpu_for("vulkan", wgpu::Backends::VULKAN) else {
        eprintln!("No Vulkan adapter for the HAL refusal injection; skipped");
        return;
    };
    let errors = count_errors(&gpu);
    let reference = inst(&gpu, 1., SceneHidden::new);
    reference.ui.set_badge_opacity(0.6);
    reference.ui.window().set_rendering_notifier(|_, _| {}).unwrap();
    let pixels = reference.render(&gpu);
    for (i, after_clear) in [false, true].into_iter().enumerate() {
        let scene = inst(&gpu, 1., SceneHidden::new);
        scene.ui.set_badge_opacity(0.6);
        let trigger = Cell::new(true);
        let requests_at_end = Rc::new(Cell::new(0));
        let recorded = requests_at_end.clone();
        let adapter = Rc::downgrade(&scene.adapter);
        scene.ui.window().set_rendering_notifier(move |state, _| {
            let label = match (&state, after_clear) {
                (slint::RenderingState::RenderingSetup, false) => Some("Fragment Uniform Buffer"),
                (slint::RenderingState::BeforeRendering, true) => Some("Vertex Uniform Buffer for Viewport"),
                _ => None,
            };
            if let Some(label) = label {
                if trigger.replace(false) {
                    wgpu_hal::vulkan::falcon_diag::refuse_next_buffer(label);
                }
            }
            if matches!(state, slint::RenderingState::AfterRendering) {
                recorded.set(adapter.upgrade().unwrap().redraws.get());
            }
        }).unwrap();
        scene.render(&gpu);
        assert_eq!(scene.adapter.redraws.get(), requests_at_end.get(), "no immediate retry");
        clock.set(clock.get() + 16);
        slint::platform::update_timers_and_animations();
        let retries = scene.adapter.redraws.get() - requests_at_end.get();
        let recovered = scene.render(&gpu) == pixels;
        assert!(retries == 1 && recovered && errors.load(Ordering::Relaxed) == i + 1,
            "after initial clear={after_clear}: redraws={retries}, next frame matches={recovered}, total errors={}", errors.load(Ordering::Relaxed));
    }
}

// Run real refused GPU draws against Slint's timer on a simulated clock. Each new width
// needs a fresh viewport buffer, which the HAL can refuse even after a successful frame.
#[cfg(windows)]
#[test]
fn repeated_refusals_wait_for_one_bounded_retry_and_success_resets_the_delay() {
    if !hw_child::run_here(module_path!(), "repeated_refusals_wait_for_one_bounded_retry_and_success_resets_the_delay") {
        return;
    }
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(ClockedHeadlessPlatform(clock.clone()))).expect("platform");
    let Some(gpu) = gpu_for("vulkan", wgpu::Backends::VULKAN) else {
        eprintln!("No Vulkan adapter for the HAL refusal injection; skipped");
        return;
    };
    let errors = count_errors(&gpu);
    let scene = inst(&gpu, 1., SceneHiddenNone::new);
    let drawn = Rc::new(Cell::new(0));
    let finished = drawn.clone();
    scene.ui.window().set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering) {
            finished.set(finished.get() + 1);
        }
    }).unwrap();

    for (i, delay) in [16, 32, 64, 128, 256, 500, 500, 16].into_iter().enumerate() {
        let (w, h) = (LOGICAL.0 + i as u32 + 1, LOGICAL.1);
        let target = fv_target(&gpu, w, h);
        scene.adapter.size.set(slint::PhysicalSize::new(w, h));
        scene.ui.window().dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(w as f32, h as f32) });
        wgpu_hal::vulkan::falcon_diag::refuse_next_buffer("Vertex Uniform Buffer for Viewport");
        scene.adapter.renderer.render_to_texture(&target).expect("refused frame");
        assert_eq!(errors.load(Ordering::Relaxed), i + 1, "one injected refusal per attempt");

        let before_wait = scene.adapter.redraws.get();
        let frames = drawn.get();
        clock.set(clock.get() + delay - 1);
        slint::platform::update_timers_and_animations();
        scene.adapter.renderer.render_to_texture(&target).expect("other redraw while waiting");
        assert_eq!(drawn.get(), frames, "another redraw must not rebuild the frame before {delay} ms");
        assert_eq!(scene.adapter.redraws.get(), before_wait, "no early wake");
        clock.set(clock.get() + 1);
        slint::platform::update_timers_and_animations();
        assert_eq!(scene.adapter.redraws.get(), before_wait + 1, "one wake after {delay} ms");
        if i == 6 {
            scene.adapter.renderer.render_to_texture(&target).expect("completed frame");
            assert_eq!(drawn.get(), frames + 1);
        }
    }
}

/// After `device.destroy()` (what wgpu does to the whole device when the driver answers "out of memory" to one
/// request), the renderer's flush uploads its vertices and fragment uniforms and draws, with no panic: in the
/// frame's last flush, in a mid-frame flush (the glass's backdrop cut), and at a target size the renderer has not
/// drawn at before (its viewport uniform). Red at BASE 19eb7d1: "Buffer with 'Main Vertex Buffer' label is
/// invalid", the laptop's panic. Fails again if any of the three uploads goes back to a buffer mapped at creation
/// (`create_buffer_init`, or `mapped_at_creation: true` with `get_mapped_range`).
#[test]
fn a_lost_device_never_panics_the_renderers_flush() {
    if !hw_child::run_here(module_path!(), "a_lost_device_never_panics_the_renderers_flush") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        // A healthy frame first: the harness draws, and the renderer's per-size state exists.
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], RED);
        gpu.queue.submit(c.flush_to_output(&target));
        let img = read_rgba(&gpu, &target);
        assert_eq!(pixel(&img, w, 16, 16), [RED[0], RED[1], RED[2], 255], "[{}] the healthy frame is drawn", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no error before the loss", gpu.label);

        gpu.device.destroy();
        // The frame's last flush.
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], RED);
        gpu.queue.submit(c.flush_to_output(&target));
        // A mid-frame flush, then the rest of the frame.
        fv_rect(&mut c, [8.0, 8.0, 16.0, 16.0], GREEN);
        let mid = c.flush_partial_to_output(&target);
        fv_rect(&mut c, [40.0, 8.0, 16.0, 16.0], GREEN);
        let last = c.flush_to_output(&target);
        gpu.queue.submit(mid.into_iter().chain(last));
        // A size never drawn at: a new viewport uniform.
        let other = fv_target(&gpu, 48, 40);
        c.set_size(48, 40, 1.0);
        fv_rect(&mut c, [4.0, 4.0, 20.0, 20.0], RED);
        gpu.queue.submit(c.flush_to_output(&other));
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        eprintln!("[{}] after the loss: no panic; {} uncaptured errors (the app's handler logs the first)", gpu.label, errors.load(Ordering::Relaxed));
    }
}

/// The app's own path: Slint's renderer draws a scene after the device is lost, then the window is resized and it
/// draws again, with no panic. Red at BASE 19eb7d1 (the same panic, from inside Slint's frame). Fails again if any
/// upload on the frame's path goes back to a buffer mapped at creation.
#[test]
fn a_lost_device_never_panics_a_slint_frame() {
    if !hw_child::run_here(module_path!(), "a_lost_device_never_panics_a_slint_frame") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let i = inst(&gpu, 1.0, SceneBasic::new);
        let healthy = i.render(&gpu);
        assert!(healthy.iter().any(|b| *b != 0), "[{}] the healthy frame is drawn", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no error before the loss", gpu.label);

        gpu.device.destroy();
        slint::platform::update_timers_and_animations();
        let _ = i.adapter.renderer.render_to_texture(&i.target);
        // A new window size: new targets, new viewport, new stencil.
        let (w, h) = (500u32, 300u32);
        i.adapter.size.set(slint::PhysicalSize::new(w, h));
        i.adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(w as f32, h as f32) });
        let bigger = texture(&gpu, w, h, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING);
        slint::platform::update_timers_and_animations();
        let _ = i.adapter.renderer.render_to_texture(&bigger);
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        eprintln!("[{}] after the loss: no panic; {} uncaptured errors", gpu.label, errors.load(Ordering::Relaxed));
    }
}

/// THE RULE OF THE KEPT VERTEX BUFFER: no write may replace bytes that a draw not yet submitted still reads. Two
/// flushes of one frame are encoded before either is submitted (the femtovg API allows it: each flush returns its
/// command buffer), the first draws a red left half, the second a green right half: each draws its own vertices.
/// Passes at BASE (a new buffer per flush). Fails if every flush writes its vertices at offset 0 of the kept buffer
/// (the second flush's write, applied before both submit, then feeds the first flush's draws: the left half stays
/// black), or if the offset goes back to 0 after a mid-frame flush.
#[test]
fn two_flushes_of_one_frame_each_draw_their_own_vertices() {
    if !hw_child::run_here(module_path!(), "two_flushes_of_one_frame_each_draw_their_own_vertices") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        for frame in 0..3 {
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], RED);
            let first = c.flush_partial_to_output(&target);
            fv_rect(&mut c, [32.0, 0.0, 32.0, 32.0], GREEN);
            // More vertices in the second flush than in the first, so its write covers the first's range.
            fv_rect(&mut c, [36.0, 4.0, 8.0, 8.0], GREEN);
            let second = c.flush_to_output(&target);
            gpu.queue.submit(first.into_iter().chain(second));
            let img = read_rgba(&gpu, &target);
            assert_eq!(pixel(&img, w, 16, 16), [RED[0], RED[1], RED[2], 255], "[{} frame {frame}] the first flush drew its own vertices", gpu.label);
            assert_eq!(pixel(&img, w, 48, 16), [GREEN[0], GREEN[1], GREEN[2], 255], "[{} frame {frame}] the second flush drew its own", gpu.label);
        }
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// A frame whose vertices do not fit the kept buffer grows it, and draws right, also when a flush already encoded
/// with the old buffer is submitted after the growth (the old buffer must stay alive for it). The second flush holds
/// several megabytes of vertices: 3,000 filled rectangles, many times the buffer's first size. Passes at BASE.
/// Fails if the grown buffer is not big enough for the flush (the write is refused: the right half is not green,
/// and an uncaptured error is counted), or if the growth drops what the first flush's draws read.
#[test]
fn a_frame_over_the_vertex_buffer_grows_it_and_draws_right() {
    if !hw_child::run_here(module_path!(), "a_frame_over_the_vertex_buffer_grows_it_and_draws_right") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        // A small frame: the buffer at its first size.
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        fv_rect(&mut c, [0.0, 0.0, 8.0, 8.0], GREEN);
        gpu.queue.submit(c.flush_to_output(&target));
        for frame in 0..2 {
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], RED);
            let first = c.flush_partial_to_output(&target);
            for k in 0..3000 {
                let d = (k % 4) as f32;
                fv_rect(&mut c, [32.0 + d, d, 32.0 - d, 32.0 - d], GREEN);
            }
            let second = c.flush_to_output(&target);
            gpu.queue.submit(first.into_iter().chain(second));
            let img = read_rgba(&gpu, &target);
            assert_eq!(pixel(&img, w, 16, 16), [RED[0], RED[1], RED[2], 255], "[{} frame {frame}] the flush encoded before the growth", gpu.label);
            assert_eq!(pixel(&img, w, 48, 16), [GREEN[0], GREEN[1], GREEN[2], 255], "[{} frame {frame}] the flush that grew the buffer", gpu.label);
            assert_eq!(pixel(&img, w, 63, 31), [GREEN[0], GREEN[1], GREEN[2], 255], "[{} frame {frame}] its last vertices", gpu.label);
        }
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// A five-pointed star (a concave path: the renderer fills it through the stencil, with pipelines a plain rectangle's
/// fill never uses).
fn fv_star(c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, centre: [f32; 2], r: f32, rgb: [u8; 3]) {
    let mut p = femtovg::Path::new();
    for k in 0..10 {
        let a = std::f32::consts::PI * (k as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
        let d = if k % 2 == 0 { r } else { r * 0.4 };
        let (x, y) = (centre[0] + d * a.cos(), centre[1] + d * a.sin());
        if k == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    c.fill_path(&p, &femtovg::Paint::color(femtovg::Color::rgb(rgb[0], rgb[1], rgb[2])));
}

/// Job 3 of 18 November 2026 (the laptop's small fixes, change 1): THE RENDERER KEEPS EVERY PIPELINE IT HAS COMPILED. Frame
/// 1 draws a rectangle and a star (the star's stencil fill needs pipelines the rectangle's does not), frame 2 the
/// rectangle alone, frame 3 both again: frame 3 compiles nothing (the count of pipelines compiled, read through the
/// Falcon patch's hidden `WGPURenderer::pipelines_compiled`, is after frame 3 what it was after frame 1), and draws what
/// frame 1 drew, byte for byte. Red at BASE c5f80d6, where a frame's last flush dropped every pipeline the frame had not
/// used: frame 3 compiled the star's again. Fails again if the cache is pruned at a frame's end (`retain` on `accessed`).
#[test]
fn a_pipeline_the_frame_before_did_not_use_is_not_compiled_again() {
    if !hw_child::run_here(module_path!(), "a_pipeline_the_frame_before_did_not_use_is_not_compiled_again") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        let mut frame = |star: bool| {
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 24.0, 32.0], RED);
            if star {
                fv_star(&mut c, [46.0, 16.0], 14.0, GREEN);
            }
            gpu.queue.submit(c.flush_to_output(&target));
            (femtovg::renderer::WGPURenderer::pipelines_compiled(), read_rgba(&gpu, &target))
        };
        let before = femtovg::renderer::WGPURenderer::pipelines_compiled();
        let (after1, img1) = frame(true);
        let (after2, _) = frame(false);
        let (after3, img3) = frame(true);
        eprintln!(
            "[{}] pipelines compiled: {} in frame 1 (the rectangle and the star), {} in frame 2 (the rectangle), {} in frame 3 (both again)",
            gpu.label,
            after1 - before,
            after2 - after1,
            after3 - after2
        );
        assert!(after1 > before, "[{}] frame 1 compiled its pipelines", gpu.label);
        assert_eq!(pixel(&img1, w, 46, 16), [GREEN[0], GREEN[1], GREEN[2], 255], "[{}] the star is drawn", gpu.label);
        assert_eq!(after3, after1, "[{}] frame 3 compiled no pipeline again", gpu.label);
        assert!(img3 == img1, "[{}] frame 3 draws what frame 1 drew", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

// ── What each render pass drew (18 November 2026, the laptop log, B1) ─────────────────────────────────────────────
// With a source set, the vendored femtovg tells it, when each pass ends, what the pass drew (`PassInfo`): its target and
// size, its load op, its draws by kind, its stencil draws, its vertices and the pixels it covers. This source gives no
// timestamps (`pass` answers None), so no query is written or resolved.


/// Falcon's scissor proof uses a recorder that returns no queries. A partly transparent destination
/// makes a zero source observable for every blend that clears the destination outside the shader mask.
#[test]
fn hardware_scissor_preserves_composites_fringe_layers_and_stencil() {
    if !hw_child::run_here(module_path!(), "hardware_scissor_preserves_composites_fringe_layers_and_stencil") {
        return;
    }
    use femtovg::{Color, CompositeOperation::*, Paint, Path};
    use femtovg::renderer::WGPURenderer;
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut c = fv_canvas(&gpu, w, h);
        c.set_size(w, h, 0.25); // a 4 px soft edge: the pixel before the hard scissor carries colour
        c.pass_timestamp_target(&gpu.device).unwrap().set(Some(Box::new(RecordingSource { seen: seen.clone() })));
        let background = Color::rgba(60, 110, 140, 123);
        let ink = Color::rgba(210, 52, 48, 201);
        for (op, safe) in [
            (SourceOver, true), (SourceIn, false), (SourceOut, false), (Atop, true), (DestinationOver, true),
            (DestinationIn, false), (DestinationOut, true), (DestinationAtop, false), (Lighter, true),
            (Copy, false), (Xor, true),
        ] {
            let mut draw = |on| {
                WGPURenderer::set_hardware_scissor(on);
                c.clear_rect(0, 0, w, h, background);
                c.save();
                c.global_composite_operation(op);
                c.scissor(13.75, 3.75, 16., 9.);
                assert!(c.fill_rounded_rect_exact(0., 0., w as f32, h as f32, [0.; 4], 0., ink, ink));
                c.restore();
                seen.borrow_mut().clear();
                gpu.queue.submit(c.flush_to_output(&target));
                let p = seen.borrow()[0];
                assert_eq!(p.draws, 2);
                (read_rgba(&gpu, &target), p.pixels - u64::from(w * h))
            };
            let (reference, whole) = draw(false);
            let (clipped, px) = draw(true);
            assert!(reference == clipped, "[{}] {op:?}: every byte including the soft edge", gpu.label);
            assert_eq!((whole, px), (2048, if safe { 21 * 14 } else { 2048 }), "{op:?} draw box");
            assert_eq!(pixel(&clipped, w, 3, 8)[3] != 0, safe, "{op:?}: zero-source blend");
            assert_ne!(pixel(&clipped, w, 12, 8), pixel(&clipped, w, 3, 8), "{op:?}: outside the hard edge, still inside the fringe");
            eprintln!("[{}] {op:?}: identical, box {whole} -> {px}", gpu.label);
        }

        let img = fv_image(&mut c, w as usize, h as usize);
        let mut compound = |on| {
            WGPURenderer::set_hardware_scissor(on);
            c.set_render_target(femtovg::RenderTarget::Image(img));
            c.clear_rect(0, 0, w, h, background);
            c.save();
            c.scissor(8.25, 2.75, 29., 6.25); // asymmetric vertically: image targets invert y
            fv_star(&mut c, [28., 14.], 16., RED);
            let mut p = Path::new();
            p.move_to(0., 1.);
            p.line_to(46., 19.);
            p.line_to(12., 3.);
            c.stroke_path(&p, &Paint::color(ink).with_line_width(4.));
            c.restore();
            // If a clipped stencil reset missed a write, this unclipped shape picks it up.
            fv_star(&mut c, [33., 18.], 13., GREEN);
            c.set_render_target(femtovg::RenderTarget::Screen);
            c.clear_rect(0, 0, w, h, background);
            fv_blit(&mut c, img, 0., 0., w as f32, h as f32);
            seen.borrow_mut().clear();
            gpu.queue.submit(c.flush_to_output(&target));
            let layer = seen.borrow().iter().copied().find(|p| p.image).unwrap();
            (read_rgba(&gpu, &target), layer)
        };
        let (reference, whole) = compound(false);
        let (clipped, part) = compound(true);
        assert!(clipped == reference, "[{}] same layer and stencil bytes", gpu.label);
        assert!(whole.stencil_draws > 4 && part.pixels < whole.pixels);
        assert_eq!((whole.draws, whole.stencil_draws), (part.draws, part.stencil_draws));
        eprintln!("[{}] layer/stencil: identical, box {} -> {}", gpu.label, whole.pixels, part.pixels);

        // Both conic branches return before scissorMask. A rotated clip still uses the original shader mask.
        for (label, paint) in [
            ("two-stop conic", Paint::conic_gradient_stops(18., 14., [(0., ink), (1., background)])),
            ("multi-stop conic", Paint::conic_gradient_stops(18., 14., [(0., ink), (0.5, Color::rgb(40, 180, 20)), (1., background)])),
            ("rotated clip", Paint::color(ink)),
        ] {
            let mut draw = |on| {
                WGPURenderer::set_hardware_scissor(on);
                c.clear_rect(0, 0, w, h, background);
                c.save();
                if label == "rotated clip" { c.rotate(0.21); }
                c.scissor(11., 4., 20., 14.);
                c.reset_transform();
                let mut rect = Path::new();
                rect.rect(0., 0., w as f32, h as f32);
                c.fill_path(&rect, &paint);
                c.restore();
                seen.borrow_mut().clear();
                gpu.queue.submit(c.flush_to_output(&target));
                (read_rgba(&gpu, &target), seen.borrow().clone())
            };
            let a = draw(false);
            let b = draw(true);
            assert!(a == b, "[{}] {label}: identical bytes and draw boxes", gpu.label);
        }
        WGPURenderer::set_hardware_scissor(true);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

struct RecordingSource {
    seen: Rc<RefCell<Vec<backdrop::PassInfo>>>,
}

impl backdrop::PassTimestamps for RecordingSource {
    fn flush(&mut self) {}
    fn pass(&mut self) -> Option<(wgpu::QuerySet, u32, u32)> {
        None
    }
    fn pass_ended(&mut self, info: &backdrop::PassInfo) {
        self.seen.borrow_mut().push(*info);
    }
}

/// Two real window renderers on separate devices, interleaved on the drawing thread. The recorder
/// returns no query set, so a broken binding fails before a foreign GPU query can be recorded.
#[test]
fn the_timestamp_source_belongs_to_its_window_including_its_pre_frame_clear() {
    if !hw_child::run_here(module_path!(), "the_timestamp_source_belongs_to_its_window_including_its_pre_frame_clear") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    for gpu in adapters() {
        // Both device handles belong to one wgpu instance and have distinct IDs.
        let adapter = pollster::block_on(gpu.instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
            ..Default::default()
        })).expect("second device");
        let other_gpu = Gpu { label: gpu.label, instance: gpu.instance.clone(), adapter_name: adapter.get_info().name, device, queue };
        assert_ne!(gpu.device, other_gpu.device);
        let main = inst(&gpu, 1., SceneBasic::new);
        let toolbar = inst(&other_gpu, 1., SceneBasic::new);
        let same_device = inst(&gpu, 1., SceneBasic::new);
        struct Calls(Rc<RefCell<Vec<&'static str>>>);
        impl backdrop::PassTimestamps for Calls {
            fn flush(&mut self) {
                self.0.borrow_mut().push("flush");
            }
            fn pass(&mut self) -> Option<(wgpu::QuerySet, u32, u32)> {
                self.0.borrow_mut().push("pass");
                None
            }
            fn pass_ended(&mut self, _: &backdrop::PassInfo) {
                self.0.borrow_mut().push("end");
            }
        }
        let seen = Rc::new(RefCell::new(Vec::new()));
        let before = seen.clone();
        main.ui.window().set_rendering_notifier(move |state, _| {
            if matches!(state, slint::RenderingState::BeforeRendering) {
                before.borrow_mut().push("BeforeRendering");
            }
        }).unwrap();
        toolbar.ui.window().set_rendering_notifier(|_, _| {}).unwrap();
        same_device.ui.window().set_rendering_notifier(|_, _| {}).unwrap();
        main.render(&gpu);
        seen.borrow_mut().clear();
        let renderer = backdrop::pass_timestamp_target(main.ui.window(), &gpu.device).expect("the main renderer");
        assert!(backdrop::pass_timestamp_target(main.ui.window(), &other_gpu.device).is_none());
        renderer.set(Some(Box::new(Calls(seen.clone()))));
        toolbar.render(&other_gpu);
        assert!(seen.borrow().is_empty(), "[{}] the toolbar received the main window's source", gpu.label);
        same_device.render(&gpu);
        assert!(seen.borrow().is_empty(), "[{}] a second canvas on the main device received the source", gpu.label);
        main.render(&gpu);
        assert!(seen.borrow().starts_with(&["flush", "pass", "end", "BeforeRendering"]), "[{}] pre-frame clear: {:?}", gpu.label, seen.borrow());
        assert!(seen.borrow()[4..].contains(&"pass"), "[{}] the main drawing was recorded too", gpu.label);
        renderer.set(None);
        seen.borrow_mut().clear();
        main.render(&gpu);
        assert_eq!(&*seen.borrow(), &["BeforeRendering"], "[{}] removal stops the clear and the drawing", gpu.label);
    }
}

// ── Fewer render passes (18 November 2026, the second laptop build's job 1) ────────────────────────────────────────
// The owner's laptop lost its graphics device inside the UI renderer's `encoder.finish()`, in frames of up to 227
// render passes (each two raw command buffers). These rows count, through the vendored femtovg's hidden
// `WGPURenderer::render_counts`, the passes and the objects a flush makes, and check that what is drawn is unchanged
// (`memory_archive/rounds/2026-11-15_library_build/BRIEF-laptop2-fewer-passes.md`).

fn counts() -> femtovg::renderer::RenderCounts {
    femtovg::renderer::WGPURenderer::render_counts()
}

/// Passes begun while `f` runs.
fn passes_in<T>(f: impl FnOnce() -> T) -> (u64, T) {
    let a = counts().passes;
    let out = f();
    (counts().passes - a, out)
}

/// CHANGE A: AN ELEMENT AT OPACITY 0 IS NOT DRAWN. A badge with children (a Slint layer at any opacity but 1, as a
/// grid tile's hidden corner badges) at opacity 0 costs no render pass, in the frame that would draw its layer and in
/// the frames after, and leaves the target byte for byte as the same scene without it; at 0.5 it is a layer as before
/// (one pass more: its texture's; since change D its blend shares the screen's pass, before it two) blended at half. Red at the job's base: the badge at 0 cost 2 passes (its
/// layer drawn and blended at alpha 0). Fails again if `visit_opacity` draws an opacity-0 subtree (into a layer, or
/// directly at global alpha 0).
#[test]
fn an_element_at_opacity_0_costs_no_pass_and_leaves_the_target_as_without_it() {
    if !hw_child::run_here(module_path!(), "an_element_at_opacity_0_costs_no_pass_and_leaves_the_target_as_without_it") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let none = inst(&gpu, 1.0, SceneHiddenNone::new);
        let (p_none, img_none) = passes_in(|| none.render(&gpu));
        let (p_none2, _) = passes_in(|| none.render(&gpu));
        let hidden = inst(&gpu, 1.0, SceneHidden::new);
        hidden.ui.set_badge_opacity(0.0);
        let (p_hidden, img_hidden) = passes_in(|| hidden.render(&gpu));
        let (p_hidden2, img_hidden2) = passes_in(|| hidden.render(&gpu));
        let half = inst(&gpu, 1.0, SceneHidden::new);
        half.ui.set_badge_opacity(0.5);
        let (p_half, img_half) = passes_in(|| half.render(&gpu));
        eprintln!(
            "[{}] passes: without the badge {p_none} then {p_none2}; the badge at 0 {p_hidden} then {p_hidden2}; at 0.5 {p_half}",
            gpu.label
        );
        assert_eq!(p_hidden, p_none, "[{}] the badge at opacity 0 costs no pass", gpu.label);
        assert_eq!(p_hidden2, p_none2, "[{}] nor in the frame after", gpu.label);
        assert!(img_hidden == img_none && img_hidden2 == img_none, "[{}] the target is the scene without the badge, byte for byte", gpu.label);
        assert_eq!(p_half, p_none + 1, "[{}] at 0.5 the badge is a layer: its own pass (its blend shares the screen's)", gpu.label);
        // The inner square (red) at half over the blue ground (#2060a0): 255 / 2 + 0x20 / 2 and so on, within a level.
        let (w, _) = (LOGICAL.0, LOGICAL.1);
        let px = pixel(&img_half, w, 90, 70);
        let want = [143.5f32, 48.0, 80.0];
        assert!(
            (0..3).all(|c| (f32::from(px[c]) - want[c]).abs() <= 1.0),
            "[{}] at 0.5 the badge is blended at half: {px:?}",
            gpu.label
        );
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// CHANGE A, THE LAYER COMES BACK FRESH: the badge shown at 0.5 (its layer drawn and kept), then at 0, its inner square
/// recoloured while at 0, then shown at 0.5 and at 1 again: each frame equals a fresh window drawn straight in that
/// state, byte for byte (the layer is drawn with the CURRENT content, not the colour it held before it went to 0).
/// Passes at the job's base too. Fails if the way back from 0 draws a layer texture kept from before 0 without
/// `render_layer` (a cache entry whose dependencies were not read while skipped).
#[test]
fn a_layer_shown_again_after_opacity_0_draws_its_current_content() {
    if !hw_child::run_here(module_path!(), "a_layer_shown_again_after_opacity_0_draws_its_current_content") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let green = slint::Color::from_rgb_u8(0, 255, 0);
        let i = inst(&gpu, 1.0, SceneHidden::new);
        i.ui.set_badge_opacity(0.5);
        let _ = i.render(&gpu);
        i.ui.set_badge_opacity(0.0);
        let _ = i.render(&gpu);
        i.ui.set_inner(green);
        let _ = i.render(&gpu);
        for back in [0.5f32, 1.0] {
            i.ui.set_badge_opacity(back);
            let shown = i.render(&gpu);
            let fresh = inst(&gpu, 1.0, SceneHidden::new);
            fresh.ui.set_badge_opacity(back);
            fresh.ui.set_inner(green);
            let want = fresh.render(&gpu);
            assert!(shown == want, "[{} at {back}] the badge shows its current content, as a fresh window draws it", gpu.label);
            assert!(pixel(&shown, LOGICAL.0, 90, 70)[1] > 100, "[{} at {back}] the inner square is green", gpu.label);
        }
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// An image of `w` x `h` the renderer can draw into (as Slint's layers are made).
fn fv_image(c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, w: usize, h: usize) -> femtovg::ImageId {
    c.create_image_empty(w, h, femtovg::PixelFormat::Rgba8, femtovg::ImageFlags::PREMULTIPLIED).expect("an image")
}

/// Draws image `id` (`w` x `h`) at (x, y) on the current target.
fn fv_blit(c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, id: femtovg::ImageId, x: f32, y: f32, w: f32, h: f32) {
    let mut p = femtovg::Path::new();
    p.rect(x, y, w, h);
    c.fill_path(&p, &femtovg::Paint::image(id, x, y, w, h, 0.0, 1.0));
}

/// CHANGE B: NO PASS IS BEGUN UNTIL SOMETHING IS DRAWN INTO IT. A flush whose first command switches to an image (a
/// layer drawn again right after a mid-frame flush) costs that image's pass and the screen's: 2, not 3 (the empty screen
/// pass every flush began before its first command). Red at the job's base: 3. Fails again if `render` begins the
/// screen's pass before its first command (`set_render_target_screen` beginning a pass at once).
#[test]
fn a_flush_that_begins_on_an_image_begins_no_empty_screen_pass() {
    if !hw_child::run_here(module_path!(), "a_flush_that_begins_on_an_image_begins_no_empty_screen_pass") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        let img = fv_image(&mut c, 32, 32);
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        gpu.queue.submit(c.flush_to_output(&target));
        let (passes, ()) = passes_in(|| {
            c.set_render_target(femtovg::RenderTarget::Image(img));
            c.clear_rect(0, 0, 32, 32, femtovg::Color::rgba(0, 0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 16.0, 32.0], GREEN);
            c.set_render_target(femtovg::RenderTarget::Screen);
            fv_blit(&mut c, img, 32.0, 0.0, 32.0, 32.0);
            gpu.queue.submit(c.flush_to_output(&target));
        });
        let out = read_rgba(&gpu, &target);
        eprintln!("[{}] a flush that begins on an image: {passes} passes", gpu.label);
        assert_eq!(passes, 2, "[{}] the image's pass and the screen's, no empty one", gpu.label);
        assert_eq!(pixel(&out, w, 40, 16), [GREEN[0], GREEN[1], GREEN[2], 255], "[{}] the image is drawn on the screen", gpu.label);
        assert_eq!(pixel(&out, w, 56, 16), [0, 0, 0, 255], "[{}] its clear half shows the screen", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// A drop shadow's commands, as Slint's renderer records one (`draw_box_shadow`): a white square into `src`, blurred
/// into `dst` (the filter is recorded while `src` is the target), `dst` tinted (SourceIn), then `dst` drawn on the screen.
fn fv_shadow(c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, src: femtovg::ImageId, dst: femtovg::ImageId, rgb: [u8; 3]) {
    c.set_render_target(femtovg::RenderTarget::Image(src));
    c.clear_rect(0, 0, 32, 32, femtovg::Color::rgba(0, 0, 0, 0));
    fv_rect(c, [8.0, 8.0, 16.0, 16.0], [255, 255, 255]);
    c.filter_image(dst, femtovg::ImageFilter::GaussianBlur { sigma: 2.0 }, src);
    c.set_render_target(femtovg::RenderTarget::Image(dst));
    c.save();
    c.global_composite_operation(femtovg::CompositeOperation::SourceIn);
    fv_rect(c, [0.0, 0.0, 32.0, 32.0], rgb);
    c.restore();
    c.set_render_target(femtovg::RenderTarget::Screen);
    fv_blit(c, dst, 0.0, 0.0, 32.0, 32.0);
}

/// CHANGE B: A BLUR FOLLOWED BY A TARGET SWITCH BEGINS NO RESTORE PASS. A drop shadow drawn again: the source's pass,
/// the blur's two, the tint's and the screen's: 5. Red at the job's base: 7 (the flush's empty first screen pass, and
/// the blur's pass back to the source, ended at once by the switch to the blurred image). Also THE BLUR'S CLEARED
/// TARGETS ARE STILL CLEARED: the blurred image held an opaque magenta square from an earlier flush; the blur's pass
/// into it clears it first (a pass begun later, at its first draw, keeps the CLEAR it was asked with), so outside the
/// shadow the screen's black shows. Fails if a pass begun at its first draw loads instead of clearing (the junk shows, tinted), or if
/// the restore pass is begun before something is drawn into it (7).
#[test]
fn a_blur_then_a_target_switch_begins_no_restore_pass_and_its_targets_are_cleared() {
    if !hw_child::run_here(module_path!(), "a_blur_then_a_target_switch_begins_no_restore_pass_and_its_targets_are_cleared") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        let src = fv_image(&mut c, 32, 32);
        let dst = fv_image(&mut c, 32, 32);
        // The blurred image holds junk: an opaque magenta square over its whole size.
        c.set_render_target(femtovg::RenderTarget::Image(dst));
        fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], [255, 0, 255]);
        c.set_render_target(femtovg::RenderTarget::Screen);
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        gpu.queue.submit(c.flush_to_output(&target));
        let (passes, ()) = passes_in(|| {
            fv_shadow(&mut c, src, dst, GREEN);
            gpu.queue.submit(c.flush_to_output(&target));
        });
        let out = read_rgba(&gpu, &target);
        eprintln!("[{}] a drop shadow drawn again: {passes} passes; centre {:?}, corner {:?}", gpu.label, pixel(&out, w, 16, 16), pixel(&out, w, 1, 1));
        assert_eq!(passes, 5, "[{}] the source, the blur's two, the tint, the screen: no empty pass", gpu.label);
        let mid = pixel(&out, w, 16, 16);
        assert!((0..3).all(|k| mid[k].abs_diff(GREEN[k]) <= 2), "[{}] the shadow's middle is its colour: {mid:?}", gpu.label);
        assert_eq!(pixel(&out, w, 1, 1), [0, 0, 0, 255], "[{}] beyond the blur the cleared image shows the screen", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// CHANGE C: ONE KEPT RANGE OF ONE KEPT BUFFER FOR A FLUSH'S UNIFORM RECORDS. A frame of three flushes (two mid-frame,
/// one last), each drawing its third of the target in its own colour (its own fragment-uniform records), all three
/// ENCODED BEFORE ANY IS SUBMITTED: each flush's draws read their own records, in this frame and in the next. From the
/// second frame on, no device buffer is made and no copy recorded. Red at the job's base: a "Fragment Uniform Staging"
/// buffer and its copy per flush (3 and 3 a frame). Fails if every flush writes its records at the start of the kept
/// buffer (each write lands before all three run: every third is the last flush's colour), or if the next frame starts
/// before the frame's last flush.
#[test]
fn three_flushes_of_a_frame_read_their_own_uniform_records() {
    if !hw_child::run_here(module_path!(), "three_flushes_of_a_frame_read_their_own_uniform_records") {
        return;
    }
    const BLUE: [u8; 3] = [40, 60, 230];
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = (66u32, 32u32);
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        for frame in 0..3 {
            let before = counts();
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 22.0, 32.0], RED);
            let first = c.flush_partial_to_output(&target);
            fv_rect(&mut c, [22.0, 0.0, 22.0, 32.0], GREEN);
            let second = c.flush_partial_to_output(&target);
            fv_rect(&mut c, [44.0, 0.0, 22.0, 32.0], BLUE);
            fv_rect(&mut c, [48.0, 4.0, 4.0, 4.0], BLUE);
            let third = c.flush_to_output(&target);
            gpu.queue.submit(first.into_iter().chain(second).chain(third));
            let after = counts();
            let img = read_rgba(&gpu, &target);
            eprintln!(
                "[{} frame {frame}] {} flushes: {} buffers made, {} copies recorded",
                gpu.label,
                after.flushes - before.flushes,
                after.buffers - before.buffers,
                after.copies - before.copies
            );
            for (x, rgb) in [(11, RED), (33, GREEN), (55, BLUE)] {
                assert_eq!(pixel(&img, w, x, 16), [rgb[0], rgb[1], rgb[2], 255], "[{} frame {frame}] the flush at x {x} drew with its own records", gpu.label);
            }
            if frame > 0 {
                assert_eq!(after.buffers - before.buffers, 0, "[{} frame {frame}] no buffer made", gpu.label);
                assert_eq!(after.copies - before.copies, 0, "[{} frame {frame}] no copy recorded", gpu.label);
            }
        }
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// CHANGE C: A frame whose uniform records do not fit the kept buffer grows it and draws right, also when a flush
/// encoded before the growth is submitted after it (it keeps reading the old buffer, which lives on inside wgpu). The
/// second flush draws 3,000 rectangles of two alternating colours: thousands of records, many times the buffer's first
/// 256. Passes at the job's base (a staging buffer per flush). Fails if the growth keeps the cached bind groups (they
/// bind the old buffer: the second flush's draws read records that were never written there), or if a flush's range is
/// not inside the buffer its bind groups bind.
#[test]
fn a_frame_over_the_uniform_buffer_grows_it_and_draws_right() {
    if !hw_child::run_here(module_path!(), "a_frame_over_the_uniform_buffer_grows_it_and_draws_right") {
        return;
    }
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let (w, h) = FV;
        let target = fv_target(&gpu, w, h);
        let mut c = fv_canvas(&gpu, w, h);
        c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
        fv_rect(&mut c, [0.0, 0.0, 8.0, 8.0], GREEN);
        gpu.queue.submit(c.flush_to_output(&target));
        for frame in 0..2 {
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], RED);
            let first = c.flush_partial_to_output(&target);
            for k in 0..3000 {
                let d = (k % 4) as f32;
                fv_rect(&mut c, [32.0 + d, d, 32.0 - d, 32.0 - d], if k % 2 == 0 { RED } else { GREEN });
            }
            let second = c.flush_to_output(&target);
            gpu.queue.submit(first.into_iter().chain(second));
            let img = read_rgba(&gpu, &target);
            assert_eq!(pixel(&img, w, 16, 16), [RED[0], RED[1], RED[2], 255], "[{} frame {frame}] the flush encoded before the growth", gpu.label);
            assert_eq!(pixel(&img, w, 63, 31), [GREEN[0], GREEN[1], GREEN[2], 255], "[{} frame {frame}] the last record of the flush that grew the buffer", gpu.label);
        }
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

/// The headless harness has no OS surface. Check the actual configure calls and their shared
/// configuration, including resize, frame-copy toggles and surface recovery.
#[test]
fn the_window_keeps_its_requested_frame_latency_on_reconfiguration() {
    let source = include_str!("../../vendor/i-slint-renderer-femtovg/wgpu.rs");
    let window = source.split_once("impl FemtoVGRenderer<WGPUBackend>").unwrap();
    let setup = window.1.split_once("///").unwrap().0;
    assert!(setup.contains("surface_config.desired_maximum_frame_latency = frames;"));
    assert!(setup.contains("let frames = crate::backdrop::frame_latency();"));
    assert!(setup.contains("surface.configure(&device, &surface_config)"));
    assert!(setup.contains("= Some(surface_config)"));
    assert_eq!(source.matches("desired_maximum_frame_latency =").count(), 1);
    assert!(window.0.contains("let mut surface_config = self.surface_config.borrow_mut();"));
    assert!(window.0.contains("surface.configure(device, surface_config);"));
    assert!(window.0.contains("let mut config = self.surface_config.borrow_mut();"));
    assert!(window.0.contains("surface.configure(device, config);"));
    assert!(window.0.contains("surface.configure(device, self.surface_config.borrow().as_ref().unwrap());"));
}

/// CHANGE C: ONE VIEW OF THE WINDOW'S FRAME PER FRAME. Slint's window surface (`WGPUWindowSurface::Surface`) is a real
/// swapchain texture, which no headless row can acquire. Pin acquisition, setup and the one lazy
/// conversion through the actual window source. This cannot exercise an OS present or a driver refusal of a view.
#[test]
fn the_window_surface_makes_one_view_of_its_frame_per_frame() {
    let src = include_str!("../../vendor/i-slint-renderer-femtovg/wgpu.rs").replace('\r', "");
    let frame = include_str!("../../vendor/i-slint-renderer-femtovg/lib.rs");
    let begin = &src[src.find("fn begin_surface_rendering(").unwrap()..src.find("fn submit_commands(").unwrap()];
    assert!(begin.contains("Surface(frame, Default::default())") && !begin.contains("WGPURenderOutput::from"),
        "acquisition leaves the output empty until first use");
    let refusal = frame.split_once("if refused {").unwrap().1.split_once("self.graphics_backend.present_surface(surface)").unwrap().0;
    assert!(refusal.contains("retry_surface(surface)") && refusal.contains("self.refusal_timer.start(") &&
        refusal.contains("return Ok("), "a refused frame returns before the window present");
    let setup = frame.find("callback.notify(RenderingState::RenderingSetup").unwrap();
    assert!(setup < frame.find("surface.render_output()").unwrap(), "setup before first output");
    assert_eq!(src.matches("get_or_init(|| femtovg::renderer::WGPURenderOutput::from(&frame.texture))").count(), 1,
        "all flushes share one initialized frame view");
}

/// CHANGE D: A FLUSH'S OFFSCREEN BLOCKS ARE RECORDED AHEAD OF ITS SCREEN DRAWS, so its screen draws share one render
/// pass. One flush holds, between screen draws: (i) two layers drawn again, each drawn back at once; (ii) a nested layer
/// (an inner one drawn into an outer one, as a badge in a tile); (iii) a screen draw that READS a layer which a later
/// block of the same flush WRITES (the layer drawn back as it was, then drawn again and drawn back): the flush is cut
/// there; (iv) a drop shadow (a blur recorded inside its block) and a blur recorded on the screen. The target's pixels
/// with the order on equal, byte for byte, those with it off (the hidden switch `set_offscreen_first(false)`: every
/// command where it was recorded, as before the change), in 14 passes instead of 19 (the cut costs one screen pass
/// more than none would). Fails if a block moves ahead of a screen draw that reads what the block writes (the first
/// layer's left copy shows red, not its earlier blue), if the order breaks a block (a nested layer's inner pass
/// moved: the outer layer misses its inner one), or if the screen draws are not in one pass (more than 14).
#[test]
fn a_flush_draws_its_offscreen_blocks_first_and_its_screen_in_one_pass() {
    if !hw_child::run_here(module_path!(), "a_flush_draws_its_offscreen_blocks_first_and_its_screen_in_one_pass") {
        return;
    }
    const BLUE: [u8; 3] = [40, 60, 230];
    const GREY: [u8; 3] = [90, 90, 90];
    let (w, h) = (128u32, 96u32);
    for gpu in adapters() {
        let errors = count_errors(&gpu);
        let draw = |ordered: bool| -> (u64, Vec<u8>) {
            femtovg::renderer::WGPURenderer::set_offscreen_first(ordered);
            let target = fv_target(&gpu, w, h);
            let mut c = fv_canvas(&gpu, w, h);
            let l1 = fv_image(&mut c, 32, 32);
            let l2 = fv_image(&mut c, 32, 32);
            let outer = fv_image(&mut c, 32, 32);
            let inner = fv_image(&mut c, 16, 16);
            let (src, dst) = (fv_image(&mut c, 32, 32), fv_image(&mut c, 32, 32));
            let (src2, dst2) = (fv_image(&mut c, 32, 32), fv_image(&mut c, 32, 32));
            let to = |c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, t: Option<femtovg::ImageId>| {
                c.set_render_target(t.map_or(femtovg::RenderTarget::Screen, femtovg::RenderTarget::Image));
            };
            let clear = |c: &mut femtovg::Canvas<femtovg::renderer::WGPURenderer>, s: u32| c.clear_rect(0, 0, s, s, femtovg::Color::rgba(0, 0, 0, 0));
            // The frame before: the first layer holds blue.
            to(&mut c, Some(l1));
            clear(&mut c, 32);
            fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], BLUE);
            to(&mut c, None);
            c.clear_rect(0, 0, w, h, femtovg::Color::rgb(0, 0, 0));
            gpu.queue.submit(c.flush_to_output(&target));
            let (passes, ()) = passes_in(|| {
                fv_rect(&mut c, [0.0, 0.0, 128.0, 8.0], GREY);
                // (iii) the first layer drawn back as it is (blue) ...
                fv_blit(&mut c, l1, 0.0, 8.0, 32.0, 32.0);
                // (i) ... then drawn again (red: the block that writes what the blit above read) and drawn back.
                to(&mut c, Some(l1));
                clear(&mut c, 32);
                fv_rect(&mut c, [4.0, 4.0, 24.0, 24.0], RED);
                to(&mut c, None);
                fv_blit(&mut c, l1, 32.0, 8.0, 32.0, 32.0);
                fv_rect(&mut c, [64.0, 8.0, 64.0, 4.0], GREEN);
                to(&mut c, Some(l2));
                clear(&mut c, 32);
                fv_rect(&mut c, [0.0, 0.0, 16.0, 32.0], GREEN);
                to(&mut c, None);
                fv_blit(&mut c, l2, 64.0, 12.0, 32.0, 32.0);
                // (ii) a nested layer: the inner one drawn inside the outer one's block, then the outer drawn back.
                to(&mut c, Some(outer));
                clear(&mut c, 32);
                fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], BLUE);
                to(&mut c, Some(inner));
                clear(&mut c, 16);
                fv_rect(&mut c, [2.0, 2.0, 12.0, 12.0], [255, 255, 255]);
                to(&mut c, Some(outer));
                fv_blit(&mut c, inner, 8.0, 8.0, 16.0, 16.0);
                to(&mut c, None);
                fv_blit(&mut c, outer, 96.0, 12.0, 32.0, 32.0);
                // (iv) a drop shadow (its blur recorded inside its block) ...
                to(&mut c, Some(src));
                clear(&mut c, 32);
                fv_rect(&mut c, [8.0, 8.0, 16.0, 16.0], [255, 255, 255]);
                c.filter_image(dst, femtovg::ImageFilter::GaussianBlur { sigma: 2.0 }, src);
                to(&mut c, Some(dst));
                c.save();
                c.global_composite_operation(femtovg::CompositeOperation::SourceIn);
                fv_rect(&mut c, [0.0, 0.0, 32.0, 32.0], GREEN);
                c.restore();
                to(&mut c, None);
                fv_blit(&mut c, dst, 0.0, 48.0, 32.0, 32.0);
                // ... and a blur recorded on the screen.
                to(&mut c, Some(src2));
                clear(&mut c, 32);
                fv_rect(&mut c, [6.0, 6.0, 20.0, 20.0], RED);
                to(&mut c, None);
                fv_rect(&mut c, [32.0, 48.0, 32.0, 4.0], GREY);
                c.filter_image(dst2, femtovg::ImageFilter::GaussianBlur { sigma: 3.0 }, src2);
                fv_blit(&mut c, dst2, 64.0, 48.0, 32.0, 32.0);
                gpu.queue.submit(c.flush_to_output(&target));
            });
            (passes, read_rgba(&gpu, &target))
        };
        let (p_off, img_off) = draw(false);
        let (p_on, img_on) = draw(true);
        femtovg::renderer::WGPURenderer::set_offscreen_first(true);
        eprintln!("[{}] one flush: {p_off} passes in the order recorded, {p_on} with its offscreen blocks first", gpu.label);
        assert!(img_on == img_off, "[{}] the target with the blocks first is the target in the order recorded, byte for byte", gpu.label);
        assert_eq!(pixel(&img_on, w, 16, 24), [BLUE[0], BLUE[1], BLUE[2], 255], "[{}] the cut: the first copy shows the layer as it was", gpu.label);
        assert_eq!(pixel(&img_on, w, 48, 24), [RED[0], RED[1], RED[2], 255], "[{}] the second copy shows it drawn again", gpu.label);
        assert_eq!(pixel(&img_on, w, 112, 28), [255, 255, 255, 255], "[{}] the nested layer is inside the outer one", gpu.label);
        assert_eq!((p_off, p_on), (19, 14), "[{}] the passes: in the order recorded, and with the blocks first", gpu.label);
        assert_eq!(errors.load(Ordering::Relaxed), 0, "[{}] no uncaptured error", gpu.label);
    }
}

// ── A clip with no area (the title bar's frame cost, 22 November 2026; FALCON-CHANGES.md) ─────────────
// The renderer skips the children of an enabled clip whose own width or height is zero (an element with
// `visible: false` stands in one). The scene: a clipped panel whose height runs from 0 to 160 px (its words, an
// opacity group, a cached layer, a rounded clip of its own inside), and the same content hidden by `visible`.
// While the panel has no area and the content is hidden, the content changes. What holds, and is checked: those
// frames skip the clip and build no clip path for nothing; the first frame of the opening with area, and every
// frame once the opening has settled, equal a fresh window drawn straight at that height, byte for byte (nothing of
// the old content is kept). In the frames between, a window with a history differs from a fresh one with or
// without this change (glyphs drawn before, and the layers' settling: a layer drawn while an animation runs is
// drawn resampled and again exactly when it settles); with this change a layer whose content changed while its
// clip had no area is drawn during the opening rather than while hidden, so it settles with the opening.
slint::slint! {
    component Content inherits Rectangle {
        in property <string> word;
        in property <color> tone;
        Rectangle { background: #e0e8ff; border-radius: 10px; }
        Text { x: 12px; y: 10px; text: root.word; font-size: 22px; color: #102030; }
        Rectangle {
            x: 12px; y: 50px; width: 120px; height: 60px; opacity: 0.6; background: root.tone;
            Text { x: 8px; y: 8px; text: "group " + root.word; color: #000000; }
        }
        Rectangle {
            x: 150px; y: 50px; width: 120px; height: 60px; cache-rendering-hint: true; background: #20a040;
            Text { x: 8px; y: 8px; text: "layer " + root.word; color: #ffffff; }
        }
        Rectangle {
            x: 12px; y: 120px; width: 260px; height: 28px; border-radius: 8px; clip: true; background: #4060ff;
            Text { x: -6px; y: 2px; text: "rounded clip " + root.word; font-size: 18px; color: #ffffff; }
        }
    }
    export component SceneOpening inherits Window {
        in property <bool> open;
        in property <bool> shown: true;
        in property <string> word: "first";
        in property <color> tone: #ff8800;
        // a fixed height for the oracle (a fresh window drawn straight at one frame's height); -1: the animation's
        in property <length> fixed: -1px;
        out property <length> panel-h: panel.height;
        background: #203040;
        panel := Rectangle {
            x: 40px; y: 30px; width: 290px; clip: true;
            height: root.fixed >= 0 ? root.fixed : (root.open ? 160px : 0px);
            animate height { duration: root.fixed >= 0 ? 0ms : 180ms; easing: ease; }
            Content { width: 290px; height: 160px; word: root.word; tone: root.tone; }
        }
        Content { x: 350px; y: 30px; width: 290px; height: 160px; visible: root.shown; word: root.word; tone: root.tone; }
    }
}

#[cfg(windows)]
#[test]
fn a_clip_with_no_area_skips_its_children_and_opens_exactly() {
    if !hw_child::run_here(module_path!(), "a_clip_with_no_area_skips_its_children_and_opens_exactly") {
        return;
    }
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(ClockedHeadlessPlatform(clock.clone()))).expect("platform");
    let Some(gpu) = gpu_for("dx12", wgpu::Backends::DX12).or_else(|| gpu_for("vulkan", wgpu::Backends::VULKAN)) else {
        eprintln!("No adapter; skipped");
        return;
    };
    let hidden = i_slint_renderer_femtovg::hidden_clips::take;
    let mut fails: Vec<String> = Vec::new();
    for scale in [1.0f32, 1.5] {
        let a = inst(&gpu, scale, SceneOpening::new);
        // open and shown, every part drawn once (the layer and the group made)
        a.ui.set_open(true);
        a.ui.set_fixed(160.0);
        let _ = a.render(&gpu);
        a.ui.set_fixed(-1.0);
        // closed and hidden: frames at 16 ms until the panel has no area, then frames in which its content changes
        a.ui.set_open(false);
        a.ui.set_shown(false);
        for f in 0..20 {
            clock.set(clock.get() + 16);
            if f == 16 {
                a.ui.set_word("second".into());
                a.ui.set_tone(slint::Color::from_rgb_u8(0x20, 0x60, 0xff));
            }
            let _ = hidden();
            let _ = a.render(&gpu);
            let (skipped, empty) = hidden();
            if f >= 14 && (a.ui.get_panel_h() != 0.0 || skipped < 2 || empty != 0) {
                fails.push(format!("{scale}x, closed frame {f}: height {}, {skipped} clips skipped, {empty} paths for no area", a.ui.get_panel_h()));
            }
        }
        // shown again and opening at 16 ms: its first frame with area, and each frame once it has settled (the
        // height at 160 px on the frame before too), equal a fresh window drawn straight at that frame's height
        a.ui.set_shown(true);
        a.ui.set_open(true);
        let (mut opened, mut settled) = (false, 0);
        for f in 0..20 {
            clock.set(clock.get() + 16);
            let pa = a.render(&gpu);
            let h = a.ui.get_panel_h();
            let b = inst(&gpu, scale, SceneOpening::new);
            b.ui.set_word("second".into());
            b.ui.set_tone(slint::Color::from_rgb_u8(0x20, 0x60, 0xff));
            b.ui.set_fixed(h);
            let pb = b.render(&gpu);
            let checked = f == 0 || opened;
            if checked && pa != pb {
                let w = a.target.size().width as usize;
                let (mut n, mut bx) = (0, [usize::MAX, usize::MAX, 0, 0]);
                for (i, (x, y)) in pa.chunks(4).zip(pb.chunks(4)).enumerate() {
                    if x != y {
                        n += 1;
                        let (px, py) = (i % w, i / w);
                        bx = [bx[0].min(px), bx[1].min(py), bx[2].max(px), bx[3].max(py)];
                    }
                }
                fails.push(format!("{scale}x, opening frame {f} (height {h}): {n} pixels differ from a fresh window, in x {}..{} y {}..{}", bx[0], bx[2], bx[1], bx[3]));
            }
            if opened {
                settled += 1;
            }
            opened |= h >= 160.0;
        }
        if settled < 3 {
            fails.push(format!("{scale}x: the panel did not settle at its full height ({settled} frames)"));
        }
    }
    let _ = hidden();
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A folder's new badge sheet is drawn during the main window's BeforeRendering.
/// Falsifier: an ordinary texture renderer overwrites that window's backdrop metadata.
#[test]
fn badge_texture_keeps_the_main_frame_metadata() {
    if !hw_child::run_here(module_path!(), "badge_texture_keeps_the_main_frame_metadata") {
        return;
    }
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    for gpu in adapters() {
        let main = inst(&gpu, 1., SceneBasic::new);
        let badge = inst(&gpu, 1., SceneBasic::new);
        main.adapter.renderer.set_practice_frame_note(); // stand in for the native surface's frame note
        let badge_target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("generated badge"),
            size: wgpu::Extent3d { width: 64, height: 32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let calls = Rc::new(Cell::new(0));
        let seen = calls.clone();
        let main_format = main.target.format();
        main.ui.window().set_rendering_notifier(move |state, _| {
            if matches!(state, slint::RenderingState::BeforeRendering) {
                let frame = || (backdrop::frame_readable(), backdrop::frame_format());
                assert_eq!(frame(), (true, Some(main_format)));
                badge.adapter.renderer.render_to_texture(&badge_target).expect("badge");
                assert_eq!(frame(), (true, Some(main_format)));
                seen.set(seen.get() + 1);
            }
        }).unwrap();
        main.adapter.renderer.render_to_texture(&main.target).expect("main");
        assert_eq!(calls.get(), 1);
    }
}

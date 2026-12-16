//! ZOOMFIX (27 November 2026): the textures layers let go, kept by exact size for the next layer of that size
//! (`vendor/i-slint-renderer-femtovg/layer_pool.rs`), on a real GPU, headless.
//!
//! The Review jump list's zoom changes its entries' sizes in every frame; each entry's photo stands in a clip with a
//! radius, which Slint draws through a layer, so every frame made and deleted textures for every entry the zoom
//! touched: about a quarter of the interface thread's time at 4K (the profile of 27 November 2026,
//! agent_scratch/jumpzoom/PROGRESS-ZOOMFIX.md). A column of clipped, rounded entries zoomed the same way stands in
//! here. Two windows play the same frames, one with the pool and one in upstream's way (`set_layer_pool(false)`):
//! - every frame is the same, byte for byte (nothing drawn changes);
//! - once a size has been seen, a layer of that size takes the kept texture: the second pass of the same sweep makes
//!   at most one texture in a hundred of upstream's (1 against 956 on 27 November 2026; a size used only at the turn
//!   of the sweep can have gone in the second since it was last needed);
//! - what is kept goes once it has not been taken for a second, at most two a frame, until nothing is kept.
//!
//! And ZOOMFIX part 2: a texture a frame lets go is destroyed on a thread of the device's own, never on the thread that
//! draws (`vendor/wgpu-hal`, `vulkan/falcon_reap.rs` and `dx12/falcon_reap.rs`): with the pool off, every frame of the
//! zoom lets textures go, and none is destroyed on the drawing thread.
//!
//! A process of its own, because it installs its own Slint platform.

#[path = "../../crates/test-support/hw_child.rs"]
mod hw_child;

use std::cell::Cell;
use std::rc::{Rc, Weak};

use i_slint_renderer_femtovg::{layer_textures, reset_layer_textures, set_layer_pool};
use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

slint::slint! {
    // The jump list's zoom: the entry under `hp` at 1.8x, its neighbours less, back to 1x at 2.5 entries. Each entry is
    // a clip with a radius (a layer), its content inset so the layer's texture keeps transparent texels around it.
    export component ZoomColumn inherits Window {
        in property <float> hp: -10;
        background: #182028;
        for j in 24: Rectangle {
            property <float> s: 1 + 0.8 * max(0, 1 - abs(j - root.hp) / 2.5);
            width: 40px * self.s;
            height: 27px * self.s;
            x: 120px - self.width / 2;
            y: 12px + j * 15.5px - self.height / 2 + 13px;
            border-radius: 4px;
            clip: true;
            Rectangle {
                x: 2px; y: 2px; width: parent.width - 6px; height: parent.height - 6px;
                border-radius: 3px;
                background: @linear-gradient(135deg, hsv(j * 15deg, 0.7, 0.9) 0%, #ffffff 60%, hsv(j * 15deg + 90deg, 0.8, 0.5) 100%);
            }
            Text { x: 4px; y: 3px; text: j; font-size: 9px * parent.s; color: #000000; }
        }
    }
}

const LOGICAL: (u32, u32) = (240, 400);

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    instance: wgpu::Instance,
}

fn gpu_for(backends: wgpu::Backends) -> Option<Gpu> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()?;
    Some(Gpu { device, queue, instance })
}

fn read_rgba(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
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

struct Headless {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    size: Cell<slint::PhysicalSize>,
}

impl WindowAdapter for Headless {
    fn request_redraw(&self) {}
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
    static NEXT: std::cell::RefCell<Option<Rc<Headless>>> = const { std::cell::RefCell::new(None) };
}

/// The rows' own clock for Slint (ms), so nothing animates by itself between frames.
struct Clocked(Rc<Cell<u64>>);
impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(NEXT.with(|n| n.borrow_mut().take()).expect("a prepared window adapter"))
    }
    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.0.get())
    }
}

struct Inst {
    ui: ZoomColumn,
    adapter: Rc<Headless>,
    target: wgpu::Texture,
}

fn inst(gpu: &Gpu, scale: f32) -> Inst {
    let (w, h) = ((LOGICAL.0 as f32 * scale).round() as u32, (LOGICAL.1 as f32 * scale).round() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(w, h)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = ZoomColumn::new().expect("component");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(LOGICAL.0 as f32, LOGICAL.1 as f32) });
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Inst { ui, adapter, target }
}

impl Inst {
    /// One frame, with the pool on or off (upstream's way); the picture and the textures made for layers in it.
    fn frame(&self, gpu: &Gpu, pool: bool) -> (Vec<u8>, u64) {
        set_layer_pool(pool);
        let before = layer_textures().created;
        slint::platform::update_timers_and_animations();
        self.adapter.renderer.render_to_texture(&self.target).expect("render");
        let made = layer_textures().created - before;
        set_layer_pool(true);
        (read_rgba(gpu, &self.target), made)
    }
}

/// The sweep: the pointer down the column and back, a quarter entry a frame (so each entry passes through the sizes its
/// neighbour had four frames before), from above the first entry to below the last.
fn sweep() -> Vec<f32> {
    let down: Vec<f32> = (0..=112).map(|k| -2.0 + k as f32 * 0.25).collect();
    down.iter().copied().chain(down.iter().rev().copied()).collect()
}

/// The layers of a zooming column, with the pool and in upstream's way, frame by frame.
/// FALSIFIERS: the pool off in both windows (`set_layer_pool(false)` in `frame` whatever `pool` says) fails "the
/// second pass made N textures"; `render_into_layer` not clearing a texture before drawing into it fails "frame N: P
/// pixels differ" (a kept texture's old picture shows in the entry's margins); the pool's `begin_frame` doing nothing
/// fails "after a second and N frames: M textures still kept".
#[test]
fn a_zooming_layer_takes_a_kept_texture_of_its_size_and_draws_the_same() {
    if !hw_child::run_here(module_path!(), "a_zooming_layer_takes_a_kept_texture_of_its_size_and_draws_the_same") {
        return;
    }
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(Clocked(clock.clone()))).expect("platform");
    let Some(gpu) = gpu_for(wgpu::Backends::DX12).or_else(|| gpu_for(wgpu::Backends::VULKAN)) else {
        eprintln!("No adapter; skipped");
        return;
    };
    let mut fails: Vec<String> = Vec::new();
    for scale in [1.0f32, 1.5] {
        let a = inst(&gpu, scale); // the pool
        let b = inst(&gpu, scale); // upstream's way
        let (mut made_a, mut made_b) = ([0u64; 2], [0u64; 2]);
        for pass in 0..2 {
            for (f, hp) in sweep().into_iter().enumerate() {
                clock.set(clock.get() + 8);
                a.ui.set_hp(hp);
                b.ui.set_hp(hp);
                let (pa, na) = a.frame(&gpu, true);
                let (pb, nb) = b.frame(&gpu, false);
                made_a[pass] += na;
                made_b[pass] += nb;
                if pa != pb && fails.len() < 12 {
                    let n = pa.chunks(4).zip(pb.chunks(4)).filter(|(x, y)| x != y).count();
                    fails.push(format!("{scale}x, pass {pass} frame {f} (hp {hp}): {n} pixels differ from upstream's way"));
                }
            }
        }
        if made_b[1] == 0 {
            fails.push(format!("{scale}x: upstream's way made no texture in the second pass: the sweep changed no layer's size"));
        }
        // A size the sweep uses only at its turn is last needed more than a second before the next pass reaches it, so
        // it may have gone (the pool keeps a texture for a second): a few, never the zoom's every frame.
        if made_a[1] * 100 > made_b[1] {
            fails.push(format!("{scale}x: the second pass made {} textures with the pool (upstream's way: {})", made_a[1], made_b[1]));
        }
        eprintln!("{scale}x: textures made, first pass {} (upstream {}), second pass {} (upstream {})", made_a[0], made_b[0], made_a[1], made_b[1]);
        // at rest: a second later, each frame lets go of at most two of what is kept, the oldest first, until none is
        let kept = layer_textures().kept;
        if kept == 0 {
            fails.push(format!("{scale}x: nothing kept after the sweep"));
        }
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut frames = 0;
        while layer_textures().kept > 0 && frames <= kept {
            let before = layer_textures().deleted;
            clock.set(clock.get() + 8);
            let _ = a.frame(&gpu, true);
            let gone = layer_textures().deleted - before;
            if gone > 2 {
                fails.push(format!("{scale}x: one frame let {gone} kept textures go (at most 2)"));
            }
            frames += 1;
        }
        let left = layer_textures().kept;
        if left != 0 {
            fails.push(format!("{scale}x: after a second and {frames} frames: {left} textures still kept (of {kept})"));
        }
        drop(a);
        drop(b);
        reset_layer_textures();
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Which backend's reaper counts (`wgpu_hal::<backend>::falcon_reap`): (destroyed in place on this thread, reaped).
/// Windows only: the reaper is in the Vulkan and DX12 backends (the Mac's Metal backend is upstream's).
#[cfg(windows)]
fn reaper_counts(backend: wgpu::Backends) -> (u64, u64) {
    if backend == wgpu::Backends::VULKAN {
        (wgpu_hal::vulkan::falcon_reap::destroyed_in_place_on_this_thread(), wgpu_hal::vulkan::falcon_reap::reaped())
    } else {
        (wgpu_hal::dx12::falcon_reap::destroyed_in_place_on_this_thread(), wgpu_hal::dx12::falcon_reap::reaped())
    }
}

/// ZOOMFIX part 2 (27 November 2026). The owner: "what the user is currently interacting always comes first". In every
/// long frame while photos loaded, the interface thread sat in the graphics kernel's free of a texture it had let go
/// (the diagnosis of 27 November 2026, REPORT-JUMPZOOM); the kernel makes that free wait while it is busy with uploads.
/// With the layer pool off, each frame of the zoom lets go of layer textures (upstream's way); on Vulkan and on DX12
/// none of them is destroyed on the thread that draws, and the device's reaper destroys them.
/// FALSIFIER: `destroy_texture` in place (the reaper never handed anything: `reap` answering `Err`) fails "N textures
/// destroyed on the drawing thread".
#[cfg(windows)]
#[test]
fn a_texture_a_frame_lets_go_is_not_destroyed_on_the_drawing_thread() {
    if !hw_child::run_here(module_path!(), "a_texture_a_frame_lets_go_is_not_destroyed_on_the_drawing_thread") {
        return;
    }
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(Clocked(clock.clone()))).expect("platform");
    let mut fails: Vec<String> = Vec::new();
    let mut ran = 0;
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
        let Some(gpu) = gpu_for(backend) else {
            eprintln!("{backend:?}: no adapter; skipped");
            continue;
        };
        ran += 1;
        let a = inst(&gpu, 1.5);
        let (in_place0, reaped0) = reaper_counts(backend);
        let made0 = layer_textures().created;
        for hp in sweep() {
            clock.set(clock.get() + 8);
            a.ui.set_hp(hp);
            let _ = a.frame(&gpu, false);
        }
        drop(a);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        // the reaper destroys on its own thread: give it a moment to have done so
        let (mut in_place, mut reaped) = reaper_counts(backend);
        for _ in 0..100 {
            if reaped > reaped0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            (in_place, reaped) = reaper_counts(backend);
        }
        let made = layer_textures().created - made0;
        eprintln!("{backend:?}: {made} layer textures made; destroyed by the reaper {}, on the drawing thread {}", reaped - reaped0, in_place - in_place0);
        if made == 0 {
            fails.push(format!("{backend:?}: the sweep made no layer texture: nothing was let go"));
        }
        if in_place != in_place0 {
            fails.push(format!("{backend:?}: {} textures destroyed on the drawing thread", in_place - in_place0));
        }
        if reaped == reaped0 {
            fails.push(format!("{backend:?}: the reaper destroyed nothing"));
        }
    }
    if ran == 0 {
        eprintln!("No adapter; skipped");
    }
    assert!(fails.is_empty(), "{}", fails.join("
"));
}

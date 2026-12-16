//! A Slint window drawn OFFSCREEN by Falcon's patched FemtoVG renderer on a real GPU, headless: the device, the window
//! adapter, the rows' own clock and the read-back, for a renderer row's file (`#[path = "headless.rs"] mod headless;`).
//! `shared_pictures.rs` and `shadow_masks.rs` use it; `layer_pool.rs` and `backdrop.rs` (older) carry their own copies
//! of these parts.
//!
//! A file that uses it is a process of its own (it installs its own Slint platform, once: [`platform`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub instance: wgpu::Instance,
}

/// A device of the first adapter of `backends`, with the app's limits; None without such an adapter.
pub fn gpu_for(backends: wgpu::Backends) -> Option<Gpu> {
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

/// The texture's pixels, RGBA, row after row.
pub fn read_rgba(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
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

pub struct Headless {
    window: slint::Window,
    pub renderer: FemtoVGWGPURenderer,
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
    static NEXT: RefCell<Option<Rc<Headless>>> = const { RefCell::new(None) };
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

/// Installs the platform (once a process) and returns its clock, in ms.
pub fn platform() -> Rc<Cell<u64>> {
    let clock = Rc::new(Cell::new(0));
    slint::platform::set_platform(Box::new(Clocked(clock.clone()))).expect("platform");
    clock
}

/// A component in its own offscreen window.
pub struct Inst<C> {
    pub ui: C,
    pub adapter: Rc<Headless>,
    pub target: wgpu::Texture,
}

/// `make`'s component in a window of `logical` px at `scale`, shown.
pub fn inst<C: ComponentHandle>(gpu: &Gpu, logical: (u32, u32), scale: f32, make: impl FnOnce() -> C) -> Inst<C> {
    let (w, h) = ((logical.0 as f32 * scale).round() as u32, (logical.1 as f32 * scale).round() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(w, h)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = make();
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(logical.0 as f32, logical.1 as f32) });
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

/// What [`Inst::frame_with`] calls inside the frame: it is handed a function that draws a picture directly.
pub type InFrame<'a> = dyn Fn(&mut dyn FnMut(slint::Image)) + 'a;

impl<C> Inst<C> {
    /// One frame, and its picture.
    pub fn frame(&self, gpu: &Gpu) -> Vec<u8> {
        slint::platform::update_timers_and_animations();
        self.adapter.renderer.render_to_texture(&self.target).expect("render");
        read_rgba(gpu, &self.target)
    }

    /// One frame as [`Inst::frame`], with `in_frame` called between the frame's item walk and its flush (where a
    /// rendering callback of the windowing backend runs); it is handed a function that draws a picture directly.
    pub fn frame_with(&self, gpu: &Gpu, in_frame: &InFrame<'_>) -> Vec<u8> {
        slint::platform::update_timers_and_animations();
        self.adapter.renderer.render_to_texture_with(&self.target, in_frame).expect("render");
        read_rgba(gpu, &self.target)
    }
}

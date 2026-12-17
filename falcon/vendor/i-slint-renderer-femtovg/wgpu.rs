// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore readback Texel unpadded
use std::{cell::RefCell, pin::Pin, rc::Rc};

use i_slint_core::platform::PlatformError;
use i_slint_core::renderer::RendererSealed;
use i_slint_core::{api::PhysicalSize as PhysicalWindowSize, graphics::RequestedGraphicsAPI};

use i_slint_core::renderer::DrawOutcome;

use crate::{BeginRendering, FemtoVGRenderer, GraphicsBackend, WindowSurface};

use wgpu_29 as wgpu;

// Falcon patch (18 December 2026): the Windows Vulkan presentation target can change
// independently of the device, canvas and its cached pictures.
#[cfg(windows)]
mod fullscreen;
#[cfg(windows)]
pub use fullscreen::{falcon_fullscreen_mode, FalconFullscreenWindow};

/// Windows asks for one queued frame. macOS keeps wgpu's default of two until one is tried there.
pub const fn default_frame_latency(is_macos: bool) -> u32 {
    if is_macos { 2 } else { 1 }
}

/// Shared by the application at startup and by each renderer surface.
pub const DEFAULT_FRAME_LATENCY: u32 = default_frame_latency(cfg!(target_os = "macos"));

// Falcon patch (FALCON-CHANGES.md, 18 November 2026): the frames' submits on this thread, counted for Falcon's glass
// log (a plain add beside each frame submit; the snapshot's read-back is not counted).
thread_local! {
    static SUBMITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn note_submit() {
    SUBMITS.with(|c| c.set(c.get() + 1));
}

/// Falcon patch: the frame submits this renderer made on the calling thread since it started.
pub fn submits() -> u64 {
    SUBMITS.with(|c| c.get())
}

pub struct WGPUBackend {
    instance: RefCell<Option<wgpu::Instance>>,
    device: RefCell<Option<wgpu::Device>>,
    queue: RefCell<Option<wgpu::Queue>>,
    surface_config: RefCell<Option<wgpu::SurfaceConfiguration>>,
    /// Falcon patch: whether the surface offers `COPY_SRC` (the backdrop hook's copy source).
    #[cfg(feature = "unstable-wgpu-29")]
    copy_src_offered: std::cell::Cell<bool>,
    // Falcon patch: only occupied between a refused frame and its retry.
    retry_frame: RefCell<Option<WGPUWindowSurface>>,
    surface: RefCell<Option<wgpu::Surface<'static>>>,
    // Falcon patch: only the per-window Windows backend can switch presentation targets.
    #[cfg(windows)]
    fullscreen: fullscreen::Presentation,
    snapshot_output: RefCell<Option<femtovg::renderer::WGPURenderOutput>>,
}

pub enum WGPUWindowSurface {
    /// Falcon patch: acquire without making a view; RenderingSetup installs the device handlers first.
    /// All flushes of this frame share the view made by its first render_output call.
    Surface(wgpu::SurfaceTexture, std::cell::OnceCell<femtovg::renderer::WGPURenderOutput>),
    Snapshot(femtovg::renderer::WGPURenderOutput),
}

impl WindowSurface<femtovg::renderer::WGPURenderer> for WGPUWindowSurface {
    fn render_output(&self) -> impl Into<femtovg::renderer::WGPURenderOutput> {
        match self {
            // Falcon patch: only the first user of this frame creates its view.
            WGPUWindowSurface::Surface(frame, output) => output
                .get_or_init(|| femtovg::renderer::WGPURenderOutput::from(&frame.texture))
                .clone(),
            WGPUWindowSurface::Snapshot(ro) => ro.clone(),
        }
    }
}

fn wgpu_take_snapshot_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    snapshot_slot: &RefCell<Option<femtovg::renderer::WGPURenderOutput>>,
    width: u32,
    height: u32,
    render: &dyn Fn() -> Result<(), i_slint_core::platform::PlatformError>,
) -> Result<
    i_slint_core::graphics::SharedPixelBuffer<i_slint_core::graphics::Rgba8Pixel>,
    i_slint_core::platform::PlatformError,
> {
    use i_slint_core::graphics::{Rgba8Pixel, SharedPixelBuffer};

    if width == 0 || height == 0 {
        return Err("take_snapshot: window size is zero".into());
    }

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("slint_take_snapshot_wgpu"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });

    *snapshot_slot.borrow_mut() = Some(femtovg::renderer::WGPURenderOutput {
        view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
        width,
        height,
        format: wgpu::TextureFormat::Rgba8Unorm,
    });

    let render_result = render();
    snapshot_slot.borrow_mut().take();
    render_result?;

    let unpadded_bytes_per_row = width * 4;
    let bytes_per_row = (unpadded_bytes_per_row + wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1)
        & !(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1);
    let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("slint_take_snapshot_wgpu_readback"),
        size: (bytes_per_row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback_buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    queue.submit(std::iter::once(encoder.finish()));

    #[cfg(target_arch = "wasm32")]
    {
        Err("take_snapshot is not supported by FemtoVG WGPU on wasm/WebGPU".into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let slice = readback_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("take_snapshot: device poll failed: {e}"))?;
        rx.recv()
            .map_err(|e| format!("take_snapshot: map_async callback was not delivered: {e}"))?
            .map_err(|e| format!("take_snapshot: map_async failed: {e}"))?;

        let mapped = slice.get_mapped_range();
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let dst = pixels.make_mut_bytes();
        for (row_idx, src_row) in mapped.chunks(bytes_per_row as usize).enumerate() {
            let row_bytes = unpadded_bytes_per_row as usize;
            let dst_start = row_idx * row_bytes;
            dst[dst_start..dst_start + row_bytes].copy_from_slice(&src_row[..row_bytes]);
        }
        drop(mapped);
        readback_buffer.unmap();

        Ok(pixels)
    }
}

impl GraphicsBackend for WGPUBackend {
    type Renderer = femtovg::renderer::WGPURenderer;
    type WindowSurface = WGPUWindowSurface;
    const NAME: &'static str = "WGPU";

    fn new_suspended() -> Self {
        Self {
            instance: Default::default(),
            device: Default::default(),
            queue: Default::default(),
            surface_config: Default::default(),
            #[cfg(feature = "unstable-wgpu-29")]
            copy_src_offered: Default::default(),
            // Falcon patch: no acquired image to retry at startup.
            retry_frame: Default::default(),
            surface: Default::default(),
            // Falcon patch: no window or second surface at startup.
            #[cfg(windows)]
            fullscreen: Default::default(),
            snapshot_output: Default::default(),
        }
    }

    fn clear_graphics_context(&self) {
        // Falcon patch: release any acquired image before tearing down its surface.
        self.retry_frame.borrow_mut().take();
        self.surface_config.borrow_mut().take();
        self.surface.borrow_mut().take();
        // Falcon patch: drop both surfaces before the child window, including mid-switch.
        #[cfg(windows)]
        self.fullscreen.reset(None);
        self.queue.borrow_mut().take();
        self.device.borrow_mut().take();
    }

    fn begin_surface_rendering(
        &self,
    ) -> Result<BeginRendering<Self::WindowSurface>, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(snapshot_output) = self.snapshot_output.borrow().clone() {
            return Ok(BeginRendering::Acquired(WGPUWindowSurface::Snapshot(snapshot_output)));
        }
        let surface = self.surface.borrow();
        let surface = surface.as_ref().unwrap();
        // Falcon patch: the swapchain carries `COPY_SRC` exactly while the backdrop hook wants it
        // (and the surface offers it); otherwise it is configured as upstream does. A change is
        // applied here, before this frame's texture is acquired.
        #[cfg(feature = "unstable-wgpu-29")]
        {
            let want = crate::backdrop::frame_copy_wanted() && self.copy_src_offered.get();
            let mut config = self.surface_config.borrow_mut();
            if let (Some(config), Some(device)) = (config.as_mut(), self.device.borrow().as_ref()) {
                if config.usage.contains(wgpu::TextureUsages::COPY_SRC) != want {
                    // Falcon patch: a held retry image must be released before reconfiguration.
                    self.retry_frame.borrow_mut().take();
                    config.usage.set(wgpu::TextureUsages::COPY_SRC, want);
                    surface.configure(device, config);
                }
            }
        }
        // Falcon patch: redraw a refused frame in its acquired image before presenting anything.
        if let Some(frame) = self.retry_frame.borrow_mut().take() {
            // Falcon patch: another window may have changed the thread's backdrop source.
            #[cfg(feature = "unstable-wgpu-29")]
            if let WGPUWindowSurface::Surface(held, _) = &frame {
                crate::backdrop::note_frame(held.texture.usage().contains(wgpu::TextureUsages::COPY_SRC), Some(held.texture.format()));
            }
            return Ok(BeginRendering::Acquired(frame));
        }
        // Falcon patch: each actual acquisition has its own wall-time sample.
        let frame = match crate::frame_trace::surface_call(crate::frame_trace::Call::Acquire, || surface.get_current_texture()) {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(BeginRendering::Skipped(DrawOutcome::Occluded));
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                return Ok(BeginRendering::Skipped(DrawOutcome::Timeout));
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("WGPU surface validation error in get_current_texture".into());
            }
            stale @ (wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Suboptimal(_)
            | wgpu::CurrentSurfaceTexture::Lost) => {
                // `Suboptimal` carries a live `SurfaceTexture`; matched with `_` it is not bound,
                // so the temporary returned by `get_current_texture()` keeps it alive for the
                // whole arm — i.e. across the `surface.configure()` below. wgpu forbids
                // reconfiguring a surface while an acquired surface texture is still alive and
                // panics with "`SurfaceOutput` must be dropped before a new `Surface` is made".
                // Drop it first. This is the common FIRST-frame status on Wayland, so without the
                // drop the renderer panics on startup. (`Outdated`/`Lost` carry nothing → no-op.)
                drop(stale);
                let mut device = self.device.borrow_mut();
                let device = device.as_mut().unwrap();
                surface.configure(device, self.surface_config.borrow().as_ref().unwrap());
                // Falcon patch: measure the actual acquisition after reconfiguration too.
                match crate::frame_trace::surface_call(crate::frame_trace::Call::Acquire, || surface.get_current_texture()) {
                    wgpu::CurrentSurfaceTexture::Success(t) => t,
                    _ => return Ok(BeginRendering::Skipped(DrawOutcome::Occluded)),
                }
            }
        };
        #[cfg(feature = "unstable-wgpu-29")]
        crate::backdrop::note_frame(
            frame.texture.usage().contains(wgpu::TextureUsages::COPY_SRC),
            Some(frame.texture.format()),
        );
        // Falcon patch: the first view belongs after RenderingSetup, even for a newly reset canvas.
        Ok(BeginRendering::Acquired(WGPUWindowSurface::Surface(frame, Default::default())))
    }

    // Falcon patch: each native or texture-backed window registers only its own renderer.
    #[cfg(feature = "unstable-wgpu-29")]
    fn register_timestamp_canvas(window: &Rc<dyn i_slint_core::window::WindowAdapter>, canvas: &crate::CanvasRc<Self::Renderer>) {
        crate::backdrop::register_timestamp_canvas(window, canvas);
    }

    // Falcon patch: pick up a refusal from any flush of this canvas, even if a later flush succeeded.
    fn take_buffer_refusal(canvas: &mut femtovg::Canvas<Self::Renderer>) -> bool {
        canvas.take_buffer_refusal()
    }

    fn submit_commands(&self, commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer) {
        note_submit(); // Falcon patch: counted (see `submits`)
        self.queue.borrow().as_ref().unwrap().submit(commands);
    }

    // Falcon patch: one submit per backdrop marker (lib.rs).
    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_with_backdrop(
        &self,
        commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer,
        extra: Option<wgpu::CommandBuffer>,
    ) {
        note_submit(); // Falcon patch: counted (see `submits`)
        self.queue.borrow().as_ref().unwrap().submit(commands.into_iter().chain(extra));
    }

    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_backdrop_only(&self, extra: wgpu::CommandBuffer) {
        note_submit(); // Falcon patch: counted (see `submits`)
        self.queue.borrow().as_ref().unwrap().submit([extra]);
    }

    // Falcon patch: keep the same unpresented image for a full redraw. Native Vulkan's
    // discard is a no-op; repeatedly abandoning acquired frames would exhaust its swapchain.
    fn retry_surface(&self, surface: Self::WindowSurface) {
        if let WGPUWindowSurface::Surface(..) = surface {
            *self.retry_frame.borrow_mut() = Some(surface);
        }
    }

    fn present_surface(
        &self,
        surface: Self::WindowSurface,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if let WGPUWindowSurface::Surface(st, output) = surface {
            drop(output); // Falcon patch (fewer passes): the frame's view goes before the frame is presented
            // Falcon patch: bracket the actual call, after AfterRendering, and report this window.
            crate::frame_trace::surface_call(crate::frame_trace::Call::Present, || st.present());
            // Falcon patch: only a real present completes a switch. A snapshot, skipped
            // draw or retained retry image must leave the previous picture in place.
            #[cfg(windows)]
            if let Some(previous) = self.fullscreen.previous.take() {
                self.finish_switch(*previous);
            }
        }
        Ok(())
    }

    #[cfg(feature = "unstable-wgpu-29")]
    fn with_graphics_api<R>(
        &self,
        callback: impl FnOnce(Option<i_slint_core::api::GraphicsAPI<'_>>) -> R,
    ) -> Result<R, i_slint_core::platform::PlatformError> {
        let instance = self.instance.borrow().clone();
        let device = self.device.borrow().clone();
        let queue = self.queue.borrow().clone();
        if let (Some(instance), Some(device), Some(queue)) = (instance, device, queue) {
            Ok(callback(Some(i_slint_core::graphics::create_graphics_api_wgpu_29(
                instance, device, queue,
            ))))
        } else {
            Ok(callback(None))
        }
    }

    #[cfg(not(feature = "unstable-wgpu-29"))]
    fn with_graphics_api<R>(
        &self,
        callback: impl FnOnce(Option<i_slint_core::api::GraphicsAPI<'_>>) -> R,
    ) -> Result<R, i_slint_core::platform::PlatformError> {
        Ok(callback(None))
    }

    fn take_snapshot_pixels(
        &self,
        _canvas: Option<crate::itemrenderer::CanvasRc<Self::Renderer>>,
        width: u32,
        height: u32,
        render: &dyn Fn() -> Result<(), i_slint_core::platform::PlatformError>,
    ) -> Option<
        Result<
            i_slint_core::graphics::SharedPixelBuffer<i_slint_core::graphics::Rgba8Pixel>,
            i_slint_core::platform::PlatformError,
        >,
    > {
        let device = self.device.borrow().clone()?;
        let queue = self.queue.borrow().clone()?;
        Some(wgpu_take_snapshot_pixels(
            &device,
            &queue,
            &self.snapshot_output,
            width,
            height,
            render,
        ))
    }

    // Falcon patch: the window's frame, when the swapchain was configured so it can be copied.
    #[cfg(feature = "unstable-wgpu-29")]
    fn backdrop_target(
        &self,
        surface: &Self::WindowSurface,
    ) -> Option<(wgpu::Device, wgpu::Queue, wgpu::Texture)> {
        let texture = match surface {
            WGPUWindowSurface::Surface(st, _) => st.texture.clone(),
            WGPUWindowSurface::Snapshot(ro) => ro.view.texture().clone(),
        };
        if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return None;
        }
        Some((self.device.borrow().clone()?, self.queue.borrow().clone()?, texture))
    }

    fn resize(
        &self,
        width: std::num::NonZeroU32,
        height: std::num::NonZeroU32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Falcon patch: match the child HWND before configuring its swapchain.
        #[cfg(windows)]
        self.resize_child(width.get(), height.get());
        // Try to get hold of the wgpu types, but if we receive the resize event while suspended, ignore it.
        let mut surface_config = self.surface_config.borrow_mut();
        let Some(surface_config) = surface_config.as_mut() else { return Ok(()) };
        let mut device = self.device.borrow_mut();
        let Some(device) = device.as_mut() else { return Ok(()) };
        let mut surface = self.surface.borrow_mut();
        let Some(surface) = surface.as_mut() else { return Ok(()) };

        // Prefer FIFO modes over possible Mailbox setting for frame pacing and better energy efficiency.
        surface_config.present_mode = wgpu::PresentMode::AutoVsync;
        surface_config.width = width.get();
        surface_config.height = height.get();

        // Falcon patch: release a held retry image at the old size before reconfiguring.
        self.retry_frame.borrow_mut().take();
        surface.configure(device, surface_config);
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the mode in force, for the glass log.
        #[cfg(feature = "unstable-wgpu-29")]
        crate::backdrop::note_present_mode(surface_config.present_mode, None);
        Ok(())
    }
}

impl FemtoVGRenderer<WGPUBackend> {
    pub fn set_surface(
        &self,
        surface_target: impl Into<i_slint_core::graphics::wgpu_29::SurfaceTarget>,
        size: PhysicalWindowSize,
        requested_graphics_api: Option<RequestedGraphicsAPI>,
        transparent: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Falcon patch: Slint's function, or its `Automatic` path with optional device features
        // (`backdrop::set_optional_device_features`).
        #[cfg(feature = "unstable-wgpu-29")]
        let (instance, adapter, device, queue, surface) =
            crate::backdrop::init_instance_adapter_device_queue_surface(
                surface_target.into(),
                requested_graphics_api,
                /* rendering artifacts :( */
                wgpu::Backends::GL,
            )?;
        #[cfg(not(feature = "unstable-wgpu-29"))]
        let (instance, adapter, device, queue, surface) =
            i_slint_core::graphics::wgpu_29::init_instance_adapter_device_queue_surface(
                surface_target,
                requested_graphics_api,
                /* rendering artifacts :( */
                wgpu::Backends::GL,
            )?;

        let mut surface_config =
            surface.get_default_config(&adapter, size.width, size.height).unwrap();

        let swapchain_capabilities = surface.get_capabilities(&adapter);
        let swapchain_format = swapchain_capabilities
            .formats
            .iter()
            .find(|f| {
                matches!(f, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm)
            })
            .copied()
            .unwrap_or_else(|| swapchain_capabilities.formats[0]);
        surface_config.format = swapchain_format;

        // Falcon patch: request the platform default or the test switch's choice. Resizes,
        // COPY_SRC changes and surface recovery all reconfigure from this same stored value.
        #[cfg(feature = "unstable-wgpu-29")]
        let frames = crate::backdrop::frame_latency();
        #[cfg(not(feature = "unstable-wgpu-29"))]
        let frames = DEFAULT_FRAME_LATENCY;
        surface_config.desired_maximum_frame_latency = frames;

        // Falcon patch: the backdrop hook may copy from the frame where the surface allows it, and
        // only while it asks to (`backdrop::set_frame_copy_wanted`); otherwise upstream's usage.
        #[cfg(feature = "unstable-wgpu-29")]
        {
            let offered = swapchain_capabilities.usages.contains(wgpu::TextureUsages::COPY_SRC);
            self.graphics_backend.copy_src_offered.set(offered);
            if offered && crate::backdrop::frame_copy_wanted() {
                surface_config.usage |= wgpu::TextureUsages::COPY_SRC;
            }
            crate::backdrop::note_frame(false, Some(swapchain_format));
        }

        // The default `Opaque` discards the scene's alpha; pick a translucent mode if offered.
        // Metal (CAMetalLayer) only offers `PostMultiplied`, so it must be a fallback.
        if transparent {
            use wgpu::CompositeAlphaMode::{PostMultiplied, PreMultiplied};
            let advertised = &swapchain_capabilities.alpha_modes;
            if let Some(mode) =
                [PreMultiplied, PostMultiplied].into_iter().find(|m| advertised.contains(m))
            {
                surface_config.alpha_mode = mode;
            }
        }

        surface.configure(&device, &surface_config);
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the mode in force, for the glass log.
        #[cfg(feature = "unstable-wgpu-29")]
        crate::backdrop::note_present_mode(surface_config.present_mode, Some(&swapchain_capabilities.present_modes));

        // Falcon patch: an acquired retry image belongs only to the old surface.
        self.graphics_backend.retry_frame.borrow_mut().take();
        *self.graphics_backend.instance.borrow_mut() = Some(instance.clone());
        *self.graphics_backend.device.borrow_mut() = Some(device.clone());
        *self.graphics_backend.queue.borrow_mut() = Some(queue.clone());
        *self.graphics_backend.surface_config.borrow_mut() = Some(surface_config);
        *self.graphics_backend.surface.borrow_mut() = Some(surface);
        // Falcon patch: save this adapter for capability checks on a later fullscreen request.
        #[cfg(windows)]
        self.graphics_backend.fullscreen.reset(Some(adapter));

        let wgpu_renderer = femtovg::renderer::WGPURenderer::new(device, queue);
        let femtovg_canvas = femtovg::Canvas::new_with_text_context(
            wgpu_renderer,
            crate::font_cache::FONT_CACHE.with(|cache| cache.borrow().text_context.clone()),
        )
        .unwrap();

        let canvas = Rc::new(RefCell::new(femtovg_canvas));
        self.reset_canvas(canvas);
        Ok(())
    }
}

struct TextureWindowSurface {
    render_output: femtovg::renderer::WGPURenderOutput,
}

impl WindowSurface<femtovg::renderer::WGPURenderer> for TextureWindowSurface {
    fn render_output(&self) -> impl Into<femtovg::renderer::WGPURenderOutput> {
        self.render_output.clone()
    }
}

type PracticeSubmit = fn(&wgpu::Queue, [Option<wgpu::CommandBuffer>; 2]);

thread_local! {
    static PRACTICE_SUBMIT: std::cell::Cell<Option<PracticeSubmit>> = const { std::cell::Cell::new(None) };
}

/// Install a submission recorder only for this practice frame on the calling thread.
#[doc(hidden)]
pub fn with_practice_submit<T>(submit: PracticeSubmit, draw: impl FnOnce() -> T) -> T {
    struct Restore(Option<PracticeSubmit>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PRACTICE_SUBMIT.with(|hook| hook.set(self.0));
        }
    }
    let _restore = Restore(PRACTICE_SUBMIT.with(|hook| hook.replace(Some(submit))));
    draw()
}

/// Submit commands, giving the active practice recorder a chance to bracket this batch.
#[doc(hidden)]
#[inline]
pub fn submit_with_practice_hook(
    queue: &wgpu::Queue,
    commands: [Option<wgpu::CommandBuffer>; 2],
) {
    if let Some(submit) = PRACTICE_SUBMIT.with(std::cell::Cell::get) {
        submit(queue, commands);
    } else {
        queue.submit(commands.into_iter().flatten());
    }
}

struct WgpuTextureBackend {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    render_output: RefCell<Option<femtovg::renderer::WGPURenderOutput>>,
    first_submit: std::cell::Cell<Option<Option<std::time::Instant>>>,
    #[cfg(feature = "unstable-wgpu-29")]
    note_practice_frames: std::cell::Cell<bool>,
}

impl WgpuTextureBackend {
    fn submit(&self, commands: [Option<wgpu::CommandBuffer>; 2]) {
        note_submit(); // Falcon patch: counted (see `submits`)
        if self.first_submit.get() == Some(None) && commands.iter().any(Option::is_some) {
            self.first_submit.set(Some(Some(std::time::Instant::now())));
        }
        submit_with_practice_hook(&self.queue, commands);
    }
}

impl GraphicsBackend for WgpuTextureBackend {
    type Renderer = femtovg::renderer::WGPURenderer;
    type WindowSurface = TextureWindowSurface;
    const NAME: &'static str = "WGPU Texture";

    fn new_suspended() -> Self {
        panic!("Suspended backend not supported for WgpuTextureBackend (requires device/queue)");
    }

    fn clear_graphics_context(&self) {
        // Nothing to clear here, we don't own the device/queue/texture
    }

    fn begin_surface_rendering(
        &self,
    ) -> Result<BeginRendering<Self::WindowSurface>, Box<dyn std::error::Error + Send + Sync>> {
        let render_output =
            self.render_output.borrow().clone().ok_or("No texture set for rendering")?;
        #[cfg(feature = "unstable-wgpu-29")]
        if self.note_practice_frames.get() {
            let texture = render_output.view.texture();
            crate::backdrop::note_frame(
                texture.usage().contains(wgpu::TextureUsages::COPY_SRC),
                Some(texture.format()),
            );
        }
        Ok(BeginRendering::Acquired(TextureWindowSurface { render_output }))
    }

    // Falcon patch: each native or texture-backed window registers only its own renderer.
    #[cfg(feature = "unstable-wgpu-29")]
    fn register_timestamp_canvas(window: &Rc<dyn i_slint_core::window::WindowAdapter>, canvas: &crate::CanvasRc<Self::Renderer>) {
        crate::backdrop::register_timestamp_canvas(window, canvas);
    }

    // Falcon patch: pick up a refusal from any flush of this canvas, even if a later flush succeeded.
    fn take_buffer_refusal(canvas: &mut femtovg::Canvas<Self::Renderer>) -> bool {
        canvas.take_buffer_refusal()
    }

    fn submit_commands(&self, commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer) {
        self.submit([commands, None]);
    }

    fn present_surface(
        &self,
        _surface: Self::WindowSurface,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // No presentation needed - the caller owns the texture and handles presenting it
        Ok(())
    }

    #[cfg(feature = "unstable-wgpu-29")]
    fn with_graphics_api<R>(
        &self,
        callback: impl FnOnce(Option<i_slint_core::api::GraphicsAPI<'_>>) -> R,
    ) -> Result<R, i_slint_core::platform::PlatformError> {
        Ok(callback(Some(i_slint_core::graphics::create_graphics_api_wgpu_29(
            self.instance.clone(),
            self.device.clone(),
            self.queue.clone(),
        ))))
    }

    #[cfg(not(feature = "unstable-wgpu-29"))]
    fn with_graphics_api<R>(
        &self,
        callback: impl FnOnce(Option<i_slint_core::api::GraphicsAPI<'_>>) -> R,
    ) -> Result<R, i_slint_core::platform::PlatformError> {
        Ok(callback(None))
    }

    fn resize(
        &self,
        _width: std::num::NonZeroU32,
        _height: std::num::NonZeroU32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // No resize needed - texture size is determined by the texture passed to render_to_texture
        Ok(())
    }

    fn take_snapshot_pixels(
        &self,
        _canvas: Option<crate::itemrenderer::CanvasRc<Self::Renderer>>,
        width: u32,
        height: u32,
        render: &dyn Fn() -> Result<(), i_slint_core::platform::PlatformError>,
    ) -> Option<
        Result<
            i_slint_core::graphics::SharedPixelBuffer<i_slint_core::graphics::Rgba8Pixel>,
            i_slint_core::platform::PlatformError,
        >,
    > {
        Some(wgpu_take_snapshot_pixels(
            &self.device,
            &self.queue,
            &self.render_output,
            width,
            height,
            render,
        ))
    }

    // Falcon patch: the caller's texture, when it can be copied.
    #[cfg(feature = "unstable-wgpu-29")]
    fn backdrop_target(
        &self,
        surface: &Self::WindowSurface,
    ) -> Option<(wgpu::Device, wgpu::Queue, wgpu::Texture)> {
        let texture = surface.render_output.view.texture().clone();
        crate::backdrop::note_frame(
            texture.usage().contains(wgpu::TextureUsages::COPY_SRC),
            Some(texture.format()),
        );
        if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return None;
        }
        Some((self.device.clone(), self.queue.clone(), texture))
    }

    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_with_backdrop(
        &self,
        commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer,
        extra: Option<wgpu::CommandBuffer>,
    ) {
        self.submit([commands, extra]);
    }

    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_backdrop_only(&self, extra: wgpu::CommandBuffer) {
        self.submit([Some(extra), None]);
    }
}

/// Use the FemtoVG renderer with WGPU when implementing a custom Slint platform where you want the scene to be rendered
/// into a WGPU texture. The rendering is done using the [FemtoVG](https://github.com/femtovg/femtovg) library.
pub struct FemtoVGWGPURenderer(FemtoVGRenderer<WgpuTextureBackend>);

impl FemtoVGWGPURenderer {
    /// Creates a new FemtoVGWGPURenderer.
    ///
    /// The `instance`, `device` and `queue` are the WGPU resources used for rendering.
    /// These are also provided to [`Window::set_rendering_notifier()`](i_slint_core::api::Window::set_rendering_notifier) callbacks via [`GraphicsAPI::WGPU29`](i_slint_core::api::GraphicsAPI::WGPU29).
    pub fn new(
        instance: wgpu::Instance,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<Self, PlatformError> {
        let backend = WgpuTextureBackend {
            instance,
            device: device.clone(),
            queue: queue.clone(),
            render_output: RefCell::new(None),
            first_submit: Default::default(),
            #[cfg(feature = "unstable-wgpu-29")]
            note_practice_frames: Default::default(),
        };
        let renderer = FemtoVGRenderer::new_internal(backend);

        let wgpu_renderer = femtovg::renderer::WGPURenderer::new(device, queue);
        let femtovg_canvas = femtovg::Canvas::new_with_text_context(
            wgpu_renderer,
            crate::font_cache::FONT_CACHE.with(|cache| cache.borrow().text_context.clone()),
        )
        .map_err(|e| format!("Failed to create femtovg canvas: {:?}", e))?;

        let canvas = Rc::new(RefCell::new(femtovg_canvas));
        renderer.reset_canvas(canvas);
        Ok(Self(renderer))
    }

    /// Render the scene to the given texture view, with the specified size and format.
    pub fn render_to_texture_view(
        &self,
        texture_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<(), PlatformError> {
        *self.0.graphics_backend.render_output.borrow_mut() =
            Some(femtovg::renderer::WGPURenderOutput {
                view: texture_view.clone(),
                width,
                height,
                format,
            });
        let result = self.0.render();
        *self.0.graphics_backend.render_output.borrow_mut() = None;
        result
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026; for Falcon's renderer rows): `render_to_texture` with
    /// `in_frame` called where the winit backend's post-render callback is: after the frame's item walk and before
    /// its flush. `in_frame` is handed a function that draws a picture directly (`ItemRenderer::draw_image_direct`).
    #[doc(hidden)]
    pub fn render_to_texture_with(
        &self,
        texture: &wgpu::Texture,
        in_frame: &dyn Fn(&mut dyn FnMut(i_slint_core::graphics::Image)),
    ) -> Result<(), PlatformError> {
        let size = texture.size();
        *self.0.graphics_backend.render_output.borrow_mut() = Some(femtovg::renderer::WGPURenderOutput {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            width: size.width,
            height: size.height,
            format: texture.format(),
        });
        let window_size = self.0.window_adapter().map(|adapter| adapter.window().size());
        let result = window_size.and_then(|window_size| {
            self.0.internal_render_with_post_callback(
                0.,
                (0., 0.),
                window_size,
                Some(&|renderer: &mut dyn i_slint_core::item_rendering::ItemRenderer| {
                    in_frame(&mut |image| renderer.draw_image_direct(image))
                }),
            )
        });
        *self.0.graphics_backend.render_output.borrow_mut() = None;
        result.map(|_| ())
    }

    /// Publish the practice target's backdrop metadata for this renderer.
    #[doc(hidden)]
    #[cfg(feature = "unstable-wgpu-29")]
    pub fn set_practice_frame_note(&self) {
        self.0.graphics_backend.note_practice_frames.set(true);
    }

    /// Render a practice frame and return when its first real drawing submission started.
    #[doc(hidden)]
    pub fn render_to_texture_from_first_submit(
        &self,
        texture: &wgpu::Texture,
    ) -> Result<std::time::Instant, PlatformError> {
        let stamp = &self.0.graphics_backend.first_submit;
        stamp.set(Some(None));
        let result = self.render_to_texture(texture);
        let submitted = stamp.take().flatten();
        result?;
        submitted.ok_or_else(|| "the texture frame was not submitted".into())
    }

    /// Render the scene to the given texture.
    /// This is a convenience method that creates a texture view for the entire texture and calls `render_to_texture_view`.
    pub fn render_to_texture(&self, texture: &wgpu::Texture) -> Result<(), PlatformError> {
        let size = texture.size();
        self.render_to_texture_view(
            &texture.create_view(&wgpu::TextureViewDescriptor::default()),
            size.width,
            size.height,
            texture.format(),
        )
    }
}

#[doc(hidden)]
impl RendererSealed for FemtoVGWGPURenderer {
    fn text_size(
        &self,
        text_item: Pin<&dyn i_slint_core::item_rendering::RenderString>,
        item_rc: &i_slint_core::items::ItemRc,
        max_width: Option<i_slint_core::lengths::LogicalLength>,
        text_wrap: i_slint_core::items::TextWrap,
    ) -> i_slint_core::lengths::LogicalSize {
        self.0.text_size(text_item, item_rc, max_width, text_wrap)
    }

    fn char_size(
        &self,
        text_item: Pin<&dyn i_slint_core::item_rendering::HasFont>,
        item_rc: &i_slint_core::items::ItemRc,
        ch: char,
    ) -> i_slint_core::lengths::LogicalSize {
        self.0.char_size(text_item, item_rc, ch)
    }

    fn font_metrics(
        &self,
        font_request: i_slint_core::graphics::FontRequest,
    ) -> i_slint_core::items::FontMetrics {
        self.0.font_metrics(font_request)
    }

    fn text_input_byte_offset_for_position(
        &self,
        text_input: Pin<&i_slint_core::items::TextInput>,
        item_rc: &i_slint_core::items::ItemRc,
        pos: i_slint_core::lengths::LogicalPoint,
    ) -> usize {
        self.0.text_input_byte_offset_for_position(text_input, item_rc, pos)
    }

    fn text_input_cursor_rect_for_byte_offset(
        &self,
        text_input: Pin<&i_slint_core::items::TextInput>,
        item_rc: &i_slint_core::items::ItemRc,
        byte_offset: usize,
    ) -> i_slint_core::lengths::LogicalRect {
        self.0.text_input_cursor_rect_for_byte_offset(text_input, item_rc, byte_offset)
    }

    fn register_font_from_memory(
        &self,
        data: &'static [u8],
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.0.register_font_from_memory(data)
    }

    fn register_font_from_path(
        &self,
        path: &std::path::Path,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.0.register_font_from_path(path)
    }

    fn set_rendering_notifier(
        &self,
        callback: Box<dyn i_slint_core::api::RenderingNotifier>,
    ) -> Result<(), i_slint_core::api::SetRenderingNotifierError> {
        self.0.set_rendering_notifier(callback)
    }

    fn free_graphics_resources(
        &self,
        component: i_slint_core::item_tree::ItemTreeRef,
        items: &mut dyn Iterator<Item = Pin<i_slint_core::items::ItemRef<'_>>>,
    ) -> Result<(), PlatformError> {
        self.0.free_graphics_resources(component, items)
    }

    fn set_window_adapter(&self, window_adapter: &Rc<dyn i_slint_core::window::WindowAdapter>) {
        self.0.set_window_adapter(window_adapter)
    }

    fn window_adapter(&self) -> Option<Rc<dyn i_slint_core::window::WindowAdapter>> {
        RendererSealed::window_adapter(&self.0)
    }

    fn resize(&self, size: i_slint_core::api::PhysicalSize) -> Result<(), PlatformError> {
        self.0.resize(size)
    }

    fn take_snapshot(
        &self,
    ) -> Result<
        i_slint_core::graphics::SharedPixelBuffer<i_slint_core::graphics::Rgba8Pixel>,
        PlatformError,
    > {
        self.0.take_snapshot()
    }

    fn supports_transformations(&self) -> bool {
        self.0.supports_transformations()
    }
}

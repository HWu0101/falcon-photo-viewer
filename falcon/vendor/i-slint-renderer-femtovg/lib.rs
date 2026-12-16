// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

#![doc = include_str!("README.md")]
#![doc(html_logo_url = "https://slint.dev/logo/slint-logo-square-light.svg")]
#![cfg_attr(slint_nightly_test, feature(non_exhaustive_omitted_patterns_lint))]
#![cfg_attr(slint_nightly_test, warn(non_exhaustive_omitted_patterns))]

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::pin::Pin;
use std::rc::{Rc, Weak};

use i_slint_core::Brush;
use i_slint_core::api::{RenderingNotifier, RenderingState, SetRenderingNotifierError};
use i_slint_core::graphics::SharedPixelBuffer;
use i_slint_core::graphics::{BorderRadius, Rgba8Pixel};
use i_slint_core::graphics::{euclid, rendering_metrics_collector::RenderingMetricsCollector};
use i_slint_core::item_rendering::ItemRenderer;
use i_slint_core::item_tree::ItemTreeWeak;
use i_slint_core::items::{ItemRc, TextWrap};
use i_slint_core::lengths::{LogicalLength, LogicalPoint, LogicalRect, LogicalSize, PhysicalPx};
use i_slint_core::platform::PlatformError;
use i_slint_core::renderer::{DrawOutcome, RendererSealed};
use i_slint_core::textlayout::sharedparley;
use i_slint_core::window::{WindowAdapter, WindowInner};
use images::TextureImporter;

type PhysicalLength = euclid::Length<f32, PhysicalPx>;
type PhysicalRect = euclid::Rect<f32, PhysicalPx>;
type PhysicalSize = euclid::Size2D<f32, PhysicalPx>;
type PhysicalPoint = euclid::Point2D<f32, PhysicalPx>;
type PhysicalBorderRadius = BorderRadius<f32, PhysicalPx>;

use self::itemrenderer::CanvasRc;

/// Falcon (A10, R1, 16 November 2026): the tolerance femtovg flattens curves to (its control points' summed distance from
/// the chord, squared, against the chord's length squared). At `0.0025` a chord strays at most about 0.017 physical px
/// from a circle of radius 3 to 60 px (measured with femtovg's own subdivision); upstream's `0.25 / dpi` let it stray
/// 0.05 px on a 10 px radius and 0.1 px on a 20 px one, a wobble along every curve once its edge is one pixel wide.
const PATH_TESS_TOL: f32 = 0.0025;

// Falcon patch: the mid-frame backdrop hook (see backdrop.rs and FALCON-CHANGES.md).
#[cfg(feature = "unstable-wgpu-29")]
pub mod backdrop;
mod font_cache;
// Falcon (A10, R3, 16 November 2026): small solid paths drawn as masks, as letters are. See FALCON-CHANGES.md.
mod exact_paths;
pub use exact_paths::{exact_paths_stats, reset_exact_paths_stats, set_exact_paths, Stats as ExactPathsStats};
mod images;
mod itemrenderer;
// Falcon patch (27 November 2026, the Review jump list's zoom): the textures layers let go, kept by exact size for the
// next layer of that size. See layer_pool.rs and FALCON-CHANGES.md.
mod layer_pool;
pub use layer_pool::{layer_textures, reset_layer_textures, set_layer_pool, LayerTextures};
// Falcon patch (1 December 2026, the lag round): one texture per run-time picture, shared by every element that shows
// it and kept a while after the last let go. See picture_cache.rs and FALCON-CHANGES.md.
mod picture_cache;
pub use picture_cache::{
    kept_graphics_releases, pictures_created, pictures_created_bytes, pictures_kept_bytes, pictures_live_bytes,
    pictures_shared, pictures_twins, release_kept_graphics, set_picture_keep_bytes, set_picture_twin_check,
    set_shared_pictures, KEEP_BYTES as PICTURE_KEEP_BYTES,
};
// Falcon patch (1 December 2026, the lag round): a shadow's blurred shape is kept, so a shadow whose colour changes is
// coloured again instead of blurred again. See shadow_masks.rs and FALCON-CHANGES.md.
mod shadow_masks;
pub use shadow_masks::{set_shadow_masks, shadow_masks_kept_bytes, shadows_blurred, shadows_coloured};
// Falcon (A10, R5, 17 November 2026): layers drawn on whole real pixels. See FALCON-CHANGES.md.
pub use itemrenderer::{layer_stats, reset_layer_stats, set_aligned_layers, LayerStats};
#[cfg(feature = "opengl")]
pub mod opengl;
#[cfg(feature = "wgpu-29")]
pub mod wgpu;
#[cfg(feature = "wgpu-29")]
pub use wgpu::FemtoVGWGPURenderer;
// Falcon patch (18 November 2026, the lost-device fix): the vendored femtovg this renderer draws with, so Falcon's
// renderer rows (`native/platform-tests/backdrop.rs`) can drive its flushes directly. Not used by the app.
#[doc(hidden)]
pub use femtovg;

// Falcon patch: gated per-window frame demand and real surface-call wall times.
#[doc(hidden)]
pub mod frame_trace;

/// Falcon patch (22 November 2026, the title bar's frame cost; FALCON-CHANGES.md): two counts the item renderer keeps
/// on its thread, for Falcon's renderer rows: clips with no area whose children it skipped (an element with
/// `visible: false` stands in one), and clip paths it built for a rectangle with no area (a path and a bounds query
/// that clip nothing). Not used by the app.
#[doc(hidden)]
pub mod hidden_clips {
    use std::cell::Cell;

    thread_local! { static COUNTS: Cell<(u64, u64)> = const { Cell::new((0, 0)) }; }

    pub(crate) fn skipped() {
        COUNTS.with(|c| {
            let (s, e) = c.get();
            c.set((s + 1, e));
        });
    }

    pub(crate) fn empty_path() {
        COUNTS.with(|c| {
            let (s, e) = c.get();
            c.set((s, e + 1));
        });
    }

    /// (clips with no area skipped, clip paths built for no area) since the last call on this thread; both start again.
    pub fn take() -> (u64, u64) {
        COUNTS.with(|c| c.replace((0, 0)))
    }
}

/// Falcon patch (2 December 2026, WAKEFIX; FALCON-CHANGES.md): the application's work for a picture that must be in
/// that picture, run at the very start of each draw on this thread, before the surface is acquired and before Slint
/// makes the item tree and runs its pending `changed` handlers (`WindowInner::draw_contents`). What it writes is
/// therefore in the picture, including what a `changed` handler applies. It is given the window being drawn. Falcon
/// runs there the tick an input woke from rest. None (the start) calls nothing.
#[doc(hidden)]
pub mod before_draw {
    use std::cell::Cell;

    use i_slint_core::api::Window;

    thread_local! { static HOOK: Cell<Option<fn(&Window)>> = const { Cell::new(None) }; }

    /// The hook every draw on this thread runs first (None: nothing).
    pub fn set(hook: Option<fn(&Window)>) {
        HOOK.with(|h| h.set(hook));
    }

    pub(crate) fn run(window: &Window) {
        if let Some(hook) = HOOK.with(Cell::get) {
            hook(window);
        }
    }
}

pub trait WindowSurface<R: femtovg::Renderer> {
    fn render_output(&self) -> impl Into<R::RenderOutput>;
}

/// Result of [`GraphicsBackend::begin_surface_rendering`]. `Skipped` carries the reason,
/// which propagates to the caller so it can decide whether to re-arm a redraw.
pub enum BeginRendering<S> {
    Acquired(S),
    /// Always [`DrawOutcome::Occluded`] or [`DrawOutcome::Timeout`].
    Skipped(DrawOutcome),
}

pub trait GraphicsBackend {
    // Falcon patch: `'static`, so a window's keeps can be registered for `release_kept_graphics` (`picture_cache.rs`).
    type Renderer: femtovg::Renderer + TextureImporter + 'static;
    type WindowSurface: WindowSurface<Self::Renderer>;
    const NAME: &'static str;
    fn new_suspended() -> Self;
    fn clear_graphics_context(&self);
    fn begin_surface_rendering(
        &self,
    ) -> Result<BeginRendering<Self::WindowSurface>, Box<dyn std::error::Error + Send + Sync>>;
    fn submit_commands(&self, commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer);
    /// Falcon patch: associate a fresh WGPU canvas with its window before rendering setup and the first clear.
    #[cfg(feature = "unstable-wgpu-29")]
    fn register_timestamp_canvas(_window: &Rc<dyn WindowAdapter>, _canvas: &CanvasRc<Self::Renderer>) {}
    /// Falcon patch: take a WGPU buffer refusal from any flush of this canvas since its last frame.
    fn take_buffer_refusal(_canvas: &mut femtovg::Canvas<Self::Renderer>) -> bool {
        false
    }
    /// Falcon patch: offscreen targets have no acquired image to retain.
    fn retry_surface(&self, _surface: Self::WindowSurface) {}
    fn present_surface(
        &self,
        surface: Self::WindowSurface,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
    fn with_graphics_api<R>(
        &self,
        callback: impl FnOnce(Option<i_slint_core::api::GraphicsAPI<'_>>) -> R,
    ) -> Result<R, i_slint_core::platform::PlatformError>;
    /// This function is called by the renderers when the surface needs to be resized, typically
    /// in response to the windowing system notifying of a change in the window system.
    /// For most implementations this is a no-op, with the exception for wayland for example.
    fn resize(
        &self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Implement screenshot capture for this backend. The `canvas` is the FemtoVG canvas
    /// (available for GL backends to call `canvas.screenshot()`). The `render` closure triggers
    /// a full render pass, which WGPU-style implementations may redirect to an offscreen texture.
    /// Return `None` if this backend does not support `take_snapshot`.
    fn take_snapshot_pixels(
        &self,
        _canvas: Option<CanvasRc<Self::Renderer>>,
        _width: u32,
        _height: u32,
        _render: &dyn Fn() -> Result<(), PlatformError>,
    ) -> Option<Result<SharedPixelBuffer<Rgba8Pixel>, PlatformError>> {
        None
    }

    /// Falcon patch: the device, the queue and the texture behind the surface being rendered,
    /// for the backdrop hook. `None` (the default) means this backend cannot offer a readable
    /// frame, and markers are then drawn as ordinary images with no flush and no hook.
    #[cfg(feature = "unstable-wgpu-29")]
    fn backdrop_target(
        &self,
        _surface: &Self::WindowSurface,
    ) -> Option<(wgpu_29::Device, wgpu_29::Queue, wgpu_29::Texture)> {
        None
    }

    /// Falcon patch: submits a mid-frame flush together with the backdrop hook's commands, in one
    /// `queue.submit`. Only a backend that hands out a `backdrop_target` ever gets `extra`.
    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_with_backdrop(
        &self,
        commands: <Self::Renderer as femtovg::Renderer>::CommandBuffer,
        extra: Option<wgpu_29::CommandBuffer>,
    ) {
        drop(extra);
        self.submit_commands(commands);
    }

    /// Falcon patch: submits the backdrop hook's commands alone (the renderer did not need to flush).
    #[cfg(feature = "unstable-wgpu-29")]
    fn submit_backdrop_only(&self, extra: wgpu_29::CommandBuffer) {
        drop(extra);
    }
}

// Falcon patch: allow a transient buffer refusal one display tick to clear. A lasting refusal
// retries at most twice per second once the delay reaches its cap.
const FIRST_REFUSAL_WAIT_MS: u64 = 16;
const MAX_REFUSAL_WAIT_MS: u64 = 500;

/// Use the FemtoVG renderer when implementing a custom Slint platform where you deliver events to
/// Slint and want the scene to be rendered using OpenGL. The rendering is done using the [FemtoVG](https://github.com/femtovg/femtovg)
/// library.
pub struct FemtoVGRenderer<B: GraphicsBackend> {
    maybe_window_adapter: RefCell<Option<Weak<dyn WindowAdapter>>>,
    rendering_notifier: RefCell<Option<Box<dyn RenderingNotifier>>>,
    canvas: RefCell<Option<CanvasRc<B::Renderer>>>,
    graphics_cache: itemrenderer::ItemGraphicsCache<B::Renderer>,
    layer_cache: itemrenderer::LayerCache<B::Renderer>,
    // Falcon patch (27 November 2026): the textures layers let go, for the next layer of the same size (`layer_pool`).
    layer_pool: layer_pool::LayerPoolRc<B::Renderer>,
    texture_cache: RefCell<images::TextureCache<B::Renderer>>,
    // Falcon patch (1 December 2026): the run-time pictures on the card, shared and kept (`picture_cache`).
    picture_cache: picture_cache::PictureCacheRc<B::Renderer>,
    // Falcon patch (1 December 2026): the shadows' kept masks (`shadow_masks`).
    shadow_masks: shadow_masks::ShadowMasksRc<B::Renderer>,
    text_layout_cache: sharedparley::TextLayoutCache,
    /// Falcon (A10, R3): the masks of the small solid paths drawn on this renderer's canvas.
    exact_paths: RefCell<exact_paths::ExactPaths>,
    rendering_metrics_collector: RefCell<Option<Rc<RenderingMetricsCollector>>>,
    rendering_first_time: Cell<bool>,
    // Falcon patch: one cancellable wake per renderer. Zero delay denotes a healthy frame.
    refusal_wait_ms: Cell<u64>,
    refusal_timer: i_slint_core::timers::Timer,
    // Last field, so that it's dropped last and for example the OpenGL context exists and is current when destroying the FemtoVG canvas
    graphics_backend: B,
}

impl<B: GraphicsBackend> FemtoVGRenderer<B> {
    #[cfg(feature = "wgpu-29")]
    pub(crate) fn new_internal(graphics_backend: B) -> Self {
        Self {
            maybe_window_adapter: Default::default(),
            rendering_notifier: Default::default(),
            canvas: RefCell::new(None),
            graphics_cache: Default::default(),
            layer_cache: Default::default(),
            layer_pool: Default::default(),
            texture_cache: Default::default(),
            picture_cache: picture_cache::new_cache(),
            shadow_masks: shadow_masks::new_masks(),
            text_layout_cache: Default::default(),
            exact_paths: Default::default(),
            rendering_metrics_collector: Default::default(),
            rendering_first_time: Cell::new(true),
            // Falcon patch: no pending refusal at startup.
            refusal_wait_ms: Default::default(),
            refusal_timer: Default::default(),
            graphics_backend,
        }
    }

    /// Render the scene using OpenGL.
    pub fn render(&self) -> Result<(), i_slint_core::platform::PlatformError> {
        self.internal_render_with_post_callback(
            0.,
            (0., 0.),
            self.window_adapter()?.window().size(),
            None,
        )
        .map(|_| ())
    }

    fn internal_render_with_post_callback(
        &self,
        rotation_angle_degrees: f32,
        translation: (f32, f32),
        surface_size: i_slint_core::api::PhysicalSize,
        post_render_cb: Option<&dyn Fn(&mut dyn ItemRenderer)>,
    ) -> Result<DrawOutcome, i_slint_core::platform::PlatformError> {
        // Falcon patch: animation, input or resize may request frames while memory is short.
        // Leave the surface and caches alone until the retry timer wakes this window.
        if self.refusal_wait_ms.get() != 0 && self.refusal_timer.running() {
            return Ok(DrawOutcome::Success);
        }
        // Falcon patch (WAKEFIX): the application's work for this picture, before anything of it is prepared.
        before_draw::run(self.window_adapter()?.window());
        // Falcon patch: scope wall times to this adapter, including offscreen renders.
        let _frame_trace = frame_trace::render(|| frame_trace::key(self.window_adapter().expect("live renderer adapter").window()));
        let surface = match self.graphics_backend.begin_surface_rendering()? {
            BeginRendering::Acquired(s) => s,
            BeginRendering::Skipped(outcome) => return Ok(outcome),
        };

        if self.rendering_first_time.take() {
            // Falcon patch: a recreated canvas replaces this window's old timestamp target.
            #[cfg(feature = "unstable-wgpu-29")]
            if let Some(canvas) = self.canvas.borrow().as_ref() {
                B::register_timestamp_canvas(&self.window_adapter()?, canvas);
            }
            *self.rendering_metrics_collector.borrow_mut() = RenderingMetricsCollector::new(
                &format!("FemtoVG renderer with {} backend", B::NAME),
            );

            if let Some(callback) = self.rendering_notifier.borrow_mut().as_mut() {
                self.with_graphics_api(|api| {
                    callback.notify(RenderingState::RenderingSetup, &api)
                })?;
            }
        }

        let window_adapter = self.window_adapter()?;
        let window = window_adapter.window();
        let window_size = window.size();

        let Some((width, height)): Option<(NonZeroU32, NonZeroU32)> =
            window_size.width.try_into().ok().zip(window_size.height.try_into().ok())
        else {
            // Nothing to render
            return Ok(DrawOutcome::Success);
        };

        if self.canvas.borrow().is_none() {
            // Nothing to render
            return Ok(DrawOutcome::Success);
        }

        // Falcon patch: a skipped or zero-size render is not a drawn frame.
        frame_trace::drawn();
        let window_inner = WindowInner::from_pub(window);
        let scale = window_inner.scale_factor().ceil();

        window_inner
            .draw_contents(|components, post_render| -> Result<(), PlatformError> {
                // self.canvas is checked for being Some(...) at the beginning of this function
                let canvas = self.canvas.borrow().as_ref().unwrap().clone();

                let window_background_brush =
                    window_inner.window_item().map(|w| w.as_pin_ref().background());

                {
                    let mut femtovg_canvas = canvas.borrow_mut();
                    // We pass an integer that is greater than or equal to the scale factor as
                    // dpi / device pixel ratio as the anti-alias of femtovg needs that to draw text clearly.
                    // We need to care about that `ceil()` when calculating metrics.
                    femtovg_canvas.set_size(surface_size.width, surface_size.height, scale);
                    // Falcon (A10, R1, 16 November 2026): every coordinate reaches femtovg in physical pixels (the
                    // canvas is not scaled), so the shapes' anti-alias fringe is one physical pixel, not `1 / scale`
                    // (half a pixel at 125 to 200 %: hard steps on every curve), and curves are flattened finely enough
                    // that a chord strays less than 0.02 px from the arc (radii up to 60 px). At 100 % (`scale` 1) the
                    // fringe is one pixel already and nothing is changed, so 100 % draws as before, byte for byte. See
                    // FALCON-CHANGES.md.
                    if scale > 1.0 {
                        femtovg_canvas.set_path_antialias(1.0, PATH_TESS_TOL);
                    }

                    // Clear with window background if it is a solid color otherwise it will drawn as gradient
                    if let Some(Brush::SolidColor(clear_color)) = window_background_brush {
                        femtovg_canvas.clear_rect(
                            0,
                            0,
                            surface_size.width,
                            surface_size.height,
                            self::itemrenderer::to_femtovg_color(&clear_color),
                        );
                    }
                }

                {
                    let mut femtovg_canvas = canvas.borrow_mut();
                    femtovg_canvas.reset();
                    femtovg_canvas.rotate(rotation_angle_degrees.to_radians());
                    femtovg_canvas.translate(translation.0, translation.1);
                }

                if let Some(notifier_fn) = self.rendering_notifier.borrow_mut().as_mut() {
                    let mut femtovg_canvas = canvas.borrow_mut();
                    // For the BeforeRendering rendering notifier callback it's important that this happens *after* clearing
                    // the back buffer, in order to allow the callback to provide its own rendering of the background.
                    // femtovg's clear_rect() will merely schedule a clear call, so flush right away to make it immediate.

                    let commands = femtovg_canvas.flush_to_output(surface.render_output());
                    self.graphics_backend.submit_commands(commands);

                    femtovg_canvas.set_size(width.get(), height.get(), scale);
                    if scale > 1.0 {
                        femtovg_canvas.set_path_antialias(1.0, PATH_TESS_TOL); // Falcon (A10, R1): as above
                    }
                    drop(femtovg_canvas);

                    self.with_graphics_api(|api| {
                        notifier_fn.notify(RenderingState::BeforeRendering, &api)
                    })?;
                }

                self.graphics_cache.clear_cache_if_scale_factor_changed(window);
                self.layer_cache.clear_cache_if_scale_factor_changed(window);
                self.text_layout_cache.clear_cache_if_scale_factor_changed(window);

                // Falcon patch: what the item renderer calls when it reaches a backdrop marker.
                // `mid_target` hands out the frame (None: this frame cannot be read). `mid_submit`
                // flushes everything drawn so far in this frame (as the BeforeRendering notifier
                // does above) when asked, and submits it together with the hook's commands, in one
                // `queue.submit`. The flush is femtovg's PARTIAL one (Falcon's femtovg patch): the
                // frame's pipelines and gradient textures must not age in the middle of the frame.
                #[cfg(feature = "unstable-wgpu-29")]
                let mid_target = || self.graphics_backend.backdrop_target(&surface);
                #[cfg(feature = "unstable-wgpu-29")]
                // It returns the main-thread time of the flush and of the submit (µs), for the log.
                let mid_submit = |flush: bool, extra: Option<wgpu_29::CommandBuffer>| -> (f32, f32) {
                    if flush {
                        let t = crate::backdrop::marker_time();
                        let commands =
                            canvas.borrow_mut().flush_partial_to_output(surface.render_output());
                        let flushed = crate::backdrop::micros_since(t);
                        let t = crate::backdrop::marker_time();
                        self.graphics_backend.submit_with_backdrop(commands, extra);
                        (flushed, crate::backdrop::micros_since(t))
                    } else if let Some(extra) = extra {
                        let t = crate::backdrop::marker_time();
                        self.graphics_backend.submit_backdrop_only(extra);
                        (0., crate::backdrop::micros_since(t))
                    } else {
                        (0., 0.)
                    }
                };

                // Falcon (A10, R3): the pages retired in earlier frames are deleted, a new scale starts afresh.
                self.exact_paths.borrow_mut().begin_frame(&mut canvas.borrow_mut(), window_inner.scale_factor());
                // Falcon patch (27 November 2026): kept layer textures not taken for a second go (`layer_pool`).
                self.layer_pool.borrow_mut().begin_frame(std::time::Instant::now());
                // Falcon patch (1 December 2026): the shadows' masks of another scale factor go (`shadow_masks`).
                self.shadow_masks.borrow_mut().begin_frame(window_inner.scale_factor());
                // Falcon patch (1 December 2026): from here to this frame's flush `release_kept_graphics` only
                // notes that it was asked (`picture_cache::drawing`).
                let drawing = picture_cache::drawing();
                let mut item_renderer = self::itemrenderer::GLItemRenderer::new(
                    &canvas,
                    &self.graphics_cache,
                    &self.layer_cache,
                    &self.layer_pool,
                    &self.texture_cache,
                    &self.picture_cache,
                    &self.shadow_masks,
                    &self.text_layout_cache,
                    window,
                    width.get(),
                    height.get(),
                );
                #[cfg(feature = "unstable-wgpu-29")]
                item_renderer.set_mid_frame(&mid_target, &mid_submit);
                item_renderer.set_exact_paths(&self.exact_paths);

                if let Some(window_item_rc) = window_inner.window_item_rc() {
                    let window_item =
                        window_item_rc.downcast::<i_slint_core::items::WindowItem>().unwrap();
                    if let Brush::SolidColor(..) = window_item.as_pin_ref().background() {
                        // clear_rect is called earlier
                    } else {
                        // Draws the window background as gradient
                        item_renderer.draw_rectangle(
                            window_item.as_pin_ref(),
                            &window_item_rc,
                            i_slint_core::lengths::logical_size_from_api(
                                window.size().to_logical(window_inner.scale_factor()),
                            ),
                            &window_item.as_pin_ref().cached_rendering_data,
                        );
                    }
                }

                for (component, origin) in components {
                    if let Some(component) = ItemTreeWeak::upgrade(component) {
                        i_slint_core::item_rendering::render_component_items(
                            &component,
                            &mut item_renderer,
                            *origin,
                            &self.window_adapter()?,
                        );
                    }
                }

                // Falcon patch: the window's rounded corners as an erase (`backdrop::set_window_corner_erase`),
                // after every item and before the drag image, as the clip it replaces would have been.
                #[cfg(feature = "unstable-wgpu-29")]
                if let Some((radius, under)) = crate::backdrop::window_corner_erase() {
                    let (w, h) = (width.get() as f32, height.get() as f32);
                    crate::backdrop::draw_window_corner_erase(&mut canvas.borrow_mut(), w, h, radius, under);
                }

                post_render(&mut item_renderer);

                if let Some(cb) = post_render_cb.as_ref() {
                    cb(&mut item_renderer)
                }

                if let Some(collector) = &self.rendering_metrics_collector.borrow().as_ref() {
                    let metrics = item_renderer.metrics();
                    collector.measure_frame_rendered(&mut item_renderer, metrics);
                }

                let commands = canvas.borrow_mut().flush_to_output(surface.render_output());
                self.graphics_backend.submit_commands(commands);

                // Delete any images and layer images (and their FBOs) before making the context not current anymore, to
                // avoid GPU memory leaks.
                self.texture_cache.borrow_mut().drain();
                // Falcon patch (1 December 2026): the run-time pictures no element holds any more are kept from now,
                // within the keep's budget (`picture_cache`).
                self.picture_cache.borrow_mut().end_frame();
                drop(item_renderer);
                drawing.flushed();
                Ok(())
            })
            .unwrap_or(Ok(()))?;

        if let Some(callback) = self.rendering_notifier.borrow_mut().as_mut() {
            self.with_graphics_api(|api| callback.notify(RenderingState::AfterRendering, &api))?;
        }

        // Falcon patch: keep the previous window image if any flush ran out of buffer memory.
        // The item walk can have cached layers, tinted images or shadows whose drawing was
        // skipped. Rebuild those on the retry, after AfterRendering has finished this frame's work.
        let refused = self.canvas.borrow().as_ref()
            .is_some_and(|c| B::take_buffer_refusal(&mut c.borrow_mut()));
        if refused {
            self.graphics_cache.clear_all();
            self.layer_cache.clear_all();
            self.layer_pool.borrow_mut().release_all();
            // Falcon patch (1 December 2026): the run-time pictures go too, as upstream's went with their elements,
            // and the shadows' masks.
            self.picture_cache.borrow_mut().clear();
            self.shadow_masks.borrow_mut().clear();
            self.graphics_backend.retry_surface(surface);
            // Falcon patch: use a weak window reference so closing it also cancels the retry.
            let delay = (self.refusal_wait_ms.get() * 2).clamp(FIRST_REFUSAL_WAIT_MS, MAX_REFUSAL_WAIT_MS);
            self.refusal_wait_ms.set(delay);
            let adapter = Rc::downgrade(&window_adapter);
            self.refusal_timer.start(
                i_slint_core::timers::TimerMode::SingleShot,
                std::time::Duration::from_millis(delay),
                move || {
                    if let Some(adapter) = adapter.upgrade() {
                        // Falcon patch: the buffer-refusal retry is Falcon demand.
                        let _caller = frame_trace::caller(adapter.window(), frame_trace::Cause::Falcon);
                        adapter.window().request_redraw();
                    }
                },
            );
            return Ok(DrawOutcome::Success);
        }
        self.graphics_backend.present_surface(surface)?;
        #[cfg(feature = "unstable-wgpu-29")]
        backdrop::note_presented(); // Falcon patch (2 December 2026, first-use work): a picture reached the screen
        // Falcon patch: only a completed frame resets the delay.
        self.refusal_wait_ms.set(0);
        Ok(DrawOutcome::Success)
    }

    fn with_graphics_api(
        &self,
        callback: impl FnOnce(i_slint_core::api::GraphicsAPI<'_>),
    ) -> Result<(), PlatformError> {
        self.graphics_backend.with_graphics_api(|api| callback(api.unwrap()))
    }

    fn window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        self.maybe_window_adapter.borrow().as_ref().and_then(|w| w.upgrade()).ok_or_else(|| {
            "Renderer must be associated with component before use".to_string().into()
        })
    }

    #[cfg(any(feature = "wgpu-29", feature = "opengl"))]
    pub(crate) fn reset_canvas(&self, canvas: CanvasRc<B::Renderer>) {
        *self.canvas.borrow_mut() = canvas.into();
        self.exact_paths.borrow_mut().forget(); // Falcon (A10, R3): its images were the old canvas's
        self.picture_cache.borrow_mut().clear(); // Falcon patch (1 December 2026): and the run-time pictures' textures
        self.shadow_masks.borrow_mut().clear(); // and the shadows' masks
        self.rendering_first_time.set(true);
    }
}

#[doc(hidden)]
impl<B: GraphicsBackend> RendererSealed for FemtoVGRenderer<B> {
    fn text_size(
        &self,
        text_item: Pin<&dyn i_slint_core::item_rendering::RenderString>,
        item_rc: &ItemRc,
        max_width: Option<LogicalLength>,
        text_wrap: TextWrap,
    ) -> LogicalSize {
        sharedparley::text_size(
            self,
            text_item,
            item_rc,
            max_width,
            text_wrap,
            Some(&self.text_layout_cache),
        )
        .unwrap_or_default()
    }

    fn char_size(
        &self,
        text_item: Pin<&dyn i_slint_core::item_rendering::HasFont>,
        item_rc: &i_slint_core::item_tree::ItemRc,
        ch: char,
    ) -> LogicalSize {
        self.slint_context()
            .and_then(|ctx| {
                let mut font_ctx = ctx.font_context().borrow_mut();
                sharedparley::char_size(&mut font_ctx, text_item, item_rc, ch)
            })
            .unwrap_or_default()
    }

    fn font_metrics(
        &self,
        font_request: i_slint_core::graphics::FontRequest,
    ) -> i_slint_core::items::FontMetrics {
        self.slint_context()
            .map(|ctx| {
                let mut font_ctx = ctx.font_context().borrow_mut();
                sharedparley::font_metrics(&mut font_ctx, font_request)
            })
            .unwrap_or_default()
    }

    fn text_input_byte_offset_for_position(
        &self,
        text_input: Pin<&i_slint_core::items::TextInput>,
        item_rc: &i_slint_core::item_tree::ItemRc,
        pos: LogicalPoint,
    ) -> usize {
        sharedparley::text_input_byte_offset_for_position(self, text_input, item_rc, pos)
    }

    fn text_input_cursor_rect_for_byte_offset(
        &self,
        text_input: Pin<&i_slint_core::items::TextInput>,
        item_rc: &i_slint_core::item_tree::ItemRc,
        byte_offset: usize,
    ) -> LogicalRect {
        sharedparley::text_input_cursor_rect_for_byte_offset(self, text_input, item_rc, byte_offset)
    }

    fn register_font_from_memory(
        &self,
        data: &'static [u8],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = self.slint_context().ok_or("slint platform not initialized")?;
        ctx.font_context().borrow_mut().register_static_font(data);
        Ok(())
    }

    fn register_font_from_path(
        &self,
        path: &std::path::Path,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let requested_path = path.canonicalize().unwrap_or_else(|_| path.into());
        let contents = std::fs::read(requested_path)?;
        let ctx = self.slint_context().ok_or("slint platform not initialized")?;
        ctx.font_context().borrow_mut().collection.register_fonts(contents.into(), None);
        Ok(())
    }

    fn set_rendering_notifier(
        &self,
        callback: Box<dyn i_slint_core::api::RenderingNotifier>,
    ) -> Result<(), i_slint_core::api::SetRenderingNotifierError> {
        let mut notifier = self.rendering_notifier.borrow_mut();
        if notifier.replace(callback).is_some() {
            Err(SetRenderingNotifierError::AlreadySet)
        } else {
            Ok(())
        }
    }

    fn free_graphics_resources(
        &self,
        component: i_slint_core::item_tree::ItemTreeRef,
        _items: &mut dyn Iterator<Item = Pin<i_slint_core::items::ItemRef<'_>>>,
    ) -> Result<(), i_slint_core::platform::PlatformError> {
        self.text_layout_cache.component_destroyed(component);
        if !self.graphics_cache.is_empty() || !self.layer_cache.is_empty() {
            self.graphics_backend.with_graphics_api(|_| {
                self.graphics_cache.component_destroyed(component);
                self.layer_cache.component_destroyed(component);
            })?;
        }
        Ok(())
    }

    fn set_window_adapter(&self, window_adapter: &Rc<dyn WindowAdapter>) {
        *self.maybe_window_adapter.borrow_mut() = Some(Rc::downgrade(window_adapter));
        self.text_layout_cache.clear_all();
        self.graphics_backend
            .with_graphics_api(|_| {
                self.graphics_cache.clear_all();
                self.layer_cache.clear_all();
                self.layer_pool.borrow_mut().release_all();
                self.texture_cache.borrow_mut().clear();
                self.picture_cache.borrow_mut().clear(); // Falcon patch (1 December 2026)
                self.shadow_masks.borrow_mut().clear();
            })
            .ok();
    }

    fn window_adapter(&self) -> Option<Rc<dyn WindowAdapter>> {
        self.maybe_window_adapter
            .borrow()
            .as_ref()
            .and_then(|window_adapter| window_adapter.upgrade())
    }

    fn resize(&self, size: i_slint_core::api::PhysicalSize) -> Result<(), PlatformError> {
        if let Some((width, height)) = size.width.try_into().ok().zip(size.height.try_into().ok()) {
            self.graphics_backend.resize(width, height)?;
        };
        Ok(())
    }

    /// Returns an image buffer of what was rendered last.
    fn take_snapshot(&self) -> Result<SharedPixelBuffer<Rgba8Pixel>, PlatformError> {
        let size = self
            .maybe_window_adapter
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
            .map(|a| a.size())
            .unwrap_or_default();
        let canvas = self.canvas.borrow().as_ref().cloned();
        self.graphics_backend
            .take_snapshot_pixels(canvas, size.width, size.height, &|| self.render())
            .unwrap_or_else(|| Err("take_snapshot is not supported by this FemtoVG backend".into()))
    }

    fn supports_transformations(&self) -> bool {
        true
    }
}

impl<B: GraphicsBackend> Drop for FemtoVGRenderer<B> {
    fn drop(&mut self) {
        self.clear_graphics_context().ok();
    }
}

/// The purpose of this trait is to add internal API that's accessed from the winit/linuxkms backends, but not
/// public (as the trait isn't re-exported).
#[doc(hidden)]
pub trait FemtoVGRendererExt {
    fn new_suspended() -> Self;
    fn clear_graphics_context(&self) -> Result<(), i_slint_core::platform::PlatformError>;
    fn render_transformed_with_post_callback(
        &self,
        rotation_angle_degrees: f32,
        translation: (f32, f32),
        surface_size: i_slint_core::api::PhysicalSize,
        post_render_cb: Option<&dyn Fn(&mut dyn ItemRenderer)>,
    ) -> Result<DrawOutcome, i_slint_core::platform::PlatformError>;
}

/// The purpose of this trait is to add internal API specific to the OpenGL renderer that's accessed from the winit
/// backend. In this case, the ability to resume a suspended OpenGL renderer by providing a new context.
#[doc(hidden)]
#[cfg(feature = "opengl")]
pub trait FemtoVGOpenGLRendererExt {
    fn set_opengl_context(
        &self,
        #[cfg(not(target_arch = "wasm32"))] opengl_context: impl opengl::OpenGLInterface + 'static,
        #[cfg(target_arch = "wasm32")] html_canvas: web_sys::HtmlCanvasElement,
    ) -> Result<(), i_slint_core::platform::PlatformError>;
}

#[doc(hidden)]
impl<B: GraphicsBackend> FemtoVGRendererExt for FemtoVGRenderer<B> {
    /// Creates a new renderer in suspended state without OpenGL. Any attempts at rendering, etc. will produce an error,
    /// until [`Self::set_opengl_context()`] was called successfully.
    fn new_suspended() -> Self {
        Self {
            maybe_window_adapter: Default::default(),
            rendering_notifier: Default::default(),
            canvas: RefCell::new(None),
            graphics_cache: Default::default(),
            layer_cache: Default::default(),
            layer_pool: Default::default(),
            texture_cache: Default::default(),
            picture_cache: picture_cache::new_cache(),
            shadow_masks: shadow_masks::new_masks(),
            text_layout_cache: Default::default(),
            exact_paths: Default::default(),
            rendering_metrics_collector: Default::default(),
            rendering_first_time: Cell::new(true),
            // Falcon patch: no pending refusal at startup.
            refusal_wait_ms: Default::default(),
            refusal_timer: Default::default(),
            graphics_backend: B::new_suspended(),
        }
    }

    fn clear_graphics_context(&self) -> Result<(), i_slint_core::platform::PlatformError> {
        // Falcon patch: the pending wake and held surface belong to the old graphics context.
        self.refusal_timer.stop();
        self.refusal_wait_ms.set(0);
        // Ensure the context is current before the renderer is destroyed
        self.graphics_backend.with_graphics_api(|api| {
            // If we've rendered a frame before, then we need to invoke the RenderingTearDown notifier.
            if !self.rendering_first_time.get()
                && api.is_some()
                && let Some(callback) = self.rendering_notifier.borrow_mut().as_mut()
            {
                self.with_graphics_api(|api| {
                    callback.notify(RenderingState::RenderingTeardown, &api)
                })
                .ok();
            }

            self.graphics_cache.clear_all();
            self.layer_cache.clear_all();
            self.texture_cache.borrow_mut().clear();
            self.picture_cache.borrow_mut().clear(); // Falcon patch (1 December 2026)
            self.shadow_masks.borrow_mut().clear();
        })?;

        self.text_layout_cache.clear_all();
        self.exact_paths.borrow_mut().forget(); // Falcon (A10, R3): the canvas goes with them
        self.layer_pool.borrow_mut().forget(); // Falcon patch (27 November 2026): and the kept layer textures

        if let Some(canvas) = self.canvas.borrow_mut().take()
            && Rc::strong_count(&canvas) != 1
        {
            i_slint_core::debug_log!(
                "internal warning: there are canvas references left when destroying the window. OpenGL resources will be leaked."
            )
        }

        self.graphics_backend.clear_graphics_context();

        Ok(())
    }

    fn render_transformed_with_post_callback(
        &self,
        rotation_angle_degrees: f32,
        translation: (f32, f32),
        surface_size: i_slint_core::api::PhysicalSize,
        post_render_cb: Option<&dyn Fn(&mut dyn ItemRenderer)>,
    ) -> Result<DrawOutcome, i_slint_core::platform::PlatformError> {
        self.internal_render_with_post_callback(
            rotation_angle_degrees,
            translation,
            surface_size,
            post_render_cb,
        )
    }
}

#[cfg(feature = "opengl")]
impl FemtoVGOpenGLRendererExt for FemtoVGRenderer<opengl::OpenGLBackend> {
    fn set_opengl_context(
        &self,
        #[cfg(not(target_arch = "wasm32"))] opengl_context: impl opengl::OpenGLInterface + 'static,
        #[cfg(target_arch = "wasm32")] html_canvas: web_sys::HtmlCanvasElement,
    ) -> Result<(), i_slint_core::platform::PlatformError> {
        self.graphics_backend.set_opengl_context(
            self,
            #[cfg(not(target_arch = "wasm32"))]
            opengl_context,
            #[cfg(target_arch = "wasm32")]
            html_canvas,
        )
    }
}

#[cfg(feature = "opengl")]
pub type FemtoVGOpenGLRenderer = FemtoVGRenderer<opengl::OpenGLBackend>;

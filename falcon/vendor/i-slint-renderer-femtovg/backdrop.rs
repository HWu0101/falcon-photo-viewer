// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// Falcon patch (see FALCON-CHANGES.md): a mid-frame "backdrop" hook for the FemtoVG renderer on wgpu.
//
// A marker is an ordinary Slint `Image` whose source is a wgpu texture registered here. When the item
// renderer reaches such an image it asks the hook which part of the frame it will read, flushes what
// has been drawn so far (only when something drawn since the last flush lies in that part), lets the
// hook record its picture into the marker's own texture, submits both in ONE `queue.submit`, and goes
// on: the marker is then drawn as the ordinary image it is. A marker whose picture was not made in this
// frame is not drawn at all (never an old or another surface's picture). Nothing here runs while no marker is
// registered, and the swapchain is configured exactly as upstream does unless a copy is wanted.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use wgpu_29 as wgpu;

// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the glass log's every part): for the application's performance
// log, the count of this renderer's frame submits on the calling thread, and femtovg's optional source of timestamp
// writes for its render passes (`vendor/femtovg/FALCON-CHANGES.md`; none set: upstream's passes).
pub use crate::wgpu::submits;
pub use femtovg::renderer::{PassTimestampTarget, PassTimestamps};
// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): what each render pass drew (femtovg's
// `PassInfo`, told to the timestamp source when a pass ends), and why frames were asked for (`path_redraws`).
pub use crate::itemrenderer::path_redraws;
pub use femtovg::renderer::{PassInfo, PASS_KINDS};

// Falcon patch: associate windows with their live canvases at setup. Neither the window nor its
// graphics resources are kept alive by the lookup, which runs only when measurements start.
type WindowAdapter = dyn i_slint_core::window::WindowAdapter;
type TimestampCanvas = RefCell<femtovg::Canvas<femtovg::renderer::WGPURenderer>>;
type WindowCanvas = (std::rc::Weak<WindowAdapter>, std::rc::Weak<TimestampCanvas>);
thread_local! {
    static WINDOW_CANVASES: RefCell<Vec<WindowCanvas>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn register_timestamp_canvas(window: &std::rc::Rc<WindowAdapter>, canvas: &std::rc::Rc<TimestampCanvas>) {
    let window = std::rc::Rc::downgrade(window);
    WINDOW_CANVASES.with_borrow_mut(|windows| {
        windows.retain(|(w, c)| w.strong_count() != 0 && c.strong_count() != 0 && !w.ptr_eq(&window));
        windows.push((window, std::rc::Rc::downgrade(canvas)));
    });
}

/// Falcon patch: the measured window's own renderer, provided it is using the device of the query sets.
pub fn pass_timestamp_target(window: &i_slint_core::api::Window, device: &wgpu::Device) -> Option<PassTimestampTarget> {
    let window = i_slint_core::window::WindowInner::from_pub(window).window_adapter();
    let window = std::rc::Rc::downgrade(&window);
    WINDOW_CANVASES.with_borrow(|windows| {
        let (_, canvas) = windows.iter().find(|(w, _)| w.ptr_eq(&window))?;
        canvas.upgrade()?.borrow().pass_timestamp_target(device)
    })
}

/// Falcon patch (FALCON-CHANGES.md, 2 December 2026, first-use work): the pictures this process's femtovg renderers
/// have presented (`present_surface` returned). A picture whose buffers were refused is not counted: it is drawn again
/// later. The application starts its work done ahead only once a picture has reached the screen.
static PRESENTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn note_presented() {
    PRESENTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
/// The count of [`note_presented`] (one relaxed load).
pub fn presented_pictures() -> u64 {
    PRESENTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): a job that compiles the pipelines of `keys`
/// the window's renderer has not compiled yet, for the caller to run on a thread of its own
/// (`femtovg::Canvas::warm_pipelines`). None: the window has drawn no picture yet, nothing is left to compile, or an
/// earlier job has not finished.
pub fn warm_pipelines(window: &i_slint_core::api::Window, keys: &[femtovg::renderer::WarmKey]) -> Option<femtovg::renderer::WarmJob> {
    let window = i_slint_core::window::WindowInner::from_pub(window).window_adapter();
    let window = std::rc::Rc::downgrade(&window);
    WINDOW_CANVASES.with_borrow(|windows| {
        let (_, canvas) = windows.iter().find(|(w, _)| w.ptr_eq(&window))?;
        canvas.upgrade()?.try_borrow_mut().ok()?.warm_pipelines(keys)
    })
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the flushes with commands this process's wgpu
/// femtovg renderers have made: each creates one command encoder (the glass log counts the drawing thread's encoders
/// per frame with it). The counter femtovg keeps whatever the log says (`RenderCounts::flushes`).
pub fn ui_flushes() -> u64 {
    femtovg::renderer::WGPURenderer::render_counts().flushes
}

/// What the hook is told when the item renderer reaches a marker image.
pub struct BackdropRequest<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// The frame's render target. Everything Slint drew before the marker is in it once the renderer
    /// has flushed; when it did not flush, nothing drawn since the last flush lies in the region the
    /// hook said it reads (`BackdropHook::reads`).
    pub target: &'a wgpu::Texture,
    /// The marker image's own texture: the hook renders its result into it.
    pub marker: &'a wgpu::Texture,
    /// The marker item's rectangle (x, y, width, height) in device pixels of the CURRENT render
    /// target (the bounding box of the transformed item rectangle). The current render target is
    /// `target` unless `in_layer`.
    pub rect: [f32; 4],
    /// The clip in force at the marker, same space as `rect`.
    pub clip: [f32; 4],
    /// The marker item's origin in window device pixels by Slint's own item geometry
    /// (`ItemRc::map_to_window`; translations only).
    pub window_origin: [f32; 2],
    /// The image's `source-clip` rectangle in texels of `marker` (the whole texture when unset).
    pub source_clip: [i32; 4],
    /// The marker is being drawn into a Slint layer (a parent with opacity below 1 and several
    /// children, `cache-rendering-hint`, or a rounded clip), not straight into the frame. Slint caches
    /// layers, so a marker in one is not re-read when only the picture beneath it changes: a hook
    /// should refuse it (`reads` returns None) and report it.
    pub in_layer: bool,
    /// The opacity the marker will be drawn with.
    pub alpha: f32,
}

/// The glass's side of the hook.
pub trait BackdropHook {
    /// The part of the current render target (device px: x, y, width, height) this marker's picture
    /// is made from, or None to leave the marker alone in this frame: no flush, nothing recorded, and
    /// the image is drawn with whatever its texture holds (the caller can tell: `encode` was not called).
    fn reads(&mut self, request: &BackdropRequest<'_>) -> Option<[f32; 4]>;
    /// Records the marker's picture. The returned commands are submitted together with the
    /// renderer's own flush (one `queue.submit` per marker). Uniform writes through
    /// `queue.write_buffer` land before them.
    fn encode(&mut self, request: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer>;
}

/// One marker drawn in a frame, for the caller's performance log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkerStat {
    pub source_clip: [i32; 4],
    /// The renderer flushed what had been drawn so far before the hook ran.
    pub flushed: bool,
    pub in_layer: bool,
    /// The hook recorded commands (false: it declined, or there was nothing readable).
    pub encoded: bool,
    /// Main-thread time of the whole marker: the decision, the flush, the hook and the submit.
    pub micros: f32,
    /// The parts of `micros` (µs): the renderer's flush of what was drawn before the marker (femtovg
    /// encoding it: work the frame's final flush would otherwise do), the hook's `encode` (building the
    /// glass), and the `queue.submit` of both. The rest of `micros` is the decision (`reads`).
    pub flush_micros: f32,
    pub build_micros: f32,
    pub submit_micros: f32,
}

#[derive(Default)]
struct State {
    markers: Vec<wgpu::Texture>,
    hook: Option<Box<dyn BackdropHook>>,
    stats: Vec<MarkerStat>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static COPY_WANTED: Cell<bool> = const { Cell::new(false) };
    static READABLE: Cell<bool> = const { Cell::new(false) };
    static FRAME_FORMAT: Cell<Option<wgpu::TextureFormat>> = const { Cell::new(None) };
    static CORNER_ERASE: Cell<Option<(f32, [u8; 4])>> = const { Cell::new(None) };
}

/// The window's rounded corners drawn without a layer (Falcon's glass trial, stage 5b).
///
/// An application whose whole content sits under one rounded clip (a frameless window with round
/// corners) puts every marker into a Slint layer: a clip with a corner radius renders its children into
/// a layer, which the hook cannot read. Such an application can drop that clip (keeping the element's
/// rounded background) and ask for this instead: `Some((radius, under))` (radius in device px, `under`
/// the clipping element's own background, straight RGBA) makes the renderer, once every item of the
/// frame is drawn, give the window's edge what the clip's layer gave it: nothing beyond the rounded
/// rectangle's anti-aliased fringe, the frame times the fringe's coverage on it, and the element's
/// background under the edge. The same path, fringe and blending as the clip's, so the picture is the
/// clip's wherever the content at the edge is opaque (pinned by Falcon's `platform-tests/backdrop.rs`).
/// Read after the frame's items are drawn, so a call from the `BeforeRendering` notifier applies to that
/// same frame; `None` (the default) draws nothing.
pub fn set_window_corner_erase(corners: Option<(f32, [u8; 4])>) {
    CORNER_ERASE.with(|c| c.set(corners.filter(|(r, _)| *r > 0.0)));
}

pub(crate) fn window_corner_erase() -> Option<(f32, [u8; 4])> {
    CORNER_ERASE.with(|c| c.get())
}

/// Draws the erase asked for by [`set_window_corner_erase`] over a `w` x `h` frame (device px), after
/// every item of the frame. Falcon patch: the outside path covers one corner. For the exact background
/// quad, femtovg's wgpu hardware scissor restricts shading to that corner square plus its soft edge.
///
/// The clip's layer is drawn by filling the window's rounded rectangle with the layer: inside, the layer;
/// on femtovg's anti-aliased fringe (half a fringe either side of the edge, `cov` going from 1 to 0),
/// the layer times `cov`; beyond, nothing. And the clipping element's own rounded background lies under
/// the layer, so on the fringe the background times `cov` shows beneath. Per corner:
/// 1. `DestinationOut` with the corner's OUTSIDE (the region between the arc and the window's corner,
///    its straight sides on the window's edges and off the surface), anti-aliased: alpha 1 beyond the
///    fringe (erased) and `1 - cov` on it (the frame times `cov` is kept), nothing inside the arc. The
///    arc is the rounded rectangle's own (the same cubic, the same tangents at its ends), so femtovg
///    flattens it to the same points and its fringe lies where the clip's does.
/// 2. `DestinationOver` with the background, filling the corner square's part of the rounded rectangle
///    (the same arc, then straight sides inside the window): the background times `cov` under the edge.
///    Its inner sides cross only the element's opaque content, where `DestinationOver` changes nothing.
///
/// The picture is the clip's wherever the content at the edge is opaque (pinned by Falcon's
/// `platform-tests/backdrop.rs` at 100 to 225 %).
pub(crate) fn draw_window_corner_erase<R: femtovg::Renderer>(
    c: &mut femtovg::Canvas<R>,
    w: f32,
    h: f32,
    radius: f32,
    under: [u8; 4],
) {
    // femtovg's `rounded_rect` clamps the radius to half the side; the arc's cubic uses its KAPPA90.
    const KAPPA90: f32 = 0.552_284_8;
    let r = radius.min(w / 2.).min(h / 2.);
    if r <= 0. {
        return;
    }
    // The corner square's inner side: one pixel past the arc's square, so the background pass's inner
    // fringe stays clear of the arc and within the corner (and never past the window's middle).
    let side = (r.ceil() + 1.).min(w / 2.).min(h / 2.).max(r);
    let k = r * (1. - KAPPA90);
    let [r8, g8, b8, a8] = under;
    c.save();
    c.reset_scissor();
    let opaque = femtovg::Paint::color(femtovg::Color::rgba(0, 0, 0, 255));
    let back = femtovg::Paint::color(femtovg::Color::rgba(r8, g8, b8, a8));
    for (ox, oy, sx, sy) in [(0., 0., 1., 1.), (w, 0., -1., 1.), (0., h, 1., -1.), (w, h, -1., -1.)] {
        // Local corner coordinates: u along the top or bottom edge, v along the left or right edge, both
        // from the window's corner inwards.
        let p = |u: f32, v: f32| (ox + sx * u, oy + sy * v);
        // femtovg's `rounded_rect` runs its top-left and bottom-right arcs from the u end to the v end and
        // the other two from the v end to the u end: each arc is built in the same direction, from the
        // same control points, so it is flattened to the same points. `(a, b)` swaps u and v.
        let flip = sx * sy < 0.;
        let uv = |a: f32, b: f32| if flip { p(b, a) } else { p(a, b) };
        let path_of = |pts: &[(f32, f32)], close_at: &[(f32, f32)]| {
            let mut path = femtovg::Path::new();
            let first = uv(pts[0].0, pts[0].1);
            path.move_to(first.0, first.1);
            for &(a, b) in &pts[1..] {
                let q = uv(a, b);
                path.line_to(q.0, q.1);
            }
            let (c1, c2, end) = (uv(k, 0.), uv(0., k), uv(0., r));
            path.bezier_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1);
            for &(a, b) in close_at {
                let q = uv(a, b);
                path.line_to(q.0, q.1);
            }
            path.close();
            // The rounded rectangle's own orientation (femtovg orients a contour only when asked: its
            // fringe lies on the inner side of the path's direction).
            path.solidity(femtovg::Solidity::Solid);
            path
        };
        // In (a, b): the arc runs from (r, 0) to (0, r); a is u for the even corners and v for the others.
        let outside = path_of(&[(-2., -2.), (side, -2.), (side, 0.), (r, 0.)], &[(0., side), (-2., side)]);
        c.global_composite_operation(femtovg::CompositeOperation::DestinationOut);
        c.fill_path(&outside, &opaque);
        if a8 > 0 {
            c.global_composite_operation(femtovg::CompositeOperation::DestinationOver);
            // Falcon patch (A10, R2): the element's own rounded background is drawn by the exact route
            // (`Canvas::fill_rounded_rect_exact`, from `draw_border_rectangle`), so the background under the edge is that
            // same exact rounded rectangle, held to this corner's square by a scissor (the square lies on whole pixels).
            // Under a rotated canvas, or without the patch, the arc's piece as before.
            c.save();
            c.scissor(if sx > 0. { 0. } else { w - side }, if sy > 0. { 0. } else { h - side }, side, side);
            let drawn = c.fill_rounded_rect_exact(0., 0., w, h, [r; 4], 0., femtovg::Color::rgba(r8, g8, b8, a8), femtovg::Color::rgba(0, 0, 0, 0));
            c.restore();
            if !drawn {
                let piece = path_of(&[(side, side), (side, 0.), (r, 0.)], &[(0., side)]);
                c.fill_path(&piece, &back);
            }
        }
    }
    c.restore();
}

/// Registers the marker textures and the hook (replacing any earlier registration). Must be called
/// on the thread that renders.
pub fn set_backdrop_hook(markers: Vec<wgpu::Texture>, hook: Box<dyn BackdropHook>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.markers = markers;
        s.hook = Some(hook);
    });
}

/// Removes the registration: every image is an ordinary image again.
pub fn clear_backdrop_hook() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.markers.clear();
        s.hook = None;
        s.stats.clear();
    });
}

/// The markers drawn since the last call, in paint order.
pub fn take_marker_stats() -> Vec<MarkerStat> {
    STATE.with(|s| std::mem::take(&mut s.borrow_mut().stats))
}

/// Asks for the window's swapchain to be configured so the hook can copy from it (`COPY_SRC`, where
/// the surface offers it). Applied before the next frame is acquired; false (the default) is
/// upstream's configuration exactly.
pub fn set_frame_copy_wanted(wanted: bool) {
    COPY_WANTED.with(|c| c.set(wanted));
}

pub fn frame_copy_wanted() -> bool {
    COPY_WANTED.with(|c| c.get())
}

/// Whether the frame being rendered (or the last one) can be read by the hook.
pub fn frame_readable() -> bool {
    READABLE.with(|c| c.get())
}

/// The window frame's format, once a surface was configured.
pub fn frame_format() -> Option<wgpu::TextureFormat> {
    FRAME_FORMAT.with(|c| c.get())
}

pub(crate) fn note_frame(readable: bool, format: Option<wgpu::TextureFormat>) {
    READABLE.with(|c| c.set(readable));
    if format.is_some() {
        FRAME_FORMAT.with(|c| c.set(format));
    }
}

pub(crate) fn armed() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        s.hook.is_some() && !s.markers.is_empty()
    })
}

pub(crate) fn is_marker(texture: &wgpu::Texture) -> bool {
    STATE.with(|s| s.borrow().markers.iter().any(|m| m == texture))
}

/// The hook is taken out for the call, so a hook that (un)registers does not hit a borrow.
fn with_hook<R>(f: impl FnOnce(&mut dyn BackdropHook) -> R) -> Option<R> {
    let mut hook = STATE.with(|s| s.borrow_mut().hook.take())?;
    let r = f(hook.as_mut());
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.hook.is_none() && !s.markers.is_empty() {
            s.hook = Some(hook);
        }
    });
    Some(r)
}

pub(crate) fn reads(request: &BackdropRequest<'_>) -> Option<[f32; 4]> {
    with_hook(|h| h.reads(request)).flatten()
}

pub(crate) fn encode(request: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
    with_hook(|h| h.encode(request)).flatten()
}

pub(crate) fn record(stat: MarkerStat) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // A caller that never takes the stats must not grow them without bound.
        if s.stats.len() < 4096 {
            s.stats.push(stat);
        }
    });
}

/// Whether two rectangles (x, y, w, h) share any area.
pub(crate) fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

thread_local! {
    static MARKER_TIMING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Opt a renderer thread out for Auto or in for a renderer diagnostic row.
pub fn set_marker_timing(on: Option<bool>) {
    MARKER_TIMING.with(|timing| timing.set(on));
}

pub(crate) fn marker_time() -> Option<Instant> {
    MARKER_TIMING.with(|timing| timing.get().unwrap_or_else(crate::frame_trace::enabled)).then(Instant::now)
}

pub(crate) fn micros_since(t: Option<Instant>) -> f32 {
    t.map_or(0.0, |t| t.elapsed().as_secs_f32() * 1e6)
}

// ── Optional device features (Falcon's glass trial, after wave 5c) ───────────────────────────────────

static OPTIONAL_FEATURES: std::sync::Mutex<Option<wgpu::Features>> = std::sync::Mutex::new(None);

/// Device features the renderer asks for only when the adapter it picks offers them, beside the
/// configuration's required ones (Falcon: GPU timestamps for its performance log, whatever the glass
/// control says at launch). Slint's own device creation knows only required features, which make it
/// panic on an adapter without them; this asks the adapter Slint's own selection picked and adds no
/// probe, no second instance and no other difference. Applies to windows created after the call with an
/// `Automatic` wgpu configuration; empty (the default) leaves Slint's device creation exactly as it is.
pub fn set_optional_device_features(features: wgpu::Features) {
    if let Ok(mut f) = OPTIONAL_FEATURES.lock() {
        *f = Some(features);
    }
}

fn optional_device_features() -> wgpu::Features {
    OPTIONAL_FEATURES.lock().ok().and_then(|f| *f).unwrap_or(wgpu::Features::empty())
}

// Falcon patch: the startup switch and the renderer use the same platform default.
use crate::wgpu::DEFAULT_FRAME_LATENCY;
static FRAME_LATENCY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(DEFAULT_FRAME_LATENCY);

/// Falcon patch: set the request for subsequently created surfaces. None restores the platform default.
pub fn set_frame_latency(frames: Option<u32>) {
    FRAME_LATENCY.store(frames.unwrap_or(DEFAULT_FRAME_LATENCY), std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn frame_latency() -> u32 {
    FRAME_LATENCY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the present mode the window's surface was last
/// configured with, and the modes the surface offered (kept from the first configuration).
static PRESENT_MODE: std::sync::Mutex<Option<(wgpu::PresentMode, Vec<wgpu::PresentMode>)>> = std::sync::Mutex::new(None);

/// Falcon patch: notes a configuration's present mode; `offered` (None: keep the list already noted).
pub(crate) fn note_present_mode(mode: wgpu::PresentMode, offered: Option<&[wgpu::PresentMode]>) {
    if let Ok(mut p) = PRESENT_MODE.lock() {
        let list = match (offered, p.take()) {
            (Some(o), _) => o.to_vec(),
            (None, Some((_, l))) => l,
            (None, None) => Vec::new(),
        };
        *p = Some((mode, list));
    }
}

/// Falcon patch: the mode a configured mode is in force as. wgpu resolves the automatic modes when it configures the
/// surface (wgpu-core 29, `Device::configure_surface`): `AutoVsync` to the first offered of FifoRelaxed and Fifo,
/// `AutoNoVsync` to the first of Immediate, Mailbox and Fifo; any other mode is itself.
pub fn present_mode_in_force(mode: wgpu::PresentMode, offered: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    use wgpu::PresentMode as P;
    let order: &[P] = match mode {
        P::AutoVsync => &[P::FifoRelaxed, P::Fifo],
        P::AutoNoVsync => &[P::Immediate, P::Mailbox, P::Fifo],
        m => return m,
    };
    order.iter().copied().find(|m| offered.contains(m)).unwrap_or(P::Fifo)
}

/// Falcon patch (the laptop log): the window's present mode in force (None before its surface is configured), for the
/// glass log's start line.
pub fn present_mode() -> Option<wgpu::PresentMode> {
    PRESENT_MODE.lock().ok().and_then(|p| p.as_ref().map(|(m, l)| present_mode_in_force(*m, l)))
}

/// The device for `adapter` as Slint's `Automatic` configuration requests it (the same descriptor as
/// `i_slint_core::graphics::wgpu_29::init_instance_adapter_device_queue_surface`), plus whichever of
/// `optional` the adapter offers. With `optional` empty it is Slint's request exactly.
pub fn request_device_with_optional(
    adapter: &wgpu::Adapter,
    settings: &i_slint_core::graphics::wgpu_29::api::WGPUSettings,
    optional: wgpu::Features,
) -> (wgpu::Device, wgpu::Queue) {
    poll_once(async {
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: settings.device_label.as_deref(),
                required_features: settings.device_required_features | (optional & adapter.features()),
                // Make sure we use the texture resolution limits from the adapter, so we can support images the size of the swapchain.
                required_limits: settings.device_required_limits.clone().using_resolution(adapter.limits()),
                experimental_features: settings.device_experimental_features,
                memory_hints: settings.device_memory_hints.clone(),
                trace: wgpu::Trace::default(),
            })
            .await
            .expect("Failed to create device")
    })
    .expect("internal error: wgpu device creation is not expected to be async")
}

type Initialized =
    (wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue, wgpu::Surface<'static>);

/// The window renderer's instance, adapter, device, queue and surface. A window with an `Automatic` wgpu
/// configuration while optional features are set takes Slint's `Automatic` path step for step (the same
/// instance, surface, adapter selection and device descriptor), with `request_device_with_optional` for
/// the device; everything else goes to Slint's own function, unchanged.
pub(crate) fn init_instance_adapter_device_queue_surface(
    surface_target: i_slint_core::graphics::wgpu_29::SurfaceTarget,
    requested_graphics_api: Option<i_slint_core::graphics::RequestedGraphicsAPI>,
    backends_to_avoid: wgpu::Backends,
) -> Result<Initialized, Box<dyn std::error::Error + Send + Sync + 'static>> {
    use i_slint_core::graphics::RequestedGraphicsAPI;
    use i_slint_core::graphics::wgpu_29::{api::WGPUConfiguration, SurfaceTarget};
    let optional = optional_device_features();
    match (surface_target, requested_graphics_api) {
        (
            SurfaceTarget::WindowHandle(window_handle),
            Some(RequestedGraphicsAPI::WGPU29(WGPUConfiguration::Automatic(settings))),
        ) if !optional.is_empty() => {
            let instance = poll_once(async {
                wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
                    backends: settings.backends & !backends_to_avoid,
                    flags: settings.instance_flags,
                    backend_options: settings.backend_options.clone(),
                    memory_budget_thresholds: settings.instance_memory_budget_thresholds,
                    display: None,
                })
                .await
            })
            .expect("internal error: wgpu instance creation is not expected to be async");
            let surface = instance.create_surface(window_handle).map_err(|e| {
                i_slint_core::platform::PlatformError::from(format!(
                    "Error creating wgpu window surface: {e}"
                ))
            })?;
            let adapter = poll_once(async {
                match wgpu::util::initialize_adapter_from_env(&instance, Some(&surface)).await {
                    Ok(adapter) => Ok(adapter),
                    Err(_) => {
                        instance
                            .request_adapter(&wgpu::RequestAdapterOptions {
                                power_preference: settings.power_preference,
                                force_fallback_adapter: false,
                                compatible_surface: Some(&surface),
                            })
                            .await
                    }
                }
                .expect("Failed to find an appropriate adapter")
            })
            .expect("internal error: wgpu adapter creation is not expected to be async");
            let (device, queue) = request_device_with_optional(&adapter, &settings, optional);
            Ok((instance, adapter, device, queue, surface))
        }
        (surface_target, requested_graphics_api) => {
            i_slint_core::graphics::wgpu_29::init_instance_adapter_device_queue_surface(
                surface_target,
                requested_graphics_api,
                backends_to_avoid,
            )
        }
    }
}

// Slint's own helper (`i_slint_core::graphics::wgpu_29::poll_once`, private there): wgpu's futures are
// ready on the first poll on every platform but the web.
fn poll_once<F: std::future::Future>(future: F) -> Option<F::Output> {
    let mut ctx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut ctx) {
        std::task::Poll::Ready(result) => Some(result),
        std::task::Poll::Pending => None,
    }
}

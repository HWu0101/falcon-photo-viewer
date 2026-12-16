use std::cell::RefCell;
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use rgb::bytemuck;
// Falcon patch (FALCON-CHANGES.md, 18 November 2026): `wgpu::util::DeviceExt` (`create_buffer_init`) is no longer
// used: no buffer of this renderer is mapped.

use crate::image::ImageStore;
use crate::paint::GlyphTexture;
use crate::renderer::ShaderType;
use crate::BlendFactor;
use crate::FillRule;
use crate::ImageId;
use crate::ImageInfo;
use crate::RenderTarget;
use crate::Scissor;

use super::Renderer;

pub use wgpu;

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the glass log's every part): an OPTIONAL source of GPU
/// timestamp writes for this renderer's render passes, so an application's performance log can time what this
/// renderer draws. With none set (the default) no pass carries a timestamp write and nothing below is called: the code
/// path is upstream's (one option check per render pass decides it).
pub trait PassTimestamps {
    /// A flush begins (each `render` call with commands). Since the fewer-passes change (18 November 2026) a pass is
    /// begun only when something is drawn into it, so a flush may begin none: it is told all the same.
    fn flush(&mut self);
    /// The next render pass's query set and the indices its start and its end are written to; None: this pass is not
    /// timed.
    fn pass(&mut self) -> Option<(wgpu::QuerySet, u32, u32)>;
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): a render pass begun while this source was set
    /// has ended, with what it drew ([`PassInfo`]); called for every such pass, timed or not, after its `pass`.
    fn pass_ended(&mut self, _info: &PassInfo) {}
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): what one render pass drew, counted only while a
/// [`PassTimestamps`] source is set (a few integer adds per draw, and a walk over the draw's vertices for its covered
/// area): its target (the screen, or an image) and that target's size, its load op, its draws (by kind: the shader
/// type, in the order of [`PASS_KINDS`]; with the stencil test on), its vertices, and the pixels it covers: the sum over
/// its draws of each draw's vertex bounding box, clipped to the target and its hardware scissor (a full-target draw without a scissor covers it once;
/// overlapping draws count again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassInfo {
    /// The target is an image (false: the screen).
    pub image: bool,
    /// The target's width, pixels.
    pub width: u32,
    /// The target's height, pixels.
    pub height: u32,
    /// The pass's load op is a clear (false: a load).
    pub clear: bool,
    /// Draw calls recorded in the pass.
    pub draws: u32,
    /// Draw calls by shader type, in the order of [`PASS_KINDS`].
    pub kinds: [u32; PASS_KINDS.len()],
    /// Draw calls with the stencil test on.
    pub stencil_draws: u32,
    /// Vertices drawn.
    pub vertices: u32,
    /// Falcon patch: sum of draw boxes inside the target and hardware scissor, in pixels.
    pub pixels: u64,
}

/// Falcon patch: the short names of the shader types, in the order of [`PassInfo::kinds`].
pub const PASS_KINDS: [&str; 11] =
    ["grad", "img", "stencil", "imggrad", "filter", "color", "copy", "clear", "conic", "imgconic", "rrect"];

/// Falcon patch: a shader type's place in [`PASS_KINDS`].
fn pass_kind(t: ShaderType) -> usize {
    match t {
        ShaderType::FillGradient => 0,
        ShaderType::FillImage => 1,
        ShaderType::Stencil => 2,
        ShaderType::FillImageGradient => 3,
        ShaderType::FilterImage => 4,
        ShaderType::FillColor => 5,
        ShaderType::TextureCopyUnclipped => 6,
        ShaderType::FillColorUnclipped => 7,
        ShaderType::FillGradientConic => 8,
        ShaderType::FillImageGradientConic => 9,
        ShaderType::RoundRect => 10,
    }
}

/// Falcon patch: a pass's counts while it is recorded, with the kind and stencil test of the pipeline set last.
struct PassStats {
    info: PassInfo,
    kind: usize,
    stencil: bool,
}

impl PassStats {
    fn note(&mut self, verts: &[super::Vertex], range: &std::ops::Range<u32>, clip: Option<[u32; 4]>) {
        let i = &mut self.info;
        i.draws += 1;
        i.kinds[self.kind] += 1;
        i.stencil_draws += u32::from(self.stencil);
        let vs = verts.get(range.start as usize..range.end as usize).unwrap_or(&[]);
        i.vertices += vs.len() as u32;
        if let Some(f) = vs.first() {
            let (mut x0, mut y0, mut x1, mut y1) = (f.x, f.y, f.x, f.y);
            for v in &vs[1..] {
                x0 = x0.min(v.x);
                y0 = y0.min(v.y);
                x1 = x1.max(v.x);
                y1 = y1.max(v.y);
            }
            // Falcon patch: the scissor and vertices here are both in the canvas's coordinates.
            let [left, top, right, bottom] = clip.unwrap_or([0, 0, i.width, i.height]).map(|n| n as f32);
            let w = (x1.min(right) - x0.max(left)).max(0.0);
            let h = (y1.min(bottom) - y0.max(top)).max(0.0);
            i.pixels += (f64::from(w) * f64::from(h)).round() as u64;
        }
    }
}

/// Falcon patch: one renderer's optional source. Its owner can replace it between flushes,
/// including between frames, before this renderer next clears its window.
#[derive(Clone, Default)]
pub struct PassTimestampTarget(Rc<RefCell<Option<Box<dyn PassTimestamps>>>>);

impl std::fmt::Debug for PassTimestampTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassTimestampTarget").finish_non_exhaustive()
    }
}

impl PassTimestampTarget {
    /// Falcon patch: install a source on this renderer, or remove it.
    pub fn set(&self, source: Option<Box<dyn PassTimestamps>>) {
        *self.0.borrow_mut() = source;
    }
}

/// Describes the render surface for the WGPU renderer.
///
/// Bundles a [`wgpu::TextureView`] with the metadata needed for rendering.
/// Using a view instead of a texture allows rendering into specific mip levels
/// or array layers, and reinterpreting the texture format (e.g. linear vs sRGB).
#[derive(Clone)]
pub struct WGPURenderOutput {
    /// The texture view to render into.
    pub view: wgpu::TextureView,
    /// Width of the render target in pixels.
    pub width: u32,
    /// Height of the render target in pixels.
    pub height: u32,
    /// Texture format of the render target.
    pub format: wgpu::TextureFormat,
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): what this process's wgpu renderers have made, for
/// Falcon's rows (`native/platform-tests/backdrop.rs`, `stage_look_passes.rs`), read through
/// `WGPURenderer::render_counts`. Each is one relaxed add where the thing is made. Not part of femtovg's API.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderCounts {
    /// `render` calls that had commands (flushes that record a command buffer).
    pub flushes: u64,
    /// Render passes begun (each is two raw command buffers inside wgpu-core's `finish`).
    pub passes: u64,
    /// Device buffers made by the renderer while drawing (a per-flush uniform staging buffer before the fewer-passes
    /// change; a kept vertex or uniform buffer grown; a viewport uniform for a new target size).
    pub buffers: u64,
    /// Buffer-to-buffer copies recorded: always 0 now (the per-flush staging copy went with the fewer-passes change and
    /// the renderer records no copy any more), so no counter stands behind it; kept for the rows that pin no copy.
    pub copies: u64,
    /// Views of a render output's texture made (`WGPURenderOutput::from(&wgpu::Texture)`).
    pub output_views: u64,
}

mod counts {
    use std::sync::atomic::{AtomicU64, Ordering};
    pub(super) static FLUSHES: AtomicU64 = AtomicU64::new(0);
    pub(super) static PASSES: AtomicU64 = AtomicU64::new(0);
    pub(super) static BUFFERS: AtomicU64 = AtomicU64::new(0);
    pub(super) static OUTPUT_VIEWS: AtomicU64 = AtomicU64::new(0);
    pub(super) fn add(c: &AtomicU64) {
        c.fetch_add(1, Ordering::Relaxed);
    }
    pub(super) fn get(c: &AtomicU64) -> u64 {
        c.load(Ordering::Relaxed)
    }
}

impl From<&wgpu::Texture> for WGPURenderOutput {
    fn from(texture: &wgpu::Texture) -> Self {
        counts::add(&counts::OUTPUT_VIEWS); // Falcon patch: counted (`RenderCounts`)
        let size = texture.size();
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            width: size.width,
            height: size.height,
            format: texture.format(),
        }
    }
}

impl std::fmt::Debug for WGPURenderOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WGPURenderOutput")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

use super::Params;
use super::Vertex;

const UNIFORMARRAY_SIZE: usize = 14;

/// Bytes of one fragment-uniform record (`UniformArray`). Falcon patch (M1B): all records of a flush
/// live in one buffer, bound with a dynamic offset.
const UNIFORM_BYTES: u64 = (UNIFORMARRAY_SIZE * 4 * std::mem::size_of::<f32>()) as u64;

#[derive(Clone, PartialEq)]
pub struct UniformArray([f32; UNIFORMARRAY_SIZE * 4]);

impl Default for UniformArray {
    fn default() -> Self {
        Self([
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ])
    }
}

impl UniformArray {
    pub fn as_slice(&self) -> &[f32] {
        &self.0
    }

    pub fn set_scissor_mat(&mut self, mat: [f32; 12]) {
        self.0[0..12].copy_from_slice(&mat);
    }

    pub fn set_paint_mat(&mut self, mat: [f32; 12]) {
        self.0[12..24].copy_from_slice(&mat);
    }

    pub fn set_inner_col(&mut self, col: [f32; 4]) {
        self.0[24..28].copy_from_slice(&col);
    }

    pub fn set_outer_col(&mut self, col: [f32; 4]) {
        self.0[28..32].copy_from_slice(&col);
    }

    pub fn set_scissor_ext(&mut self, ext: [f32; 2]) {
        self.0[32..34].copy_from_slice(&ext);
    }

    pub fn set_scissor_scale(&mut self, scale: [f32; 2]) {
        self.0[34..36].copy_from_slice(&scale);
    }

    pub fn set_extent(&mut self, ext: [f32; 2]) {
        self.0[36..38].copy_from_slice(&ext);
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.0[38] = radius;
    }

    pub fn set_feather(&mut self, feather: f32) {
        self.0[39] = feather;
    }

    pub fn set_stroke_mult(&mut self, stroke_mult: f32) {
        self.0[40] = stroke_mult;
    }

    pub fn set_stroke_thr(&mut self, stroke_thr: f32) {
        self.0[41] = stroke_thr;
    }

    pub fn set_tex_type(&mut self, tex_type: f32) {
        self.0[42] = tex_type;
    }

    pub fn set_shader_type(&mut self, shader_type: f32) {
        self.0[43] = shader_type;
    }

    pub fn set_glyph_texture_type(&mut self, glyph_texture_type: f32) {
        self.0[44] = glyph_texture_type;
    }

    pub fn set_image_blur_filter_direction(&mut self, direction: [f32; 2]) {
        self.0[46..48].copy_from_slice(&direction);
    }

    pub fn set_image_blur_filter_sigma(&mut self, sigma: f32) {
        self.0[45] = sigma;
    }

    pub fn set_image_blur_filter_coeff(&mut self, coeff: [f32; 3]) {
        self.0[48..51].copy_from_slice(&coeff);
    }

    /// Falcon patch (A10, R2): the record's last `vec4` (offset 208, `Params.rrect_radii` in the shader), free until now
    /// (the record was already 14 `vec4`s long), so its size and every other field's place are unchanged.
    pub fn set_rrect_radii(&mut self, radii: [f32; 4]) {
        self.0[52..56].copy_from_slice(&radii);
    }
}

impl From<&Params> for UniformArray {
    fn from(params: &Params) -> Self {
        let mut arr = Self::default();

        arr.set_scissor_mat(params.scissor_mat);
        arr.set_paint_mat(params.paint_mat);
        arr.set_inner_col(params.inner_col);
        arr.set_outer_col(params.outer_col);
        arr.set_scissor_ext(params.scissor_ext);
        arr.set_scissor_scale(params.scissor_scale);
        arr.set_extent(params.extent);
        arr.set_radius(params.radius);
        arr.set_feather(params.feather);
        arr.set_stroke_mult(params.stroke_mult);
        arr.set_stroke_thr(params.stroke_thr);
        arr.set_shader_type(params.shader_type.to_f32());
        arr.set_tex_type(params.tex_type);
        arr.set_glyph_texture_type(params.glyph_texture_type as f32);
        arr.set_image_blur_filter_direction(params.image_blur_filter_direction);
        arr.set_image_blur_filter_sigma(params.image_blur_filter_sigma);
        arr.set_image_blur_filter_coeff(params.image_blur_filter_coeff);
        arr.set_rrect_radii(params.rrect_radii);

        arr
    }
}

#[derive(Debug)]
enum Texture {
    Internal(wgpu::Texture),
    // Imported, but not bindable yet (as in 0.25.1, binding one panics).
    #[allow(dead_code)]
    External(wgpu::ExternalTexture),
}

#[derive(Debug)]
pub struct Image {
    texture: Texture,
    /// Falcon patch (M1B): the default view of an internal texture, made once with it.
    view: Option<wgpu::TextureView>,
    /// Falcon patch (M1B): unique per texture allocation (never reused); keys the bind-group cache.
    uid: u64,
    info: ImageInfo,
    retired: Rc<RefCell<Vec<u64>>>,
}

impl Drop for Image {
    fn drop(&mut self) {
        // Its cached bind groups go in `delete_image` (the path Slint uses) or, for an image replaced
        // by `ImageStore::realloc`, at the next deletion or flush.
        self.retired.borrow_mut().push(self.uid);
    }
}

/// Falcon patch (M1B): GPU binding objects that live longer than one draw call. FemtoVG 0.25.1 made a
/// uniform buffer, two samplers, two texture views and a bind group for almost every draw call.
/// Now: samplers per filter/repeat combination for the renderer's life; one bind group per pair
/// (main image, glyph image), kept until either image is deleted or reallocated; every fragment
/// uniform record of a flush in one buffer, bound with a dynamic offset.
#[derive(Debug)]
struct BindingCache {
    samplers: [Option<wgpu::Sampler>; 8],
    bind_groups: PairCache<wgpu::BindGroup>,
    uniform_buffer: Option<wgpu::Buffer>,
    uniform_slots: u64,
    uniform_stride: u64,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): where the next flush of this frame writes its
    /// uniform records in `uniform_buffer`, in bytes (see `reserve_uniforms`).
    uniform_offset: u64,
    retired_images: Rc<RefCell<Vec<u64>>>,
    next_image_uid: u64,
}

impl BindingCache {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            samplers: Default::default(),
            bind_groups: PairCache::default(),
            uniform_buffer: None,
            uniform_slots: 0,
            uniform_stride: uniform_stride(UNIFORM_BYTES, device.limits().min_uniform_buffer_offset_alignment),
            uniform_offset: 0,
            retired_images: Rc::new(RefCell::new(Vec::new())),
            // 0 stands for "no image" (the empty texture).
            next_image_uid: 1,
        }
    }

    fn sampler(&mut self, device: &wgpu::Device, flags: crate::ImageFlags) -> wgpu::Sampler {
        let nearest = flags.contains(crate::ImageFlags::NEAREST);
        let repeat_x = flags.contains(crate::ImageFlags::REPEAT_X);
        let repeat_y = flags.contains(crate::ImageFlags::REPEAT_Y);
        self.samplers[sampler_slot(nearest, repeat_x, repeat_y)]
            .get_or_insert_with(|| {
                let filter_mode = if nearest {
                    wgpu::FilterMode::Nearest
                } else {
                    wgpu::FilterMode::Linear
                };
                let address_mode = |repeat| {
                    if repeat {
                        wgpu::AddressMode::Repeat
                    } else {
                        wgpu::AddressMode::ClampToEdge
                    }
                };
                device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: address_mode(repeat_x),
                    address_mode_v: address_mode(repeat_y),
                    address_mode_w: wgpu::AddressMode::ClampToEdge,
                    mag_filter: filter_mode,
                    min_filter: filter_mode,
                    ..Default::default()
                })
            })
            .clone()
    }

    /// Drops the bind groups of images deleted or reallocated since the last call. (A bind group
    /// that a recorded command buffer still uses stays alive inside wgpu until that buffer has run.)
    fn evict_retired(&mut self) {
        loop {
            let Some(uid) = self.retired_images.borrow_mut().pop() else {
                break;
            };
            self.bind_groups.evict(uid);
        }
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): reserves this flush's range of the kept uniform
    /// buffer, room for `slots` records, and returns where it starts (bytes; a multiple of the stride, so of the
    /// dynamic-offset alignment). The flush writes its records there with `queue.write_buffer` once they are recorded,
    /// and the next flush of the frame writes after them: EXACTLY the kept vertex buffer's scheme and contract
    /// (`VertexBuffer`): no write may replace bytes that a command buffer not yet submitted still reads, and the frame's
    /// last flush sends the next frame back to the start (`end_frame_uniforms`). A flush that does not fit makes a
    /// buffer at least twice as large and starts at its start; every cached bind group binds the old buffer, so they go
    /// with it (the old buffer lives on inside wgpu while a command buffer encoded with it does, holding the records
    /// written for those command buffers).
    fn reserve_uniforms(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, slots: u64) -> Result<u64, BufferRefused> {
        let need = self.uniform_offset + slots * self.uniform_stride;
        if self.uniform_buffer.is_some() && need <= self.uniform_slots * self.uniform_stride {
            return Ok(self.uniform_offset);
        }
        self.uniform_offset = 0;
        let new_slots = slots.max(self.uniform_slots * 2).max(256);
        counts::add(&counts::BUFFERS); // Falcon patch: counted (`RenderCounts`)
        // Falcon patch: discard the old entries even if the replacement cannot be allocated.
        self.uniform_buffer = None;
        self.uniform_slots = 0;
        self.bind_groups.clear();
        self.uniform_buffer = Some(checked_buffer(device, queue, &wgpu::BufferDescriptor {
            label: Some("Fragment Uniform Buffer"),
            size: new_slots * self.uniform_stride,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })?);
        self.uniform_slots = new_slots;
        Ok(0)
    }

    /// Falcon patch (fewer passes): after the frame's last flush, the next frame writes its uniform records from the start.
    fn end_frame_uniforms(&mut self) {
        self.uniform_offset = 0;
    }
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the lost-device fix): ONE kept vertex buffer, written
/// with `queue.write_buffer`, instead of a new buffer mapped at creation (`create_buffer_init`) at every flush.
/// On a lost device a buffer mapped at creation is invalid and wgpu PANICS reading its mapping (the crash on
/// the owner's laptop, 18 November 2026); a write to an invalid buffer is an ordinary wgpu error.
///
/// THE RULE: no write may replace bytes that a draw not yet submitted still reads. `queue.write_buffer` lands
/// at the next `queue.submit`, before the command buffers of that submit, so a frame's flushes (several since
/// the glass's backdrop cut, `flush_partial_to_output`) each take their OWN range, one after the other, and a
/// flush's command buffer may be submitted after a later flush has written. The next frame starts at the
/// buffer's start again, after the frame's last flush: the contract is that a frame's command buffers are
/// submitted before the next frame's first flush is (Slint's renderer submits each flush at once). A flush that
/// does not fit makes a larger buffer and starts at its start; the old one stays alive inside wgpu for as long
/// as a command buffer encoded with it does.
#[derive(Debug, Default)]
struct VertexBuffer {
    buffer: Option<wgpu::Buffer>,
    /// Where the next flush of this frame writes, in bytes.
    offset: u64,
}

/// The kept vertex buffer's first size. A typical frame of Falcon's interface uses a few tens of kilobytes.
const VERTEX_BUFFER_MIN: u64 = 256 * 1024;

// Falcon patch: preserve the device's normal uncaptured OOM callback during creation. Native wgpu-core
// validates the buffer ID even on a zero-byte write, before allocating any staging memory. Scope only that
// check, so its secondary validation error cannot escape to the application.
#[derive(Debug)]
struct BufferRefused;

fn checked_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    descriptor: &wgpu::BufferDescriptor<'_>,
) -> Result<wgpu::Buffer, BufferRefused> {
    let buffer = device.create_buffer(descriptor);
    // Falcon patch: WebGPU in the browser resolves scopes asynchronously. Falcon uses native wgpu-core.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::{future::Future, task::{Context, Poll, Waker}};
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        queue.write_buffer(&buffer, 0, &[]);
        let mut cx = Context::from_waker(Waker::noop());
        if !matches!(std::pin::pin!(scope.pop()).poll(&mut cx), Poll::Ready(None)) {
            return Err(BufferRefused);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = queue;
    Ok(buffer)
}

impl VertexBuffer {
    /// Writes one flush's vertices into their own range; returns the buffer and the range (None: no vertices).
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> Result<Option<(wgpu::Buffer, std::ops::Range<u64>)>, BufferRefused> {
        if bytes.is_empty() {
            return Ok(None);
        }
        let len = bytes.len() as u64; // a whole number of 16-byte vertices: copy-aligned
        let capacity = self.buffer.as_ref().map_or(0, |b| b.size());
        if self.offset + len > capacity {
            let size = len.max(capacity * 2).max(VERTEX_BUFFER_MIN);
            counts::add(&counts::BUFFERS); // Falcon patch: counted (`RenderCounts`)
            // Falcon patch: on a failed growth the next flush must start with an empty buffer.
            self.buffer = None;
            self.offset = 0;
            self.buffer = Some(checked_buffer(device, queue, &wgpu::BufferDescriptor {
                label: Some("Main Vertex Buffer"),
                size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })?);
        }
        let buffer = self.buffer.clone().ok_or(BufferRefused)?;
        let range = self.offset..self.offset + len;
        queue.write_buffer(&buffer, range.start, bytes);
        self.offset = range.end;
        Ok(Some((buffer, range)))
    }

    /// After the frame's last flush: the next frame writes from the start.
    fn end_frame(&mut self) {
        self.offset = 0;
    }
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): whether `render` records a flush's offscreen
/// blocks ahead of its screen draws (`offscreen_first`). On; Falcon's rows turn it off to compare with the order the
/// commands came in (`WGPURenderer::set_offscreen_first`); the app never does.
static OFFSCREEN_FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

// Falcon patch: only the offscreen pixel-comparison rows change this, once per run; sampled once per flush.
static HARDWARE_SCISSOR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Falcon patch: the support of WGSL's scissorMask in canvas pixels, for the entire command, including its
/// stencil writes and reset. A mask of zero gives premultiplied zero. With additive blending the destination
/// then survives exactly when both its factors are one at zero source; the source factors drop out.
fn command_scissor(command: &super::Command, viewport: [f32; 2]) -> Option<[u32; 4]> {
    use super::CommandType::*;
    let p = match &command.cmd_type {
        ConvexFill { params } | Stroke { params } | Triangles { params } => params,
        ConcaveFill { fill_params, .. } => fill_params,
        StencilStroke { params1, .. } => params1, // both paint uniforms have the same scissor
        SetRenderTarget(_) | ClearRect { .. } | RenderFilteredImage { .. } => return None,
    };
    let m = &p.scissor_mat;
    // No scissor has a zero matrix. Leave rotated/skewed masks on the shader path.
    if m[0] == 0.0 || m[5] == 0.0 || m[1] != 0.0 || m[4] != 0.0 {
        return None;
    }
    // These are precisely the colour branches that run scissorMask (the conic gradients return early).
    if !matches!(
        p.shader_type,
        ShaderType::FillColor | ShaderType::FillImage | ShaderType::FillGradient | ShaderType::FillImageGradient | ShaderType::RoundRect
    ) {
        return None;
    }
    let keeps_dst = |factor| {
        matches!(factor, BlendFactor::One | BlendFactor::OneMinusSrcAlpha | BlendFactor::OneMinusSrcColor)
    };
    let blend = command.composite_operation;
    if !keeps_dst(blend.dst_rgb) || !keeps_dst(blend.dst_alpha) {
        return None;
    }
    // abs(a * p + t) < extent + 0.5 / scale. Solve in double, then round outwards to whole pixels.
    // Allow for the shader's single-precision multiply/add, including cancellation at large translations.
    let axis = |a: f32, t: f32, extent: f32, scale: f32, size: f32| {
        if !a.is_finite() || !t.is_finite() || !extent.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let a = f64::from(a);
        let centre = -f64::from(t) / a;
        let size = f64::from(size);
        let radius = (f64::from(extent) + 0.5 / f64::from(scale)) / a.abs();
        let guard = 8.0 * f64::from(f32::EPSILON) * (size + centre.abs() + radius);
        let lo = (centre - radius - guard).floor().clamp(0.0, size) as u32;
        let hi = (centre + radius + guard).ceil().clamp(0.0, size) as u32;
        Some((lo, hi))
    };
    let (l, r) = axis(m[0], m[8], p.scissor_ext[0], p.scissor_scale[0], viewport[0])?;
    let (t, b) = axis(m[5], m[9], p.scissor_ext[1], p.scissor_scale[1], viewport[1])?;
    let rect = [l, t, r, b];
    (rect != [0, 0, viewport[0] as u32, viewport[1] as u32]).then_some(rect)
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the order in which `render` records a flush's
/// commands, as (index, whether it is a screen draw).
///
/// Upstream records them as they came, so a layer drawn again in the middle of the screen's drawing costs two passes:
/// into its texture, and a new screen pass to go on. Screen draws write only the screen, so within ONE flush the
/// offscreen work can be recorded first and every screen draw can share one pass:
/// - an OFFSCREEN BLOCK is the whole stretch from a switch to an image up to the switch back to the screen that ends it
///   (a layer inside a layer switches between images within it: the block stays whole, in its own order), or a
///   blur recorded on the screen (`RenderFilteredImage`, with the passes it makes);
/// - the blocks go first, in their order, then the screen draws, in theirs;
/// - THE RULE THAT KEEPS IT EXACT: a screen draw reads images (its picture `image`, its glyph page `glyph_texture`; a
///   gradient's texture is its `image`). A block that WRITES an image (each image it switches to; a blur's
///   `target_image`) which an EARLIER screen draw of the same stretch READS would let that draw see the newer
///   content, so there the flush is cut: what came before goes out as blocks then screen draws, and a new stretch
///   begins with the block. A command whose target is not known (none: every command is one of these) would cut.
/// Nothing moves across a `render` call (each is one flush, and the glass reads the frame between flushes). The
/// commands themselves are recorded as before (their load ops, the clears inside layers, each target's stencil, the
/// vertex and uniform ranges, and after every target switch the state a pass begins with), so every draw lands on
/// its target as it did, in the same order there.
fn offscreen_first(commands: &[super::Command]) -> Vec<(usize, bool)> {
    use super::CommandType;
    #[derive(Default)]
    struct Plan {
        out: Vec<(usize, bool)>,
        blocks: Vec<usize>,
        screen: Vec<usize>,
        /// The images the stretch's screen draws read, each once (Falcon patch: a set, see `read`).
        screen_reads: Vec<ImageId>,
    }
    impl Plan {
        /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, review of the second laptop build): a screen draw's read,
        /// kept once. Only membership matters to the cut, so the order that comes out is the same; with one push per
        /// draw a text run put the same glyph page in thousands of times and every block searched them all. Now the
        /// list holds the stretch's distinct images (a few glyph pages and pictures): the same id as the last one (a
        /// text run) costs one comparison, another is looked for in that short list. A small Vec, not a hash set: a
        /// handful of ids, compared without hashing on every draw.
        fn read(&mut self, id: Option<ImageId>) {
            if let Some(id) = id {
                if self.screen_reads.last() != Some(&id) && !self.screen_reads.contains(&id) {
                    self.screen_reads.push(id);
                }
            }
        }
        fn emit(&mut self) {
            self.out.extend(self.blocks.drain(..).map(|i| (i, false)));
            self.out.extend(self.screen.drain(..).map(|i| (i, true)));
            self.screen_reads.clear();
        }
        fn block(&mut self, block: Vec<usize>, writes: &[ImageId]) {
            if writes.iter().any(|w| self.screen_reads.contains(w)) {
                self.emit();
            }
            self.blocks.extend(block);
        }
    }
    let mut plan = Plan { out: Vec::with_capacity(commands.len()), ..Default::default() };
    // The open block: its commands and the images it writes.
    let mut open: Option<(Vec<usize>, Vec<ImageId>)> = None;
    for (i, c) in commands.iter().enumerate() {
        if let Some((block, writes)) = open.as_mut() {
            block.push(i);
            match c.cmd_type {
                CommandType::SetRenderTarget(RenderTarget::Screen) => {
                    let (block, writes) = open.take().expect("open");
                    plan.block(block, &writes);
                }
                CommandType::SetRenderTarget(RenderTarget::Image(id)) => writes.push(id),
                CommandType::RenderFilteredImage { target_image, .. } => writes.push(target_image),
                _ => {}
            }
            continue;
        }
        match c.cmd_type {
            CommandType::SetRenderTarget(RenderTarget::Image(id)) => open = Some((vec![i], vec![id])),
            CommandType::RenderFilteredImage { target_image, .. } => plan.block(vec![i], &[target_image]),
            _ => {
                plan.screen.push(i);
                plan.read(c.image);
                plan.read(c.glyph_texture.image_id());
            }
        }
    }
    if let Some((block, writes)) = open.take() {
        plan.block(block, &writes);
    }
    plan.emit();
    plan.out
}

/// Upper bound of `update_renderpass` calls (each takes at most one uniform record) for `commands`.
fn max_uniform_slots(commands: &[super::Command]) -> u64 {
    commands
        .iter()
        .map(|command| match command.cmd_type {
            super::CommandType::SetRenderTarget(_) => 0,
            super::CommandType::ClearRect { .. } => 1,
            super::CommandType::ConvexFill { .. } => 2 * command.drawables.len(),
            super::CommandType::ConcaveFill { .. } => 2 + command.drawables.len(),
            super::CommandType::Stroke { .. } => command.drawables.len(),
            super::CommandType::StencilStroke { .. } => 3,
            super::CommandType::Triangles { .. } => 1,
            super::CommandType::RenderFilteredImage { .. } => 2,
        } as u64)
        .sum()
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026): render pipelines compiled by every renderer of this process
/// (`WGPURenderer::pipelines_compiled`).
static PIPELINES_COMPILED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the time those compiles took, in nanoseconds
/// (`WGPURenderer::pipeline_compile_nanos`), and the key of each, in the order compiled
/// (`WGPURenderer::pipelines_compiled_keys`). A compile is rare (a renderer reaches a few dozen keys in its life),
/// so the lock and the clone cost nothing a frame could show.
static PIPELINE_COMPILE_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PIPELINE_KEYS: std::sync::Mutex<Vec<PipelineState>> = std::sync::Mutex::new(Vec::new());

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026): a compiled pipeline, kept as long as the renderer (upstream's
/// `accessed` flag, which aged the cache, is gone).
#[derive(Debug)]
struct CachedPipeline {
    pipeline: wgpu::RenderPipeline,
}

mod binding_cache;
use binding_cache::{sampler_slot, uniform_stride, PairCache, UniformRecords};
// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): pipelines prepared ahead of their first picture.
mod warm;
pub use warm::{WarmDraw, WarmJob, WarmKey, WarmTarget};

/// WGPU renderer.
#[derive(Debug)]
pub struct WGPURenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,

    shader_module: Rc<wgpu::ShaderModule>,

    screen_view: [f32; 2],

    /// The 1x1 texture bound where a draw has no image (its view keeps it alive).
    empty_view: wgpu::TextureView,
    stencil_buffer: Option<(wgpu::Texture, wgpu::TextureView)>,
    stencil_buffer_for_textures: HashMap<wgpu::Texture, (wgpu::Texture, wgpu::TextureView)>,
    viewport_bind_groups: HashMap<(u32, u32), wgpu::BindGroup>,
    bindings: BindingCache,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026): the kept vertex buffer (see `VertexBuffer`).
    vertices: VertexBuffer,
    // Falcon patch: a later successful flush must not present a partially drawn frame.
    buffer_refused: bool,
    // Falcon patch: only this renderer can borrow this source while it encodes passes.
    timestamps: PassTimestampTarget,

    bind_group_layout: wgpu::BindGroupLayout,
    viewport_bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026): every pipeline compiled, kept as long as the renderer and
    /// never pruned. A pipeline's key (`PipelineState`) takes few values in an app (its blend, target format,
    /// topology, cull and stencil state, all fixed per kind of draw), so the cache is bounded; dropping the pipelines
    /// a frame did not use made a hover, a menu or a panel that came back compile them again inside a frame.
    pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the pipelines a warm job is preparing for
    /// this renderer (`warm.rs`), until the job has finished and its last one is in the cache.
    warm: Option<std::sync::Arc<warm::Shared>>,
    /// The format of the screen this renderer last drew to (a warm key for the screen is made for it).
    screen_format: Option<wgpu::TextureFormat>,
}

// Falcon patch: consumed once by Slint at the end of a draw, including frames with several flushes.
impl crate::Canvas<WGPURenderer> {
    /// Falcon patch: install timestamps only when the caller is measuring this canvas's GPU device.
    pub fn pass_timestamp_target(&self, device: &wgpu::Device) -> Option<PassTimestampTarget> {
        (self.renderer.device == *device).then(|| self.renderer.timestamps.clone())
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): a job that compiles the pipelines of `keys`
    /// this renderer has not compiled yet, for the caller to run on a thread of its own (`warm.rs`). None: the
    /// renderer has drawn no picture yet (the screen's format is not known), every key is compiled already, or an
    /// earlier job has not finished. Not part of femtovg's API.
    #[doc(hidden)]
    pub fn warm_pipelines(&mut self, keys: &[WarmKey]) -> Option<WarmJob> {
        let r = &mut self.renderer;
        let screen = r.screen_format?;
        if r.warm.as_ref().is_some_and(|w| !w.take_into(&mut r.pipeline_cache.borrow_mut())) {
            return None;
        }
        let mut states: Vec<PipelineState> = Vec::new();
        {
            let cache = r.pipeline_cache.borrow();
            for key in keys {
                let state = key.state(screen);
                if !cache.contains_key(&state) && !states.contains(&state) {
                    states.push(state);
                }
            }
        }
        if states.is_empty() {
            r.warm = None;
            return None;
        }
        let shared = std::sync::Arc::new(warm::Shared::default());
        r.warm = Some(shared.clone());
        Some(WarmJob::new(shared, states, r.device.clone(), r.pipeline_layout.clone(), (*r.shader_module).clone()))
    }

    #[doc(hidden)]
    pub fn take_buffer_refusal(&mut self) -> bool {
        if !std::mem::take(&mut self.renderer.buffer_refused) {
            return false;
        }
        // Falcon patch: the dropped draws may have populated only part of a cached glyph sheet.
        self.glyph_atlas.clone().clear(self);
        true
    }
}

impl WGPURenderer {
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026): how many render pipelines every renderer of this process
    /// has compiled so far (`materialize`), for Falcon's rows (`native/platform-tests/backdrop.rs`). Not part of
    /// femtovg's API.
    #[doc(hidden)]
    pub fn pipelines_compiled() -> u64 {
        PIPELINES_COMPILED.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the time the pipelines counted by
    /// [`pipelines_compiled`](Self::pipelines_compiled) took to compile, in nanoseconds: time the drawing thread
    /// spent inside pictures. Not part of femtovg's API.
    #[doc(hidden)]
    pub fn pipeline_compile_nanos() -> u64 {
        PIPELINE_COMPILE_NANOS.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): how many pipelines warm jobs have compiled
    /// (`Canvas::warm_pipelines`): outside every picture, so not counted by
    /// [`pipelines_compiled`](Self::pipelines_compiled). Not part of femtovg's API.
    #[doc(hidden)]
    pub fn pipelines_prepared() -> u64 {
        warm::PREPARED.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Falcon patch (the same): the time those took on the jobs' threads, in nanoseconds.
    #[doc(hidden)]
    pub fn pipeline_prepare_nanos() -> u64 {
        warm::PREPARE_NANOS.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Falcon patch (the same): how many pipelines a draw compiled while a warm job was compiling the same one (the
    /// draw does not wait; the job's copy is dropped). Each is counted by
    /// [`pipelines_compiled`](Self::pipelines_compiled) too.
    #[doc(hidden)]
    pub fn pipelines_raced() -> u64 {
        warm::RACED.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the keys of the pipelines counted by
    /// [`pipelines_compiled`](Self::pipelines_compiled) from the `from`th on, each as one line of text
    /// (`PipelineState::describe`), for Falcon's rows and its first-use lane. Not part of femtovg's API.
    #[doc(hidden)]
    pub fn pipelines_compiled_keys(from: usize) -> Vec<String> {
        let keys = PIPELINE_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        keys.iter().skip(from).map(PipelineState::describe).collect()
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): turns off (false) or on again the recording of
    /// a flush's offscreen blocks ahead of its screen draws (`offscreen_first`), for every renderer of this process: Falcon's
    /// row compares the two orders' pixels. On by default; the app never calls it. Not part of femtovg's API.
    #[doc(hidden)]
    pub fn set_offscreen_first(on: bool) {
        OFFSCREEN_FIRST.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Falcon patch: compare the same command stream with the original shader-only clip in offscreen rows.
    #[doc(hidden)]
    pub fn set_hardware_scissor(on: bool) {
        HARDWARE_SCISSOR.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): what every renderer of this process has made
    /// so far (`RenderCounts`), for Falcon's rows. Not part of femtovg's API.
    #[doc(hidden)]
    pub fn render_counts() -> RenderCounts {
        RenderCounts {
            flushes: counts::get(&counts::FLUSHES),
            passes: counts::get(&counts::PASSES),
            buffers: counts::get(&counts::BUFFERS),
            copies: 0, // Falcon patch: no copy is recorded any more (`RenderCounts::copies`)
            output_views: counts::get(&counts::OUTPUT_VIEWS),
        }
    }

    /// Creates a new renderer for the device.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let module = wgpu::include_wgsl!("wgpu/shader.wgsl");
        let shader_module = Rc::new(device.create_shader_module(module));

        let texture_descriptor = wgpu::TextureDescriptor {
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            label: None,
            view_formats: &[],
        };
        let empty_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("empty"),
            view_formats: &[],
            ..texture_descriptor
        });

        queue.write_texture(
            empty_texture.as_image_copy(),
            &[255, 0, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            wgpu::Extent3d::default(),
        );

        let viewport_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bind Group Layout for Viewport uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(UNIFORM_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&viewport_bind_group_layout), Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let empty_view = empty_texture.create_view(&Default::default());
        let bindings = BindingCache::new(&device);

        Self {
            device,
            queue,

            shader_module,

            screen_view: [0.0, 0.0],

            empty_view,
            stencil_buffer: None,
            stencil_buffer_for_textures: HashMap::new(),
            viewport_bind_groups: HashMap::new(),
            bindings,
            vertices: VertexBuffer::default(),
            // Falcon patch: the first frame starts healthy.
            buffer_refused: false,
            timestamps: PassTimestampTarget::default(),
            bind_group_layout,
            viewport_bind_group_layout,
            pipeline_layout,
            pipeline_cache: Default::default(),
            warm: None,
            screen_format: None,
        }
    }

    fn new_image(&mut self, texture: Texture, info: ImageInfo) -> Image {
        let view = match &texture {
            Texture::Internal(texture) => {
                Some(texture.create_view(&Default::default()))
            }
            Texture::External(_) => None,
        };
        let uid = self.bindings.next_image_uid;
        self.bindings.next_image_uid += 1;
        Image {
            texture,
            view,
            uid,
            info,
            retired: self.bindings.retired_images.clone(),
        }
    }

    // Falcon patch: recording may stop at any target, before a refused object is used.
    fn encode_commands(
        &mut self,
        output: impl Into<WGPURenderOutput>,
        images: &mut ImageStore<Image>,
        verts: &[super::Vertex],
        commands: Vec<super::Command>,
    ) -> Result<Option<wgpu::CommandBuffer>, BufferRefused> {
        self.bindings.evict_retired();

        if commands.is_empty() {
            return Ok(None);
        }
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026): a flush with passes begins (for the optional timestamp
        // source; nothing without one).
        let mut source = self.timestamps.0.borrow_mut();
        if let Some(source) = source.as_deref_mut() {
            source.flush();
        }
        counts::add(&counts::FLUSHES); // Falcon patch: counted (`RenderCounts`)

        let uniform_slots = max_uniform_slots(&commands);
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): this flush's own range of the kept uniform
        // buffer (`reserve_uniforms`).
        let uniform_base = self.bindings.reserve_uniforms(&self.device, &self.queue, uniform_slots)?;

        let output = output.into();
        // Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the pipelines a warm job has finished
        // since the last flush go into the cache (a swap of a flag when there is none).
        self.screen_format = Some(output.format);
        if self.warm.as_ref().is_some_and(|w| w.take_into(&mut self.pipeline_cache.borrow_mut())) {
            self.warm = None;
        }

        self.screen_view[0] = output.width as f32;
        self.screen_view[1] = output.height as f32;

        let texture_view = output.view.clone();

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026): this flush's vertices (`verts` holds this flush's own,
        // the canvas clears them at every flush) go to their own range of the kept buffer, never mapped.
        let vertex_buffer = self.vertices.write(&self.device, &self.queue, bytemuck::cast_slice(verts))?;

        if let Some((stencil_buffer, _)) = &self.stencil_buffer {
            if stencil_buffer.width() != output.width || stencil_buffer.height() != output.height {
                self.stencil_buffer = None;
            }
        }

        let screen_stencil_view = self
            .stencil_buffer
            .get_or_insert_with(|| {
                let stencil_buffer = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Stencil buffer"),
                    size: wgpu::Extent3d {
                        width: output.width,
                        height: output.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Stencil8,
                    view_formats: &[],
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                });
                let stencil_view = stencil_buffer.create_view(&Default::default());
                (stencil_buffer, stencil_view)
            })
            .1
            .clone();

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the flush's encoder is labelled, so an error
        // raised in its `finish` (the laptop's "out of memory") names it in the app log; upstream's has no label.
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("falcon-ui-flush") });

        // The flush's uniform records must stay its own until its command buffer has run, also when that command
        // buffer is submitted later than the next flush. Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer
        // passes): they are written with `queue.write_buffer` into this flush's own range of the kept uniform buffer
        // (`reserve_uniforms`), which no later flush of the frame writes; before, into a staging buffer made for the
        // flush and copied into the buffer's start ahead of its passes (a buffer made and a copy recorded per flush).

        let mut render_pass_builder = RenderPassBuilder::new(
            source.as_deref_mut(),
            self.device.clone(),
            &self.queue,
            verts,
            &mut encoder,
            output.format,
            self.screen_view,
            self.viewport_bind_group_layout.clone(),
            &mut self.stencil_buffer_for_textures,
            &mut self.viewport_bind_groups,
            texture_view,
            screen_stencil_view,
            vertex_buffer,
        )?;
        // The flush starts on the screen. Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): its pass
        // is begun at the first draw that needs it (upstream began it here, empty when the first command switches to
        // an image).
        render_pass_builder.set_render_target_screen()?;

        let mut pipeline_and_bindgroup_mapper = CommandToPipelineAndBindGroupMapper::new(
            self.device.clone(),
            self.empty_view.clone(),
            self.shader_module.clone(),
            self.bind_group_layout.clone(),
            self.pipeline_layout.clone(),
            self.pipeline_cache.clone(),
            self.warm.clone(),
            &mut self.bindings,
            uniform_slots,
            uniform_base,
        );

        let mut current_render_target = RenderTarget::Screen;

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the order the commands are recorded in: the
        // flush's offscreen blocks first, then its screen draws, in one pass (`offscreen_first`); with the hidden
        // switch off (`WGPURenderer::set_offscreen_first`, Falcon's rows only), as they came.
        let order = if OFFSCREEN_FIRST.load(std::sync::atomic::Ordering::Relaxed) {
            offscreen_first(&commands)
        } else {
            (0..commands.len()).map(|i| (i, false)).collect()
        };
        let mut commands: Vec<Option<super::Command>> = commands.into_iter().map(Some).collect();

        // Falcon patch: a viewport can be refused after earlier passes in this flush were recorded.
        // Submit that valid prefix, including its uniform bytes and any timestamps already assigned to it.
        // Falcon patch: choose one scissor per command, before any part of its stencil, fringe or cover.
        let hardware_scissor = HARDWARE_SCISSOR.load(std::sync::atomic::Ordering::Relaxed);
        let recorded = order.into_iter().try_for_each(|(index, screen_draw)| {
            let command = commands[index].take().expect("the order names each command once");
            // A screen draw after a block that never went back to the screen (a flush that ends inside one).
            if screen_draw && current_render_target != RenderTarget::Screen {
                current_render_target = RenderTarget::Screen;
                render_pass_builder.set_render_target_screen()?;
            }
            if hardware_scissor
                && !matches!(command.cmd_type, super::CommandType::SetRenderTarget(_) | super::CommandType::RenderFilteredImage { .. })
            {
                render_pass_builder.set_scissor(command_scissor(&command, render_pass_builder.viewport));
            }
            match command.cmd_type {
                super::CommandType::SetRenderTarget(render_target) => {
                    current_render_target = render_target;
                    match render_target {
                        RenderTarget::Screen => {
                            render_pass_builder.set_render_target_screen()?;
                        }
                        RenderTarget::Image(image_id) => {
                            render_pass_builder.set_render_target_image(images, image_id, wgpu::LoadOp::Load)?;
                        }
                    }
                }
                super::CommandType::ClearRect { color } => {
                    clear_rect(
                        images,
                        color,
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                    );
                }
                super::CommandType::ConvexFill { ref params } => {
                    convex_fill(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                super::CommandType::ConcaveFill {
                    ref stencil_params,
                    ref fill_params,
                } => {
                    concave_fill(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        stencil_params,
                        images,
                        fill_params,
                    );
                }
                super::CommandType::Stroke { params } => {
                    stroke(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                super::CommandType::StencilStroke { params1, params2 } => {
                    stencil_stroke(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params2,
                        images,
                        params1,
                    );
                }
                super::CommandType::Triangles { ref params } => {
                    triangles(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                super::CommandType::RenderFilteredImage { target_image, filter } => match filter {
                    crate::ImageFilter::GaussianBlur { sigma } => {
                        gaussian_blur_filter(
                            &self.device,
                            &mut current_render_target,
                            images,
                            command,
                            sigma,
                            &mut render_pass_builder,
                            &mut pipeline_and_bindgroup_mapper,
                            target_image,
                        )?;
                    }
                },
            }
            Ok::<(), BufferRefused>(())
        });
        if recorded.is_err() {
            self.buffer_refused = true;
        }

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): this flush's records, into its own range
        // (they land at the next submit, before this command buffer runs).
        let uniform_bytes = pipeline_and_bindgroup_mapper.uniforms.bytes();
        if !uniform_bytes.is_empty() {
            let buffer = pipeline_and_bindgroup_mapper.bindings.uniform_buffer.as_ref().expect("reserved above");
            self.queue.write_buffer(buffer, uniform_base, uniform_bytes);
        }
        let uniform_used = uniform_bytes.len() as u64;
        drop(pipeline_and_bindgroup_mapper);
        self.bindings.uniform_offset = uniform_base + uniform_used;

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the last target's pass ends (a pass asked to
        // clear that was never drawn into is begun and ended, so its clear happens).
        render_pass_builder.leave_target();
        drop(render_pass_builder);

        let command_buffer = encoder.finish();

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026): upstream pruned the pipeline cache here, dropping every
        // pipeline not used since the flush before; the cache is kept whole (see `pipeline_cache`).

        Ok(Some(command_buffer))
    }
}

impl Renderer for WGPURenderer {
    type Image = Image;
    type NativeTexture = wgpu::Texture;
    type ExternalTexture = wgpu::ExternalTexture;
    type RenderOutput = WGPURenderOutput;
    type CommandBuffer = Option<wgpu::CommandBuffer>;

    fn set_size(&mut self, _width: u32, _height: u32, _dpi: f32) {}

    fn render(
        &mut self,
        output: impl Into<Self::RenderOutput>,
        images: &mut crate::image::ImageStore<Self::Image>,
        verts: &[super::Vertex],
        commands: Vec<super::Command>,
    ) -> Self::CommandBuffer {
        // Falcon patch: latch a refusal across later successful flushes until Slint checks this frame.
        // Each final flush releases both cursors even if recording stopped part way through.
        let result = self.encode_commands(output, images, verts, commands);
        if !crate::PARTIAL_FLUSH.load(std::sync::atomic::Ordering::Relaxed) {
            self.vertices.end_frame();
            self.bindings.end_frame_uniforms();
        }
        match result {
            Ok(commands) => commands,
            Err(BufferRefused) => {
                self.buffer_refused = true;
                None
            }
        }
    }

    fn alloc_image(&mut self, info: crate::ImageInfo) -> Result<Self::Image, crate::ErrorKind> {
        let texture = Texture::Internal(self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: info.width() as u32,
                    height: info.height() as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: match info.format() {
                    crate::PixelFormat::Rgb8 => wgpu::TextureFormat::Rgba8Unorm,
                    crate::PixelFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
                    crate::PixelFormat::Gray8 => wgpu::TextureFormat::R8Unorm,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            }));
        Ok(self.new_image(texture, info))
    }

    fn create_image_from_native_texture(
        &mut self,
        native_texture: Self::NativeTexture,
        info: crate::ImageInfo,
    ) -> Result<Self::Image, crate::ErrorKind> {
        Ok(self.new_image(Texture::Internal(native_texture), info))
    }

    fn create_image_from_external_texture(
        &mut self,
        external_texture: Self::ExternalTexture,
        info: crate::ImageInfo,
    ) -> Result<Self::Image, crate::ErrorKind> {
        Ok(self.new_image(Texture::External(external_texture), info))
    }

    fn update_image(
        &mut self,
        image: &mut Self::Image,
        data: crate::ImageSource,
        x: usize,
        y: usize,
    ) -> Result<(), crate::ErrorKind> {
        #[cfg(target_arch = "wasm32")]
        if let crate::ImageSource::HtmlImageElement(htmlimage) = data {
            let Texture::Internal(texture) = &image.texture else {
                return Err(crate::ErrorKind::UnsupportedOperation);
            };
            self.queue.copy_external_image_to_texture(
                &wgpu::CopyExternalImageSourceInfo {
                    source: wgpu::ExternalImageSource::HTMLImageElement(htmlimage.clone()),
                    origin: wgpu::Origin2d::ZERO,
                    flip_y: false,
                },
                wgpu::CopyExternalImageDestInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: x as u32,
                        y: y as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                    color_space: wgpu::PredefinedColorSpace::Srgb,
                    premultiplied_alpha: true,
                },
                wgpu::Extent3d {
                    width: data.dimensions().width as _,
                    height: data.dimensions().height as _,
                    depth_or_array_layers: 1,
                },
            );
            return Ok(());
        }

        use rgb::ComponentBytes;

        let converted_rgba;
        let (bytes, bpp) = match data {
            crate::ImageSource::Rgb(img) => {
                converted_rgba = img
                    .pixels()
                    .map(|rgb| rgb::Rgba {
                        r: rgb.r,
                        g: rgb.g,
                        b: rgb.b,
                        a: 255,
                    })
                    .collect::<Vec<_>>();
                (converted_rgba.as_bytes(), 4)
            }
            crate::ImageSource::Rgba(img) => (img.buf().as_bytes(), 4),
            crate::ImageSource::Gray(img) => (img.buf().as_bytes(), 1),
            #[cfg(target_arch = "wasm32")]
            crate::ImageSource::HtmlImageElement(..) => {
                unreachable!()
            }
        };

        if let Texture::Internal(texture) = &image.texture {
            let mut target = texture.as_image_copy();
            target.origin.x = x as _;
            target.origin.y = y as _;

            self.queue.write_texture(
                target,
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpp * data.dimensions().width as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: data.dimensions().width as _,
                    height: data.dimensions().height as _,
                    depth_or_array_layers: 1,
                },
            );
        }
        Ok(())
    }

    fn delete_image(&mut self, image: Self::Image, _image_id: crate::ImageId) {
        if let Texture::Internal(texture) = &image.texture {
            self.stencil_buffer_for_textures.remove(texture);
        }
        drop(image);
        // Its bind groups go now, not at the next flush: a window that draws nothing more for a
        // while (minimised) would otherwise keep the deleted texture's memory until it draws again.
        self.bindings.evict_retired();
    }

    fn screenshot(&mut self) -> Result<imgref::ImgVec<rgb::RGBA8>, crate::ErrorKind> {
        return Err(crate::ErrorKind::UnsupportedOperation);
    }
}

fn gaussian_blur_filter(
    device: &wgpu::Device,
    current_render_target: &mut RenderTarget,
    images: &mut ImageStore<Image>,
    command: super::Command,
    sigma: f32,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    target_image: ImageId,
) -> Result<(), BufferRefused> {
    // Falcon patch: both blur targets and the restored target can require a new viewport.
    let blend_state = blend_state(&command).into();

    let previous_render_target = *current_render_target;

    let source_image = images.get(command.image.unwrap()).unwrap();

    let image_paint = crate::Paint::image(
        command.image.unwrap(),
        0.,
        0.,
        source_image.info.width() as _,
        source_image.info.height() as _,
        0.,
        1.,
    );

    let mut blur_params = Params::new(
        images,
        &Default::default(),
        &image_paint.flavor,
        &Default::default(),
        &Scissor::default(),
        0.,
        0.,
        0.,
    );
    blur_params.shader_type = ShaderType::FilterImage;

    let gauss_coeff_x = 1. / ((2. * std::f32::consts::PI).sqrt() * sigma);
    let gauss_coeff_y = f32::exp(-0.5 / (sigma * sigma));
    let gauss_coeff_z = gauss_coeff_y * gauss_coeff_y;

    blur_params.image_blur_filter_coeff[0] = gauss_coeff_x;
    blur_params.image_blur_filter_coeff[1] = gauss_coeff_y;
    blur_params.image_blur_filter_coeff[2] = gauss_coeff_z;

    blur_params.image_blur_filter_direction = [1.0, 0.0];
    // Falcon (FALCON-CHANGES.md, "the blur filter's whole bell"): the whole sigma; the shader takes its taps out to
    // 3 sigma, at most 96 a side (`shader.wgsl`, `renderFilteredImage`). Upstream caps the sigma at 8 for GLES 2.0's
    // fixed loop limit and cuts the bell at 1.5 sigma, so a blur ended abruptly with squarish corners.
    blur_params.image_blur_filter_sigma = sigma;

    let horizontal_blur_buffer = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("blur horizontal"),
        size: wgpu::Extent3d {
            width: source_image.info.width() as _,
            height: source_image.info.height() as _,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: match source_image.info.format() {
            crate::PixelFormat::Rgb8 => wgpu::TextureFormat::Rgba8Unorm,
            crate::PixelFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
            crate::PixelFormat::Gray8 => wgpu::TextureFormat::R8Unorm,
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    render_pass_builder.set_render_target_texture(
        &horizontal_blur_buffer,
        None,
        wgpu::LoadOp::Clear(wgpu::Color::default()),
    )?;

    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &blur_params,
            images,
            command.image.map(ImageOrTexture::Image),
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }

    render_pass_builder.set_render_target_image(images, target_image, wgpu::LoadOp::Clear(wgpu::Color::default()))?;

    blur_params.image_blur_filter_direction = [0.0, 1.0];

    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &blur_params,
            images,
            Some(ImageOrTexture::Texture(horizontal_blur_buffer)),
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }

    *current_render_target = previous_render_target;
    match *current_render_target {
        RenderTarget::Screen => {
            render_pass_builder.set_render_target_screen()?;
        }
        RenderTarget::Image(image_id) => {
            render_pass_builder.set_render_target_image(images, image_id, wgpu::LoadOp::Load)?;
        }
    }
    Ok(())
}

fn triangles(
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: &Params,
    images: &mut ImageStore<Image>,
) {
    let Some((start, count)) = command.triangles_verts else {
        return;
    };
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state(command).into(),
        wgpu::PrimitiveTopology::TriangleList,
        StencilTest::Disabled,
        Some(wgpu::Face::Back),
        params,
        images,
        command.image.map(ImageOrTexture::Image),
        command.glyph_texture,
    );
    render_pass_builder.draw(start as u32..(start + count) as u32);
}

fn stencil_stroke(
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params2: Params,
    images: &mut ImageStore<Image>,
    params1: Params,
) {
    if !command
        .drawables
        .iter()
        .any(|drawable: &super::Drawable| drawable.stroke_verts.is_some())
    {
        return;
    }

    let blend_state = blend_state(command).into();

    // Fill the stroke base without overlap

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::IncrementClamp,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::IncrementClamp,
                },
                read_mask: !0,
                write_mask: !0,
            },
            stencil_reference: 0,
        },
        Some(wgpu::Face::Back),
        &params2,
        images,
        command.image.map(ImageOrTexture::Image),
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }

    // Draw anti-aliased pixels.

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                read_mask: !0,
                write_mask: !0,
            },
            stencil_reference: 0,
        },
        Some(wgpu::Face::Back),
        &params1,
        images,
        command.image.map(ImageOrTexture::Image),
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }

    // clear stencil buffer

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Always,
                    fail_op: wgpu::StencilOperation::Zero,
                    depth_fail_op: wgpu::StencilOperation::Zero,
                    pass_op: wgpu::StencilOperation::Zero,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Always,
                    fail_op: wgpu::StencilOperation::Zero,
                    depth_fail_op: wgpu::StencilOperation::Zero,
                    pass_op: wgpu::StencilOperation::Zero,
                },
                read_mask: !0,
                write_mask: !0,
            },
            stencil_reference: 0,
        },
        Some(wgpu::Face::Back),
        &params1,
        images,
        command.image.map(ImageOrTexture::Image),
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }
}

fn stroke(
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: Params,
    images: &mut ImageStore<Image>,
) {
    for drawable in &command.drawables {
        let Some((start, count)) = drawable.stroke_verts else {
            continue;
        };
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state(command).into(),
            wgpu::PrimitiveTopology::TriangleStrip,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &params,
            images,
            command.image.map(ImageOrTexture::Image),
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

fn concave_fill(
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    stencil_params: &Params,
    images: &mut ImageStore<Image>,
    fill_params: &Params,
) {
    if command.drawables.iter().any(|drawable| drawable.fill_verts.is_some()) {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            None,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Enabled {
                stencil_state: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::IncrementWrap,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::DecrementWrap,
                    },
                    read_mask: !0,
                    write_mask: !0,
                },
                stencil_reference: 0,
            },
            None,
            stencil_params,
            images,
            None,
            GlyphTexture::None,
        );

        for drawable in &command.drawables {
            if let Some((start, count)) = drawable.fill_verts {
                render_pass_builder.draw(start as u32..(start + count) as u32);
            }
        }
    }

    let blend_state = blend_state(command);

    if command.drawables.iter().any(|drawable| drawable.stroke_verts.is_some()) {
        for drawable in &command.drawables {
            // draw fringes
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state.into(),
                wgpu::PrimitiveTopology::TriangleStrip,
                StencilTest::Enabled {
                    stencil_state: wgpu::StencilState {
                        front: wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Equal,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: wgpu::StencilOperation::Keep,
                        },
                        back: wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Equal,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: wgpu::StencilOperation::Keep,
                        },
                        read_mask: match command.fill_rule {
                            FillRule::NonZero => 0xff,
                            FillRule::EvenOdd => 0x1,
                        },
                        write_mask: match command.fill_rule {
                            FillRule::NonZero => 0xff,
                            FillRule::EvenOdd => 0x1,
                        },
                    },
                    stencil_reference: 0,
                },
                Some(wgpu::Face::Back),
                fill_params,
                images,
                command.image.map(ImageOrTexture::Image),
                command.glyph_texture,
            );

            if let Some((start, count)) = drawable.stroke_verts {
                render_pass_builder.draw(start as u32..(start + count) as u32);
            }
        }
    }

    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state.into(),
            wgpu::PrimitiveTopology::TriangleStrip,
            StencilTest::Enabled {
                stencil_state: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Zero,
                        depth_fail_op: wgpu::StencilOperation::Zero,
                        pass_op: wgpu::StencilOperation::Zero,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Zero,
                        depth_fail_op: wgpu::StencilOperation::Zero,
                        pass_op: wgpu::StencilOperation::Zero,
                    },
                    read_mask: match command.fill_rule {
                        FillRule::NonZero => 0xff,
                        FillRule::EvenOdd => 0x1,
                    },
                    write_mask: match command.fill_rule {
                        FillRule::NonZero => 0xff,
                        FillRule::EvenOdd => 0x1,
                    },
                },
                stencil_reference: 0,
            },
            Some(wgpu::Face::Back),
            fill_params,
            images,
            command.image.map(ImageOrTexture::Image),
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

fn convex_fill(
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: &Params,
    images: &mut ImageStore<Image>,
) {
    let blend_state = blend_state(command).into();

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.fill_verts {
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state,
                wgpu::PrimitiveTopology::TriangleList,
                StencilTest::Disabled,
                Some(wgpu::Face::Back),
                params,
                images,
                command.image.map(ImageOrTexture::Image),
                command.glyph_texture,
            );
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }

        if let Some((start, count)) = drawable.stroke_verts {
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state,
                wgpu::PrimitiveTopology::TriangleStrip,
                StencilTest::Disabled,
                Some(wgpu::Face::Back),
                params,
                images,
                command.image.map(ImageOrTexture::Image),
                command.glyph_texture,
            );
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }
}

fn clear_rect(
    images: &mut ImageStore<Image>,
    color: crate::Color,
    command: &super::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
) {
    let mut params = Params::new(
        images,
        &Default::default(),
        &crate::paint::PaintFlavor::Color(color),
        &Default::default(),
        &Scissor::default(),
        0.,
        0.,
        0.,
    );
    params.shader_type = ShaderType::FillColorUnclipped;
    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled, // ### clear stencil mask
            None,
            &params,
            images,
            None,
            Default::default(),
        );

        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

#[derive(Clone, PartialEq, Debug)]
enum StencilTest {
    Disabled,
    Enabled {
        stencil_state: wgpu::StencilState,
        stencil_reference: u32,
    },
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct PipelineState {
    // Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): upstream's key also held the draw's shader
    // type and whether it reads a glyph page. Neither changes the pipeline (`materialize` reads neither: the one
    // fragment shader picks its branch from a uniform), so each of them compiled its own copy of the same pipeline.
    render_to_texture: bool,
    color_target_state: wgpu::ColorTargetState,
    primitive_topology: wgpu::PrimitiveTopology,
    cull_mode: Option<wgpu::Face>,
    stencil_state: Option<wgpu::StencilState>,
}

impl PipelineState {
    fn new(
        color_blend: Option<wgpu::BlendState>,
        stencil_test: StencilTest,
        format: wgpu::TextureFormat,
        render_to_texture: bool,
        primitive_topology: wgpu::PrimitiveTopology,
        cull_mode: Option<wgpu::Face>,
        has_stencil_buffer: bool,
    ) -> Self {
        let (stencil_state, color_target_state) = match &stencil_test {
            StencilTest::Enabled { stencil_state, .. } => (
                stencil_state.clone(),
                wgpu::ColorTargetState {
                    format,
                    blend: color_blend,
                    write_mask: if color_blend.is_some() {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                },
            ),
            StencilTest::Disabled => (
                wgpu::StencilState {
                    front: wgpu::StencilFaceState::IGNORE,
                    back: wgpu::StencilFaceState::IGNORE,
                    read_mask: !0,
                    write_mask: !0,
                },
                wgpu::ColorTargetState {
                    format,
                    blend: color_blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
            ),
        };
        Self {
            render_to_texture,
            color_target_state,
            primitive_topology,
            cull_mode,
            stencil_state: has_stencil_buffer.then_some(stencil_state),
        }
    }

    /// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the key as one line of text, the same for
    /// the same key in every run (`WGPURenderer::pipelines_compiled_keys`).
    fn describe(&self) -> String {
        let blend = |b: &wgpu::BlendComponent| format!("{:?}+{:?}", b.src_factor, b.dst_factor);
        let face = |f: &wgpu::StencilFaceState| format!("{:?}:{:?}/{:?}/{:?}", f.compare, f.fail_op, f.depth_fail_op, f.pass_op);
        format!(
            "target={} {:?} blend={} write={:#x} {:?} cull={:?} stencil={}",
            if self.render_to_texture { "image" } else { "screen" },
            self.color_target_state.format,
            self.color_target_state.blend.as_ref().map_or("none".to_owned(), |b| format!("{},{}", blend(&b.color), blend(&b.alpha))),
            self.color_target_state.write_mask.bits(),
            self.primitive_topology,
            self.cull_mode,
            self.stencil_state.as_ref().map_or("no-buffer".to_owned(), |s| format!(
                "front {} back {} read={:#x} write={:#x}",
                face(&s.front),
                face(&s.back),
                s.read_mask,
                s.write_mask
            )),
        )
    }

    fn materialize(
        &self,
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        shader_module: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        let vertex_entry_point = if self.render_to_texture {
            "vs_main_texture"
        } else {
            "vs_main"
        };

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader_module,
                entry_point: Some(vertex_entry_point),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader_module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(self.color_target_state.clone())],
            }),
            primitive: wgpu::PrimitiveState {
                topology: self.primitive_topology,
                front_face: if self.render_to_texture {
                    wgpu::FrontFace::Cw
                } else {
                    wgpu::FrontFace::Ccw
                },
                cull_mode: self.cull_mode,
                ..Default::default()
            },
            depth_stencil: self
                .stencil_state
                .as_ref()
                .map(|stencil_state| wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Stencil8,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: stencil_state.clone(),
                    bias: Default::default(),
                }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

#[derive(Clone, PartialEq)]
enum ImageOrTexture {
    Image(ImageId),
    Texture(wgpu::Texture),
}

struct RenderPassBuilder<'a> {
    // Falcon patch: this flush only borrows its own renderer's source.
    source: Option<&'a mut (dyn PassTimestamps + 'static)>,
    device: wgpu::Device,
    encoder: &'a mut wgpu::CommandEncoder,
    surface_view: wgpu::TextureView,
    surface_format: wgpu::TextureFormat,
    texture_view: wgpu::TextureView,
    stencil_view: Option<wgpu::TextureView>,
    viewport: [f32; 2],
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026): the flush's range of the kept vertex buffer (None: no
    /// vertices), and the queue its viewport uniforms are written through.
    vertex_buffer: Option<(wgpu::Buffer, std::ops::Range<u64>)>,
    queue: &'a wgpu::Queue,
    rendering_to_texture: bool,
    viewport_bind_group_layout: wgpu::BindGroupLayout,
    /// The (bind-group key, dynamic offset) bound at group 1 in the current pass; `None` after a
    /// pass starts or after an uncached bind group.
    bound_group1: Option<((u64, u64), u32)>,
    rpass: Option<wgpu::RenderPass<'a>>,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the current target's pass is not begun yet;
    /// its load op. A target switch only records the target (view, stencil, viewport, load); the pass is begun at
    /// the first draw or clear that needs it (`ensure_pass`). Upstream began one at every switch, also when the next
    /// command switched again: an empty pass, two raw command buffers and a load and a store of the whole target.
    pending: Option<wgpu::LoadOp<wgpu::Color>>,
    screen_stencil_view: wgpu::TextureView,
    screen_view: [f32; 2],
    screen_surface_format: wgpu::TextureFormat,
    stencil_buffer_for_textures: &'a mut HashMap<wgpu::Texture, (wgpu::Texture, wgpu::TextureView)>,
    viewport_bind_groups: &'a mut HashMap<(u32, u32), wgpu::BindGroup>,
    viewport_bind_group: wgpu::BindGroup,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the flush's vertices (for a draw's covered
    /// area), and the open pass's counts, only while a timestamp source is set (None otherwise: one branch per draw).
    verts: &'a [super::Vertex],
    stats: Option<PassStats>,
    // Falcon patch: exclusive bounds in canvas coordinates. None is the full target, wgpu's pass default.
    scissor: Option<[u32; 4]>,
}

impl<'a> RenderPassBuilder<'a> {
    fn new(
        source: Option<&'a mut (dyn PassTimestamps + 'static)>,
        device: wgpu::Device,
        queue: &'a wgpu::Queue,
        verts: &'a [super::Vertex],
        encoder: &'a mut wgpu::CommandEncoder,
        screen_surface_format: wgpu::TextureFormat,
        screen_view: [f32; 2],
        viewport_bind_group_layout: wgpu::BindGroupLayout,
        stencil_buffer_for_textures: &'a mut HashMap<wgpu::Texture, (wgpu::Texture, wgpu::TextureView)>,
        viewport_bind_groups: &'a mut HashMap<(u32, u32), wgpu::BindGroup>,
        texture_view: wgpu::TextureView,
        screen_stencil_view: wgpu::TextureView,
        vertex_buffer: Option<(wgpu::Buffer, std::ops::Range<u64>)>,
    ) -> Result<Self, BufferRefused> {
        // Falcon patch: abort before any pass can bind a refused viewport.
        let viewport_bind_group =
            Self::viewport_bind_group(viewport_bind_groups, &device, queue, &screen_view, &viewport_bind_group_layout)?;
        Ok(Self {
            source,
            device: device.clone(),
            encoder,
            surface_view: texture_view.clone(),
            surface_format: screen_surface_format,
            texture_view,
            stencil_view: Some(screen_stencil_view.clone()),
            viewport: screen_view,
            vertex_buffer,
            queue,
            rendering_to_texture: false,
            viewport_bind_group_layout,
            bound_group1: None,
            rpass: None,
            pending: None,
            screen_stencil_view,
            screen_view,
            screen_surface_format,
            stencil_buffer_for_textures,
            viewport_bind_groups,
            viewport_bind_group,
            verts,
            stats: None,
            scissor: None,
        })
    }

    fn set_viewport(&mut self, viewport: [f32; 2]) -> Result<(), BufferRefused> {
        if self.viewport == viewport {
            return Ok(());
        }
        self.viewport = viewport;
        self.viewport_bind_group = Self::viewport_bind_group(
            self.viewport_bind_groups,
            &self.device,
            self.queue,
            &self.viewport,
            &self.viewport_bind_group_layout,
        )?;
        Ok(())
    }

    /// Falcon patch (M1B): one viewport uniform and bind group per target size, kept (a handful of
    /// sizes: the window and the layer sizes), instead of a new pair at every target switch.
    fn viewport_bind_group(
        cache: &mut HashMap<(u32, u32), wgpu::BindGroup>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: &[f32; 2],
        viewport_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Result<wgpu::BindGroup, BufferRefused> {
        let key = (viewport[0].to_bits(), viewport[1].to_bits());
        if let Some(bind_group) = cache.get(&key) {
            return Ok(bind_group.clone());
        }
        if cache.len() >= 64 {
            cache.clear();
        }
        let bind_group = Self::create_viewport_bind_group(device, queue, viewport, viewport_bind_group_layout)?;
        cache.insert(key, bind_group.clone());
        Ok(bind_group)
    }

    fn create_viewport_bind_group(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: &[f32; 2],
        viewport_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Result<wgpu::BindGroup, BufferRefused> {
        // WebGL requires 16 byte alignment for uniforms, so pad accordingly.
        let viewport_padded: [f32; 4] = [viewport[0], viewport[1], 0.0, 0.0];

        // Falcon patch (FALCON-CHANGES.md, 18 November 2026): made unmapped and written through the queue (it
        // lands at the next submit, before the draws that read it), not `create_buffer_init`: on a lost device a
        // buffer mapped at creation is invalid and wgpu panics reading its mapping.
        counts::add(&counts::BUFFERS); // Falcon patch: counted (`RenderCounts`)
        // Falcon patch: cache only a validated buffer and its bind group.
        let view_buf = checked_buffer(device, queue, &wgpu::BufferDescriptor {
            label: Some("Vertex Uniform Buffer for Viewport"),
            size: std::mem::size_of_val(&viewport_padded) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })?;
        queue.write_buffer(&view_buf, 0, bytemuck::cast_slice(&viewport_padded));

        let viewport_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: viewport_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buf.as_entire_binding(),
            }],
            label: None,
        });

        Ok(viewport_bind_group)
    }

    fn set_render_target_texture(
        &mut self,
        texture: &wgpu::Texture,
        stencil_buffer: Option<wgpu::Texture>,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<(), BufferRefused> {
        let view = texture.create_view(&Default::default());
        let stencil_view = stencil_buffer.map(|stencil_buffer| {
            stencil_buffer.create_view(&Default::default())
        });
        self.set_render_target_view(view, texture, stencil_view, load)
    }

    fn set_render_target_view(
        &mut self,
        view: wgpu::TextureView,
        texture: &wgpu::Texture,
        stencil_view: Option<wgpu::TextureView>,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<(), BufferRefused> {
        self.leave_target(); // Falcon patch (fewer passes): see `pending`
        self.texture_view = view;
        self.set_viewport([texture.width() as f32, texture.height() as f32])?;
        self.stencil_view = stencil_view;
        self.surface_format = texture.format();
        self.rendering_to_texture = true;

        self.pending = Some(load); // Falcon patch (fewer passes): begun at the first draw (`ensure_pass`)
        Ok(())
    }

    fn set_render_target_image(
        &mut self,
        images: &mut ImageStore<Image>,
        image_id: ImageId,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<(), BufferRefused> {
        let image = images.get(image_id).unwrap();

        if let (Texture::Internal(texture), Some(view)) = (&image.texture, &image.view) {
            let stencil_view = self
                .stencil_buffer_for_textures
                .entry(texture.clone())
                .or_insert_with(|| {
                    let stencil_buffer = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("Stencil buffer"),
                        size: wgpu::Extent3d {
                            width: texture.width(),
                            height: texture.height(),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Stencil8,
                        view_formats: &[],
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    });
                    let stencil_view = stencil_buffer.create_view(&Default::default());
                    (stencil_buffer, stencil_view)
                })
                .1
                .clone();

            self.set_render_target_view(view.clone(), &texture.clone(), Some(stencil_view), load)?;
        }
        Ok(())
    }

    fn set_render_target_screen(&mut self) -> Result<(), BufferRefused> {
        self.leave_target(); // Falcon patch (fewer passes): see `pending`
        self.texture_view = self.surface_view.clone();
        self.stencil_view = Some(self.screen_stencil_view.clone());
        self.set_viewport(self.screen_view)?;
        self.surface_format = self.screen_surface_format;
        self.rendering_to_texture = false;

        self.pending = Some(wgpu::LoadOp::Load); // Falcon patch (fewer passes): begun at the first draw
        Ok(())
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the current target is left. Its open pass
    /// ends; a pass asked for with a CLEAR that nothing was drawn into is begun and ended now, so the clear happens;
    /// a pass that loads and was never drawn into is never begun (it would write nothing).
    fn leave_target(&mut self) {
        if matches!(self.pending, Some(wgpu::LoadOp::Clear(_))) {
            self.begin_pass();
        }
        self.end_pass();
        self.pending = None;
        self.scissor = None; // Falcon patch: a new pass starts without a hardware scissor.
    }

    // Falcon patch: no extra pass for an empty command and no GPU command for consecutive equal scissors.
    fn set_scissor(&mut self, rect: Option<[u32; 4]>) {
        if self.scissor != rect {
            self.scissor = rect;
            self.bind_scissor();
        }
    }

    fn bind_scissor(&mut self) {
        if let Some(pass) = self.rpass.as_mut() {
            let [w, h] = self.viewport.map(|n| n as u32);
            let [l, t, r, b] = self.scissor.unwrap_or([0, 0, w, h]);
            // Falcon patch: vs_main_texture turns the canvas upside down on image targets.
            pass.set_scissor_rect(l, if self.rendering_to_texture { h - b } else { t }, r - l, b - t);
        }
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the open pass ends; with a timestamp source,
    /// the source is told what it drew.
    fn end_pass(&mut self) {
        drop(self.rpass.take());
        if let Some(st) = self.stats.take() {
            if let Some(source) = self.source.as_deref_mut() {
                source.pass_ended(&st.info);
            }
        }
    }

    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): the current target's pass, begun now if it is
    /// only pending (called by every draw and clear before it records into the pass).
    fn ensure_pass(&mut self) {
        if self.rpass.is_none() {
            self.begin_pass();
        }
    }

    /// Begins the current target's pass with its pending load op, and sets what every draw after a target switch
    /// starts from (the vertex range, the viewport, the viewport's bind group; nothing bound at group 1). Upstream's
    /// `recreate_render_pass`, which every target switch called at once; Falcon patch (fewer passes): called at the
    /// first draw instead (`ensure_pass`), or by `leave_target` for a clear.
    fn begin_pass(&mut self) {
        let load = self.pending.take().unwrap_or(wgpu::LoadOp::Load);
        self.end_pass();
        let stencil_view = self.stencil_view.clone();
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026): the optional timestamp source's writes for this pass
        // (None without a source: upstream's `timestamp_writes: None`). Asked only for a pass really begun. With a source
        // (the laptop log) the pass's counts are kept too, for `PassTimestamps::pass_ended`.
        let stamps = if let Some(source) = self.source.as_deref_mut() {
            self.stats = Some(PassStats {
                info: PassInfo {
                    image: self.rendering_to_texture,
                    width: self.viewport[0] as u32,
                    height: self.viewport[1] as u32,
                    clear: matches!(load, wgpu::LoadOp::Clear(_)),
                    ..PassInfo::default()
                },
                kind: 0,
                stencil: false,
            });
            source.pass()
        } else {
            None
        };
        counts::add(&counts::PASSES); // Falcon patch: counted (`RenderCounts`)

        let mut rpass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.texture_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: stencil_view
                .as_ref()
                .map(|view| wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                }),
            timestamp_writes: stamps.as_ref().map(|(set, start, end)| wgpu::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(*start),
                end_of_pass_write_index: Some(*end),
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // A wgpu buffer slice of length 0 is invalid and panics (a flush without vertices has no range).
        if let Some((buffer, range)) = &self.vertex_buffer {
            rpass.set_vertex_buffer(0, buffer.slice(range.clone()));
        }
        rpass.set_viewport(0., 0., self.viewport[0], self.viewport[1], 0., 0.);
        self.bound_group1 = None;
        rpass.set_bind_group(0, &self.viewport_bind_group, &[]);
        self.rpass = Some(rpass.forget_lifetime());
        if self.scissor.is_some() {
            self.bind_scissor(); // Falcon patch: apply a first command's scissor now that its pass exists.
        }
    }

    fn draw(&mut self, vertices: std::ops::Range<u32>) {
        self.ensure_pass(); // Falcon patch (fewer passes): see `pending`
        // Falcon patch (the laptop log): counted only while a timestamp source is set (`stats`).
        let verts = self.verts;
        if let Some(st) = self.stats.as_mut() {
            st.note(verts, &vertices, self.scissor);
        }
        self.rpass.as_mut().unwrap().draw(vertices, 0..1);
    }
}

struct CommandToPipelineAndBindGroupMapper<'c> {
    device: wgpu::Device,
    empty_view: wgpu::TextureView,
    shader_module: Rc<wgpu::ShaderModule>,

    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
    /// Falcon patch (first-use work): the renderer's warm job, while it has one (`warm.rs`).
    warm: Option<std::sync::Arc<warm::Shared>>,
    pipeline_layout: wgpu::PipelineLayout,

    bindings: &'c mut BindingCache,
    /// This flush's uniform records, one per `uniform_stride` bytes (written to the GPU after recording).
    uniforms: UniformRecords,
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): where this flush's range of the kept uniform
    /// buffer starts; added to every record's offset in the flush.
    uniform_base: u32,
}

impl<'c> CommandToPipelineAndBindGroupMapper<'c> {
    fn new(
        device: wgpu::Device,
        empty_view: wgpu::TextureView,
        shader_module: Rc<wgpu::ShaderModule>,
        bind_group_layout: wgpu::BindGroupLayout,
        pipeline_layout: wgpu::PipelineLayout,
        pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
        warm: Option<std::sync::Arc<warm::Shared>>,
        bindings: &'c mut BindingCache,
        uniform_slot_capacity: u64,
        uniform_base: u64,
    ) -> Self {
        let uniforms = UniformRecords::new(UNIFORM_BYTES, bindings.uniform_stride, uniform_slot_capacity);
        let uniform_base = u32::try_from(uniform_base).expect("a uniform buffer under 4 GiB");
        Self {
            device,
            empty_view,
            shader_module,
            bind_group_layout,
            pipeline_cache,
            warm,
            pipeline_layout,
            bindings,
            uniforms,
            uniform_base,
        }
    }

    /// The view, sampler flags and cache-key part of an image (0 and the empty texture for none or a
    /// missing id, as before).
    fn resolve<'i>(
        images: &'i ImageStore<Image>,
        image_id: Option<ImageId>,
        empty_view: &'i wgpu::TextureView,
    ) -> (u64, &'i wgpu::TextureView, crate::ImageFlags) {
        match image_id.and_then(|image_id| images.get(image_id)) {
            Some(image) => match &image.view {
                Some(view) => (image.uid, view, image.info.flags()),
                None => unimplemented!("External texture shaders and bind groups are not implemented yet"),
            },
            None => (0, empty_view, crate::ImageFlags::empty()),
        }
    }

    fn create_bind_group(
        &mut self,
        main: (&wgpu::TextureView, crate::ImageFlags),
        glyph: (&wgpu::TextureView, crate::ImageFlags),
    ) -> wgpu::BindGroup {
        let main_sampler = self.bindings.sampler(&self.device, main.1);
        let glyph_sampler = self.bindings.sampler(&self.device, glyph.1);
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: self.bindings.uniform_buffer.as_ref().unwrap(),
                        offset: 0,
                        size: NonZeroU64::new(UNIFORM_BYTES),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(main.0),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&main_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(glyph.0),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&glyph_sampler),
                },
            ],
            label: None,
        })
    }

    fn update_renderpass<'a>(
        &mut self,
        render_pass_builder: &'a mut RenderPassBuilder<'_>,
        color_blend: Option<wgpu::BlendState>,
        primitive_topology: wgpu::PrimitiveTopology,
        stencil_test: StencilTest,
        cull_mode: Option<wgpu::Face>,
        params: &Params,
        images: &'a ImageStore<Image>,
        image: Option<ImageOrTexture>,
        glyph_texture: GlyphTexture,
    ) {
        render_pass_builder.ensure_pass(); // Falcon patch (fewer passes): the pass is begun at its first draw
        // Falcon patch (the laptop log): the kind and stencil test of the draws that follow, while a source is set.
        if let Some(st) = render_pass_builder.stats.as_mut() {
            st.kind = pass_kind(params.shader_type);
            st.stencil = matches!(stencil_test, StencilTest::Enabled { .. });
        }
        let render_pass = render_pass_builder.rpass.as_mut().unwrap();

        if let StencilTest::Enabled { stencil_reference, .. } = &stencil_test {
            render_pass.set_stencil_reference(*stencil_reference);
        } else {
            render_pass.set_stencil_reference(0);
        }

        // Falcon patch (fewer passes): the record's offset in this flush's range of the kept buffer.
        let offset = self.uniform_base + self.uniforms.push(UniformArray::from(params).as_slice());
        let empty_view = self.empty_view.clone();
        let glyph = Self::resolve(images, glyph_texture.image_id(), &empty_view);

        match image {
            Some(ImageOrTexture::Texture(texture)) => {
                // A transient texture (the blur filter's intermediate): bound once, not cached.
                let view = texture.create_view(&Default::default());
                let bind_group = self.create_bind_group((&view, crate::ImageFlags::empty()), (glyph.1, glyph.2));
                render_pass.set_bind_group(1, &bind_group, &[offset]);
                render_pass_builder.bound_group1 = None;
            }
            image => {
                let image_id = match image {
                    Some(ImageOrTexture::Image(image_id)) => Some(image_id),
                    _ => None,
                };
                let main = Self::resolve(images, image_id, &empty_view);
                let key = (main.0, glyph.0);
                if render_pass_builder.bound_group1 != Some((key, offset)) {
                    if self.bindings.bind_groups.get(key.0, key.1).is_none() {
                        let bind_group = self.create_bind_group((main.1, main.2), (glyph.1, glyph.2));
                        self.bindings.bind_groups.insert(key.0, key.1, bind_group);
                    }
                    let bind_group = self.bindings.bind_groups.get(key.0, key.1).expect("inserted above");
                    render_pass.set_bind_group(1, bind_group, &[offset]);
                    render_pass_builder.bound_group1 = Some((key, offset));
                }
            }
        }

        let pipeline_state = PipelineState::new(
            color_blend,
            stencil_test,
            render_pass_builder.surface_format,
            render_pass_builder.rendering_to_texture,
            primitive_topology,
            cull_mode,
            render_pass_builder.stencil_view.is_some(),
        );

        let mut pipeline_cache = self.pipeline_cache.borrow_mut();
        let render_pipeline = pipeline_cache.entry(pipeline_state.clone()).or_insert_with(|| {
            // Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): one a warm job has finished since
            // this flush began is used; one it has not started is taken off its list and compiled here, once.
            if let Some(pipeline) = self.warm.as_ref().and_then(|w| w.claim(&pipeline_state)) {
                return CachedPipeline { pipeline };
            }
            // Falcon patch (FALCON-CHANGES.md, 18 November 2026): counted for `WGPURenderer::pipelines_compiled`.
            PIPELINES_COMPILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            // Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): its key and its time, for the same rows.
            PIPELINE_KEYS.lock().unwrap_or_else(|e| e.into_inner()).push(pipeline_state.clone());
            let started = std::time::Instant::now();
            let pipeline = pipeline_state.materialize(&self.device, &self.pipeline_layout, &self.shader_module);
            PIPELINE_COMPILE_NANOS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            CachedPipeline { pipeline }
        });

        render_pass.set_pipeline(&render_pipeline.pipeline);
    }
}

fn blend_state(command: &super::Command) -> wgpu::BlendState {
    blend_of(command.composite_operation)
}

/// Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): the blend of a composite operation (a draw's,
/// above; a warm key's, `warm.rs`).
fn blend_of(op: crate::CompositeOperationState) -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: blend_factor(op.src_rgb),
            dst_factor: blend_factor(op.dst_rgb),
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: blend_factor(op.src_alpha),
            dst_factor: blend_factor(op.dst_alpha),
            operation: wgpu::BlendOperation::Add,
        },
    }
}

fn blend_factor(factor: BlendFactor) -> wgpu::BlendFactor {
    match factor {
        BlendFactor::Zero => wgpu::BlendFactor::Zero,
        BlendFactor::One => wgpu::BlendFactor::One,
        BlendFactor::SrcColor => wgpu::BlendFactor::Src,
        BlendFactor::OneMinusSrcColor => wgpu::BlendFactor::OneMinusSrc,
        BlendFactor::DstColor => wgpu::BlendFactor::Dst,
        BlendFactor::OneMinusDstColor => wgpu::BlendFactor::OneMinusDst,
        BlendFactor::SrcAlpha => wgpu::BlendFactor::SrcAlpha,
        BlendFactor::OneMinusSrcAlpha => wgpu::BlendFactor::OneMinusSrcAlpha,
        BlendFactor::DstAlpha => wgpu::BlendFactor::DstAlpha,
        BlendFactor::OneMinusDstAlpha => wgpu::BlendFactor::OneMinusDstAlpha,
        BlendFactor::SrcAlphaSaturate => wgpu::BlendFactor::SrcAlphaSaturated,
    }
}


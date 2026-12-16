//! Falcon patch (FALCON-CHANGES.md, 1 December 2026, first-use work): PIPELINES PREPARED AHEAD OF THE PICTURE THAT FIRST
//! NEEDS THEM. The renderer compiles a pipeline the first time a kind of draw is met, inside the picture that meets it
//! (`CommandToPipelineAndBindGroupMapper::update_renderpass`): with a cold driver cache that is tens of milliseconds a
//! pipeline, in the first picture of a menu, a panel or a dialog. Here the caller names the kinds of draw its interface
//! reaches ([`WarmKey`]) and takes a [`WarmJob`], which it runs on a thread of its own, one pipeline a
//! [`step`](WarmJob::step); the renderer takes each finished pipeline into its cache at the start of its next flush.
//!
//! THE PROMISES
//! - The drawing thread never waits for the job: it holds the shared lock only to move a key or a finished pipeline (the
//!   job never compiles under it).
//! - A pipeline is compiled once: a draw that needs a key still queued takes it off the queue and compiles it itself, as
//!   before; a key the job has finished is used. Only a draw that needs the very key the job is compiling at that moment
//!   compiles it a second time (it does not wait), and the job's copy is dropped ([`WGPURenderer::pipelines_raced`]).
//! - Nothing drawn changes: a prepared pipeline is made by the same `PipelineState::materialize` from the same key.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::{CachedPipeline, PipelineState, StencilTest};

/// Pipelines compiled by warm jobs (`WGPURenderer::pipelines_prepared`).
pub(super) static PREPARED: AtomicU64 = AtomicU64::new(0);
/// Their time, nanoseconds (`WGPURenderer::pipeline_prepare_nanos`).
pub(super) static PREPARE_NANOS: AtomicU64 = AtomicU64::new(0);
/// Pipelines a draw compiled while a job was compiling the same key (`WGPURenderer::pipelines_raced`).
pub(super) static RACED: AtomicU64 = AtomicU64::new(0);

/// A kind of draw of this renderer: what fixes a pipeline's topology, culling, stencil state and whether it blends.
/// Each names the state one of the draw functions of `wgpu.rs` asks for (`stroke`, `stencil_stroke`, `convex_fill`,
/// `concave_fill`, `triangles`, `clear_rect`, `render_filtered_image`); a key that no longer matches its draw is simply
/// not used, and the caller's guard sees the draw compile its own (`WGPURenderer::pipelines_compiled`).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WarmDraw {
    /// Triangles with no stencil test: a convex shape's fill, an image, text, an exact rounded rectangle, each pass
    /// of a blur.
    List,
    /// Triangle strips with no stencil test: a stroke, a convex fill's anti-aliased rim.
    Strip,
    /// `clear_rect` (its own blend: the colour replaces what is there; the key's `blend` is not read).
    Clear,
    /// A stroke drawn through the stencil, its three passes: the base, the anti-aliased rim, the stencil's reset (no
    /// colour is written; the key's `blend` is not read).
    StrokeBase,
    StrokeRim,
    StrokeReset,
    /// A concave shape's fill, its three passes: the winding count into the stencil (no colour is written; the key's
    /// `blend` is not read), the anti-aliased rim and the cover, the last two by fill rule.
    FillStencil,
    FillRim { even_odd: bool },
    FillCover { even_odd: bool },
}

/// Where a draw goes.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WarmTarget {
    /// The window's own picture (its format is the one the renderer last drew to).
    Screen,
    /// An RGBA image: a layer, a shadow's texture.
    Image,
    /// A blur's first pass (an RGBA texture with no stencil).
    BlurPass,
}

/// One pipeline the interface reaches.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WarmKey {
    pub draw: WarmDraw,
    pub target: WarmTarget,
    pub blend: crate::CompositeOperation,
}

/// The stencil test of a kind of draw.
fn stencil_test(draw: WarmDraw) -> StencilTest {
    use wgpu::{CompareFunction as C, StencilOperation as O};
    let both = |compare: C, fail: O, pass: O, mask: u32| StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: wgpu::StencilFaceState { compare, fail_op: fail, depth_fail_op: fail, pass_op: pass },
            back: wgpu::StencilFaceState { compare, fail_op: fail, depth_fail_op: fail, pass_op: pass },
            read_mask: mask,
            write_mask: mask,
        },
        stencil_reference: 0,
    };
    let rule_mask = |even_odd: bool| if even_odd { 0x1 } else { 0xff };
    match draw {
        WarmDraw::List | WarmDraw::Strip | WarmDraw::Clear => StencilTest::Disabled,
        WarmDraw::StrokeBase => both(C::Equal, O::Keep, O::IncrementClamp, !0),
        WarmDraw::StrokeRim => both(C::Equal, O::Keep, O::Keep, !0),
        WarmDraw::StrokeReset => both(C::Always, O::Zero, O::Zero, !0),
        WarmDraw::FillStencil => StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState { compare: C::Always, fail_op: O::Keep, depth_fail_op: O::Keep, pass_op: O::IncrementWrap },
                back: wgpu::StencilFaceState { compare: C::Always, fail_op: O::Keep, depth_fail_op: O::Keep, pass_op: O::DecrementWrap },
                read_mask: !0,
                write_mask: !0,
            },
            stencil_reference: 0,
        },
        WarmDraw::FillRim { even_odd } => both(C::Equal, O::Keep, O::Keep, rule_mask(even_odd)),
        WarmDraw::FillCover { even_odd } => both(C::NotEqual, O::Zero, O::Zero, rule_mask(even_odd)),
    }
}

impl WarmKey {
    /// The pipeline key a draw of this kind asks for, on a screen of `screen` format.
    pub(super) fn state(&self, screen: wgpu::TextureFormat) -> PipelineState {
        use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
        let composite = Some(super::blend_of(crate::CompositeOperationState::new(self.blend)));
        let replace = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add };
        let back = Some(wgpu::Face::Back);
        let (blend, topology, cull) = match self.draw {
            WarmDraw::List => (composite, TriangleList, back),
            WarmDraw::Strip | WarmDraw::StrokeBase | WarmDraw::StrokeRim | WarmDraw::FillRim { .. } | WarmDraw::FillCover { .. } => (composite, TriangleStrip, back),
            WarmDraw::Clear => (Some(wgpu::BlendState { color: replace, alpha: replace }), TriangleList, None),
            WarmDraw::StrokeReset => (None, TriangleStrip, back),
            WarmDraw::FillStencil => (None, TriangleList, None),
        };
        let (format, to_texture, has_stencil) = match self.target {
            WarmTarget::Screen => (screen, false, true),
            WarmTarget::Image => (wgpu::TextureFormat::Rgba8Unorm, true, true),
            WarmTarget::BlurPass => (wgpu::TextureFormat::Rgba8Unorm, true, false),
        };
        PipelineState::new(blend, stencil_test(self.draw), format, to_texture, topology, cull, has_stencil)
    }
}

#[derive(Default)]
struct Inner {
    /// Keys the job has not started, in order.
    todo: VecDeque<PipelineState>,
    /// The key the job is compiling now, and whether its result is still wanted (a draw compiled it meanwhile: no).
    flying: Option<(PipelineState, bool)>,
    /// Finished pipelines the renderer has not taken yet.
    done: Vec<(PipelineState, wgpu::RenderPipeline)>,
}

/// What a job and its renderer share.
#[derive(Default)]
pub(super) struct Shared {
    inner: Mutex<Inner>,
    /// `done` holds something (the renderer looks only then).
    ready: AtomicBool,
    /// The job has compiled its last key (or was dropped).
    finished: AtomicBool,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("warm::Shared").field("finished", &self.finished.load(Ordering::Relaxed)).finish()
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The renderer, at the start of a flush: every finished pipeline goes into its cache (a key a draw compiled
    /// meanwhile keeps the draw's). True once the job has finished and nothing is left to take: the renderer lets go
    /// of this.
    pub(super) fn take_into(&self, cache: &mut HashMap<PipelineState, CachedPipeline>) -> bool {
        if self.ready.swap(false, Ordering::AcqRel) {
            let done = std::mem::take(&mut self.lock().done);
            for (key, pipeline) in done {
                cache.entry(key).or_insert(CachedPipeline { pipeline });
            }
        }
        // `finished` is set under the lock after the last `done` push, and `ready` before it is released: read in
        // this order, a true here means the swap above (or an earlier one) has taken everything.
        self.finished.load(Ordering::Acquire) && !self.ready.load(Ordering::Acquire)
    }

    /// A draw needs `key` and its cache has none: a finished one (used), or none (the draw compiles it; a queued key
    /// leaves the queue, the key in flight is marked unwanted).
    pub(super) fn claim(&self, key: &PipelineState) -> Option<wgpu::RenderPipeline> {
        let mut inner = self.lock();
        if let Some(at) = inner.done.iter().position(|(k, _)| k == key) {
            return Some(inner.done.swap_remove(at).1);
        }
        if let Some(at) = inner.todo.iter().position(|k| k == key) {
            inner.todo.remove(at);
        } else if let Some((flying, wanted)) = inner.flying.as_mut() {
            if flying == key && *wanted {
                *wanted = false;
                RACED.fetch_add(1, Ordering::Relaxed);
            }
        }
        None
    }
}

/// The pipelines a renderer was asked to prepare, to be compiled on the caller's thread one [`step`](Self::step) at a
/// time. Dropping it early leaves the rest to the pictures that need them, as before.
#[doc(hidden)]
pub struct WarmJob {
    shared: Arc<Shared>,
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
}

impl WarmJob {
    pub(super) fn new(shared: Arc<Shared>, keys: Vec<PipelineState>, device: wgpu::Device, layout: wgpu::PipelineLayout, module: wgpu::ShaderModule) -> Self {
        shared.lock().todo = keys.into();
        Self { shared, device, layout, module }
    }

    /// Compiles the next key. False: nothing was left (the job has finished).
    pub fn step(&mut self) -> bool {
        let key = {
            let mut inner = self.shared.lock();
            let Some(key) = inner.todo.pop_front() else {
                self.shared.finished.store(true, Ordering::Release);
                return false;
            };
            inner.flying = Some((key.clone(), true));
            key
        };
        let started = std::time::Instant::now();
        let pipeline = key.materialize(&self.device, &self.layout, &self.module);
        PREPARE_NANOS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        PREPARED.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.shared.lock();
        if inner.flying.take().is_some_and(|(_, wanted)| wanted) {
            inner.done.push((key, pipeline));
            self.shared.ready.store(true, Ordering::Release);
        }
        if inner.todo.is_empty() {
            self.shared.finished.store(true, Ordering::Release);
        }
        true
    }

    /// Keys not started yet.
    pub fn left(&self) -> usize {
        self.shared.lock().todo.len()
    }

    /// Every key, one after the other (a row's way; the app steps so that it can yield between pipelines).
    pub fn run(mut self) {
        while self.step() {}
    }
}

impl Drop for WarmJob {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        inner.todo.clear();
        self.shared.finished.store(true, Ordering::Release);
    }
}

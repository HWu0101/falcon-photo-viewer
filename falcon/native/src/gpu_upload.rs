//! Getting pictures onto the GPU: RGBA and colour-managed textures (`ColorTransform`, `cm_texture`), the texture
//! retire queue, the self-freeing `TexMap` and `Landed`, and the upload thread (`spawn_upload_thread`, `UploadJob`,
//! `UploadDone`). It also re-exports `box_blur` from `glass_blur.rs` and `Stager` from `falcon_gpu`.
use super::*;
use crate::l2::{DevelopedFrame, DevelopedPixels};

/// In-place separable box blur on RGBA, radius `r` px (alpha untouched).
pub(crate) use crate::glass_blur::box_blur;

/// Upload RGBA to a GPU texture for Slint. NON-BLOCKING: a VRAM out-of-memory during the allocation
/// is caught by the device-wide `on_uncaptured_error` handler (installed at device capture) — which
/// flags `vram_oom` so the tick's step-1b recovery frees VRAM + shrinks budgets — so NO upload waits
/// on a device poll. The previous per-upload OOM error scope needed `device.poll(wait_indefinitely)`,
/// which waits for the WHOLE GPU queue to drain; during compare dual-scrub (heavy fast-tier uploads +
/// two big textures rendering) that stacked into ~0.7 s UI-thread stalls — a freeze. Returns None only
/// if Slint can't import the just-created texture (≈never).
/// Create + fill an RGBA texture (the CPU staging memcpy happens HERE — measured ~0.03–0.05 ms/MB
/// of PURE staging; the old ~1 ms/MB figure predated the B1 blur-mip split, which moved the
/// whole-frame downscale read off this path into the decode pool). U1: called on the upload THREAD
/// for frames/tiles; the tick only wraps the finished texture into an Image.
///
/// 15 November 2026 (the drag-smoothness round, stage 4): a frame of 1 MiB or more no longer goes through
/// `create_texture_with_data` (a create plus `write_texture`, which makes the drawing thread wait while
/// wgpu allocates and fills a staging buffer under the queue's lock). Its rows are copied into a buffer
/// the upload thread already owns and travel in this upload's own submit (`falcon_gpu::stage`). The
/// texture is still a NEW one for every upload (see `a_publish_never_disturbs_the_frame_already_on_screen`
/// and the owner's rule that a photo's texture is never reused for another photo); only the staging is
/// pooled. Smaller writes (the 1 x 1 placeholder, the frosted backdrop) keep the old call.
pub(crate) fn create_texture_rgba(gpu: &Gpu, st: &mut Stager, rgba: &[u8], w: u32, h: u32) -> wgpu::Texture {
    sent(rgba.len());
    rgba_texture(gpu, Some(st), rgba, w, h, wgpu::TextureUsages::empty())
}

#[cfg(test)]
thread_local! {
    /// A test seam: the pictures this thread sent and their bytes ([`sent`]).
    pub(crate) static SENT: std::cell::Cell<(u32, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// The recorder for late pictures' two counts: Falcon's own pictures handed to the graphics card, and their bytes as
/// they leave memory. Every path that sends a picture's pixels counts it here, once: plain RGBA
/// ([`create_texture_rgba`]), RGBA through the colour or turning pass ([`create_texture_cm`]), and the three planes of a
/// fused YUV upload that succeeded ([`sent_if_ok`]). The 1 x 1 stand-in of a failed upload is not a picture
/// ([`placeholder_texture`]).
fn sent(bytes: usize) {
    late_frames::count!("pictures");
    late_frames::count!("picture_bytes", bytes);
    #[cfg(test)]
    SENT.with(|s| s.set((s.get().0 + 1, s.get().1 + bytes)));
}

/// A fused YUV upload's answer, counted when it sent its planes (`bytes`: the three planes together).
pub(crate) fn sent_if_ok<T, E>(bytes: usize, uploaded: Result<T, E>) -> Result<T, E> {
    if uploaded.is_ok() {
        sent(bytes);
    }
    uploaded
}

/// The 1 x 1 texture that stands in for an upload that failed. Not a picture: it is not counted.
pub(crate) fn placeholder_texture(gpu: &Gpu, st: &mut Stager) -> wgpu::Texture {
    rgba_texture(gpu, Some(st), &[0u8; 4], 1, 1, wgpu::TextureUsages::empty())
}

pub(crate) use falcon_gpu::stage::Stager;

/// Does an upload of `w` x `h` RGBA go through pooled staging? (1 MiB and up.)
#[inline]
fn staged_size(w: u32, h: u32) -> bool {
    u64::from(w) * u64::from(h) * 4 >= falcon_gpu::stage::STAGE_FLOOR
}

/// [`create_texture_rgba`]'s body. `st` None = the old path whatever the size (the byte-identity row's
/// reference); `extra` = usage added for a test's read-back (production passes none).
pub(crate) fn rgba_texture(
    gpu: &Gpu,
    st: Option<&mut Stager>,
    rgba: &[u8],
    w: u32,
    h: u32,
    extra: wgpu::TextureUsages,
) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    let desc = |usage: wgpu::TextureUsages| wgpu::TextureDescriptor {
        label: Some("falcon-frame"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: usage | extra,
        view_formats: &[],
    };
    let frame = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
    match st {
        Some(st) if staged_size(w, h) => {
            // `create_texture_with_data` adds COPY_DST by itself; here it is asked for by name.
            let tex = gpu.0.create_texture(&desc(frame | wgpu::TextureUsages::COPY_DST));
            let mut enc = falcon_gpu::submits::encoder(&gpu.0, &wgpu::CommandEncoderDescriptor { label: Some("falcon-frame-enc") });
            let staged = st.copy_into(&gpu.0, &gpu.1, &mut enc, &tex, rgba, w * 4, h);
            falcon_gpu::submits::note(); // the glass log's submit count
            gpu.1.submit(std::iter::once(enc.finish()));
            st.done([staged]);
            tex
        }
        _ => gpu.0.create_texture_with_data(&gpu.1, &desc(frame), wgpu::util::TextureDataOrder::LayerMajor, rgba),
    }
}

// v0.8.128 (SEL-LAG P1): `upload_texture` — "upload RGBA + wrap for Slint, ON the UI thread" — is
// DELETED. Its one remaining caller was `window_glass::step_blur_backdrop`, the frosted-glass backdrop, and
// the 07-29 measurement showed that call costing 31.1 ms inside 34–102 ms ticks: a texture create
// behind a saturated wgpu queue waits for the queue, not for its own 22 KB. The backdrop now goes
// through the U1 upload thread like every other texture in the app (`UploadJob::Backdrop`), so
// NOTHING creates a texture on the UI thread any more.
//
// This absence IS the P1 falsifier, and it is enforced by the compiler rather than by review:
// re-introducing a tick-side upload means re-introducing this function.

// LV3 (§6.0): the GPU fast-tier colour-manage WGSL now lives as the SINGLE source
// `falcon_gpu::CM_SHADER`, beside its `YUV_WGSL` sibling (which shares the identical
// `linearize`/`encode` maths) — killing the copy-paste drift class. `ColorTransform::new` builds
// the pipeline from it below, and `create_texture_cm` packs the matching 64-byte uniform.

/// GPU pipeline + resources for the fast-tier colour transform. Built ONCE, lazily, the first time a
/// fast frame actually needs managing (i.e. its source gamut ≠ the output gamut) — so an all-sRGB
/// session on an sRGB output never creates it. The uniform buffer is reused (writes are ordered before
/// each submit on the same queue; the tick uploads ≤2 fast frames/tick, sequentially).
pub(crate) struct ColorTransform {
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) sampler: wgpu::Sampler,
    /// v0.8.47: the custom-profile inverse-tone-curve LUT texture, cached by profile generation
    /// (rebuilt only on a profile change). Bound at binding 3; the kind-2 encode branch fetches it.
    pub(crate) lut: RefCell<Option<falcon_gpu::CustomLutTex>>,
}
impl ColorTransform {
    pub(crate) fn new(device: &wgpu::Device) -> ColorTransform {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("falcon-cm-shader"),
            source: wgpu::ShaderSource::Wgsl(falcon_gpu::CM_SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-cm-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // binding 3 (v0.8.47): the custom-profile inverse-LUT texture (R32Float), fetched via
                // textureLoad in the kind-2 encode branch — non-filterable, no sampler needed.
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-cm-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-cm-pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-cm-sampler"),
            ..Default::default()
        });
        ColorTransform { pipeline, layout, sampler, lut: RefCell::new(None) }
    }
}

/// Fetch-or-build the cached colour-transform pipeline. Wrapped in `catch_unwind` + a `tried` latch so
/// a (never-expected) shader/pipeline failure degrades gracefully to the un-managed upload forever
/// instead of re-panicking every tick.
pub(crate) fn color_transform<'a>(
    device: &wgpu::Device,
    store: &'a RefCell<Option<ColorTransform>>,
    tried: &Cell<bool>,
) -> std::cell::Ref<'a, Option<ColorTransform>> {
    if store.borrow().is_none() && !tried.get() {
        tried.set(true);
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ColorTransform::new(device)));
        match built {
            Ok(ct) => *store.borrow_mut() = Some(ct),
            Err(_) => log_event("colour: GPU transform pipeline failed to build — fast tier stays un-managed"),
        }
    }
    store.borrow()
}

/// v0.8.100 (A2 / design-sweep O15): the identity of the CM DESTINATION a CPU-baked surface was
/// converted into — the settings gamut index, plus (for `Custom` only) the installed profile's
/// generation, so re-loading or re-calibrating a custom profile invalidates the bake even though the
/// index is unchanged. This is the same `(gamut, prof_gen)` staleness pair the detail/ROI tile
/// guards already use (`r.gamut == Custom && r.prof_gen != custom_profile_gen()` in the upload
/// drain in `render_upload.rs`), reduced
/// to one comparable word for surfaces that hold ONE baked image rather than a keyed cache.
///
/// NEVER 0 for any real gamut — callers use 0 as "nothing baked yet", so a fresh surface always
/// compares unequal and bakes once. Pure: the profile generation is a parameter, not a global read.
pub(crate) fn cm_bake_key_of(gamut_idx: i32, prof_gen: u64) -> u64 {
    // +2 so the whole 0..=6 index range (and any out-of-range future index) lands clear of 0.
    let g = (gamut_idx.clamp(-1, 6) as i64 + 2) as u64;
    if gamut_idx == 4 {
        // Custom: fold the profile generation in. wrapping_add(1) so a gen of 0 (no profile
        // installed) still differs from the plain-index form the named gamuts produce.
        g | (prof_gen.wrapping_add(1) << 8)
    } else {
        g
    }
}

/// [`cm_bake_key_of`] against the LIVE installed custom profile — the call sites' one-liner.
pub(crate) fn cm_bake_key(gamut_idx: i32) -> u64 {
    cm_bake_key_of(gamut_idx, falcon_color::custom_profile_gen())
}

/// Upload RGBA to a GPU texture, colour-managed on the GPU from `src` gamut into `dst` gamut and
/// rotated upright by `turns` × 90° CW (v0.8.0). When `src == dst` AND `turns == 0` (the common case)
/// this is exactly a plain [`create_texture_rgba`] — no extra texture, no pass. (It used to say
/// `upload_texture`; that fn was deleted in v0.8.128 when the frosted backdrop, its last caller,
/// moved onto the U1 upload thread — and a doc link nobody can follow reads as coverage that isn't
/// there.) Otherwise it uploads the source,
/// runs the `falcon_gpu::CM_SHADER` fullscreen pass into a fresh output texture (dims SWAPPED for odd
/// turns; each fragment samples the inverse-rotated source uv) and hands THAT to Slint. With
/// `src == dst` the shader's managed bit is 0 → a pure-rotation pass-through (bit-exact colour). The
/// transient source texture is dropped here; its GPU memory is reclaimed when the device is next maintained: at every
/// `queue.submit` (each runs wgpu's `maintain`) and at the upload thread's own polls (after every job, and every 250 ms
/// while it is idle: its loop's "device reclaim lives HERE", E2). The drawing thread does not poll per tick (required on iGPUs, where textures
/// are shared system RAM, that something does: these do).
///
/// Stage 4 (15 November 2026): for a frame of 1 MiB or more the source texture is one the upload thread
/// keeps (by size) and the pixels reach it through pooled staging, in the same submit as the pass
/// (`falcon_gpu::stage`). The output is a new texture every time, as before.
pub(crate) fn create_texture_cm(
    gpu: &Gpu,
    st: &mut Stager,
    ct: &ColorTransform,
    rgba: &[u8],
    w: u32,
    h: u32,
    src: Gamut,
    dst: Gamut,
    turns: u8,
) -> wgpu::Texture {
    sent(rgba.len());
    cm_texture(gpu, Some(st), ct, rgba, w, h, src, dst, turns, wgpu::TextureUsages::empty())
}

/// [`create_texture_cm`]'s body; `st` and `extra` as [`rgba_texture`]'s.
pub(crate) fn cm_texture(
    gpu: &Gpu,
    mut st: Option<&mut Stager>,
    ct: &ColorTransform,
    rgba: &[u8],
    w: u32,
    h: u32,
    src: Gamut,
    dst: Gamut,
    turns: u8,
    extra: wgpu::TextureUsages,
) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    let turns = turns & 3;
    if src == dst && turns == 0 {
        return rgba_texture(gpu, st, rgba, w, h, extra);
    }
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    // The pass's source: a kept texture filled through pooled staging (the copy is queued on the pass's
    // own encoder, below), or, for a small frame and on the old path, a fresh one written the old way.
    let pooled = st.as_deref_mut().filter(|_| staged_size(w, h));
    let (src_tex, mut enc, staged) = match pooled {
        Some(st) => {
            let key = falcon_gpu::stage::TexKey { format: wgpu::TextureFormat::Rgba8Unorm, w, h, place: 3 };
            let tex = st.sources.get(&gpu.0, key, "falcon-cm-src");
            let mut enc = falcon_gpu::submits::encoder(&gpu.0, &wgpu::CommandEncoderDescriptor { label: Some("falcon-cm-enc") });
            let staged = st.copy_into(&gpu.0, &gpu.1, &mut enc, &tex, rgba, w * 4, h);
            (tex, enc, staged)
        }
        None => (
            gpu.0.create_texture_with_data(
                &gpu.1,
                &wgpu::TextureDescriptor {
                    label: Some("falcon-cm-src"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                rgba,
            ),
            falcon_gpu::submits::encoder(&gpu.0, &wgpu::CommandEncoderDescriptor { label: Some("falcon-cm-enc") }),
            None,
        ),
    };
    // Oriented output: swap w/h for a quarter/three-quarter turn (the shader fills this target by
    // reading the rotated source uv; even turns keep the source dims).
    let (ow, oh) = if turns & 1 == 1 { (h, w) } else { (w, h) };
    let dst_tex = gpu.0.create_texture(&wgpu::TextureDescriptor {
        label: Some("falcon-cm-dst"),
        size: wgpu::Extent3d { width: ow, height: oh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
        view_formats: &[],
    });
    // Pack the uniform: 3× vec4<f32> matrix rows (std140, 16-byte stride) + a vec4<u32> of TRC flags.
    let m = falcon_color::src_to_dst_matrix(src, dst);
    let mut u = [0u8; 64];
    let put_f = |u: &mut [u8; 64], off: usize, v: f32| u[off..off + 4].copy_from_slice(&v.to_le_bytes());
    let put_u = |u: &mut [u8; 64], off: usize, v: u32| u[off..off + 4].copy_from_slice(&v.to_le_bytes());
    for (r, row) in m.iter().enumerate() {
        for (col, &val) in row.iter().enumerate() {
            put_f(&mut u, r * 16 + col * 4, val);
        }
    }
    put_u(&mut u, 48, src.trc_kind());
    put_u(&mut u, 52, dst.trc_kind());
    // flags.z (bytes 56..60): bit0 = colour-managed (src != dst; 0 = pure-rotation pass-through),
    // bits1-2 = the display turns (0..3, 90° CW) the shader's rot_uv applies. In exact lock-step
    // with YUV_WGSL's packing.
    put_u(&mut u, 56, ((src != dst) as u32) | (((turns as u32) & 3) << 1));
    // flags.w (bytes 60..64): the tone-curve LUT width — the shader indexes `lut_tex` by it for a
    // Custom (kind 2) output AND (v0.8.177) a faithful-source (kind 4) input. In exact lock-step with
    // YUV_WGSL's uniform, because both now call the same `lut_width_for`.
    put_u(&mut u, 60, falcon_gpu::lut_width_for(src, dst));
    // Fresh per-call uniform (64 bytes) — no cross-pass buffer reuse to reason about; bounded (≤2/tick). Made
    // unmapped and written through the queue (it lands at the next submit, before this pass runs): a buffer mapped
    // at creation (`create_buffer_init`) is invalid on a lost device and wgpu panics reading its mapping (the
    // lost-device fix, 18 November 2026).
    let ubuf = gpu.0.create_buffer(&wgpu::BufferDescriptor {
        label: Some("falcon-cm-ubuf"),
        size: u.len() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.1.write_buffer(&ubuf, 0, &u);
    // Refresh the LUT texture if the destination profile OR the faithful source changed (no-op on
    // the hot path).
    falcon_gpu::ensure_custom_lut(&mut ct.lut.borrow_mut(), &gpu.0, &gpu.1, src);
    // (the RefMut temporary above is released at this statement's end, before the shared borrow below)
    let lut_ref = ct.lut.borrow();
    let lut_view = &lut_ref.as_ref().expect("ensure_custom_lut populates the cache").view;
    let src_view = src_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let dst_view = dst_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bind = gpu.0.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("falcon-cm-bind"),
        layout: &ct.layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src_view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&ct.sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(lut_view) },
        ],
    });
    {
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-cm-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&ct.pipeline);
        rp.set_bind_group(0, &bind, &[]);
        rp.draw(0..3, 0..1);
    }
    falcon_gpu::submits::note(); // the glass log's submit count
    gpu.1.submit(std::iter::once(enc.finish()));
    if let Some(st) = st {
        st.done([staged]);
    }
    dst_tex
}

/// v0.8.0: upload ALREADY-dst-gamut RGBA rotated upright by `turns` — the Detail-RGBA and ROI-tile
/// arms (their pixels were colour-managed on the CPU, so only the rotation remains). turns == 0 is
/// the plain staging write (byte-identical to the pre-rotation path). With the CM pipeline alive the
/// rotation is shader-side (a src==dst pass-through + rot_uv — no CPU pixel work); if that pipeline
/// ever failed to build (`ct` None — the tried-latch never-path where colour already degrades), fall
/// back to a CPU rotate so orientation stays CORRECT even in the degraded mode.
pub(crate) fn create_texture_rotated(
    gpu: &Gpu,
    st: &mut Stager,
    ct: Option<&ColorTransform>,
    rgba: &[u8],
    w: u32,
    h: u32,
    turns: u8,
) -> wgpu::Texture {
    let turns = turns & 3;
    if turns == 0 {
        return create_texture_rgba(gpu, st, rgba, w, h);
    }
    match ct {
        Some(ct) => create_texture_cm(gpu, st, ct, rgba, w, h, Gamut::Srgb, Gamut::Srgb, turns),
        None => {
            let (r, rw, rh) = falcon_decode::rotate_rgba(rgba, w, h, turns);
            create_texture_rgba(gpu, st, &r, rw, rh)
        }
    }
}

// ── 15 November 2026 (the drag-smoothness round, stages 4 and 5): TEXTURES ARE RELEASED OFF THE INTERFACE THREAD ──
//
// A cached photo's `slint::Image` holds its `wgpu::Texture`. When the cache lets an entry go, the last
// reference used to die right there, on the interface thread, and freeing a full-size texture (179 MB at
// 45 MP) is a call into the driver under the allocator's lock: 19.5 ms at the median beside ten uploads a
// second on the owner's PC (`agent_scratch/drag_fix/probe/RESULT.md`, section 2 item 5), inside the tick's
// `up_drain` step. Now a reference to every such texture is handed to the upload thread, which lets it go
// there. Covered, each by construction:
// - every way an entry leaves one of the two photo caches ([`TexMap`]);
// - a zoom tile that is dropped (`RoiTile`'s `Drop`);
// - an uploaded texture that never reaches a cache ([`Landed`]): a frame that lands stale and is dropped
//   in the drain, a carried frame shed by the background release or the folder swap.
// NOT covered, because the reference is not the app's to hand over: an image the screen is still showing
// when its cache entry goes (a Slint property or the renderer holds it; it is freed when that lets go,
// on the interface thread). That is one free for such an event, not one for every photo of a burst.
//
// HOW THE HAND-OVER IS ORDERED (stage 5; it replaces a 400 ms hold). [`retire`] only puts the reference
// on a list. The tick sends the list to the upload thread at its END ([`flush_retired`]), when every
// interface-side copy of those entries is gone (they are dropped in the step that removed them), and the
// upload thread drops what it receives at once. Stage 4 sent each reference at once and had the upload
// thread hold it 400 ms so that the interface's own drop came first; nothing needs that wait once the
// send itself comes after. So memory a cache gives up is free within one upload job, or 250 ms on an idle
// upload thread, and at once when the interface asks ([`release_uploads_now`]).
//
// The texture itself is never reused for another photo (the owner's rule: photo identity). Only where its
// memory is given back changes.

/// References waiting for the end of the tick ([`flush_retired`]). A lock and not a thread-local: a
/// [`Landed`] can be dropped on the upload thread too (a reply nobody took).
static RETIRED: Mutex<Vec<wgpu::Texture>> = Mutex::new(Vec::new());
/// The door to the upload thread. Set once, when the upload thread starts; unset (tests, a build with no
/// upload thread) = textures are simply dropped where they are.
static RETIRE: std::sync::OnceLock<std::sync::mpsc::Sender<Vec<wgpu::Texture>>> = std::sync::OnceLock::new();
/// Bytes handed to the upload thread and not yet dropped there (the memory line and the release's sums).
static RETIRED_BYTES: AtomicU64 = AtomicU64::new(0);

/// Opens the door (once): returns the upload thread's end.
pub(crate) fn retire_channel() -> Option<Receiver<Vec<wgpu::Texture>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    RETIRE.set(tx).ok().map(|()| rx)
}

/// A texture's size in bytes (its one level; every texture the app uploads has one).
pub(crate) fn texture_bytes(t: &wgpu::Texture) -> u64 {
    u64::from(t.width()) * u64::from(t.height()) * u64::from(t.format().block_copy_size(None).unwrap_or(4))
}

/// Puts a reference on the list for the upload thread. With no door open it is dropped here.
pub(crate) fn retire_texture(t: wgpu::Texture) {
    if RETIRE.get().is_some() {
        RETIRED.lock().unwrap_or_else(|e| e.into_inner()).push(t);
    }
}

/// [`retire_texture`] for an image's texture, so that the caller's own drop of the image is not the one
/// that frees it. An image that is not a GPU texture (a placeholder): nothing.
pub(crate) fn retire(img: &slint::Image) {
    if RETIRE.get().is_some() {
        if let Some(t) = img.to_wgpu_29_texture() {
            retire_texture(t);
        }
    }
}

/// The end of a tick: the list goes to the upload thread (one reference per texture). Returns the bytes
/// sent. Called after every tick, and by [`release_uploads_now`].
pub(crate) fn flush_retired() -> u64 {
    let mut list = std::mem::take(&mut *RETIRED.lock().unwrap_or_else(|e| e.into_inner()));
    if list.is_empty() {
        return 0;
    }
    // An entry's clones retire one texture several times: one reference is enough, and the bytes are counted once.
    let mut once: Vec<wgpu::Texture> = Vec::with_capacity(list.len());
    for t in list.drain(..) {
        if !once.contains(&t) {
            once.push(t);
        }
    }
    let bytes: u64 = once.iter().map(texture_bytes).sum();
    match RETIRE.get().map(|tx| tx.send(once)) {
        Some(Ok(())) => {
            RETIRED_BYTES.fetch_add(bytes, Ordering::Relaxed);
            bytes
        }
        _ => 0, // no upload thread (any more): they were dropped here
    }
}

/// Bytes on their way to being dropped by the upload thread.
pub(crate) fn retired_bytes() -> u64 {
    RETIRED_BYTES.load(Ordering::Relaxed)
}

/// An uploaded texture on its way from the upload thread to a cache. If it is dropped before it gets
/// there (it landed stale; it was carried and then shed), it goes back to the upload thread to be freed,
/// like a cache's entry. [`Landed::take`] is the one way to the texture.
pub(crate) struct Landed {
    texture: Option<wgpu::Texture>,
    #[cfg(test)]
    pixels: Option<(u32,u32,Vec<u8>)>,
}

impl Landed {
    pub(crate) fn new(t: wgpu::Texture) -> Landed {
        Self { texture: Some(t), #[cfg(test)] pixels: None }
    }
    #[cfg(test)]
    pub(crate) fn from_pixels(w: u32, h: u32, rgba: Vec<u8>) -> Self {
        Self { texture: None, pixels: Some((w,h,rgba)) }
    }

    #[cfg(test)]
    pub(crate) fn take_pixels(&mut self) -> Option<(u32,u32,Vec<u8>)> {
        self.pixels.take()
    }

    pub(crate) fn take(mut self) -> wgpu::Texture {
        self.texture.take().expect("a Landed holds its texture until it is taken")
    }
}

impl Drop for Landed {
    fn drop(&mut self) {
        if let Some(t) = self.texture.take() {
            retire_texture(t);
        }
    }
}

/// What a cache entry must say for [`TexMap`]: its image.
pub(crate) trait Cached {
    fn image(&self) -> &slint::Image;
}

pub(crate) type KeptTextures<V> = Vec<(crate::identity::ShotId, V)>;

/// A photo cache: a store by photo (`identity::ByShot`) whose every removal retires the entry's texture first.
///
/// Each frame is kept under its photo's id and read by the place the photo has in the list on screen, so
/// a frame can never be drawn as another photo's and a landing carries a frame by keeping it
/// ([`TexMap::kept`], [`TexMap::extend_ids`]), never by moving it to another key.
///
/// It can be READ like the map it was (`get`, `contains_key`, `keys`, `iter`, `values`, `len`, `[&place]`) and
/// can only be CHANGED through the methods below. What that guarantees, exactly (the review's F3): an entry
/// that leaves through any of them, an entry replaced, an entry whose image is swapped for another inside
/// [`TexMap::retain`] or [`TexMap::update_each`], and every entry of a map that is dropped, all retire. A new
/// method added here must do the same; nothing outside this type can remove an entry.
pub(crate) struct TexMap<V: Cached>(crate::identity::ByShot<V>);

impl<V: Cached> Default for TexMap<V> {
    fn default() -> Self {
        TexMap(crate::identity::ByShot::new())
    }
}

impl<V: Cached> FromIterator<(usize, V)> for TexMap<V> {
    fn from_iter<I: IntoIterator<Item = (usize, V)>>(it: I) -> Self {
        let mut map = TexMap::default();
        map.extend(it); // through `insert`, so a key given twice retires the first
        map
    }
}

/// `cache[&place]`: the frame of the photo at that place, which must be there.
impl<V: Cached> std::ops::Index<&usize> for TexMap<V> {
    type Output = V;
    fn index(&self, place: &usize) -> &V {
        &self.0[place]
    }
}

impl<V: Cached> Drop for TexMap<V> {
    fn drop(&mut self) {
        self.clear();
    }
}

impl<V: Cached> TexMap<V> {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }
    // ── reading, by the place the photo has in the list on screen ───────────────────────────────────
    pub(crate) fn get(&self, k: &usize) -> Option<&V> {
        self.0.get(k)
    }
    pub(crate) fn contains_key(&self, k: &usize) -> bool {
        self.0.contains_key(k)
    }
    /// The places of the photos that have a frame. In no order.
    pub(crate) fn keys(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.keys()
    }
    /// Every frame with the place its photo has. In no order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (usize, &V)> + '_ {
        self.0.iter()
    }
    pub(crate) fn values(&self) -> impl Iterator<Item = &V> + '_ {
        self.0.values()
    }
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// A landing's carry: a copy of the frames of the photos `keep` says yes to, each under its photo's
    /// id (`identity::ByShot::kept`). The copies share their textures with the entries they were taken
    /// from, which retire when the landing clears the map; the copies go back in through
    /// [`TexMap::extend_ids`].
    pub(crate) fn kept(&self, keep: &dyn Fn(crate::identity::ShotId) -> bool) -> KeptTextures<V>
    where
        V: Clone,
    {
        self.0.kept(keep)
    }
    // ── changing ────────────────────────────────────────────────────────────────────────────────────
    /// Keep `v` for the photo at place `k`. A place past the end of the list is no photo: the frame is
    /// not kept, and it retires here.
    pub(crate) fn insert(&mut self, k: usize, v: V) -> Option<V> {
        if crate::identity::live_id(k).is_none() {
            retire(v.image());
            return None;
        }
        let old = self.0.insert(k, v);
        if let Some(o) = &old {
            retire(o.image());
        }
        old
    }
    pub(crate) fn remove(&mut self, k: &usize) -> Option<V> {
        let old = self.0.remove(k);
        if let Some(o) = &old {
            retire(o.image());
        }
        old
    }
    /// Runs `f` on one entry and retires the image it had, if `f` put another in its place.
    fn guarded<R>(v: &mut V, f: impl FnOnce(&mut V) -> R) -> R {
        let before = v.image().to_wgpu_29_texture();
        let r = f(v);
        if let Some(t) = before {
            if v.image().to_wgpu_29_texture().as_ref() != Some(&t) {
                retire_texture(t);
            }
        }
        r
    }
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&usize, &mut V) -> bool) {
        self.0.retain(|k, v| {
            let stays = Self::guarded(v, |v| keep(k, v));
            if !stays {
                retire(v.image());
            }
            stays
        });
    }
    pub(crate) fn clear(&mut self) {
        for v in self.0.values() {
            retire(v.image());
        }
        self.0.clear();
    }
    /// Changes entries in place (a tag). Nothing leaves the map through this; an image swapped for another retires.
    pub(crate) fn update_at(&mut self, i: usize, f: impl FnOnce(&mut V)) {
        if let Some(v) = self.0.get_mut(&i) { Self::guarded(v, f); }
    }
    pub(crate) fn update_each(&mut self, mut f: impl FnMut(&mut V)) {
        for v in self.0.values_mut() {
            Self::guarded(v, &mut f);
        }
    }
    /// Entries put in by place, as a unit writes them down; one that replaces another retires it.
    pub(crate) fn extend(&mut self, more: impl IntoIterator<Item = (usize, V)>) {
        for (k, v) in more {
            self.insert(k, v);
        }
    }
    /// Entries put back in by id (a kept photo's frames after a folder swap); one that replaces another retires it.
    pub(crate) fn extend_ids(&mut self, more: impl IntoIterator<Item = (crate::identity::ShotId, V)>) {
        for (id, v) in more {
            if let Some(o) = self.0.insert_id(id, v) {
                retire(o.image());
            }
        }
    }
}

/// What the upload thread's pooled staging shares with the app (stages 4 and 5).
pub(crate) struct StageLink {
    /// The lost-device latch (`gpu_lost`): the pool hands out nothing and is dropped.
    pub(crate) lost: Arc<AtomicBool>,
    /// Set by the tick while the app holds memory back (the background release, the Mac pressure hold):
    /// the pool and the kept source textures are given back.
    pub(crate) release: Arc<AtomicBool>,
    /// Bytes the pool and the kept source textures hold, for the app's memory line.
    pub(crate) resident: Arc<AtomicU64>,
    /// The kept source textures' part of that. They are the card's memory; the staging buffers are mapped
    /// buffers, which on a card with its own memory normally live in the system's. The background
    /// release's target counts this part as on its way out.
    pub(crate) kept: Arc<AtomicU64>,
    /// Where retired textures arrive ([`retire`]); `None` when another upload thread already has the door.
    pub(crate) retired: Option<Receiver<Vec<wgpu::Texture>>>,
    /// The device's memory as the app knows it (bytes): the pool's and the kept textures' ceiling is a
    /// share of it (`falcon_gpu::stage::Stager::new`).
    pub(crate) memory: u64,
}

impl StageLink {
    /// Drops every retired texture that has arrived (here, off the interface thread). Returns the bytes.
    fn drop_retired(&self) -> u64 {
        let mut bytes = 0;
        if let Some(rx) = &self.retired {
            for batch in rx.try_iter() {
                let b: u64 = batch.iter().map(texture_bytes).sum();
                drop(batch);
                RETIRED_BYTES.fetch_sub(b.min(RETIRED_BYTES.load(Ordering::Relaxed)), Ordering::Relaxed);
                bytes += b;
            }
        }
        bytes
    }

    /// The upload thread's housekeeping, after every job and at every idle wake (250 ms): drop the retired
    /// textures that have arrived; let go of staging buffers and kept source textures not used for a
    /// minute and bring the pool back under its budget (`Stager::age`); give everything back when the
    /// device is lost or the app holds memory back; publish what is held.
    pub(crate) fn tend(&self, stager: &mut Stager) {
        self.drop_retired();
        stager.age();
        let held = stager.resident_bytes();
        let asked = self.release.swap(false, Ordering::Relaxed);
        let why = if self.lost.load(Ordering::Relaxed) {
            Some("the device is lost")
        } else if asked {
            Some("the app is holding memory back")
        } else {
            None
        };
        if let (Some(why), true) = (why, held > 0) {
            stager.release();
            log_event(&format!("upload staging: gave back {} MB ({why})", held / 1_000_000));
        }
        // What is held, for the memory line; and one log line each time it reaches a new high since it
        // was last given back (a handful of lines in a session).
        let now = stager.resident_bytes();
        self.kept.store(stager.sources.resident_bytes(), Ordering::Relaxed);
        if now > self.resident.swap(now, Ordering::Relaxed) {
            log_event(&format!(
                "upload staging: holding {} MB ({} MB in {} staging buffers, {} MB in {} kept source textures)",
                now / 1_000_000,
                stager.pool.resident_bytes() / 1_000_000,
                stager.pool.buffers(),
                stager.sources.resident_bytes() / 1_000_000,
                stager.sources.len()
            ));
        }
    }

    /// "Release everything now" ([`UploadJob::ReleaseAll`]): the retired textures dropped, the pool and the
    /// kept source textures given back, and one non-blocking poll so the device takes the frees. Returns
    /// the bytes given back (retired + pool + kept sources).
    pub(crate) fn release_all(&self, gpu: &Gpu, stager: &mut Stager) -> u64 {
        let bytes = self.drop_retired() + stager.resident_bytes();
        stager.release();
        self.release.store(false, Ordering::Relaxed);
        self.resident.store(stager.resident_bytes(), Ordering::Relaxed);
        self.kept.store(stager.sources.resident_bytes(), Ordering::Relaxed);
        let _ = gpu.0.poll(wgpu::PollType::Poll);
        bytes
    }
}

/// How the upload thread answered [`release_uploads_now`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReleaseAnswer {
    /// Done: this many bytes were given back (retired textures, the staging pool, the kept source textures).
    Done(u64),
    /// The ask could not be sent (the queue was full, or the thread is gone); the hold flag was raised
    /// instead, which the thread honours after its job in hand.
    NotSent,
    /// No answer within the bound (a job in hand ran long). The ask stands and is answered when it is reached.
    TimedOut,
    /// The device was lost while waiting. Nothing more to wait for.
    Lost,
}

/// How long the interface waits for [`UploadJob::ReleaseAll`]'s answer. The builder's number: the job in
/// hand on the upload thread finishes first (16 ms for a full-size photo on the owner's PC, the rig's
/// worst 60 ms), and the ask is taken next whatever else waits. The two callers can afford it: the
/// out-of-memory recovery already waits for the device, and the background release runs with Falcon
/// not in front.
pub(crate) const RELEASE_BOUND: Duration = Duration::from_millis(250);

/// The interface's "release everything now, and tell me when it is done": the tick's retired textures are
/// sent, the upload thread is asked ([`UploadJob::ReleaseAll`]) and its answer waited for, at most `bound`,
/// leaving at once if the device is lost. Used where memory must REALLY be free before the next step: the
/// out-of-memory recovery (`render_upload::step_vram_recovery`) and the background release's log lines.
pub(crate) fn release_uploads_now(
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    lost: &AtomicBool,
    hold: &AtomicBool,
    bound: Duration,
) -> ReleaseAnswer {
    flush_retired();
    let (tx, rx) = std::sync::mpsc::channel();
    if upload_tx.try_send(UploadJob::ReleaseAll { reply: tx }).is_err() {
        hold.store(true, Ordering::Relaxed);
        return ReleaseAnswer::NotSent;
    }
    let until = Instant::now() + bound;
    loop {
        if lost.load(Ordering::Relaxed) {
            return ReleaseAnswer::Lost;
        }
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(bytes) => return ReleaseAnswer::Done(bytes),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return ReleaseAnswer::NotSent,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() >= until => return ReleaseAnswer::TimedOut,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

// ───────────────────────────── U1 — the upload thread (PLAN §39.2) ─────────────────────────────
// `write_texture`'s CPU staging memcpy measured ~1 ms/MB ON THE UI THREAD back when the per-frame
// blur downscale rode this path too (it reads the whole frame): a 12 MB fast frame ate most of a
// 16 ms tick (hence the old one-per-alternating-tick governor) and a 179 MB full-res frame needed
// 16 MB row-banding. This thread pays that cost instead; the tick only wraps the finished
// `wgpu::Texture` into a `slint::Image` (cheap) and runs cache-insert/eviction as before. Since the
// B1 (v0.7.6) blur-mip split moved the downscale into the decode pool, PURE staging here measures
// ~0.03–0.05 ms/MB — so the decode pool, not this stage, is the sustained-throughput bind for the
// scrub tiers on most cards. (The B4 in-app bench probes the FULL per-frame upload cost through this
// thread — create + alloc + poll, ~0.3–0.6 ms/MB — which stays non-binding vs decode at the scrub
// tiers but rises to CO-binding at the 179 MB native tier: measured upload ≈ decode there.)
// wgpu `Device`/`Queue` are internally synchronized, and SAME-QUEUE ordering guarantees a staged
// write executes before any LATER submission (Slint's next frame) samples the texture — no fence.
// The CM (colour-managed) pipeline lives on this thread too; its render pass submits here and is
// ordered identically. Every job answers — success, or `Failed` on a caught panic — so the tick's
// in-flight markers always clear (the §6.1 latch rule: stamped, replied, retryable).

pub(crate) enum UploadJob {
    /// Stage 5 (15 November 2026): "release everything now" ([`release_uploads_now`]). No upload: the
    /// thread drops the retired textures, gives its staging pool and kept source textures back, polls
    /// once, and answers on `reply` with the bytes. Taken before any other waiting job.
    ReleaseAll { reply: Sender<u64> },
    /// The Library's roll (PLAN-B3 D6; `roll_picture.rs`): work that needs this thread's `Stager`, a batch of
    /// thumbnail cells to stage (`Stager::prepare_cells`) or a recorded batch to take back (`done_cells`). Not a
    /// photo upload: it answers on its own channels (nothing goes back on `done_tx`), and it waits its turn behind
    /// the photo view's frames like the other detail-lane jobs.
    Library(crate::roll_picture::UploadWork),
    /// A fast-tier frame: the whole `Decoded` rides in; `rgba` feeds the texture, the rest rides
    /// back for the cache insert. `dst` = the output gamut at send time (CM runs when it differs).
    /// `turns` (v0.8.0) = the composed display turns at send time — the GPU pass rotates the texture
    /// upright while `d.rgba` (and its L2 deposit) stay unrotated.
    Fast { d: Decoded, dst: Gamut, turns: u8 },
    /// v0.7.7 (RAM L2, stage 1): a fast-tier frame served FROM the RAM keep-alive cache instead of
    /// the decode pool — the bytes are already `Arc<[u8]>` (a pointer clone off `L2Store`), so this
    /// stages a texture with NO decode and NO byte copy. It answers as a normal `UploadDone::Fast`
    /// (same gen/dst validation, same VRAM cache insert); the tick-side re-deposit is a no-op since
    /// the entry is already in `L2Store`. `gamut` = the frame's SOURCE gamut (CM to `dst` on the GPU).
    /// `dim` = the L2 entry's want bucket, echoed back so the FastCache insert stays dim-tagged.
    FromRam {
        ticket: crate::photo_flight::Ticket,
        rendition: crate::camera_view::Rendition,
        id: usize,
        gen: u64,
        rgba: Arc<[u8]>,
        w: u32,
        h: u32,
        blur: Arc<[u8]>,
        bw: u32,
        bh: u32,
        dim: u32,
        /// v0.8.0: display turns composed at enqueue (the L2 bytes are unrotated; rotation is the
        /// same GPU UV pass the fresh-decode Fast arm runs).
        turns: u8,
        // v0.7.7 (§57 fix): the LIVE fast tier at enqueue time (L2 entries carry no tier tag —
        // the flip clears L2, so a served entry is always live-tier). Rides into UploadDone::Fast
        // so the drain rejects it if the tier flipped between enqueue and land.
        sup: bool,
        gamut: Gamut,
        dst: Gamut,
    },
    /// A dequeue-validated full-res frame. `started` = dequeue time (the publish log's upload ms).
    /// `turns` (v0.8.0) = composed display turns at send time (rotates in the YUV convert or the
    /// rotation-only pass; the RGBA payload itself stays unrotated).
    /// v0.8.183 (W2): `paced` = this frame was HELD by the publish gate on at least one earlier
    /// tick before it went out — see [`landing_is_production_evidence`].
    Detail { dt: Detail, started: Instant, turns: u8, paced: bool },
    /// A detail-tier upload restored from its own original pixels. The current position
    /// and generation come from this request, so a carried frame can move with its photo.
    DevelopedFromRam { ticket: crate::photo_flight::Ticket, id: usize, gen: u64, frame: DevelopedFrame, turns: u8, started: Instant },
    /// v0.8.170 (ONE DECODE PER SHOT): a FULL-RES frame served from the RAM keep-alive cache — the
    /// [`MasterFrame`] a fast-tier ask decoded earlier, whose want bucket covers the full-res tier's
    /// own target. It is to [`UploadJob::Detail`] exactly what [`UploadJob::FromRam`] is to
    /// [`UploadJob::Fast`]: an `Arc` pointer clone off `L2Store`, no decode, no byte copy, and it
    /// answers as an ordinary `UploadDone::Detail` so the drain has nothing new to learn.
    ///
    /// # THE ONE THING THAT DIFFERS FROM A DECODED FULL-RES FRAME (v0.8.172, G8 — restated, because
    /// # v0.8.170 stated the measurement BACKWARDS)
    ///
    /// **The genuine win, first, because it is the point:** the sharp frame now AGREES with the scrub
    /// frame the user was looking at a moment earlier. Both come off the same master, through the
    /// same GPU colour pass, so the fast→detail seam — a visible step in tone as the sharp frame
    /// lands — closes for every RAM-served shot.
    ///
    /// **What it costs, honestly.** The frame moves from the ASSEMBLY-CM arm (the finish pass
    /// converts inside the decode, on the assembly device) to the RENDERER-CM arm
    /// (`create_texture_cm`, the fast tier's own pass), which is one extra 8-bit quantisation. That
    /// is forced: the L2 contract is that RAM holds SOURCE-gamut pixels precisely so a later output
    /// switch re-converts from the original instead of chaining (v0.8.168 F1 is the record of what
    /// baking costs), so a dst-baked deposit is not an option.
    ///
    /// **The size of it, with the right measurement against the right arm.** v0.8.170's doc cited
    /// v0.8.168's "max 1 LSB … EXACT where src == dst" as though it bounded THIS substitution. It
    /// does not: `hw_photo.rs` measures max 1 LSB only where NO resample is involved, and up to ~6–7
    /// LSB (AdobeRGB) / ~13–15 LSB (a Custom display profile) where one IS — and a RAM serve is
    /// resampled by construction, since the master was decoded to the full-res target and the
    /// renderer scales it to the stage. What actually bounds the arm now in use is `cm_parity.rs`:
    /// the renderer CM pass agrees with the CPU reference to ±1 LSB. That is a bound on the pass, not
    /// on a live A/B of the two arms against each other, and no such A/B exists — saying so is the
    /// L14/L26 discipline this doc failed the first time.
    ///
    /// **B-Y15:** the pass is the FAST tier's (`Lane::Fast`'s own `create_texture_cm`), not a
    /// detail-tier pass wearing a different name — one pipeline, one set of pins, no second
    /// implementation to keep in step.
    ///
    /// `epoch` is the detail tier's develop-config token, read at enqueue exactly as the worker
    /// stamps it — a gamut/res-limit/RAW-mode switch bumps it and the drain drops this frame.
    DetailFromRam {
        ticket: crate::photo_flight::Ticket,
        id: usize,
        gen: u64,
        epoch: u64,
        rgba: Arc<[u8]>,
        w: u32,
        h: u32,
        /// The gamut these bytes ARE IN (the file's own — L2 holds nothing else), and the live
        /// output gamut at enqueue. Equal ⇒ the plain staging write; different ⇒ the CM pass.
        gamut: Gamut,
        dst: Gamut,
        /// Composed display turns at enqueue (the L2 bytes are unrotated, like every L2 resident).
        turns: u8,
        /// Enqueue instant — the `full-res #N published (M ms upload)` line's clock, same as
        /// [`UploadJob::Detail`]'s.
        started: Instant,
    },
    /// A dequeue-validated zoom tile.
    Roi(RoiRes),
    /// E4: a dequeue-validated cropped-YUV zoom tile — the fused convert runs here, then it
    /// answers as a plain `UploadDone::Roi` (the drain is flavour-blind).
    RoiYuv(RoiYuvRes),
    /// B4 (v0.7.6): a benchmark upload probe. Creates `n` textures at `w`×`h` through the SAME
    /// create_texture staging path production frames use — on the REAL upload thread, so it waits
    /// its turn behind any live uploads and includes the real serial cost. Nothing is cached or
    /// displayed. The total ms rides back through `reply` (a private per-probe channel; the normal
    /// `done_tx` path is owned by the tick), so the benchmark worker gets it directly.
    BenchProbe { w: u32, h: u32, n: usize, reply: Sender<f32> },
    /// v0.7.9 (§60): a DETAIL-LANE benchmark contention probe. Stages ONE full-res-detail-sized
    /// texture from a SHARED, pre-allocated buffer (the mixed-load driver injects these at 10/s, and
    /// each injection is a cheap `Arc` pointer clone — never a ~179 MB re-alloc), drops + polls it,
    /// then answers the marker. Unlike `BenchProbe` it is deliberately NOT `is_fast_lane`, so
    /// `pick_upload_idx` deprioritizes it under the shipped browse discipline EXACTLY like a real
    /// `Detail` upload — which is the whole point of the mixed stage. Nothing is cached or displayed,
    /// and it measures nothing itself (it IS the contention), so it needs no private reply channel:
    /// it satisfies the loop's "every job answers" invariant via the ordinary `UploadDone::BenchProbe`.
    BenchDetailProbe { buf: Arc<[u8]>, w: u32, h: u32 },
    /// v0.8.128 (SEL-LAG P1): the frosted-glass BACKDROP mini-render. THE LAST TICK-SIDE UPLOAD.
    ///
    /// `step_blur_backdrop` composed a ~22 KB canvas (0.7 ms of CPU) and then called
    /// `upload_texture` ON THE TICK — and the 07-29 measurement put that create+write at 31.1 ms,
    /// inside ticks of 34–102 ms, because a texture create behind a saturated wgpu queue waits for
    /// the queue rather than for its own 22 KB. That is the whole reason clicking a Selection tile
    /// made the panel scroll badly: the backdrop rebuild landed in the middle of the post-click
    /// upload burst it then had to queue behind.
    ///
    /// The COMPOSE stays on the tick (it reads the fast cache, the frost map, the shot-gamut memo
    /// and the rotation state — all UI-thread-owned, and it is 0.7 ms). Only the staging moves here,
    /// which is the 31.1 ms. `rgba` is the finished canvas; it is small enough that a plain `Vec`
    /// hand-off is cheaper than any sharing scheme.
    Backdrop { rgba: Vec<u8>, w: u32, h: u32 },
    /// Menu pixels are composed on this worker, never on the UI/event thread.
    MenuBackdrop { layers: Vec<crate::backdrop::Layer>, stage: crate::backdrop::Rect,
        region: crate::backdrop::Rect, dst: Gamut, chrome: [u8;3] },
}

pub(crate) enum UploadDone {
    Fast {
        ticket: crate::photo_flight::Ticket,
        id: usize,
        gen: u64,
        w: u32,
        h: u32,
        /// v0.7.7: the frosted-blur mip as `Arc<[u8]>` (was `Vec<u8>`) — a pointer both the VRAM
        /// FastCache tuple and the RAM `L2Store` entry share, so the handoff copies no bytes.
        blur: Arc<[u8]>,
        bw: u32,
        bh: u32,
        /// v0.7.7 (stage 3): the want bucket the pixels were decoded FOR (Decoded::dim / the L2
        /// entry's dim) — the FastCache entry + L2 deposit are tagged with THIS, so a frame that
        /// raced a bucket grow stays honestly old-bucket and gets re-decoded, never laundered.
        dim: u32,
        /// v0.7.7 (§57 fix): the fast TIER (Subsample=false / Supersample=true) the pixels were
        /// decoded at. The drain drops the frame when this ≠ the live `fast_super`, so an old-tier
        /// lander after a Sub/Super tier_flip (which cleared both caches) never enters the VRAM
        /// FastCache OR the RAM L2 — it can't be re-served as a wrong-tier (soft) frame. `dim` can't
        /// discriminate tiers (both share one bucket); this tag is the discriminator. A dropped
        /// index re-enters `wanted` next tick and re-decodes at the live tier — self-healing.
        sup: bool,
        gamut: Gamut,
        /// The OUTPUT gamut this frame was converted to at send time — the drain drops the frame
        /// if the user switched outputs while it was in flight (a stale conversion must not enter
        /// the cache, where a hit would keep showing it; the shot just re-decodes).
        dst: Gamut,
        /// F3 (CODEBASE_REVIEW_2026-07 §5 defect #5): the custom-profile content generation the texture
        /// was CM-converted under (snapshot on THIS upload thread right before create_texture_cm). The
        /// fast tier has no det_epoch, and `Gamut::Custom` is data-less, so a Custom→Custom profile
        /// reload can't be discriminated by `dst`. The drain drops a frame whose gen no longer matches
        /// live — the in-flight old-profile lander that survives `drop_developed_caches`. Only meaningful
        /// when `dst == Gamut::Custom` (the source is never Custom, so a Custom dst always ran the CM pass).
        prof_gen: u64,
        /// v0.8.0: the display turns BAKED INTO `texture` (echo of the job's). The drain drops the
        /// frame when it no longer matches the live effective turns (a rotate landed mid-flight) —
        /// same pattern as the `dst`/`sup` guards. `w`/`h` stay the UNROTATED source dims (the L2
        /// deposit needs them); the drain swaps them for the cache entry when `turns` is odd.
        turns: u8,
        texture: Landed, // stage 5: dropped before a cache takes it, it is freed on the upload thread
        /// v0.7.7 (RAM L2, stage 1): the SOURCE-gamut RGBA the texture was staged from, wrapped in
        /// an `Arc<[u8]>` BEFORE create_texture so the tick can keep it alive in `L2Store` with zero
        /// copy. Dropped by the drain when the `ram_l2` flag is off (byte-identical old path) or when
        /// the entry is already present (a FromRam re-upload).
        rgba: Arc<[u8]>,
        /// v0.8.170 (ONE DECODE PER SHOT) / v0.8.172 (G1): what the RAM L2 should park for this
        /// frame — carried through the upload thread untouched (nothing here stages, reads or
        /// converts a master) purely so the drain can deposit the right bytes under the right bucket
        /// AND flag them as the full-res tier's own. See [`L2Deposit`].
        l2: L2Deposit,
    },
    Detail {
        ticket: crate::photo_flight::Ticket,
        id: usize,
        gen: u64,
        epoch: u64,
        /// UNROTATED decode dims (the drain swaps for the cache entry when `turns` is odd).
        w: u32,
        h: u32,
        ms: u32,
        gpu: bool,
        /// v0.8.0: the display turns baked into `texture` (echo of the job's) — stale-drop guard.
        turns: u8,
        texture: Landed, // stage 5: dropped before a cache takes it, it is freed on the upload thread
        started: Instant,
        /// v0.8.172 (G11): was this frame SERVED FROM RAM rather than decoded? A `DetailFromRam`
        /// answers as an ordinary `Detail` deliberately — the drain has nothing new to learn about
        /// publishing it — but two things downstream must know:
        ///
        ///   * `DetailPace::note_landing` must NOT record it. That probe's samples are what the §43
        ///     advance sites fold into `detail_fps`, the app's estimate of how fast this folder's
        ///     full-res tier can PRODUCE frames, and it throttles the browse. A serve that pays no
        ///     decode at all is not production evidence; folding it in would teach the estimator that
        ///     a saturated video engine had become fast.
        ///
        ///     v0.8.173 (H12) — AND WHAT THE SKIP LEAVES BEHIND IS NOT "nothing". `last_land` stays
        ///     where the previous DECODED landing left it, so the next `on_step` falls to
        ///     `DetailPaceSample::BankAhead` — an UPWARD probe (`DETAIL_FPS_PROBE_UP`, ×1.25 per
        ///     step, and `None` while nothing has been measured). That is the honest sample rather
        ///     than a side effect: the frame WAS ready before the step's window opened, which is
        ///     precisely what `BankAhead` means, and a browse being served from RAM genuinely is
        ///     one the bank is ahead of. What is refused is only the `Produced` arm, which would
        ///     have claimed a PRODUCTION interval for a frame nothing produced in it.
        ///   * `ms` names the SERVE, not a decode (see the upload thread's stamp), so the HUD prints
        ///     a real number instead of the `0` v0.8.170 left it.
        from_ram: bool,
        retained: Option<DevelopedFrame>,
        /// v0.8.183 (W2): …and the SECOND way a landing can fail to be a production measurement —
        /// the publish gate WITHHELD it. `PublishGate::Pace` is a hard 4-publishes/second ceiling
        /// on this tier, so a §43 browse blocked on a paced frame records the PACER's period as the
        /// lane's speed — at full weight, because a pace-delayed window is `held` by construction
        /// and v0.8.127's seed guard cannot see it. Same skip, same `last_land` semantics as
        /// `from_ram`; see [`landing_is_production_evidence`].
        paced: bool,
    },
    Roi { r: RoiRes, texture: Landed },
    /// v0.8.128 (SEL-LAG P1): the staged frosted-backdrop canvas. The tick wraps it into a
    /// `slint::Image` (cheap) and publishes it with the `BlurKey` it parked at submit time.
    Backdrop { texture: Landed, region: Option<crate::backdrop::Rect> },
    /// The job panicked (driver hiccup) — the tick clears its in-flight marker; re-requestable.
    /// v0.8.128: `backdrop` is the backdrop's marker, carried for the same reason the other two are
    /// — a panicked backdrop job whose `bd_inflight` latch is never cleared would wedge the frosted
    /// glass at whatever it last showed for the rest of the session.
    /// v0.8.183 (W6): `fatal` = this failure is a property of the FRAME, not of the moment — a
    /// caught panic, or a payload whose length does not match the dimensions it declares. The drain
    /// latches those into the tier's `failed` set ([`upload_failed_latches`]); the two ordinary
    /// declines (a per-frame fused-YUV refusal, an unbuildable CM pipeline) stay re-requestable
    /// because their retry takes a DIFFERENT path.
    Failed { ticket: crate::photo_flight::Ticket, fast_id: Option<usize>, detail_id: Option<usize>, backdrop: bool, fatal: bool },
    /// B4 (v0.7.6): a BenchProbe finished. The ms already went back to the benchmark worker via the
    /// job's `reply` channel; this marker only satisfies the loop's "every job answers" invariant.
    /// The tick's drain ignores it (no cache / no display state to touch).
    BenchProbe,
}

/// v0.7.9 (§60 Lever 1): the FAST upload lane = fast-tier frames + RAM-served frames + the bench
/// probe (which must measure the same lane fast frames ride). Everything else — full-res `Detail`
/// frames, zoom `Roi`/`RoiYuv` tiles, and the v0.7.9 `BenchDetailProbe` (the mixed-bench contention
/// injection) — is the DETAIL lane, preempted by the fast lane during an active browse so a stopped
/// user's sharp tier fills only once the fast traffic drains.
pub(crate) fn is_fast_lane(job: &UploadJob) -> bool {
    // LV15 (§6.0): EXHAUSTIVE classification — NO wildcard arm, so a future `UploadJob` variant is a
    // COMPILE ERROR here until its lane is chosen by hand. (The old `matches!` allowlist silently sank
    // any unlisted variant into the detail lane.) Fast lane = fast-tier frames + RAM-served frames + the
    // upload bench probe (which must measure the same lane fast frames ride); everything else = detail.
    match job {
        UploadJob::Fast { .. } | UploadJob::FromRam { .. } | UploadJob::BenchProbe { .. } => true,
        UploadJob::ReleaseAll { .. } => true, // no upload at all; `pick_photo_upload` takes it first
        UploadJob::Library(_) => false,
        UploadJob::Detail { .. }
        // v0.8.170: a RAM-served full-res is a FULL-RES frame — the sharp tier, the one the browse
        // discipline deliberately makes wait behind the frames the user is scrubbing through. It
        // costs less than a decoded one (no decode, no copy) but it stages the same ~19.7 MB on the
        // renderer's own queue, which is the quantity this lane split exists to order.
        | UploadJob::DetailFromRam { .. }
        | UploadJob::DevelopedFromRam { .. }
        | UploadJob::Roi(_)
        | UploadJob::RoiYuv(_)
        // v0.8.128 (SEL-LAG P1): the frosted backdrop is a ~22 KB SETTLE-TIME COSMETIC. It goes in
        // the detail lane deliberately — it must never preempt a fast frame the user is browsing
        // toward, and being made to wait behind a burst is the CORRECT outcome for it, not a
        // regression. (It is excluded from the detail-lane starvation tripwire for exactly that
        // reason — see the tripwire's own note.)
        | UploadJob::Backdrop { .. } | UploadJob::MenuBackdrop { .. }
        | UploadJob::BenchDetailProbe { .. } => false,
    }
}

/// Identity of a photo upload. Cosmetic/benchmark work can never acquire foreground priority.
pub(crate) fn upload_photo(job: &UploadJob) -> Option<(u64, usize)> {
    match job {
        UploadJob::Fast { d, .. } => d.ticket.destination(d.gen,d.id),
        UploadJob::FromRam { ticket,gen,id,.. } | UploadJob::DetailFromRam { ticket,gen,id,.. }
        | UploadJob::DevelopedFromRam { ticket,gen,id,.. } => ticket.destination(*gen,*id),
        UploadJob::Detail { dt, .. } => dt.ticket.destination(dt.gen,dt.id),
        UploadJob::Roi(r) => r.crop.key.destination(),
        UploadJob::RoiYuv(r) => r.meta.crop.key.destination(),
        UploadJob::Backdrop { .. } | UploadJob::MenuBackdrop { .. } | UploadJob::BenchProbe { .. } | UploadJob::BenchDetailProbe { .. }
        | UploadJob::ReleaseAll { .. } | UploadJob::Library(_) => None,
    }
}

/// Serve the oldest queued upload for the displayed photo before neighbor frames,
/// regardless of resolution. Otherwise preserve the established browse discipline.
pub(crate) fn pick_photo_upload<'a>(jobs: impl Iterator<Item = &'a UploadJob> + Clone,
    focus: Option<(u64, usize)>, priority: bool) -> usize {
    // Stage 5: "release everything now" is not an upload and is never made to wait for one.
    if let Some(i) = jobs.clone().position(|j| matches!(j, UploadJob::ReleaseAll { .. })) { return i; }
    if priority {
        if let Some(focus) = focus {
            if let Some(i) = jobs.clone().position(|j| upload_photo(j) == Some(focus)) { return i; }
        }
        // An opened menu is an explicit interaction. Its small backdrop follows
        // the displayed photo, ahead of speculative neighboring uploads.
        if let Some(i) = jobs.clone().position(|j| matches!(j, UploadJob::MenuBackdrop { .. })) { return i; }
    }
    pick_upload_idx(jobs.map(is_fast_lane), priority)
}

impl UploadDone {
    pub(crate) fn owner(&self, generation: u64) -> Option<(bool, usize)> {
        let (ticket, gen, place, fast) = match self {
            Self::Fast { ticket, gen, id, .. } => (ticket, *gen, *id, true),
            Self::Detail { ticket, gen, id, .. } => (ticket, *gen, *id, false),
            Self::Failed { ticket, fast_id: Some(i), .. } => (ticket, generation, *i, true),
            Self::Failed { ticket, detail_id: Some(i), .. } => (ticket, generation, *i, false),
            _ => return None,
        };
        ticket.destination(gen, place).filter(|(g,_)| *g == generation).map(|(_,i)| (fast,i))
    }

    pub(crate) fn relocate(&mut self, generation: u64, selected: usize) -> bool {
        match self {
            Self::Fast { ticket, gen, id, w, h, l2, turns, dim, .. } => {
                let Some(at) = ticket.publish(*gen, *id, generation, selected) else { return false };
                if !ticket.preview_serves(l2.rendition(), (*w,*h), *turns, *dim) { return false; }
                *id = at;
                *gen = generation;
            }
            Self::Detail { ticket, gen, id, .. } => {
                let Some(at) = ticket.publish(*gen, *id, generation, selected) else { return false };
                *id = at;
                *gen = generation;
            }
            Self::Failed { ticket, fast_id, detail_id, .. } => {
                for id in [fast_id, detail_id].into_iter().flatten() {
                    let Some(at) = ticket.publish(generation, *id, generation, selected) else { return false };
                    *id = at;
                }
            }
            _ => {}
        }
        true
    }
}

/// v0.7.9 (§60 Lever 1): which backlog entry (in arrival order) the upload thread processes next.
/// `is_fast` yields each entry's lane (true = fast). `priority` = `detail_sched && !zoom_sharp`.
/// When set, take the OLDEST fast-lane job (its position); with none pending, take the front (oldest
/// detail). When clear (flag OFF, or the zoom-sharp bypass), take the front unconditionally = plain
/// arrival order (byte-identical to the pre-v0.7.9 single-queue thread). Across iterations this
/// drains ALL fast-lane jobs — including ones that arrive mid-detail-wait — before any detail job,
/// which is exactly the fast-preempts-detail discipline. Zero-alloc: the loop passes a borrowing
/// map over the backlog; `priority == false` short-circuits without consuming the iterator.
pub(crate) fn pick_upload_idx(is_fast: impl Iterator<Item = bool>, priority: bool) -> usize {
    if priority {
        is_fast.enumerate().find(|(_, f)| *f).map(|(i, _)| i).unwrap_or(0)
    } else {
        0
    }
}

/// The upload thread's IDLE reclaim (2026-10-25, graphics-memory sharing round 1).
///
/// A texture staged with `write_texture` keeps its staging buffer in the queue's PENDING writes
/// until some submission carries them, and on this queue only Slint's frames submit. So uploads
/// nobody displays — the stillness fill banking full-resolution neighbours — held every staging
/// buffer until the next redraw: nine of 178 MB for about 50 s in the 25 October measurement, on
/// the card itself under Vulkan. Polling alone frees none of it (Codex's 24 October probe). When
/// the thread goes idle after staging anything, ONE empty submit hands the writes to the GPU; this
/// poll and the 250 ms idle polls after it free the buffers once the GPU is done. Never a wait:
/// the poll is non-blocking, and an idle thread submits at most once per burst.
///
/// Stage 4 (15 November 2026): an upload of 1 MiB or more now carries its copy in its own submit
/// (`falcon_gpu::stage`), so what this still hands over is the small writes that kept `write_texture`
/// and any upload that fell back to it. The idle polls also bring the pooled buffers' maps back.
pub(crate) fn idle_reclaim(gpu: &Gpu, staged: &mut bool) {
    if std::mem::take(staged) {
        falcon_gpu::submits::note(); // the glass log's submit count
        gpu.1.submit(std::iter::empty());
    }
    let _ = gpu.0.poll(wgpu::PollType::Poll);
}

pub(crate) fn spawn_upload_thread(
    gpu_rx: Receiver<Gpu>,
    job_rx: Receiver<UploadJob>,
    done_tx: Sender<UploadDone>,
    output_gamut: std::sync::Arc<AtomicU32>,
    yuv_enabled: std::sync::Arc<AtomicBool>,
    // D4 (W4): degradation bits the tick drains into the events centre (they were log-only):
    // bit 1 = the fused YUV pipeline failed to build (permanent RGBA fallback); bit 2 = a job
    // panicked and its frame was skipped.
    degraded: std::sync::Arc<AtomicU32>,
    // B1 (v0.7.6): ON = the decode pool already made the frosted-blur mip (carried in `d.blur`);
    // this thread just moves it through, staying staging-only. OFF = the old W2 path (this thread
    // computes the mip per frame). Read per job so the dev toggle takes effect live.
    async_blur: std::sync::Arc<AtomicBool>,
    // v0.7.9 (§60 Lever 1): fast-lane priority on/off (the shared browse-scheduling flag). OFF =
    // strict arrival order (byte-identical to the pre-v0.7.9 thread).
    detail_sched: std::sync::Arc<AtomicBool>,
    // v0.7.9 (§60 Lever 1): the tick's live zoom_sharp_active() mirror. TRUE = zoomed always-sharp
    // browse, where the DETAIL tier is the paced display path (§43) → revert to arrival order so a
    // fast frame never preempts the sharp frame the user is watching. Read per job.
    zoom_sharp: std::sync::Arc<AtomicBool>,
    focus: Arc<Mutex<Option<(u64, usize)>>>,
    ram_l2: Arc<AtomicBool>,
    // Stage 4 (15 November 2026): what the pooled staging needs from the app.
    stage: StageLink,
) {
    std::thread::spawn(move || {
        // The photo's last step to the screen goes ahead of the workers (Windows; `prep_priority`).
        crate::prep_priority::raise_current_thread_for_screen("upload");
        let Ok(gpu) = gpu_rx.recv() else { return };
        // The staging pool and the kept source textures (`falcon_gpu::stage`). Two buffers per size on a
        // card that shares the system's memory, three otherwise.
        let shared_memory = matches!(
            gpu.0.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
        );
        let mut stager = Stager::new(shared_memory, stage.memory, stage.lost.clone());
        // The CM pipeline is built lazily on this thread now (it renders here). Same tried-latch
        // degradation: a pipeline failure falls back to un-managed uploads forever, never a loop.
        let ct_store: RefCell<Option<ColorTransform>> = RefCell::new(None);
        let ct_tried = Cell::new(false);
        // U2: the fused YUV→RGBA(+gamut) pipeline, lazy. On a build failure, `yuv_enabled` flips
        // off so the DETAIL + ROI WORKERS stop producing YUV payloads (else a re-request would
        // loop back here forever); the frame is re-requested and takes the RGBA path. One build
        // path for both the Detail and RoiYuv (E4) arms — same tried-latch, no drift.
        let mut yuv_conv: Option<falcon_gpu::YuvConvert> = None;
        let mut yuv_tried = false;
        let build_yuv = |conv: &mut Option<falcon_gpu::YuvConvert>, tried: &mut bool| {
            if conv.is_none() && !*tried {
                *tried = true;
                match falcon_gpu::YuvConvert::new(&gpu.0) {
                    Ok(c) => *conv = Some(c),
                    Err(e) => {
                        yuv_enabled.store(false, Ordering::Relaxed);
                        degraded.fetch_or(1, Ordering::Relaxed); // D4: surface it
                        log_event(&format!(
                            "yuv: fused pipeline failed to build ({e}) — YUV publishes stay on the RGBA path"
                        ));
                    }
                }
            }
        };
        // v0.7.9 (§60 Lever 1): a reorder buffer over the SINGLE job channel (no second Sender to
        // out-live — shutdown stays "exit when the channel disconnects"). Each iteration drains
        // whatever is queued into `backlog` (arrival order preserved), then picks the next job:
        // fast-lane first, unless the flag is off or zoom-sharp is live → arrival order. Outstanding
        // jobs are already capped tick-side (≤2 fast + ≤1 detail + ≤2 tiles < the 8-deep channel), so
        // the backlog holds a handful of entries — the bound-8 backpressure is unchanged.
        let mut backlog: std::collections::VecDeque<(Instant, UploadJob)> =
            std::collections::VecDeque::new();
        // Tripwire rate-limit: seed 10 s in the past so the first qualifying stall logs immediately.
        let mut last_tripwire = Instant::now() - std::time::Duration::from_secs(10);
        // 2026-10-25: anything staged since this thread last submitted — see `idle_reclaim`.
        let mut staged = false;
        loop {
            // E2: device reclaim lives HERE now, not on the tick. The per-tick poll's "costs
            // microseconds" assumption broke under heavy traffic — measured 26–52 ms (spikes to
            // 98 ms) per TICK at 39 MB frames × ~22 uploads/s, the direct cause of unsmooth
            // scrubbing / laggy zoom-drag / choppy strip glide (2026-07-06 tickprof bisect:
            // every slow tick was the up_roi+poll step, all three of v0.3.53/54/55 alike).
            // Busy path: poll after every job (below). Idle path: a 250 ms recv timeout polls
            // so destroys queued by tick-side evictions/cache-clears still reclaim (the iGPU
            // shared-RAM leak the tick poll originally guarded) — at zero tick cost.
            //
            // REFILL: block ONLY when we hold nothing (idle path = the old recv_timeout, exact
            // shutdown + poll semantics); otherwise never block while jobs wait.
            if backlog.is_empty() {
                match job_rx.recv_timeout(std::time::Duration::from_millis(250)) {
                    Ok(j) => backlog.push_back((Instant::now(), j)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        idle_reclaim(&gpu, &mut staged);
                        stage.tend(&mut stager);
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            // Non-blocking drain of everything else queued right now (keeps arrival order).
            loop {
                match job_rx.try_recv() {
                    Ok(j) => backlog.push_back((Instant::now(), j)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    // Senders gone: finish the backlog we hold, then the empty-backlog recv_timeout
                    // above returns Disconnected → return (done_tx.send failing also exits us).
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
            // PICK: fast-lane preempts detail unless the flag is off or zoom-sharp is live (§43).
            let priority =
                detail_sched.load(Ordering::Relaxed) && !zoom_sharp.load(Ordering::Relaxed);
            let foreground = focus.try_lock().ok().and_then(|f| *f);
            let idx = pick_photo_upload(backlog.iter().map(|(_, j)| j), foreground, priority);
            let (enqueued, job) = backlog.remove(idx).expect("backlog is non-empty after refill");
            // Stage 5: "release everything now". Not an upload: answered here, on the ask's own channel
            // (the tick holds no in-flight marker for it, so nothing goes back on `done_tx`), then the
            // loop goes on.
            let job = match job {
                UploadJob::ReleaseAll { reply } => {
                    let bytes = stage.release_all(&gpu, &mut stager);
                    let _ = reply.send(bytes);
                    continue;
                }
                // The Library's roll: its own work with this thread's `Stager` (see the variant). A panic costs that
                // work only. The poll brings the staging buffers' maps back, as after an upload.
                UploadJob::Library(work) => {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&gpu.0, &mut stager))).is_err() {
                        log_event("upload: a piece of the Library's work panicked (skipped)");
                    }
                    let _ = gpu.0.poll(wgpu::PollType::Poll);
                    continue;
                }
                other => other,
            };
            // TRIPWIRE: a detail-lane job that waited > 1 s means Lever 2 let a browse burst grow too
            // big for the fast lane to clear in time — the signal to revisit. One line per ~5 s.
            // Bench-injected contention is EXPECTED to wait; the tripwire is for LIVE browse bursts
            // only, so BenchDetailProbe never trips it (real Detail/Roi/RoiYuv still do).
            // v0.8.128 (SEL-LAG P1): `Backdrop` is excluded for the same reason `BenchDetailProbe`
            // is — a settle-time cosmetic waiting out a browse burst is the DESIGNED behaviour, not
            // the Lever-2 signal this tripwire exists to raise. Leaving it in would turn every
            // ordinary burst into a spurious "fast lane saturated" line.
            if !is_fast_lane(&job)
                && !matches!(
                    &job,
                    UploadJob::BenchDetailProbe { .. } | UploadJob::Backdrop { .. } | UploadJob::MenuBackdrop { .. }
                )
            {
                let waited = enqueued.elapsed();
                if waited > std::time::Duration::from_secs(1)
                    && last_tripwire.elapsed() > std::time::Duration::from_secs(5)
                {
                    last_tripwire = Instant::now();
                    log_event(&format!(
                        "upload: detail job waited {} ms before start (fast lane saturated — a browse burst outran Lever 2)",
                        waited.as_millis()
                    ));
                }
            }
            let ticket = match &job {
                UploadJob::Fast { d, .. } => d.ticket.clone(),
                UploadJob::Detail { dt, .. } => dt.ticket.clone(),
                UploadJob::FromRam { ticket, .. } | UploadJob::DetailFromRam { ticket, .. }
                | UploadJob::DevelopedFromRam { ticket, .. } => ticket.clone(),
                _ => Default::default(),
            };
            let (fast_id, detail_id, backdrop) = match &job {
                UploadJob::Fast { d, .. } => (Some(d.id), None, false),
                UploadJob::FromRam { id, .. } => (Some(*id), None, false),
                UploadJob::Detail { dt, .. } => (None, Some(dt.id), false),
                // v0.8.170: a RAM-served full-res holds the SAME single-flight marker a decoded one
                // does (`detail.uploading`), so a panic in its staging must clear it identically.
                UploadJob::DetailFromRam { id, .. } | UploadJob::DevelopedFromRam { id, .. } => (None, Some(*id), false),
                UploadJob::Backdrop { .. } | UploadJob::MenuBackdrop { .. } => (None, None, true),
                UploadJob::Roi(_) | UploadJob::RoiYuv(_)
                | UploadJob::BenchProbe { .. } | UploadJob::BenchDetailProbe { .. } | UploadJob::ReleaseAll { .. }
                | UploadJob::Library(_) => (None, None, false),
            };
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut return_failed = false;
            match job {
                UploadJob::ReleaseAll { .. } | UploadJob::Library(_) => unreachable!("answered above, before any upload"),
                // v0.8.170 (ONE DECODE PER SHOT): the full-res tier's RAM serve. Deliberately the
                // FromRam arm's body with `UploadDone::Detail`'s answer — the bytes are an `Arc`
                // clone off `L2Store`, so there is no decode, no blur mip to rebuild and no copy;
                // the same two-way fork picks the plain staging write or the GPU CM pass.
                UploadJob::DetailFromRam { id, gen, epoch, rgba, w, h, gamut, dst, turns, started, .. } => {
                    // v0.8.172 (B-Y12): TIME THE SERVE. `ms` is the number the dev HUD prints beside
                    // "detail", and v0.8.170 passed a literal 0 — defensible as "no decoder ran", but
                    // what a reader sees is a full-res frame that took no time, on the very arm the
                    // round added. So it names what this frame actually cost: the staging, measured
                    // here, on the thread that pays it. `gpu` stays FALSE and that one IS a fact
                    // rather than a gap: the field names the DECODE engine, and there was no decode.
                    let t_serve = Instant::now();
                    let texture = if gamut == dst {
                        create_texture_rotated(
                            &gpu, &mut stager, color_transform(&gpu.0, &ct_store, &ct_tried).as_ref(),
                            &rgba, w, h, turns,
                        )
                    } else {
                        match &*color_transform(&gpu.0, &ct_store, &ct_tried) {
                            Some(ct) => create_texture_cm(&gpu, &mut stager, ct, &rgba, w, h, gamut, dst, turns),
                            None => create_texture_rotated(&gpu, &mut stager, None, &rgba, w, h, turns),
                        }
                    };
                    // The honest line for this frame is `support::full_res_from_l2_line`, which the
                    // tick logs at enqueue; the publish line the drain prints is the same one a
                    // decoded frame gets, because the upload really did happen and really did cost
                    // what it says.
                    UploadDone::Detail {
                        ticket: ticket.clone(),
                        id, gen, epoch, w, h,
                        ms: t_serve.elapsed().as_millis() as u32,
                        gpu: false, turns, texture: Landed::new(texture), started,
                        retained: None,
                        from_ram: true, // v0.8.172 (G11): not production evidence for the pace probe
                        paced: false,   // …and this arm is not the gate's business either
                    }
                }
                // ── v0.8.183 (W6): THE THUMB DRAIN'S LENGTH CHECK, AT THE TWO HEAVY TIERS ─────────
                // `create_texture_with_data` slices `&data[..w·h·block]`, so a short payload is an
                // unconditional panic on this thread — and until this round the recovery from that
                // panic latched nothing, which made it a loop rather than a lost frame. The thumb
                // drain has checked exactly this since v0.8.0; these two, whose payloads are the
                // ~45 MB and ~180 MB ones, checked nothing. Declining is strictly better than
                // panicking even now that the panic converges: it costs no unwind and it names the
                // frame. (The YUV arm is deliberately not covered here — `YuvConvert::convert`
                // pre-checks its own planes and memoises the refusal per (gen, id).)
                UploadJob::Fast { ref d, .. } if !payload_fits_dims(d.rgba.len(), d.w, d.h) => {
                    log_event(&format!(
                        "upload: scrub frame #{} declined — {} B payload for {}×{} (expected {} B)",
                        d.id, d.rgba.len(), d.w, d.h, (d.w as usize) * (d.h as usize) * 4
                    ));
                    UploadDone::Failed {
                        ticket: ticket.clone(),
                        fast_id: Some(d.id), detail_id: None, backdrop: false, fatal: true,
                    }
                }
                UploadJob::Detail { ref dt, .. }
                    if dt.yuv.is_none() && !payload_fits_dims(dt.rgba.len(), dt.w, dt.h) =>
                {
                    log_event(&format!(
                        "upload: full-res #{} declined — {} B payload for {}×{} (expected {} B)",
                        dt.id, dt.rgba.len(), dt.w, dt.h, (dt.w as usize) * (dt.h as usize) * 4
                    ));
                    UploadDone::Failed {
                        ticket: ticket.clone(),
                        fast_id: None, detail_id: Some(dt.id), backdrop: false, fatal: true,
                    }
                }
                UploadJob::Fast { mut d, dst, turns } => {
                    // B1 (v0.7.6): with `async_blur` ON the PARALLEL decode pool already produced
                    // the frosted-blur mip (browse_cost proved this serial 29.5 ms @3840 read was
                    // the pipeline throttle) — take it and stay staging-only. OFF (or the pool left
                    // it empty across a live flag flip) falls back to the old per-frame downscale.
                    let (blur_vec, bw, bh) = if async_blur.load(Ordering::Relaxed) && !d.blur.is_empty() {
                        (std::mem::take(&mut d.blur), d.bw, d.bh)
                    } else {
                        falcon_decode::downscale_frost_rgba(&d.rgba, d.w, d.h, BLUR_DIM)
                    };
                    // v0.7.7 (RAM L2, stage 1): wrap the SOURCE RGBA + blur mip in Arcs BEFORE
                    // staging, so the tick can park them in the RAM keep-alive cache with zero copy
                    // (the texture stages from the borrowed slice; the Arcs ride back in UploadDone).
                    let rgba: Arc<[u8]> = std::mem::take(&mut d.rgba).into();
                    let blur: Arc<[u8]> = blur_vec.into();
                    // v0.8.0: gamut-managed and/or rotated uploads share ONE fullscreen pass
                    // (create_texture_cm handles all four combos; gamut==dst && turns==0 is the
                    // untouched plain staging write). The `None` arm (CM pipeline failed to build --
                    // the tried-latch never-path) falls back to an un-managed upload; rotation stays
                    // correct there via the CPU rotate inside create_texture_rotated.
                    // F3: snapshot the custom-profile generation BEFORE the CM pass reads the profile
                    // (create_texture_cm → src_to_dst_matrix + the inverse-LUT texture). Snapshotting first
                    // is the SAFE side: if a profile reload races the convert, the gen moves and the drain
                    // drops this frame (re-decodes fresh) rather than ever caching an old-profile texture.
                    let prof_gen = falcon_color::custom_profile_gen();
                    let texture = if d.gamut == dst {
                        create_texture_rotated(
                            &gpu, &mut stager, color_transform(&gpu.0, &ct_store, &ct_tried).as_ref(),
                            &rgba, d.w, d.h, turns,
                        )
                    } else {
                        match &*color_transform(&gpu.0, &ct_store, &ct_tried) {
                            Some(ct) => create_texture_cm(&gpu, &mut stager, ct, &rgba, d.w, d.h, d.gamut, dst, turns),
                            None => create_texture_rotated(&gpu, &mut stager, None, &rgba, d.w, d.h, turns),
                        }
                    };
                    UploadDone::Fast {
                        ticket: ticket.clone(),
                        id: d.id,
                        gen: d.gen,
                        w: d.w,
                        h: d.h,
                        blur,
                        bw,
                        bh,
                        dim: d.dim,
                        sup: d.sup, // §57 fix: carry the decode-time tier tag through untouched
                        gamut: d.gamut,
                        dst,
                        prof_gen, // F3: the custom-profile gen the CM pass converted under
                        turns,
                        texture: Landed::new(texture),
                        rgba,
                        // v0.8.170: carried, never touched. This thread stages the SCRUB frame; the
                        // deposit fact rides beside it so the drain — which owns `L2Store` — can park
                        // the bytes that serve both tiers instead of the ones that serve only one.
                        l2: std::mem::replace(&mut d.l2, L2Deposit::Frame),
                    }
                }
                UploadJob::FromRam { id, gen, rgba, w, h, blur, bw, bh, dim, turns, sup, gamut, dst, rendition, .. } => {
                    // v0.7.7 (RAM L2, stage 1): the bytes are already in RAM (Arc clones off L2Store)
                    // — NO decode, NO blur mip to rebuild, NO copy. Stage the texture from the borrowed
                    // slice (colour-managed on the GPU exactly like the Fast arm when src != dst) and
                    // answer as a normal UploadDone::Fast; the Arcs ride back unchanged (the tick's
                    // re-deposit finds the entry already present and no-ops).
                    let prof_gen = falcon_color::custom_profile_gen(); // F3: gen this CM pass converts under
                    let texture = if gamut == dst {
                        create_texture_rotated(
                            &gpu, &mut stager, color_transform(&gpu.0, &ct_store, &ct_tried).as_ref(),
                            &rgba, w, h, turns,
                        )
                    } else {
                        match &*color_transform(&gpu.0, &ct_store, &ct_tried) {
                            Some(ct) => create_texture_cm(&gpu, &mut stager, ct, &rgba, w, h, gamut, dst, turns),
                            None => create_texture_rotated(&gpu, &mut stager, None, &rgba, w, h, turns),
                        }
                    };
                    // v0.8.170: `L2Deposit::Frame` — a FromRam re-upload IS the L2 entry being served
                    // back, so there is nothing new to deposit and the drain's re-deposit no-ops on
                    // the equal-dim echo exactly as it always has. (v0.8.172 G1: which also means the
                    // echo can never CLEAR a resident's `master` flag — `deposit_wanted` refuses it
                    // before the entry is touched.)
                    UploadDone::Fast { ticket: ticket.clone(), id, gen, w, h, blur, bw, bh, dim, sup, gamut, dst, prof_gen, turns, texture: Landed::new(texture), rgba, l2: L2Deposit::Browse { rendition, _handoff: None } }
                }
                job @ (UploadJob::Detail { .. } | UploadJob::DevelopedFromRam { .. }) => {
                    let (id, gen, frame, turns, started, decode) = match job {
                        UploadJob::Detail { dt, started, turns, paced } => {
                            let pixels = match dt.yuv {
                                Some((planes, gamut)) => DevelopedPixels::SourceYuv(planes, gamut),
                                None => DevelopedPixels::OutputRgba(dt.rgba),
                            };
                            let frame = DevelopedFrame {
                                epoch: dt.epoch, w: dt.w, h: dt.h, pixels: Arc::new(pixels),
                            };
                            (dt.id, dt.gen, frame, turns, started, Some((dt.ms, dt.gpu, paced)))
                        }
                        UploadJob::DevelopedFromRam { id, gen, frame, turns, started, .. } =>
                            (id, gen, frame, turns, started, None),
                        _ => unreachable!(),
                    };
                    // FALCON_DEBUG_FLOAT_DRAG's `:upload` form presses when a full-size upload starts.
                    crate::float_drag_probe::note_full_upload_start();
                    // U2: a planar-YUV payload runs the fused BT.601+gamut pass into the RGBA
                    // texture Slint consumes; the RGBA payload is the plain staging write.
                    // `dst` is read HERE (freshest) — a gamut switch mid-flight is already
                    // invalidated by the det_epoch bump the switch handler performs.
                    let uploaded_at = Instant::now();
                    let texture = match frame.pixels.as_ref() {
                        DevelopedPixels::SourceYuv(f, src) => {
                            build_yuv(&mut yuv_conv, &mut yuv_tried);
                            match &yuv_conv {
                                Some(conv) => {
                                    let dst = Gamut::from_i32(
                                        output_gamut.load(Ordering::Relaxed) as i32
                                    );
                                    // v0.8.165 (QUEUE 5c(ii)): the fused convert PRE-CHECKS the
                                    // device's own reported limits and returns `Result`. The marker
                                    // clears and the reason reaches the log; the re-request takes
                                    // the RGBA path for THIS frame.
                                    //
                                    // v0.8.167 (L43): …and it does NOT de-arm `yuv_enabled`. Every
                                    // `Err` this call can produce is a statement about THIS FRAME —
                                    // empty dims, dims past `max_texture_dimension_2d`, a plane
                                    // shorter than its dims declare (the four `bail!`s in
                                    // `YuvConvert::convert`, and there is no fifth) — so latching
                                    // the session off one 20000 px panorama in a folder of ordinary
                                    // JPEGs threw the fused path away for every later frame that
                                    // WOULD have fitted, and nothing un-set it before the process
                                    // ended. WHAT UN-SETS WHAT, stated: the only latch left is
                                    // `build_yuv`'s, which fires when the PIPELINE cannot be built
                                    // — a property of the device, true for every frame, and
                                    // deliberately one-way because a rebuild would loop; a
                                    // per-frame refusal is per-frame and unlatches by being over.
                                    match sent_if_ok(f.y.len() + f.cb.len() + f.cr.len(), conv.convert_staged(
                                        &gpu.0,
                                        &gpu.1,
                                        &mut stager,
                                        &falcon_gpu::YuvPlanes {
                                            y: &f.y,
                                            cb: &f.cb,
                                            cr: &f.cr,
                                            w: f.w,
                                            h: f.h,
                                            cw: f.cw,
                                            ch: f.ch,
                                        },
                                        *src,
                                        dst,
                                        turns, // v0.8.0: fused rotate -- output dims swap for odd turns
                                    )) {
                                        Ok(t) => t,
                                        Err(e) => {
                                            degraded.fetch_or(1, Ordering::Relaxed);
                                            note_yuv_refused(gen, id, YuvRequest::Detail(frame.epoch));
                                            log_event(&format!(
                                                "yuv: the fused convert declined this frame ({e}) \
                                                 — THIS shot falls back to the RGBA path; the \
                                                 fused path stays armed for every other frame"
                                            ));
                                            return_failed = true;
                                            placeholder_texture(&gpu, &mut stager)
                                        }
                                    }
                                }
                                None => {
                                    // pipeline unavailable — reply Failed so the marker clears;
                                    // the re-request takes the RGBA path (yuv_enabled is off).
                                    return_failed = true;
                                    placeholder_texture(&gpu, &mut stager)
                                }
                            }
                        }
                        // The RGBA payload was colour-managed on the CPU (worker-side transform),
                        // so only the rotation remains -- the pass-through pass (or plain staging
                        // write at turns 0).
                        DevelopedPixels::OutputRgba(rgba) => create_texture_rotated(
                            &gpu, &mut stager, color_transform(&gpu.0, &ct_store, &ct_tried).as_ref(),
                            rgba, frame.w, frame.h, turns,
                        ),
                    };
                    if return_failed {
                        UploadDone::Failed {
                            ticket: ticket.clone(),
                            fast_id: None,
                            detail_id: Some(id),
                            backdrop: false,
                            // Both routes here are per-FRAME declines with their own memo, and each
                            // steers the re-request onto the RGBA path — a different upload, not
                            // the same one again. Latching them would throw the fallback away.
                            fatal: false,
                        }
                    } else {
                        let (ms, gpu, paced) = decode.unwrap_or_else(|| (uploaded_at.elapsed().as_millis() as u32, false, false));
                        UploadDone::Detail {
                            ticket: ticket.clone(),
                            id, gen, epoch: frame.epoch, w: frame.w, h: frame.h, ms, gpu,
                            turns,
                            texture: Landed::new(texture),
                            started,
                            from_ram: decode.is_none(),
                            paced,
                            retained: (decode.is_some() && ram_l2.load(Ordering::Relaxed)).then_some(frame),
                        }
                    }
                }
                UploadJob::Roi(mut r) => {
                    if let Some(t) = &mut r.timing { t.upload_start = Some(Instant::now()); }
                    // v0.8.0: the tile pixels are an unrotated source crop (already dst-gamut);
                    // rotate upright with the same UV pass the full frames use (turns 0 = plain).
                    let texture = create_texture_rotated(
                        &gpu, &mut stager, color_transform(&gpu.0, &ct_store, &ct_tried).as_ref(),
                        &r.rgba, r.w, r.h, r.turns,
                    );
                    r.rgba = Vec::new(); // consumed — don't echo ~100 MB back through the channel
                    if let Some(t) = &mut r.timing { t.upload_submit = Some(Instant::now()); }
                    UploadDone::Roi { r, texture: Landed::new(texture) }
                }
                UploadJob::RoiYuv(mut r) => {
                    if let Some(t) = &mut r.meta.timing { t.upload_start = Some(Instant::now()); }
                    // E4: the fused convert runs src→meta.gamut over the CROPPED planes (half
                    // the upload bytes of an RGBA tile, one fewer 8-bit quantisation, and the
                    // tile now matches the DETAIL tier exactly — the parity harness's roi arm).
                    build_yuv(&mut yuv_conv, &mut yuv_tried);
                    match &yuv_conv {
                        Some(conv) => {
                            // v0.8.165 (QUEUE 5c(ii)): as the Detail arm — the device's own limits,
                            // asked before `create_texture` can meet them. A declined TILE needs no
                            // in-flight marker cleared (tiles are re-requested by viewport
                            // coverage).
                            //
                            // v0.8.167 (L43): and, as the Detail arm, the refusal is remembered
                            // against the SHOT (`note_yuv_refused`) rather than latched against the
                            // session — the ROI worker asks the same memo, so the coverage
                            // re-request crops RGBA for this file and every other file keeps the
                            // fused tile path.
                            match sent_if_ok(r.planes.y.len() + r.planes.cb.len() + r.planes.cr.len(), conv.convert_staged(
                                &gpu.0,
                                &gpu.1,
                                &mut stager,
                                &falcon_gpu::YuvPlanes {
                                    y: &r.planes.y,
                                    cb: &r.planes.cb,
                                    cr: &r.planes.cr,
                                    w: r.planes.w,
                                    h: r.planes.h,
                                    cw: r.planes.cw,
                                    ch: r.planes.ch,
                                },
                                r.planes.src,
                                r.meta.gamut,
                                r.meta.turns, // v0.8.0: fused rotate (dims swap for odd turns)
                            )) {
                                Ok(texture) => {
                                    if let Some(t) = &mut r.meta.timing { t.upload_submit = Some(Instant::now()); }
                                    UploadDone::Roi { r: r.meta, texture: Landed::new(texture) }
                                }
                                Err(e) => {
                                    degraded.fetch_or(1, Ordering::Relaxed);
                                    if let Some((g, i)) = r.meta.crop.key.destination() { note_yuv_refused(g, i, YuvRequest::Zoom); }
                                    log_event(&format!(
                                        "yuv: the fused convert declined this zoom tile ({e}) — \
                                         THIS shot's tiles fall back to the RGBA path"
                                    ));
                                    UploadDone::Failed {
                                        ticket: Default::default(), fast_id: None,
                                        detail_id: None,
                                        backdrop: false,
                                        fatal: false, // per-frame, memoised, retried on the RGBA path
                                    }
                                }
                            }
                        }
                        // Pipeline unavailable (a mid-flight build failure): drop the tile.
                        // No in-flight marker to clear — tiles are re-requested by viewport
                        // coverage, and `yuv_enabled` is off now so the retry routes RGBI.
                        None => UploadDone::Failed {
                            ticket: Default::default(), fast_id: None, detail_id: None, backdrop: false, fatal: false,
                        },
                    }
                }
                UploadJob::BenchProbe { w, h, n, reply } => {
                    // B4 (v0.7.6): time `n` create_texture_rgba stages of a want-sized dummy frame
                    // on THIS device — the exact serial per-frame upload cost production pays.
                    // Never cached, never displayed.
                    //
                    // v0.8.174 (F0) — AND EACH STAGE IS SUBMITTED, which is the whole round. The
                    // drop + poll below was written believing it bounded VRAM to one live texture;
                    // it did not, and could not. `create_texture_rgba` is `create_texture_with_data`
                    // = a create plus a `write_texture` that is NEVER SUBMITTED, and v0.8.166's
                    // discovery is verbatim: the pending write pins BOTH the texture and its
                    // full-size staging buffer until the next `queue.submit` from ANY thread. So
                    // `drop(tex)` freed nothing, `poll(Poll)` reclaimed nothing, and the loop
                    // accumulated every iteration — ~900 MB at the sub tier and ~1.6 GB at the
                    // super tier on the owner's 08-07 iGPU laptop, whose whole shared budget is
                    // 4244 MB. A real browse never showed this because Slint redraws every frame
                    // and every frame submits; a benchmark on the static welcome card gives Slint
                    // no reason to draw at all, so nothing ever flushed. One empty submit per
                    // iteration (the `create_texture_cm` pattern, ~1660 above) executes the copy,
                    // after which the drop + poll do exactly what they always claimed: peak falls
                    // to one texture + one staging. It also makes the probe HONEST — it now times
                    // the copy the app really pays, not a queue-fill.
                    //
                    // FLAG-AWARE (v0.7.6 fix): the probe must mirror the SERIAL upload thread's real
                    // per-frame work for the CURRENT async_blur mode, so each mode is measured where
                    // its cost actually lives. With async_blur ON the decode pool builds the frosted-
                    // blur mip (the decode bench already times it) and this thread stays staging-only
                    // → probe = create_texture only. With async_blur OFF the pool skips the blur and
                    // THIS serial thread pays the ~29.5 ms downscale_rgba per frame (the Fast arm
                    // above), so the probe runs that identical downscale once per iteration BEFORE the
                    // upload — otherwise the blur cost lands in NEITHER bench stage and OFF-mode
                    // "(sustained)" over-reports. Read the same Arc the Fast arm reads (in scope here).
                    let blur_here = !async_blur.load(Ordering::Relaxed);
                    let dummy = vec![0u8; (w as usize) * (h as usize) * 4];
                    // v0.8.174 (F1): the loop's CONTROL is `bench_probe_ms` — it re-reads the run's
                    // OOM latch per iteration and answers 0.0 (non-binding) the moment it is set.
                    let ms = bench_probe_ms(n, || {
                        if blur_here {
                            // Exactly the Fast arm's OFF-mode per-frame mip (same buffer, dims, BLUR_DIM).
                            std::hint::black_box(falcon_decode::downscale_frost_rgba(&dummy, w, h, BLUR_DIM));
                        }
                        let tex = create_texture_rgba(&gpu, &mut stager, &dummy, w, h);
                        falcon_gpu::submits::note(); // the glass log's submit count
                        gpu.1.submit(std::iter::empty()); // F0: execute the write (see above) …
                        drop(tex); // … not cached — this is a throughput probe, not a real frame …
                        let _ = gpu.0.poll(wgpu::PollType::Poll); // … and NOW the poll reclaims.
                    });
                    let _ = reply.send(ms); // benchmark worker is blocked on recv_timeout
                    UploadDone::BenchProbe
                }
                UploadJob::BenchDetailProbe { buf, w, h } => {
                    // v0.7.9 (§60): a detail-lane contention injection for the MIXED bench stage —
                    // stage ONE detail-sized texture from the SHARED buffer (no per-injection alloc),
                    // then submit + drop + poll it (mirroring the real detail upload). Because this
                    // arm rides the DETAIL lane, the shipped priority discipline defers it behind the
                    // stage's fast probes exactly as it would a live full-res upload — so the fast
                    // rate the stage measures is the true contended browse rate. Never cached or
                    // displayed; answers only the loop-invariant marker.
                    //
                    // v0.8.174 (F0): these are the ~17.5–179 MB injections, arriving at 10/s for the
                    // length of two mixed stages — the SAME unsubmitted-write accumulation as the
                    // loop above, from the other side. The submit is what makes the drop + poll real.
                    // (F1): once the run's OOM latch is set the injection is skipped entirely — the
                    // stage is being abandoned, and staging more bytes into a device that has just
                    // refused memory buys nothing but a longer error storm. It still ANSWERS, because
                    // the upload thread's loop invariant is that every job does.
                    if !bench_oom_fired() {
                        let tex = create_texture_rgba(&gpu, &mut stager, &buf, w, h);
                        falcon_gpu::submits::note(); // the glass log's submit count
                        gpu.1.submit(std::iter::empty());
                        drop(tex);
                        let _ = gpu.0.poll(wgpu::PollType::Poll);
                    }
                    UploadDone::BenchProbe
                }
                // v0.8.128 (SEL-LAG P1): THE 31.1 ms, off the tick. A plain staging write of the
                // already-composed canvas — no colour transform, no rotation, no cache: the tick
                // did all of that when it built the bytes. The Slint `Image` wrap stays on the UI
                // thread (it must), but that is the cheap half.
                UploadJob::Backdrop { rgba, w, h } => {
                    UploadDone::Backdrop { texture: Landed::new(create_texture_rgba(&gpu, &mut stager, &rgba, w, h)), region: None }
                }
                UploadJob::MenuBackdrop { layers, stage, region, dst, chrome } => {
                    let at = Instant::now();
                    let (rgba,w,h) = crate::backdrop::compose_menu(&layers,stage,region,dst,chrome);
                    let compose_us = at.elapsed().as_micros();
                    let texture = create_texture_rgba(&gpu, &mut stager, &rgba, w, h);
                    static TRACE_MENU: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if *TRACE_MENU.get_or_init(|| std::env::var_os("FALCON_TRACE_GLASS").is_some()) {
                        log_event(&format!("glass-menu: canvas={w}x{h} compose_us={compose_us} worker_total_us={}",at.elapsed().as_micros()));
                    }
                    UploadDone::Backdrop { texture: Landed::new(texture), region: Some(region) }
                }
            }
            }));
            let msg = match done {
                Ok(d) => d,
                Err(_) => {
                    // v0.8.183 (W6): the line used to end "(re-requestable)" and MEAN it — the
                    // drain cleared the in-flight marks, latched nothing, and the asker's `find`
                    // put the id straight back into `wanted`. A panic here is a property of the
                    // FRAME (a payload that does not match its dims slices out of bounds in
                    // `create_texture_with_data`), so the same bytes take the same path and panic
                    // again, forever — the v0.8.157 §2 shape ("487 attempts in 26 s on one file")
                    // one hop downstream. `fatal` is what makes the drain latch it.
                    log_event("upload thread: job panicked — frame skipped and LATCHED (asked once)");
                    degraded.fetch_or(2, Ordering::Relaxed); // D4: surface it
                    // Stage 4: a staging buffer the job had on loan would never come back; start clean.
                    stager.release();
                    UploadDone::Failed { ticket, fast_id, detail_id, backdrop, fatal: true }
                }
            };
            if done_tx.send(msg).is_err() {
                return; // the app is shutting down
            }
            staged = true;
            // E2 busy-path reclaim: destroys from the evictions this upload just caused (plus the
            // U2 transient YUV plane textures) are processed here, overlapped with the next job's
            // decode — instead of stalling the UI tick. Also drains our own submissions' cleanup.
            // Stage 4: this poll is also what brings the pooled staging buffers' maps back. Poll, never
            // Wait: a blocking poll holds the device's fence and the drawing thread's submit with it.
            let _ = gpu.0.poll(wgpu::PollType::Poll);
            stage.tend(&mut stager);
        }
    });
}

#[cfg(test)]
#[path = "gpu_upload_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::test_gpu;

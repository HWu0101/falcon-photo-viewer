//! A7 batch 2 (16 November 2026): C2, the owner's pick for the title bar: "the built soft-edge curve, deeper and
//! stronger only over bright pictures, with no step, and exactly as built over a dark one". The reference is the
//! sketch's `tb_smooth.py` (variant C2): shade(d, x) = (1 - w) 0.75 (1 - d/55)^3 + w s1 (1 - d/103)^3, w(x) the
//! smoothstep from an encoded brightness of 143.5 to 255 of the brightest 24 px window of the clear picture under the
//! bar (rows 0 to 44), taken within 48 px either side along the bar and smoothed with a Gaussian of sigma 48 px.
//!
//! This is the bar's use of the BrightField (the pills' adaptive passes stopped one step earlier: the brightest box
//! mean in 6 px cells, computed on the GPU in the same frame from the band's own frame copy, nothing read back but the
//! one residual texel that keeps frames coming while w eases). The architect's ruling 2: the band composes the whole
//! formula above the title bar's bottom (44 px) and only today's shade from there down; the rest, down to 103 px, is a
//! straight-alpha overlay drawn in the stage under its controls ([`C2Row::encode_overlay`]).

use anyhow::{bail, Result};

const WGSL: &str = include_str!("c2.wgsl");
/// The cells along the bar the textures hold (a cell is 6 logical px: 1280 cells is an 7680 px wide frame at 100 %).
pub const MAX_CELLS: u32 = 2048;
/// The bar's rows the box pass holds (44 logical px at up to 400 %).
pub const MAX_BAR_ROWS: u32 = 176;
const FMT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The sketch's numbers (`tb_smooth.py`, C2; `PLAN-A3.md` section 15).
pub const CELL: f32 = 6.0;
pub const BOX: f32 = 24.0;
pub const BAR: f32 = 44.0;
pub const MAX_R: f32 = 48.0;
pub const SIGMA: f32 = 48.0;
pub const L1: f32 = 103.0;
pub const S1: f32 = 1.0;
pub const SNAP: f32 = 1.0 / 1024.0;

/// The encoded grey (0..255) on which bare `#f7f7f7` keeps 3 : 1 (`tb_smooth.E0`, 143.5).
pub fn e0() -> f32 {
    let lin = |e: f64| if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) };
    let enc = |l: f64| if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    let yw = lin(247.0 / 255.0);
    (enc((yw + 0.05) / 3.0 - 0.05) * 255.0) as f32
}

/// One frame's measure at `scale` over a frame `frame_w` device px wide.
#[derive(Clone, Copy, Debug)]
pub struct C2Params {
    pub scale: f32,
    pub frame_w: u32,
    /// The ease's step this frame (`1 - exp(-dt / tau)`; 1 snaps, as a band that has just come back).
    pub k: f32,
}

impl C2Params {
    pub fn cell_px(&self) -> f32 {
        CELL * self.scale
    }
    pub fn cells(&self) -> u32 {
        ((self.frame_w as f32 / self.cell_px()).ceil() as u32).clamp(1, MAX_CELLS)
    }
    pub fn bar_rows(&self) -> u32 {
        ((BAR * self.scale).round() as u32).clamp(1, MAX_BAR_ROWS)
    }
    pub fn box_px(&self) -> u32 {
        ((BOX * self.scale).round() as u32).max(1)
    }
    /// SOFTEDGE, the half-size measure ([`C2Row::set_half`]): the bar's rows taken two at a time, and the box's points
    /// (each a 2 x 2 block).
    pub fn half_rows(&self) -> u32 {
        (self.bar_rows() / 2).max(1)
    }
    pub fn half_box(&self) -> u32 {
        (self.box_px() / 2).max(1)
    }
}

/// The overlay's rows and look.
#[derive(Clone, Copy, Debug)]
pub struct C2Overlay {
    /// The overlay's first row, device px from the window's top (the band's split: the rows whose centre is past 44).
    pub first_row: u32,
    pub rows: u32,
    /// The built edge's shade at the edge and its length (logical), for a0.
    pub shade_edge: f32,
    pub length: f32,
    pub tone: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Raw {
    src_r: [i32; 4],
    geo: [i32; 4],
    par: [f32; 4],
    ease: [f32; 4],
    ov: [f32; 4],
    ov2: [f32; 4],
    tone: [f32; 4],
    _pad: [f32; 4],
}

struct Tex {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
}

fn make(device: &wgpu::Device, label: &str, w: u32, h: u32, usage: wgpu::TextureUsages) -> Tex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FMT,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum P {
    HBox,
    /// SOFTEDGE: the half-size measure's first pass.
    HBoxHalf,
    Col,
    MaxF,
    Target,
    Ease,
    Resid,
}

/// The bar's weight w: its passes, its textures (made once, at their largest; about 1.5 MB) and the shown w that the
/// edge's compose pass reads (`SoftEdgeRenderer::set_c2`).
pub struct C2Row {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    uniform: wgpu::Buffer,
    pipes: Vec<(P, wgpu::RenderPipeline)>,
    overlay_pipes: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    hb: Tex,
    col: Tex,
    mf: Tex,
    tg: Tex,
    nx: Tex,
    sh: Tex,
    rs: Tex,
    dummy: Tex,
    /// SOFTEDGE: the stand-in for the frame copy (binding 1, filterable since the half-size measure reads it bilinearly)
    /// in the passes that do not read it.
    dummy_src: wgpu::TextureView,
    /// SOFTEDGE (5 December 2026): the glass quality's Efficient measures the bar's brightness on a half-size picture
    /// ([`set_half`](Self::set_half)), its first pass reading each 2 x 2 block with one bilinear read through `sampler`.
    half: bool,
    sampler: wgpu::Sampler,
    /// GPU timestamps at `.1` (the six passes' start), `.1 + 1` (their end), `.1 + 2` and `.1 + 3` (the overlay's pass):
    /// the cost run, and the glass log while it is on (18 November 2026); None writes none.
    stamps: Option<(wgpu::QuerySet, u32)>,
}

impl C2Row {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("falcon-c2"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-c2-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Raw>() as u64) },
                    count: None,
                },
                // The frame copy (8-bit, filterable): SOFTEDGE's half-size measure reads it bilinearly.
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                tex(2),
                tex(3),
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("falcon-c2-pl"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-c2-uniform"),
            size: std::mem::size_of::<Raw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let work = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        let copy = work | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        C2Row {
            device: device.clone(),
            module,
            bgl,
            layout,
            uniform,
            pipes: Vec::new(),
            overlay_pipes: Vec::new(),
            hb: make(device, "falcon-c2-hbox", MAX_CELLS, MAX_BAR_ROWS, work),
            col: make(device, "falcon-c2-col", MAX_CELLS, 1, work),
            mf: make(device, "falcon-c2-maxf", MAX_CELLS, 1, work),
            tg: make(device, "falcon-c2-target", MAX_CELLS, 1, copy),
            nx: make(device, "falcon-c2-next", MAX_CELLS, 1, copy),
            sh: make(device, "falcon-c2-shown", MAX_CELLS, 1, copy),
            rs: make(device, "falcon-c2-resid", 1, 1, work | wgpu::TextureUsages::COPY_SRC),
            dummy: make(device, "falcon-c2-dummy", 1, 1, work),
            dummy_src: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("falcon-c2-dummy-src"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
            half: false,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("falcon-c2-linear"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            stamps: None,
        }
    }

    /// SOFTEDGE: measure the bar's brightness on a half-size picture (the glass quality's Efficient, as the glass measures
    /// its darkness there): each point the light of a 2 x 2 block's mean colour, read with one bilinear read, the box
    /// and the bar's rows half as many. Off: as built.
    pub fn set_half(&mut self, half: bool) {
        self.half = half;
    }

    /// The measure is on a half-size picture.
    pub fn half(&self) -> bool {
        self.half
    }

    /// Time the passes (see the field): the cost run and the glass log.
    pub fn set_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.stamps = stamps;
    }

    fn tw(&self, begin: Option<u32>, end: Option<u32>) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if begin.is_none() && end.is_none() {
            return None;
        }
        self.stamps.as_ref().map(|(set, at)| wgpu::RenderPassTimestampWrites {
            query_set: set,
            beginning_of_pass_write_index: begin.map(|b| at + b),
            end_of_pass_write_index: end.map(|e| at + e),
        })
    }

    fn entry(p: P) -> &'static str {
        match p {
            P::HBox => "fs_hbox",
            P::HBoxHalf => "fs_hbox_half",
            P::Col => "fs_col",
            P::MaxF => "fs_maxf",
            P::Target => "fs_target",
            P::Ease => "fs_ease",
            P::Resid => "fs_resid",
        }
    }

    fn make_pipe(&self, entry: &str, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-c2-pipeline"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn pipe(&mut self, p: P) -> wgpu::RenderPipeline {
        if let Some((_, q)) = self.pipes.iter().find(|(k, _)| *k == p) {
            return q.clone();
        }
        let q = self.make_pipe(Self::entry(p), FMT);
        self.pipes.push((p, q.clone()));
        q
    }

    fn overlay_pipe(&mut self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, q)) = self.overlay_pipes.iter().find(|(f, _)| *f == format) {
            return q.clone();
        }
        let q = self.make_pipe("fs_overlay", format);
        self.overlay_pipes.push((format, q.clone()));
        q
    }

    /// Compiles every pipeline (when the edge turns on), the overlay's for `overlay_format`.
    pub fn prepare(&mut self, overlay_format: wgpu::TextureFormat) {
        for p in [P::HBox, P::HBoxHalf, P::Col, P::MaxF, P::Target, P::Ease, P::Resid] {
            self.pipe(p);
        }
        self.overlay_pipe(overlay_format);
    }

    /// How many pipelines are compiled.
    pub fn pipeline_count(&self) -> usize {
        self.pipes.len() + self.overlay_pipes.len()
    }

    /// The shown w (`MAX_CELLS` x 1, `R32Float`): what the edge's compose pass and the overlay read.
    pub fn shown_view(&self) -> &wgpu::TextureView {
        &self.sh.view
    }
    pub fn shown_texture(&self) -> &wgpu::Texture {
        &self.sh.tex
    }

    /// The residual of the last [`encode`](Self::encode) (1 x 1 `R32Float`): the largest |target - shown| left.
    pub fn resid_texture(&self) -> &wgpu::Texture {
        &self.rs.tex
    }

    /// The target w of the last encode (`MAX_CELLS` x 1), for the tests.
    pub fn target_texture(&self) -> &wgpu::Texture {
        &self.tg.tex
    }

    /// Sets the shown w to `w` everywhere (the tests; and 0 when the edge is made).
    pub fn reset(&self, queue: &wgpu::Queue, w: f32) {
        let data = vec![w; MAX_CELLS as usize];
        queue.write_texture(self.sh.tex.as_image_copy(), bytemuck::cast_slice(&data), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(MAX_CELLS * 4), rows_per_image: Some(1) }, wgpu::Extent3d { width: MAX_CELLS, height: 1, depth_or_array_layers: 1 });
    }

    fn raw(p: &C2Params, src_r: [i32; 4], ov: Option<&C2Overlay>, half: bool) -> Raw {
        let o = ov.copied().unwrap_or(C2Overlay { first_row: 0, rows: 0, shade_edge: 0.0, length: 1.0, tone: [0.0; 3] });
        let (rows, bx) = if half { (p.half_rows(), p.half_box()) } else { (p.bar_rows(), p.box_px()) };
        Raw {
            src_r,
            geo: [p.cells() as i32, rows as i32, bx as i32, p.frame_w as i32],
            par: [p.cell_px(), (MAX_R / CELL).round(), SIGMA / CELL, e0()],
            ease: [p.k.clamp(0.0, 1.0), SNAP, 0.0, 0.0],
            ov: [p.scale, o.first_row as f32, L1, S1],
            ov2: [o.shade_edge, o.length, 0.0, 0.0],
            tone: [o.tone[0], o.tone[1], o.tone[2], 1.0],
            _pad: [0.0; 4],
        }
    }

    fn bind(&self, src: &wgpu::TextureView, a: &wgpu::TextureView, b: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-c2-bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn pass(enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, bind: &wgpu::BindGroup, w: u32, h: u32, tw: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-c2-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: tw,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, bind, &[]);
        rp.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        rp.set_scissor_rect(0, 0, w, h);
        rp.draw(0..3, 0..1);
    }

    /// The bar's measure for this frame, from `src` (the band's frame copy: texel = frame px - `src_r`.xy), after the
    /// edge's compose pass in the same encoder (which reads last frame's w): the target, the eased next w, the
    /// residual, and the next w copied into the shown one for the next frame.
    pub fn encode(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, src: &wgpu::TextureView, src_r: [i32; 4], p: &C2Params) -> Result<()> {
        if src_r[2] <= 0 || src_r[3] <= 0 || p.frame_w == 0 {
            bail!("c2: an empty source {src_r:?}");
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&Self::raw(p, src_r, None, self.half)));
        let (c, bar) = (p.cells(), if self.half { p.half_rows() } else { p.bar_rows() });
        let hbox = if self.half { P::HBoxHalf } else { P::HBox };
        let pipes = [hbox, P::Col, P::MaxF, P::Target, P::Ease, P::Resid].map(|q| self.pipe(q));
        let d = &self.dummy.view;
        let ds = &self.dummy_src;
        let steps: [(P, &wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView, u32, u32); 6] = [
            (hbox, src, d, d, &self.hb.view, c, bar),
            (P::Col, ds, &self.hb.view, d, &self.col.view, c, 1),
            (P::MaxF, ds, &self.col.view, d, &self.mf.view, c, 1),
            (P::Target, ds, &self.mf.view, d, &self.tg.view, c, 1),
            (P::Ease, ds, &self.sh.view, &self.tg.view, &self.nx.view, c, 1),
            (P::Resid, ds, &self.tg.view, &self.nx.view, &self.rs.view, 1, 1),
        ];
        let binds: Vec<_> = steps.iter().map(|s| self.bind(s.1, s.2, s.3)).collect();
        for (i, ((s, b), pipe)) in steps.iter().zip(&binds).zip(&pipes).enumerate() {
            let tw = self.tw((i == 0).then_some(0), (i == steps.len() - 1).then_some(1));
            Self::pass(enc, s.4, pipe, b, s.5, s.6, tw);
        }
        enc.copy_texture_to_texture(self.nx.tex.as_image_copy(), self.sh.tex.as_image_copy(), wgpu::Extent3d { width: c, height: 1, depth_or_array_layers: 1 });
        Ok(())
    }

    /// The overlay from the title bar's bottom down to 103 px, from the shown w (last frame's) and the tone, into
    /// `target` (its texel (x, 0) is frame px (x, `ov.first_row`); straight alpha), before the frame.
    pub fn encode_overlay(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, target: &wgpu::Texture, p: &C2Params, ov: &C2Overlay) -> Result<()> {
        if ov.rows == 0 {
            return Ok(());
        }
        if target.width() < p.frame_w || target.height() < ov.rows {
            bail!("c2: the overlay {}x{} does not hold {}x{}", target.width(), target.height(), p.frame_w, ov.rows);
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&Self::raw(p, [0, 0, 1, 1], Some(ov), false)));
        let pipe = self.overlay_pipe(target.format());
        let b = self.bind(&self.dummy_src, &self.sh.view, &self.dummy.view);
        let view = target.create_view(&Default::default());
        Self::pass(enc, &view, &pipe, &b, p.frame_w, ov.rows, self.tw(Some(2), Some(3)));
        Ok(())
    }
}

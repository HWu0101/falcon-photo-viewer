//! A7 (16 November 2026; P2 C, the owner's pick: "the list fades out, nothing painted on the glass"). A BIG PANEL'S LIST
//! FADES INTO THE PANEL'S OWN GLASS: the panel's glass under the list's last rows is copied out of the canvas the
//! glass was just drawn into, and written into a small texture of its own (the fade texture) with a straight alpha
//! that rises linearly row by row, (row + 0.5) / rows. Slint shows that texture as an ordinary image over the list
//! (it is no marker: nothing is read or flushed for it), so per real pixel the window gets the sketch's
//! `glass * (1 - keep) + list * keep` and nothing dark is painted. It runs inside the panel's own glass encode, so
//! it costs no flush and no submit of its own: a copy of a few dozen rows and one small render pass.
//!
//! B4 (19 November 2026; the owner: "use a soft falloff for the top too (appear when scrolled up for a bit, same logic
//! as the bottom one which disappears if reaches the end)"): while the list is scrolled down, its TOP edge is written
//! by the same pass, the glass under the list's first rows with the ramp mirrored (rising toward the top edge): one
//! more copy into the same scratch and one more draw in the same pass ([`encode_strips`](ListFade::encode_strips)).
//!
//! Made on the app's device limits (`tests/app_device.rs`): a sampled texture read with `textureLoad` and a 16-byte
//! uniform, no storage.

use anyhow::{bail, Result};

const WGSL: &str = include_str!("list_fade.wgsl");

/// One strip of a list's soft edge: `src` (x, y, w, h in texels of the canvas) written at `dst` (x, y) of the fade
/// texture. `top`: the list's top edge, its alpha rising toward the strip's first row; else its bottom edge, rising
/// toward its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub src: [u32; 4],
    pub dst: [u32; 2],
    pub top: bool,
}

/// The uniform: two strips, each (dst x, dst y, rows, first row in the scratch) and (top, 0, 0, 0).
const UNIFORM: u64 = 64;

/// The fade's pass and its scratch copy of the glass rows.
pub struct ListFade {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    uniform: wgpu::Buffer,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    scratch: Option<wgpu::Texture>,
    /// The bind group over the scratch copy, and the target's view (job 5, 18 November 2026: made once per texture, not
    /// in every frame).
    bind: Option<wgpu::BindGroup>,
    target_view: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// The glass log (18 November 2026): GPU timestamps at `.1` (the pass's start) and `.1 + 1` (its end), set only
    /// while the log's detail is on ([`set_stamps`](Self::set_stamps)); None writes none.
    stamps: Option<(wgpu::QuerySet, u32)>,
}

impl ListFade {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("falcon-list-fade"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-list-fade-bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM),
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-list-fade-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-list-fade-uniform"),
            size: UNIFORM,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ListFade { device: device.clone(), module, bgl, layout, uniform, pipelines: Vec::new(), scratch: None, bind: None, target_view: None, stamps: None }
    }

    /// The glass log: time the fade's pass (see the field). Applies to every later [`encode`](Self::encode).
    pub fn set_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.stamps = stamps;
    }

    /// The pipeline for a target format (made once per format).
    pub fn prepare(&mut self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.pipelines.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let p = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-list-fade-pipeline"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((format, p.clone()));
        p
    }

    /// Copies `src` (x, y, w, h in texels of `canvas`) and writes it at `dst` (x, y) of `target` with the rising alpha
    /// over its `h` rows: a bottom edge alone ([`encode_strips`](Self::encode_strips) with one strip).
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::Texture,
        src: [u32; 4],
        target: &wgpu::Texture,
        dst: [u32; 2],
    ) -> Result<()> {
        self.encode_strips(queue, enc, canvas, target, &[Strip { src, dst, top: false }])
    }

    /// A list's soft edges, one or two strips (its bottom edge and, while shown, its top edge), in ONE render pass:
    /// each strip's rows are copied out of `canvas` into the scratch, one under the other, then one draw a strip
    /// writes them into `target` with the ramp. The strips must lie in different rows of `target`. An empty strip is
    /// skipped. The uniform goes through `queue.write_buffer`, so it applies at this encoder's submit (one call a
    /// submit: a second call in the same encoder would overwrite the first one's uniform).
    pub fn encode_strips(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::Texture,
        target: &wgpu::Texture,
        strips: &[Strip],
    ) -> Result<()> {
        let strips: Vec<Strip> = strips.iter().copied().filter(|s| s.src[2] != 0 && s.src[3] != 0).collect();
        if strips.is_empty() {
            return Ok(());
        }
        if strips.len() > 2 {
            bail!("list fade: {} strips in one pass (two at most)", strips.len());
        }
        for s in &strips {
            let ([sx, sy, w, h], dst) = (s.src, s.dst);
            if sx + w > canvas.width() || sy + h > canvas.height() {
                bail!("list fade: the rows {:?} lie outside the canvas {}x{}", s.src, canvas.width(), canvas.height());
            }
            if dst[0] + w > target.width() || dst[1] + h > target.height() {
                bail!("list fade: {w}x{h} at {dst:?} does not fit the fade texture {}x{}", target.width(), target.height());
            }
        }
        if let [a, b] = strips.as_slice() {
            if a.dst[1] < b.dst[1] + b.src[3] && b.dst[1] < a.dst[1] + a.src[3] {
                bail!("list fade: the strips at {:?} and {:?} share rows of the fade texture", a.dst, b.dst);
            }
        }
        let w = strips.iter().map(|s| s.src[2]).max().unwrap_or(0);
        let h: u32 = strips.iter().map(|s| s.src[3]).sum();
        let need = |t: &wgpu::Texture| t.width() >= w && t.height() >= h;
        if !self.scratch.as_ref().is_some_and(need) {
            let (cw, ch) = self.scratch.as_ref().map_or((0, 0), |t| (t.width(), t.height()));
            self.scratch = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("falcon-list-fade-scratch"),
                size: wgpu::Extent3d { width: w.max(cw).div_ceil(64) * 64, height: h.max(ch).div_ceil(16) * 16, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: canvas.format(),
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
            self.bind = None;
        }
        let scratch = self.scratch.as_ref().expect("made above");
        let mut u = [0f32; 16];
        let mut row = 0u32;
        for (i, s) in strips.iter().enumerate() {
            let [sx, sy, w, h] = s.src;
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: canvas, mip_level: 0, origin: wgpu::Origin3d { x: sx, y: sy, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: scratch, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: row, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            u[i * 8..i * 8 + 5].copy_from_slice(&[s.dst[0] as f32, s.dst[1] as f32, h as f32, row as f32, if s.top { 1.0 } else { 0.0 }]);
            row += h;
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&u));
        if self.bind.is_none() {
            let view = scratch.create_view(&Default::default());
            self.bind = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("falcon-list-fade-bind"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: self.uniform.as_entire_binding() },
                ],
            }));
        }
        if self.target_view.as_ref().is_none_or(|(t, _)| t != target) {
            self.target_view = Some((target.clone(), target.create_view(&Default::default())));
        }
        let pipe = self.prepare(target.format());
        let bind = self.bind.clone().expect("made above");
        let tv = self.target_view.as_ref().expect("made above").1.clone();
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-list-fade-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &tv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.stamps.as_ref().map(|(set, at)| wgpu::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(*at),
                end_of_pass_write_index: Some(at + 1),
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&pipe);
        rp.set_bind_group(0, &bind, &[]);
        for s in &strips {
            let (dst, [_, _, w, h]) = (s.dst, s.src);
            rp.set_viewport(dst[0] as f32, dst[1] as f32, w as f32, h as f32, 0.0, 1.0);
            rp.set_scissor_rect(dst[0], dst[1], w, h);
            rp.draw(0..3, 0..1);
        }
        Ok(())
    }
}

/// A CPU reference of the pass for the tests: the row's alpha (a bottom edge).
pub fn row_alpha(row: u32, rows: u32) -> f32 {
    (row as f32 + 0.5) / rows as f32
}

/// A CPU reference of the pass for the tests: a top edge's row's alpha, the bottom edge's mirrored (its first row the
/// most covered).
pub fn top_row_alpha(row: u32, rows: u32) -> f32 {
    row_alpha(rows - 1 - row, rows)
}

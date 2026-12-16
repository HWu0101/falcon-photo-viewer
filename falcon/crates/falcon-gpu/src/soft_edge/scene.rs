//! The grid's side band's picture (step A3c of the big round, 15 November 2026; `PLAN-A3.md` 3.3: the side edge
//! "blurs only the photo under the dock; it is fed from the photo's own texture (the way the pills' glass is
//! fed), with no flush"). [`SceneComposer`] draws the stage as Slint draws it there into a texture the soft
//! edge then reads as its [`super::EdgeSource`]: the window's background, the viewing area's stage colour,
//! the photo (its own pixels, placed `contain` in its box) and the zoomed region tile, each edge
//! anti-aliased by the pixel-sized box coverage of its rectangle, exactly as the scene-fed glass composes
//! it (`glass.wgsl`'s `stage_raw`). Encoded values; one pipeline per target format.
//!
//! Fix 1 of the new look's review (16 November 2026): the edge that comes up with the filmstrip's show handle reads
//! the photo the same way (it lay over the stage's controls when it read the frame), so the picture can also hold A/B
//! Compare's half B and, over everything, the side band's image as the window shows it there
//! ([`SceneSource::photo_b`], [`SceneSource::overlay`]). Without them the picture is the side band's, unchanged.

use anyhow::{bail, Result};

const WGSL: &str = include_str!("scene.wgsl");

/// The photo (or A/B Compare's half A) as the stage draws it.
#[derive(Clone, Copy, Debug)]
pub struct ScenePhoto<'a> {
    pub view: &'a wgpu::TextureView,
    /// Where its own pixels are drawn, frame device px: x, y, w, h.
    pub rect: [f32; 4],
    /// The zoomed region tile over it, and the tile's rectangle.
    pub region: Option<(&'a wgpu::TextureView, [f32; 4])>,
    /// The photo and the tile are drawn only inside this rectangle (frame device px).
    pub clip: [f32; 4],
}

/// A picture laid over the composed stage, texel for pixel (as the window draws an image `pixelated` 1:1).
#[derive(Clone, Copy, Debug)]
pub struct SceneOverlay<'a> {
    pub view: &'a wgpu::TextureView,
    /// Frame px x, y, w, h of the picture's texels (0, 0) .. (w, h).
    pub rect: [u32; 4],
    /// The opacity it is drawn with.
    pub alpha: f32,
}

/// What lies under the dock (the side band), or under the bottom show edge.
#[derive(Clone, Copy, Debug)]
pub struct SceneSource<'a> {
    pub photo: Option<ScenePhoto<'a>>,
    /// Fix 1 of the new look's review (16 November 2026): the bottom show edge reads the photo the way the side band
    /// does, so A/B Compare's half B (drawn after half A, inside its own clip) and the side band's image over the
    /// stage (the window draws it before the show edge) are part of its picture. `None` for the side band.
    pub photo_b: Option<ScenePhoto<'a>>,
    pub overlay: Option<SceneOverlay<'a>>,
    /// The window's background, encoded RGB.
    pub base: [f32; 3],
    /// The viewing area's colour and rectangle (frame device px).
    pub stage: [f32; 3],
    pub stage_rect: [f32; 4],
    /// B4 (19 November 2026): the ground under the bars as the window draws it when the bars FADE OUT where no photo lies
    /// under them: each bar's ground (`base`) over the stage's colour, its opacity easing to nothing toward the bar's
    /// band's inner end ([`GroundRamp`]). With any ramp on, the ground is the stage's colour with each ramp's `base` over
    /// it (the stage rectangle plays no part: the window draws the ramps over the viewing area too); with none on, the
    /// window's background and the stage's colour over the viewing area, as before.
    pub ramps: [GroundRamp; 3],
    /// Device px per logical px and the frame's height (device px), for the ramps' distances.
    pub scale: f32,
    pub frame_h: f32,
}

/// B4: one bar's ground ramp: its opacity at distance `d` (logical px) from its window edge (0 = the title bar's, from the
/// top; 1 = the filmstrip's, from the bottom; 2 = the grid's, from the left) is 1 up to `from` and then falls with the
/// band's own curve, compressed into `from .. len`, to 0 at `len`, the band's end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroundRamp {
    pub on: bool,
    pub from: f32,
    pub len: f32,
    pub curve: Option<super::Curve>,
}

impl GroundRamp {
    /// The ramp's opacity at distance `d` (logical px) from its edge.
    pub fn at(&self, d: f64) -> f64 {
        let (from, len) = (f64::from(self.from), f64::from(self.len));
        if !self.on || d >= len {
            return 0.0;
        }
        if d <= from {
            return 1.0;
        }
        let c = self.curve.unwrap_or(super::Curve::Cubic);
        c.at((d - from) * len / (len - from), len)
    }

    /// The ramp for the shader: (on, from, len, the curve's kind) and (its plateau's t, p).
    fn raw(&self) -> ([f32; 4], [f32; 4]) {
        let (kind, t, p) = match self.curve.unwrap_or(super::Curve::Cubic) {
            super::Curve::Cubic => (0.0, 0.0, 0.0),
            super::Curve::Plateau { t, p } => (1.0, t, p),
            super::Curve::Smoothstep => (2.0, 0.0, 0.0),
        };
        ([if self.on { 1.0 } else { 0.0 }, self.from, self.len, kind], [t, p, 0.0, 0.0])
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Raw {
    frame_o: [f32; 4],
    base: [f32; 4],
    stage: [f32; 4],
    stage_rect: [f32; 4],
    photo_rect: [f32; 4],
    region_rect: [f32; 4],
    clip: [f32; 4],
    flags: [f32; 4],
    photo_b_rect: [f32; 4],
    region_b_rect: [f32; 4],
    clip_b: [f32; 4],
    overlay_rect: [f32; 4],
    flags_b: [f32; 4],
    ground: [f32; 4],
    ramp_a: [[f32; 4]; 3],
    ramp_b: [[f32; 4]; 3],
}

/// Draws [`SceneSource`] into a texture.
pub struct SceneComposer {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    dummy: wgpu::TextureView,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The glass log (18 November 2026): GPU timestamps at `.1` (the pass's start) and `.1 + 1` (its end), set only
    /// while the log's detail is on ([`set_stamps`](Self::set_stamps)); None writes none.
    stamps: Option<(wgpu::QuerySet, u32)>,
}

impl SceneComposer {
    /// The glass log: time the next [`encode`](Self::encode)s' pass (see the field).
    pub fn set_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.stamps = stamps;
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("falcon-soft-edge-scene"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-soft-edge-scene-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Raw>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(2),
                tex(3),
                tex(4),
                tex(5),
                tex(6),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-soft-edge-scene-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-soft-edge-scene-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-soft-edge-scene-u"),
            size: std::mem::size_of::<Raw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("falcon-soft-edge-scene-dummy"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        SceneComposer { device: device.clone(), module, bgl, layout, sampler, ubuf, dummy, pipelines: Vec::new(), stamps: None }
    }

    /// Compiles the pipeline for `format` (when the edge turns on, so no frame pays for it).
    pub fn prepare(&mut self, format: wgpu::TextureFormat) {
        self.pipeline(format);
    }

    fn pipeline(&mut self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.pipelines.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let p = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-soft-edge-scene-pipeline"),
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

    /// Draws `src` for the frame rectangle `frame_rect` (frame px x, y, w, h) into texels (0, 0) .. (w, h) of
    /// `target` (a non-sRGB colour format, at least that size). The uniforms go through `queue.write_buffer`,
    /// so they apply at this encoder's submit (submit before the next call).
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        src: &SceneSource,
        target: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        frame_rect: [u32; 4],
    ) -> Result<()> {
        if target_format.is_srgb() {
            bail!("soft edge scene: the target must be a non-sRGB view");
        }
        let [fx, fy, fw, fh] = frame_rect;
        if fw == 0 || fh == 0 || fw > target_size.0 || fh > target_size.1 {
            bail!("soft edge scene: {frame_rect:?} does not fit the target {target_size:?}");
        }
        let pipe = self.pipeline(target_format);
        let (photo, region, photo_rect, region_rect, clip, flags) = match &src.photo {
            Some(p) => (
                p.view,
                p.region.map_or(&self.dummy, |r| r.0),
                p.rect,
                p.region.map_or([0.0; 4], |r| r.1),
                p.clip,
                [1.0, if p.region.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0],
            ),
            None => (&self.dummy, &self.dummy, [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4]),
        };
        let (photo_b, region_b, photo_b_rect, region_b_rect, clip_b) = match &src.photo_b {
            Some(p) => (p.view, p.region.map_or(&self.dummy, |r| r.0), p.rect, p.region.map_or([0.0; 4], |r| r.1), p.clip),
            None => (&self.dummy, &self.dummy, [0.0; 4], [0.0; 4], [0.0; 4]),
        };
        let (overlay, overlay_rect, alpha) = match &src.overlay {
            Some(o) => (o.view, o.rect.map(|v| v as f32), o.alpha),
            None => (&self.dummy, [0.0; 4], 0.0),
        };
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let flags_b = [
            on(src.photo_b.is_some()),
            on(src.photo_b.is_some_and(|p| p.region.is_some())),
            on(src.overlay.is_some()),
            alpha,
        ];
        let rgb = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let raw = Raw {
            frame_o: [fx as f32, fy as f32, 0.0, 0.0],
            base: rgb(src.base),
            stage: rgb(src.stage),
            stage_rect: src.stage_rect,
            photo_rect,
            region_rect,
            clip,
            flags,
            photo_b_rect,
            region_b_rect,
            clip_b,
            overlay_rect,
            flags_b,
            ground: [src.scale, src.frame_h, on(src.ramps.iter().any(|r| r.on)), 0.0],
            ramp_a: src.ramps.map(|r| r.raw().0),
            ramp_b: src.ramps.map(|r| r.raw().1),
        };
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&raw));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-soft-edge-scene-bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(photo) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(region) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(photo_b) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(region_b) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(overlay) },
            ],
        });
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-soft-edge-scene-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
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
        rp.set_viewport(0.0, 0.0, fw as f32, fh as f32, 0.0, 1.0);
        rp.set_scissor_rect(0, 0, fw, fh);
        rp.draw(0..3, 0..1);
        Ok(())
    }
}

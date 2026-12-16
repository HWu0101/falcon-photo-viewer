//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-soft-edge-at-fit-and-panel-gap.md`):
//! THE PART OF THE PHOTO NEAREST EACH BAR, for the bands' tone where no photo lies under a band. The owner: "there's the
//! dark backdrop and the tiny bit of color it already sampled from the photo which made today's bar looks like a gradient
//! rather than fully solid". [`NearMean`] reads the photo's own texture (the one the stage draws, as the side band's
//! picture reads it) over up to three strips, the title bar's, the filmstrip's and the grid's side, and writes each
//! strip's mean colour into one texel of a small `Rgba32Float` texture ([`NearMean::texture`]), which the caller copies
//! into the read-back the bands' means already use. Each strip is an even grid of [`READS`] bilinear reads (at most), so
//! the pass costs about 3 x 1024 texture reads; the caller runs it only when the photo or a strip changed.

use anyhow::{bail, Result};

const WGSL: &str = include_str!("near.wgsl");
/// The most reads one strip's mean takes (its grid's columns times rows).
pub const READS: u32 = 1024;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// One strip: its rectangle in the photo's texture coordinates (u0, v0, u1, v1) and its size in texels.
pub type Strip = ([f32; 4], (f32, f32));

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Raw {
    rect: [[f32; 4]; 3],
    grid: [[f32; 4]; 3],
}

/// The grid of reads for a strip of `w` x `h` texels of the photo: as close to the strip's own shape as [`READS`] allows,
/// at least one read each way, never more reads than texels.
pub fn grid(w: f32, h: f32) -> (u32, u32) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let n = READS as f32;
    let nx = (n * w / h).sqrt().clamp(1.0, n).min(w.ceil());
    let ny = (n / nx).clamp(1.0, n).min(h.ceil());
    (nx.floor().max(1.0) as u32, ny.floor().max(1.0) as u32)
}

/// The strips' means: one pipeline, one 3 x 1 target, one uniform buffer.
pub struct NearMean {
    device: wgpu::Device,
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    target: wgpu::Texture,
    view: wgpu::TextureView,
}

impl NearMean {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("falcon-soft-edge-near"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-soft-edge-near-bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-soft-edge-near-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-soft-edge-near-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-soft-edge-near-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-soft-edge-near-u"),
            size: std::mem::size_of::<Raw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("falcon-soft-edge-near-means"),
            size: wgpu::Extent3d { width: 3, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        NearMean { device: device.clone(), bgl, pipeline, sampler, ubuf, target, view }
    }

    /// The means: texel `i` (0 the title bar's strip, 1 the filmstrip's, 2 the side's) holds strip `i`'s mean colour
    /// (encoded RGB, alpha 1), 0 for a strip that was off, after the last [`encode`](Self::encode)'s submit.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.target
    }

    /// Records the strips' means of `photo` into [`texture`](Self::texture): `strips[i]` is strip `i`'s rectangle in
    /// texture coordinates (u0, v0, u1, v1) and its size in texels (for the grid of reads), or None (off). The uniforms
    /// go through `queue.write_buffer`, so they apply at this encoder's submit.
    pub fn encode(&self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, photo: &wgpu::TextureView, strips: &[Option<Strip>; 3]) -> Result<()> {
        let mut raw = Raw { rect: [[0.0; 4]; 3], grid: [[0.0; 4]; 3] };
        for (i, s) in strips.iter().enumerate() {
            if let Some((r, (w, h))) = s {
                if !r.iter().all(|v| v.is_finite()) || r[2] < r[0] || r[3] < r[1] {
                    bail!("soft edge: the strip {r:?} is not a rectangle");
                }
                let (nx, ny) = grid(*w, *h);
                raw.rect[i] = *r;
                raw.grid[i] = [1.0, nx as f32, ny as f32, 0.0];
            }
        }
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&raw));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-soft-edge-near-bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(photo) },
            ],
        });
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-soft-edge-near-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipeline);
        rp.set_bind_group(0, &bind, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::grid;

    #[test]
    fn the_grid_keeps_to_the_reads_and_the_strip() {
        for (w, h) in [(6000.0, 275.0), (300.0, 4000.0), (3.0, 2.0), (1.0, 1.0), (1500.0, 55.0)] {
            let (nx, ny) = grid(w, h);
            assert!(nx >= 1 && ny >= 1 && nx * ny <= super::READS, "{w} x {h}: {nx} x {ny}");
            assert!(nx as f32 <= w.ceil() && ny as f32 <= h.ceil(), "{w} x {h}: never more reads than texels");
        }
    }
}

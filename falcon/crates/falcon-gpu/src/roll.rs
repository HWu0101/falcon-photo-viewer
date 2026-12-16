//! The Library roll's drawing pass. The view supplies already laid-out cells,
//! display-colour RGBA thumbnails and a scale. This module never reads photos or decides their order.
//! One vertex-instance draw per size tier, on the window's device (no storage or compute bindings).

use anyhow::{ensure, Result};

/// Long side of an atlas slot, in device pixels. The two largest classes serve calendar covers, including high-DPI crops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Tier {
    Small = 0,
    Medium = 1,
    Large = 2,
    Year = 3,
    HighDpi = 4,
}
impl Tier {
    pub const ALL: [Self; 5] = [Self::Small, Self::Medium, Self::Large, Self::Year, Self::HighDpi];
    pub fn side(self) -> u32 {
        128 << self as u32
    }
}

/// One cell, in device pixels relative to the roll's texture. `photo` is its fitted
/// rectangle relative to `cell` (x, y, width, height); UV edges delimit only the uploaded image.
/// state: 0 empty, 1 small soft preview, 2 sharp, 3 full thumbnail awaiting refinement. marks: low three bits rating (0..5), bit 3 flag,
/// bit 4 reject. `current` is 0 or 1. Tier is in every instance so mixed-tier frames keep one API.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub cell: [f32; 4],
    pub photo: [f32; 4],
    pub uv: [f32; 4],
    pub layer: u32,
    pub state: u32,
    pub marks: u32,
    pub current: u32,
    /// Current-photo line's opacity, independent of its constant 2 px geometry.
    pub outline_opacity: f32,
    pub tier: u32,
    /// 0 photo, 1 file-date mark, 2 empty cloud tile. Independent of review and pixel state.
    pub date_state: u32,
    /// 0 tile, 1 month card, 2 year card. Cards never draw review or file-date marks.
    pub kind: u32,
    /// On a year card: its parent-local draw partition (x, y, width, height). Three disjoint partitions allow pictures
    /// in different tiers inside one rounded card. On a TILE (`kind` 0): the glows of the tiles round it, twelve bytes
    /// in the four floats, written by [`with_glows`] and by nothing else (see there); zero: none of them glows.
    pub clip: [f32; 4],
    /// THE BAND AT THE CELL'S EDGE (the Library's selection rim and rejected frame): its colour as it is drawn there,
    /// straight-alpha display space, already laid over the reference's ground by the caller. It replaces what the cell
    /// draws in a ring `edge[0]` logical px wide inside the cell's rounded edge, by `edge[1]` (its fade, 0 to 1).
    pub band: [f32; 4],
    /// `[width in logical px, presence 0..1, glow alpha, halo margin in device px]`. The glow (white at that alpha,
    /// GridThumb's drop shadow: blur 9 logical px, 2 px down, the cell's corner) is drawn by a HALO instance, a copy of
    /// the cell's with `kind` [`HALO`], under every tile of the frame.
    pub edge: [f32; 4],
    /// THE GLOWS' COLOURS: bit 0, this tile's glow is the new photos' blue ([`Style::glow_new`]) and not white (the
    /// caller sets it); bits 1 to 8, the same for the eight tiles round it in `clip`'s order W, E, N, S, NW, NE, SW, SE
    /// (written by [`with_glows`] and by nothing else). Zero on every tile: every glow is white, drawn as it always was.
    pub glows: u32,
}
impl Default for Instance {
    fn default() -> Self {
        Self { outline_opacity: 1.0, ..bytemuck::Zeroable::zeroed() }
    }
}
// All fields are scalar arrays with no implicit padding; the vertex layout below pins all offsets.
unsafe impl bytemuck::Zeroable for Instance {}
unsafe impl bytemuck::Pod for Instance {}

pub const MONTH_CARD: u32 = 1;
pub const YEAR_CARD: u32 = 2;
/// A tile's glow, drawn before every other instance of the frame (never in a pixel its cell covers wholly), so it shows
/// in the gaps and round the outside and never over a neighbour's picture. Every tile then REPLACES the pixels it
/// touches, and lays the ones it covers in part (its rounded corners) over the glows that meet there, its own and its
/// neighbours' ([`with_glows`]). Its quad reaches `edge[3]` device px past the cell.
pub const HALO: u32 = 3;
/// GridThumb's drop shadow: blur (logical px; femtovg's sigma is half of it, cut at three sigma) and offset down.
pub const GLOW_BLUR: f32 = 9.0;
pub const GLOW_DY: f32 = 2.0;
/// The halo quad's reach past the cell for `scale`: three sigma round the shape, the offset, one pixel.
pub fn halo_margin(scale: f32) -> f32 {
    (1.5 * GLOW_BLUR * scale + GLOW_DY * scale).ceil() + 1.0
}

/// THE GLOWS OF A FRAME: the instances with a [`HALO`] before them for each tile that glows (`kind` 0, `edge[2]` above
/// zero), and in each tile's `clip` the glows of the tiles round it (review 61's finding B3).
///
/// Why a tile must know its neighbours' glows: the halos add up in the target by their blend, but a tile's pass
/// replaces every pixel it touches, and the target is straight alpha, so no blend can lay a part-covered pixel over
/// what the halos left there (the colour would have to be divided by an alpha that depends on the destination). The
/// tile's shader therefore works that pixel out itself: its own picture in the part it covers, and in the rest the
/// glows that meet there, 1 less the product of what each leaves, the same sum the halos' blend makes in the gap.
/// With its own glow alone (22 November's corner fix) the corners that face a glowing neighbour were darker than the
/// gap beside them, on a chosen tile and on one that is not chosen.
///
/// What is written: the roll's tiles are one size on one grid of whole pixels, so a glow can reach a tile only from the
/// eight tiles round it. Each is found by its cell's corner; its glow's alpha goes in as a byte (the theme's alphas are
/// bytes), with the four gaps to the west, east, north and south neighbours in whole pixels (two folders' rows are
/// further apart than two rows of one folder). Three bytes a float, exact in an `f32`:
/// `clip[0]` W, E, N; `clip[1]` S, NW, NE; `clip[2]` SW, SE, the gap west; `clip[3]` the gaps east, north, south.
/// A neighbour further than a glow reaches ([`halo_margin`]), or of another size, is left out. Every tile's `clip` is
/// written again each time, so a frame's instances can be handed in again after a glow has changed. The neighbours'
/// colours go into bits 1 to 8 of `glows` the same way (a new photo's glow is blue, [`Instance::glows`]).
pub fn with_glows(instances: &mut [Instance], scale: f32) -> std::borrow::Cow<'_, [Instance]> {
    let glows = |i: &Instance| i.kind == 0 && i.edge[2] > 0.0;
    for i in instances.iter_mut().filter(|i| i.kind == 0) {
        i.clip = [0.0; 4];
        i.glows &= 1;
    }
    if !instances.iter().any(glows) {
        return std::borrow::Cow::Borrowed(instances);
    }
    let margin = halo_margin(scale);
    let place = |i: &Instance| (i.cell[0].round() as i32, i.cell[1].round() as i32);
    let size = |i: &Instance| (i.cell[2].round() as i32, i.cell[3].round() as i32);
    // The columns and rows the glowing tiles stand in (their cells' corners), and one flat table over them: each
    // glowing tile's size and its glow as a byte (0: no glowing tile there). A neighbour is then two short searches
    // and a table read, with no hashing: a frame can hold some thousands of chosen tiles.
    let (mut columns, mut rows): (Vec<i32>, Vec<i32>) = instances.iter().filter(|i| glows(i)).map(place).unzip();
    for line in [&mut columns, &mut rows] {
        line.sort_unstable();
        line.dedup();
    }
    let mut table = vec![((0, 0), 0u8, false); columns.len() * rows.len()];
    for i in instances.iter().filter(|i| glows(i)) {
        let (x, y) = place(i);
        let at = rows.partition_point(|&v| v < y) * columns.len() + columns.partition_point(|&v| v < x);
        table[at] = (size(i), (i.edge[2] * 255.0).round().clamp(0.0, 255.0) as u8, i.glows & 1 != 0);
    }
    let reach = (margin as i32).min(255);
    // In a sorted line of corners: the line's entry AT `at` (if a glowing tile stands there), and the entries before
    // and after it, each with its gap to a tile `length` px long, when a glow reaches across that gap.
    let beside = |line: &[i32], at: i32, length: i32| {
        let after = line.partition_point(|&v| v <= at);
        let here = after.checked_sub(1).filter(|&n| line[n] == at);
        let before = here.unwrap_or(after).checked_sub(1).map(|n| (n, at - (line[n] + length)));
        let next = (after < line.len()).then(|| (after, line[after] - (at + length)));
        (here, [before, next].map(|n| n.filter(|&(_, gap)| (0..=reach).contains(&gap))))
    };
    let pack = |bytes: [u8; 3]| (u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16) as f32;
    for i in instances.iter_mut().filter(|i| i.kind == 0) {
        let ((x, y), tile) = (place(i), size(i));
        let ((column, [west, east]), (row, [north, south])) = (beside(&columns, x, tile.0), beside(&rows, y, tile.1));
        let glow = |column: Option<usize>, row: Option<usize>| match (column, row) {
            (Some(c), Some(r)) => Some(table[r * columns.len() + c]).filter(|(s, _, _)| *s == tile).map_or((0, false), |(_, g, blue)| (g, blue)),
            _ => (0, false),
        };
        let of = |n: Option<(usize, i32)>| n.map(|(n, _)| n);
        let around = [glow(of(west), row), glow(of(east), row), glow(column, of(north)), glow(column, of(south)),
            glow(of(west), of(north)), glow(of(east), of(north)), glow(of(west), of(south)), glow(of(east), of(south))];
        if around.iter().all(|&(g, _)| g == 0) {
            continue;
        }
        i.glows |= around.iter().enumerate().fold(0, |bits, (n, &(g, blue))| bits | (u32::from(g > 0 && blue) << (n + 1)));
        let around = around.map(|(g, _)| g);
        let gap = |n: Option<(usize, i32)>| n.map_or(0, |(_, gap)| gap as u8);
        i.clip = [pack([around[0], around[1], around[2]]), pack([around[3], around[4], around[5]]),
            pack([around[6], around[7], gap(west)]), pack([gap(east), gap(north), gap(south)])];
    }
    let halos = instances.iter().filter(|i| glows(i))
        .map(|i| Instance { kind: HALO, edge: [i.edge[0], i.edge[1], i.edge[2], margin], ..*i });
    std::borrow::Cow::Owned(halos.chain(instances.iter().copied()).collect())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPart {
    /// The picture's destination within its parent card.
    pub photo: [f32; 4],
    /// Its disjoint drawing region, including its share of the gaps.
    pub clip: [f32; 4],
}

/// The approved 528/252 by 396/196 composition, snapped once to device pixels.
/// Every region retains the full parent's rounded boundary and current-photo outline.
pub fn year_card_parts(size: [f32; 2], scale: f32) -> [CardPart; 3] {
    let [w, h] = size;
    let gap = (4. * scale).round().min(w).min(h);
    let left = ((w - gap) * 528. / 780.).round();
    let right = left + gap;
    let top = ((h - gap) / 2.).round();
    let bottom = top + gap;
    [
        CardPart {
            photo: [0., 0., left, h],
            clip: [0., 0., right, h],
        },
        CardPart {
            photo: [right, 0., w - right, top],
            clip: [right, 0., w - right, bottom],
        },
        CardPart {
            photo: [right, bottom, w - right, h - bottom],
            clip: [right, bottom, w - right, h - bottom],
        },
    ]
}

/// Centre-crop the uploaded image's UVs so it fills its destination without stretching.
pub fn cover_uv(uv: [f32; 4], image: [u32; 2], destination: [f32; 2]) -> [f32; 4] {
    if image.contains(&0) || destination.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return uv;
    }
    let image_aspect = image[0] as f32 / image[1] as f32;
    let target_aspect = destination[0] / destination[1];
    let fraction = [
        1.0f32.min(target_aspect / image_aspect),
        1.0f32.min(image_aspect / target_aspect),
    ];
    let centre = [(uv[0] + uv[2]) * 0.5, (uv[1] + uv[3]) * 0.5];
    let half = [
        (uv[2] - uv[0]) * fraction[0] * 0.5,
        (uv[3] - uv[1]) * fraction[1] * 0.5,
    ];
    [
        centre[0] - half[0],
        centre[1] - half[1],
        centre[0] + half[0],
        centre[1] + half[1],
    ]
}

/// The page view bound to this renderer; keep it until the page texture changes.
pub struct PageBinding {
    bind: wgpu::BindGroup,
}

/// Display-space colours come from the view's theme conversion, just as for the existing docks.
#[derive(Clone, Copy)]
pub struct Style {
    pub scale: f32,
    pub accent: [f32; 4],
    /// Straight-alpha display-space fill; black 32% for glass, solid for the legacy look.
    pub cell_fill: [f32; 4],
    /// The colour of a new photo's glow (its alpha is the instance's `edge[2]`): the view's `Theme.glow-new`.
    pub glow_new: [f32; 4],
}
impl Default for Style {
    fn default() -> Self {
        let blue = [63.0 / 255.0, 140.0 / 255.0, 1.0, 1.0];
        Self { scale: 1.0, accent: blue, cell_fill: [0.0, 0.0, 0.0, 0.32], glow_new: blue }
    }
}

struct Lane {
    buffer: Option<wgpu::Buffer>,
    capacity: usize,
    instances: Vec<Instance>,
}

pub struct RollRenderer {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    /// Draws the [`HALO`] instances, first (see `new`).
    halo_pipeline: wgpu::RenderPipeline,
    halos: Lane,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    lanes: [Lane; Tier::ALL.len()],
    target: Option<wgpu::Texture>,
    empty_glyphs: crate::roll_pages::GlyphPage,
}

impl RollRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roll bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(288),
                    },
                    count: None,
                },
            ],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roll uniform"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("roll linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("roll layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("roll shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("roll.wgsl").into()),
        });
        let attrs = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Uint32x4, 4 => Float32,
            5 => Uint32, 6 => Uint32, 7 => Uint32, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Uint32
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roll pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                }],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        // The halos' pipeline: the same shader and instances, its own fragment entry. Coverage composes over what an
        // earlier halo left, so two glows meeting in a gap add up as two drop shadows do; the colour is replaced, each
        // halo writing the colour of every glow it knows of at that pixel (white, or blue where a new photo's glow
        // meets it: `roll.wgsl` `fs_halo`), so it is the same whichever halo is drawn last; the tiles drawn after replace their cells, a tile's part-covered pixels composed in
        // its shader over the glows that meet there (`roll.wgsl` `fs`, `with_glows`), so no new pass or blend is needed.
        let halo_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("roll halo pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                }],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_halo"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add },
                        alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            device: device.clone(),
            pipeline,
            halo_pipeline,
            halos: Lane { buffer: Some(instance_buffer(device, 1)), capacity: 1, instances: Vec::new() },
            layout,
            uniform,
            sampler,
            lanes: std::array::from_fn(|_| Lane { buffer: Some(instance_buffer(device, 1)), capacity: 1, instances: Vec::new() }),
            target: None,
            empty_glyphs: crate::roll_pages::GlyphPage::empty(device),
        }
    }

    /// The device it was made on.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Between two Library sessions (LAG4, 1 December 2026): its picture-sized texture is let go, so a renderer that
    /// waits for the next visit keeps only its pipelines and its small buffers. The next `encode` makes the texture
    /// again, as a new renderer's first does.
    pub fn rest(&mut self) {
        self.target = None;
    }

    /// Instance buffers which grew beyond the renderer's one-instance starting buffers.
    pub fn grown_bytes(&self) -> u64 {
        self.lanes.iter().chain([&self.halos]).filter(|lane| lane.capacity > 1)
            .map(|lane| lane.capacity as u64 * std::mem::size_of::<Instance>() as u64).sum()
    }

    /// Keep the pipelines warm without keeping buffers sized for a hidden screenful of cells.
    pub fn park(&mut self) {
        self.rest();
        for lane in self.lanes.iter_mut().chain([&mut self.halos]) {
            if lane.capacity > 1 {
                lane.buffer = None;
                lane.capacity = 0;
                lane.instances = Vec::new();
            }
        }
    }

    pub fn bind_pages(&self, view: &wgpu::TextureView) -> PageBinding {
        self.bind_pages_with_glyphs(view, &self.empty_glyphs)
    }

    pub fn bind_pages_with_glyphs(&self, view: &wgpu::TextureView, glyphs: &crate::roll_pages::GlyphPage) -> PageBinding {
        PageBinding {
            bind: self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("roll pages"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&glyphs.view) },
                    wgpu::BindGroupEntry { binding: 4, resource: glyphs.rects.as_entire_binding() },
                ],
            }),
        }
    }

    /// Encode one frame, then submit before calling again (the small uniforms and instances are queue
    /// writes). Cells must not overlap (except disjoint year-card partitions). Their gap must be
    /// at least one device pixel; each quad
    /// extends only half a device pixel, and zero-coverage fragments are discarded.
    /// Output is straight-alpha RGBA, with transparent space between cells. The returned texture
    /// can be imported by the view; its identity stays fixed until the viewport changes size.
    pub fn encode<const N: usize>(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        style: Style,
        instances: &[Instance],
        pages: [Option<&PageBinding>; N],
    ) -> Result<&wgpu::Texture> {
        self.encode_measured(queue, enc, size, style, instances, pages, None)
    }

    /// The same drawing path with optional timestamp writes for the offscreen performance harness.
    pub fn encode_measured<const N: usize>(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        style: Style,
        instances: &[Instance],
        pages: [Option<&PageBinding>; N],
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> Result<&wgpu::Texture> {
        self.encode_pass(queue, enc, size, style, instances, pages, timestamps, false)
    }

    /// Replace only these cells in the existing picture. Cell rectangles and coverage stay the same.
    pub fn redraw_cells<const N: usize>(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, size: [u32; 2],
        style: Style, instances: &[Instance], pages: [Option<&PageBinding>; N]) -> Result<&wgpu::Texture> {
        ensure!(self.target.as_ref().is_some_and(|t| [t.width(), t.height()] == size), "no matching picture to update");
        self.encode_pass(queue, enc, size, style, instances, pages, None, true)
    }

    fn encode_pass<const N: usize>(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, size: [u32; 2],
        style: Style, instances: &[Instance], pages: [Option<&PageBinding>; N],
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>, keep: bool) -> Result<&wgpu::Texture> {
        let scale = style.scale;
        ensure!(size.iter().all(|&s| s > 0 && s <= self.device.limits().max_texture_dimension_2d), "roll viewport outside device limits");
        ensure!(scale.is_finite() && scale > 0.0, "roll scale must be positive");
        for lane in &mut self.lanes {
            lane.instances.clear();
        }
        self.halos.instances.clear();
        for i in instances {
            if i.kind == HALO {
                self.halos.instances.push(*i);
                continue;
            }
            ensure!((i.tier as usize) < self.lanes.len() && pages.get(i.tier as usize).is_some_and(Option::is_some), "missing roll tier pages");
            self.lanes[i.tier as usize].instances.push(*i);
        }
        if self.target.as_ref().is_none_or(|t| [t.width(), t.height()] != size) {
            self.target = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("roll image"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }));
        }
        // Design values: 4 logical px rounded frame, 2 px current outline; the view supplies the fill.
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&[size[0] as f32, size[1] as f32, scale, 0.0, style.accent[0], style.accent[1], style.accent[2], style.accent[3],
                style.cell_fill[0], style.cell_fill[1], style.cell_fill[2], style.cell_fill[3],
                style.glow_new[0], style.glow_new[1], style.glow_new[2], style.glow_new[3]]),
        );
        for lane in self.lanes.iter_mut().chain(std::iter::once(&mut self.halos)) {
            if lane.instances.is_empty() {
                continue;
            }
            if lane.instances.len() > lane.capacity {
                let capacity = lane.instances.len().next_power_of_two();
                ensure!(capacity as u64 * std::mem::size_of::<Instance>() as u64 <= self.device.limits().max_buffer_size, "too many roll instances");
                lane.buffer = Some(instance_buffer(&self.device, capacity));
                lane.capacity = capacity;
            }
            queue.write_buffer(lane.buffer.as_ref().unwrap(), 0, bytemuck::cast_slice(&lane.instances));
        }
        let target = self.target.as_ref().unwrap();
        let view = target.create_view(&Default::default());
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("roll"),
            timestamp_writes: timestamps,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) }, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        // The halos first, under every tile (any page binding serves: they sample nothing).
        if let Some(binding) = pages.iter().flatten().next().filter(|_| !self.halos.instances.is_empty()) {
            pass.set_pipeline(&self.halo_pipeline);
            pass.set_bind_group(0, &binding.bind, &[]);
            pass.set_vertex_buffer(0, self.halos.buffer.as_ref().unwrap().slice(..));
            pass.draw(0..6, 0..self.halos.instances.len() as u32);
        }
        pass.set_pipeline(&self.pipeline);
        for (lane, binding) in self.lanes.iter().zip(pages) {
            if lane.instances.is_empty() {
                continue;
            }
            pass.set_bind_group(0, &binding.unwrap().bind, &[]);
            pass.set_vertex_buffer(0, lane.buffer.as_ref().unwrap().slice(..));
            pass.draw(0..6, 0..lane.instances.len() as u32);
        }
        drop(pass);
        Ok(target)
    }
}

fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("roll instances"),
        size: (count * std::mem::size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gaps keep their logical width when a card stretches; only its pictures share
    /// the remaining pixels. Scaling the old fixed 784-by-396 drawing would scale the gap.
    #[test]
    fn resized_year_covers_keep_their_gaps_and_proportions() {
        for scale in [1., 1.25, 1.5, 2.] {
            for logical in [620., 700., 780., 837., 940.] {
                let width = f32::round(logical * scale);
                let height = f32::round(width * 396. / 784.);
                let [lead, upper, lower] = year_card_parts([width, height], scale);
                let gap = f32::round(4. * scale);
                assert_eq!(upper.photo[0] - lead.photo[2], gap);
                assert_eq!(lower.photo[1] - upper.photo[3], gap);
                assert_eq!(upper.photo[0] + upper.photo[2], width);
                assert_eq!(lower.photo[1] + lower.photo[3], height);
                assert!((lead.photo[2] - (width-gap)*528./780.).abs() <= 0.5);
                assert!((upper.photo[3]-lower.photo[3]).abs() <= 1.);
            }
        }
    }

    #[test]
    fn cover_crop_preserves_centre_and_uses_uploaded_uv_bounds() {
        assert_eq!(
            cover_uv([0.25, 0.125, 0.75, 0.375], [400, 200], [200., 200.]),
            [0.375, 0.125, 0.625, 0.375]
        );
        assert_eq!(
            cover_uv([0.25, 0.125, 0.75, 0.625], [200, 400], [200., 200.]),
            [0.25, 0.25, 0.75, 0.5]
        );
        assert_eq!(
            cover_uv([0.25, 0.125, 0.75, 0.375], [400, 200], [400., 200.]),
            [0.25, 0.125, 0.75, 0.375]
        );
    }
}

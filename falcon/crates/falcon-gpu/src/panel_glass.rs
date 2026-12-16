//! A7 batch 2 (16 November 2026): THE BIG PANELS' GLASS (Q7-G) AND THEIR BLOCKS (K2b), the owner's picks. The
//! references are the sketch's `tb_panels3.py` / `tb_panels5.py` (Q7-G) and `tb_blocks.py` (K2b), and the
//! architect's rulings (BRIEF-A7-batch2.md; ruling A of 16 November): what the scripts compute, one value per panel
//! and one per block.
//!
//! - **The panel** (Settings, the Review panel, the notifications panel, the speed panel, the dialogs, and their
//!   extensions): its glass is the
//!   picture under it frosted by a 12 logical px Gaussian ([`PanelGlass::frost`], through the soft edge's pyramid,
//!   proof-tested against the exact Gaussian), then darkened as a darkened glass at ONE T for the whole panel,
//!   `T = min(1, Yc(3) / P)`, P the brightest 24 px window of the frosted picture's luminance inside the panel: the
//!   corner pills' rule (the same measuring passes, `crate::glass`), so white text on it keeps 3 : 1. No fill; the
//!   bent rim, the lit edge, the white 14 % line and the shadow as built.
//! - **The blocks** (the panel's inner cards): over the panel's glass, each its own frosted darkened glass: the
//!   window with the panel drawn, frosted by a 24 logical px Gaussian ([`PanelGlass::blocks`]), darkened at ONE T for
//!   that block, `T = min(1, Y_cc / P)`, P the brightest 24 px window of that frost inside the block's rectangle (cut
//!   to the list's view), so `#cccccc` keeps 4.5 : 1 on it; 8 px corners and a 1 px white 14 % line just inside the
//!   edge. All of it in the panel's own encode: no read-back, no marker or flush of its own, the blocks in ONE
//!   instanced draw, so a block's glass is where the window draws its words in the same frame.
//! - **Kept while nothing beneath changes** (job 5 of the laptop work, 18 November 2026): with
//!   [`PanelGlass::with_keeping`] each surface keeps its own set ([`PanelKept`]). Its encoder still runs in every frame;
//!   the frame beneath is copied into one of two copies in turn and compared with the last frame's on the graphics card
//!   into a 1 x 1 flag ([`Gate`], `panel_keep.wgsl`), and every heavy pass (the frost, the glass and its measure, the
//!   blocks' composite, frost and grids) is gated by it in its vertex stage: when nothing beneath changed, and no number
//!   they draw from changed (the CPU key, [`PanelGlass::finish`]), they draw nothing and the kept results are used: the
//!   clean glass tile is restored into the canvas (`panel_blit.wgsl`), and the rows, the final pass and the blocks'
//!   draw run as always. Nothing is read back: the CPU never learns which way a frame went. The result is the same
//!   bytes the full path draws.
//!
//! The measure of a block's P runs on a grid of 3 logical px cells over the frost (which is a 24 px Gaussian of the
//! window: nothing in it is finer than that grid by far), and takes the largest of the bilinear surface through the
//! grid over the window positions the block allows, so P moves continuously as the list scrolls (no step when a cell
//! enters or leaves the block). See `panel_glass.wgsl`.

use anyhow::{bail, Result};

use crate::glass::{GlassKit, GlassShape};
use crate::soft_edge::{self, Curve, EdgeBand, EdgeSide, EdgeSource, EdgeTarget, SoftEdgeRenderer};

const WGSL: &str = include_str!("panel_glass.wgsl");
/// Job 5: the gated vertex stage, appended to [`WGSL`] for the blocks' gated passes.
const GATED_WGSL: &str = include_str!("panel_gated.wgsl");
/// Job 5: the clean tile's save and restore (`panel_blit.wgsl`).
const BLIT_WGSL: &str = include_str!("panel_blit.wgsl");
/// Job 5: the comparison of the frame beneath with the last frame's (`panel_keep.wgsl`).
const KEEP_WGSL: &str = include_str!("panel_keep.wgsl");
/// The flag's format: 1 = changed, 0 = unchanged.
const FLAG: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// The comparison's block (texels): one vertex compares one (`panel_keep.wgsl`'s BX, BY).
pub const CMP_BLOCK: (u32, u32) = (8, 4);

/// The big panels' frost (Q7-G), logical px (the Gaussian's sigma): Settings', every big panel's and their extensions'.
/// The frost made first is a value of each call ([`read_rect`](PanelGlass::read_rect), [`frost`](PanelGlass::frost),
/// [`frost_kept`](PanelGlass::frost_kept)), so another glass of the same way can take its own.
pub const PANEL_FROST: f32 = 12.0;
/// The menus' frosted glass's frost (LGLASS3, 26 November 2026; the owner's pick among frosts of 12, 8 and 5 px and
/// contrasts of 3, 4 and 5 to 1: "frost 5 px at 5 : 1"), logical px.
pub const MENU_FROST: f32 = 5.0;
/// A block's frost (K2b), logical px.
pub const BLOCK_FROST: f32 = 24.0;
/// The measure's cell, logical px; the window (24 logical px) is [`WIN_CELLS`] cells.
pub const CELL: f32 = 3.0;
pub const WIN_CELLS: u32 = 8;
/// Blocks per panel drawn in one frame (the uniform's array, 1 KB; the rows table 1024 x 64): as many as Settings has
/// slots (`BigGlass`, 64), so a window of any height shows every block it lays out (the architect's point 2).
pub const MAX_BLOCKS: usize = 64;
/// A block's corners, logical px (`tb_blocks.py`: radius 8).
pub const BLOCK_RADIUS: f32 = 8.0;
/// A block's line just inside its edge: white at this alpha, this many logical px wide.
pub const BLOCK_LINE_A: f32 = 0.14;
pub const BLOCK_LINE_W: f32 = 1.0;
/// Rows of window positions one block may have (the rows table's width).
const ROWS_W: u32 = 1024;

const WORK: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const GRID: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const TVAL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// The luminance `#cccccc` keeps 4.5 : 1 over (`tb_blocks.Y_CC`).
pub fn y_cc() -> f64 {
    let lin = |e: f64| if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) };
    (lin(204.0 / 255.0) + 0.05) / 4.5 - 0.05
}

/// One panel's blocks this frame, frame device px: each block's rectangle and the list's view they are cut to
/// (`[x0, y0, x1, y1]`, whole pixels).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelBlocks {
    pub rects: Vec<[f32; 4]>,
    pub clip: [f32; 4],
    /// The blocks' corner radius, device px (0: [`BLOCK_RADIUS`] at the scale; the notifications' rows are smaller).
    pub radius: f32,
}

impl PanelBlocks {
    /// The blocks that show: inside the view and the panel, at most [`MAX_BLOCKS`].
    fn shown(&self, shape: &GlassShape) -> Vec<[f32; 4]> {
        let c = [self.clip[0].max(shape.x), self.clip[1].max(shape.y), self.clip[2].min(shape.x + shape.w), self.clip[3].min(shape.y + shape.h)];
        self.rects
            .iter()
            .filter(|r| r[2] > 0.0 && r[3] > 0.0 && r[0] < c[2] && r[1] < c[3] && r[0] + r[2] > c[0] && r[1] + r[3] > c[1])
            .take(MAX_BLOCKS)
            .copied()
            .collect()
    }

    /// The area the blocks' frost and measure cover: the list's view cut to the panel (where any shown block lies), one
    /// pixel more each way; None when no block shows. It does not follow the blocks, so while the list scrolls it stays
    /// put and its frost is planned once (the soft edge keeps the plan).
    fn band(&self, shape: &GlassShape, frame: (u32, u32)) -> Option<[u32; 4]> {
        let c = [self.clip[0].max(shape.x), self.clip[1].max(shape.y), self.clip[2].min(shape.x + shape.w), self.clip[3].min(shape.y + shape.h)];
        if self.shown(shape).is_empty() || c[2] <= c[0] || c[3] <= c[1] {
            return None;
        }
        let b = c;
        let x0 = (b[0].floor() - 1.0).max(0.0) as u32;
        let y0 = (b[1].floor() - 1.0).max(0.0) as u32;
        let x1 = ((b[2].ceil() + 1.0) as u32).min(frame.0);
        let y1 = ((b[3].ceil() + 1.0) as u32).min(frame.1);
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// A blur of a whole rectangle at one sigma, as a soft edge band whose fade never ends (the soft edge's pyramid and
/// passes, proof-tested against the exact Gaussian; `crate::soft_edge`).
fn flat_band(rect: [u32; 4], scale: f32, sigma: f32) -> EdgeBand {
    EdgeBand {
        rect,
        from: EdgeSide::Top,
        length: rect[3] as f32 / scale + 1.0,
        scale,
        sigma_edge: sigma,
        blur: Curve::Plateau { t: 0.5, p: 1.0 },
        shade_edge: 0.0,
        shade: Curve::Cubic,
        tone: [0.0; 3],
    }
}

fn union(a: Option<[u32; 4]>, b: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x0 = a[0].min(b[0]);
            let y0 = a[1].min(b[1]);
            let x1 = (a[0] + a[2]).max(b[0] + b[2]);
            let y1 = (a[1] + a[3]).max(b[1] + b[3]);
            Some([x0, y0, x1 - x0, y1 - y0])
        }
        (a, None) => a,
        (None, b) => b,
    }
}

/// The panel's frosted picture after [`PanelGlass::frost`]: give it to `GlassRenderer::encode_backdrop_given`.
pub struct Frosted<'a> {
    pub view: &'a wgpu::TextureView,
    pub texel0: [u32; 2],
    pub size: (u32, u32),
    pub valid: [u32; 4],
}

struct Tex {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
}

fn make(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> Tex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view }
}

/// Grows `t` to hold `size` of `format` (64 px steps; never shrinks). True when it was made (again): what it held is gone.
fn ensure(t: &mut Option<Tex>, device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> bool {
    let fits = t.as_ref().is_some_and(|t| t.tex.format() == format && t.tex.width() >= size.0 && t.tex.height() >= size.1);
    if !fits {
        let (ow, oh) = t.as_ref().filter(|t| t.tex.format() == format).map_or((0, 0), |t| (t.tex.width(), t.tex.height()));
        let r = |v: u32| v.div_ceil(64) * 64;
        *t = Some(make(device, label, (r(size.0.max(ow)), r(size.1.max(oh))), format, usage));
    }
    !fits
}

/// The bind groups a panel's passes read through (made once per what they bind, kept across frames).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bind {
    /// The composite, reading copy `.0`.
    Comp(usize),
    LGrid,
    HGrid,
    BGrid,
    Rows,
    Final,
    Block,
    /// The comparison of copy `.0` (this frame's) with the other.
    Cmp(usize),
    /// The clean tile's save (from the canvas) and restore (into it).
    Save,
    Restore,
}

/// Job 5 (18 November 2026): THE GATE. A 1 x 1 flag, 1 when what lies beneath a big panel changed and 0 when it did
/// not, written on the GPU by the comparison in the panel's own encoder and read in the vertex stage of every gated pass
/// after it (group 1, [`GlassKit::gate_layout`]): a gated pass whose flag says otherwise draws nothing. Nothing is
/// read back: the CPU never learns the answer. One per window: each big panel's encoder writes it before it reads it,
/// and each is submitted before the next is made.
pub struct Gate {
    flag: Tex,
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
}

impl Gate {
    pub fn new(kit: &GlassKit) -> Gate {
        let device = kit.device();
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let flag = make(device, "falcon-panel-flag", (1, 1), FLAG, usage);
        let layout = kit.gate_layout().clone();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-gate"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&flag.view) }],
        });
        Gate { flag, layout, bind }
    }

    /// The layout of group 1 of a gated pipeline.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    /// Group 1 of a gated pass: the flag.
    pub fn bind(&self) -> &wgpu::BindGroup {
        &self.bind
    }

    /// The flag (`R8Unorm`, 1 x 1; the tests read it back).
    pub fn flag(&self) -> &wgpu::Texture {
        &self.flag.tex
    }

    /// Sets the flag to `changed` (the tests).
    pub fn set(&self, enc: &mut wgpu::CommandEncoder, changed: bool) {
        let v = if changed { 1.0 } else { 0.0 };
        let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-gate-set"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.flag.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: v, g: v, b: v, a: v }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
}

/// Job 5: what a window that keeps its big panels' glass has besides: the gate, and the comparison's pipeline and
/// uniform (the read's size and the CPU key's word, written by [`PanelGlass::finish`]).
struct Keep {
    gate: Gate,
    /// The gated passes' module (this file's shader and `panel_gated.wgsl`) and layout (the panel's group and the gate).
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    cmp_bgl: wgpu::BindGroupLayout,
    cmp_pipe: wgpu::RenderPipeline,
    cmp_uniform: wgpu::Buffer,
    /// The save and restore: their layout, their pipelines per target format (save, restore) and their uniforms (the
    /// offset from a target texel to its source texel).
    blit_bgl: wgpu::BindGroupLayout,
    blit_module: wgpu::ShaderModule,
    blit_layout: wgpu::PipelineLayout,
    blits: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    save_uniform: wgpu::Buffer,
    restore_uniform: wgpu::Buffer,
}

/// Appends `v`'s words to a key.
fn put(key: &mut Vec<u8>, v: &[u32]) {
    for w in v {
        key.extend_from_slice(&w.to_le_bytes());
    }
}

fn size_of(t: &Option<Tex>) -> [u32; 2] {
    t.as_ref().map_or([0, 0], |t| [t.tex.width(), t.tex.height()])
}

/// WHAT ONE BIG SURFACE KEEPS (job 5 of the laptop work, 18 November 2026): the frame beneath it copied in two
/// textures used in turn (this frame's, and the last frame's to compare with), its clean glass tile (the panel's glass
/// before its blocks), its blocks' frost and their measure's last grid, and the bind groups made over them. The window
/// holds one per big surface while it is drawn and gives it back the first frame it is not (`glass_backdrop`). With
/// keeping off, the window's one set ([`PanelGlass::frost`], [`PanelGlass::blocks`]: today's path) is one of these too,
/// of which only the first copy is used.
#[derive(Default)]
pub struct PanelKept {
    copies: [Option<Tex>; 2],
    /// The copy this frame writes; the other holds the last frame's.
    cur: usize,
    clean: Option<Tex>,
    fb: Option<Tex>,
    bgrid: Option<Tex>,
    /// Counts the times one of these textures was made (again): what it held is gone.
    made: u64,
    binds: Vec<(Bind, wgpu::BindGroup)>,
    /// (`PanelGlass`'s count, this one's) when `binds` were made: either moving on makes them again.
    binds_at: (u64, u64),
    /// THE CPU KEY: every number the passes that are skipped when nothing beneath changed draw from (their uniforms'
    /// and tables' bytes, every size they read by, the count of the textures made again), and the frame's format.
    /// `key` is the last drawn frame's; `next` this frame's, made while its passes are recorded. A different key, or
    /// nothing kept yet (`has`), forces the full path ([`PanelGlass::finish`]).
    key: Vec<u8>,
    next: Vec<u8>,
    fmt: Option<wgpu::TextureFormat>,
    next_fmt: Option<wgpu::TextureFormat>,
    has: bool,
    /// This frame's read (its width and height: the comparison's extent).
    read_wh: (u32, u32),
    /// This frame's key forced the full path (the tests and the log).
    forced: bool,
}

impl PanelKept {
    /// The bind groups this set keeps (Falcon's rows: none over an old canvas after a growth).
    #[doc(hidden)]
    pub fn bind_groups(&self) -> usize {
        self.binds.len()
    }

    /// The graphics memory its textures hold (bytes).
    pub fn bytes(&self) -> u64 {
        let b = |t: &Option<Tex>, px: u64| t.as_ref().map_or(0, |t| u64::from(t.tex.width()) * u64::from(t.tex.height()) * px);
        b(&self.copies[0], 4) + b(&self.copies[1], 4) + b(&self.clean, 4) + b(&self.fb, 8) + b(&self.bgrid, 4)
    }

    /// Its textures' sizes (copy, copy, clean tile, blocks' frost, B grid; 0 x 0 when not made), for the report and the
    /// tests.
    pub fn sizes(&self) -> [(u32, u32); 5] {
        let s = |t: &Option<Tex>| t.as_ref().map_or((0, 0), |t| (t.tex.width(), t.tex.height()));
        [s(&self.copies[0]), s(&self.copies[1]), s(&self.clean), s(&self.fb), s(&self.bgrid)]
    }

    /// The blocks' frost after the last blocks drawn from it (the tests).
    pub fn block_frost(&self) -> Option<&wgpu::Texture> {
        self.fb.as_ref().map(|t| &t.tex)
    }

    /// The last [`PanelGlass::finish`] forced the full path (the CPU key differed, or nothing was kept yet).
    pub fn forced(&self) -> bool {
        self.forced
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Raw {
    comp_r: [i32; 4],
    copy_o: [i32; 4],
    tile: [i32; 4],
    fb_r: [i32; 4],
    grid: [f32; 4],
    grid2: [f32; 4],
    clip: [f32; 4],
    look: [f32; 4],
    cs: [f32; 4],
    blocks: [[f32; 4]; MAX_BLOCKS],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum P {
    Comp,
    LGrid,
    HGrid,
    BGrid,
    Rows,
    Final,
    Block(wgpu::TextureFormat),
    /// Job 5: the composite and the three grids of a kept surface, gated by the flag.
    GComp,
    GLGrid,
    GHGrid,
    GBGrid,
}

/// What the last [`PanelGlass::blocks`] measured, for the tests: each shown block's rectangle (frame px), in order.
#[derive(Clone, Debug, Default)]
pub struct BlocksDrawn {
    pub rects: Vec<[f32; 4]>,
}

/// The big panels' frost and blocks (one per window; the panels are drawn one at a time, each in its own marker).
pub struct PanelGlass {
    device: wgpu::Device,
    frost_p: SoftEdgeRenderer,
    frost_b: SoftEdgeRenderer,
    module: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    pipes: Vec<(P, wgpu::RenderPipeline)>,
    /// With keeping off, the window's one set of what a surface keeps (its first copy, its blocks' frost and grid).
    shared: PanelKept,
    fp: Option<Tex>,
    comp: Option<Tex>,
    lgrid: Option<Tex>,
    hgrid: Option<Tex>,
    /// The canvas the blocks were last drawn into and its view (made once per canvas).
    canvas_view: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Counts the times a texture of its own that a bind group holds (the grids, the canvas's view) was made again.
    made: u64,
    rows: Tex,
    tval: Tex,
    dummy: Tex,
    /// The frame rectangle the last [`frost`](Self::frost) copied (what [`blocks`](Self::blocks) composes from).
    read: Option<[u32; 4]>,
    /// GPU timestamps at `.1` .. `.1 + 3` (the panel's frost; the blocks' passes): the tests, and the glass log while it
    /// is on (18 November 2026); None writes none.
    stamps: Option<(wgpu::QuerySet, u32)>,
    pub drawn: BlocksDrawn,
    /// The blocks' line's alpha ([`BLOCK_LINE_A`]; the tests draw without it to weigh it).
    pub line_alpha: f32,
    /// The render passes the last [`frost`](Self::frost) recorded (0: its stamps were not written).
    pub frost_passes: u32,
    /// Job 5: made by [`with_keeping`](Self::with_keeping): what keeping a surface's glass needs.
    keep: Option<Keep>,
    /// Job 5, the glass log: GPU timestamps at `.1` and `.1 + 1` around the comparison's pass; None writes none.
    compare_stamps: Option<(wgpu::QuerySet, u32)>,
    /// The render passes and frame copies recorded so far ([`recorded`](Self::recorded)).
    recorded: std::cell::Cell<crate::glass::Recorded>,
}

impl PanelGlass {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("falcon-panel-glass"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let tex = |binding: u32, filterable: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-panel-glass-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Raw>() as u64) },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex(2, true),
                tex(3, false),
                tex(4, false),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("falcon-panel-glass-pl"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("falcon-panel-glass-linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-panel-glass-uniform"),
            size: std::mem::size_of::<Raw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rt = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        PanelGlass {
            device: device.clone(),
            frost_p: {
                // Job 5: a kept surface's frost reads its two copies in turn, and two surfaces may be open.
                let mut f = SoftEdgeRenderer::new(device);
                f.keep_sources(8);
                f
            },
            frost_b: SoftEdgeRenderer::new(device),
            module,
            bgl,
            layout,
            sampler,
            uniform,
            pipes: Vec::new(),
            shared: PanelKept::default(),
            fp: None,
            comp: None,
            lgrid: None,
            hgrid: None,
            canvas_view: None,
            made: 0,
            rows: make(device, "falcon-panel-rows", (ROWS_W, MAX_BLOCKS as u32), GRID, rt),
            tval: make(device, "falcon-panel-tval", (MAX_BLOCKS as u32, 1), TVAL, rt | wgpu::TextureUsages::COPY_SRC),
            dummy: make(device, "falcon-panel-dummy", (1, 1), GRID, rt),
            read: None,
            stamps: None,
            drawn: BlocksDrawn::default(),
            line_alpha: BLOCK_LINE_A,
            frost_passes: 0,
            keep: None,
            compare_stamps: None,
            recorded: std::cell::Cell::new(crate::glass::Recorded::default()),
        }
    }

    /// The render passes and copies of the frame this panel glass has recorded since it was made (the glass quality's
    /// pass counts: take the difference round one surface's encode).
    pub fn recorded(&self) -> crate::glass::Recorded {
        self.recorded.get()
    }

    fn note(&self, passes: u64, copies: u64) {
        let r = self.recorded.get();
        self.recorded.set(crate::glass::Recorded { passes: r.passes + passes, copies: r.copies + copies });
    }

    /// Job 5 (18 November 2026): a window's big panels' glass that keeps each surface's result while nothing beneath it
    /// changes ([`frost_kept`](Self::frost_kept), [`blocks_kept`](Self::blocks_kept), [`finish`](Self::finish)), on the
    /// kit's device (its gate's layout is the kit's).
    pub fn with_keeping(kit: &GlassKit) -> Self {
        let device = kit.device();
        let mut pg = Self::new(device);
        pg.frost_p.record_uniforms(true);
        pg.frost_b.record_uniforms(true);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("falcon-panel-keep"), source: wgpu::ShaderSource::Wgsl(KEEP_WGSL.into()) });
        let tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let cmp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-panel-keep-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(16) },
                    count: None,
                },
                tex(1),
                tex(2),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("falcon-panel-keep-pl"), bind_group_layouts: &[Some(&cmp_bgl)], immediate_size: 0 });
        let cmp_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-panel-compare"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_cmp"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_cmp"),
                targets: &[Some(wgpu::ColorTargetState { format: FLAG, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let cmp_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("falcon-panel-keep-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gate = Gate::new(kit);
        // A kept surface's two frosts are gated (renderers of their own: `SoftEdgeRenderer::new_gated`).
        pg.frost_p = SoftEdgeRenderer::new_gated(device, gate.layout(), gate.bind());
        pg.frost_p.record_uniforms(true);
        pg.frost_p.keep_sources(8);
        pg.frost_b = SoftEdgeRenderer::new_gated(device, gate.layout(), gate.bind());
        pg.frost_b.record_uniforms(true);
        let blit_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("falcon-panel-blit"), source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()) });
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("falcon-panel-blit-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(16) },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-panel-blit-pl"),
            bind_group_layouts: &[Some(&blit_bgl), Some(gate.layout())],
            immediate_size: 0,
        });
        let small = |label| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        };
        let (save_uniform, restore_uniform) = (small("falcon-panel-save-uniform"), small("falcon-panel-restore-uniform"));
        let gmodule = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("falcon-panel-glass-gated"),
            source: wgpu::ShaderSource::Wgsl(format!("{WGSL}{GATED_WGSL}").into()),
        });
        let glayout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("falcon-panel-glass-gated-pl"),
            bind_group_layouts: &[Some(&pg.bgl), Some(gate.layout())],
            immediate_size: 0,
        });
        pg.keep = Some(Keep {
            gate,
            module: gmodule,
            layout: glayout,
            cmp_bgl,
            cmp_pipe,
            cmp_uniform,
            blit_bgl,
            blit_module,
            blit_layout,
            blits: Vec::new(),
            save_uniform,
            restore_uniform,
        });
        pg
    }

    /// Job 5: time the comparison's pass (`.1`, `.1 + 1`): the glass log.
    pub fn set_compare_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.compare_stamps = stamps;
    }

    /// Job 5: the gate (with [`with_keeping`](Self::with_keeping)).
    pub fn gate(&self) -> Option<&Gate> {
        self.keep.as_ref().map(|k| &k.gate)
    }

    /// Job 5: the save's and the restore's pipelines into `format` (made once).
    fn blit_pipes(&mut self, format: wgpu::TextureFormat) -> Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)> {
        let device = self.device.clone();
        let k = self.keep.as_mut()?;
        if let Some((_, s, r)) = k.blits.iter().find(|(f, _, _)| *f == format) {
            return Some((s.clone(), r.clone()));
        }
        let make = |vs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("falcon-panel-blit"),
                layout: Some(&k.blit_layout),
                vertex: wgpu::VertexState { module: &k.blit_module, entry_point: Some(vs), buffers: &[], compilation_options: Default::default() },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &k.blit_module,
                    entry_point: Some("fs_blit"),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (s, r) = (make("vs_changed"), make("vs_unchanged"));
        k.blits.push((format, s.clone(), r.clone()));
        Some((s, r))
    }

    /// Job 5: THE CLEAN TILE, right after a kept surface's glass pass (`tile`: its canvas rectangle): when what lies
    /// beneath changed the tile is saved into the surface's clean tile; when it did not (the glass passes drew nothing,
    /// and the tile still holds last frame's blocks over it) the clean tile is restored into it. Both gated draws
    /// (`panel_blit.wgsl`): a copy cannot be skipped on the GPU.
    pub fn keep_tile(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, canvas: &wgpu::Texture, tile: [u32; 4], kept: &mut PanelKept) -> Result<()> {
        let Some((save, restore)) = self.blit_pipes(canvas.format()) else { return Ok(()) };
        if tile[2] == 0 || tile[3] == 0 || tile[0] + tile[2] > canvas.width() || tile[1] + tile[3] > canvas.height() {
            bail!("panel glass: the tile {tile:?} is not inside the canvas");
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        if ensure(&mut kept.clean, &self.device, "falcon-panel-clean", (tile[2], tile[3]), canvas.format(), usage) {
            kept.made += 1;
        }
        if self.canvas_view.as_ref().is_none_or(|(t, _)| t != canvas) {
            self.canvas_view = Some((canvas.clone(), canvas.create_view(&Default::default())));
            self.made += 1;
        }
        put(&mut kept.next, &tile);
        put(&mut kept.next, &size_of(&kept.clean));
        let k = self.keep.as_ref().expect("blit pipelines above");
        let (x, y) = (tile[0] as i32, tile[1] as i32);
        queue.write_buffer(&k.save_uniform, 0, bytemuck::cast_slice(&[x, y, 0, 0]));
        queue.write_buffer(&k.restore_uniform, 0, bytemuck::cast_slice(&[-x, -y, 0, 0]));
        let canvas_view = self.canvas_view.as_ref().expect("made above").1.clone();
        let clean = kept.clean.as_ref().expect("made above").view.clone();
        let blit_bind = |u: &wgpu::Buffer, v: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("falcon-panel-blit-bind"),
                layout: &k.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(v) },
                ],
            })
        };
        let save_bind = self.cached(kept, Bind::Save, || blit_bind(&k.save_uniform, &canvas_view));
        let restore_bind = self.cached(kept, Bind::Restore, || blit_bind(&k.restore_uniform, &clean));
        let gate = &k.gate.bind;
        self.note(2, 0);
        // The save (changed): the tile into the clean tile's corner; the restore (unchanged): the clean tile into the tile.
        for (target, pipe, bind, vp) in [(&clean, &save, &save_bind, [0, 0, tile[2], tile[3]]), (&canvas_view, &restore, &restore_bind, tile)] {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("falcon-panel-clean-tile"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(pipe);
            rp.set_bind_group(0, bind, &[]);
            rp.set_bind_group(1, gate, &[]);
            rp.set_viewport(vp[0] as f32, vp[1] as f32, vp[2] as f32, vp[3] as f32, 0.0, 1.0);
            rp.set_scissor_rect(vp[0], vp[1], vp[2], vp[3]);
            rp.draw(0..3, 0..1);
        }
        Ok(())
    }

    /// Job 5: adds `bytes` to a kept surface's key for this frame (what its glass pass drew from).
    pub fn key_extend(&self, kept: &mut PanelKept, bytes: &[u8]) {
        kept.next.extend_from_slice(bytes);
    }

    /// Job 5: adds words to a kept surface's key for this frame.
    pub fn key_put(&self, kept: &mut PanelKept, words: &[u32]) {
        put(&mut kept.next, words);
    }

    /// Job 5: after every pass of a kept surface's encoder is recorded and before it is submitted: the CPU key. A key
    /// unlike the last drawn frame's, or nothing kept yet, forces the full path (the comparison's uniform says
    /// "changed" whatever the pixels). True when forced.
    pub fn finish(&mut self, queue: &wgpu::Queue, kept: &mut PanelKept) -> bool {
        // Last: how many times its textures were made (again) by now, this frame's included (what one held is gone).
        let made = kept.made.to_le_bytes();
        kept.next.extend_from_slice(&made);
        let force = !kept.has || kept.fmt != kept.next_fmt || kept.key != kept.next;
        if let Some(k) = self.keep.as_ref() {
            let u: [u32; 4] = [kept.read_wh.0, kept.read_wh.1, u32::from(force), 0];
            queue.write_buffer(&k.cmp_uniform, 0, bytemuck::cast_slice(&u));
        }
        kept.forced = force;
        force
    }

    /// Time the panel's frost (`.1`, `.1 + 1`) and the blocks' passes (`.1 + 2`, `.1 + 3`): the tests and the glass log.
    pub fn set_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.stamps = stamps;
    }

    /// Each shown block's T (red) and P (green) after the last [`blocks`](Self::blocks), `MAX_BLOCKS` x 1 (the tests).
    pub fn tval_texture(&self) -> &wgpu::Texture {
        &self.tval.tex
    }

    /// The block frost after the last [`blocks`](Self::blocks) (the tests), and its frame rectangle's origin.
    pub fn block_frost(&self) -> Option<&wgpu::Texture> {
        self.shared.block_frost()
    }

    fn pipe(&mut self, p: P) -> wgpu::RenderPipeline {
        if let Some((_, q)) = self.pipes.iter().find(|(k, _)| *k == p) {
            return q.clone();
        }
        let (vs, fs, format, blend) = match p {
            P::Comp => ("vs", "fs_comp", WORK, None),
            P::LGrid => ("vs", "fs_lgrid", GRID, None),
            P::HGrid => ("vs", "fs_hgrid", GRID, None),
            P::BGrid => ("vs", "fs_bgrid", GRID, None),
            P::Rows => ("vs", "fs_rows", GRID, None),
            P::Final => ("vs", "fs_final", TVAL, None),
            P::GComp => ("vs_gated", "fs_comp", WORK, None),
            P::GLGrid => ("vs_gated", "fs_lgrid", GRID, None),
            P::GHGrid => ("vs_gated", "fs_hgrid", GRID, None),
            P::GBGrid => ("vs_gated", "fs_bgrid", GRID, None),
            P::Block(f) => (
                "vs_block",
                "fs_block",
                f,
                Some(wgpu::BlendState {
                    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
                    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
                }),
            ),
        };
        let (module, layout) = match (&self.keep, matches!(p, P::GComp | P::GLGrid | P::GHGrid | P::GBGrid)) {
            (Some(k), true) => (&k.module, &k.layout),
            _ => (&self.module, &self.layout),
        };
        let q = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("falcon-panel-glass-pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState { module, entry_point: Some(vs), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipes.push((p, q.clone()));
        q
    }

    /// Compiles every pipeline (when the glass turns on): the two frosts' and the blocks' (into `canvas_format`).
    pub fn prepare(&mut self, canvas_format: wgpu::TextureFormat) {
        self.frost_p.prepare(WORK);
        self.frost_b.prepare(WORK);
        for p in [P::Comp, P::LGrid, P::HGrid, P::BGrid, P::Rows, P::Final, P::Block(canvas_format)] {
            self.pipe(p);
        }
        if self.keep.is_some() {
            for p in [P::GComp, P::GLGrid, P::GHGrid, P::GBGrid] {
                self.pipe(p);
            }
            self.blit_pipes(canvas_format);
        }
    }

    /// How many of its own pipelines are compiled (the tests).
    pub fn pipeline_count(&self) -> usize {
        self.pipes.len()
    }

    /// The panel's frosted picture's rectangle: the shape and the bend's reach (`bend`, device px) round it.
    fn panel_band(shape: &GlassShape, bend: i64, frame: (u32, u32)) -> Option<[u32; 4]> {
        let m = bend as f32 + 2.0;
        let x0 = (shape.x - m).floor().max(0.0);
        let y0 = (shape.y - m).floor().max(0.0);
        let x1 = (shape.x + shape.w + m).ceil().min(frame.0 as f32);
        let y1 = (shape.y + shape.h + m).ceil().min(frame.1 as f32);
        (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
    }

    /// The part of the frame a panel reads (the reach of its frost of `frost` logical px, and its blocks' when it has
    /// any), frame px; None when it lies outside the frame. What the window's renderer must have drawn before the panel's
    /// glass is made.
    pub fn read_rect(shape: &GlassShape, scale: f32, frost: f32, bend: i64, blocks: Option<&PanelBlocks>, frame: (u32, u32)) -> Result<Option<[u32; 4]>> {
        let Some(bp) = Self::panel_band(shape, bend, frame) else { return Ok(None) };
        let rp = soft_edge::band_read_rect(&flat_band(bp, scale, frost), frame)?;
        let rb = match blocks.and_then(|b| b.band(shape, frame)) {
            Some(bb) => soft_edge::band_read_rect(&flat_band(bb, scale, BLOCK_FROST), frame)?,
            None => None,
        };
        Ok(union(rp, rb))
    }

    /// The panel's frost: copies the frame's `read` rectangle (from [`read_rect`](Self::read_rect), with the same
    /// `frost`) and blurs it by `frost` logical px ([`PANEL_FROST`] for the big panels) over the panel and its rim's
    /// reach, into a picture the glass reads. With keeping off: the window's one set of textures.
    pub fn frost(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        read: [u32; 4],
        shape: &GlassShape,
        scale: f32,
        frost: f32,
        bend: i64,
    ) -> Result<Frosted<'_>> {
        let mut set = std::mem::take(&mut self.shared);
        let r = self.frost_in(queue, enc, frame, read, shape, scale, frost, bend, &mut set, false);
        self.shared = set;
        Ok(self.frosted(r?))
    }

    /// Job 5: [`frost`](Self::frost) for a surface whose glass is kept: the frame is copied into the surface's copy of
    /// this frame (`kept`). The frost's radius is part of the key, so a kept glass is never used for another radius.
    pub fn frost_kept(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        read: [u32; 4],
        shape: &GlassShape,
        scale: f32,
        frost: f32,
        bend: i64,
        kept: &mut PanelKept,
    ) -> Result<Frosted<'_>> {
        let bp = self.frost_in(queue, enc, frame, read, shape, scale, frost, bend, kept, true)?;
        Ok(self.frosted(bp))
    }

    fn frosted(&self, bp: [u32; 4]) -> Frosted<'_> {
        let fp = self.fp.as_ref().expect("made by the frost");
        Frosted { view: &fp.view, texel0: [bp[0], bp[1]], size: (fp.tex.width(), fp.tex.height()), valid: bp }
    }

    /// Job 5: the surface's glass was drawn and its commands handed over: the copy this frame wrote is the one the next
    /// frame compares with.
    pub fn kept_drawn(&mut self, kept: &mut PanelKept) {
        kept.cur ^= 1;
        std::mem::swap(&mut kept.key, &mut kept.next);
        kept.fmt = kept.next_fmt;
        kept.has = true;
    }

    /// After the canvas grew (a new texture; the review of the second laptop build, panel-kept F3): lets go of the old
    /// one, which the canvas's view and the bind groups over it held until a big panel drew again. Drops the view and
    /// every cached bind group of the window's own set and of each kept set given (`kept`: the window's kept sets);
    /// what is needed is made again at the next draw (a new canvas forces the full path anyway).
    pub fn forget_canvas<'a>(&mut self, kept: impl IntoIterator<Item = &'a mut PanelKept>) {
        self.canvas_view = None;
        self.shared.binds.clear();
        for k in kept {
            k.binds.clear();
        }
    }

    /// Whether the canvas's view is held (Falcon's rows: nothing holds an old canvas after a growth).
    #[doc(hidden)]
    pub fn holds_canvas_view(&self) -> bool {
        self.canvas_view.is_some()
    }

    /// The bind groups the window's own set keeps (Falcon's rows).
    #[doc(hidden)]
    pub fn shared_bind_groups(&self) -> usize {
        self.shared.binds.len()
    }

    /// Job 5: lets go of what holds a surface's textures beyond `kept` itself (its copies' bind groups in the frost).
    pub fn forget(&mut self, kept: &PanelKept) {
        for t in kept.copies.iter().flatten() {
            self.frost_p.forget_source(&t.view);
        }
    }

    /// The frost into `fp`; `kept`: the surface's own two copies, used in turn (else `set`'s first copy). Returns the
    /// panel's band.
    fn frost_in(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        read: [u32; 4],
        shape: &GlassShape,
        scale: f32,
        frost: f32,
        bend: i64,
        set: &mut PanelKept,
        kept: bool,
    ) -> Result<[u32; 4]> {
        let fsize = (frame.width(), frame.height());
        if read[2] == 0 || read[3] == 0 || read[0] + read[2] > fsize.0 || read[1] + read[3] > fsize.1 {
            bail!("panel glass: the read {read:?} is not inside the frame {fsize:?}");
        }
        let Some(bp) = Self::panel_band(shape, bend, fsize) else { bail!("panel glass: the panel lies outside the frame") };
        let format = frame.format().remove_srgb_suffix();
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        // Both copies grow together (the frost samples by its source's size): always the same size.
        let ci = if kept { set.cur } else { 0 };
        let old: Vec<wgpu::TextureView> = set.copies.iter().flatten().map(|t| t.view.clone()).collect();
        let mut grew = false;
        for i in 0..if kept { 2 } else { 1 } {
            grew |= ensure(&mut set.copies[i], &self.device, "falcon-panel-copy", (read[2], read[3]), format, usage);
        }
        if grew {
            set.made += 1;
            for v in &old {
                self.frost_p.forget_source(v);
            }
        }
        let rt = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        ensure(&mut self.fp, &self.device, "falcon-panel-frost", (bp[2], bp[3]), WORK, rt);
        if kept {
            // The key's first words: the read, the frame, the panel's band, the scale, the frost's radius and the bend, the
            // copies' and the frost's sizes.
            set.next.clear();
            set.next_fmt = Some(format);
            set.read_wh = (read[2], read[3]);
            put(&mut set.next, &read);
            put(&mut set.next, &[fsize.0, fsize.1]);
            put(&mut set.next, &bp);
            put(&mut set.next, &[scale.to_bits(), frost.to_bits(), bend as u32, (bend >> 32) as u32]);
            put(&mut set.next, &size_of(&set.copies[ci]));
            put(&mut set.next, &size_of(&self.fp));
        }
        let copy = set.copies[ci].as_ref().map(|t| (t.tex.clone(), t.view.clone())).expect("made above");
        self.note(0, 1);
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: frame, mip_level: 0, origin: wgpu::Origin3d { x: read[0], y: read[1], z: 0 }, aspect: wgpu::TextureAspect::All },
            copy.0.as_image_copy(),
            wgpu::Extent3d { width: read[2], height: read[3], depth_or_array_layers: 1 },
        );
        self.read = Some(read);
        self.frost_passes = 0;
        if kept {
            self.compare(enc, set, ci, read);
        }
        let fp = self.fp.as_ref().expect("made above");
        let src = EdgeSource { view: &copy.1, size: (copy.0.width(), copy.0.height()), frame_rect: read };
        let tgt = EdgeTarget { view: &fp.view, format: WORK, size: (fp.tex.width(), fp.tex.height()), origin: [bp[0] as i32, bp[1] as i32] };
        let stamp = self.stamps.as_ref().map(|(s, at)| (s, *at));
        let info = self.frost_p.encode(queue, enc, &src, &[flat_band(bp, scale, frost)], &tgt, stamp)?;
        self.frost_passes = info.passes;
        self.note(u64::from(info.passes), 0);
        if kept {
            set.next.extend_from_slice(self.frost_p.recorded());
        }
        Ok(bp)
    }

    /// Job 5: THE COMPARISON of copy `ci` (this frame's) with the other (the last drawn frame's) over the read, into the
    /// flag (`panel_keep.wgsl`).
    fn compare(&self, enc: &mut wgpu::CommandEncoder, set: &mut PanelKept, ci: usize, read: [u32; 4]) {
        let Some(k) = self.keep.as_ref() else { return };
        let (Some(now), Some(then)) = (set.copies[ci].as_ref().map(|t| t.view.clone()), set.copies[1 - ci].as_ref().map(|t| t.view.clone())) else { return };
        let bind = self.cached(set, Bind::Cmp(ci), || {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("falcon-panel-keep-bind"),
                layout: &k.cmp_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: k.cmp_uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&now) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&then) },
                ],
            })
        });
        let n = read[2].div_ceil(CMP_BLOCK.0) * read[3].div_ceil(CMP_BLOCK.1);
        self.note(1, 0);
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-panel-compare"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &k.gate.flag.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.compare_stamps.as_ref().map(|(set, at)| wgpu::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(*at),
                end_of_pass_write_index: Some(at + 1),
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&k.cmp_pipe);
        rp.set_bind_group(0, &bind, &[]);
        rp.draw(0..n, 0..1);
    }

    fn bind(&self, a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("falcon-panel-glass-bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(c) },
            ],
        })
    }

    fn pass(
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        load: bool,
        pipe: &wgpu::RenderPipeline,
        bind: &wgpu::BindGroup,
        vp: [u32; 4],
        scissor: Option<[u32; 4]>,
        verts: u32,
        instances: u32,
        tw: Option<wgpu::RenderPassTimestampWrites<'_>>,
        gate: Option<&wgpu::BindGroup>,
    ) {
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("falcon-panel-glass-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: if load { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) }, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: tw,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, bind, &[]);
        if let Some(g) = gate {
            rp.set_bind_group(1, g, &[]);
        }
        rp.set_viewport(vp[0] as f32, vp[1] as f32, vp[2] as f32, vp[3] as f32, 0.0, 1.0);
        let sc = scissor.unwrap_or(vp);
        rp.set_scissor_rect(sc[0], sc[1], sc[2], sc[3]);
        rp.draw(0..verts, 0..instances);
    }

    /// The blocks, after the panel's glass is in its canvas tile (`tile`: its canvas rectangle; `tile_org`: the frame
    /// pixel of its corner) and after the list's fade has copied the panel's glass: each shown block's frost, T and
    /// glass into the tile, in this encoder. Nothing when no block shows. With keeping off: the window's one set.
    pub fn blocks(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::Texture,
        tile: [u32; 4],
        tile_org: [i32; 2],
        shape: &GlassShape,
        blocks: &PanelBlocks,
        scale: f32,
    ) -> Result<()> {
        let mut set = std::mem::take(&mut self.shared);
        let r = self.blocks_in(queue, enc, canvas, tile, tile_org, shape, blocks, scale, &mut set, false);
        self.shared = set;
        r
    }

    /// Job 5: [`blocks`](Self::blocks) for a surface whose glass is kept (after [`frost_kept`](Self::frost_kept)).
    pub fn blocks_kept(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::Texture,
        tile: [u32; 4],
        tile_org: [i32; 2],
        shape: &GlassShape,
        blocks: &PanelBlocks,
        scale: f32,
        kept: &mut PanelKept,
    ) -> Result<()> {
        self.blocks_in(queue, enc, canvas, tile, tile_org, shape, blocks, scale, kept, true)
    }

    /// A bind group of `set`'s, made (`make`) the first time it is asked for and kept while what it binds is.
    fn cached(&self, set: &mut PanelKept, key: Bind, make: impl FnOnce() -> wgpu::BindGroup) -> wgpu::BindGroup {
        if set.binds_at != (self.made, set.made) {
            set.binds.clear();
            set.binds_at = (self.made, set.made);
        }
        if let Some((_, g)) = set.binds.iter().find(|(k, _)| *k == key) {
            return g.clone();
        }
        let g = make();
        set.binds.push((key, g.clone()));
        g
    }

    /// A bind group of the panel's own layout over `a`, `b`, `c`, kept as [`cached`](Self::cached).
    fn bind_kept(&self, set: &mut PanelKept, key: Bind, a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView) -> wgpu::BindGroup {
        self.cached(set, key, || self.bind(a, b, c))
    }

    fn blocks_in(
        &mut self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::Texture,
        tile: [u32; 4],
        tile_org: [i32; 2],
        shape: &GlassShape,
        blocks: &PanelBlocks,
        scale: f32,
        set: &mut PanelKept,
        kept: bool,
    ) -> Result<()> {
        self.drawn = BlocksDrawn::default();
        let Some(read) = self.read else { bail!("panel glass: the blocks before the panel's frost") };
        let ci = if kept { set.cur } else { 0 };
        if kept {
            // The key: the blocks were asked for (what follows says whether their passes ran, and from what).
            set.next.extend_from_slice(b"blocks");
        }
        if set.copies[ci].is_none() {
            bail!("panel glass: no copy");
        }
        let shown = blocks.shown(shape);
        let Some(bb) = blocks.band(shape, (u32::MAX, u32::MAX)) else { return Ok(()) };
        // The composite the blocks frost: what their frost reaches, inside what was copied.
        let Some(cr) = soft_edge::band_read_rect(&flat_band(bb, scale, BLOCK_FROST), (read[0] + read[2], read[1] + read[3]))? else { return Ok(()) };
        let cr = {
            let x0 = cr[0].max(read[0]);
            let y0 = cr[1].max(read[1]);
            let x1 = (cr[0] + cr[2]).min(read[0] + read[2]);
            let y1 = (cr[1] + cr[3]).min(read[1] + read[3]);
            if x1 <= x0 || y1 <= y0 {
                return Ok(());
            }
            [x0, y0, x1 - x0, y1 - y0]
        };
        if bb[0] < cr[0] || bb[1] < cr[1] || bb[0] + bb[2] > cr[0] + cr[2] || bb[1] + bb[3] > cr[1] + cr[3] {
            bail!("panel glass: the blocks {bb:?} reach past what was copied {cr:?}");
        }
        let rt = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        ensure(&mut self.comp, &self.device, "falcon-panel-comp", (cr[2], cr[3]), WORK, rt);
        if ensure(&mut set.fb, &self.device, "falcon-panel-block-frost", (bb[2], bb[3]), WORK, rt) {
            set.made += 1;
        }
        let c = CELL * scale;
        let gw = (bb[2] as f32 / c).ceil() as u32;
        let gh = (bb[3] as f32 / c).ceil() as u32;
        if gh + 3 > ROWS_W {
            bail!("panel glass: the blocks' area {bb:?} is taller than the measure holds");
        }
        for (t, label) in [(&mut self.lgrid, "falcon-panel-lgrid"), (&mut self.hgrid, "falcon-panel-hgrid")] {
            if ensure(t, &self.device, label, (gw, gh), GRID, rt) {
                self.made += 1;
            }
        }
        if ensure(&mut set.bgrid, &self.device, "falcon-panel-bgrid", (gw, gh), GRID, rt) {
            set.made += 1;
        }
        if self.canvas_view.as_ref().is_none_or(|(t, _)| t != canvas) {
            self.canvas_view = Some((canvas.clone(), canvas.create_view(&Default::default())));
            self.made += 1;
        }
        // The copy's texel (0, 0): the read's corner.
        let copy_o = [read[0] as i32, read[1] as i32];
        let mut raw = Raw {
            comp_r: [cr[0] as i32, cr[1] as i32, cr[2] as i32, cr[3] as i32],
            copy_o: [copy_o[0], copy_o[1], tile[0] as i32, tile[1] as i32],
            tile: [tile_org[0], tile_org[1], tile[2] as i32, tile[3] as i32],
            fb_r: [bb[0] as i32, bb[1] as i32, bb[2] as i32, bb[3] as i32],
            grid: [bb[0] as f32, bb[1] as f32, c, gw as f32],
            grid2: [gh as f32, WIN_CELLS as f32, y_cc() as f32, shown.len() as f32],
            clip: [
                blocks.clip[0].max(shape.x).floor(),
                blocks.clip[1].max(shape.y).floor(),
                blocks.clip[2].min(shape.x + shape.w).ceil(),
                blocks.clip[3].min(shape.y + shape.h).ceil(),
            ],
            look: [if blocks.radius > 0.0 { blocks.radius } else { BLOCK_RADIUS * scale }, BLOCK_LINE_W * scale, self.line_alpha, 0.0],
            cs: [canvas.width() as f32, canvas.height() as f32, 0.0, 0.0],
            blocks: [[0.0; 4]; MAX_BLOCKS],
        };
        if kept {
            // The key: everything the blocks' frost and measure draw from: the uniform but the blocks themselves and their
            // count (only the rows, the final pass and the draw read those), and every size they read by.
            let mut k = raw;
            k.grid2[3] = 0.0;
            set.next.extend_from_slice(bytemuck::bytes_of(&k));
            put(&mut set.next, &bb);
            put(&mut set.next, &cr);
            put(&mut set.next, &[gw, gh]);
            for s in [size_of(&self.comp), size_of(&set.fb), size_of(&self.lgrid), size_of(&self.hgrid), size_of(&set.bgrid)] {
                put(&mut set.next, &s);
            }
        }
        for (i, r) in shown.iter().enumerate() {
            raw.blocks[i] = *r;
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&raw));
        // Job 5: a kept surface's composite, frost and grids are gated (they draw nothing when nothing beneath changed,
        // and its frost and B grid keep last frame's); the rows, the final pass and the draw follow the blocks: always.
        let gate = self.keep.as_ref().filter(|_| kept).map(|k| k.gate.bind.clone());
        let pipes = if gate.is_some() {
            [P::GComp, P::GLGrid, P::GHGrid, P::GBGrid, P::Rows, P::Final, P::Block(canvas.format())]
        } else {
            [P::Comp, P::LGrid, P::HGrid, P::BGrid, P::Rows, P::Final, P::Block(canvas.format())]
        }
        .map(|p| self.pipe(p));
        let g = gate.as_ref();
        let n = shown.len() as u32;
        let canvas_view = &self.canvas_view.as_ref().expect("made above").1;
        let (fb_v, fb_size) = set.fb.as_ref().map(|t| (t.view.clone(), (t.tex.width(), t.tex.height()))).expect("made above");
        let copy_v = set.copies[ci].as_ref().expect("checked above").view.clone();
        let bg_v = set.bgrid.as_ref().expect("made").view.clone();
        let (lg, hg) = (self.lgrid.as_ref().expect("made"), self.hgrid.as_ref().expect("made"));
        let d = &self.dummy.view;
        let stamps = self.stamps.clone();
        let tw = |i: u32| -> Option<wgpu::RenderPassTimestampWrites<'_>> {
            stamps.as_ref().map(|(set, at)| wgpu::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: (i == 0).then_some(at + 2),
                end_of_pass_write_index: (i == 1).then_some(at + 3),
            })
        };
        let binds = [
            self.bind_kept(set, Bind::Comp(ci), &copy_v, canvas_view, d),
            self.bind_kept(set, Bind::LGrid, &fb_v, d, d),
            self.bind_kept(set, Bind::HGrid, &fb_v, d, &lg.view),
            self.bind_kept(set, Bind::BGrid, &fb_v, d, &hg.view),
            self.bind_kept(set, Bind::Rows, &fb_v, d, &bg_v),
            self.bind_kept(set, Bind::Final, &fb_v, d, &self.rows.view),
            self.bind_kept(set, Bind::Block, &fb_v, &self.tval.view, d),
        ];
        {
            let comp = self.comp.as_ref().expect("made above");
            // 1. The composite.
            self.note(1, 0);
            Self::pass(enc, &comp.view, false, &pipes[0], &binds[0], [0, 0, cr[2], cr[3]], None, 3, 1, tw(0), g);
            // 2. Its frost.
            let src = EdgeSource { view: &comp.view, size: (comp.tex.width(), comp.tex.height()), frame_rect: cr };
            let tgt = EdgeTarget { view: &fb_v, format: WORK, size: fb_size, origin: [bb[0] as i32, bb[1] as i32] };
            let info = self.frost_b.encode(queue, enc, &src, &[flat_band(bb, scale, BLOCK_FROST)], &tgt, None)?;
            self.note(u64::from(info.passes), 0);
            if kept {
                set.next.extend_from_slice(self.frost_b.recorded());
            }
        }
        self.note(6, 0);
        // 3. The measure.
        Self::pass(enc, &lg.view, false, &pipes[1], &binds[1], [0, 0, gw, gh], None, 3, 1, None, g);
        Self::pass(enc, &hg.view, false, &pipes[2], &binds[2], [0, 0, gw, gh], None, 3, 1, None, g);
        // A kept B grid is loaded, not cleared: when the gated pass draws nothing it is what the rows read. (The pass
        // covers the whole grid when it draws, so loading changes nothing then.)
        Self::pass(enc, &bg_v, g.is_some(), &pipes[3], &binds[3], [0, 0, gw, gh], None, 3, 1, None, g);
        Self::pass(enc, &self.rows.view, false, &pipes[4], &binds[4], [0, 0, gh + 3, n], None, 3, 1, None, None);
        Self::pass(enc, &self.tval.view, false, &pipes[5], &binds[5], [0, 0, n, 1], None, 3, 1, None, None);
        // 4. The blocks, into the panel's tile.
        Self::pass(enc, canvas_view, true, &pipes[6], &binds[6], [0, 0, canvas.width(), canvas.height()], Some(tile), 6, n, tw(1), None);
        self.drawn = BlocksDrawn { rects: shown };
        Ok(())
    }
}

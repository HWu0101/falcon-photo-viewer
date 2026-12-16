//! A3c (15 November 2026): the soft edge drawn into the real main window offscreen, by the app's own wiring
//! (`../src/soft_edge_wire.rs`, compiled in here), with a hook that does what `glass_backdrop`'s does for the edge,
//! and the checks of `BRIEF-A3c-wiring.md`'s finish line that need the frames: everything outside the bands as the
//! edge-off frame, each band against a CPU reference of `PLAN-A3.md` section 2 on the same frame, the row where a band
//! ends continuous with the next, the filmstrip's thumbnails and the title bar's marks as drawn without the edge, a
//! glass panel's backdrop over a band, the tone read back, and the cost at 3840 x 2160, 150 %.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use falcon_gpu::soft_edge::{self, Curve, EdgeBand};
use falcon_ui::MainWindow;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use slint::wgpu_29::wgpu;
use slint::{ComponentHandle, Image};

#[expect(dead_code, reason = "the picture lane uses only the soft edge's drawing half of this app file")]
#[allow(unfulfilled_lint_expectations, reason = "the app's expects on the items only this lane reads are met in the app, not here; an expectation cannot itself be expected")]
#[path = "../src/soft_edge_wire.rs"]
pub mod soft_edge_wire;
use soft_edge_wire::EdgeGpu;

/// GPU timestamps for the cost run: the side band at 0..2, the bands' markers from 2 on.
pub struct Stamps {
    set: wgpu::QuerySet,
    next: Cell<u32>,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f64,
}

/// A marker the proof places where a glass panel's backdrop image is (Settings): its hook call copies the whole
/// frame as it stands then, as the real backdrop's copy would.
#[derive(Default)]
pub struct Probe {
    pub tex: Option<wgpu::Texture>,
    pub copy: Option<(wgpu::Buffer, u32, (u32, u32))>,
}

/// A4: the tooltip's glass (the corner pills' material) on the same hook: the glass renderer the app's real backdrop
/// uses (`falcon_gpu::glass`), its canvas a marker, the tooltip's tile planned by the proof each frame (as
/// `glass_backdrop::plan_in` places one surface: `glass::place` at the canvas's corner) and drawn as the app's hook draws
/// a surface (the shape moved to where Slint drew the image, the frame read, `encode_backdrop_with_hole`).
pub struct TipGlass {
    pub renderer: falcon_gpu::glass::GlassRenderer,
    pub tile: Option<TipTile>,
    pending: Option<falcon_gpu::glass::GlassShape>,
    pub stamps: Option<wgpu::QuerySet>,
    /// The title bar's glass pieces (`stage_look_tbways.rs`): more tiles of the same canvas, each found by its part of
    /// the canvas (`source_clip`), as the app's hook finds a surface by its slot.
    pub tiles: Vec<TipTile>,
    pending_tile: Option<TipTile>,
    /// The title bar's grouped glass (`stage_look_tbways.rs`): one tile of the canvas whose pieces are drawn as ONE grouped
    /// surface (`encode_backdrop_group`), found by its part of the canvas as the app's hook finds `Surface::ShapeRow`.
    pub group: Option<GroupTile>,
    pending_group: Option<(falcon_gpu::glass::GlassShape, GroupTile)>,
}

/// A grouped tile: the enclosing shape's tile (its params carrying each piece's hover, fade, window and tint) and the
/// pieces, window device px, in paint order.
#[derive(Clone, Copy, Debug)]
pub struct GroupTile {
    pub tile: TipTile,
    pub pieces: [falcon_gpu::glass::GlassShape; falcon_gpu::glass::MAX_SHAPES],
    pub n: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct TipTile {
    /// The tooltip's shape in window device px, its canvas tile and where the tile's top-left lies in the window.
    pub shape: falcon_gpu::glass::GlassShape,
    pub canvas: [u32; 4],
    pub org: [i32; 2],
    pub params: falcon_gpu::glass::GlassParams,
}

impl TipGlass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, params: &falcon_gpu::glass::GlassParams, timestamps: bool) -> TipGlass {
        let mut renderer = falcon_gpu::glass::GlassRenderer::new(device, 2048, 512).expect("the glass renderer");
        renderer.set_atlas_size(2048, 512);
        renderer.prepare(params);
        renderer.prepare_backdrop(format);
        renderer.prepare_backdrop_binds(params);
        let stamps = timestamps.then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("tip-ts"), ty: wgpu::QueryType::Timestamp, count: 2 }));
        TipGlass { renderer, tile: None, pending: None, stamps, tiles: Vec::new(), pending_tile: None, group: None, pending_group: None }
    }
}

pub struct EdgeRun {
    pub edge: Rc<RefCell<EdgeGpu>>,
    /// A4: the tooltip's glass, when a proof gives one.
    pub tip: Rc<RefCell<Option<TipGlass>>>,
    /// A4: every marker of the last frame, as the renderer reported it.
    pub stats: RefCell<Vec<backdrop::MarkerStat>>,
    pub probe: Rc<RefCell<Probe>>,
    pub stamps: Option<Rc<Stamps>>,
    registered: Cell<u64>,
    /// The flush part (µs) of each band marker drawn in the last frame, in order.
    pub flushes: RefCell<Vec<(bool, f32)>>,
    /// A3e: each band marker the renderer reached in the last frame: its part of the canvas and the opacity it is
    /// drawn with (a marker at opacity 0 is not reached).
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub alphas: Rc<RefCell<Vec<([i32; 4], f32)>>>,
    /// W2: each pass that failed before a frame, with its reason (the edge went off for that frame).
    pub failed: RefCell<Vec<String>>,
    /// B4 (`stage_look_b4edge.rs`): when set, the soft edge's clock (the tones' and C2's ease) advances by a fixed 50 ms a
    /// frame from this instant, so frames compared across two builds do not depend on the machine's speed; None: real time.
    pub step: Cell<Option<(Instant, u64)>>,
}

struct Hook {
    edge: Rc<RefCell<EdgeGpu>>,
    tip: Rc<RefCell<Option<TipGlass>>>,
    probe: Rc<RefCell<Probe>>,
    stamps: Option<Rc<Stamps>>,
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    alphas: Rc<RefCell<Vec<([i32; 4], f32)>>>,
}

impl BackdropHook for Hook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        if self.probe.borrow().tex.as_ref() == Some(req.marker) {
            return Some([0.0, 0.0, req.target.width() as f32, req.target.height() as f32]);
        }
        if let Some(t) = self.tip.borrow_mut().as_mut().filter(|t| t.renderer.canvas_texture() == req.marker) {
            // `glass_backdrop`'s hook: the planned tile, moved by the whole device pixels Slint placed it at.
            t.pending = None;
            t.pending_tile = None;
            t.pending_group = None;
            if let Some(g) = t.group.filter(|g| req.source_clip == g.tile.canvas.map(|v| v as i32)) {
                let tile = g.tile;
                if req.in_layer || (req.rect[2] - tile.canvas[2] as f32).abs() > 1.0 || (req.rect[3] - tile.canvas[3] as f32).abs() > 1.0 {
                    return None;
                }
                let (dx, dy) = ((req.rect[0] - tile.org[0] as f32).round(), (req.rect[1] - tile.org[1] as f32).round());
                let shape = falcon_gpu::glass::GlassShape { x: tile.shape.x + dx, y: tile.shape.y + dy, ..tile.shape };
                let read = falcon_gpu::glass::backdrop_read(&shape, &tile.params, (req.target.width(), req.target.height()))?;
                t.pending_group = Some((shape, g));
                return Some([read.x as f32, read.y as f32, read.w as f32, read.h as f32]);
            }
            let tile = t.tile.iter().chain(t.tiles.iter()).copied().find(|tl| req.source_clip == tl.canvas.map(|v| v as i32))?;
            if req.in_layer {
                return None;
            }
            if (req.rect[2] - tile.canvas[2] as f32).abs() > 1.0 || (req.rect[3] - tile.canvas[3] as f32).abs() > 1.0 {
                return None;
            }
            let (dx, dy) = ((req.rect[0] - tile.org[0] as f32).round(), (req.rect[1] - tile.org[1] as f32).round());
            let shape = falcon_gpu::glass::GlassShape { x: tile.shape.x + dx, y: tile.shape.y + dy, ..tile.shape };
            let read = falcon_gpu::glass::backdrop_read(&shape, &tile.params, (req.target.width(), req.target.height()))?;
            t.pending = Some(shape);
            t.pending_tile = Some(tile);
            return Some([read.x as f32, read.y as f32, read.w as f32, read.h as f32]);
        }
        self.alphas.borrow_mut().push((req.source_clip, req.alpha));
        self.edge.borrow_mut().reads(req)
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        if let Some(t) = self.tip.borrow_mut().as_mut().filter(|t| t.renderer.canvas_texture() == req.marker) {
            if let Some((shape, g)) = t.pending_group.take() {
                // As the app's hook draws `Surface::ShapeRow`: the pieces moved with the enclosing shape.
                let (dx, dy) = (shape.x - g.tile.shape.x, shape.y - g.tile.shape.y);
                let mut moved = g.pieces;
                for m in moved[..g.n].iter_mut() {
                    m.x += dx;
                    m.y += dy;
                }
                let mut enc = req.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tb-row-glass") });
                let stamps = t.stamps.clone();
                let r = t.renderer.encode_backdrop_group(req.queue, &mut enc, req.target, &moved[..g.n], &shape, [g.tile.canvas[0], g.tile.canvas[1]], &g.tile.params, stamps.as_ref().map(|s| (s, 0)));
                return match r {
                    Ok(_) => Some(enc.finish()),
                    Err(e) => {
                        println!("stage_look: the title bar's grouped glass failed: {e:#}");
                        None
                    }
                };
            }
            let (shape, tile) = (t.pending.take()?, t.pending_tile.take()?);
            let mut enc = req.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tip-glass") });
            let stamps = t.stamps.clone();
            let r = t.renderer.encode_backdrop_with_hole(req.queue, &mut enc, req.target, &shape, None, [tile.canvas[0], tile.canvas[1]], &tile.params, stamps.as_ref().map(|s| (s, 0)));
            return match r {
                Ok(_) => Some(enc.finish()),
                Err(e) => {
                    println!("stage_look: the tooltip's glass failed: {e:#}");
                    None
                }
            };
        }
        if self.probe.borrow().tex.as_ref() == Some(req.marker) {
            let (w, h) = (req.target.width(), req.target.height());
            let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let buf = req.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("probe"),
                size: u64::from(row) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = req.device.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                req.target.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            self.probe.borrow_mut().copy = Some((buf, row, (w, h)));
            return Some(enc.finish());
        }
        let stamp = self.stamps.as_ref().map(|s| {
            let n = s.next.get();
            s.next.set(n + 2);
            n
        });
        let st = self.stamps.clone();
        let r = self.edge.borrow_mut().encode(req, st.as_ref().zip(stamp).map(|(s, n)| (&s.set, n)));
        // SOFTEDGE: a marker whose band an earlier marker drew (Efficient) wrote no timestamps: its slot is given back.
        if let (Some(s), Some(n), true) = (&self.stamps, stamp, self.edge.borrow().frame.last_marker_empty) {
            s.next.set(n);
        }
        match r {
            Ok(cb) => Some(cb),
            Err(e) => {
                println!("stage_look: soft edge band failed: {e}");
                None
            }
        }
    }
}

impl EdgeRun {
    /// The soft edge's clock this frame (see `step`).
    fn now(&self) -> Instant {
        match self.step.get() {
            Some((t0, n)) => {
                self.step.set(Some((t0, n + 1)));
                t0 + std::time::Duration::from_millis(50 * n)
            }
            None => Instant::now(),
        }
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, timestamps: bool) -> EdgeRun {
        let stamps = timestamps.then(|| {
            let size = 8 * 8;
            Rc::new(Stamps {
                set: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("edge-ts"), ty: wgpu::QueryType::Timestamp, count: 8 }),
                next: Cell::new(2),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                period_ns: f64::from(queue.get_timestamp_period()),
            })
        });
        EdgeRun {
            edge: Rc::new(RefCell::new(EdgeGpu::try_new(device, queue).expect("the soft edge's passes on the app's device"))),
            tip: Rc::default(),
            stats: RefCell::default(),
            probe: Rc::default(),
            stamps,
            registered: Cell::new(u64::MAX),
            flushes: RefCell::default(),
            alphas: Rc::default(),
            failed: RefCell::default(),
            step: Cell::new(None),
        }
    }

    pub fn register(&self) {
        let mut markers = Vec::new();
        if let Some(t) = self.edge.borrow().canvas_texture() {
            markers.push(t.clone());
        }
        if let Some(t) = self.probe.borrow().tex.clone() {
            markers.push(t);
        }
        if let Some(t) = self.tip.borrow().as_ref() {
            markers.push(t.renderer.canvas_texture().clone());
        }
        backdrop::set_backdrop_hook(
            markers,
            Box::new(Hook { edge: self.edge.clone(), tip: self.tip.clone(), probe: self.probe.clone(), stamps: self.stamps.clone(), alphas: self.alphas.clone() }),
        );
        self.registered.set(self.edge.borrow().canvas_gen);
    }

    /// A new window (each size is drawn by a window of its own) is given the canvases the edge already has (the app
    /// has one window, which is given each canvas when it is made).
    pub fn attach(&self, ui: &MainWindow) {
        let e = self.edge.borrow();
        if let Some(t) = e.canvas_texture() {
            ui.set_edge_canvas(Image::try_from(t.clone()).expect("the canvas as an image"));
        }
        if let Some(t) = e.side_texture() {
            ui.set_edge_side_canvas(Image::try_from(t.clone()).expect("the side canvas as an image"));
        }
        if let Some(t) = e.show_texture() {
            ui.set_edge_show_canvas(Image::try_from(t.clone()).expect("the show edge's canvas as an image"));
        }
        if let Some(t) = e.c2_overlay_texture() {
            ui.set_edge_c2_canvas(Image::try_from(t.clone()).expect("C2's overlay as an image"));
        }
    }

    /// What `glass_trial::Glass::frame_edge` does before a frame: `stage-under-on`, the layout, the canvases, the
    /// slots, the side band.
    pub fn before(&self, ui: &MainWindow, on: bool) {
        // The soft edge exists only with the new glass: the window's rounded corners are then the renderer's
        // erase, not a rounded clip (a clip with a radius draws everything into a Slint layer, where no marker is
        // read), exactly as `glass_trial::window_corners` sets it. The same for the edge-off frames it is compared with.
        ui.set_glass_on(true);
        let corners = ui.get_win_corner_erase().then(|| {
            let theme = ui.global::<falcon_ui::Theme>();
            let b = theme.get_base();
            (theme.get_radius_window() * ui.window().scale_factor(), [b.red(), b.green(), b.blue(), b.alpha()])
        });
        backdrop::set_window_corner_erase(corners);
        ui.set_stage_under_on(on);
        let l = on.then(|| soft_edge_wire::layout_of(ui));
        let tone = l.as_ref().and_then(|l| soft_edge_wire::tone_scene(ui, l));
        self.alphas.borrow_mut().clear();
        let changed = {
            let mut e = self.edge.borrow_mut();
            e.captured.clear();
            e.set_tone_scene(tone);
            e.begin_frame(l, on.then(|| soft_edge_wire::under_key(ui)), self.now())
        };
        if let Some(t) = changed.canvas {
            ui.set_edge_canvas(Image::try_from(t).expect("the canvas as an image"));
        }
        match changed.side {
            Some(Some(t)) => ui.set_edge_side_canvas(Image::try_from(t).expect("the side canvas as an image")),
            Some(None) => ui.set_edge_side_canvas(Image::default()),
            None => {}
        }
        match changed.show {
            Some(Some(t)) => ui.set_edge_show_canvas(Image::try_from(t).expect("the show edge's canvas as an image")),
            Some(None) => ui.set_edge_show_canvas(Image::default()),
            None => {}
        }
        match changed.c2 {
            Some(Some(t)) => ui.set_edge_c2_canvas(Image::try_from(t).expect("C2's overlay as an image")),
            Some(None) => ui.set_edge_c2_canvas(Image::default()),
            None => {}
        }
        if self.registered.get() != self.edge.borrow().canvas_gen {
            self.register();
        }
        soft_edge_wire::publish(ui, l.as_ref());
        // A7 batch 2: the edge as before C2 (the proof's comparisons): no overlay shown.
        if self.edge.borrow().c2_off {
            ui.set_edge_c2(Default::default());
        }
        if let Some(st) = &self.stamps {
            st.next.set(2);
        }
        if l.is_some_and(|l| l.rect(soft_edge_wire::Band::Side).is_some()) {
            let scene = soft_edge_wire::side_scene(ui, l.as_ref().expect("the edge is on"));
            let st = self.stamps.clone();
            let r = self.edge.borrow_mut().draw_side(&scene, st.as_ref().map(|s| (&s.set, 0)));
            if let Err(why) = r {
                self.fall_back(ui, why);
                return;
            }
        }
        // Fix 1 of the new look's review: the bottom show edge, after the side band (its picture holds the side band's
        // image where the two meet). Its GPU time takes the first band slot (2..4), counted with the bands' as before.
        if l.is_some_and(|l| l.is_show(soft_edge_wire::Band::Bottom)) {
            let side = l.is_some_and(|l| l.rect(soft_edge_wire::Band::Side).is_some());
            let scene = soft_edge_wire::show_scene(ui, side, l.as_ref().expect("the edge is on"));
            let st = self.stamps.clone();
            match self.edge.borrow_mut().draw_show(&scene, st.as_ref().map(|s| (&s.set, 2))) {
                Ok(drawn) => {
                    if let (true, Some(st)) = (drawn, &self.stamps) {
                        st.next.set(4);
                    }
                }
                Err(why) => {
                    self.fall_back(ui, why);
                    return;
                }
            }
        }
        let _ = backdrop::take_marker_stats();
    }

    /// W2 (the review's window check): what `glass_trial::Glass::frame_edge` does when a pass of the edge fails before
    /// the frame: the edge off for this frame (the bars solid, the old clip), every slot off; the reason kept.
    fn fall_back(&self, ui: &MainWindow, why: String) {
        ui.set_stage_under_on(false);
        soft_edge_wire::publish(ui, None);
        self.failed.borrow_mut().push(why);
        let _ = backdrop::take_marker_stats();
    }

    /// After a frame: the read-back slot closed, the band markers' flush times kept.
    pub fn after(&self) {
        self.edge.borrow_mut().end_frame();
        let stats = backdrop::take_marker_stats();
        // A4: the tooltip's marker is not a band's.
        let tip_clip = self.tip.borrow().as_ref().and_then(|t| t.tile).map(|t| t.canvas.map(|v| v as i32));
        *self.flushes.borrow_mut() = stats.iter().filter(|s| s.encoded && s.source_clip[2] > 0 && Some(s.source_clip) != tip_clip).map(|s| (s.flushed, s.flush_micros)).collect();
        *self.stats.borrow_mut() = stats;
    }

    /// The last frame's GPU times (ms): the side band (when drawn) and the bands' markers summed.
    pub fn gpu_ms(&self, device: &wgpu::Device, queue: &wgpu::Queue, side: bool) -> Option<(f64, f64)> {
        let s = self.stamps.as_ref()?;
        let n = s.next.get();
        let mut enc = device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&s.set, 0..n, &s.resolve, 0);
        enc.copy_buffer_to_buffer(&s.resolve, 0, &s.read, 0, s.read.size());
        queue.submit([enc.finish()]);
        s.read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let t: Vec<u64> = s.read.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        s.read.unmap();
        let ms = |a: u64, b: u64| b.wrapping_sub(a) as f64 * s.period_ns / 1e6;
        let side_ms = if side { ms(t[0], t[1]) } else { 0.0 };
        let bands: f64 = (2..n).step_by(2).map(|q| ms(t[q as usize], t[q as usize + 1])).sum();
        Some((side_ms, bands))
    }
}

// ── reading pictures back ────────────────────────────────────────────────────────────────────────────────

pub fn read_tex(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> (u32, u32, Vec<u8>) {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    (w, h, map_rows(device, &buf, row, w, h))
}

pub fn map_rows(device: &wgpu::Device, buf: &wgpu::Buffer, row: u32, w: u32, h: u32) -> Vec<u8> {
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h as usize {
        let at = r * row as usize;
        out.extend_from_slice(&mapped[at..at + (w * 4) as usize]);
    }
    drop(mapped);
    buf.unmap();
    out
}

/// A picture of the frame rectangle `rect` (frame px), RGBA8 rows, in the frame's channel order.
pub struct Pic {
    pub rect: [u32; 4],
    pub stride: u32,
    pub data: Vec<u8>,
    /// The texture's channels are B, G, R (a Bgra frame): read as R, G, B.
    pub bgra: bool,
}

impl Pic {
    pub fn at(&self, x: u32, y: u32) -> [f64; 3] {
        let i = (((y - self.rect[1]) * self.stride + (x - self.rect[0])) * 4) as usize;
        let p = &self.data[i..i + 3];
        let rgb = if self.bgra { [p[2], p[1], p[0]] } else { [p[0], p[1], p[2]] };
        rgb.map(|v| f64::from(v) / 255.0)
    }
}

fn mirror(i: i64, n: i64) -> i64 {
    if n <= 1 {
        return 0;
    }
    let p = 2 * (n - 1);
    let m = i.abs() % p;
    if m >= n {
        p - m
    } else {
        m
    }
}

/// Section 2's curves, written here again from the plan's formulas (not the pass's code).
fn curve(c: Curve, d: f64, l: f64) -> f64 {
    if l <= 0.0 || d >= l {
        return 0.0;
    }
    let u = (1.0 - d / l).clamp(0.0, 1.0);
    match c {
        Curve::Cubic => u * u * u,
        Curve::Smoothstep => u * u * (3.0 - 2.0 * u),
        Curve::Plateau { t, p } => {
            let (t, p) = (f64::from(t), f64::from(p));
            let x = ((l - d) / t).clamp(0.0, 1.0);
            x.powf(p) * (1.0 + p - p * x)
        }
    }
}

/// The result of comparing a band with the definition.
#[derive(Clone, Copy, Debug, Default)]
pub struct RefDiff {
    pub max: f64,
    pub mean: f64,
    pub n: usize,
    /// The band's last changed row against the source there (the fade's end: continuous with the row after it).
    pub end_max: f64,
}

/// The definition of PLAN-A3 section 2 at sampled pixels of `band`: per changed row, the discrete Gaussian with that
/// row's sigma (whole-pixel offsets, normalised, out to 4 sigma) down the picture, then across, past the frame's edges
/// the picture mirrored about the edge pixel, then the shade with the band's tone; against `out`, the band's output
/// at the same frame pixel (8-bit, 1/255 units). Every `step`-th row (and the last three) and every `cstep`-th column.
///
/// A7 batch 2 (C2): `alpha`, when given, is the shade at frame pixel (x, y) from the band's own a0 there (the title bar's
/// band with C2: a0 + (a1 - a0) w above the bar's bottom, a0 below).
pub fn reference(band: &EdgeBand, frame: (u32, u32), src: &Pic, out: &(dyn Fn(i64, i64) -> [f64; 3] + Sync), step: usize, cstep: usize) -> RefDiff {
    reference_with(band, frame, src, out, step, cstep, None)
}

pub type AlphaOf<'a> = &'a (dyn Fn(i64, i64, f64) -> f64 + Sync);

pub fn reference_with(band: &EdgeBand, frame: (u32, u32), src: &Pic, out: &(dyn Fn(i64, i64) -> [f64; 3] + Sync), step: usize, cstep: usize, alpha: Option<AlphaOf<'_>>) -> RefDiff {
    let (o, di, da) = band.local_map();
    let (_, cols) = band.local_size();
    let l = f64::from(band.length);
    let sc = f64::from(band.scale);
    let d = |i: i64| (i as f64 + 0.5) / sc;
    let changed = band.changed_rows();
    let mut rows: Vec<i64> = (0..changed).step_by(step).collect();
    for i in (changed - 3).max(0)..changed {
        if !rows.contains(&i) {
            rows.push(i);
        }
    }
    let tone = band.tone.map(f64::from);
    let src_at = |li: i64, la: i64| -> [f64; 3] {
        let fx = mirror(o[0] + li * di[0] + la * da[0], i64::from(frame.0));
        let fy = mirror(o[1] + li * di[1] + la * da[1], i64::from(frame.1));
        src.at(fx as u32, fy as u32)
    };
    let per_row = |i: i64| -> (f64, f64, usize, f64) {
        let s = f64::from(band.sigma_edge) * sc * curve(band.blur, d(i), l);
        let a = f64::from(band.shade_edge) * curve(band.shade, d(i), l);
        let r = if s < 1e-6 { 0 } else { (4.0 * s).ceil() as i64 + 1 };
        let w: Vec<f64> = (-r..=r).map(|t| if s < 1e-6 { 1.0 } else { (-0.5 * (t as f64 / s).powi(2)).exp() }).collect();
        let ws: f64 = w.iter().sum();
        // The vertical pass for every column the sampled columns' horizontal pass reads.
        let (c0, c1) = (-r, cols + r);
        let v: Vec<[f64; 3]> = (c0..c1)
            .map(|c| {
                let mut acc = [0.0; 3];
                for (k, wt) in w.iter().enumerate() {
                    let p = src_at(i + k as i64 - r, c);
                    for ch in 0..3 {
                        acc[ch] += wt * p[ch];
                    }
                }
                acc.map(|x| x / ws)
            })
            .collect();
        let (mut mx, mut sum, mut n) = (0.0f64, 0.0f64, 0usize);
        let mut a_col = (i as usize * 7) % cstep.max(1);
        while (a_col as i64) < cols {
            let ac = a_col as i64;
            let mut acc = [0.0; 3];
            for (k, wt) in w.iter().enumerate() {
                let p = v[(ac + k as i64 - r - c0) as usize];
                for ch in 0..3 {
                    acc[ch] += wt * p[ch];
                }
            }
            let fx = o[0] + i * di[0] + ac * da[0];
            let fy = o[1] + i * di[1] + ac * da[1];
            let got = out(fx, fy);
            let a = alpha.map_or(a, |f| f(fx, fy, a));
            for ch in 0..3 {
                let want = (acc[ch] / ws) * (1.0 - a) + tone[ch] * a;
                let e = (want - got[ch]).abs() * 255.0;
                mx = mx.max(e);
                sum += e;
                n += 1;
            }
            a_col += cstep.max(1);
        }
        // The fade's end: the last changed row against the source.
        let end = if i == changed - 1 {
            (0..cols).step_by(3).map(|ac| {
                let fx = o[0] + i * di[0] + ac * da[0];
                let fy = o[1] + i * di[1] + ac * da[1];
                let (g, p) = (out(fx, fy), src_at(i, ac));
                (0..3).map(|c| (g[c] - p[c]).abs() * 255.0).fold(0.0, f64::max)
            }).fold(0.0, f64::max)
        } else {
            0.0
        };
        (mx, sum, n, end)
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    let chunk = rows.len().div_ceil(threads).max(1);
    let parts: Vec<(f64, f64, usize, f64)> = std::thread::scope(|scope| {
        let hs: Vec<_> = rows.chunks(chunk).map(|part| scope.spawn(move || part.iter().map(|&i| per_row(i)).collect::<Vec<_>>())).collect();
        hs.into_iter().flat_map(|h| h.join().expect("a reference thread")).collect()
    });
    let (mut rd, mut sum) = (RefDiff::default(), 0.0);
    for (m, s, n, e) in parts {
        rd.max = rd.max.max(m);
        sum += s;
        rd.n += n;
        rd.end_max = rd.end_max.max(e);
    }
    rd.mean = if rd.n > 0 { sum / rd.n as f64 } else { 0.0 };
    rd
}

/// The texture samples one band costs per frame (the pass's own count).
pub fn samples(band: &EdgeBand, frame: (u32, u32)) -> u64 {
    soft_edge::samples(band, frame).map_or(0, |s| s.total())
}

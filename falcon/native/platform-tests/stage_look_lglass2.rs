//! LGLASS2 (26 November 2026): THE OWNER'S SHEET'S FRAMES OF THE PHOTO MENU (`FALCON_LOOK_LGLASS2_SHEET=<folder>`), for
//! the Python real glass, which draws the menu's glass under the lane's contents (the lanes' own glass is never in a
//! picture for the owner). At 100 % in a 1200 x 1000 window (the filmstrip hidden), the new glass with the photo view's soft edge on, a busy
//! bright generated photo on the stage, the photo menu open over the middle of it with its glass planned on a canvas that
//! holds nothing (the probe's), so the menu shows no glass of its own and draws its contents only. It writes:
//! `photo-backdrop` (the frame as the menu's glass reads it: the probe's copy at the menu's glass marker), `photo-frame`
//! (the whole frame), `black-matte` and `white-matte` (the same contents over an all-black and an all-white photo, from
//! which each content pixel's colour and coverage follow exactly) and `places.txt` (the menu's rectangle, app px = real
//! px, and its corner). It checks nothing.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::{self, PanelBlocks, PanelGlass};
use falcon_ui::{BigGlass, GlassSlot, SelTileRow};
use glass_registry::GlassId;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use slint::Model;

const PHYS: (u32, u32) = (1200, 1000);

/// A busy bright photo `w` x `h`: a light sky-like ramp crossed by fine dark branches and bright and mid leaves, so the
/// glass has detail of every size and bright parts to darken for.
pub(super) fn busy_photo(w: u32, h: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let px = buf.make_mut_slice();
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let sky = [236.0 - 30.0 * fy / h as f32, 242.0 - 18.0 * fy / h as f32, 250.0];
            let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).rotate_left(7) % 61) as f32 / 60.0 - 0.5;
            let branch = ((fx * 0.045 + (fy * 0.021).sin() * 6.0).sin() * (fy * 0.037 + (fx * 0.013).cos() * 5.0).sin()).abs();
            let leaf = ((fx * 0.11).sin() + (fy * 0.09).cos() + (fx * 0.023 + fy * 0.031).sin()).abs();
            let c: [f32; 3] = if branch < 0.06 {
                [38.0, 34.0, 30.0]
            } else if leaf < 0.35 {
                [120.0 + 40.0 * n, 168.0 + 30.0 * n, 72.0]
            } else if leaf > 2.3 {
                [252.0, 250.0, 228.0]
            } else {
                sky
            };
            let p = &mut px[(y * w + x) as usize];
            *p = Rgba8Pixel { r: (c[0] + 18.0 * n).clamp(0.0, 255.0) as u8, g: (c[1] + 18.0 * n).clamp(0.0, 255.0) as u8, b: (c[2] + 18.0 * n).clamp(0.0, 255.0) as u8, a: 255 };
        }
    }
    Image::from_rgba8(buf)
}

fn flat_photo(w: u32, h: u32, v: u8) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    buf.make_mut_slice().fill(Rgba8Pixel { r: v, g: v, b: v, a: 255 });
    Image::from_rgba8(buf)
}

/// The photo menu's slot planned at exactly the rectangle its host reports, on the probe's canvas (which holds nothing).
fn probe_slot(r: &Rig) {
    let g = glass_registry::report(&r.ui, GlassId::PhotoMenu).rect;
    let slot = if g.w > 0.0 && g.h > 0.0 {
        GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: g.w.ceil() as i32, clip_h: g.h.ceil() as i32, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
    } else {
        GlassSlot::default()
    };
    glass_registry::set_slot(&r.ui, GlassId::PhotoMenu, slot);
}

/// One settled frame: its pixels and the probe's copy of the frame as it stood at the menu's glass marker.
fn frame(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut copy = None;
    let mut px = Vec::new();
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, true);
        slint::platform::update_timers_and_animations();
        probe_slot(r);
        edge.probe.borrow_mut().copy = None;
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        edge.after();
        px = read_rgba(gpu, &r.target);
        copy = edge.probe.borrow_mut().copy.take().map(|(buf, row, (w, h))| {
            buf.slice(..).map_async(wgpu::MapMode::Read, |m| m.expect("map"));
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let v = buf.slice(..).get_mapped_range();
            (0..h).flat_map(|y| v[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect()
        });
    }
    (px, copy)
}

pub fn sheet(gpu: &Gpu, out: &std::path::Path) {
    std::fs::create_dir_all(out).expect("the sheet's folder");
    let r = rig(gpu, 1.0, PHYS);
    r.ui.set_glass_on(true);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    let probe = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass2-probe"),
        size: wgpu::Extent3d { width: 2048, height: 512, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(probe.clone()).expect("the probe as an image"));
    edge.probe.borrow_mut().tex = Some(probe);
    edge.attach(&r.ui);
    edge.register();
    r.ui.set_info_open(false);
    crate::photo_menu::set_facts(&r.ui, |m| {
        m.header = "sample_0042.jpg".into();
        m.has_finished = true;
        m.has_raw = true;
        m.copy_fmt_label = "Copy JPG".into();
        m.flag = true;
    });
    r.ui.set_reveal_verb("Reveal in File Explorer".into());
    // The filmstrip hidden, so the whole menu lies over the photo (the mattes then hold the menu's contents alone).
    let _ = r.draw(gpu, &State { name: "lglass2-sheet", film: false, ..BASE });
    let save = |name: &str, px: &[u8]| std::fs::write(out.join(format!("{name}.rgba")), px).expect("a sheet frame");
    r.ui.set_photo(busy_photo(PHYS.0, PHYS.1));
    r.ui.set_ctx_x(470.0);
    r.ui.set_ctx_y(110.0);
    crate::photo_menu::show(&r.ui, false);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1150.0, 760.0) });
    let (px, copy) = frame(gpu, &r, &edge);
    save("photo-frame", &px);
    save("photo-backdrop", &copy.expect("the menu's marker was reached"));
    for (name, v) in [("black", 0u8), ("white", 255u8)] {
        r.ui.set_photo(flat_photo(PHYS.0, PHYS.1, v));
        let (px, _) = frame(gpu, &r, &edge);
        save(&format!("{name}-matte"), &px);
    }
    let g = glass_registry::report(&r.ui, GlassId::PhotoMenu).rect;
    let radius = r.ui.global::<Theme>().get_radius();
    std::fs::write(out.join("places.txt"), format!("window {} {} content_top {}\nPhotoMenu {} {} {} {} {radius}\n", PHYS.0, PHYS.1, r.ui.get_content_top(), g.x, g.y, g.w, g.h)).expect("the places");
    println!("LGLASS2-SHEET: frames written to {}", out.display());
    r.ui.hide().ok();
    backdrop::clear_backdrop_hook();
}

// -- LGLASS3: the lists that wear the menus' glass, each open over its panel (`FALCON_LOOK_LGLASS3_LISTS=<folder>`) -------

/// A panel's glass as the app's hook draws a big panel (`glass_backdrop`'s `Hook::encode` for `Material::BigPanel`): on the
/// real frame at full resolution, the 12 px frost made first, the glass from it, its list's fades copied from it, its blocks
/// from `BigGlass`, all in the panel's one marker, with the app's parameters (`stage_look_a4::pills`, the trial's start
/// rows, made the big panels' way). One canvas holds the panel's tile and, in its own place, the list's (the window's one
/// registry canvas): the list's place is left clear (the list shows no glass of its own: the backdrop pass), or filled
/// all-black or all-white (the mattes, from which the list's contents follow exactly: the canvas is cleared to that before each frame and the panel's tile drawn over it). At the list's marker the frame is
/// copied (what the list's glass reads).
/// A panel's list fades: where its bottom edge and its top edge lie (the window's properties) and the fade texture's band.
pub(super) type Fades = Option<(fn(&MainWindow) -> falcon_ui::GlassRect, fn(&MainWindow) -> falcon_ui::GlassRect, u32)>;

pub(super) struct ListRun {
    gr: GlassRenderer,
    pg: PanelGlass,
    fade: falcon_gpu::list_fade::ListFade,
    fade_tex: wgpu::Texture,
    p: GlassParams,
    panel: GlassId,
    list: GlassId,
    blocks_of: std::ops::Range<usize>,
    view: fn(&BigGlass<'_>) -> falcon_ui::GlassRect,
    fades: Fades,
    /// This frame: the panel's shape and tile, its blocks, the list's view, its fades (device px); the list's tile.
    shape: Option<(GlassShape, glass::ShapeLayout)>,
    blocks: Vec<[f32; 4]>,
    clip: [f32; 4],
    fade_r: Option<[i32; 4]>,
    top_r: Option<[i32; 4]>,
    list_clip: [i32; 4],
    copy: Option<(wgpu::Buffer, u32, (u32, u32))>,
}

/// Where the list's place lies on the canvas (canvas px), clear of the panel's tile.
const LIST_AT: [i32; 2] = [1100, 0];

struct ListHook(Rc<RefCell<ListRun>>);

impl ListHook {
    fn moved(r: &ListRun, req: &BackdropRequest<'_>) -> Option<(GlassShape, glass::ShapeLayout, PanelBlocks)> {
        let (shape, lay) = r.shape?;
        let (dx, dy) = ((req.rect[0] - lay.canvas_org[0] as f32).round(), (req.rect[1] - lay.canvas_org[1] as f32).round());
        let s = GlassShape { x: shape.x + dx, y: shape.y + dy, ..shape };
        let b = PanelBlocks {
            rects: r.blocks.iter().map(|b| [b[0] + dx, b[1] + dy, b[2], b[3]]).collect(),
            clip: [r.clip[0] + dx, r.clip[1] + dy, r.clip[2] + dx, r.clip[3] + dy],
            radius: 0.0,
        };
        Some((s, lay, b))
    }
}

impl BackdropHook for ListHook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        let r = self.0.borrow();
        if req.source_clip == r.list_clip {
            return Some([0.0, 0.0, req.target.width() as f32, req.target.height() as f32]);
        }
        let (s, _, b) = Self::moved(&r, req)?;
        let rr = PanelGlass::read_rect(&s, r.p.scale, panel_glass::PANEL_FROST, glass::bend_reach(&r.p), Some(&b), (req.target.width(), req.target.height())).ok()??;
        Some(rr.map(|v| v as f32))
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let mut r = self.0.borrow_mut();
        let r = &mut *r;
        let mut enc = req.device.create_command_encoder(&Default::default());
        if req.source_clip == r.list_clip {
            // The list's marker: the frame as its glass reads it, copied whole.
            let (w, h) = (req.target.width(), req.target.height());
            let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let buf = req.device.create_buffer(&wgpu::BufferDescriptor { label: Some("lglass3-list-copy"), size: u64::from(row) * u64::from(h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            enc.copy_texture_to_buffer(req.target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            r.copy = Some((buf, row, (w, h)));
            return Some(enc.finish());
        }
        let (s, lay, b) = Self::moved(r, req)?;
        let frame = (req.target.width(), req.target.height());
        let rr = PanelGlass::read_rect(&s, r.p.scale, panel_glass::PANEL_FROST, glass::bend_reach(&r.p), Some(&b), frame).ok()??;
        let f = r.pg.frost(req.queue, &mut enc, req.target, rr, &s, r.p.scale, panel_glass::PANEL_FROST, glass::bend_reach(&r.p)).expect("frost");
        let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
        let lay2 = r.gr.encode_backdrop_given(req.queue, &mut enc, &v, t0, sz, valid, &s, [lay.canvas[0], lay.canvas[1]], &r.p, None).expect("glass");
        let band = r.fades.map_or(0, |f| f.2);
        let strip = |f: Option<[i32; 4]>, dst: [u32; 2], top: bool| -> Option<falcon_gpu::list_fade::Strip> {
            let f = f?;
            let (cx, cy) = (lay2.canvas[0] as i32 + f[0] - lay2.canvas_org[0], lay2.canvas[1] as i32 + f[1] - lay2.canvas_org[1]);
            (cx >= 0 && cy >= 0).then_some(falcon_gpu::list_fade::Strip { src: [cx as u32, cy as u32, f[2] as u32, f[3] as u32], dst, top })
        };
        let strips: Vec<falcon_gpu::list_fade::Strip> = strip(r.fade_r, [0, band * 256], false).into_iter().chain(strip(r.top_r, [0, (band + 4) * 256], true)).collect();
        if !strips.is_empty() {
            let canvas = r.gr.canvas_texture().clone();
            r.fade.encode_strips(req.queue, &mut enc, &canvas, &r.fade_tex, &strips).expect("fade");
        }
        let canvas = r.gr.canvas_texture().clone();
        r.pg.blocks(req.queue, &mut enc, &canvas, lay2.canvas, lay2.canvas_org, &s, &b, r.p.scale).expect("blocks");
        Some(enc.finish())
    }
}

impl ListRun {
    /// The panel's glass at the glass quality's step `step` (the app's own change, `GlassStep::apply`).
    pub(super) fn set_step(&mut self, step: super::glass_step::GlassStep) {
        step.apply(&mut self.p);
        self.gr.prepare(&self.p);
    }

    /// BeforeRendering: the panel's tile and slot (as `set_d_slots`), its blocks (as `big_blocks`), its fades; the list's
    /// slot at its own place on the canvas, and that place clear (`fill` None) or filled black or white.
    fn before(&mut self, gpu: &Gpu, ui: &MainWindow, fill: Option<u8>) {
        let s = self.p.scale;
        let g = glass_registry::report(ui, self.panel).rect;
        let radius = ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], 0);
        let slot = |lay: &glass::ShapeLayout, g: &falcon_ui::GlassRect| GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s,
            y: lay.canvas_org[1] as f32 / s,
            w: lay.canvas[2] as f32 / s,
            h: lay.canvas[3] as f32 / s,
            gen: 0,
        };
        glass_registry::set_slot(ui, self.panel, slot(&lay, &g));
        let bg = ui.global::<BigGlass>();
        let m = bg.get_blocks();
        let v = (self.view)(&bg);
        self.shape = Some((shape, lay));
        self.blocks = self.blocks_of.clone().filter_map(|i| m.row_data(i).filter(|b| b.w > 0.0).map(|b| [b.x * s, b.y * s, b.w * s, b.h * s])).collect();
        self.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        let dev = |r: falcon_ui::GlassRect| (r.w > 0.0).then(|| [(r.x * s).round() as i32, (r.y * s).round() as i32, (r.w * s).round() as i32, (r.h * s).round() as i32]);
        (self.fade_r, self.top_r) = match self.fades {
            Some((bottom, top, _)) => (dev(bottom(ui)), dev(top(ui))),
            None => (None, None),
        };
        // The list: its own place on the canvas, its exact rectangle.
        let lg = glass_registry::report(ui, self.list).rect;
        let (lw, lh) = ((lg.w * s).ceil() as i32, (lg.h * s).ceil() as i32);
        self.list_clip = [LIST_AT[0], LIST_AT[1], lw, lh];
        glass_registry::set_slot(ui, self.list, GlassSlot { on: lg.w > 0.0, fx: lg.x, fy: lg.y, fw: lg.w, fh: lg.h, clip_x: LIST_AT[0], clip_y: LIST_AT[1], clip_w: lw, clip_h: lh, x: lg.x, y: lg.y, w: lw as f32 / s, h: lh as f32 / s, gen: 0 });
        // The canvas cleared before the frame (it takes no copies: a pass clears it): clear for the backdrop pass, or
        // all-black or all-white for the mattes. The panel's tile is drawn over it in the frame.
        let c = fill.map_or(wgpu::Color::TRANSPARENT, |v| {
            let v = f64::from(v) / 255.0;
            wgpu::Color { r: v, g: v, b: v, a: 1.0 }
        });
        let view = self.gr.canvas_texture().create_view(&Default::default());
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lglass3-list-place"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(c), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        gpu.queue.submit([enc.finish()]);
        self.copy = None;
    }
}

/// One case's window: the rig at 100 %, the new glass with the big panels' look, `BigGlass`'s block slots made, a busy
/// bright generated photo on the stage.
fn list_rig(gpu: &Gpu, phys: (u32, u32)) -> Rig {
    let r = rig(gpu, 1.0, phys);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 292])));
    ui.set_motion_ui(false);
    ui.set_glass_on(true);
    ui.set_glass_big(true);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    ui.set_photo(busy_photo(phys.0, phys.1));
    r
}

/// The run for a list over its panel, its hook registered on the canvas both are drawn from.
fn list_run(gpu: &Gpu, r: &Rig, panel: GlassId, list: GlassId, blocks_of: std::ops::Range<usize>, view: fn(&BigGlass<'_>) -> falcon_ui::GlassRect, fades: Fades) -> Rc<RefCell<ListRun>> {
    list_run_at(gpu, r, panel, list, blocks_of, view, fades, 1.0)
}

/// [`list_run`] for a window at `scale` (GLASSEFF's sheet: Settings at 150 %).
#[expect(clippy::too_many_arguments, reason = "list_run's arguments and the scale")]
pub(super) fn list_run_at(gpu: &Gpu, r: &Rig, panel: GlassId, list: GlassId, blocks_of: std::ops::Range<usize>, view: fn(&BigGlass<'_>) -> falcon_ui::GlassRect, fades: Fades, scale: f32) -> Rc<RefCell<ListRun>> {
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 2048).expect("glass");
    gr.set_atlas_size(2048, 2048);
    let p = GlassParams { frost: glass::Frost::None, hover_look: glass::HoverLook::None, ..super::stage_look_a4::pills(scale) };
    gr.prepare(&p);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass3-fade"),
        size: wgpu::Extent3d { width: 2048, height: 2048, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let canvas = gr.canvas_texture().clone();
    glass_registry::set_canvas(&r.ui, Image::try_from(canvas.clone()).expect("canvas"));
    r.ui.set_glass_canvas_fade(Image::try_from(fade_tex.clone()).expect("fade"));
    let run = Rc::new(RefCell::new(ListRun {
        gr,
        pg,
        fade: falcon_gpu::list_fade::ListFade::new(&gpu.device),
        fade_tex,
        p,
        panel,
        list,
        blocks_of,
        view,
        fades,
        shape: None,
        blocks: vec![],
        clip: [0.0; 4],
        fade_r: None,
        top_r: None,
        list_clip: [-1; 4],
        copy: None,
    }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(ListHook(run.clone())));
    run
}

/// Settled frames with the list's place clear (`None`: the frame and the copy at the list's marker) or filled; the last
/// frame's pixels and the copy.
pub(super) fn list_frames(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<ListRun>>, fill: Option<u8>, mut each: impl FnMut()) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut px = Vec::new();
    let mut copy = None;
    for _ in 0..4 {
        each();
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        run.borrow_mut().before(gpu, &r.ui, fill);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
        copy = run.borrow_mut().copy.take().map(|(buf, row, (w, h))| {
            buf.slice(..).map_async(wgpu::MapMode::Read, |m| m.expect("map"));
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let v = buf.slice(..).get_mapped_range();
            (0..h).flat_map(|y| v[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect::<Vec<u8>>()
        });
    }
    (px, copy)
}

/// THE OWNER'S SHEET'S FRAMES OF THE THREE LISTS THAT WEAR THE MENUS' GLASS (`FALCON_LOOK_LGLASS3_LISTS=<folder>`), each open
/// over its panel at 100 % over a busy bright generated photo: Settings with its section list, the Review panel with its
/// jump list, the export sheet's editor with its font list. Each panel's glass is the app's own (`ListRun`, on the real
/// frame at full resolution); for the Python real glass, which draws each LIST's glass: `<case>-backdrop` (the frame as
/// the list's glass reads it, copied at its marker), `<case>-black` and `<case>-white` (the whole frame with the list's
/// place filled black or white: the list's contents follow exactly), `<case>-frame` (the whole frame, the list's place
/// clear) and `places.txt` (each list's rectangle and corner, app px = real px; each frame's size). It checks nothing.
/// `FALCON_LOOK_LISTS_REST` adds the case `review-rest` (the jump list with no entry held under the pointer).
pub fn lists(gpu: &Gpu, out: &std::path::Path) {
    std::fs::create_dir_all(out).expect("the folder");
    let mut places = String::new();
    let mut save = |name: &str, r: &Rig, run: &Rc<RefCell<ListRun>>, phys: (u32, u32), each: &mut dyn FnMut()| {
        let (frame, copy) = list_frames(gpu, r, run, None, &mut *each);
        let (black, _) = list_frames(gpu, r, run, Some(0), &mut *each);
        let (white, _) = list_frames(gpu, r, run, Some(255), &mut *each);
        for (k, px) in [("frame", &frame), ("backdrop", copy.as_ref().expect("the list's marker was reached")), ("black", &black), ("white", &white)] {
            assert_eq!(px.len(), (phys.0 * phys.1 * 4) as usize, "{name}-{k}: the whole frame at full resolution");
            std::fs::write(out.join(format!("{name}-{k}.rgba")), px).expect("a frame");
        }
        let (list, panel) = { let r2 = run.borrow(); (r2.list, r2.panel) };
        let l = glass_registry::report(&r.ui, list).rect;
        let p = glass_registry::report(&r.ui, panel).rect;
        let radius = r.ui.global::<Theme>().get_radius();
        places += &format!("{name} {} {} {} {} {} {} {radius} panel {} {} {} {}\n", phys.0, phys.1, l.x, l.y, l.w, l.h, p.x, p.y, p.w, p.h);
        println!("LGLASS3-LISTS {name}: the list at {:.1}, {:.1}, {:.1} x {:.1}; its panel at {:.1}, {:.1}, {:.1} x {:.1}", l.x, l.y, l.w, l.h, p.x, p.y, p.w, p.h);
    };
    // Settings with its section list (held open, as the app's debug opening does it: at its top).
    {
        let phys = (1200, 1000);
        let r = list_rig(gpu, phys);
        let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
        r.ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
        r.ui.set_settings_open(true);
        r.ui.set_dbg_jumplist(true);
        let run = list_run(gpu, &r, GlassId::Settings, GlassId::Sections, 0..64, |b| b.get_set_view(), Some((|w| w.get_glass_geo_setfade(), |w| w.get_glass_geo_settopfade(), 0)));
        r.ui.global::<BigGlass>().set_set(true);
        save("settings", &r, &run, phys, &mut || {});
        r.ui.hide().ok();
    }
    // The Review panel with its jump list (25 photos, the list held open on its last entry, as the Review lane opens it).
    {
        let phys = (1400, 900);
        let r = list_rig(gpu, phys);
        let ui = &r.ui;
        ui.set_count_all(25);
        ui.set_cur_idx(3);
        ui.set_film_visible(true);
        ui.set_sel_open(true);
        let mut feed = super::stage_look_review::Feed::new(ui, (0..25).map(|i| super::stage_look_review::item(i, 3)).collect());
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(900.0, 450.0) });
        let run = list_run(gpu, &r, GlassId::Review, GlassId::Jump, 64..72, |b| b.get_sel_view(), Some((|w| w.get_glass_geo_selfade(), |w| w.get_glass_geo_seltopfade(), 1)));
        ui.global::<BigGlass>().set_sel(true);
        for _ in 0..3 {
            feed.follow(ui);
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
        }
        let rows: Vec<SelTileRow> = (0..13).map(|k| SelTileRow { a: feed.items[2 * k].clone(), has_b: 2 * k + 1 < 25, b: feed.items.get(2 * k + 1).cloned().unwrap_or_default() }).collect();
        ui.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from((0..13).collect::<Vec<i32>>())));
        ui.set_review_jump_tiles(slint::ModelRc::new(slint::VecModel::from(rows)));
        ui.set_dbg_jump_entry(12);
        ui.set_dbg_jumplist(true);
        save("review", &r, &run, phys, &mut || feed.follow(&r.ui));
        // With `FALCON_LOOK_LISTS_REST` set, also `review-rest`: the list with no entry under the pointer, as it stands
        // while it fades in (the pointer rests beside the bar) and out (the pointer has left), for the fade's pictures.
        if std::env::var_os("FALCON_LOOK_LISTS_REST").is_some() {
            ui.set_dbg_jump_entry(-1);
            save("review-rest", &r, &run, phys, &mut || feed.follow(&r.ui));
        }
        r.ui.hide().ok();
    }
    // The export sheet's editor with its font list open.
    {
        let phys = (1200, 1000);
        let r = list_rig(gpu, phys);
        let ui = &r.ui;
        let fonts: Vec<falcon_ui::WmFontRow> = ["Inter", "Georgia", "Segoe UI", "Arial", "Courier New", "Times New Roman", "Verdana", "Tahoma", "Trebuchet MS", "Garamond", "Calibri", "Cambria"]
            .iter()
            .map(|n| falcon_ui::WmFontRow { name: (*n).into(), ..Default::default() })
            .collect();
        ui.set_wm_fonts(slint::ModelRc::new(slint::VecModel::from(fonts)));
        ui.set_export_mode(1);
        ui.set_wm_type(2);
        ui.set_export_open(true);
        ui.set_wm_font_open(true);
        let run = list_run(gpu, &r, GlassId::Export, GlassId::FontPicker, 216..280, |b| b.get_exp_view(), None);
        ui.global::<BigGlass>().set_exp(true);
        ui.global::<BigGlass>().set_font(true);
        save("font", &r, &run, phys, &mut || {});
        r.ui.hide().ok();
    }
    std::fs::write(out.join("places.txt"), places).expect("the places");
    backdrop::clear_backdrop_hook();
    println!("LGLASS3-LISTS: frames written to {}", out.display());
}

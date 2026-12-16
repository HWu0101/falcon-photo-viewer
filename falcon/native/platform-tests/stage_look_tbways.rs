//! The title bar's right part two ways (22 November 2026; Settings, DEVELOPER, "Title bar"), pictures for measuring
//! against round 2's sketches (`FALCON_LOOK_TBWAYS=<folder>`). The REAL main window drawn offscreen by the patched
//! renderer at 1200 x 800, the soft edge by the app's wiring (`EdgeRun`), and the title bar's pieces as ONE grouped glass
//! surface on the same hook as the tooltip's glass: the window's published list (`GlassRow.pieces`) planned as
//! `glass_backdrop::ShapeRow` plans it (one tile for the enclosing rectangle, each piece's hover, fade, text window and
//! resting tint; the corner pills' material, `stage_look_a4::pills`, with the bar's own four values, `bar_glass`, as
//! `ShapeRow::apply_title_bar` gives them), its slot set as `glass_trial` sets the row's. States: "Today", way A and way B; the photo view and the
//! Library; a bright picture under the bar, a dark one, and nothing under it; at rest, with the pointer on a folder's
//! name, and lit (Settings open, and in the photo view the grid on beside the filmstrip); 100 % and 150 %. Part D: the filmstrip and grid icons (lit and unlit) at 100, 125, 150, 175, 200 % in the new
//! glass. Then the frame time of each way, paired (the three ways in turn, frame after frame). Each frame is raw RGBA
//! (`<name>.rgba`) with `<name>.json` (device size, scale, and the rectangles of the pieces and the row's items, window
//! logical px); `tbways.py` crops and measures them. Generated pictures only; it checks nothing.

use super::stage_look_edge::{EdgeRun, TipGlass, TipTile};
use super::*;
use std::time::Instant;
use super::stage_look_edge::GroupTile;
use falcon_gpu::glass::{self, GlassShape, MeasureWindow, ShapeTint};
use falcon_ui::{GlassRow, TbCrumb, TbGlass, TbItem};
use crate::title_row::{self, Crumb};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;
use slint::Model;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Bg {
    Bright,
    Dark,
    None,
}

/// A name of the row. A folder shows its "›", but not the row's last folder (a camera's folder, no folder inside it).
fn item(text: &str, path: &str, active: bool, file: bool, first: bool, last: bool) -> TbItem {
    TbItem { kind: 0, text: text.into(), path: path.into(), active, file, first, last, room: 0.0, arrow: !file && !last }
}

/// The row of round 2's pictures, from the drive (the main session's P4): the photo view's "D: › Pictures › Coast walk ›
/// IMG_1017.JPG" ("Coast walk" active) and the Library's "D: › Photos › Shoots › 2026-10-24 Harbour › EOS R5 II ›
/// 100CANON" ("2026-10-24 Harbour" active, the sketch's middle case).
fn row(library: bool) -> Vec<TbItem> {
    if library {
        // At this window the whole row is wider than the room the bar gives the piece (round 1 saw it), so the rule (P3,
        // `title_row::items`, 4 px to spare) drops the oldest names: the drive, "Photos" and "Shoots" go and a "…" stands
        // first (the measured widths: tbways.py prints the row's width against the piece's).
        let n = ["2026-10-24 Harbour", "EOS R5 II", "100CANON"];
        let mut v = vec![TbItem { kind: 1, text: "…".into(), path: "".into(), active: false, file: false, first: true, last: false, room: 0.0, arrow: false }];
        v.extend(n.iter().enumerate().map(|(i, t)| item(t, &format!("D:/Photos/Shoots/{t}"), i == 0, false, false, i == n.len() - 1)));
        v
    } else {
        vec![
            item("D:", "D:\\", false, false, true, false),
            item("Pictures", "D:\\Pictures", false, false, false, false),
            item("Coast walk", "D:\\Pictures\\Coast walk", true, false, false, false),
            item("IMG_1017.JPG", "D:\\Pictures\\Coast walk\\IMG_1017.JPG", false, true, false, true),
        ]
    }
}

pub(super) struct Lane {
    pub(super) edge: EdgeRun,
    scale: f32,
    /// The glass quality's step the bar's glass is drawn at (`glass_step`; Full unless a lane sets it).
    pub(super) step: Cell<super::glass_step::GlassStep>,
    /// The new glass (the soft edge's run before and after each frame, which sets the window's look to the new glass);
    /// false: legacy blur, drawn with no soft edge and the window's look kept at legacy blur ([`Lane::legacy`]).
    glass: bool,
}

impl Lane {
    pub(super) fn new(gpu: &Gpu, r: &Rig, scale: f32) -> Lane {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let tip = TipGlass::new(&gpu.device, r.target.format(), &super::stage_look_a4::pills(scale), false);
        glass_registry::set_canvas(&r.ui, Image::try_from(tip.renderer.canvas_texture().clone()).expect("the canvas as an image"));
        *edge.tip.borrow_mut() = Some(tip);
        edge.attach(&r.ui);
        edge.register();
        Lane { edge, scale, glass: true, step: Cell::new(super::glass_step::GlassStep::Full) }
    }

    /// A lane for legacy blur: the window's look is set to legacy blur before each frame, and the soft edge (the new
    /// glass's alone) is not run.
    pub(super) fn legacy(gpu: &Gpu, r: &Rig, scale: f32) -> Lane {
        Lane { glass: false, ..Lane::new(gpu, r, scale) }
    }

    /// Before a frame: the soft edge's run on the new glass, or legacy blur's look.
    fn before(&self, ui: &MainWindow) {
        if self.glass {
            self.edge.before(ui, true);
        } else {
            ui.set_glass_on(false);
            ui.set_stage_under_on(false);
        }
    }

    /// After a frame (the new glass only).
    fn after(&self) {
        if self.glass {
            self.edge.after();
        }
    }

    /// Before a frame of a lane that runs the soft edge itself (on or off, `edge_on`): the edge's run on the new glass,
    /// which sets the window's look to the new glass; legacy blur's look on a legacy lane ([`Lane::legacy`]).
    pub(super) fn before_edge(&self, ui: &MainWindow, edge_on: bool) {
        if self.glass {
            self.edge.before(ui, edge_on);
        } else {
            self.before(ui);
        }
    }

    /// After a frame of [`Lane::before_edge`].
    pub(super) fn after_edge(&self) {
        self.after();
    }

    /// The bar's grouped glass for the list the window has published, and the row's slot ([`plan_row`]).
    fn plan(&self, ui: &MainWindow) -> u32 {
        plan_row(ui, self.scale, &self.edge.tip, self.step.get())
    }

    /// From now on the bar's glass is planned in the window's hook before rendering, as the app plans it
    /// (`glass_trial::frame_backdrop`, from the BeforeRendering notifier): after the frame's start has made the new
    /// elements, whose pieces publish the list again (a new revision), so the glass is armed for the list the frame
    /// draws. Planned before the frame instead, a frame that makes new elements (a photo step: the row's items are made
    /// anew) is armed for the old revision and drawn without its glass, which the app never draws.
    pub(super) fn plan_in_hook(&self, ui: &MainWindow) {
        let (w, s, tip, step) = (ui.as_weak(), self.scale, self.edge.tip.clone(), self.step.get());
        ui.window()
            .set_rendering_notifier(move |state, _| {
                if matches!(state, slint::RenderingState::BeforeRendering) {
                    if let Some(ui) = w.upgrade() {
                        plan_row(&ui, s, &tip, step);
                    }
                }
            })
            .expect("the lane's window has no other rendering notifier");
    }

    /// One frame `ms` after the last (the production timer's step), the glass planned in the window's hook before
    /// rendering ([`Lane::plan_in_hook`], which the lane that steps registers first).
    pub(super) fn step(&self, gpu: &Gpu, r: &Rig, ms: u64) -> Vec<u8> {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(ms)));
        slint::platform::update_timers_and_animations();
        self.before(&r.ui);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        self.after();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = self.edge.edge.borrow_mut().collect(true);
        read_rgba(gpu, &r.target)
    }

    /// Five frames, the clock a minute on each (every animation ends), the pieces planned before each; the last one.
    pub(super) fn draw(&self, gpu: &Gpu, r: &Rig) -> Vec<u8> {
        let mut frame = Vec::new();
        for _ in 0..5 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            self.plan(&r.ui);
            self.before(&r.ui);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            self.after();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let _ = self.edge.edge.borrow_mut().collect(true);
            frame = read_rgba(gpu, &r.target);
        }
        frame
    }
}

/// The bar's grouped glass for the list the window has published, and the row's slot (as the app plans them:
/// `ShapeRow::from_pieces`, one tile, `ShapeRow::apply_title_bar`), at scale `s` and the glass quality's step `step` (the
/// pills' material as `glass_trial::params_for` gives it at that step). Returns the glass render passes of the tile (0: none).
fn plan_row(ui: &MainWindow, s: f32, tip: &RefCell<Option<TipGlass>>, step: super::glass_step::GlassStep) -> u32 {
    let row = ui.global::<GlassRow>();
    let list: Vec<falcon_ui::GlassPiece> =
        row.get_pieces().iter().filter(|p| p.rect.w > 0.0 && p.rect.h > 0.0 && p.fade > 0.0).collect();
    let mut group = None;
    let mut slot = falcon_ui::GlassSlot::default();
    if !list.is_empty() && list.len() <= glass::MAX_SHAPES {
        let (mut l, mut t, mut rr, mut b) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for p in &list {
            l = l.min(p.rect.x);
            t = t.min(p.rect.y);
            rr = rr.max(p.rect.x + p.rect.w);
            b = b.max(p.rect.y + p.rect.h);
        }
        let shape = GlassShape { x: l * s, y: t * s, w: (rr - l) * s, h: (b - t) * s, radius: 0.0 };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], super::stage_look_a4::rows(s));
        let mut params = super::stage_look_a4::pills(s);
        step.apply(&mut params);
        params.hover = [0.0; glass::MAX_SHAPES];
        // Every piece the pills' thin rim, as `ShapeRow::apply` gives each shape (`pills` gives it to shape 0 only).
        let rim = params.rims[0];
        let mut pieces = [shape; glass::MAX_SHAPES];
        for (i, p) in list.iter().enumerate() {
            params.rims[i] = rim;
            params.hover[i] = p.hover.clamp(0.0, 1.0);
            params.fade[i] = p.fade.clamp(0.0, 1.0);
            if p.measure_width > 0.0 && p.measure_height > 0.0 {
                params.windows[i] = Some(MeasureWindow { width: p.measure_width, height: p.measure_height, center_y: p.measure_center_y });
            }
            if p.tint.alpha() != 0 {
                params.tints[i] = Some(ShapeTint {
                    rgb: [p.tint.red(), p.tint.green(), p.tint.blue()].map(|v| f32::from(v) / 255.0),
                    amount: f32::from(p.tint.alpha()) / 255.0,
                });
            }
            pieces[i] = GlassShape { x: p.rect.x * s, y: p.rect.y * s, w: p.rect.w * s, h: p.rect.h * s, radius: p.radius * s };
        }
        super::bar_glass::quiet(&mut params, list.len());
        group = Some(GroupTile { tile: TipTile { shape, canvas: lay.canvas, org: lay.canvas_org, params }, pieces, n: list.len() });
        slot = falcon_ui::GlassSlot {
            on: true, fx: l, fy: t, fw: rr - l, fh: b - t,
            clip_x: lay.canvas[0] as i32, clip_y: lay.canvas[1] as i32, clip_w: lay.canvas[2] as i32, clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s, y: lay.canvas_org[1] as f32 / s, w: lay.canvas[2] as f32 / s, h: lay.canvas[3] as f32 / s,
            gen: row.get_revision(),
        };
    }
    if row.get_slot() != slot {
        row.set_slot(slot);
    }
    let passes = group.map_or(0, |g| g.tile.params.passes() * g.tile.params.repeat);
    if let Some(t) = tip.borrow_mut().as_mut() {
        if let Some(g) = &group {
            t.renderer.prepare(&g.tile.params);
        }
        t.group = group;
    }
    passes
}

pub(super) fn setup(gpu: &Gpu, scale: f32, library: bool, bg: Bg) -> Rig {
    setup_at(gpu, scale, ((1200.0 * scale) as u32, (800.0 * scale) as u32), library, bg)
}

/// [`setup`] in a window of `phys` real pixels.
pub(super) fn setup_at(gpu: &Gpu, scale: f32, phys: (u32, u32), library: bool, bg: Bg) -> Rig {
    let r = rig(gpu, scale, phys);
    let ui = &r.ui;
    ui.set_glass_on(true);
    ui.set_stage_under_on(true);
    ui.set_library_view(library);
    let tb = ui.global::<TbGlass>();
    // One piece a slot, as the window makes them (`glass_trial::TB_SLOTS`: slot 8 is Back and Forward).
    tb.set_pieces(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::TbPiece::default(); 9])));
    let pic = match bg {
        Bg::Bright => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white),
        Bg::Dark => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::dusk),
        Bg::None => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white),
    };
    ui.set_photo(pic);
    // A picture under the bar: zoomed 1.6 (round 1's way); nothing under it: at fit (the picture starts at the bar's lower
    // edge) in the photo view, the window's ground in the Library.
    ui.set_img_aspect(1.5);
    ui.set_zoom(if bg == Bg::None { 1.0 } else { 1.6 });
    ui.set_pan_x(0.0);
    ui.set_pan_y(0.0);
    ui.set_film_visible(true);
    ui.set_grid_open(false);
    if library {
        ui.set_hud_pos("412/864".into());
        ui.set_hud_pos_widest_a("888/888".into());
        ui.set_hud_pos_widest_b("000/000".into());
        ui.set_count_picks(76);
        ui.set_count_rejects(93);
    } else {
        ui.set_hud_pos("17/240".into());
        ui.set_hud_pos_widest_a("88/888".into());
        ui.set_hud_pos_widest_b("00/000".into());
        ui.set_count_picks(12);
        ui.set_count_rejects(4);
    }
    let rw = row(library);
    let crumbs: Vec<TbCrumb> = rw.iter().map(|i| TbCrumb { text: i.text.clone(), path: i.path.clone(), file: i.file, ta: "".into(), tb: "".into() }).collect();
    ui.set_tb_crumbs(slint::ModelRc::new(slint::VecModel::from(crumbs)));
    ui.set_tb_row(slint::ModelRc::new(slint::VecModel::from(rw)));
    ui.set_tb_row_active(true);
    ui.set_path_text(if library { "D:\\…\\EOS R5 II\\100CANON\\IMG_1017.JPG".into() } else { "D:\\Pictures\\Coast walk\\IMG_1017.JPG".into() });
    r
}

fn rects(ui: &MainWindow, ty: &str) -> Vec<[f32; 4]> {
    E::find_by_element_type_name(ui, ty)
        .map(|e| {
            let (p, s) = (e.absolute_position(), e.size());
            [p.x, p.y, s.width, s.height]
        })
        .filter(|r| r[3] > 0.0)
        .collect()
}

fn write(folder: &Path, name: &str, px: &[u8], r: &Rig, scale: f32) {
    std::fs::write(folder.join(format!("{name}.rgba")), px).expect("a frame");
    let ui = &r.ui;
    let tb = ui.global::<TbGlass>();
    let pieces: Vec<String> = (0..tb.get_pieces().row_count())
        .filter(|i| tb.get_live() & (1 << i) != 0)
        .filter_map(|i| tb.get_pieces().row_data(i).map(|p| (i, p)))
        .filter(|(_, p)| p.w > 0.0)
        .map(|(i, p)| format!("[{i},{},{},{},{}]", p.x, p.y, p.w, p.h))
        .collect();
    let list = |ty: &str| rects(ui, ty).iter().map(|r| format!("[{},{},{},{}]", r[0], r[1], r[2], r[3])).collect::<Vec<_>>().join(",");
    let size = r.target.size();
    let json = format!(
        "{{\"w\":{},\"h\":{},\"scale\":{scale},\"pieces\":[{}],\"items\":[{}],\"chips\":[{}],\"hud\":[{}],\"switch\":[{}],\"film\":[{}],\"grid\":[{}],\"icons\":[{}],\"nav\":[{}]}}",
        size.width, size.height, pieces.join(","), list("TbRowItem"), list("SectionChip"), list("HudChip"), list("ViewSwitch"),
        list("FilmViewGlyph"), list("GridViewGlyph"), list("EdgePillBottom"), list("NavPair")
    );
    std::fs::write(folder.join(format!("{name}.json")), json).expect("its rectangles");
}

/// Moves the pointer to `(x, y)` (window logical px) and lets the hovers settle.
fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the folder");
    let mut n = 0;
    for scale in [1.0f32, 1.5] {
        for library in [false, true] {
            for bg in [Bg::Bright, Bg::Dark, Bg::None] {
                // The Library has no picture under the bar in this lane (its roll is drawn by its own pass): its bright and
                // dark cases are the photo view's.
                if library && bg != Bg::None {
                    continue;
                }
                for way in [0, 1, 2] {
                    // 0 at rest, 1 the pointer on a folder's name, 2 lit: Settings open and, in the photo view, the grid on
                    // beside the filmstrip.
                    for state in 0..3 {
                        let hover = state == 1;
                        if hover && way == 0 {
                            continue;
                        }
                        let r = setup(gpu, scale, library, bg);
                        let lane = Lane::new(gpu, &r, scale);
                        r.ui.set_title_bar_way(way);
                        if state == 2 {
                            r.ui.set_welcome_open(false);
                            r.ui.set_settings_open(true);
                            r.ui.set_grid_open(!library);
                        }
                        point(&r, 600.0, 400.0);
                        let _ = lane.draw(gpu, &r);
                        if hover {
                            // the pointer on the first folder's name after the first item that is not the active one
                            // (the photo view's "Pictures", the Library's "EOS R5 II"), 3 px in from its end
                            let mut items = rects(&r.ui, "TbRowItem");
                            items.retain(|i| i[1] < 44.0);
                            items.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
                            let shown = r.ui.get_tb_row();
                            let k = (1..shown.row_count()).find(|&k| shown.row_data(k).is_some_and(|it| it.kind == 0 && !it.active));
                            if let Some(i) = k.and_then(|k| items.get(k)) {
                                point(&r, i[0] + i[2] - 3.0, i[1] + i[3] / 2.0);
                            }
                        }
                        let px = lane.draw(gpu, &r);
                        let name = format!(
                            "{}-{}-{}-{}{}",
                            if scale > 1.0 { "150" } else { "100" },
                            if library { "lib" } else { "photo" },
                            match bg { Bg::Bright => "bright", Bg::Dark => "dark", Bg::None => "none" },
                            ["today", "a", "b"][way as usize],
                            ["", "-hover", "-lit"][state]
                        );
                        write(folder, &name, &px, &r, scale);
                        n += 1;
                        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
                    }
                }
            }
        }
    }
    // Part D: the view icons in the new glass at every scale, the filmstrip lit and the grid lit in turn.
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        for lit_grid in [false, true] {
            let r = setup(gpu, scale, false, Bg::None);
            let lane = Lane::new(gpu, &r, scale);
            r.ui.set_title_bar_way(0);
            point(&r, 600.0, 400.0);
            let _ = lane.draw(gpu, &r);
            r.ui.set_film_visible(!lit_grid);
            r.ui.set_grid_open(lit_grid);
            let px = lane.draw(gpu, &r);
            let name = format!("icons-{}-{}", (scale * 100.0).round(), if lit_grid { "grid" } else { "film" });
            write(folder, &name, &px, &r, scale);
            n += 1;
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        }
    }
    // The developer row's three words in a rendered Settings panel (job 2, part 2): a window tall enough for the whole
    // Settings list (nothing in it can be looked up in this renderer's tree, so the card is found in the picture,
    // `seg-<scale>.rgba`, with the panel's rectangle in `seg-<scale>.json`).
    for scale in [1.0f32, 1.5] {
        let r = rig(gpu, scale, ((1200.0 * scale) as u32, (4800.0 * scale) as u32));
        let lane = Lane::new(gpu, &r, scale);
        r.ui.set_glass_on(true);
        r.ui.set_stage_under_on(true);
        r.ui.set_welcome_open(false);
        r.ui.set_settings_open(true);
        point(&r, 900.0, 400.0);
        let _ = lane.draw(gpu, &r);
        let px = lane.draw(gpu, &r);
        let name = format!("seg-{}", (scale * 100.0).round());
        std::fs::write(folder.join(format!("{name}.rgba")), &px).expect("a frame");
        let size = r.target.size();
        let g = glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect;
        std::fs::write(
            folder.join(format!("{name}.json")),
            format!("{{\"w\":{},\"h\":{},\"scale\":{scale},\"panel\":[{},{},{},{}]}}", size.width, size.height, g.x, g.y, g.w, g.h),
        )
        .expect("its rectangle");
        n += 1;
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    }
    println!("stage_look: the title bar's ways, {n} frames written");
    // The frame time of each way, paired: the three ways in turn, 30 frames each, the pointer still; the time from the
    // start of a frame's render to the graphics card's end of it (the device polled to idle), and the markers encoded.
    for library in [false, true] {
        let r = setup(gpu, 1.5, library, if library { Bg::None } else { Bg::Bright });
        let lane = Lane::new(gpu, &r, 1.5);
        let mut times: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut markers = [0usize; 3];
        let mut passes = [0u32; 3];
        for k in 0..90 {
            let way = k % 3;
            r.ui.set_title_bar_way(way);
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            // settle the way's mount (a frame) before the timed one
            lane.plan(&r.ui);
            lane.edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            lane.edge.after();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let _ = lane.edge.edge.borrow_mut().collect(true);
            passes[way as usize] = lane.plan(&r.ui);
            let t0 = Instant::now();
            lane.edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            lane.edge.after();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            times[way as usize].push(t0.elapsed().as_secs_f64() * 1e3);
            markers[way as usize] = lane.edge.stats.borrow().iter().filter(|m| m.encoded).count();
            let _ = lane.edge.edge.borrow_mut().collect(true);
        }
        for (w, t) in times.iter_mut().enumerate() {
            t.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "stage_look: TBWAYS-TIME {} {}: median {:.3} ms, p90 {:.3} ms over {} frames; {} markers encoded; the bar's grouped glass {} render passes (one single-shape piece: {})",
                if library { "library" } else { "photo" },
                ["today", "a", "b"][w],
                t[t.len() / 2],
                t[t.len() * 9 / 10],
                t.len(),
                markers[w],
                passes[w],
                super::stage_look_a4::pills(1.5).passes() * super::stage_look_a4::pills(1.5).repeat
            );
        }
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    }
}

/// BACK AND FORWARD FOR THE OWNER'S SHEET (`FALCON_LOOK_TBNAV=<folder>`, 2 December 2026): the title bar at 100 % with
/// the control first in its row, in the new glass ("Glass pills", the default) and in legacy blur, in the photo view
/// (a dark photo under the bar) and the Library: at the start (both halves dimmed), with Back usable and Forward dimmed
/// at rest and with the pointer on Back (its tooltip), and both usable; then the 960 px window (half of a 1080p screen
/// at 100 %, the owner's smallest) with Back usable. Frames and rectangles as [`run`] writes them (`nav` is the control's
/// rectangle). Generated pictures only; it checks nothing.
pub fn nav(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the folder");
    let mut n = 0;
    for glass in [true, false] {
        for library in [false, true] {
            for (state, width) in [("start", 1200u32), ("rest", 1200), ("hover", 1200), ("both", 1200), ("rest", 960)] {
                let bg = if library { Bg::None } else { Bg::Dark };
                let r = setup_at(gpu, 1.0, (width, 800), library, bg);
                r.ui.set_glass_on(glass);
                r.ui.set_stage_under_on(glass);
                r.ui.set_title_bar_way(1);
                r.ui.set_nav_back_on(state != "start");
                r.ui.set_nav_forward_on(state == "both");
                r.ui.set_nav_back_label("2026-10-24 Harbour".into());
                r.ui.set_nav_forward_label("Coast walk".into());
                // The row as the app decides it (`title_row`, in the app's order: the names published, then the tick's
                // decision before each frame), so the 960 px frames show what that window really shows.
                title_row::set_crumbs(&r.ui, &deep("IMG_1017.JPG"));
                let lib = library.then(|| (Path::new("D:\\Photos\\Shoots"), Path::new("D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON")));
                let lane = if glass { Lane::new(gpu, &r, 1.0) } else { Lane::legacy(gpu, &r, 1.0) };
                point(&r, 600.0, 400.0);
                for _ in 0..30 {
                    title_row::tick(&r.ui, lib.map(|l| l.0), lib.map(|l| l.1));
                    let _ = lane.step(gpu, &r, 16);
                }
                let _ = lane.draw(gpu, &r);
                if state == "hover" {
                    if let Some(b) = rects(&r.ui, "NavPair").first() {
                        point(&r, b[0] + b[2] / 4.0, b[1] + b[3] / 2.0);
                        // the tooltip's delay
                        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
                        slint::platform::update_timers_and_animations();
                    }
                }
                let _ = lane.draw(gpu, &r);
                let px = lane.draw(gpu, &r);
                let name = format!("nav-{}-{}-{}-{width}", if glass { "glass" } else { "legacy" }, if library { "lib" } else { "photo" }, state);
                write(folder, &name, &px, &r, 1.0);
                n += 1;
                i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            }
        }
    }
    println!("stage_look: Back and Forward, {n} frames written");
}

/// THE THREE NUMBERS AT A NARROW WINDOW, FOR THE OWNER'S SHEET (`FALCON_LOOK_TBNUMS=<folder>`, 6 December 2026): the title
/// bar in the photo view (a dark photo under the bar, Back usable), the deep path, in the new glass ("Glass pills", the
/// default) and in legacy blur. Frames at 100 %: the 960 px window (half of a 1080p screen, the owner's smallest) with a
/// folder's ordinary numbers ("17/240", 12 picks, 4 rejects), and five-digit numbers ("10234/12000", 10421 picks, 11873
/// rejects) at the narrowest window at which this build shows the three numbers, or at the widths
/// `FALCON_LOOK_TBNUMS_W=<glass>,<legacy>` names (so a build before a change draws the width a build after it found).
/// And the table: at 100 % and 150 %, with the ordinary and with the five-digit numbers, the narrowest window (in real
/// pixels, found by halving) at which this build shows the numbers: they leave below it and come back at it
/// (`TBNUMS-WIDTH` lines). `FALCON_LOOK_TBNUMS_LOOK=glass` or `legacy` draws that look alone (the build before the change
/// hit a re-entrant borrow inside Slint's text layout when the legacy look followed the glass one in one process).
/// THE COUNTER STAYS LONGER (the owner, 6 December 2026, message 871): the table also has the narrowest window at which
/// the photo counter shows (`TBNUMS-COUNTER` lines; the picks and the rejects leave first), and four more frames with the
/// ordinary numbers show the order as the window narrows (`tbnums-<look>-s<k>-<width>`, `TBNUMS-STATE` lines with what
/// each shows): s3 the narrowest window with all three numbers, s2 one real pixel narrower (the counter alone), s1 the
/// narrowest with the counter, s0 one narrower (the counter gone). `FALCON_LOOK_TBNUMS_STATES=<s3>,<s2>,<s1>,<s0>` names
/// those widths (so a build before a change draws the widths a build after it found; one look a process).
/// In the new glass, three more frames show a long open folder's name beside the counter (the owner's message 874 of the
/// same day, "A with the fault corrected"): whole, cut short, in the "…" (`tbnums-glass-long-<state>-<width>`,
/// `TBNUMS-LONG` lines), and seven with no number left (the owner's message 876, "B"): from the narrowest window at which
/// the photo's name keeps its pattern's room, one real pixel at a time (`tbnums-glass-name-<width>`, `TBNUMS-NAME` lines).
/// Frames and rectangles as [`run`] writes them. Generated pictures only; it checks nothing.
pub fn nums(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the folder");
    let given: Vec<u32> = std::env::var("FALCON_LOOK_TBNUMS_W")
        .ok()
        .map(|s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect())
        .unwrap_or_default();
    let states: Vec<u32> = std::env::var("FALCON_LOOK_TBNUMS_STATES")
        .ok()
        .map(|s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect())
        .unwrap_or_default();
    // One window `width` real pixels wide at `scale`, its state as the app sets it, settled; the frame and how many of
    // the three numbers are shown. `long`: the photo of [`long_folder`] in place of the deep path's.
    let frame = |glass: bool, scale: f32, width: u32, five: bool, long: bool| -> (Rig, Vec<u8>, usize) {
        let r = setup_at(gpu, scale, (width, (800.0 * scale) as u32), false, Bg::Dark);
        r.ui.set_glass_on(glass);
        r.ui.set_stage_under_on(glass);
        r.ui.set_title_bar_way(1);
        r.ui.set_nav_back_on(true);
        r.ui.set_nav_back_label("2026-10-24 Harbour".into());
        if five {
            r.ui.set_count_all(12000);
            r.ui.set_hud_pos("10234/12000".into());
            r.ui.set_hud_pos_widest_a("88888/88888".into());
            r.ui.set_hud_pos_widest_b("00000/00000".into());
            r.ui.set_count_picks(10421);
            r.ui.set_count_rejects(11873);
        }
        // The one-line path's three tiers as the app composes them (`support::hud_path_tiers`), and the row's names.
        if long {
            r.ui.set_path_text("D:\\…\\Shoots\\2026-05-12 Coast walk\\IMG_1017.JPG".into());
            r.ui.set_path_mid("…\\IMG_1017.JPG".into());
            r.ui.set_path_dir("D:\\…\\Shoots\\2026-05-12 Coast walk".into());
            title_row::set_crumbs(&r.ui, &long_folder());
        } else {
            r.ui.set_path_text("D:\\…\\EOS R5 II\\100CANON\\IMG_1017.JPG".into());
            r.ui.set_path_mid("…\\IMG_1017.JPG".into());
            r.ui.set_path_dir("D:\\…\\EOS R5 II\\100CANON".into());
            title_row::set_crumbs(&r.ui, &deep("IMG_1017.JPG"));
        }
        let lane = if glass { Lane::new(gpu, &r, scale) } else { Lane::legacy(gpu, &r, scale) };
        point(&r, 600.0, 400.0);
        // The one-line path's words read OUTSIDE a draw before each frame: in the build before this change, drawing them
        // first evaluated the tier choice, which measured the middle and folder tiers inside the text drawer's own borrow
        // (Slint's `sharedparley::text_size`) and panicked; read here, the measure is settled before the draw.
        let words = |r: &Rig| {
            let _ = E::find_by_element_id(&r.ui, "MainToolbar::pathtxt").filter_map(|e| e.accessible_label()).count();
        };
        for _ in 0..30 {
            title_row::tick(&r.ui, None, None);
            words(&r);
            let _ = lane.step(gpu, &r, 16);
        }
        words(&r);
        let _ = lane.draw(gpu, &r);
        words(&r);
        let px = lane.draw(gpu, &r);
        let shown = rects(&r.ui, "HudChip").len();
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        (r, px, shown)
    };
    // The narrowest window (real pixels) that shows at least `need` of the numbers (3: all three; 1: the counter): they
    // show at `hi` and not at `lo`.
    let narrowest = |glass: bool, scale: f32, five: bool, need: usize| -> u32 {
        let (mut lo, mut hi) = ((600.0 * scale) as u32, (2000.0 * scale) as u32);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if frame(glass, scale, mid, five, false).2 >= need { hi = mid } else { lo = mid }
        }
        hi
    };
    // What a frame shows, in words: how many numbers, the row's names (generated), the one-line path's words.
    let say = |r: &Rig| -> String {
        let row: Vec<String> = r.ui.get_tb_row().iter().map(|i| i.text.to_string()).collect();
        let words = E::find_by_element_id(&r.ui, "MainToolbar::pathtxt").filter_map(|e| e.accessible_label()).map(|s| s.to_string()).next();
        format!("numbers {}, row {row:?}, words {words:?}", rects(&r.ui, "HudChip").len())
    };
    // `FALCON_LOOK_TBNUMS_LOOK=glass` or `=legacy`: that look alone (one look a process).
    let only = std::env::var("FALCON_LOOK_TBNUMS_LOOK").ok();
    let mut n = 0;
    for (k, glass) in [true, false].into_iter().enumerate() {
        let look = if glass { "glass" } else { "legacy" };
        if only.as_deref().is_some_and(|o| o != look) {
            continue;
        }
        let (r, px, _) = frame(glass, 1.0, 960, false, false);
        write(folder, &format!("tbnums-{look}-960"), &px, &r, 1.0);
        n += 1;
        let mut found = [[0u32; 2]; 2];
        let mut counter = [[0u32; 2]; 2];
        for (si, scale) in [1.0f32, 1.5].into_iter().enumerate() {
            for (fi, five) in [false, true].into_iter().enumerate() {
                found[si][fi] = narrowest(glass, scale, five, 3);
                println!(
                    "stage_look: TBNUMS-WIDTH {look} {}% {} numbers: shown from a window of {} real px",
                    (scale * 100.0).round(),
                    if five { "five-digit" } else { "ordinary" },
                    found[si][fi]
                );
                counter[si][fi] = narrowest(glass, scale, five, 1);
                println!(
                    "stage_look: TBNUMS-COUNTER {look} {}% {} numbers: the counter shown from a window of {} real px",
                    (scale * 100.0).round(),
                    if five { "five-digit" } else { "ordinary" },
                    counter[si][fi]
                );
            }
        }
        // The order as the window narrows, with the ordinary numbers at 100 %.
        let at = if states.len() == 4 {
            [states[0], states[1], states[2], states[3]]
        } else {
            [found[0][0], found[0][0] - 1, counter[0][0], counter[0][0] - 1]
        };
        println!("stage_look: TBNUMS-STATES {look} {},{},{},{}", at[0], at[1], at[2], at[3]);
        for (s, w) in [3, 2, 1, 0].into_iter().zip(at) {
            let (r, px, _) = frame(glass, 1.0, w, false, false);
            println!("stage_look: TBNUMS-STATE {look} s{s} {w} px: {}", say(&r));
            write(folder, &format!("tbnums-{look}-s{s}-{w}"), &px, &r, 1.0);
            n += 1;
        }
        let width = given.get(k).copied().unwrap_or(found[0][1]);
        let (r, px, shown) = frame(glass, 1.0, width, true, false);
        println!("stage_look: TBNUMS {look}: five-digit numbers drawn at {width} px, {}", if shown == 3 { "shown" } else { "not shown" });
        write(folder, &format!("tbnums-{look}-five-{width}"), &px, &r, 1.0);
        n += 1;
        // A LONG OPEN FOLDER'S NAME BESIDE THE COUNTER (the owner, 6 December 2026, message 874: "A with the fault
        // corrected"), the new glass at 100 %: the photo of `long_folder`, whose open folder's name is longer than the
        // photo's. Three frames with the counter alone: the folder's name whole (the narrowest such window), cut short
        // (half way through the windows where it is cut), and in the "…" (the narrowest window with the counter).
        // `tbnums-glass-long-<whole|cut|gone>-<width>`, `TBNUMS-LONG` lines.
        // WITH NO NUMBER LEFT THE PHOTO'S NAME STAYS WHOLE (the owner, 6 December 2026, message 876: "B"), the new glass
        // at 100 %, the deep path: the narrowest window at which the photo's name keeps its pattern's room (as at the
        // 960 px window), and that window and the six narrower ones (`tbnums-glass-name-<width>`, `TBNUMS-NAME` lines
        // with the name's room): the name's drawn letters are a little narrower than its measured width, so where it is
        // first drawn cut is read from the frames.
        if glass {
            let file_room = |r: &Rig| r.ui.get_tb_row().iter().last().filter(|i| i.file).map_or(0.0, |i| i.room);
            let pattern = file_room(&frame(true, 1.0, 960, false, false).0);
            let (mut lo, mut hi) = (500u32, 960u32);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if file_room(&frame(true, 1.0, mid, false, false).0) >= pattern - 0.01 { hi = mid } else { lo = mid }
            }
            println!("stage_look: TBNUMS-NAME glass: the photo's name keeps its pattern's room ({pattern} px) from {hi} px");
            for w in (hi - 6..=hi).rev() {
                let (r, px, _) = frame(true, 1.0, w, false, false);
                println!("stage_look: TBNUMS-NAME glass {w} px: {}, the name's room {}", say(&r), file_room(&r));
                write(folder, &format!("tbnums-glass-name-{w}"), &px, &r, 1.0);
                n += 1;
            }
        }
        if glass {
            // The open folder's state in a frame: 2 whole, 1 cut, 0 in the "…".
            let folder_state = |r: &Rig| -> u8 {
                match r.ui.get_tb_row().iter().find(|i| i.active) {
                    Some(a) if a.room == 0.0 => 2,
                    Some(_) => 1,
                    None => 0,
                }
            };
            // The narrowest window at which `keep` holds (it holds at every wider window).
            let narrowest_long = |keep: &dyn Fn(&Rig, usize) -> bool| -> u32 {
                let (mut lo, mut hi) = (600u32, 2000u32);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    let (r, _, shown) = frame(true, 1.0, mid, false, true);
                    if keep(&r, shown) { hi = mid } else { lo = mid }
                }
                hi
            };
            // (Below the counter's last width the folder comes back into the row, which then has the counter's room too:
            // so "shown" is asked with the counter in the bar.)
            let whole_from = narrowest_long(&|r, _| folder_state(r) == 2);
            let cut_from = narrowest_long(&|r, shown| shown >= 1 && folder_state(r) >= 1);
            let counter_from = narrowest_long(&|_, shown| shown >= 1);
            println!("stage_look: TBNUMS-LONG glass: the folder's name whole from {whole_from} px, shown from {cut_from} px, the counter from {counter_from} px");
            for (what, w) in [("whole", whole_from), ("cut", (cut_from + whole_from - 1) / 2), ("gone", counter_from)] {
                let (r, px, _) = frame(true, 1.0, w, false, true);
                println!("stage_look: TBNUMS-LONG glass {what} {w} px: {}", say(&r));
                write(folder, &format!("tbnums-glass-long-{what}-{w}"), &px, &r, 1.0);
                n += 1;
            }
        }
    }
    println!("stage_look: the three numbers, {n} frames written");
}

/// LEGACY BLUR'S TITLE BAR DRAWS A SHORTENED ONE-LINE PATH WITH NO PANIC, REACHED EACH WAY A PERSON CAN
/// (`FALCON_LOOK_PATHCRASH=1`; the owner, 6 December 2026: "fix the legacy blur crash case"). The real window drawn by
/// the patched renderer at 100 % in the photo view, frames as the app draws them (the row's tick first, then the
/// renderer's own entry, whose start runs the window's pending `changed` handlers): (1) started in legacy blur at a
/// narrow window; (2) at that window, Look switched from the new glass (way A, the row of folders) to legacy blur; (3) in
/// legacy blur, the window narrowed from a wide one where the whole path fits; (4) in legacy blur at the narrow window, a
/// photo with a longer path arriving after one whose whole path fits. Each way must draw without a panic, and its last
/// frame must show a shortened form (the middle or the folder form), so the row cannot pass by drawing the whole path.
/// Before the fix the text drawer (`sharedparley::draw_text`) evaluated the path's words inside its own borrow of the font
/// context, the words measured the middle form for the first time (`sharedparley::text_size`), and that borrowed it
/// again: "RefCell already borrowed". Returns the failures, one a way.
pub fn pathcrash(gpu: &Gpu) -> Vec<String> {
    const NARROW: u32 = 820;
    const WIDE: u32 = 1400;
    let long = ("D:\\…\\EOS R5 II\\100CANON\\IMG_1017.JPG", "…\\IMG_1017.JPG", "D:\\…\\EOS R5 II\\100CANON");
    let short = ("D:\\Shoot\\IMG_1.JPG", "…\\IMG_1.JPG", "D:\\Shoot");
    let tiers = |r: &Rig, t: (&str, &str, &str)| {
        r.ui.set_path_text(t.0.into());
        r.ui.set_path_mid(t.1.into());
        r.ui.set_path_dir(t.2.into());
    };
    let look = |r: &Rig, glass: bool| {
        r.ui.set_glass_on(glass);
        r.ui.set_stage_under_on(glass);
    };
    // `k` frames 16 ms apart into `target`, as the app's timer and draw make them.
    let frames = |r: &Rig, target: &wgpu::Texture, k: usize| {
        for _ in 0..k {
            title_row::tick(&r.ui, None, None);
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            r.adapter.renderer.render_to_texture(target).expect("render");
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
    };
    // The one-line path's words as drawn, read after the frames (outside any draw).
    let shown = |r: &Rig| -> Option<String> {
        E::find_by_element_id(&r.ui, "MainToolbar::pathtxt").filter_map(|e| e.accessible_label()).map(|s| s.to_string()).next()
    };
    let mut fails = Vec::new();
    for way in 1..=4 {
        let start = if way == 3 { WIDE } else { NARROW };
        let r = setup_at(gpu, 1.0, (start, 800), false, Bg::Dark);
        r.ui.set_title_bar_way(1);
        title_row::set_crumbs(&r.ui, &deep("IMG_1017.JPG"));
        tiers(&r, if way == 4 { short } else { long });
        look(&r, way == 2);
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match way {
                1 => frames(&r, &r.target, 3),
                2 => {
                    frames(&r, &r.target, 3);
                    look(&r, false);
                    frames(&r, &r.target, 3);
                }
                3 => {
                    frames(&r, &r.target, 3);
                    let narrow = gpu.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("pathcrash-narrow"),
                        size: wgpu::Extent3d { width: NARROW, height: 800, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    });
                    r.adapter.size.set(slint::PhysicalSize::new(NARROW, 800));
                    r.adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(NARROW as f32, 800.0) });
                    frames(&r, &narrow, 3);
                }
                _ => {
                    frames(&r, &r.target, 3);
                    tiers(&r, long);
                    frames(&r, &r.target, 3);
                }
            }
        }));
        match run {
            Err(e) => {
                let msg = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
                println!("stage_look: PATHCRASH way {way}: PANIC ({msg})");
                fails.push(format!("way {way}: the draw panicked: {msg}"));
                // A window left in the middle of a draw by a panic is never dropped (its drop could panic again).
                std::mem::forget(r);
            }
            Ok(()) => {
                let words = shown(&r);
                println!("stage_look: PATHCRASH way {way}: drawn, the path shows {words:?}");
                if words.as_deref() != Some(long.1) && words.as_deref() != Some(long.2) {
                    fails.push(format!("way {way}: the last frame does not show a shortened form of the path ({words:?})"));
                }
            }
        }
    }
    fails
}

/// A photo in a deep folder (the drive, five folders, the file), as `title_row::crumbs` gives it: at this window the
/// bar's room cannot show it whole, so its row is shortened ("…" first).
fn deep(file: &str) -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON";
    vec![
        c("D:", "D:\\", false),
        c("Photos", "D:\\Photos", false),
        c("Shoots", "D:\\Photos\\Shoots", false),
        c("2026-10-24 Harbour", "D:\\Photos\\Shoots\\2026-10-24 Harbour", false),
        c("EOS R5 II", "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II", false),
        c("100CANON", dir, false),
        c(file, &format!("{dir}\\{file}"), true),
    ]
}

/// A photo in a folder whose name is longer than the photo's (generated names): "D: › Photos › Shoots › 2026-05-12 Coast
/// walk › IMG_1017.JPG".
fn long_folder() -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = "D:\\Photos\\Shoots\\2026-05-12 Coast walk";
    vec![
        c("D:", "D:\\", false),
        c("Photos", "D:\\Photos", false),
        c("Shoots", "D:\\Photos\\Shoots", false),
        c("2026-05-12 Coast walk", dir, false),
        c("IMG_1017.JPG", &format!("{dir}\\IMG_1017.JPG"), true),
    ]
}

/// The Library's folder and the folder of the photo with the outline, while the Library is shown.
type Lib<'a> = Option<(&'a Path, &'a Path)>;

/// `k` frames at the production timer's step (16 ms), each after the tick's decision as the app's timer runs it before
/// a frame (`library_bridge::frame_title` -> `title_row::tick`), and each checked: no clip path built for a rectangle with
/// no area, and the window's hidden elements skipped (the row's measurers among them). The frames drawn.
#[expect(clippy::too_many_arguments, reason = "the lane's state, the way and the Library's folders are each one plain value")]
fn hidden_frames(gpu: &Gpu, r: &Rig, lane: &Lane, way: i32, lib: Lib, what: &str, k: usize, fails: &mut Vec<String>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for i in 0..k {
        title_row::tick(&r.ui, lib.map(|l| l.0), lib.map(|l| l.1));
        out.push(lane.step(gpu, r, 16));
        let (skipped, empty) = i_slint_renderer_femtovg::hidden_clips::take();
        if empty != 0 || skipped == 0 {
            fails.push(format!(
                "way {way}, {what}, frame {i}: {empty} clip paths built for no area, {skipped} hidden elements skipped"
            ));
        }
    }
    out
}

/// Every frame after the names change equals the frame the row settles on (the last of `frames`), byte for byte, or
/// within `drift` levels where what lies under the bar keeps changing on its own (the Library's: its frames drift by 1 to
/// 2 levels from frame to frame in "Today" too, which draws no row): otherwise the device rectangle of the pixels that
/// differ and by how much.
fn all_settled(frames: &[Vec<u8>], width: u32, drift: u8, way: i32, what: &str, fails: &mut Vec<String>) {
    let Some(last) = frames.last() else { return };
    let w = width as usize;
    for (i, f) in frames.iter().enumerate() {
        if f == last || f.iter().zip(last).all(|(a, b)| a.abs_diff(*b) <= drift) {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1, mut most) = (usize::MAX, usize::MAX, 0, 0, 0u8);
        for (p, (a, b)) in f.chunks(4).zip(last.chunks(4)).enumerate() {
            if a != b {
                let (x, y) = (p % w, p / w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                most = most.max(a.iter().zip(b).map(|(u, v)| u.abs_diff(*v)).max().unwrap_or(0));
            }
        }
        fails.push(format!(
            "way {way}, {what}, frame {i}: differs from the settled frame in device px x {x0}..={x1}, y {y0}..={y1} (up to {most} levels)"
        ));
    }
}

/// THE ROW OF FOLDERS IS DECIDED BEFORE A FRAME DRAWS IT, AND ITS HIDDEN MEASURERS COST NOTHING A FRAME
/// (`FALCON_LOOK_TBHIDDEN=1`). The real window, the bar's grouped glass, 150 %, each step of "Title bar", frames at 16 ms,
/// the row published and decided by the app's own code (`title_row`, compiled in here) in the app's order: a photo step
/// publishes the new names (`title_row::set_crumbs`) and the tick decides the row (`title_row::tick`) before the next
/// frame. A deep path the bar cannot show whole: at rest, the pointer moved across the row (on and off each name) and off
/// the bar, three photo steps (the same digit pattern, another pattern, a longer name), the Library with the outline
/// moving to a tile of another folder, and back. Every frame after a photo step or an outline's move equals the frame
/// the row settles on (byte for byte; in the Library within the 2 levels its own picture drifts by from frame to frame)
/// (the owner, 24 November 2026: "the title bar flashes badly when scrolling through the photos - it
/// seems like there's a frame of the file path at full length then one at the shortened length"). Every frame: no clip
/// path for a rectangle with no area, and hidden elements skipped (22 November 2026, the two ways' frames about 0.4 ms
/// slower after job 3: Slint hides an element by standing it in a clip with no area, and the vendored renderer's
/// `hidden_clips` skips such a clip). With `FALCON_LOOK_TBHIDDEN_FRAMES=<folder>` it also writes the frames of the three
/// photo steps in ways A and B (`flash-<way>-<n>.rgba`, and `flash.json` with the frame's size). And the widths Rust
/// measures are the widths the row draws, at 100 and 150 % (the end of this function). Returns the failures.
pub fn hidden(gpu: &Gpu, frames_out: Option<&Path>) -> Vec<String> {
    let mut fails = Vec::new();
    for way in [0, 1, 2] {
        let r = setup(gpu, 1.5, false, Bg::Bright);
        let lane = Lane::new(gpu, &r, 1.5);
        lane.plan_in_hook(&r.ui);
        let width = r.target.size().width;
        r.ui.set_title_bar_way(way);
        title_row::set_crumbs(&r.ui, &deep("IMG_1017.JPG"));
        point(&r, 600.0, 400.0);
        for _ in 0..2 {
            title_row::tick(&r.ui, None, None);
            let _ = lane.draw(gpu, &r);
        }
        let _ = i_slint_renderer_femtovg::hidden_clips::take();
        let rest = hidden_frames(gpu, &r, &lane, way, None, "at rest", 5, &mut fails);
        all_settled(&rest, width, 0, way, "at rest", &mut fails);
        // the pointer across the row, 4 px a frame along its middle line (on and off each name), then off the bar
        let mut items = rects(&r.ui, "TbRowItem");
        items.retain(|i| i[1] < 44.0 && i[3] > 0.0);
        items.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
        if let (Some(a), Some(b)) = (items.first(), items.last()) {
            let (y, mut x) = (a[1] + a[3] / 2.0, a[0] - 8.0);
            while x < b[0] + b[2] + 8.0 {
                point(&r, x, y);
                hidden_frames(gpu, &r, &lane, way, None, &format!("pointer at x {x}"), 1, &mut fails);
                x += 4.0;
            }
        } else if way != 0 {
            fails.push(format!("way {way}: the row's names were not found"));
        }
        point(&r, 600.0, 400.0);
        let mut seq = hidden_frames(gpu, &r, &lane, way, None, "pointer off the bar", 8, &mut fails);
        seq.drain(..seq.len() - 1);
        // three photo steps: the same pattern, another pattern, a longer name
        for file in ["IMG_1018.JPG", "DSC00042.ARW", "IMG_1017-Pano-edit-2.JPG"] {
            title_row::set_crumbs(&r.ui, &deep(file));
            let frames = hidden_frames(gpu, &r, &lane, way, None, &format!("{file} published"), 6, &mut fails);
            all_settled(&frames, width, 0, way, &format!("the step to {file}"), &mut fails);
            seq.extend(frames.into_iter().take(3));
        }
        if let (Some(folder), true) = (frames_out, way != 0) {
            std::fs::create_dir_all(folder).expect("the frames' folder");
            for (n, f) in seq.iter().enumerate() {
                std::fs::write(folder.join(format!("flash-{way}-{n}.rgba")), f).expect("a frame");
            }
            let size = r.target.size();
            std::fs::write(folder.join("flash.json"), format!("{{\"w\":{},\"h\":{},\"scale\":1.5}}", size.width, size.height)).expect("its size");
        }
        // the Library (its change of view settles first), the outline moving to tiles of other folders, and back to the
        // photo view
        let root = Path::new("D:\\Photos\\Shoots");
        let first = "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON";
        r.ui.set_library_view(true);
        hidden_frames(gpu, &r, &lane, way, Some((root, Path::new(first))), "the Library", 30, &mut fails);
        for outlined in ["D:\\Photos\\Shoots\\2026-11-02 Coast walk at dawn\\Card 2\\101CANON", "D:\\Photos\\Shoots\\Loose", first] {
            let what = format!("the Library, the outline in {outlined}");
            let frames = hidden_frames(gpu, &r, &lane, way, Some((root, Path::new(outlined))), &what, 6, &mut fails);
            all_settled(&frames, width, 2, way, &what, &mut fails);
        }
        r.ui.set_library_view(false);
        hidden_frames(gpu, &r, &lane, way, None, "back in the photo view", 30, &mut fails);
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    }
    // Rust's widths are the widths the row draws, with this renderer and its fonts, at 100 and 150 %: each name shown at
    // its own width (no active folder, no file) is drawn exactly as wide as `title_row::measure` measured it. Latin,
    // accented, CJK, long and short names, a file's pattern.
    for scale in [1.0f32, 1.5] {
        for names in [["D:", "海辺の散歩", "Ünïcödé façade", "x"], ["il1", "IMG_8888.JPG", "照片", "Wide WWW"]] {
            let r = setup(gpu, scale, false, Bg::Bright);
            let lane = Lane::new(gpu, &r, scale);
            r.ui.set_title_bar_way(1);
            let list: Vec<Crumb> = names.iter().map(|n| Crumb { text: (*n).into(), path: format!("D:\\{n}"), file: false }).collect();
            title_row::set_crumbs(&r.ui, &list);
            point(&r, 600.0, 400.0);
            title_row::tick(&r.ui, None, None);
            let _ = lane.draw(gpu, &r);
            let shown: Vec<String> = r.ui.get_tb_row().iter().map(|i| i.text.to_string()).collect();
            if shown != names {
                fails.push(format!("{scale}: every name shown at its own width ({shown:?})"));
            }
            let g = title_row::gaps(&r.ui);
            let mut items = rects(&r.ui, "TbRowItem");
            items.retain(|i| i[1] < 44.0 && i[3] > 0.0);
            items.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
            for (k, (i, n)) in items.iter().zip(names).enumerate() {
                let drawn = i[2] - (g.name_after + g.arrow + if k + 1 < items.len() { g.next } else { 0.0 });
                let rust = title_row::measure(&r.ui, n);
                if rust <= 0.0 || (drawn - rust).abs() > 1e-3 {
                    fails.push(format!("{scale}, \"{n}\": drawn {drawn} px, Rust measured {rust} px"));
                }
            }
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        }
    }
    fails
}

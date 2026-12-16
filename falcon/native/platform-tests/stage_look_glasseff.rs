//! GLASSEFF (5 December 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-GLASSEFF-the-glass-quality-slider-and-
//! the-efficient-look.md`): THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_GLASSEFF=<folder>`). It checks nothing. The REAL
//! main window drawn offscreen by the patched renderer at 150 % in a 1200 x 800 window, generated pictures only:
//!
//! - THE LOOK CARD in Settings, with "Glass quality" under "New glass | Legacy blur": in the new glass (Settings on its
//!   glass, drawn as the app's hook draws a big panel: `stage_look_lglass2`'s `ListRun`), on each cell of the switch
//!   ("Full | Efficient" since 6 December 2026; also alone, `FALCON_LOOK_GLASSSWITCH=<folder>`), and in legacy blur (the
//!   switch hidden);
//! - FULL BESIDE EFFICIENT, over a light and a dark busy picture, for each kind of glass the step changes: the title bar's
//!   pills (the grouped glass, `stage_look_tbways::Lane`, at the step), the info panel (the glass that reads the photo,
//!   drawn as `glass_trial` draws it: one draw of the panels the scene has, from the photo's own texture, each panel's
//!   slot set), the Library's bottom bar and floating label (over a light and a dark roll, `stage_look_lglass::plan_with`)
//!   and the photo menu (the menus' frosted glass, its 5 px frost made first, as the app's hook draws it).
//!
//! Every glass is the app's shader with the app's parameters (`stage_look_a4::pills`, the trial's start rows, made into
//! each material as `glass_backdrop::Materials::of` makes it), the step applied by the app's own `glass_step.rs`. Each
//! frame is raw RGBA (`<name>.rgba`); `places.txt` has one line a frame: its name, its size in real pixels, then each part
//! to crop (`label x y w h`, real pixels).
use super::glass_step::GlassStep;
use super::stage_look_edge::{EdgeRun, TipGlass};
use super::stage_look_tbways::{self as tbways, Bg};
use super::*;
use falcon_gpu::glass::{self, GlassParams, GlassRenderer, GlassShape, GlassSource};
use falcon_gpu::panel_glass::{self, PanelGlass};
use falcon_ui::{BigGlass, ExifBrief, GlassRect, GlassSlot};
use glass_registry::{GlassId, SceneHost};
use i_slint_backend_testing::ElementHandle as E;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use std::path::Path;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (1800, 1200);
const STEPS: [(GlassStep, &str); 2] = [(GlassStep::Full, "full"), (GlassStep::Efficient, "efficient")];

/// `p` at the glass quality's step `step` (the app's own change, `GlassStep::apply`).
fn at(mut p: GlassParams, step: GlassStep) -> GlassParams {
    step.apply(&mut p);
    p
}

/// The picture under the glass: the light one is `stage_look_lglass2`'s busy bright photo (a sky ramp, fine dark
/// branches, bright and mid leaves); the dark one the same picture darkened to a tenth of its light (so its detail is the
/// same). As a texture (Slint draws it as the app draws a decoded photo), and the texture itself for the glass that reads
/// the photo.
fn picture(gpu: &Gpu, light: bool) -> (Image, wgpu::Texture) {
    let (px, w, h) = pixels(light);
    texture(gpu, &px, w, h)
}

/// RGBA pixels as a texture (Slint draws it as the app draws a decoded photo), and the texture itself.
fn texture(gpu: &Gpu, px: &[u8], w: u32, h: u32) -> (Image, wgpu::Texture) {
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glasseff-photo"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    gpu.queue.write_texture(tex.as_image_copy(), px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    (Image::try_from(tex.clone()).expect("the picture as an image"), tex)
}

/// [`picture`]'s pixels (RGBA) and size.
fn pixels(light: bool) -> (Vec<u8>, u32, u32) {
    let busy = super::stage_look_lglass2::busy_photo(1500, 1000).to_rgba8().expect("the busy picture's pixels");
    let (w, h) = (busy.width(), busy.height());
    let dark = |v: u8| {
        let l = (f64::from(v) / 255.0 + 0.055) / 1.055;
        let lin = if f64::from(v) / 255.0 <= 0.04045 { f64::from(v) / 255.0 / 12.92 } else { l.powf(2.4) } * 0.1;
        let e = if lin <= 0.0031308 { lin * 12.92 } else { 1.055 * lin.powf(1.0 / 2.4) - 0.055 };
        (e * 255.0).round() as u8
    };
    let px: Vec<u8> = busy.as_slice().iter().flat_map(|p| if light { [p.r, p.g, p.b, 255] } else { [dark(p.r), dark(p.g), dark(p.b), 255] }).collect();
    (px, w, h)
}

/// The generated photo behind the menu and Settings.
pub(super) struct Under {
    pub name: String,
    pub file: &'static str,
    pub shown: (Vec<u8>, u32, u32),
}

impl Under {
    /// The light or the dark generated picture ([`pixels`]), fitted.
    pub fn generated(light: bool) -> Under {
        let (px, w, h) = pixels(light);
        Under { name: (if light { "light" } else { "dark" }).into(), file: "generated-photo-0001.jpg", shown: (px, w, h) }
    }

    /// The picture as the window's photo, and its texture.
    pub fn texture(&self, gpu: &Gpu) -> (Image, wgpu::Texture) {
        texture(gpu, &self.shown.0, self.shown.1, self.shown.2)
    }

    /// The photo's aspect and fitted zoom for the window.
    pub fn view(&self, ui: &MainWindow) -> (f32, f32) {
        let aspect = self.shown.1 as f32 / self.shown.2 as f32;
        ui.set_img_aspect(aspect);
        ui.set_zoom(1.0);
        ui.set_pan_x(0.0);
        ui.set_pan_y(0.0);
        (aspect, 1.0)
    }
}
/// An element's rectangle in real pixels, grown by `m` app px on each side and kept inside the frame.
fn crop(ui: &MainWindow, id: &str, m: f32) -> [i32; 4] {
    let e = E::find_by_element_id(ui, id).next().unwrap_or_else(|| panic!("{id} is drawn"));
    let (p, z) = (e.absolute_position(), e.size());
    rect_px([p.x - m, p.y - m, z.width + 2.0 * m, z.height + 2.0 * m])
}

fn rect_px(r: [f32; 4]) -> [i32; 4] {
    let x0 = (r[0] * SCALE).floor().max(0.0) as i32;
    let y0 = (r[1] * SCALE).floor().max(0.0) as i32;
    let x1 = ((r[0] + r[2]) * SCALE).ceil().min(PHYS.0 as f32) as i32;
    let y1 = ((r[1] + r[3]) * SCALE).ceil().min(PHYS.1 as f32) as i32;
    [x0, y0, x1 - x0, y1 - y0]
}

/// Writes a frame and its line of `places.txt`.
fn save(out: &Path, places: &mut String, name: &str, px: &[u8], parts: &[(&str, [i32; 4])]) {
    assert_eq!(px.len(), (PHYS.0 * PHYS.1 * 4) as usize, "{name}: the whole frame");
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
    *places += &format!("{name} {} {}", PHYS.0, PHYS.1);
    for (label, r) in parts {
        *places += &format!(" {label} {} {} {} {}", r[0], r[1], r[2], r[3]);
    }
    *places += "\n";
    println!("GLASSEFF {name}: {parts:?}");
}

// ── The glass that reads the photo (the info panel, the corner pills), drawn as `glass_trial` draws it ─────────────────

/// A panel of the glass that reads the photo: which (0 the info panel, 1 the left pill, 2 the right pill), whether it is
/// mounted, its host's report (window logical px) and the setter of its slot.
type Host = (u8, bool, falcon_ui::GlassReport, fn(&MainWindow, GlassSlot));

/// One draw of the scene's panels mounted this frame, as `glass_trial::Glass::frame` draws them (`scene`, `plan`,
/// `params_for_key`): each panel's shape from its host's report at the theme's radius, the pills' thin rim on the two
/// corner pills, the hover each reports, the info panel's two button backings and the left pill's zoom backing while the
/// window shows them; from the photo's own texture where the photo lies on the stage. The canvas becomes the window's
/// `glass-canvas` and each panel's slot is written.
fn draw_scene(gpu: &Gpu, ui: &MainWindow, gr: &mut GlassRenderer, photo: &wgpu::Texture, step: GlassStep) {
    let s = SCALE;
    let origin = [ui.get_stage_x(), ui.get_content_top()];
    let theme = ui.global::<Theme>();
    let radius = theme.get_radius();
    let hosts: [Host; 3] = [
        (0, ui.get_info_panel_mounted() && !ui.get_info_d(), glass_registry::report(ui, GlassId::Info), |u, v| u.set_glass_info(v)),
        (1, ui.get_lpill_mounted(), glass_registry::scene_report(ui, SceneHost::LeftPill), |u, v| u.set_glass_lpill(v)),
        (2, ui.get_rpill_mounted() && !ui.get_scene_d(), glass_registry::report(ui, GlassId::RightPill), |u, v| u.set_glass_rpill(v)),
    ];
    let live: Vec<_> = hosts.into_iter().filter(|h| h.1 && h.2.rect.w > 0.0 && h.2.rect.h > 0.0).collect();
    if live.is_empty() {
        return;
    }
    let dev = |r: GlassRect| [(origin[0] + r.x) * s, (origin[1] + r.y) * s, r.w * s, r.h * s];
    let shapes: Vec<GlassShape> = live.iter().map(|h| GlassShape { x: h.2.rect.x * s, y: h.2.rect.y * s, w: h.2.rect.w * s, h: h.2.rect.h * s, radius: radius * s }).collect();
    let mut p = at(super::stage_look_a4::pills(s), step);
    p.rims = [glass::ShapeRim::default(); glass::MAX_SHAPES];
    for (i, h) in live.iter().enumerate() {
        p.hover[i] = h.2.hover.clamp(0.0, 1.0);
        match h.0 {
            0 if ui.get_glass_back_on() => {
                // `glass_trial::BUTTON_RADIUS`, 6 px.
                p.backings[i] = glass::GlassBacking { rects: [dev(ui.get_glass_back_flag()), dev(ui.get_glass_back_rej())], v: glass::BACKING_V, radius: 6.0 * s, cap: glass::BACKING_CAP };
            }
            1 => {
                p.rims[i] = super::stage_look_a4::pills(s).rims[0];
                if ui.get_glass_zoomback_on() {
                    // `glass_trial::ZOOM_BACKING_V`, 0.30.
                    p.backings[i] = glass::GlassBacking { rects: [dev(ui.get_glass_zoomback()), [0.0; 4]], v: [0.30; 2], radius: theme.get_radius_ctrl() * s, cap: glass::BACKING_CAP };
                }
            }
            2 => p.rims[i] = super::stage_look_a4::pills(s).rims[0],
            _ => {}
        }
    }
    let (ix, iy, iw, ih) = (ui.get_img_x(), ui.get_img_y(), ui.get_img_w(), ui.get_img_h());
    let photo_rect = [(origin[0] + ix) * s, (origin[1] + iy) * s, iw * s, ih * s];
    let st = theme.get_stage();
    let view = photo.create_view(&Default::default());
    let src = GlassSource { photo: &view, photo_rect, region: None, outside: [st.red(), st.green(), st.blue()].map(|c| f32::from(c) / 255.0), scrim: [0.0; 4] };
    gr.prepare(&p);
    let tiles = gr.render(&gpu.queue, &src, &shapes, &p).expect("the scene's glass");
    ui.set_glass_canvas(Image::try_from(gr.canvas_texture().clone()).expect("the canvas as an image"));
    for (h, t) in live.iter().zip(tiles) {
        // `glass_trial::slot_for`.
        let r = h.2.rect.clone();
        (h.3)(ui, GlassSlot {
            on: true,
            fx: r.x,
            fy: r.y,
            fw: r.w,
            fh: r.h,
            clip_x: t.canvas[0] as i32,
            clip_y: t.canvas[1] as i32,
            clip_w: t.canvas[2] as i32,
            clip_h: t.canvas[3] as i32,
            x: t.stage_origin[0] as f32 / s - origin[0],
            y: t.stage_origin[1] as f32 / s - origin[1],
            w: t.canvas[2] as f32 / s,
            h: t.canvas[3] as f32 / s,
            gen: 1,
        });
    }
}

/// THE PHOTO VIEW: the title bar's pills on their grouped glass and the info panel (and the corner pills) on the glass
/// that reads the photo, at the step, over the light or the dark picture zoomed under the bar.
fn photo_view(gpu: &Gpu, out: &Path, places: &mut String, light: bool, step: (GlassStep, &str)) {
    let r = tbways::setup_at(gpu, SCALE, PHYS, false, Bg::Bright);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    let (img, tex) = picture(gpu, light);
    ui.set_photo(img);
    ui.set_raw_open(false);
    ui.set_info_open(true);
    ui.set_info_min(false);
    ui.set_info_view(1);
    ui.set_info_name("generated-photo-0001.jpg".into());
    ui.set_exif_brief(ExifBrief {
        camera: "Generated camera".into(),
        shutter: "1/250".into(),
        iso: "ISO 200".into(),
        lens: "50 mm lens".into(),
        focal: "50 mm".into(),
        aperture: "f/4".into(),
        ev: "+0.3".into(),
        wb: "Auto".into(),
        datetime: "24 Oct 2026 10:41".into(),
        dims: "6000 × 4000".into(),
        ..Default::default()
    });
    let lane = tbways::Lane::new(gpu, &r, SCALE);
    lane.step.set(step.0);
    let mut gr = GlassRenderer::new(&gpu.device, 2048, 2048).expect("the scene's renderer");
    let _ = lane.draw(gpu, &r);
    draw_scene(gpu, ui, &mut gr, &tex, step.0);
    let px = lane.draw(gpu, &r);
    let name = format!("photo-{}-{}", if light { "light" } else { "dark" }, step.1);
    let bar = rect_px([0.0, 0.0, 1200.0, ui.get_content_top() + 14.0]);
    save(out, places, &name, &px, &[("title-bar", bar), ("info-panel", crop(ui, "MainWindow::exifpanel", 30.0))]);
    ui.hide().ok();
    backdrop::clear_backdrop_hook();
}

// ── The photo menu on the menus' frosted glass, drawn as the app's hook draws it ─────────────────────────────────────

/// The menu's glass: its 5 px frost made first from the frame, then the glass from it (`glass_backdrop`'s hook for
/// `Material::MenuFrost`), at the menu's place this frame.
struct MenuRun {
    gr: GlassRenderer,
    pg: PanelGlass,
    p: GlassParams,
    shape: Option<(GlassShape, glass::ShapeLayout)>,
}

struct MenuHook(Rc<RefCell<MenuRun>>);

impl MenuHook {
    fn moved(r: &MenuRun, req: &BackdropRequest<'_>) -> Option<(GlassShape, glass::ShapeLayout)> {
        let (shape, lay) = r.shape?;
        let (dx, dy) = ((req.rect[0] - lay.canvas_org[0] as f32).round(), (req.rect[1] - lay.canvas_org[1] as f32).round());
        Some((GlassShape { x: shape.x + dx, y: shape.y + dy, ..shape }, lay))
    }
}

impl BackdropHook for MenuHook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        let r = self.0.borrow();
        let (s, _) = Self::moved(&r, req)?;
        let rr = PanelGlass::read_rect(&s, r.p.scale, panel_glass::MENU_FROST, glass::bend_reach(&r.p), None, (req.target.width(), req.target.height())).ok()??;
        Some(rr.map(|v| v as f32))
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let mut r = self.0.borrow_mut();
        let r = &mut *r;
        let (s, lay) = Self::moved(r, req)?;
        let mut enc = req.device.create_command_encoder(&Default::default());
        let rr = PanelGlass::read_rect(&s, r.p.scale, panel_glass::MENU_FROST, glass::bend_reach(&r.p), None, (req.target.width(), req.target.height())).ok()??;
        let f = r.pg.frost(req.queue, &mut enc, req.target, rr, &s, r.p.scale, panel_glass::MENU_FROST, glass::bend_reach(&r.p)).expect("the menu's frost");
        let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
        r.gr.encode_backdrop_given(req.queue, &mut enc, &v, t0, sz, valid, &s, [lay.canvas[0], lay.canvas[1]], &r.p, None).expect("the menu's glass");
        Some(enc.finish())
    }
}

/// THE PHOTO MENU open over the middle of the picture `u`, on the menus' frosted glass at the step.
pub(super) fn menu(gpu: &Gpu, out: &Path, places: &mut String, u: &Under, step: (GlassStep, &str)) {
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_glass_on(true);
    ui.set_info_open(false);
    ui.set_raw_open(false);
    let (img, _tex) = u.texture(gpu);
    ui.set_photo(img);
    ui.set_grid_open(false);
    ui.set_film_visible(false);
    let (aspect, zoom) = u.view(ui);
    crate::photo_menu::set_facts(ui, |m| {
        m.header = u.file.into();
        m.has_finished = true;
        m.has_raw = true;
        m.copy_fmt_label = "Copy JPG".into();
        m.flag = true;
    });
    ui.set_reveal_verb("Reveal in File Explorer".into());
    // The menus' frosted glass (`Materials::of(Material::MenuFrost)`): the big panels' way (no frost of its own, nothing
    // under the pointer) at 5 : 1 in its three forms.
    let p = at(
        GlassParams {
            frost: glass::Frost::None,
            hover_look: glass::HoverLook::None,
            contrast: glass::MENU_FROST_RATIO as f32,
            transmission: glass::MENU_FROST_TRANSMISSION,
            ceiling: glass::ceiling_for(glass::MENU_FROST_RATIO),
            ..super::stage_look_a4::pills(SCALE)
        },
        step.0,
    );
    let mut gr = GlassRenderer::new(&gpu.device, 2048, 2048).expect("the menu's renderer");
    gr.set_atlas_size(2048, 2048);
    gr.prepare(&p);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(gr.canvas_texture().format());
    let canvas = gr.canvas_texture().clone();
    glass_registry::set_canvas(ui, Image::try_from(canvas.clone()).expect("the canvas as an image"));
    let run = Rc::new(RefCell::new(MenuRun { gr, pg, p, shape: None }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(MenuHook(run.clone())));
    let _ = r.draw(gpu, &State { name: "glasseff-menu", film: false, aspect, zoom, ..BASE });
    ui.set_ctx_x(470.0);
    ui.set_ctx_y(110.0);
    crate::photo_menu::show(ui, false);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1150.0, 760.0) });
    let mut px = Vec::new();
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        let g = glass_registry::report(ui, GlassId::PhotoMenu).rect;
        let radius = ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * SCALE, y: g.y * SCALE, w: g.w * SCALE, h: g.h * SCALE, radius: radius * SCALE };
        let lay = glass::place(&shape, SCALE, [0.0, 0.0], [0, 0], 0);
        glass_registry::set_slot(ui, GlassId::PhotoMenu, GlassSlot {
            on: g.w > 0.0,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / SCALE,
            y: lay.canvas_org[1] as f32 / SCALE,
            w: lay.canvas[2] as f32 / SCALE,
            h: lay.canvas[3] as f32 / SCALE,
            gen: 0,
        });
        run.borrow_mut().shape = Some((shape, lay));
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    let g = glass_registry::report(ui, GlassId::PhotoMenu).rect;
    let name = format!("menu-{}-{}", u.name, step.1);
    save(out, places, &name, &px, &[("menu", rect_px([g.x - 30.0, g.y - 24.0, g.w + 60.0, g.h + 48.0]))]);
    ui.hide().ok();
    backdrop::clear_backdrop_hook();
}

// ── The Library's bottom bar and floating label over the roll ────────────────────────────────────────────────────────

/// THE LIBRARY in Timeline (Days), its floating label and bottom bar on their glass at the step, over a light or a dark
/// roll (`stage_look_lglass::roll_picture`'s bright or dark stretch of generated tiles), the darkness at once (no ease).
fn library(gpu: &Gpu, out: &Path, places: &mut String, light: bool, step: (GlassStep, &str)) {
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_glass_on(true);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    let tip = TipGlass::new(&gpu.device, r.target.format(), &at(super::stage_look_a4::pills(SCALE), step.0), false);
    glass_registry::set_canvas(ui, Image::try_from(tip.renderer.canvas_texture().clone()).expect("the canvas as an image"));
    *edge.tip.borrow_mut() = Some(tip);
    edge.attach(ui);
    edge.register();
    super::stage_look_lglass::library(&r, false);
    let _ = r.draw_with(gpu, &State { name: "glasseff-library", film: false, ..BASE }, Some((&edge, true)));
    let e = E::find_by_element_id(ui, "RollStage::rollimage").next().expect("the roll's picture");
    let z = e.size();
    let (rw, rh) = ((z.width * SCALE).round() as u32, (z.height * SCALE).round() as u32);
    let roll = super::stage_look_lglass::roll_picture(gpu, rw, rh, 0, SCALE, Some(light));
    ui.set_roll_picture(Image::try_from(roll).expect("the roll's picture"));
    let mut px = Vec::new();
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        edge.before(ui, true);
        // The label's place follows the laid-out roll: set every frame (as `stage_look_lglass::sheet_frame` does).
        super::stage_look_lglass::library(&r, false);
        slint::platform::update_timers_and_animations();
        if let Some(t) = edge.tip.borrow_mut().as_mut() {
            super::stage_look_lglass::plan_with(&r, t, SCALE, true, None, at(super::stage_look_a4::pills(SCALE), step.0));
        }
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        edge.after();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = edge.edge.borrow_mut().collect(true);
        px = read_rgba(gpu, &r.target);
    }
    let rect = |id: GlassId, m: f32| {
        let g = glass_registry::report(ui, id).rect;
        rect_px([g.x - m, g.y - m, g.w + 2.0 * m, g.h + 2.0 * m])
    };
    let name = format!("library-{}-{}", if light { "light" } else { "dark" }, step.1);
    save(out, places, &name, &px, &[("label", rect(GlassId::LibraryHeading, 24.0)), ("bar", rect(GlassId::LibraryBar, 24.0))]);
    ui.hide().ok();
    backdrop::clear_backdrop_hook();
}

// ── The Look card in Settings ────────────────────────────────────────────────────────────────────────────────────────

/// Settings open, scrolled by the wheel until the Look card stands in the panel's upper part, then settled.
fn scroll_to_look(r: &Rig, settle: &mut dyn FnMut()) {
    let ui = &r.ui;
    settle();
    // Under the title bar, the window's height; the wheel over the card's middle (inside the panel).
    let (top, h) = (ui.get_content_top(), 800.0 - ui.get_content_top());
    let mut dy = -120.0f32;
    for k in 0..80 {
        // A card far below the view is not made yet: the wheel over Settings first (the other way after 30 turns, if the
        // first way was up).
        let Some(card) = E::find_by_element_id(ui, "MainWindow::glassmatcard").next() else {
            if k == 30 {
                dy = -dy;
            }
            let p = E::find_by_element_id(ui, "MainWindow::setpanel").next().expect("the Settings panel");
            let (pp, pz) = (p.absolute_position(), p.size());
            r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(pp.x + pz.width / 2.0, pp.y + pz.height / 2.0), delta_x: 0.0, delta_y: dy });
            settle();
            continue;
        };
        let (y, cx) = (card.absolute_position().y, card.absolute_position().x + card.size().width / 2.0);
        if y > top + 60.0 && y < top + h * 0.45 {
            return;
        }
        let before = y;
        r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(cx, top + h / 2.0), delta_x: 0.0, delta_y: if y < top + 60.0 { -dy } else { dy } });
        settle();
        let after = E::find_by_element_id(ui, "MainWindow::glassmatcard").next().expect("the Look card").absolute_position().y;
        if (after - before).abs() < 0.5 && y >= top + h * 0.45 {
            dy = -dy;
        }
    }
    panic!("the Look card never came into the panel's upper part");
}

/// GLASSSWITCH (6 December 2026): the "Glass quality" control's cells the Look card is drawn on in the new glass, each
/// with the word that names its frame (`settings-glass-<word>`): the switch of two, "Full" and "Efficient".
const QUALITY_CELLS: [(i32, &str); 2] = [(0, "full"), (1, "efficient")];

/// THE LOOK CARD in the new glass (Settings on its glass), the "Glass quality" control on cell `quality` (`name`: its
/// word), and in legacy blur (the control hidden; `quality` None).
fn settings(gpu: &Gpu, out: &Path, places: &mut String, quality: Option<(i32, &str)>) {
    let glass_on = quality.is_some();
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![GlassRect::default(); 292])));
    ui.set_motion_ui(false);
    ui.set_glass_on(glass_on);
    ui.set_glass_big(true);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    let (img, _tex) = picture(gpu, true);
    ui.set_photo(img);
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    ui.set_glass_quality(quality.map_or(0, |q| q.0));
    ui.set_settings_open(true);
    let name = quality.map_or_else(|| "settings-legacy".to_string(), |q| format!("settings-glass-{}", q.1));
    let name = name.as_str();
    let px = if glass_on {
        let run = super::stage_look_lglass2::list_run_at(gpu, &r, GlassId::Settings, GlassId::Sections, 0..64, |b| b.get_set_view(), Some((|w| w.get_glass_geo_setfade(), |w| w.get_glass_geo_settopfade(), 0)), SCALE);
        ui.global::<BigGlass>().set_set(true);
        scroll_to_look(&r, &mut || {
            let _ = super::stage_look_lglass2::list_frames(gpu, &r, &run, None, || {});
        });
        let (px, _) = super::stage_look_lglass2::list_frames(gpu, &r, &run, None, || {});
        backdrop::clear_backdrop_hook();
        px
    } else {
        let mut settle = || {
            for _ in 0..3 {
                CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
                slint::platform::update_timers_and_animations();
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
            }
        };
        scroll_to_look(&r, &mut settle);
        settle();
        read_rgba(gpu, &r.target)
    };
    save(out, places, name, &px, &[("look-card", crop(ui, "MainWindow::glassmatcard", 14.0))]);
    ui.hide().ok();
}

/// Settings' panel at the step, with its frost made first and its blocks' own frost, over the picture `u`,
/// scrolled to the Look card.
pub(super) fn settings_step(gpu: &Gpu, out: &Path, places: &mut String, u: &Under, step: (GlassStep, &str)) {
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![GlassRect::default(); 292])));
    ui.set_motion_ui(false);
    ui.set_glass_on(true);
    ui.set_glass_big(true);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    let (img, _tex) = u.texture(gpu);
    ui.set_photo(img);
    let _ = u.view(ui);
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    ui.set_glass_quality(0);
    ui.set_settings_open(true);
    let run = super::stage_look_lglass2::list_run_at(gpu, &r, GlassId::Settings, GlassId::Sections, 0..64, |b| b.get_set_view(), Some((|w| w.get_glass_geo_setfade(), |w| w.get_glass_geo_settopfade(), 0)), SCALE);
    run.borrow_mut().set_step(step.0);
    ui.global::<BigGlass>().set_set(true);
    scroll_to_look(&r, &mut || {
        let _ = super::stage_look_lglass2::list_frames(gpu, &r, &run, None, || {});
    });
    let (px, _) = super::stage_look_lglass2::list_frames(gpu, &r, &run, None, || {});
    backdrop::clear_backdrop_hook();
    let p = E::find_by_element_id(ui, "MainWindow::setpanel").next().expect("the Settings panel");
    let (pp, pz) = (p.absolute_position(), p.size());
    let name = format!("settings-{}-{}", u.name, step.1);
    let parts = [("settings", rect_px([pp.x - 24.0, pp.y - 24.0, pz.width + 48.0, 560.0])), ("panel", rect_px([pp.x - 24.0, pp.y - 24.0, pz.width + 48.0, pz.height + 48.0]))];
    save(out, places, &name, &px, &parts);
    ui.hide().ok();
}

/// The Look card alone: in the new glass on each of [`QUALITY_CELLS`], and in legacy blur.
fn look_cards(gpu: &Gpu, out: &Path, places: &mut String) {
    for q in QUALITY_CELLS {
        settings(gpu, out, places, Some(q));
    }
    settings(gpu, out, places, None);
}

/// GLASSSWITCH (6 December 2026): the owner's sheet of the Look card before and after the switch of two
/// (`FALCON_LOOK_GLASSSWITCH=<folder>`): the Look card's frames only, as [`run`] draws them.
pub fn run_look_cards(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the folder");
    let mut places = String::new();
    look_cards(gpu, out, &mut places);
    std::fs::write(out.join("places.txt"), places).expect("the places");
    println!("GLASSSWITCH: frames written to {}", out.display());
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the folder");
    let mut places = String::new();
    look_cards(gpu, out, &mut places);
    for light in [true, false] {
        let u = Under::generated(light);
        for step in STEPS {
            photo_view(gpu, out, &mut places, light, step);
            library(gpu, out, &mut places, light, step);
            menu(gpu, out, &mut places, &u, step);
            settings_step(gpu, out, &mut places, &u, step);
        }
    }
    std::fs::write(out.join("places.txt"), places).expect("the places");
    println!("GLASSEFF: frames written to {}", out.display());
}

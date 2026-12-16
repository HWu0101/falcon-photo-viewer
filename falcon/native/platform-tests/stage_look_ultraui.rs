//! ULTRAUI (7 December 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-ULTRAUI-the-ultrafast-switch-on-the-speed-panel-and-its-cell-in-settings.md`):
//! THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_ULTRAUI=<folder>`), pictures only; it checks nothing. The REAL main window
//! drawn offscreen by the patched renderer at 150 %, 1200 x 900 app px, motion off, over a test photo from the approved set, decoded
//! beforehand into the folder `FALCON_LOOK_ULTRAUI_PHOTO` (its name is never written), fitted:
//! - `speed-<look>-off`, `speed-<look>-on`: the browse-speed panel (the » button's) with the Ultrafast switch off and
//!   on, a benchmark result of 25 photos/s at Sharper preview set for the picture, so the slider's frost shows while
//!   the switch is off;
//! - `fast-<look>-ultrafast`, `-faster`, `-sharper`: Settings scrolled to Performance → Fast View, with each of the
//!   three Detail cells chosen.
//!
//! `<look>` is `glass` (the new glass: each big panel's glass drawn as the app's hook draws a big panel, on the real
//! frame at full resolution, `stage_look_lglass2::ListRun`, with the app's parameters) or `legacy` (legacy blur).
//! Each frame is raw RGBA (`<name>.rgba`) with `<name>.txt`: the frame's width and height, the scale, the panel's
//! rectangle (x, y, width, height) and, for Settings, the "Fast View" title's top, in real pixels.

use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

use super::*;
use falcon_ui::{BigGlass, GlassRect};
use glass_registry::GlassId;
use i_slint_renderer_femtovg::backdrop;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (1800, 1350);

/// The test photo, decoded beforehand (its orientation applied, its long side at most 2048 px): the folder
/// `FALCON_LOOK_ULTRAUI_PHOTO` holds `photo.rgba` and `photo.txt` ("w h"). The lane's Slint has no image decoders.
fn photo() -> (Vec<u8>, u32, u32) {
    let dir = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_ULTRAUI_PHOTO").expect("FALCON_LOOK_ULTRAUI_PHOTO: the decoded photo's folder"));
    let t = std::fs::read_to_string(dir.join("photo.txt")).expect("the photo's size");
    let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
    let px = std::fs::read(dir.join("photo.rgba")).expect("the photo's pixels");
    assert_eq!(px.len(), (v[0] * v[1] * 4) as usize, "the photo's pixels and size agree");
    (px, v[0], v[1])
}

fn window(gpu: &Gpu, glass: bool, shot: &(Vec<u8>, u32, u32)) -> Rig {
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    // Every block slot through the browse-speed panel's (293: the Ultrafast switch row's block).
    ui.global::<BigGlass>().set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![GlassRect::default(); 294])));
    ui.set_motion_ui(false);
    ui.set_stage_under_on(false);
    ui.set_glass_on(glass);
    ui.set_glass_big(true);
    ui.set_glass_under(2);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    ui.set_native_toolbar_inset(38.0);
    ui.set_photo(Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&shot.0, shot.1, shot.2)));
    ui.set_img_aspect(shot.1 as f32 / shot.2 as f32);
    ui.set_zoom(1.0);
    ui.set_pan_x(0.0);
    ui.set_pan_y(0.0);
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    r
}

/// Frames a minute apart until every animation has ended (legacy blur); the last one.
fn plain(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    px
}

fn at(r: &Rig, id: &str) -> Option<(f32, f32, f32, f32)> {
    let e = E::find_by_element_id(&r.ui, id).next()?;
    let (p, s) = (e.absolute_position(), e.size());
    Some((p.x, p.y, s.width, s.height))
}

fn away(r: &Rig) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1150.0, 860.0) });
}

fn save(out: &Path, name: &str, px: &[u8], panel: (f32, f32, f32, f32), extra: f32) {
    assert_eq!(px.len(), (PHYS.0 * PHYS.1 * 4) as usize, "{name}: the whole frame");
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
    std::fs::write(
        out.join(format!("{name}.txt")),
        format!("{} {} {SCALE} {} {} {} {} {}\n", PHYS.0, PHYS.1, panel.0 * SCALE, panel.1 * SCALE, panel.2 * SCALE, panel.3 * SCALE, extra * SCALE),
    )
    .expect("the places");
    println!("ULTRAUI: {name}: the panel at {panel:?}");
}

/// The browse-speed panel, the switch off and on.
fn speed(gpu: &Gpu, out: &Path, shot: &(Vec<u8>, u32, u32), glass: bool) {
    let r = window(gpu, glass, shot);
    r.ui.set_benchmarked(true);
    r.ui.set_bench_sub_fps(40);
    r.ui.set_bench_super_fps(25);
    r.ui.set_quality_super(1);
    r.ui.set_ultrafast(false);
    away(&r);
    r.ui.set_loading_open(true);
    // The panel's one block (the switch row's, slot 293) drawn by its glass; the panel scrolls nothing, so the blocks' view
    // is the whole window (the app's is the panel, which holds the block).
    let run = glass.then(|| {
        let run = super::stage_look_lglass2::list_run_at(gpu, &r, GlassId::Speed, GlassId::Sections, 293..294, |_| GlassRect { x: 0.0, y: 0.0, w: 1200.0, h: 900.0 }, None, SCALE);
        r.ui.global::<BigGlass>().set_spd(true);
        run
    });
    let look = if glass { "glass" } else { "legacy" };
    for (state, on) in [("off", false), ("on", true)] {
        r.ui.set_ultrafast(on);
        away(&r);
        let px = match &run {
            Some(run) => super::stage_look_lglass2::list_frames(gpu, &r, run, None, || {}).0,
            None => plain(gpu, &r),
        };
        if glass {
            assert!(E::find_by_element_id(&r.ui, "MainWindow::glassspd").next().is_some(), "the speed panel's glass picture is mounted");
        }
        save(out, &format!("speed-{look}-{state}"), &px, at(&r, "MainWindow::spdpanel").expect("the speed panel"), 0.0);
    }
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
}

/// Settings at Fast View, each Detail cell chosen.
fn fast_view(gpu: &Gpu, out: &Path, shot: &(Vec<u8>, u32, u32), glass: bool) {
    let r = window(gpu, glass, shot);
    r.ui.set_quality_super(1);
    r.ui.set_ultrafast(false);
    away(&r);
    r.ui.set_settings_open(true);
    let run = glass.then(|| {
        let run = super::stage_look_lglass2::list_run_at(gpu, &r, GlassId::Settings, GlassId::Sections, 0..64, |b| b.get_set_view(), Some((|w| w.get_glass_geo_setfade(), |w| w.get_glass_geo_settopfade(), 0)), SCALE);
        r.ui.global::<BigGlass>().set_set(true);
        run
    });
    let frame = |r: &Rig| match &run {
        Some(run) => super::stage_look_lglass2::list_frames(gpu, r, run, None, || {}).0,
        None => plain(gpu, r),
    };
    let _ = frame(&r);
    let title = |r: &Rig| E::find_by_accessible_label(&r.ui, "Fast View").next().map(|e| e.absolute_position().y);
    let panel = at(&r, "MainWindow::setpanel").expect("Settings' panel");
    let (fx, fy) = (panel.0 + panel.2 / 2.0, panel.1 + panel.3 / 2.0);
    let top = r.ui.get_content_top();
    for _ in 0..40 {
        let t = title(&r);
        if t.is_some_and(|y| y > top + 60.0 && y < top + 200.0) {
            break;
        }
        let dy = t.map_or(-240.0, |y| -(y - top - 120.0)).clamp(-240.0, 240.0);
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(fx, fy) });
        r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(fx, fy), delta_x: 0.0, delta_y: dy });
        let _ = frame(&r);
    }
    let look = if glass { "glass" } else { "legacy" };
    for (state, ultra, sup) in [("ultrafast", true, 1), ("faster", false, 0), ("sharper", false, 1)] {
        r.ui.set_ultrafast(ultra);
        r.ui.set_quality_super(sup);
        away(&r);
        let px = frame(&r);
        let t = title(&r).expect("the Fast View card's title on screen");
        save(out, &format!("fast-{look}-{state}"), &px, at(&r, "MainWindow::setpanel").expect("Settings' panel"), t);
    }
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let shot = photo();
    for glass in [true, false] {
        speed(gpu, out, &shot, glass);
        fast_view(gpu, out, &shot, glass);
    }
    println!("ULTRAUI: frames written to {}", out.display());
}

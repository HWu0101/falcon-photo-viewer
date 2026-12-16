//! The clean-up's glass pictures (23 November 2026, `BRIEF-CL-GI-every-glass-picture-through-the-one-piece.md` in the
//! round's folder), pictures only (`FALCON_LOOK_GLASSPICS=<folder>`): the REAL main window, drawn offscreen by the
//! patched renderer at 100, 125 and 175 %, in legacy blur and with the new glass chosen, in the states that draw a
//! surface's glass picture or a "dark glass 55" label pill and that no other lane draws:
//!
//! - `today`: the develop panel and the EXIF panel opened (Panels at Today's), each with its glass;
//! - `today-min`: both minimised (the magnifier stub and the "i" stub), each with its glass;
//! - `pills`: the left and the right pill, each with its glass;
//! - `float`: two floating EXIF panels, each with its glass;
//! - `loading`: the stage's "Loading…" pill over its scrim;
//! - `scanning`: the "Scanning folder…" pill;
//! - `compare-loading`: A/B Compare with both halves' "Loading…" pills and, both halves pinned, the hint under the bar;
//! - `hover-loading`: the Review panel's mouse-over card with its "Loading…" pill;
//! - the two 40 px stubs in the states `today-min` leaves out (the clean-up's step 1.4 (f), `CornerStub`): each under
//!   the pointer with the row "Under the pointer" at Solid (`min-hover-mag`, `min-hover-info`) and at Snap
//!   (`min-hover-mag-snap`, `min-hover-info-snap`); the "i" stub in A/B Compare, its glass through the real backdrop
//!   (`compare-min`); the "i" stub revealed at the corner while the info panel is off (`info-revealed`);
//! - the three panels' title rows in the states `today` and `float` leave out (the clean-up's step 1.4 (g), the one
//!   panel title row `PanelHeader`): the info panel in its Simple and Full views (`info-simple`, `info-full`); the
//!   develop panel's colour chip long enough to be cut short (`chip-long`) and so while converting (`chip-converting`);
//!   the pointer on each part of each row: the chip, with its note above the panel (`hover-chip`), the develop panel's
//!   minimise (`hover-rawmin`), the photo's name (`hover-name`), the info panel's "more", chevron and minimise
//!   (`hover-more`, `hover-chevron`, `hover-infomin`), the floating panel's name, pin and close (`hover-fxname`,
//!   `hover-fxpin`, `hover-fxclose`); and the floating panel in the middle of a drag by its name (`float-drag`). The
//!   pointer is placed from the panel's own rectangle (`row_point`), so the same place is pressed whatever the row's
//!   parts are named.
//!
//! The glass canvases are a generated picture with detail at every pixel, and every slot names a tile away from the
//! canvas's corner (each panel its own), so a tile cut or placed a pixel off changes the frame. Run once at a commit
//! before a change that must not change the look and once after it, and compare the two folders byte for byte. It
//! checks nothing itself. (The fullscreen cull card's glass is not drawn: with the new glass chosen the fullscreen line
//! takes the card's place, so that picture is never mounted.)

use super::*;
use falcon_ui::{ExifRow, FloatExifPanel, GlassRect, GlassSlot};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALES: [f32; 3] = [1.0, 1.25, 1.75];
const STATES: [&str; 28] = [
    "today",
    "today-min",
    "pills",
    "float",
    "loading",
    "scanning",
    "compare-loading",
    "hover-loading",
    "min-hover-mag",
    "min-hover-info",
    "min-hover-mag-snap",
    "min-hover-info-snap",
    "compare-min",
    "info-revealed",
    "info-simple",
    "info-full",
    "chip-long",
    "chip-converting",
    "hover-chip",
    "hover-rawmin",
    "hover-name",
    "hover-more",
    "hover-chevron",
    "hover-infomin",
    "hover-fxname",
    "hover-fxpin",
    "hover-fxclose",
    "float-drag",
];

/// The title rows' states (step 1.4 (g)).
fn row_state(state: &str) -> bool {
    state.starts_with("info-s") || state.starts_with("info-f") || state.starts_with("chip-") || (state.starts_with("hover-") && state != "hover-loading") || state == "float-drag"
}

/// The floating panels' states (two panels, as `float`).
fn floats(state: &str) -> bool {
    state == "float" || state == "float-drag" || state.starts_with("hover-fx")
}

/// Where the pointer goes in a title-row state: a point of the panel's header row, from the panel's own rectangle (the
/// host-level id, which names the panel whatever its row's parts are called). The row starts at the panel's padding
/// (12 px in the develop panel, 16 px in the two info panels) and is 28 px tall; its buttons are 28 px wide, flush
/// right, 2 px apart in the two info panels; the name or the chip starts at the row's left.
fn row_point(ui: &MainWindow, state: &str) -> Option<slint::LogicalPosition> {
    let (id, pad, from_right) = match state {
        "hover-chip" => ("MainWindow::rawpanel", 12.0, None),
        "hover-rawmin" => ("MainWindow::rawpanel", 12.0, Some(0.0)),
        "hover-name" => ("MainWindow::exifpanel", 16.0, None),
        "hover-infomin" => ("MainWindow::exifpanel", 16.0, Some(0.0)),
        "hover-chevron" => ("MainWindow::exifpanel", 16.0, Some(30.0)),
        "hover-more" => ("MainWindow::exifpanel", 16.0, Some(60.0)),
        "hover-fxname" | "float-drag" => ("MainWindow::fxp", 16.0, None),
        "hover-fxclose" => ("MainWindow::fxp", 16.0, Some(0.0)),
        "hover-fxpin" => ("MainWindow::fxp", 16.0, Some(30.0)),
        _ => return None,
    };
    let e = E::find_by_element_id(ui, id).next().unwrap_or_else(|| panic!("{id} is drawn"));
    let (p, z) = (e.absolute_position(), e.size());
    let y = p.y + pad + 14.0;
    Some(match from_right {
        // The middle of the button that many px left of the last one.
        Some(d) => slint::LogicalPosition::new(p.x + z.width - pad - 14.0 - d, y),
        // On the name: 40 px in (the floating panel's drag point, `float_drag_probe::header_point`), 4 px into a chip.
        None if id == "MainWindow::fxp" => slint::LogicalPosition::new(p.x + pad + 40.0, y),
        None => slint::LogicalPosition::new(p.x + pad + 4.0, y),
    })
}

/// Three frames with the clock moved a minute between them (every animation over), then the last frame's pixels.
fn settle(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    px
}

/// The surface's slot, planned for its live rectangle `g`: tile `k` of the canvas (each surface its own place in it),
/// cut to the rectangle's size in real pixels and drawn where the rectangle is.
/// A photo-fed panel's slot over the stand-in canvas: drawn for its host's report to the glass registry (`row`; window
/// px, as `glass_trial::slot_for` says it), its tile `k` placed at the panel's place in the stage.
fn scene_slot(ui: &MainWindow, row: usize, scale: f32, k: i32) -> GlassSlot {
    let w = glass_registry::reports(ui, [row])[0].rect.clone();
    GlassSlot { fx: w.x, fy: w.y, fw: w.w, fh: w.h, ..slot(stage_rect(ui, row), scale, k) }
}

fn slot(g: GlassRect, scale: f32, k: i32) -> GlassSlot {
    GlassSlot {
        on: true,
        fx: g.x,
        fy: g.y,
        fw: g.w,
        fh: g.h,
        clip_x: 11 + 37 * k,
        clip_y: 7 + 23 * k,
        clip_w: (g.w * scale).round() as i32,
        clip_h: (g.h * scale).round() as i32,
        x: g.x,
        y: g.y,
        w: g.w,
        h: g.h,
        gen: 1,
    }
}

fn rows(n: usize) -> slint::ModelRc<ExifRow> {
    let v: Vec<ExifRow> = (0..n).map(|i| ExifRow { k: format!("Key {i}").into(), v: format!("Value {}", i * 7).into() }).collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

/// The window in `state`, the look chosen, its glass slots planned for the surfaces' rectangles; the frame's pixels.
fn frame(gpu: &Gpu, scale: f32, glass: bool, state: &str) -> (Vec<u8>, (u32, u32)) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    let canvas = picture(1600, 1200, 77);
    ui.set_glass_canvas(canvas.clone());
    glass_registry::set_canvas(ui, canvas);
    ui.set_glass_on(glass);
    let stubs = state.starts_with("min-hover") || state == "today-min";
    ui.set_glass_under(if state.ends_with("-snap") { 2 } else { 0 });
    ui.set_glass_pills(state == "pills");
    ui.set_info_open(state != "info-revealed");
    ui.set_info_view(match state {
        "info-simple" => 0,
        "info-full" => 2,
        _ => 1,
    });
    ui.set_info_min(stubs || matches!(state, "pills" | "compare-min"));
    ui.set_raw_open(true);
    ui.set_raw_min(stubs);
    match state {
        s if floats(s) => {
            let panels = vec![
                FloatExifPanel { name: "generated-1.jpg".into(), pinned: false, x: 140.0, y: 120.0, rows: rows(9) },
                FloatExifPanel { name: "generated-2.jpg".into(), pinned: true, x: 520.5, y: 210.25, rows: rows(14) },
            ];
            ui.set_float_exif(slint::ModelRc::new(slint::VecModel::from(panels)));
        }
        "loading" => {
            ui.set_cur_loading(true);
            ui.set_stage_stale(true);
        }
        "scanning" => ui.set_scanning(true),
        "compare-min" => ui.set_compare(true),
        "info-revealed" => ui.set_info_revealed(true),
        "compare-loading" => {
            ui.set_compare(true);
            ui.set_cmp_loading_a(true);
            ui.set_cmp_loading_b(true);
            ui.set_pin_a(true);
            ui.set_pin_b(true);
            ui.set_cmp_bothpin_hint(true);
        }
        "hover-loading" => {
            ui.set_sel_open(true);
            ui.set_hover_to_preview(true);
            ui.set_sel_preview_shown(true);
            ui.set_sel_preview_loading(true);
            ui.set_sel_preview_w(300.0);
            ui.set_sel_preview_h(220.0);
            ui.set_sel_hover_cy(400.0);
        }
        _ => {}
    }
    // The title rows' states (step 1.4 (g)): a photo's name on the info panel, and the develop panel's chip long enough to
    // be cut short, converting in two of them, with its note for the pointer.
    if state.starts_with("info-") || matches!(state, "hover-name" | "hover-more" | "hover-chevron" | "hover-infomin") {
        ui.set_info_name("generated-photo-0001.jpg".into());
    }
    if matches!(state, "chip-long" | "chip-converting" | "hover-chip") {
        ui.set_cs_chip("Adobe RGB (1998) → Custom display profile".into());
        ui.set_cs_converting(state != "chip-long");
        ui.set_cs_note("A generated note: this photo is converted from Adobe RGB to the display's own colours.".into());
    }
    let mut px = settle(gpu, &r);
    if let Some(at) = row_point(ui, state) {
        if state == "float-drag" {
            // Pressed on the name and moved 37.5 px right and 21.25 px down, not released: the panel in the middle of its drag.
            r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: at });
            r.adapter.window.dispatch_event(WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left });
            let to = slint::LogicalPosition::new(at.x + 37.5, at.y + 21.25);
            r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: to });
        } else {
            r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: at });
        }
        px = settle(gpu, &r);
    }
    if state.starts_with("min-hover") {
        // The pointer on the middle of the stub (the window's 40 px element), then every fade over.
        let id = if state.starts_with("min-hover-mag") { "MainWindow::magstub" } else { "MainWindow::infostub" };
        let e = E::find_by_element_id(ui, id).next().unwrap_or_else(|| panic!("{id} is drawn"));
        let (p, z) = (e.absolute_position(), e.size());
        let at = slint::LogicalPosition::new(p.x + z.width / 2.0, p.y + z.height / 2.0);
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: at });
        px = settle(gpu, &r);
    }
    if glass && state == "compare-min" {
        // The real backdrop's slot is in window px: the stub's stage rectangle moved by the stage's place.
        let w = glass_registry::report(ui, glass_registry::GlassId::InfoStub).rect;
        glass_registry::set_slot(ui, glass_registry::GlassId::InfoStub, slot(w, scale, 3));
        px = settle(gpu, &r);
    }
    if glass && (stubs || matches!(state, "today" | "pills" | "float" | "info-revealed") || row_state(state)) {
        ui.set_glass_raw(scene_slot(ui, glass_registry::SceneHost::Raw.index(), scale, 0));
        ui.set_glass_info(scene_slot(ui, glass_registry::GlassId::Info.index(), scale, 1));
        ui.set_glass_mag(scene_slot(ui, glass_registry::SceneHost::MagStub.index(), scale, 2));
        ui.set_glass_istub(scene_slot(ui, glass_registry::GlassId::InfoStub.index(), scale, 3));
        ui.set_glass_lpill(scene_slot(ui, glass_registry::SceneHost::LeftPill.index(), scale, 4));
        ui.set_glass_rpill(scene_slot(ui, glass_registry::GlassId::RightPill.index(), scale, 5));
        for (k, id) in [(6, glass_registry::GlassId::FloatExif0), (7, glass_registry::GlassId::FloatExif1)] {
            glass_registry::set_slot(ui, id, slot(glass_registry::report(ui, id).rect, scale, k));
        }
        // The colour space's note, whichever of its two hosts shows (one at a time), at the same tile.
        for (shown, id) in [(ui.get_cs_note_stage(), glass_registry::GlassId::NoteStage), (ui.get_cs_note_fs(), glass_registry::GlassId::NoteFs)] {
            if shown {
                glass_registry::set_slot(ui, id, slot(glass_registry::report(ui, id).rect, scale, 8));
            }
        }
        px = settle(gpu, &r);
    }
    r.ui.hide().ok();
    (px, phys)
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the pictures' folder");
    for &scale in &SCALES {
        for glass in [false, true] {
            for state in STATES {
                let (px, phys) = frame(gpu, scale, glass, state);
                let look = if glass { "glass" } else { "legacy" };
                let key = format!("{}x{}@{scale}-{look}-{state}", phys.0, phys.1);
                std::fs::write(out.join(format!("{key}.rgba")), &px).expect("write a frame");
                println!("GLASSPICS {key} {:016x}", fnv(&px));
            }
        }
    }
}

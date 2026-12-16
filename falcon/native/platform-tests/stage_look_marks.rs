//! THE BLUE GLOW ON NEW PHOTOS AND THE "COPY PATH" ROW: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_MARKS=<folder>`,
//! 30 November 2026). It checks nothing. The real main window drawn offscreen at 150 %, the Library over a row of five
//! tiles of real photos (`FALCON_LOOK_MARKS_COVERS=<folder>`: covers made from the approved test set, `c<NN>.rgba`,
//! 240 x 160 each) at the roll's medium size and its 4 px gaps, drawn by the roll's own pass; the middle tile is the
//! subject, its band and glow made by the app's own code (`roll_frames.rs`, compiled in here: `look`, `with_new`,
//! `Drawn::put`) and the halos by the pass's `with_glows`, as `roll_picture.rs` makes them:
//! - `tiles-<look>-<state>`: an ordinary tile, a selected tile, the current photo, and a NEW tile at four moments of
//!   its glow (start, the first swell, mid fade, almost gone), in the new glass and in legacy blur;
//! - `breath-<ms>`: the NEW tile through its first breath, every 100 ms (the new glass);
//! - `menu-legacy`: the photo menu opened by a real right press on a Library tile, in legacy blur, over the Library's
//!   empty ground (a plain colour, so the menu's frost, which this lane does not run, would show that same colour: the
//!   frame is the app's exactly), with `menu-legacy.menu` (its panel and every row, in real pixels).
//!
//! No new-glass menu is drawn: the menus' glass is drawn for the owner by the Python real glass only, never by a lane.
//! Each frame is raw RGBA (`<name>.rgba`) with `<name>.txt`: the frame's width and height in real pixels, then the
//! subject's cell (x, y, w, h in real pixels) for the tiles.
//!
//! The glow's moments follow `roll_new_glow.rs` `strength` (its rows pin it): the rim fades over `LIFE` as half a
//! cosine, the glow breathes inside that fade, from nothing, full at every half breath.

use super::*;
use falcon_gpu::roll::{with_glows, Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use slint::platform::PointerEventButton;
use std::collections::HashMap; // `roll_frames.rs` (its `use super::*`)
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;
// The tiles' frames, the app's own: `look`, `with_new`, `Drawn::put`, `Tokens::theme` (the fades are not used here).
#[path = "../src/roll_frames.rs"]
#[expect(dead_code, reason = "the lane draws settled frames: the fades (`Frames`) of the app file are compiled in with it but not used")]
mod frames;

// What `roll_frames.rs` reads from its home (`roll_picture.rs`): its colour helper, and Slint's easing curve for the fades
// (not linked here; the fades are not used: a straight line stands for it).
fn rgba(c: slint::Color) -> [f32; 4] {
    [c.red(), c.green(), c.blue(), c.alpha()].map(|v| f32::from(v) / 255.0)
}
#[allow(dead_code, reason = "read only by the fades of `roll_frames.rs`, which the lane does not use")]
mod i_slint_core {
    pub mod animations {
        pub enum EasingCurve {
            CubicBezier([f32; 4]),
        }
        pub fn easing_curve(_: &EasingCurve, p: f32) -> f32 {
            p
        }
    }
}

const COVER: (u32, u32) = (240, 160);
const SCALE: f32 = 1.5;
/// `roll_new_glow.rs`: a glow's whole life and one breath, in milliseconds.
const LIFE: f32 = 3000.0;
const BREATH: f32 = 1000.0;

#[derive(Clone, Copy)]
enum Subject {
    Plain,
    Chosen,
    Current,
    New(u32),
}

const STATES: [(&str, Subject); 7] = [
    ("ordinary", Subject::Plain),
    ("selected", Subject::Chosen),
    ("current", Subject::Current),
    ("new-start", Subject::New(0)),
    ("new-swell", Subject::New(500)),
    ("new-mid", Subject::New(1500)),
    ("new-late", Subject::New(2500)),
];

/// `roll_new_glow::strength`.
fn strength(t: u32) -> frames::Glow {
    let fade = 0.5 * (1.0 + (std::f32::consts::PI * t as f32 / LIFE).cos());
    let breath = 0.5 * (1.0 - (std::f32::consts::TAU * t as f32 / BREATH).cos());
    frames::Glow { rim: fade, glow: fade * breath }
}

fn covers(dir: &Path) -> Vec<Vec<u8>> {
    let want = (COVER.0 * COVER.1 * 4) as usize;
    let mut out = Vec::new();
    while let Ok(px) = std::fs::read(dir.join(format!("c{:02}.rgba", out.len()))) {
        assert_eq!(px.len(), want, "a cover is 240 x 160 RGBA");
        out.push(px);
    }
    assert!(out.len() >= 5, "five covers in FALCON_LOOK_MARKS_COVERS");
    out
}

/// The roll's picture: `n` tiles in a row at the roll's medium size (154 x 102 app px) and its 4 px gaps, 40 px in from
/// the roll's left and 40 px under its top, covers from `first`; the tile `subject` (if any) in that state, the others
/// ordinary. The tiles' cells in real pixels, in the roll's picture.
fn roll(gpu: &Gpu, r: &Rig, n: usize, first: usize, subject: Option<(usize, Subject)>, covers: &[Vec<u8>]) -> (Image, Vec<[f32; 4]>) {
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * SCALE).round() as u32, (size.height * SCALE).round() as u32];
    let top = r.ui.get_under_top() + 40.0;
    let (cw, ch, gap) = (154.0f32, 102.0f32, 4.0f32);
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let tokens = frames::Tokens::theme(&r.ui);
    let mut instances = Vec::new();
    let mut cells = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let x = 40.0 + i as f32 * (cw + gap);
        let cell = [(x * SCALE).round(), (top * SCALE).round(), (cw * SCALE).round(), (ch * SCALE).round()];
        let reservation = store.slots.reserve(key.0, key.1).expect("picture slot");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
            &covers[(first + i) % covers.len()],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(COVER.0 * 4), rows_per_image: Some(COVER.1) },
            wgpu::Extent3d { width: COVER.0, height: COVER.1, depth_or_array_layers: 1 },
        );
        let mut inst = Instance {
            cell,
            photo: [0.0, 0.0, cell[2], cell[3]],
            uv: store.image_uv(reservation, [COVER.0, COVER.1]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            tier: Tier::Medium as u32,
            ..Default::default()
        };
        if let Some((_, state)) = subject.filter(|(at, _)| *at == i) {
            let facts = frames::Facts { chosen: matches!(state, Subject::Chosen), current: matches!(state, Subject::Current), ..Default::default() };
            // `Drawn::of`, the band a settled tile draws (`Frames::value` at rest).
            let look = frames::look(facts, &tokens);
            let on = look.width > 0.0 && look.band[3] > 0.0;
            let mut drawn = frames::Drawn { band: look.band, width: if on { look.width } else { 0.0 }, presence: if on { 1.0 } else { 0.0 }, glow: look.glow, blue: false };
            if let Subject::New(t) = state {
                drawn = frames::with_new(drawn, facts, strength(t), &tokens);
            }
            drawn.put(&mut inst);
            if facts.current {
                inst.current = 1;
                inst.outline_opacity = 1.0;
            }
        }
        cells.push(cell);
        instances.push(inst);
    }
    let all = with_glows(&mut instances, SCALE);
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, SCALE, production::Palette::theme(&r.ui)).expect("the app's badge page");
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    // `roll_picture.rs`: the cell fill (`cell_fill`), the accent (`Palette::theme`'s) and the new photos' blue.
    let t = r.ui.global::<Theme>();
    let cell_fill = if r.ui.get_glass_on() { [0.0, 0.0, 0.0, 0.32] } else { rgba(t.get_roll_side_legacy()) };
    let style = Style { scale: SCALE, cell_fill, accent: rgba(t.get_accent()), glow_new: tokens.glow_new };
    let target = pass.encode(&gpu.queue, &mut enc, device, style, &all, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    (Image::try_from(target).expect("the Library's texture"), cells)
}

/// A rig of `logical` app px at 150 % with the Library shown (Folder), in the look asked.
fn library(gpu: &Gpu, logical: (f32, f32), glass: bool) -> (Rig, State) {
    let phys = ((logical.0 * SCALE) as u32, (logical.1 * SCALE) as u32);
    let r = rig(gpu, SCALE, phys);
    r.ui.set_motion_ui(false);
    r.ui.set_glass_on(glass);
    r.ui.set_stage_under_on(glass);
    r.ui.set_library_view(true);
    let state = State { name: "marks", film: false, ..BASE };
    let _ = r.draw(gpu, &state);
    (r, state)
}

fn save(out: &Path, name: &str, px: &[u8], r: &Rig, cell: Option<[f32; 4]>) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
    let phys = r.target.size();
    let mut text = format!("{} {}\n", phys.width, phys.height);
    if let Some(c) = cell {
        let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
        let at = image.absolute_position();
        text += &format!("{} {} {} {}\n", (at.x * SCALE).round() + c[0], (at.y * SCALE).round() + c[1], c[2], c[3]);
    }
    std::fs::write(out.join(format!("{name}.txt")), text).expect("its size");
}

fn tiles(gpu: &Gpu, out: &Path, covers: &[Vec<u8>]) {
    for (look, glass) in [("new-glass", true), ("legacy-blur", false)] {
        let (r, state) = library(gpu, (1000.0, 360.0), glass);
        for (name, subject) in STATES {
            let (picture, cells) = roll(gpu, &r, 5, 0, Some((2, subject)), covers);
            r.ui.set_roll_picture(picture);
            let _ = r.draw(gpu, &state);
            save(out, &format!("tiles-{look}-{name}"), &r.draw(gpu, &state), &r, Some(cells[2]));
        }
        if glass {
            for ms in (0..=1000).step_by(100) {
                let (picture, cells) = roll(gpu, &r, 5, 0, Some((2, Subject::New(ms))), covers);
                r.ui.set_roll_picture(picture);
                let _ = r.draw(gpu, &state);
                save(out, &format!("breath-{ms:04}"), &r.draw(gpu, &state), &r, Some(cells[2]));
            }
        }
        r.ui.hide().ok();
    }
}

fn menu(gpu: &Gpu, out: &Path, covers: &[Vec<u8>]) {
    let (r, state) = library(gpu, (1400.0, 1250.0), false);
    let (picture, cells) = roll(gpu, &r, 3, 2, None, covers);
    r.ui.set_roll_picture(picture);
    // The roll's populate, as the app's (`roll_menu.rs`) publishes it for one photo (`stage_look_b5menu.rs`'s).
    let ui = r.ui.as_weak();
    r.ui.on_roll_tile_menu(move |_, _, _, _| { if let Some(ui) = ui.upgrade() { super::stage_look_b5menu::facts(&ui, false, true); } true });
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let at = image.absolute_position();
    let c = cells[2];
    // A right press on the last tile's right part: the menu opens to its right, over the roll's empty ground.
    let pointer = slint::LogicalPosition::new(at.x + (c[0] + c[2] * 0.8) / SCALE, at.y + (c[1] + c[3] * 0.5) / SCALE);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: pointer });
    r.adapter.window.dispatch_event(WindowEvent::PointerPressed { position: pointer, button: PointerEventButton::Right });
    r.adapter.window.dispatch_event(WindowEvent::PointerReleased { position: pointer, button: PointerEventButton::Right });
    assert!(r.ui.get_ctx_open(), "the menu opened on the roll tile");
    // The pointer moved off the menu (no row under it).
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(at.x + 20.0, 1200.0) });
    let _ = r.draw(gpu, &state);
    let px = r.draw(gpu, &state);
    save(out, "menu-legacy", &px, &r, None);
    let d = |v: f32| (v * SCALE).round() as i64;
    let mut m = String::new();
    if let Some(p) = E::find_by_element_id(&r.ui, "MainWindow::ctxmenu").next().and_then(|m| m.query_descendants().match_id("MenuPanel::panel").find_first()) {
        let (a, s) = (p.absolute_position(), p.size());
        m += &format!("panel {} {} {} {}\n", d(a.x), d(a.y), d(s.width), d(s.height));
    }
    let mut rows: Vec<(f32, String)> = Vec::new();
    for e in E::find_by_element_type_name(&r.ui, "MenuGlyph") {
        let (a, s) = (e.absolute_position(), e.size());
        if s.width >= 1.0 {
            rows.push((a.y, format!("glyph {} {} {} {}\n", d(a.x), d(a.y), d(s.width), d(s.height))));
        }
    }
    for e in E::find_by_element_type_name(&r.ui, "MenuItem") {
        let (a, s) = (e.absolute_position(), e.size());
        let words = e.accessible_label().map(|l| l.to_string()).unwrap_or_default();
        rows.push((a.y, format!("row {} {} {} {}|{words}\n", d(a.x), d(a.y), d(s.width), d(s.height))));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, line) in rows {
        m += &line;
    }
    std::fs::write(out.join("menu-legacy.menu"), m).expect("its menu");
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let dir = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_MARKS_COVERS").expect("FALCON_LOOK_MARKS_COVERS: the covers' folder"));
    let covers = covers(&dir);
    tiles(gpu, out, &covers);
    menu(gpu, out, &covers);
    println!("MARKS: frames written to {}", out.display());
}

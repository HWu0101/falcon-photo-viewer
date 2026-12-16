//! THE TITLE BAR'S FOLDER MENU: WHAT ITS OPENING COSTS A FRAME (`FALCON_LOOK_LAG12_COST=<folder>`, lag12, 2 December
//! 2026; the owner's report, finding 2: "The title bar's folder menu builds all its rows at once, and again on every
//! open"). It checks nothing. The real window drawn offscreen on the graphics card at the owner's size (a 4K screen at
//! 150 %), a photo open five folders deep, and the menu of the "›" after "2026" holding 82 and then 150 folders, made
//! from the rows the real folder facts service gave the real wiring (`<folder>/rows-long.txt` and its pictures, written
//! by `row_menu_wiring_tests::dump_the_rows_for_the_sheet`), each folder its own name and picture.
//!
//! THE ROWS ARE GIVEN TO THE WINDOW AS `row_menu.rs` GIVES THEM: only the folders near the menu's view (as many as the
//! window is tall, four more each way, around the marked row), the room of the others as `row-menu-before` and
//! `row-menu-after`. The menu is opened as the window's `row-menu` handler opens it (its folder, open: a
//! release build has no element ids to find the "›" by). Timed, each from the opening (or the write) to the graphics
//! card's end of the frame (the device polled to idle), and its part before the frame is handed to the card: an
//! opening with no row and with 10 rows; the FIRST opening, every row held with its name alone (as a menu opens after
//! the pointer rested on the folder: its counts, marks and pictures come after the press); every row's facts in one
//! frame (the most a tick can bring); the same facts written again (as a later opening's answers write them); a LATER
//! opening, the rows whole; and the frames after each. In the new glass and, the menu's markup alone opened, in legacy
//! blur (there the bar has no folder row, so no person opens it there). Printed with the layers the renderer drew in
//! that frame and the graphics programs it made.

use super::stage_look_rowmenu::{crumbs, rows, slots, window, Shot};
use glass_registry::GlassId;
use super::*;
use crate::title_row;
use falcon_ui::FolderLine;
use slint::{Model, ModelRc, VecModel};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

/// `row_menu.rs`'s numbers: the rows' pitch and the rows held beyond the view each way.
const PITCH: f32 = 44.0;
const MARGIN: usize = 4;

/// The rows `row_menu::near_view` holds for a menu that has not said where it stands (it opens on the marked row).
fn near(total: usize, open_at: usize, window_h: f32) -> std::ops::Range<usize> {
    let n = ((window_h / PITCH).ceil().max(1.0) as usize + 2 * MARGIN).min(total);
    let first = open_at.saturating_sub(n / 2).min(total - n);
    first..first + n
}

/// One frame's figures: its time from `change` to the graphics card's end, the part of it on the interface thread (until
/// the frame is handed to the graphics card), the layers drawn and the programs made.
#[derive(Clone, Copy)]
struct Took {
    ms: f64,
    cpu: f64,
    layers: u64,
    programs: u64,
}

/// One frame: the clock 16 ms on, `change`, the glass planned as the app plans it, drawn.
fn frame(gpu: &Gpu, s: &Shot, change: impl FnOnce()) -> Took {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    title_row::tick(&s.r.ui, None, None);
    let (l0, p0) = (i_slint_renderer_femtovg::layer_stats().rendered, i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled());
    let t0 = Instant::now();
    change();
    // Legacy blur plans no glass: its menus show their frost.
    let glass = s.r.ui.get_glass_on();
    if glass {
        slots(&s.r, s.ids);
    }
    s.lane.edge.before(&s.r.ui, glass);
    s.r.adapter.renderer.render_to_texture(&s.r.target).expect("render");
    s.lane.edge.after();
    let cpu = t0.elapsed().as_secs_f64() * 1e3;
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let _ = s.lane.edge.edge.borrow_mut().collect(true);
    Took {
        ms,
        cpu,
        layers: i_slint_renderer_femtovg::layer_stats().rendered - l0,
        programs: i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled() - p0,
    }
}

fn say(what: &str, f: &[Took]) -> String {
    let v: Vec<String> = f
        .iter()
        .map(|t| format!("{:.2} ms, {:.2} before the card ({} layers{})", t.ms, t.cpu, t.layers, if t.programs > 0 { format!(", {} programs made", t.programs) } else { String::new() }))
        .collect();
    format!("{what}: {}", v.join("; "))
}

/// A row with the name alone (its facts not yet arrived).
fn bare(l: &FolderLine) -> FolderLine {
    FolderLine { name: l.name.clone(), path: l.path.clone(), open: l.open, readable: l.readable, own: l.own, ..Default::default() }
}

/// The same row as a fresh answer makes it today: the same facts, a new marks list and a new picture of the same
/// pixels (`row_menu::State::apply`).
fn again(l: &FolderLine) -> FolderLine {
    let marks: Vec<_> = l.marks.iter().collect();
    let thumb = l.thumb.to_rgba8().map_or_else(Image::default, Image::from_rgba8);
    FolderLine { marks: ModelRc::new(VecModel::from(marks)), thumb, ..l.clone() }
}

/// `n` folders made from the dumped rows (the window held only those near its view): each its own name, path and
/// picture (the app makes one `Image` a row), the row at `open_at` the marked one.
fn folders(dumped: &[FolderLine], n: usize, open_at: usize) -> Vec<FolderLine> {
    (0..n)
        .map(|i| {
            let l = &dumped[i % dumped.len()];
            let thumb = l.thumb.to_rgba8().map_or_else(Image::default, Image::from_rgba8);
            FolderLine { name: format!("{} {i:03}", l.name).into(), path: format!("{}-{i:03}", l.path).into(), open: i == open_at, thumb, ..l.clone() }
        })
        .collect()
}

pub fn run(gpu: &Gpu, data: &Path) {
    let (dumped, _, _) = rows(data, "long");
    let photo = super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white);
    for (label, n, open_at) in [("82 folders", 82usize, 41usize), ("150 folders", 150, 75)] {
        let all = folders(&dumped, n, open_at);
        let names = crumbs(&["Photos", "2026", "2026-06-14 Harbour", "100CANON"], Some("IMG_1017.JPG"));
        for glass in [true, false] {
            let look = if glass { "the new glass" } else { "legacy blur" };
            let s = window(gpu, (2560, 1440), 1, false, &names, &photo);
            let ui = &s.r.ui;
            let menu_path = ui.get_tb_row().iter().find(|it| it.text == "2026").map(|it| it.path).expect("the folder 2026");
            // Opened as the window's `row-menu` handler opens it (a release build has no element ids to find the "›"
            // by; the press's own handler is a few property writes): the menu's folder, under the bar.
            if !glass {
                // Legacy blur: its bar has no folder row; the menu's markup alone.
                ui.set_glass_on(false);
            }
            ui.set_row_menu_x(600.0);
            ui.set_row_menus_y(3.0);
            let _ = s.frames(true);
            let open = || {
                ui.set_row_menu_path(menu_path.clone());
                ui.set_row_menu_open(true);
            };
            let span = near(all.len(), open_at, 1440.0);
            let model = Rc::new(VecModel::<FolderLine>::default());
            ui.set_row_menu_rows(ModelRc::from(model.clone()));
            let mut out: Vec<String> = Vec::new();
            out.push(format!("{} rows held of {}", span.len(), all.len()));
            out.push(say("still", &(0..3).map(|_| frame(gpu, &s, || {})).collect::<Vec<_>>()));
            // The pieces of an opening: the menu with no row, with 10 rows (names alone), and the menu as it first
            // opens (every row held, names alone); each closed again after it.
            let place = |rows: &[FolderLine], before: usize, after: usize, at: i32| {
                model.set_vec(rows.to_vec());
                ui.set_row_menu_before(before as f32 * PITCH);
                ui.set_row_menu_after(after as f32 * PITCH);
                ui.set_row_menu_open_at(at);
            };
            let ten = (open_at - 5)..(open_at + 5);
            for (what, rows, before, after, at) in [
                ("an opening with no row", Vec::new(), 0, 0, -1),
                ("an opening with 10 rows, names alone", all[ten.clone()].iter().map(bare).collect(), ten.start, all.len() - ten.end, open_at as i32),
                ("THE FIRST OPENING (every row held, names alone)", all[span.clone()].iter().map(bare).collect(), span.start, all.len() - span.end, open_at as i32),
            ] {
                let t = frame(gpu, &s, || {
                    place(&rows, before, after, at);
                    open();
                });
                assert!(ui.get_row_menu_open(), "{look}: the menu opened");
                let next: Vec<_> = (0..2).map(|_| frame(gpu, &s, || {})).collect();
                out.push(format!("{}; then {}", say(what, &[t]), say("", &next)));
                if rows.len() < span.len() {
                    frame(gpu, &s, || ui.set_row_menu_open(false));
                    frame(gpu, &s, || {});
                }
            }
            // Every row's facts in one frame (the most a tick can bring).
            let facts = frame(gpu, &s, || {
                for (slot, l) in all[span.clone()].iter().enumerate() {
                    model.set_row_data(slot, l.clone());
                }
            });
            out.push(format!("{}; then {}", say("every row's facts at once", &[facts]), say("", &(0..2).map(|_| frame(gpu, &s, || {})).collect::<Vec<_>>())));
            // The same facts written again, as today's fresh answers to a later opening write them.
            let same = frame(gpu, &s, || {
                for slot in 0..model.row_count() {
                    let l = model.row_data(slot).expect("a row");
                    model.set_row_data(slot, again(&l));
                }
            });
            out.push(format!("{}; then {}", say("the same facts written again", &[same]), say("", &(0..2).map(|_| frame(gpu, &s, || {})).collect::<Vec<_>>())));
            // Closed, and opened again twice: the rows whole.
            for k in 0..2 {
                let close = frame(gpu, &s, || ui.set_row_menu_open(false));
                frame(gpu, &s, || {});
                let t = frame(gpu, &s, open);
                let next: Vec<_> = (0..2).map(|_| frame(gpu, &s, || {})).collect();
                out.push(format!("{}; {}; then {}", say(&format!("closed {k}"), &[close]), say(&format!("A LATER OPENING {k} (rows whole)"), &[t]), say("", &next)));
            }
            // The later opening's pieces: the rows whole but without their pictures, without their marks, without both.
            let whole: Vec<FolderLine> = all[span.clone()].to_vec();
            let no_pic = |l: &FolderLine| FolderLine { thumb: Image::default(), thumb_valid: false, ..l.clone() };
            let no_marks = |l: &FolderLine| FolderLine { marks: ModelRc::default(), ..l.clone() };
            for (what, rows) in [
                ("a later opening, the rows without their pictures", whole.iter().map(no_pic).collect::<Vec<_>>()),
                ("a later opening, the rows without their marks", whole.iter().map(no_marks).collect()),
                ("a later opening, the rows without both", whole.iter().map(|l| no_marks(&no_pic(l))).collect()),
                ("a later opening, the rows whole", whole.clone()),
            ] {
                frame(gpu, &s, || ui.set_row_menu_open(false));
                model.set_vec(rows);
                frame(gpu, &s, || {});
                let t = frame(gpu, &s, open);
                out.push(say(what, &[t]));
            }
            for line in out {
                println!("LAG12-MENU {label}, {look}, 3840x2160@1.5: {line}");
            }
            ui.set_row_menu_open(false);
            s.end();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// THE MENU'S OPENINGS AND CLOSINGS, FRAME BY FRAME (`FALCON_LOOK_LAG12_SEQ=<out folder>`, with
// `FALCON_LOOK_LAG12_COST=<the dumped rows' folder>`). It checks nothing but writes every frame (`seq-NN.rgba`) and
// what a press did (`seq.txt`), so a build before a change and a build after it can be compared byte for byte. The
// new glass, at 4K, 150 %, the menu of "2026" holding 82 folders, opened and closed by the real press and pointer, 16
// ms a frame: open; the pointer on a row; closed by the arrow from there and opened again at once; the list scrolled
// by the wheel; closed as Escape closes it; opened again; a press held on a row while the menu closes, then released;
// opened again; closed by a press beside it; opened again.

fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

fn press(r: &Rig, x: f32, y: f32, down: bool) {
    let position = slint::LogicalPosition::new(x, y);
    let button = slint::platform::PointerEventButton::Left;
    r.adapter.window.dispatch_event(if down { WindowEvent::PointerPressed { position, button } } else { WindowEvent::PointerReleased { position, button } });
}

pub fn sequence(gpu: &Gpu, data: &Path, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let (dumped, _, _) = rows(data, "long");
    let (n, open_at) = (82usize, 41usize);
    let all = folders(&dumped, n, open_at);
    let photo = super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white);
    let names = crumbs(&["Photos", "2026", "2026-06-14 Harbour", "100CANON"], Some("IMG_1017.JPG"));
    let s = window(gpu, (2560, 1440), 1, false, &names, &photo);
    let ui = &s.r.ui;
    let crumbs_pressed = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let log = crumbs_pressed.clone();
    ui.on_title_crumb(move |kind, path| log.borrow_mut().push(format!("{kind} {path}")));
    let span = near(n, open_at, 1440.0);
    ui.set_row_menu_rows(ModelRc::new(VecModel::from(all[span.clone()].to_vec())));
    ui.set_row_menu_before(span.start as f32 * PITCH);
    ui.set_row_menu_after((n - span.end) as f32 * PITCH);
    ui.set_row_menu_open_at(open_at as i32);
    let (ax, ay) = super::stage_look_rowmenu::arrow_of(&s.r, |it| it.text == "2026");
    let mut k = 0usize;
    let mut notes = String::new();
    let mut shot = |what: &str, frames: usize| {
        for _ in 0..frames {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            title_row::tick(ui, None, None);
            if ui.get_row_menu_open() {
                slots(&s.r, s.ids);
            }
            s.lane.edge.before(ui, true);
            s.r.adapter.renderer.render_to_texture(&s.r.target).expect("render");
            s.lane.edge.after();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let _ = s.lane.edge.edge.borrow_mut().collect(true);
            std::fs::write(out.join(format!("seq-{k:02}.rgba")), read_rgba(gpu, &s.r.target)).expect("a frame");
            notes += &format!("{k:02} {what}: open {}\n", ui.get_row_menu_open());
            k += 1;
        }
    };
    shot("at rest", 1);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("opened", 3);
    let g = glass_registry::report(ui, glass_registry::GlassId::RowMenu).rect;
    let (rx, ry) = (g.x + 120.0, g.y + 44.0 * 6.0);
    point(&s.r, rx, ry);
    shot("the pointer on a row", 2);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("closed by its arrow", 2);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("opened again at once", 3);
    point(&s.r, rx, ry);
    s.r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(rx, ry), delta_x: 0.0, delta_y: -300.0 });
    shot("the list scrolled", 3);
    ui.set_row_menu_open(false);
    shot("closed as Escape closes it", 2);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("opened again after a scroll", 3);
    point(&s.r, rx, ry);
    press(&s.r, rx, ry, true);
    shot("a press held on a row", 1);
    ui.set_row_menu_open(false);
    shot("closed while the press is held", 1);
    press(&s.r, rx, ry, false);
    shot("the press released", 2);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("opened again", 3);
    super::stage_look_rowmenu::click(&s.r, g.x + g.w + 200.0, 900.0);
    shot("closed by a press beside it", 2);
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    shot("opened again", 3);
    notes += &format!("folders opened by a press: {:?}\n", crumbs_pressed.borrow());
    std::fs::write(out.join("seq.txt"), &notes).expect("the notes");
    println!("LAG12-SEQ {k} frames written to {}; folders opened by a press: {:?}", out.display(), crumbs_pressed.borrow());
    ui.set_row_menu_open(false);
    s.end();
}

// ---------------------------------------------------------------------------------------------------------------
// THE OWNER'S PICTURE OF THE ACTION ROWS IN A HIGHER FOLDER'S MENU (`FALCON_LOOK_LAG12_SHEET=<out folder>`, with
// `FALCON_LOOK_LAG12_COST=<the dumped rows' folder>`, whose `photo.rgba` and `photo.txt` are the picture shown, as the
// rows lane takes them). The new glass at 4K, 150 %: the menu of "2026" (the open folder's grandparent's parent)
// holding 82 folders, written as the app writes them (the rows near the view and the room of the others), opened by
// its arrow, in the four frames the Python real glass reads (`stage_look_rowmenu::Shot::menu`).

pub fn sheet(gpu: &Gpu, data: &Path, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let (dumped, _, _) = rows(data, "long");
    let (n, open_at) = (82usize, 41usize);
    let all = folders(&dumped, n, open_at);
    let photo = match std::fs::read_to_string(data.join("photo.txt")) {
        Ok(t) => {
            let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
            Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]))
        }
        Err(_) => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white),
    };
    let names = crumbs(&["Photos", "2026", "2026-06-14 Harbour", "100CANON"], Some("IMG_1017.JPG"));
    let s = window(gpu, (2560, 1440), 1, false, &names, &photo);
    let ui = &s.r.ui;
    let span = near(n, open_at, 1440.0);
    ui.set_row_menu_rows(ModelRc::new(VecModel::from(all[span.clone()].to_vec())));
    ui.set_row_menu_before(span.start as f32 * PITCH);
    ui.set_row_menu_after((n - span.end) as f32 * PITCH);
    ui.set_row_menu_open_at(open_at as i32);
    let (ax, ay) = super::stage_look_rowmenu::arrow_of(&s.r, |it| it.text == "2026");
    super::stage_look_rowmenu::click(&s.r, ax, ay);
    ui.set_row_menu_pin_known(true);
    assert!(ui.get_row_menu_open(), "the menu of \"2026\" opened");
    s.menu(out, "glass-menu-higher-82", GlassId::RowMenu);
    println!("LAG12-SHEET frames written to {}", out.display());
    s.end();
}

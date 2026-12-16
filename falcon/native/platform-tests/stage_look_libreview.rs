//! THE REVIEW PANEL OVER THE LIBRARY, in pictures (the clean-up's step 1.7, part B (a), 23 November 2026): the panel the
//! photo view's lane draws over one folder (`stage_look_review.rs`), drawn here while the Library is shown (`rv-lib`), on
//! the REAL main window drawn by the patched renderer. Generated pictures only: the roll's picture under the panel is a
//! generated picture with detail at every pixel (a wrong cut or place changes pixels), the tiles' pictures too.
//!
//! `FALCON_LOOK_LIBREVIEW=<folder>` writes, in legacy blur and in the new glass, at 100 % and 150 %, the whole window as
//! raw RGBA (`libreview-<look>-<percent>-<state>.rgba`, 1400 x 900 logical px) with the panel open over the Library:
//! - `short-two-folders`: five picks from two folders (three, then two: the second folder's row under its line);
//! - `long-top`, `long-middle`, `long-end`: 1300 picks over five folders, at rest, scrolled by ONE real wheel event to a
//!   place a part of a row past a row's top, and scrolled to its end by a wheel event larger than the list;
//! - `hover-second-tile`: the short list, the pointer resting on its second tile;
//! - `one-selected`: the short list with only its first tile selected;
//! - `head-counts`: the long list at rest with the head's counts filled;
//! - `jump-one-photo-row`, and in legacy blur also `jump-one-photo-row-frost` (the panels' frost picture given): 25 picks
//!   over five folders (14 rows, three folders ending on a row of one photo; every row an entry), the jump list held open
//!   by the developer lane (`dbg-jumplist`) with its zoom on row 8, the third folder's last row, of one photo: its label
//!   "photo 16 of 25" (the real place, where two photos a row would say 17);
//! - `menu-over-panel`: the long list in its middle with a tile's menu opened by a real right press on the tile (the
//!   Library's handler answers yes, as `roll_menu.rs` does for a bound photo, and the menu's facts are those of
//!   `stage_look_b5menu.rs`'s single roll tile). With legacy blur the menu's frost is the
//!   app's compositor's (`tick::backdrop_layers`), which this lane does not run: the menu shows its tint over no frost.
//!
//! THE LANE'S OWN CHECKS (failures): the tiles the window builds are the writer's window (the rows the view cuts and the
//! margin rows), not the list; the wheel puts the list where the arithmetic says, in its middle and at its end; the
//! pointer on the second tile is the Library's hovered tile; the right press opens the tile's menu; the jump list's
//! label names the row's real photo and every row is an entry. Two runs write the same bytes (compare the sets with
//! `cmp`).
//!
//! The panel is fed as `roll_review.rs` feeds it, through the ONE row writer (`review_rows.rs`, the module
//! `stage_look_review.rs` compiles from it):the list's layout with a new row and a line at each folder (`Lay::new`, the
//! room the window's `review-lib-line-room`), the window of rows near the view once a frame, the lines of the real
//! rows (`lib-sel-lines`) and the row under a line marked (`divider-before`); the jump list's entries (`LibFeed::jump`)
//! with what an equal pitch leaves out for each (`Lay::jump_places`).

use super::*;
use falcon_ui::{GlassSlot, SelTileRow};
use super::glass_registry::{self, GlassId};
use i_slint_backend_testing::ElementHandle as E;
use slint::platform::PointerEventButton;
use slint::Model;
use std::path::Path;

use super::stage_look_review::review_rows::{Kept, Lay, Rows, Source, SEL_ROW_PITCH};

/// The window, logical px (the photo view's lane's).
const WIN: (f32, f32) = (1400.0, 900.0);
/// The short list: three picks of one folder, two of another.
const SHORT: [usize; 2] = [3, 2];
/// The long list: 1300 picks over five folders (odd counts, so some folders end on a row of one tile).
const LONG: [usize; 5] = [301, 250, 433, 177, 139];
/// The medium list: 25 picks over five folders (three end on a row of one photo), 14 rows: no more rows than the jump
/// list has entries at this window, so every row is an entry (`support::jump_rows` gives every row then).
const MEDIUM: [usize; 5] = [5, 4, 7, 3, 6];
/// The jump list's entry its zoom is held on: row 8, the third folder's last row, of one photo.
const ONE_ROW: usize = 8;
/// The list place of the outlined photo (the photo view's lane outlines its photo 3).
const CUR: usize = 3;

/// The tile for list place `i` in folder `f` (its `n`-th photo): the marks as the photo view's lane gives its photo `i`.
fn item(i: usize, f: usize, n: usize, selected: bool) -> FilmItem {
    FilmItem {
        thumb: picture(120, 80, 100 + i as u32),
        number: (n + 1).to_string().into(),
        name: slint::format!("GEN_{i:04}.JPG"),
        folder: slint::format!("Generated {}", (b'A' + f as u8) as char),
        badge: "JPG".into(),
        current: i == CUR,
        valid: true,
        idx: i as i32,
        rating: (i % 6) as i32,
        flag: i % 7 == 3,
        reject: i % 11 == 5,
        selected,
        ..Default::default()
    }
}

/// The list over `folders` (each one's pick count): its tiles and the places that start a folder.
fn list(folders: &[usize], selected: &dyn Fn(usize) -> bool) -> (Vec<FilmItem>, Vec<usize>) {
    let (mut items, mut starts) = (Vec::new(), Vec::new());
    for (f, &count) in folders.iter().enumerate() {
        starts.push(items.len());
        for n in 0..count {
            let i = items.len();
            items.push(item(i, f, n, selected(i)));
        }
    }
    (items, starts)
}

/// What the Library's producer hands the panel (`roll_review.rs`, `review_frame`): the list's size and lines once, and
/// each frame the window of rows near the panel's view through the writer, the real rows' lines and the row under a
/// line marked.
struct LibFeed {
    items: Vec<FilmItem>,
    model: Rc<slint::VecModel<SelTileRow>>,
    lay: Lay,
    rows: Rows<(usize, bool)>,
}

impl LibFeed {
    fn new(ui: &MainWindow, items: Vec<FilmItem>, starts: &[usize]) -> Self {
        let model = Rc::new(slint::VecModel::default());
        ui.set_lib_sel_rows(model.clone().into());
        let lay = Lay::new(items.len(), starts, ui.get_review_lib_line_room().max(0.0));
        Source::Library.publish_list(ui, &lay);
        ui.set_lib_sel_line_extra(lay.extra());
        ui.set_lib_count_all(items.len() as i32);
        ui.set_lib_cur_idx(CUR as i32);
        let mut feed = Self { items, model, lay, rows: Rows::default() };
        feed.follow(ui);
        feed
    }
    /// Once a frame, before it is drawn (Slint's `changed` handlers first, as in the photo view's lane).
    fn follow(&mut self, ui: &MainWindow) {
        slint::platform::update_timers_and_animations();
        let (vp_y, view_h) = Source::Library.view(ui);
        let want = self.lay.window((-vp_y).max(0.0), view_h);
        let items = &self.items;
        let window = self.rows.write(&self.model, &self.lay, want, Kept::Compare, &|place, line| Some((place, line)), &|place, sig| {
            let mut it = items[place].clone();
            it.divider_before = sig.1;
            it
        });
        let lay = &self.lay;
        let lines: Vec<f32> = (window.first..window.first + window.count).filter(|&r| lay.line(r)).map(|r| lay.line_y(r)).collect();
        let shown = ui.get_lib_sel_lines();
        if shown.row_count() != lines.len() || lines.iter().enumerate().any(|(k, &y)| shown.row_data(k) != Some(y)) {
            ui.set_lib_sel_lines(slint::ModelRc::new(slint::VecModel::from(lines)));
        }
        Source::Library.publish_window(ui, &window);
    }
    /// The jump list's entries as `roll_review.rs` publishes them, every row an entry: the rows, the count they were
    /// sampled for, each entry's tiles, the photos, and what an equal pitch leaves out for each entry.
    fn jump(&self, ui: &MainWindow) {
        let rows: Vec<usize> = (0..self.lay.rows()).collect();
        let items = &self.items;
        let tiles: Vec<SelTileRow> = rows.iter().map(|&r| Rows::<(usize, bool)>::row(&self.lay, r, &|place, line| Some((place, line)), &|place, sig| {
            let mut it = items[place].clone();
            it.divider_before = sig.1;
            it
        }).0).collect();
        let places = self.lay.jump_places(&rows, rows.len());
        let ints = |v: Vec<i32>| slint::ModelRc::new(slint::VecModel::from(v));
        ui.set_lib_jump_rows(ints(rows.iter().map(|&r| r as i32).collect()));
        ui.set_lib_jump_basis(rows.len() as i32);
        ui.set_lib_jump_tiles(slint::ModelRc::new(slint::VecModel::from(tiles)));
        ui.set_lib_jump_photos(items.len() as i32);
        ui.set_lib_jump_lines(ints(places.lines));
        ui.set_lib_jump_singles(ints(places.singles));
        ui.set_lib_jump_from_lines(ints(places.from_lines));
        ui.set_lib_sel_line_count(self.lay.lines() as i32);
    }
    /// The tiles of the rows the writer's window holds (the rows the view cuts and the margin rows).
    fn window_tiles(&self) -> usize {
        let (first, count) = self.rows.window();
        (first..first + count).map(|r| self.lay.places(r).1).sum()
    }
}

/// The window with the Library shown and the Review panel open over the list of `folders`, the look chosen, the
/// pointer off the panel; the roll's picture a generated one with detail at every pixel.
fn open(gpu: &Gpu, scale: f32, glass: bool, folders: &[usize], selected: &dyn Fn(usize) -> bool) -> (Rig, LibFeed) {
    let r = rig(gpu, scale, ((WIN.0 * scale) as u32, (WIN.1 * scale) as u32));
    let ui = &r.ui;
    ui.set_motion_ui(false);
    let canvas = picture(64, 64, 9);
    ui.set_glass_canvas(canvas.clone());
    glass_registry::set_canvas(ui, canvas);
    ui.set_glass_on(glass);
    ui.set_stage_under_on(glass);
    ui.set_glass_big(true);
    ui.set_glass_under(1);
    ui.set_library_view(true);
    ui.set_sel_open(true);
    // The Library's handler for a tile's menu: yes, as `roll_menu.rs` answers for a photo the panel binds, the facts the
    // lane gave the door just before the press (`stage_look_b5menu.rs`'s single roll tile) handed to it again as the
    // Review tile's menu over the Library.
    let w = ui.as_weak();
    ui.on_review_lib_menu(move |_, _, _| {
        if let Some((ui, (_, facts))) = w.upgrade().and_then(|ui| crate::photo_menu::opened(&ui).map(|o| (ui, o))) {
            crate::photo_menu::open(&ui, crate::photo_menu::Source::LibraryReviewTile, facts);
        }
        true
    });
    let (items, starts) = list(folders, selected);
    let mut feed = LibFeed::new(ui, items, &starts);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1000.0, 450.0) });
    let _ = frames(gpu, &r, &mut feed, 2);
    // The roll's picture, the size of its image in device px, once the window is laid out.
    if let Some(e) = E::find_by_element_id(ui, "RollStage::rollimage").next() {
        let s = e.size();
        ui.set_roll_picture(picture(((s.width * scale).round() as u32).max(1), ((s.height * scale).round() as u32).max(1), 77));
    }
    let _ = frames(gpu, &r, &mut feed, 2);
    if glass {
        let g = glass_registry::report(ui, GlassId::Review).rect;
        glass_registry::set_slot(ui, GlassId::Review, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 });
        let _ = frames(gpu, &r, &mut feed, 3);
    }
    (r, feed)
}

/// `n` frames with the clock moved a minute between them (every animation has ended by the last); the last one's pixels.
fn frames(gpu: &Gpu, r: &Rig, feed: &mut LibFeed, n: usize) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..n {
        feed.follow(&r.ui);
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    px
}

/// A real wheel event over the panel's list (the middle of the scroller).
fn wheel(r: &Rig, dy: f32) {
    let at = (r.ui.get_review_grid_x() + r.ui.get_review_grid_w() / 2.0, r.ui.get_content_top() + r.ui.get_review_grid_y() + r.ui.get_review_grid_h() / 2.0);
    r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(at.0, at.1), delta_x: 0.0, delta_y: dy });
}

/// How many tiles the panel's model asks the window to build.
fn tiles_built(ui: &MainWindow) -> usize {
    let rows = ui.get_lib_sel_rows();
    (0..rows.row_count()).filter_map(|r| rows.row_data(r)).map(|row| 1 + usize::from(row.has_b)).sum()
}

/// The Review tiles as laid out, in the window (logical px), in reading order.
fn tile_rects(ui: &MainWindow) -> Vec<(f32, f32, f32, f32)> {
    let mut v: Vec<(f32, f32, f32, f32)> = E::find_by_element_type_name(ui, "SelTile")
        .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
        .filter(|t| t.2 > 1.0)
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    v
}

fn end(r: Rig) {
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

/// The pictures and the lane's checks (see the file's head).
pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    let pattern = |i: usize| i % 13 == 2;
    for glass in [false, true] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in [1.0f32, 1.5] {
            let pct = format!("{:.0}", scale * 100.0);
            let key = format!("{look} {pct}%");
            let write = |state: &str, px: &[u8]| {
                std::fs::write(folder.join(format!("libreview-{look}-{pct}-{state}.rgba")), px).expect("a frame");
            };
            let tiles = |r: &Rig, feed: &LibFeed, at: &str, failures: &mut Vec<String>| {
                let (built, want) = (tiles_built(&r.ui), feed.window_tiles());
                if built != want || built >= 40 {
                    failures.push(format!("{key} {at}: the window builds {built} tiles; the writer's window holds {want} (of {} in the list)", feed.items.len()));
                }
                built
            };

            // The short list over two folders.
            let (r, mut feed) = open(gpu, scale, glass, &SHORT, &pattern);
            write("short-two-folders", &frames(gpu, &r, &mut feed, 3));
            let short_tiles = tiles(&r, &feed, "short", &mut failures);
            // The pointer resting on the second tile.
            let rects = tile_rects(&r.ui);
            if let Some(t) = rects.get(1) {
                r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(t.0 + t.2 / 2.0, t.1 + t.3 / 3.0) });
                write("hover-second-tile", &frames(gpu, &r, &mut feed, 3));
                if r.ui.get_lib_sel_hover_idx() != 1 {
                    failures.push(format!("{key}: the pointer on the second tile: the Library's hovered tile is {}", r.ui.get_lib_sel_hover_idx()));
                }
            } else {
                failures.push(format!("{key}: the short list lays out {} tiles", rects.len()));
            }
            end(r);
            // Only the first tile selected.
            let (r, mut feed) = open(gpu, scale, glass, &SHORT, &|i| i == 0);
            write("one-selected", &frames(gpu, &r, &mut feed, 3));
            end(r);

            // The long list: at rest, in its middle, at its end.
            let (r, mut feed) = open(gpu, scale, glass, &LONG, &pattern);
            write("long-top", &frames(gpu, &r, &mut feed, 3));
            let top_tiles = tiles(&r, &feed, "the top", &mut failures);
            let into = 325.0 * SEL_ROW_PITCH + 61.25;
            wheel(&r, -into);
            write("long-middle", &frames(gpu, &r, &mut feed, 3));
            let middle = r.ui.get_lib_sel_vp_y();
            if (middle + into).abs() > 0.5 {
                failures.push(format!("{key}: the wheel put the list at {middle}, not at -{into}"));
            }
            let middle_tiles = tiles(&r, &feed, "the middle", &mut failures);
            wheel(&r, -1.0e6);
            write("long-end", &frames(gpu, &r, &mut feed, 3));
            let at_end = r.ui.get_lib_sel_vp_y();
            let want = -feed.lay.max_scroll(r.ui.get_lib_sel_vp_h());
            if (at_end - want).abs() > 1.0 {
                failures.push(format!("{key}: the list's end is at {at_end}, the layout says {want}"));
            }
            let end_tiles = tiles(&r, &feed, "the end", &mut failures);
            println!("LIBREVIEW-LANE {key}: 1300 picks over {} folders ({} rows, {:.2} px high): the middle at {middle}, the end at {at_end} (the layout: {want}); tiles built: short {short_tiles}, top {top_tiles}, middle {middle_tiles}, end {end_tiles}",
                LONG.len(), feed.lay.rows(), feed.lay.content_h());
            end(r);

            // The head with its counts.
            let (r, mut feed) = open(gpu, scale, glass, &LONG, &pattern);
            {
                let ui = &r.ui;
                let items = &feed.items;
                let count = |f: &dyn Fn(&FilmItem) -> bool| items.iter().filter(|it| f(it)).count() as i32;
                ui.set_lib_count_picks(count(&|it| it.flag));
                ui.set_lib_count_rejects(count(&|it| it.reject));
                ui.set_lib_count_rated(count(&|it| it.rating > 0));
                ui.set_lib_count_reviewed(count(&|it| it.rating > 0 || it.flag || it.reject));
                ui.set_lib_count_rotated(0);
                let selected = count(&|it| it.selected);
                ui.set_lib_count_selected(selected);
                ui.set_lib_selected_chip_label(slint::format!("Selected: {selected}"));
                let stars: Vec<i32> = (0..6).map(|d| count(&|it| it.rating == d)).collect();
                ui.set_lib_dchip_counts(slint::ModelRc::new(slint::VecModel::from(stars)));
            }
            write("head-counts", &frames(gpu, &r, &mut feed, 3));
            end(r);

            // The jump list held open on a row of one photo; in legacy blur without and with the panels' frost picture.
            for frost in if glass { vec![false] } else { vec![false, true] } {
                let (r, mut feed) = open(gpu, scale, glass, &MEDIUM, &pattern);
                let ui = &r.ui;
                if frost { ui.set_blur_backdrop(picture(64, 48, 9)); }
                feed.jump(ui);
                ui.set_dbg_jump_entry(ONE_ROW as i32);
                ui.set_dbg_jumplist(true);
                let _ = frames(gpu, &r, &mut feed, 3);
                if glass {
                    let g = glass_registry::report(ui, GlassId::Jump).rect;
                    glass_registry::set_slot(ui, GlassId::Jump, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 2 });
                }
                write(if frost { "jump-one-photo-row-frost" } else { "jump-one-photo-row" }, &frames(gpu, &r, &mut feed, 3));
                let label = E::find_by_element_id(ui, "PhotoJump::poslab").next().and_then(|l| l.accessible_label());
                let entries = E::find_by_element_id(ui, "PhotoJump::entry").count();
                if label.as_deref() != Some("photo 16 of 25") || entries != feed.lay.rows() || (ui.get_lib_jump_n() as usize) < entries {
                    failures.push(format!("{key}: the Library's jump list: label {label:?} on row {ONE_ROW}, {entries} entries of {} rows (tier {})", feed.lay.rows(), ui.get_lib_jump_n()));
                }
                println!("LIBREVIEW-LANE {key}: the jump list held open on row {ONE_ROW}: {label:?}, {entries} entries, tier {}", ui.get_lib_jump_n());
                end(r);
            }

            // A tile's menu, opened by a real right press, the list in its middle.
            let (r, mut feed) = open(gpu, scale, glass, &LONG, &pattern);
            wheel(&r, -into);
            let _ = frames(gpu, &r, &mut feed, 3);
            let view_top = r.ui.get_content_top() + r.ui.get_review_grid_y();
            let rects = tile_rects(&r.ui);
            match rects.iter().find(|t| t.1 > view_top + 20.0) {
                Some(t) => {
                    // What the roll's populate publishes for one photo (`stage_look_b5menu.rs`'s single roll tile).
                    super::stage_look_b5menu::facts(&r.ui, false, true);
                    let at = slint::LogicalPosition::new(t.0 + t.2 / 2.0, t.1 + t.3 / 3.0);
                    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: at });
                    r.adapter.window.dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Right });
                    r.adapter.window.dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Right });
                    let _ = frames(gpu, &r, &mut feed, 2);
                    if glass {
                        let g = glass_registry::report(&r.ui, GlassId::TileMenu).rect;
                        glass_registry::set_slot(&r.ui, GlassId::TileMenu, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 });
                    }
                    write("menu-over-panel", &frames(gpu, &r, &mut feed, 3));
                    if !r.ui.get_sel_ctx_open() {
                        failures.push(format!("{key}: the right press on a tile opened no menu"));
                    }
                    println!("LIBREVIEW-LANE {key}: the menu on list place {} at ({:.1}, {:.1})", r.ui.get_sel_ctx_idx(), r.ui.get_sel_ctx_x(), r.ui.get_sel_ctx_y());
                }
                None => failures.push(format!("{key}: no tile in view for the menu ({} laid out)", rects.len())),
            }
            end(r);
        }
    }
    failures
}

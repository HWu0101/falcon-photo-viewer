//! THE PHOTO VIEW'S REVIEW PANEL OVER A LONG LIST, in pictures and timed, on the REAL main window drawn by the patched
//! renderer (23 November 2026; the owner, on the fourteenth test build: "scrolling through the review panel drops
//! frames/lags badly. it was a massive png folder with 1000+ picks"). Generated pictures only.
//!
//! `FALCON_LOOK_REVIEW=<folder>` writes, in legacy blur and in the new glass, at 100 % and 150 %, the whole window as
//! raw RGBA (`review-<look>-<percent>-<state>.rgba`) with the panel open:
//! - `short`: a list that fits the panel's view (5 photos: a last row with one tile);
//! - `top`, `middle`, `end`: a list of 1299 photos (650 rows, the last with one tile), at rest, scrolled into its
//!   middle by ONE real wheel event (a part of a row past a row's top, so no row stands on the view's edge) and
//!   scrolled to its end by a wheel event larger than the list;
//! - `jump-open`, and in legacy blur also `jump-open-frost` (the panels' frost picture given): 25 photos (13 rows, the
//!   last of one photo), the jump list held open by the developer lane (`dbg-jumplist`) with its zoom on the last entry,
//!   its label "photo 25 of 25"; every row an entry. The photo view's jump list must look the same after a change to
//!   the panel's jump list for another source (`stage_look_libreview.rs` draws the Library's).
//!
//! Two sets written by two builds are compared byte for byte (`cmp`): a change that must not change the panel's look
//! shows the same frames.
//!
//! `FALCON_LOOK_REVIEW_COST=1` prints (`REVIEW-COST ...`), for lists of 100 and of 1300 photos in both looks at 100 %:
//! how many tiles the model has the window build, and the time of one frame (the median and the worst of the frames timed):
//! with nothing changed, after each of 40 real wheel events of 120 px, and after a picture landed on a tile in view.
//! WHAT THE TIME COVERS: everything Slint does to draw one frame of this window into an offscreen texture: making the
//! elements a frame needs, the layout, the walk over every element of the window, the renderer's drawing commands and
//! their submission (`cpu`), and then the wait until this machine's GPU has finished them (`gpu-done`). WHAT IT DOES
//! NOT COVER: the app's own frame work in Rust (measured in `review_rows_tests.rs`), the glass's live backdrop passes
//! (the lane's glass reads one still canvas), the presentation to a screen, and any other machine's GPU.
//! The test build compiles the interface crate (the generated code of the `.slint` files) unoptimised, so every time
//! here is longer than the shipped app's; the two list sizes side by side are what the measure is for.
//!
//! The panel is fed as `review_selection::step_selection` feeds it: through the ONE row writer, `review_rows.rs`, which
//! this file compiles too (`Feed`, below: the one place of this file that follows the producer). The model holds the
//! rows near the panel's view, placed once a frame before it is drawn.
//!
//! [`whole_list`]: for the lanes that hand the panel a short list by hand (`stage_look_fix61.rs`, `stage_look_seam.rs`,
//! `stage_look_topfade.rs`): the model and what the producer publishes beside it.

use super::*;
use falcon_ui::{GlassSlot, SelTileRow};
use slint::Model;
use std::path::Path;
use std::time::Instant;

#[path = "../src/review_rows.rs"]
#[expect(dead_code, reason = "the picture lane lays out only the Review rows' geometry half of this app file")]
pub(super) mod review_rows;
use review_rows::{Kept, Lay, Rows, Source, Window};

/// A SHORT LIST HANDED OVER BY HAND (every row real): the model, the list's row count and height, the first real row
/// (0) with no spacers, and the photo count, as the photo view's producer publishes them beside its rows. Without them
/// the panel shows its empty state: the row count and the height are the list's, not the model's.
pub fn whole_list(ui: &MainWindow, rows: slint::ModelRc<SelTileRow>) {
    let n = rows.row_count();
    let photos = 2 * n - usize::from(n > 0 && !rows.row_data(n - 1).is_some_and(|r| r.has_b));
    ui.set_sel_rows(rows);
    Source::Folder.publish_list(ui, &Lay::one_run(photos));
    Source::Folder.publish_window(ui, &Window::default());
    ui.set_review_jump_photos(photos as i32);
}

/// The photo view's tile for list place `i` (the photo's place in the folder too: every photo is on the list).
pub(super) fn item(i: usize, cur: usize) -> FilmItem {
    FilmItem {
        thumb: picture(120, 80, 100 + i as u32),
        number: (i + 1).to_string().into(),
        name: slint::format!("GEN_{i:04}.JPG"),
        badge: "JPG".into(),
        current: i == cur,
        valid: true,
        idx: i as i32,
        rating: (i % 6) as i32,
        flag: i % 7 == 3,
        reject: i % 11 == 5,
        selected: i % 13 == 2,
        ..Default::default()
    }
}

/// What the photo view's producer hands the panel: the list's size once, and each frame the window of rows near the
/// panel's view through the writer (a tile's signature: its list place and its picture's version).
pub(super) struct Feed {
    pub(super) items: Vec<FilmItem>,
    versions: Vec<u32>,
    model: Rc<slint::VecModel<SelTileRow>>,
    lay: Lay,
    rows: Rows<(usize, u32)>,
}

impl Feed {
    pub(super) fn new(ui: &MainWindow, items: Vec<FilmItem>) -> Self {
        let model = Rc::new(slint::VecModel::default());
        ui.set_sel_rows(model.clone().into());
        let lay = Lay::one_run(items.len());
        Source::Folder.publish_list(ui, &lay);
        ui.set_review_jump_photos(items.len() as i32);
        let mut feed = Self { versions: vec![0; items.len()], items, model, lay, rows: Rows::default() };
        feed.follow(ui);
        feed
    }
    /// Once a frame, before it is drawn: the rows the panel's view needs (the producer's per-frame work). Slint's
    /// `changed` handlers first, as the app's event loop runs them before its timer: they copy a wheel event's scroll
    /// into `sel-vp-y`.
    pub(super) fn follow(&mut self, ui: &MainWindow) {
        slint::platform::update_timers_and_animations();
        let (vp_y, view_h) = Source::Folder.view(ui);
        let want = self.lay.window((-vp_y).max(0.0), view_h);
        let (items, versions) = (&self.items, &self.versions);
        let window = self.rows.write(&self.model, &self.lay, want, Kept::Compare, &|place, _| Some((place, versions[place])), &|place, _| items[place].clone());
        Source::Folder.publish_window(ui, &window);
    }
    /// A picture landed for list place `place`: its tile's signature changes, so the next frame writes its row again
    /// if it is real.
    fn land(&mut self, _ui: &MainWindow, place: usize, picture: Image) {
        self.items[place].thumb = picture;
        self.versions[place] += 1;
    }
}

/// The window with the Review panel open over `n` photos, the look chosen, the pointer off the panel.
fn open(gpu: &Gpu, scale: f32, glass: bool, n: usize) -> (Rig, Feed) {
    let r = rig(gpu, scale, ((1400.0 * scale) as u32, (900.0 * scale) as u32));
    let ui = &r.ui;
    ui.set_motion_ui(false);
    let canvas = picture(64, 64, 9);
    ui.set_glass_canvas(canvas.clone());
    glass_registry::set_canvas(ui, canvas);
    ui.set_glass_on(glass);
    ui.set_stage_under_on(glass);
    ui.set_glass_big(true);
    ui.set_glass_under(1);
    ui.set_count_all(n as i32);
    ui.set_cur_idx(3);
    ui.set_film_visible(true);
    ui.set_sel_open(true);
    let feed = Feed::new(ui, (0..n).map(|i| item(i, 3)).collect());
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(900.0, 450.0) });
    let mut feed = feed;
    let _ = frames(gpu, &r, &mut feed, 3);
    if glass {
        let g = glass_registry::report(ui, glass_registry::GlassId::Review).rect;
        glass_registry::set_slot(ui, glass_registry::GlassId::Review, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 });
        let _ = frames(gpu, &r, &mut feed, 3);
    }
    (r, feed)
}

/// `n` frames with the clock moved a minute between them (every animation has ended by the last); the last one's pixels.
fn frames(gpu: &Gpu, r: &Rig, feed: &mut Feed, n: usize) -> Vec<u8> {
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

/// A real wheel event over the panel's list (the middle of the scroller), then the frames that follow it.
fn wheel(r: &Rig, dy: f32) {
    let at = (r.ui.get_review_grid_x() + r.ui.get_review_grid_w() / 2.0, r.ui.get_content_top() + r.ui.get_review_grid_y() + r.ui.get_review_grid_h() / 2.0);
    r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(at.0, at.1), delta_x: 0.0, delta_y: dy });
}

/// How many tiles the panel's model asks the window to build (every row of the model is built, in view or not).
fn tiles_built(ui: &MainWindow) -> usize {
    let rows = ui.get_sel_rows();
    (0..rows.row_count()).filter_map(|r| rows.row_data(r)).map(|row| 1 + usize::from(row.has_b)).sum()
}

fn end(r: Rig) {
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

/// The pictures (see the file's head).
pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    let pitch = (460.0f32 - 2.0 * 9.0 - 18.0) / 2.0 * (2.0 / 3.0) + 4.0 + 20.0 + 18.0;
    for glass in [false, true] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in [1.0f32, 1.5] {
            let pct = format!("{:.0}", scale * 100.0);
            let write = |state: &str, px: &[u8]| {
                std::fs::write(folder.join(format!("review-{look}-{pct}-{state}.rgba")), px).expect("a frame");
            };
            let (r, mut feed) = open(gpu, scale, glass, 5);
            write("short", &frames(gpu, &r, &mut feed, 3));
            end(r);
            let (r, mut feed) = open(gpu, scale, glass, 1299);
            write("top", &frames(gpu, &r, &mut feed, 3));
            wheel(&r, -(325.0 * pitch + 61.25));
            write("middle", &frames(gpu, &r, &mut feed, 3));
            let middle = r.ui.get_sel_vp_y();
            if (middle + 325.0 * pitch + 61.25).abs() > 0.5 {
                failures.push(format!("{look} {pct}%: the wheel put the list at {middle}, not in its middle"));
            }
            wheel(&r, -1.0e6);
            write("end", &frames(gpu, &r, &mut feed, 3));
            let at_end = r.ui.get_sel_vp_y();
            let want = -(650.0 * pitch - r.ui.get_review_grid_h());
            if (at_end - want).abs() > 1.0 {
                failures.push(format!("{look} {pct}%: the list's end is at {at_end}, the arithmetic says {want}"));
            }
            println!("REVIEW-LANE {look} {pct}%: 1299 photos: the middle at {middle}, the end at {at_end} (650 rows less the view: {want}); {} tiles are built", tiles_built(&r.ui));
            end(r);
            // The jump list held open, its zoom on the last entry (a row of one photo); in legacy blur without and with
            // the panels' frost picture.
            for frost in if glass { vec![false] } else { vec![false, true] } {
                let (r, mut feed) = open(gpu, scale, glass, 25);
                let ui = &r.ui;
                if frost { ui.set_blur_backdrop(picture(64, 48, 9)); }
                let rows: Vec<SelTileRow> = (0..13).map(|k| SelTileRow { a: feed.items[2 * k].clone(), has_b: 2 * k + 1 < 25, b: feed.items.get(2 * k + 1).cloned().unwrap_or_default() }).collect();
                ui.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from((0..13).collect::<Vec<i32>>())));
                ui.set_review_jump_tiles(slint::ModelRc::new(slint::VecModel::from(rows)));
                ui.set_dbg_jump_entry(12);
                ui.set_dbg_jumplist(true);
                let _ = frames(gpu, &r, &mut feed, 3);
                if glass {
                    let g = glass_registry::report(ui, glass_registry::GlassId::Jump).rect;
                    glass_registry::set_slot(ui, glass_registry::GlassId::Jump, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 2 });
                }
                write(if frost { "jump-open-frost" } else { "jump-open" }, &frames(gpu, &r, &mut feed, 3));
                let label = i_slint_backend_testing::ElementHandle::find_by_element_id(ui, "PhotoJump::poslab").next().and_then(|l| l.accessible_label());
                if label.as_deref() != Some("photo 25 of 25") {
                    failures.push(format!("{look} {pct}%: the photo view's jump list's label on its last entry is {label:?}"));
                }
                end(r);
            }
        }
    }
    failures
}

/// The times (see the file's head).
pub fn cost(gpu: &Gpu) {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let stat = |v: &[(f64, f64)]| {
        let mid = |mut x: Vec<f64>| { x.sort_by(f64::total_cmp); (x[x.len() / 2], x[x.len() - 1]) };
        (mid(v.iter().map(|p| p.0).collect()), mid(v.iter().map(|p| p.1).collect()))
    };
    for glass in [false, true] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for n in [100usize, 1300] {
            let (r, mut feed) = open(gpu, 1.0, glass, n);
            // One frame: the producer's per-frame work, then the frame drawn; the time until the commands are
            // submitted and until the GPU has finished them.
            let frame = |feed: &mut Feed| {
                let t = Instant::now();
                feed.follow(&r.ui);
                CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
                slint::platform::update_timers_and_animations();
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                let cpu = ms(t);
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
                (cpu, ms(t))
            };
            for _ in 0..5 { frame(&mut feed); }
            let still: Vec<(f64, f64)> = (0..30).map(|_| frame(&mut feed)).collect();
            let mut scroll = Vec::new();
            for _ in 0..40 {
                wheel(&r, -120.0);
                scroll.push(frame(&mut feed));
            }
            let scrolled = r.ui.get_sel_vp_y();
            // A picture lands on the tile at the top of the view, thirty times (another picture each time).
            let pitch = (460.0f32 - 2.0 * 9.0 - 18.0) / 2.0 * (2.0 / 3.0) + 4.0 + 20.0 + 18.0;
            let place = (2 * ((-scrolled / pitch).floor() as usize + 1)).min(n - 1);
            let mut land = Vec::new();
            for k in 0..30 {
                feed.land(&r.ui, place, picture(120, 80, 5000 + k));
                land.push(frame(&mut feed));
            }
            let (s, w, l) = (stat(&still), stat(&scroll), stat(&land));
            println!("REVIEW-COST {look} {n} photos ({} rows): {} tiles are built; the list scrolled to {scrolled:.0} px by 40 wheel events. One frame, median (worst) ms, cpu | gpu-done: nothing changed {:.2} ({:.2}) | {:.2} ({:.2}); after a wheel event {:.2} ({:.2}) | {:.2} ({:.2}); after a picture landed {:.2} ({:.2}) | {:.2} ({:.2})",
                n.div_ceil(2), tiles_built(&r.ui),
                s.0.0, s.0.1, s.1.0, s.1.1, w.0.0, w.0.1, w.1.0, w.1.1, l.0.0, l.0.1, l.1.0, l.1.1);
            end(r);
        }
    }
}

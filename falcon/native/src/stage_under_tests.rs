//! A3b (15 November 2026): the stage's picture under the bars (`stage-under-on` in `main_window.slint`). Rig tests
//! of the rule: with the switch on, what is DRAWN reaches under the title bar, the filmstrip's band and the grid
//! dock, and everything a person aims at or reads stays on the viewing area exactly as with it off: the photo at
//! Fit, the stage's rectangle and its edge zones, the grid's first row and scroll range, the wheel over a bar. The
//! look itself is proven byte for byte offscreen (`platform-tests/stage_look.rs`). Headless (Slint's testing
//! backend, no window, no GPU). Each test names the edit that makes it fail.

use std::cell::Cell;

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot_photo as boot, flush_tree as flush, rect_of as rect};
use crate::ui;

/// This file's rows flush the whole tree after each pointer event (handlers inside lazily made elements).
fn hover(app: &ui::MainWindow, x: f32, y: f32) {
    crate::test_rig::hover(app, x, y);
    flush();
}

fn click(app: &ui::MainWindow, x: f32, y: f32) {
    crate::test_rig::click(app, x, y);
    flush();
}

fn wheel(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    use i_slint_core::input::{MouseEvent, TouchPhase};
    use i_slint_core::lengths::LogicalPoint;
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(x, y),
        delta_x: 0.0,
        delta_y: dy,
        phase: TouchPhase::Cancelled,
    });
    flush();
}

/// The dock with `cols` columns (the width Rust's fit writes: 128 px a column and 8 px of padding).
fn open_grid(app: &ui::MainWindow, cols: i32) {
    app.set_grid_cols(cols);
    app.set_grid_dock_w((128 * cols + 8) as f32);
    app.set_grid_open(true);
}

fn grid_rows(app: &ui::MainWindow, rows: usize, cols: usize) {
    let items: Vec<ui::FilmItem> = (0..rows * cols)
        // a badge, or the tile is a VOID tail cell (`visible: false`, not drawn)
        .map(|i| ui::FilmItem { idx: i as i32, valid: true, badge: "JPG".into(), number: (i + 1).to_string().into(), ..Default::default() })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    app.set_grid_virtual_h(8.0 + rows as f32 * 88.0);
    app.set_grid_win_y(8.0);
}

/// Everything the stage's rule is computed from, plus the photo's own drawn rectangle.
fn geometry(app: &ui::MainWindow) -> Vec<f32> {
    let mut v = vec![
        app.get_stage_x(),
        app.get_stage_w(),
        app.get_stage_h(),
        app.get_content_top(),
        app.get_content_w(),
        app.get_content_h(),
        app.get_film_band(),
        app.get_img_x(),
        app.get_img_y(),
        app.get_img_w(),
        app.get_img_h(),
        app.get_grid_vp_h(),
    ];
    let (x, y, w, h) = rect(app, "MainWindow::stage").expect("the stage");
    v.extend([x, y, w, h]);
    let (x, y, w, h) = rect(app, "MainWindow::stagephoto").expect("the photo");
    v.extend([x, y, w, h]);
    v
}

/// A3c ruling 1 (PLAN-A3 section 9): THE GRID'S SIDE EDGE ENDS 16 PX PAST THE GRID'S TILES, as the owner's chosen
/// sketch `1198:6` drew it (L = 400 for tiles ending at 384 in a 392 px dock), not 16 px past the dock. The tiles'
/// right edge the edge is written from (`grid-tiles-right`) is where the rightmost tile is really laid out, with 2, 3
/// and 4 columns, and the side band's length is that plus 16.
/// FALSIFIERS: write the edge from the dock (`grid-tiles-right: root.grid-dock-w;`, or `layout_of` passing
/// `get_stage_x()`): the band is 8 px longer; move the tiles' left margin (`x: 10px + Math.mod(...)`) without the
/// property: the property no longer meets the tiles.
#[test]
fn the_grids_side_edge_ends_16_px_past_its_tiles() {
    for cols in [2, 3, 4] {
        let app = boot(1920.0, 1080.0);
        open_grid(&app, cols);
        grid_rows(&app, 2, cols as usize);
        flush();
        let right = E::find_by_element_type_name(&app, "GridThumb")
            .map(|e| e.absolute_position().x + e.size().width)
            .fold(0.0f32, f32::max);
        assert_eq!(app.get_grid_tiles_right(), right, "{cols} columns: the property is where the tiles end");
        assert_eq!(right, app.get_stage_x() - 8.0, "{cols} columns: premise, the tiles end 8 px inside the dock");
        let l = crate::soft_edge_wire::layout_of(&app);
        assert_eq!(l.side.map(|s| s.1), Some(right + 16.0), "{cols} columns: the side edge ends 16 px past the tiles");
    }
}

/// FALSIFIERS: give the stage row's layout no place for the dock (`if root.dock-mounted : Rectangle { width:
/// root.grid-dock-w; }` removed: the stage starts at the window's edge, under the dock), or let the switch reach the
/// stage's size or place (e.g. `under-top` added to the row's height): the photo at Fit moves, and so does every
/// number Rust reads from the stage.
#[test]
fn the_photo_at_fit_and_the_viewing_area_are_where_they_were() {
    for (w, h) in [(1200.0, 800.0), (1440.0, 900.0), (980.0, 640.0), (1920.0, 1080.0), (1366.0, 768.0)] {
        for cols in [0, 2, 3, 4] {
            if cols == 4 && w < 1600.0 {
                continue; // four columns need a window a third of which holds them
            }
            for film in [true, false] {
                for aspect in [1.5f32, 0.66, 2.4] {
                    let app = boot(w, h);
                    app.set_img_aspect(aspect);
                    app.set_film_visible(film);
                    if cols > 0 {
                        open_grid(&app, cols);
                    }
                    app.set_stage_under_on(false);
                    flush();
                    let off = geometry(&app);
                    app.set_stage_under_on(true);
                    flush();
                    assert!(app.get_stage_under(), "premise: the switch is on");
                    let on = geometry(&app);
                    assert_eq!(on, off, "{w}x{h}, {cols} columns, filmstrip {film}, aspect {aspect}");
                    // the viewing area is the rectangle between the bars, beside the dock
                    let (sx, sw, sh, ct) = (on[0], on[1], on[2], on[3]);
                    let dock = if cols > 0 { (128 * cols + 8) as f32 } else { 0.0 };
                    let band = if film { 102.0 } else { 0.0 };
                    assert_eq!((on[12], on[13], on[14], on[15]), (dock, 44.0, w - dock, h - 44.0 - band), "the stage's rectangle");
                    assert_eq!((sx, sw, sh, ct), (dock, w - dock, h - 44.0 - band, 44.0), "what Rust reads of it");
                    // and the photo at Fit fills the viewing area on one axis, centred on the other
                    let (px, py, pw, ph) = (on[16], on[17], on[18], on[19]);
                    assert!((pw - sw).abs() < 1e-3 || (ph - sh).abs() < 1e-3, "Fit fills one axis");
                    assert!((px - (sx + (sw - pw) / 2.0)).abs() < 1e-3 && (py - (ct + (sh - ph) / 2.0)).abs() < 1e-3, "centred");
                }
            }
        }
    }
}

/// A zoomed photo's region tile placed wholly under one bar: the finder (which honours every clipping ancestor)
/// sees it with the switch on, at exactly its rectangle, and not with it off (the viewing area clips it away), nor
/// on the Mac's separate title bar or in fullscreen, which keep the old clip.
/// FALSIFIERS: keep the stage's clip (`clip: !root.stage-under;` back to `clip: true;`): not seen under any bar; drop
/// `!root.mac-experiment-host` from `stage-under`: seen on the Mac.
#[test]
fn zoomed_the_photo_and_its_region_tile_are_clipped_by_the_window() {
    let app = boot(1200.0, 800.0);
    open_grid(&app, 3);
    app.set_zoom(4.0);
    flush();
    let (sx, ct, sw, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_w(), app.get_stage_h());
    let (ix, iy, iw, ih) = (app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h());
    assert!(ix < -sx && iy < -ct && ix + iw > sw && iy + ih > sh + 102.0, "premise: the photo passes every bar");
    // A tile's rectangle within the photo, as fractions, from a rectangle in the stage's own coordinates.
    let place = |x0: f32, y0: f32, x1: f32, y1: f32| {
        app.set_region_u0((x0 - ix) / iw);
        app.set_region_v0((y0 - iy) / ih);
        app.set_region_u1((x1 - ix) / iw);
        app.set_region_v1((y1 - iy) / ih);
        app.set_region_active(true);
        flush();
    };
    for (bar, (x0, y0, x1, y1)) in [
        ("the title bar", (100.0, -40.0, 300.0, -4.0)),
        ("the filmstrip's band", (100.0, sh + 4.0, 300.0, sh + 98.0)),
        ("the grid dock", (-380.0, 50.0, -20.0, 200.0)),
    ] {
        place(x0, y0, x1, y1);
        for on in [false, true] {
            app.set_stage_under_on(on);
            flush();
            let seen = rect(&app, "MainWindow::stageregion");
            if on {
                let (x, y, w, h) = seen.unwrap_or_else(|| panic!("under {bar}: drawn with the switch on"));
                let want = (sx + x0, ct + y0, x1 - x0, y1 - y0);
                assert!(
                    (x - want.0).abs() < 0.01 && (y - want.1).abs() < 0.01 && (w - want.2).abs() < 0.01 && (h - want.3).abs() < 0.01,
                    "under {bar}: at its place, {:?} != {want:?}",
                    (x, y, w, h)
                );
            } else {
                assert_eq!(seen, None, "under {bar}: clipped away with the switch off");
            }
        }
    }
    place(100.0, -40.0, 300.0, -4.0);
    app.set_stage_under_on(true);
    app.set_mac_experiment_host(true);
    flush();
    assert!(!app.get_stage_under(), "the Mac's separate title bar keeps the old clip");
    assert_eq!(rect(&app, "MainWindow::stageregion"), None, "Mac: nothing drawn above the viewing area");
    app.set_mac_experiment_host(false);
    app.set_immersive(true);
    flush();
    assert!(!app.get_stage_under(), "fullscreen has no bars to draw under");
}

/// The grid's rows with the switch on: the first row at scroll 0 where it was, the scroll range unchanged to the
/// last bit (the Flickable clamps an overshoot to exactly the same place), a row inside the filmstrip's band drawn,
/// and the viewing height Rust reads unchanged; with the filmstrip shown and hidden.
/// FALSIFIERS: drop `+ root.under-top + root.under-bottom` from the viewport's height (the range grows by the two
/// bars), or the content's offset (`y: root.under-top`, the rows move up under the title bar), or `y:
/// -root.under-top` on the Flickable (the rows move down by the bar).
#[test]
fn the_grids_first_row_and_scroll_range_are_where_they_were() {
    for film in [true, false] {
        for (w, h) in [(1200.0, 800.0), (1501.0 / 1.25, 1003.0 / 1.25), (1440.0, 900.0)] {
            let app = boot(w, h);
            app.set_film_visible(film);
            open_grid(&app, 3);
            grid_rows(&app, 40, 3);
            app.set_stage_under_on(false);
            flush();
            let tiles = |app: &ui::MainWindow| -> Vec<(f32, f32)> {
                let mut v: Vec<(f32, f32)> = E::find_by_element_type_name(app, "GridThumb")
                    .map(|e| (e.absolute_position().x, e.absolute_position().y))
                    .collect();
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                v
            };
            let probe = |app: &ui::MainWindow| {
                app.set_grid_vp_y(0.0);
                flush();
                let top = tiles(app);
                // wheel past the end over the rows: the Flickable stops at the end of its range
                for _ in 0..12 {
                    wheel(app, 100.0, app.get_content_top() + 200.0, -2000.0);
                }
                let end = app.get_grid_vp_y();
                let bottom = tiles(app);
                (top, end, bottom, app.get_grid_vp_h())
            };
            let (top_off, end_off, bottom_off, vh_off) = probe(&app);
            app.set_stage_under_on(true);
            flush();
            let (top_on, end_on, _, vh_on) = probe(&app);
            assert_eq!(vh_on, vh_off, "{w}x{h} film {film}: the viewing height Rust reads");
            assert_eq!(end_on, end_off, "{w}x{h} film {film}: the scroll range, to the last bit");
            assert_eq!(end_off, -(8.0 + 40.0 * 88.0 - vh_off), "premise: the range is the rows less the viewing height");
            // The first row at scroll 0 is where it was; with the switch on, rows that were clipped away below the
            // viewing area are now drawn too (under the filmstrip's band), so compare the rows both see.
            assert!(!top_off.is_empty(), "premise: rows on screen");
            let first = |v: &[(f32, f32)]| v.iter().map(|p| p.1).fold(f32::MAX, f32::min);
            assert_eq!(first(&top_on), first(&top_off), "{w}x{h} film {film}: the first row");
            assert!(top_off.iter().all(|p| top_on.contains(p)), "{w}x{h} film {film}: every row seen before is where it was");
            let ct = app.get_content_top();
            let band = app.get_stage_h() + ct;
            if film {
                assert!(
                    top_on.iter().any(|p| p.1 >= band + 1.0) && !top_off.iter().any(|p| p.1 >= band + 1.0),
                    "{w}x{h}: a row inside the filmstrip's band is drawn with the switch on only"
                );
            }
            assert!(!bottom_off.is_empty());
        }
    }
}

/// The wheel over the title bar above the grid does what it did before the rows reached under the bar: nothing
/// (the bar takes presses and moves itself, but not the wheel). A press on the filmstrip over a row drawn beneath it
/// is the strip's. And the stage's own input answers at exactly the same points with the switch on: the
/// stage-local cursor it reports (the zoom anchor's), its corner zones.
/// FALSIFIER: remove the dock's `scroll-event(e) => { accept }` TouchArea over `under-top`: the wheel over the title
/// bar scrolls the grid.
#[test]
fn the_wheel_over_a_bar_and_the_stages_input_are_unchanged() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot(1200.0, 800.0);
    open_grid(&app, 3);
    grid_rows(&app, 40, 3);
    app.set_film(slint::ModelRc::new(slint::VecModel::from(
        (0..12).map(|i| ui::FilmItem { idx: i, valid: true, ..Default::default() }).collect::<Vec<_>>(),
    )));
    app.set_grid_vp_y(-300.0);
    flush();
    let jumps = Rc::new(Cell::new(0));
    let film = Rc::new(Cell::new(0));
    {
        let j = jumps.clone();
        app.on_grid_photo_clicked(move |_| j.set(j.get() + 1));
        let f = film.clone();
        app.on_film_clicked(move |_, _| f.set(f.get() + 1));
    }
    for on in [false, true] {
        app.set_stage_under_on(on);
        flush();
        wheel(&app, 200.0, 20.0, -120.0);
        assert_eq!(app.get_grid_vp_y(), -300.0, "switch {on}: the wheel over the title bar leaves the grid alone");
        wheel(&app, 200.0, 400.0, -120.0);
        assert_ne!(app.get_grid_vp_y(), -300.0, "premise, switch {on}: the wheel over the rows scrolls them");
        app.set_grid_vp_y(-300.0);
        flush();
        // over a grid row drawn under the filmstrip's band (on): the strip's
        let (j0, f0) = (jumps.get(), film.get());
        click(&app, 70.0, 800.0 - 50.0);
        assert_eq!(jumps.get(), j0, "switch {on}: not the grid tile beneath the strip");
        assert_eq!(film.get(), f0 + 1, "premise, switch {on}: the strip's own click");
    }
    let reported = Rc::new(RefCell::new(None));
    {
        let r = reported.clone();
        app.on_stage_hover(move |x, y| *r.borrow_mut() = Some((x, y)));
    }
    let ct = app.get_content_top();
    let (sx, sh) = (app.get_stage_x(), app.get_stage_h());
    let ys = [ct - 2.0, ct + 0.5, ct + 20.0, ct + sh - 40.0, ct + sh - 20.0, ct + sh - 0.5, ct + sh + 2.0, ct + sh + 40.0];
    let xs = [4.0, 200.0, sx - 3.0, sx - 0.5, sx + 0.5, sx + 3.0, sx + 50.0, 700.0, 1199.5];
    // per point: the stage-local cursor the stage reported (if any) and its two corner zones
    type Probe = (Option<(f32, f32)>, bool, bool);
    let sample = |app: &ui::MainWindow| -> Vec<Probe> {
        let mut v = vec![];
        for &y in &ys {
            for &x in &xs {
                *reported.borrow_mut() = None;
                hover(app, x, y);
                v.push((*reported.borrow(), app.get_chip_corner_hot(), app.get_raw_corner_hot()));
            }
        }
        hover(app, 700.0, 300.0);
        v
    };
    app.set_stage_under_on(false);
    flush();
    let off = sample(&app);
    assert!(off.iter().any(|s| s.0.is_some()) && off.iter().any(|s| s.0.is_none()), "premise: points on and off the stage");
    app.set_stage_under_on(true);
    flush();
    assert_eq!(sample(&app), off, "the stage's input answers at the same points with the same stage-local cursor");
}

/// The part of the photo the zoomed region tile is prepared for: the window's part with the switch on (under the
/// title bar, the filmstrip's band and the grid dock), the viewing area with it off, the same for each Compare half
/// (A also under the dock; B's right side is the window's edge).
/// FALSIFIER: return the viewing area from `roi::stage_draw_area` (or the half's box from `compare_draw_areas`)
/// whatever the switch: the region stops at the viewing area.
#[test]
fn the_prepared_region_covers_the_window() {
    use crate::roi::{compare_draw_areas, stage_draw_area, visible_fraction};
    let app = boot(1200.0, 800.0);
    open_grid(&app, 3);
    app.set_zoom(3.0);
    app.set_stage_under_on(false);
    flush();
    let (sx, ct, sw, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_w(), app.get_stage_h());
    assert_eq!(stage_draw_area(&app), (0.0, 0.0, sw, sh), "off: the viewing area");
    app.set_stage_under_on(true);
    flush();
    assert_eq!(stage_draw_area(&app), (-sx, -ct, sw, sh + 102.0), "on: the window's part");
    let (ix, iy, iw, ih) = (app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h());
    let (u0, v0, u1, v1) = visible_fraction(ix, iy, iw, ih, stage_draw_area(&app)).expect("on screen");
    // the fractions are the window's corners in the photo
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(near(u0, (-sx - ix) / iw) && near(v0, (-ct - iy) / ih), "from the window's top-left");
    assert!(near(u1, (sw - ix) / iw) && near(v1, (sh + 102.0 - iy) / ih), "to the window's bottom-right");
    // what it costs: the region grows by the window over the viewing area
    let (a0, b0, a1, b1) = visible_fraction(ix, iy, iw, ih, (0.0, 0.0, sw, sh)).expect("on screen");
    let ratio = ((u1 - u0) * (v1 - v0)) / ((a1 - a0) * (b1 - b0));
    let want = (1200.0 * 800.0) / (sw * sh);
    assert!((ratio - want).abs() < 1e-3, "the region's area grows by the window over the viewing area ({ratio} vs {want})");
    // Compare's halves
    let (hw, hh) = ((sw - 2.0) / 2.0, sh);
    assert_eq!(compare_draw_areas(&app, hw, hh), ((-sx, -ct, hw, hh + 102.0), (0.0, -ct, hw, hh + 102.0)));
    app.set_film_visible(false);
    flush();
    assert_eq!(stage_draw_area(&app).3, app.get_stage_h(), "no filmstrip: the window's bottom is the stage's");
    app.set_stage_under_on(false);
    flush();
    let (hh2, hw2) = (app.get_stage_h(), hw);
    assert_eq!(compare_draw_areas(&app, hw2, hh2), ((0.0, 0.0, hw2, hh2), (0.0, 0.0, hw2, hh2)), "off: the half's box");
}

/// Compare with the switch on: each half's continuation draws the same photo at exactly the half's own rectangle
/// (so the picture under the bars continues the one in the half), reaches past the viewing area, and is drawn only
/// while the photo is larger than its half.
/// FALSIFIERS: drop `y: root.under-top` from the continuation's inner rectangle (its photo sits a title bar
/// higher), or its `visible:` gate (drawn at Fit).
#[test]
fn each_compare_half_continues_under_the_bars() {
    let app = boot(1200.0, 800.0);
    open_grid(&app, 3);
    app.set_compare(true);
    app.set_cmp_aspect_a(1.5);
    app.set_cmp_aspect_b(0.66);
    app.set_stage_under_on(true);
    flush();
    for id in ["MainWindow::cmpaunderphoto", "MainWindow::cmpbunderphoto"] {
        assert_eq!(rect(&app, id), None, "{id}: not drawn at Fit");
    }
    app.set_zoom(3.0);
    app.set_cmp_pan_fx(0.3);
    app.set_cmp_pan_fy(-0.6);
    flush();
    for (own, under) in [("MainWindow::cmpaphoto", "MainWindow::cmpaunderphoto"), ("MainWindow::cmpbphoto", "MainWindow::cmpbunderphoto")] {
        let o = rect(&app, own).expect("the half's own photo");
        let u = rect(&app, under).expect("its continuation");
        assert_eq!(u, o, "{under}: exactly the half's own rectangle");
    }
    let ct = app.get_content_top();
    let (x, y, w, h) = rect(&app, "MainWindow::cmpaunder").expect("A's continuation");
    assert_eq!((x, y, h), (0.0, 0.0, 800.0), "A's reaches the window's left, top and bottom");
    assert!(w > app.get_stage_x(), "and its own column");
    let (_, yb, _, hb) = rect(&app, "MainWindow::cmpbunder").expect("B's continuation");
    assert_eq!((yb, hb), (0.0, 800.0), "B's reaches the window's top and bottom");
    assert!(ct > 0.0);
}

/// A3e (RULINGS-A3 row 2): THE SIDE BAND'S PICTURE OF COMPARE'S HALF A IS WHERE HALF A IS DRAWN, from one source: the
/// photo's rectangle and its region tile's that `soft_edge_wire::side_scene` composes are exactly the rectangles of
/// half A's own `cmpaphoto` and region tile as laid out, at window sizes whose halves are not whole pixels, at 100 and
/// 150 %, panned, with the focus on either half; the clip is half A's right edge.
/// FALSIFIER (run): work half A out again in `side_scene` from the stage's width (`ox + (app.get_stage_w() / 2.0 -
/// app.get_cmp_a_w()) / 2.0 + ...`, the gap forgotten): the rectangles part by a pixel.
#[test]
fn the_side_band_reads_half_a_from_where_it_is_drawn() {
    for (w, h, scale, focus) in [(1200.0f32, 800.0f32, 1.0f32, 0), (1233.0, 817.0, 1.0, 1), (1201.0, 801.0, 1.5, 0)] {
        let app = boot(w, h);
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        app.window().set_size(slint::LogicalSize::new(w, h));
        open_grid(&app, 3);
        app.set_compare(true);
        app.set_cmp_focus(focus);
        app.set_photo_a(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(300, 200)));
        app.set_region_photo_a(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(80, 60)));
        app.set_cmp_aspect_a(1.5);
        app.set_cmp_aspect_b(0.66);
        app.set_stage_under_on(true);
        app.set_zoom(3.0);
        app.set_cmp_pan_fx(0.3);
        app.set_cmp_pan_fy(-0.6);
        app.set_region_a_u0(0.2);
        app.set_region_a_v0(0.15);
        app.set_region_a_u1(0.85);
        app.set_region_a_v1(0.9);
        app.set_region_a_active(true);
        flush();
        let s = app.window().scale_factor();
        assert_eq!(s, scale, "premise: the window's scale");
        let p = crate::soft_edge_wire::side_scene(&app, &crate::soft_edge_wire::layout_of(&app)).photo.expect("half A's photo");
        let dev = |r: (f32, f32, f32, f32)| [r.0 * s, r.1 * s, r.2 * s, r.3 * s];
        // Within a thousandth of a device pixel (the same sums, added in another order).
        let same = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-3);
        let own = rect(&app, "MainWindow::cmpaphoto").expect("half A's photo, drawn");
        // `side_scene` places the photo's own pixels `contain` in that box; the box is the element's.
        let want = crate::soft_edge_wire::contain(dev(own), (300, 200));
        assert!(same(want, p.rect), "{w}x{h} at {scale}: the photo's rectangle {:?}, drawn at {want:?}", p.rect);
        let tiles: Vec<E> = E::find_by_element_type_name(&app, "Image")
            .filter(|e| e.size().width > 0.0 && (e.size().width - (0.85 - 0.2) * own.2).abs() < 1e-3)
            .collect();
        assert!(!tiles.is_empty(), "half A's region tile, drawn");
        let (tp, ts) = (tiles[0].absolute_position(), tiles[0].size());
        let (got, want) = (p.region.as_ref().map(|r| r.1).expect("a region tile"), dev((tp.x, tp.y, ts.width, ts.height)));
        assert!(same(got, want), "{w}x{h} at {scale}: the region tile's rectangle {got:?}, drawn at {want:?}");
        let a = rect(&app, "MainWindow::cmpa").expect("half A");
        assert!((p.clip[2] - (a.0 + a.2) * s).abs() < 1e-3, "{w}x{h} at {scale}: the clip ends at half A's right edge");
    }
}

/// The review of the new look, fix 1: THE BOTTOM SHOW EDGE'S PICTURE OF COMPARE'S HALF B IS WHERE HALF B IS DRAWN. The
/// photo's rectangle and its region tile's that `soft_edge_wire::show_scene` composes (from the root's `cmp-b-*`) are the
/// rectangles of half B's own `cmpbphoto` and region tile as laid out (the `cmp` block keeps its own expressions, so the
/// frames stay byte for byte: this row holds the two together), at window sizes whose halves are not whole pixels, at
/// 100 and 150 %, panned; its clip starts at half B's left edge; half A is the side band's picture of it.
/// FALSIFIER (run): leave the halves' gap out of `cmp-b-left` (`root.cmp-hw` alone): the rectangles part by 2 px.
#[test]
fn the_show_edge_reads_half_b_from_where_it_is_drawn() {
    for (w, h, scale) in [(1200.0f32, 800.0f32, 1.0f32), (1233.0, 817.0, 1.0), (1201.0, 801.0, 1.5)] {
        let app = boot(w, h);
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        app.window().set_size(slint::LogicalSize::new(w, h));
        open_grid(&app, 3);
        app.set_compare(true);
        app.set_photo_b(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(200, 300)));
        app.set_region_photo_b(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(60, 80)));
        app.set_photo_a(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(300, 200)));
        app.set_cmp_aspect_a(1.5);
        app.set_cmp_aspect_b(200.0 / 300.0);
        app.set_stage_under_on(true);
        app.set_zoom(2.6);
        app.set_cmp_pan_fx(-0.4);
        app.set_cmp_pan_fy(0.7);
        app.set_region_b_u0(0.15);
        app.set_region_b_v0(0.2);
        app.set_region_b_u1(0.9);
        app.set_region_b_v1(0.85);
        app.set_region_b_active(true);
        flush();
        let s = app.window().scale_factor();
        let p = crate::soft_edge_wire::show_scene(&app, false, &crate::soft_edge_wire::layout_of(&app)).photo_b.expect("half B's photo");
        let dev = |r: (f32, f32, f32, f32)| [r.0 * s, r.1 * s, r.2 * s, r.3 * s];
        let same = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-3);
        let own = rect(&app, "MainWindow::cmpbphoto").expect("half B's photo, drawn");
        let want = crate::soft_edge_wire::contain(dev(own), (200, 300));
        assert!(same(want, p.rect), "{w}x{h} at {scale}: the photo's rectangle {:?}, drawn at {want:?}", p.rect);
        let tiles: Vec<E> = E::find_by_element_type_name(&app, "Image")
            .filter(|e| e.size().width > 0.0 && (e.size().width - (0.9 - 0.15) * own.2).abs() < 1e-3)
            .collect();
        assert!(!tiles.is_empty(), "half B's region tile, drawn");
        let (tp, ts) = (tiles[0].absolute_position(), tiles[0].size());
        let (got, want) = (p.region.as_ref().map(|r| r.1).expect("a region tile"), dev((tp.x, tp.y, ts.width, ts.height)));
        assert!(same(got, want), "{w}x{h} at {scale}: the region tile's rectangle {got:?}, drawn at {want:?}");
        let b = rect(&app, "MainWindow::cmpb").expect("half B");
        assert!((p.clip[0] - b.0 * s).abs() < 1e-3, "{w}x{h} at {scale}: the clip starts at half B's left edge");
    }
}

/// A3e (RULINGS-A3 rows 1 and 9): THE WINDOW'S OWN SIDE OF THE CONDITION. The window draws under its bars
/// (`stage-under`) only when Rust has switched the edge on (`stage-under-on`) and its bars are on screen and it is not
/// hosted under the Mac's separate bar: off with the switch off (legacy blur chosen, or the edge's condition false), with
/// the Mac's separate bar, and in fullscreen once the fade is over; on while the chrome fades into fullscreen.
/// FALSIFIER (run): drop `!root.mac-experiment-host` from `stage-under` (on under the Mac's bar: fails).
#[test]
fn the_window_draws_under_its_bars_only_when_the_edge_is_on() {
    let app = boot(1200.0, 800.0);
    flush();
    assert!(!app.get_stage_under(), "the switch off (legacy blur): the window as it was");
    app.set_stage_under_on(true);
    flush();
    assert!(app.get_stage_under(), "the switch on");
    app.set_mac_experiment_host(true);
    flush();
    assert!(!app.get_stage_under(), "the Mac's separate title bar");
    app.set_mac_experiment_host(false);
    app.set_immersive(true);
    flush();
    assert!(!app.get_chrome_shown() && !app.get_stage_under(), "fullscreen with Interface motion off: off at once");
    app.set_immersive(false);
    flush();
    assert!(app.get_chrome_shown() && app.get_stage_under(), "out of fullscreen: on at once");
}

//! A3d (16 November 2026): the edge handles, the hairline at the grid's edge, the two scroll sliders and the soft
//! edge that comes up with a show handle (`memory_archive/rounds/2026-11-15_library_build/PLAN-A3.md` section 10;
//! brief `BRIEF-A3d-handles.md` there). Rig tests (Slint's testing backend, no window, no GPU): where things are, what
//! comes up under the pointer, what is mounted. The pixels (the colours over the soft edge, the hairline on whole
//! pixels, the band against its definition) are measured offscreen by `platform-tests/stage_look.rs`
//! (`FALCON_LOOK_EDGE=1`).

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot_folder as boot, flush, hover, press, rect, release};
use crate::ui;

fn count(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, &format!("MainWindow::{id}")).count()
}

/// ITEM 1 (PLAN-A3 section 10, ruling 1; BB1 B): THE HIDE HANDLES ARE GONE, IN EVERY LOOK. With the filmstrip and the
/// grid shown, the pointer at every place that used to bring a hide handle (the stage's bottom band above the strip,
/// the strip's top band, the dock's right lane, the stage's left band beside the dock) brings no handle and draws no
/// chevron there, with the soft edge off and on. The show handles stay: with
/// the strip hidden the stage's bottom band brings the bottom handle with the filmstrip icon, with the grid closed the
/// stage's left band brings the left handle with the grid icon; a press on either opens its section, and the handle
/// does not turn into a hide handle: it goes (and takes no further press).
///
/// FALSIFIER (run): give the stage's bottom zone its half-depth band back without `!root.film-visible`
/// (`self.mouse-y >= parent.height - (root.film-visible ? Theme.edge-zone / 2 : Theme.edge-zone)`) together with the
/// overlay's `!root.film-visible`: the bottom handle comes up above the shown strip.
#[test]
fn the_hide_handles_are_gone_and_the_show_handles_stay() {
    let (w, h) = (1440.0f32, 900.0f32);
    let app = boot(w, h);
    for under in [false, true] {
        app.set_stage_under_on(under);
        app.set_film_visible(true);
        app.set_grid_open(true);
        app.set_grid_dock_w(392.0);
        flush();
        let dock = app.get_grid_dock_w();
        for (x, y, what) in [
            (w / 2.0, h - 102.0 - 8.0, "the stage's bottom band above the strip"),
            (w / 2.0, h - 102.0 + 18.0, "the strip's top band"),
            (dock - 4.0, h / 2.0, "the dock's right lane"),
            (dock + 8.0, h / 2.0, "the stage's left band beside the dock"),
        ] {
            hover(&app, w / 2.0, h / 3.0);
            hover(&app, x, y);
            assert_eq!(count(&app, "bpill") + count(&app, "lpill"), 0, "edge {under}: {what} brings a handle");
            let near = E::find_by_element_type_name(&app, "ChevronGlyph").filter(|c| {
                let r = rect(c);
                (r.0 + r.2 / 2.0 - x).abs() < 100.0 && (r.1 + r.3 / 2.0 - y).abs() < 100.0
            });
            assert_eq!(near.count(), 0, "edge {under}: {what}: a chevron is drawn there");
        }
        // the show handles
        app.set_film_visible(false);
        app.set_grid_open(false);
        flush();
        hover(&app, w / 2.0, h / 3.0);
        hover(&app, w / 2.0, h - 10.0);
        assert_eq!(count(&app, "bpill"), 1, "edge {under}: the strip hidden, the bottom band brings the show handle");
        let b = rect(&E::find_by_element_id(&app, "MainWindow::bpill").next().expect("bpill"));
        assert_eq!(E::find_by_element_type_name(&app, "FilmViewGlyph").filter(|g| rect(g).1 > b.1 - 1.0).count(), 1, "its filmstrip icon");
        let (cx, cy) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
        hover(&app, cx, cy);
        press(&app, cx, cy);
        release(&app, cx, cy);
        assert!(app.get_film_visible(), "edge {under}: the show handle opens the strip");
        assert_eq!(count(&app, "bpill"), 0, "edge {under}: once the strip shows, the handle goes (it never turns into a hide handle)");
        press(&app, cx, cy);
        release(&app, cx, cy);
        assert!(app.get_film_visible(), "edge {under}: a second press where the handle was does not hide the strip again");
        hover(&app, w / 2.0, h / 3.0);
        hover(&app, 8.0, h / 2.0);
        assert_eq!(count(&app, "lpill"), 1, "edge {under}: the grid closed, the left band brings the show handle");
        let l = rect(&E::find_by_element_id(&app, "MainWindow::lpill").next().expect("lpill"));
        let (cx, cy) = (l.0 + l.2 / 2.0, l.1 + l.3 / 2.0);
        hover(&app, cx, cy);
        press(&app, cx, cy);
        release(&app, cx, cy);
        assert!(app.get_grid_open(), "edge {under}: the show handle opens the grid");
        assert_eq!(count(&app, "lpill"), 0, "edge {under}: once the grid shows, the handle goes");
    }
}

/// ITEM 2 (PLAN-A3 section 10, ruling 3; SE5): WITH THE SOFT EDGE ON, THE SHOW HANDLES ARE DARK GLASS 55. Each handle
/// follows `glass`, which the window binds to the soft edge (`stage-under`): in the rig, the hover wash over the glass
/// is mounted on both handles only with the edge on (with it off the solid face carries today's hover). The colours
/// themselves are measured offscreen (`stage_look.rs`, `handle_check`); that the dark glass's two values are written
/// once is the rule `the_dark_glass_colours_are_written_once` in `slint_rules_tests.rs`.
///
/// FALSIFIER (run): drop `glass: root.stage-under;` from the bottom handle in main_window.slint: the bottom handle's wash
/// is not mounted with the edge on.
#[test]
fn the_show_handles_wear_dark_glass_over_the_soft_edge() {
    let app = boot(1440.0, 900.0);
    app.set_film_visible(false);
    app.set_grid_open(false);
    for under in [false, true] {
        app.set_stage_under_on(under);
        flush();
        hover(&app, 720.0, 300.0);
        hover(&app, 720.0, 890.0);
        assert_eq!(count(&app, "bpill"), 1, "the bottom handle up");
        assert_eq!(E::find_by_element_id(&app, "EdgePillBottom::wash").count(), usize::from(under), "edge {under}: the bottom handle's wash over the glass");
        hover(&app, 720.0, 300.0);
        hover(&app, 8.0, 450.0);
        assert_eq!(count(&app, "lpill"), 1, "the left handle up");
        assert_eq!(E::find_by_element_id(&app, "EdgePillLeft::wash").count(), usize::from(under), "edge {under}: the left handle's wash over the glass");
    }
}

/// ITEM 3 (PLAN-A3 section 10, ruling 4; SE7 B): WHAT COMES UP WITH A SHOW HANDLE. The layout puts the show handle's
/// edge (170 deep, blur 13 u^3, shade 0.50 u^3, the long tail) into the free slot only: the bottom slot with the
/// filmstrip hidden, the side slot with the grid closed, from the window's bottom and left edges, on whole pixels at
/// every scale; the filmstrip's band and the grid's side band win their slots. The review's fix 1 (RULINGS-NEWLOOK):
/// the bottom show edge has a canvas of its own (drawn from the photo before the frame), so the marker canvas holds the
/// title bar's band and the filmstrip's only, whichever band holds the bottom slot; with the grid open the bottom show
/// edge covers the stage's width only, from the stage's left edge. In the window: with the soft edge on, the
/// handle's reveal brings its edge (`show-edge-bottom`, `show-edge-side`, read by `layout_of`) and no black gradient;
/// with the edge off, today's gradient.
///
/// FALSIFIER (run): give the show handle's edge the filmstrip band's numbers (`SHOW_SIGMA` 40.0): the definition row
/// fails (and the offscreen reference with it).
#[test]
fn a_show_handle_brings_its_soft_edge_not_the_gradient() {
    use crate::soft_edge_wire::{layout, layout_of, rows_for, Band, SHOW_LEN, START_TONE};
    use falcon_gpu::soft_edge::{Curve, EdgeSide};
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let frame = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let r = rows_for(SHOW_LEN, scale);
        let l = layout(frame, scale, false, None, (true, true), 0.0);
        assert_eq!(l.rect(Band::Bottom), Some([0, frame.1 - r, frame.0, r]), "at {scale}: the bottom slot");
        assert_eq!(l.rect(Band::Side), Some([0, 0, r, frame.1]), "at {scale}: the side slot");
        assert_eq!(l.clip(Band::Bottom), Some([0, 0, frame.0 as i32, r as i32]), "at {scale}: its own canvas, from its corner");
        assert!(!l.marker(Band::Bottom) && l.marker(Band::Top), "at {scale}: not read from the frame");
        assert_eq!(l.canvas_need(), (frame.0, l.top + l.film_rows), "at {scale}: the marker canvas does not hold it");
        // The grid open, the filmstrip hidden: the stage's width only (the dock 392 px wide, its tiles ending at 384).
        let grid = layout(frame, scale, false, Some(384.0), (true, false), 392.0);
        let sx = (392.0 * scale).round() as u32;
        assert_eq!(grid.rect(Band::Bottom), Some([sx, frame.1 - r, frame.0 - sx, r]), "at {scale}: the photo area only");
        assert_eq!(grid.clip(Band::Bottom), Some([0, 0, (frame.0 - sx) as i32, r as i32]));
        for (b, from) in [(Band::Bottom, EdgeSide::Bottom), (Band::Side, EdgeSide::Left)] {
            let e = l.band(b, START_TONE).expect("the show edge");
            assert!(l.is_show(b));
            assert_eq!((e.from, e.length, e.sigma_edge, e.blur, e.shade_edge, e.shade), (from, 170.0, 13.0, Curve::Cubic, 0.50, Curve::Cubic), "at {scale}: section 2's last row");
        }
        // the slots taken: the filmstrip's band and the grid's side band win
        let taken = layout(frame, scale, true, Some(384.0), (true, true), 392.0);
        assert!(!taken.is_show(Band::Bottom) && !taken.is_show(Band::Side), "at {scale}: no show edge in a taken slot");
        assert_eq!(taken.band(Band::Bottom, START_TONE).map(|b| b.length), Some(108.0));
        assert_eq!(taken.band(Band::Side, START_TONE).map(|b| b.length), Some(400.0));
        assert_eq!(taken.canvas_need(), l.canvas_need(), "at {scale}: one canvas whichever band holds the bottom slot");
        let rest = layout(frame, scale, false, None, (false, false), 0.0);
        assert_eq!((rest.rect(Band::Bottom), rest.rect(Band::Side)), (None, None), "at {scale}: no handle up, no edge (a sharp cut)");
    }
    let app = boot(1440.0, 900.0);
    app.set_film_visible(false);
    app.set_grid_open(false);
    for under in [false, true] {
        app.set_stage_under_on(under);
        flush();
        hover(&app, 720.0, 300.0);
        assert!(!app.get_show_edge_bottom() && !app.get_show_edge_side(), "edge {under}: nothing up at rest");
        hover(&app, 720.0, 890.0);
        assert!(app.get_show_edge_bottom(), "edge {under}: the bottom handle's reveal");
        assert!(layout_of(&app).is_show(Band::Bottom), "edge {under}: the layout brings its edge");
        assert_eq!(count(&app, "bscrim"), usize::from(!under), "edge {under}: the black gradient only with the edge off");
        hover(&app, 720.0, 300.0);
        hover(&app, 8.0, 450.0);
        assert!(app.get_show_edge_side() && !app.get_show_edge_bottom(), "edge {under}: the left handle's reveal");
        assert!(layout_of(&app).is_show(Band::Side));
        assert_eq!(count(&app, "lscrim"), usize::from(!under), "edge {under}: the black gradient only with the edge off");
    }
}

/// ITEM 4 (PLAN-A3 section 10, rulings 5 and 6; SE22 B): WITH THE SOFT EDGE ON, THE HAIRLINE AND THE GRAB SIT WHERE THE
/// SIDE EDGE ENDS. At every scale, with the side band's slot where the wiring puts it (16 px past the tiles): the grab
/// zone (5 px, as today) is centred on the hairline; the hairline is `Theme.line-px(1px)` wide from the band's end,
/// from the title bar's bottom to the filmstrip's top (to the window's bottom with the strip hidden); nothing at rest;
/// it comes up with the pointer in the zone whichever side the pointer enters from (the dock's or the photo's) and stays
/// while the width is pressed; it never comes back by itself after the grid closes under the pointer; the dock's
/// divider is not drawn. With the edge off: today's grab at the dock's boundary, the divider, no hairline.
///
/// FALSIFIER (run): leave the grab zone at the dock's boundary with the edge on (`x: 0` for the whole ternary): the
/// zone is not centred on the hairline.
#[test]
fn the_hairline_and_the_grab_sit_where_the_soft_edge_ends() {
    let (w, h) = (1440.0f32, 900.0f32);
    for s in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let app = boot(w, h);
        app.global::<ui::Theme>().set_device_scale(s);
        app.set_grid_open(true);
        app.set_grid_dock_w(392.0);
        app.set_film_visible(true);
        let end = (400.0 * s).round() / s; // the band's end on whole real pixels, as `soft_edge_wire::place` gives it
        let lw = ((s.round()).max(1.0)) / s;
        for under in [false, true] {
            app.set_stage_under_on(under);
            app.set_edge_side(ui::GlassSlot { on: under, x: 0.0, y: 0.0, w: end, h, fx: 0.0, fy: 0.0, fw: end, fh: h, ..Default::default() });
            flush();
            hover(&app, w * 0.75, h / 2.0);
            let grab = rect(&E::find_by_element_id(&app, "MainWindow::splitta").next().expect("the grab"));
            assert_eq!(count(&app, "edgeline"), 0, "{s} edge {under}: nothing at rest");
            assert_eq!(count(&app, "dockdiv"), usize::from(!under), "{s} edge {under}: the dock's divider only with the edge off");
            if !under {
                assert_eq!((grab.0, grab.2), (392.0, 5.0), "{s}: today's grab at the dock's boundary");
                hover(&app, grab.0 + 2.5, h / 2.0);
                assert_eq!(count(&app, "edgeline"), 0, "{s}: no hairline with the edge off");
                continue;
            }
            assert!((grab.0 + grab.2 / 2.0 - (end + lw / 2.0)).abs() < 1e-3 && grab.2 == 5.0, "{s}: the grab {grab:?} centred on the hairline at {end} + {lw}/2");
            for from in [grab.0 - 30.0, grab.0 + 40.0] {
                hover(&app, w * 0.75, h / 2.0);
                hover(&app, from, h / 2.0);
                hover(&app, grab.0 + 2.5, h / 2.0);
                let line = rect(&E::find_by_element_id(&app, "MainWindow::edgeline").next().unwrap_or_else(|| panic!("{s}: the hairline, entered from x {from}")));
                assert!((line.0 - end).abs() < 1e-3 && (line.2 - lw).abs() < 1e-3, "{s}: the hairline {line:?} at {end}, {lw} wide");
                assert!((line.0 * s - (line.0 * s).round()).abs() < 2e-3 && (line.2 * s - (line.2 * s).round()).abs() < 2e-3, "{s}: on whole real pixels");
                assert_eq!((line.1, line.3), (44.0, h - 44.0 - 102.0), "{s}: from the title bar's bottom to the filmstrip's top");
            }
            press(&app, grab.0 + 2.5, h / 2.0);
            assert_eq!(count(&app, "edgeline"), 1, "{s}: while the width is pressed");
            release(&app, grab.0 + 2.5, h / 2.0);
            app.set_film_visible(false);
            flush();
            hover(&app, grab.0 + 2.5, h / 2.0 + 1.0);
            let line = rect(&E::find_by_element_id(&app, "MainWindow::edgeline").next().expect("the hairline, the strip hidden"));
            assert_eq!(line.3, h - 44.0, "{s}: to the window's bottom with the strip hidden");
            app.set_film_visible(true);
            // the grid closed under the pointer and opened again: the hairline does not come back by itself
            app.set_grid_open(false);
            flush();
            app.set_grid_open(true);
            flush();
            assert_eq!(count(&app, "edgeline"), 0, "{s}: a stranded grab flag brought the hairline back");
        }
    }
}

/// A4 (PLAN-A3 section 12, ruling 2): THE WIDTH SNAP MEASURES FROM THE GRAB'S OWN PLACE. Dragging the grid's width
/// steps by whole columns when the pointer is half a column (64 px) past the place it was grabbed at, either way, so
/// the two thresholds are the same distance from the grab: with the soft edge on the hairline 16 px past the tiles
/// (`SIDE_PAST`; three columns' tiles end at 384), with it off the dock's boundary (392, today's formula). Pressed on
/// the grab and moved 63 px out keeps three columns; 65 px out gives four; 63 px in keeps three; 65 px in gives two.
///
/// FALSIFIER (run): measure from the dock's boundary with the edge on too (`- 8px` for the whole ternary in `splitta`'s
/// `moved`, the formula A3d left): with the edge on, 63 px out already gives four columns (the width grew after 56 px).
#[test]
fn the_width_snap_measures_from_the_grab_s_own_place() {
    use crate::soft_edge_wire::SIDE_PAST;
    let (w, h) = (1800.0f32, 900.0f32); // a window whose grid may take four columns
    for s in [1.0f32, 1.5] {
        let app = boot(w, h);
        app.global::<ui::Theme>().set_device_scale(s);
        app.set_grid_open(true);
        app.set_film_visible(true);
        let tiles = 384.0f32; // three columns: 8 + 2 x 128 + 120
        let end = ((tiles + SIDE_PAST) * s).round() / s;
        for under in [false, true] {
            app.set_stage_under_on(under);
            app.set_edge_side(ui::GlassSlot { on: under, x: 0.0, y: 0.0, w: end, h, fx: 0.0, fy: 0.0, fw: end, fh: h, ..Default::default() });
            let from = if under { tiles + SIDE_PAST } else { 392.0 };
            for (d, cols) in [(63.0f32, 3.0f32), (65.0, 4.0), (-63.0, 3.0), (-65.0, 2.0)] {
                app.set_grid_dock_w(392.0);
                flush();
                let grab = rect(&E::find_by_element_id(&app, "MainWindow::splitta").next().expect("the grab"));
                let (gx, gy) = (grab.0 + grab.2 / 2.0, h / 2.0);
                hover(&app, w * 0.75, gy);
                hover(&app, gx, gy);
                press(&app, gx, gy);
                hover(&app, from + d, gy);
                release(&app, from + d, gy);
                assert_eq!(app.get_grid_dock_w(), cols * 128.0 + 8.0, "{s} edge {under}: grabbed at {gx}, moved to {} ({d:+} from {from})", from + d);
                assert_eq!(app.get_grid_preferred_w(), app.get_grid_dock_w(), "{s} edge {under}: the drag writes the preference");
            }
        }
    }
}

/// The add-on review's A1: THE SNAP HAS ONE SOURCE FOR HOW FAR THE EDGE RUNS PAST THE TILES. The snap reads the grab's
/// place from the published edge (`edge-side`, which Rust lays out from `SIDE_PAST`), never a copy of the constant, so
/// an edge that ends anywhere else still steps the width half a column either side of its line: here the edge is
/// published 40 px past the tiles, as it would be the day `SIDE_PAST` is tuned to 40, and moved 63 px out keeps three
/// columns, 65 px out gives four, 63 px in keeps three and 65 px in gives two. The place is read at the press: a column
/// count republished during the drag, before the edge follows it, does not move the line the drag measures from.
///
/// FALSIFIER (run): the constant changed in one place only, `SIDE_PAST` = 40.0 in `soft_edge_wire.rs`: with this
/// snap, this test and A4's row (`the_width_snap_measures_from_the_grab_s_own_place`) both pass; with the snap's literal
/// `16px` put back in `splitta`'s `moved` as well, both fail (at 1.0 with the edge on, 63 px out already gives four
/// columns). FALSIFIER (run): the reach read in `moved` instead of at the press (the same expression as `grab-past`'s):
/// this test fails at 1.0 on the row with the columns republished (63 px out gives four), A4's row passes.
#[test]
fn the_width_snap_reads_the_edge_s_reach_from_the_edge() {
    let (w, h) = (1800.0f32, 900.0f32);
    for s in [1.0f32, 1.5] {
        let app = boot(w, h);
        app.global::<ui::Theme>().set_device_scale(s);
        app.set_grid_open(true);
        app.set_film_visible(true);
        app.set_stage_under_on(true);
        let tiles = 384.0f32; // three columns
        let end = ((tiles + 40.0) * s).round() / s;
        app.set_edge_side(ui::GlassSlot { on: true, x: 0.0, y: 0.0, w: end, h, fx: 0.0, fy: 0.0, fw: end, fh: h, ..Default::default() });
        for (d, cols) in [(63.0f32, 3.0f32), (65.0, 4.0), (-63.0, 3.0), (-65.0, 2.0)] {
            for republished in [false, true] {
                app.set_grid_cols(3);
                app.set_grid_dock_w(392.0);
                flush();
                let grab = rect(&E::find_by_element_id(&app, "MainWindow::splitta").next().expect("the grab"));
                let (gx, gy) = (grab.0 + grab.2 / 2.0, h / 2.0);
                hover(&app, w * 0.75, gy);
                hover(&app, gx, gy);
                press(&app, gx, gy);
                if republished {
                    app.set_grid_cols(4); // the tick's column count, ahead of the edge
                    flush();
                }
                hover(&app, end + d, gy);
                release(&app, end + d, gy);
                assert_eq!(app.get_grid_dock_w(), cols * 128.0 + 8.0, "{s}, columns republished {republished}: grabbed at {gx}, moved {d:+} from the line at {end}");
            }
        }
    }
}

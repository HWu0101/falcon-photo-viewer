//! THE LIBRARY'S SIDE EDGES AND ITS SCROLL BAR AT THE WINDOW'S EDGE (27 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-EDGES-the-librarys-side-borders.md` and its answers). The
//! owner: "also this black boarder on library view is too big, reduce it to minimal, and only keep slightly wider
//! boarder on the right edge so that it can fit the scroll bar in, and the small (about the spacing between photo
//! tiles) spacing on the left edge"; "at least the center of the scroll bar can sit on the edge of the 8px"; "is sitting
//! right on the edge possible? if possible implement that as an option toggleable in dev settings". The roll's tiles
//! start one tile gap in from the roll's left edge and end clear of the scroll bar (its inset and width, `BAR_INSET` or
//! `BAR_INSET_EDGE`, and `BAR_W`, roll_layout.rs; no gap between the bar and the tiles); the bar lies in the window's
//! resize zone, which has a hole where the bar is (`roll_bar_hole.rs`). The rig rows (Slint's testing backend, no
//! window, no GPU) measure the real bar against the layout at the roll's real width.

use crate::roll_layout::{CellSize, FixedCells, MonthCards, RollLayout, Viewport, YearCards, BAR_INSET, BAR_INSET_EDGE, BAR_W, GAP};
use crate::test_rig::{all, boot, by_id, click, flush, hover, mid, point_click};
use crate::ui;
use i_slint_backend_winit::winit::dpi::{PhysicalPosition, PhysicalSize};
use i_slint_backend_winit::winit::window::ResizeDirection;

const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const SIZES: [(&str, CellSize); 3] = [("Small", CellSize::SMALL), ("Medium", CellSize::MEDIUM), ("Large", CellSize::LARGE)];
/// The window's resize zone (`resize-border-width`, main_window.slint).
const ZONE: f64 = 8.0;

/// The Library shown in a 1440 x 900 window, the roll longer than the view (the bar shows), in one look and view.
fn library(glass: bool, full: bool, review: bool, edge: bool) -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    app.set_stage_under_on(glass);
    app.set_library_view(true);
    app.set_immersive(full);
    app.set_sel_open(review);
    app.set_roll_bar_on_edge(edge);
    app.set_roll_bar_vis(0.25);
    app.set_roll_bar_frac(0.0);
    hover(&app, 720.0, 450.0);
    app
}

/// THE LEFT EDGE IS THE TILES' GAP, at the three tile sizes, every scale Windows offers and every window width from
/// 560 to 3840 px: the first tile's left edge is exactly one gap (in real pixels: the gap as the layout rounds it) in
/// from the roll's left edge, the same distance as between two tiles; the month and year cards keep their own 8 px gap
/// there too.
///
/// FALSIFIER (roll_layout.rs, `Viewport::columns`): `left` two gaps in (run red: "Small at 560 px, 100: the left edge is
/// 8 real px, the gap 4").
#[test]
fn edges_the_left_edge_is_the_tiles_gap_at_the_three_sizes() {
    for scale in SCALES {
        let gap = (GAP * scale).round();
        for width in (560..=3840).step_by(7) {
            let view = Viewport::at(f64::from(width), scale);
            for (name, size) in SIZES {
                let layout = FixedCells::ungrouped(view, size, 500);
                let (first, second) = (layout.tile_rect(0).unwrap(), layout.tile_rect(1).unwrap());
                let left = first.x * scale;
                assert!((left - gap).abs() < 1e-6, "{name} at {width} px, {}: the left edge is {left} real px, the gap {gap}", scale * 100.0);
                let between = (second.x - first.x - first.w) * scale;
                assert!((between - gap).abs() < 1e-6, "{name} at {width} px: {between} real px between tiles");
            }
            let month = MonthCards::new(view, std::slice::from_ref(&(0..12))).tile_rect(0).unwrap();
            let year = YearCards::new(view, 3).tile_rect(0).unwrap();
            let card_gap = (8.0 * scale).round();
            assert!((month.x * scale - card_gap).abs() < 1e-6 && (year.x * scale - card_gap).abs() < 1e-6,
                "cards at {width} px: month {} year {} real px, their gap {card_gap}", month.x * scale, year.x * scale);
        }
    }
}

/// NO TILE LIES UNDER THE SCROLL BAR, at the three tile sizes, with the bar 4 px in (its centre line 8 px in) and on
/// the window's edge: (1) the layout, at every scale and width, ends every row at least the bar's inset and width
/// (rounded up to real pixels) in from the right edge, and leaves fewer real pixels than columns beyond that; (2) the
/// real window (the rig, 100 %), in the window and the full view, in both looks, with and without the Review panel,
/// with Settings, DEVELOPER, "Library scroll bar at the window's edge" off and on: the bar is the 8 px it is at its
/// widest (it never grows under the pointer: its track and thumb, the soft look's rim included, stay inside it), 4 px
/// or 0 px in from the roll's right edge, and the last column of the layout at the roll's own width (and the window's
/// setting) ends at or before the bar's left edge.
///
/// FALSIFIERS: roll_layout.rs `ColumnGrid::new`'s `right` without `BAR_W` (run red: "Small at 560 px, 100, bar 4 px
/// in: the row ends 8 real px in"); roll.slint `rollbar`'s `x: parent.width - (root.bar-on-edge ? 8px : 16px)` (run
/// red: "the bar (1424.0, 44.0, 8.0, 856.0) is 8 px in, not 4").
#[test]
fn edges_no_tile_lies_under_the_scroll_bar_at_the_three_sizes() {
    for inset in [BAR_INSET, BAR_INSET_EDGE] {
        for scale in SCALES {
            let pad = ((inset + BAR_W) * scale).ceil();
            for width in (560..=3840).step_by(7) {
                let view = Viewport { width: f64::from(width), scale, bar_inset: inset };
                let window = (f64::from(width) * scale).round();
                for (name, size) in SIZES {
                    let layout = FixedCells::ungrouped(view, size, 500);
                    let mut columns = 1;
                    while layout.tile_rect(columns).unwrap().y == layout.tile_rect(0).unwrap().y { columns += 1; }
                    let last = layout.tile_rect(columns - 1).unwrap();
                    let right = window - ((last.x + last.w) * scale).round();
                    assert!(right >= pad, "{name} at {width} px, {}, bar {inset} px in: the row ends {right} real px in", scale * 100.0);
                    assert!(right - pad < columns as f64, "{name} at {width} px: {right} real px at the right for {columns} columns");
                }
            }
        }
    }
    for edge in [false, true] {
        for review in [false, true] {
            for full in [false, true] {
                for glass in [false, true] {
                    let at = format!("bar on the edge {edge}, review panel {review}, full view {full}, glass {glass}");
                    let app = library(glass, full, review, edge);
                    let roll = all(&app, "RollStage");
                    assert_eq!(roll.len(), 1, "{at}: the roll");
                    let roll = roll[0];
                    let bar = by_id(&app, "RollStage::rollbar");
                    assert!((bar.2 - BAR_W as f32).abs() < 1e-3, "{at}: the bar is {} wide", bar.2);
                    let inset = roll.0 + roll.2 - (bar.0 + bar.2);
                    let want = if edge { BAR_INSET_EDGE } else { BAR_INSET };
                    assert!((f64::from(inset) - want).abs() < 1e-3, "{at}: the bar {bar:?} is {inset} px in, not {want}");
                    let view = crate::inspection::RollSize::viewport(&app);
                    assert_eq!((view.width, view.bar_inset), (f64::from(roll.2), want), "{at}: the layout's view");
                    for (name, size) in SIZES {
                        let layout = FixedCells::ungrouped(view, size, 500);
                        let ends = (0..60).filter_map(|i| layout.tile_rect(i)).map(|r| f64::from(roll.0) + r.x + r.w).fold(0.0, f64::max);
                        assert!(ends <= f64::from(bar.0) + 1e-6, "{at}, {name}: the last tile ends at {ends}, past the bar's left edge {}", bar.0);
                    }
                }
            }
        }
    }
}

/// A PRESS ON THE BAR TAKES THE BAR; THE EDGE STILL RESIZES. The resize zone is decided in the window backend
/// (`falcon_resize_direction`, the vendored `i-slint-backend-winit`), less the hole Falcon names (`roll_bar_hole::hole`,
/// handed over each frame). With the Library shown, at 100 % and 150 %, at points d px in from the right edge, mid-height:
/// - the bar 4 px in (off): 0 to 4 px resize the window; 4 to 12 px (the bar) do not, and a press there reaches the bar
///   (the rig: it asks for a position, on the thumb and on the empty track alike);
/// - the bar on the edge (on): 0 to 2 px resize; 2 to 8 px (the bar less its outer 2 px) do not, and a press there
///   reaches the bar;
/// - without the Library, or with the whole roll in view (no bar), there is no hole: the zone resizes all its width;
/// - the corners: in the zone's bottom band (and its top band) a press on the bar's column is the window's corner
///   resize, not the bar (the hole covers the bar's whole height, and the bar reaches the window's bottom).
///
/// FALSIFIERS (roll_bar_hole.rs): `kept` always 0 (run red: "edge true, 100 %, 0.5 px in": no resize); the hole always
/// `None` (run red: "edge false: the bar has a hole"); (drag_resize_window.rs) the hole compared in real px, not logical
/// (run red: "edge false, 150 %, 4.5 px in": a resize); the bands not left out (`band` always false; run red: "edge
/// false, 100 %, bottom band, 5 px in: the corner").
#[test]
fn edges_a_press_on_the_bar_takes_the_bar_and_the_edge_still_resizes() {
    let at_d = |hole: Option<[f64; 4]>, scale: f64, d: f64| {
        i_slint_backend_winit::falcon_set_resize_hole(hole);
        let size = PhysicalSize::new((1440.0 * scale) as u32, (900.0 * scale) as u32);
        let got = i_slint_backend_winit::falcon_resize_direction(size, PhysicalPosition::new((1440.0 - d) * scale, 450.0 * scale), ZONE, scale);
        i_slint_backend_winit::falcon_set_resize_hole(None);
        got
    };
    for edge in [false, true] {
        let app = library(true, false, false, edge);
        let hole = crate::roll_bar_hole::hole(&app);
        assert!(hole.is_some(), "edge {edge}: the bar has a hole");
        for scale in [1.0, 1.5] {
            // the zone is 8 real px (upstream compares the window's 8 with real pixels): 8 / scale logical px
            let zone = ZONE / scale;
            for d in [0.5, 1.5, 2.5, 3.5, 4.5, 6.0, 7.5, 11.5] {
                let in_bar = if edge { (2.0..8.0).contains(&d) } else { (4.0..12.0).contains(&d) };
                let want = (!in_bar && d < zone).then_some(ResizeDirection::East);
                assert_eq!(at_d(hole, scale, d), want, "edge {edge}, {} %, {d} px in", scale * 100.0);
            }
        }
        // the corners: the bottom band (the bar reaches the window's bottom: the hole does too) and the top band (the
        // hole stretched to the window's top, as if the bar reached it) resize: the corner within the zone's width, the
        // edge beside it
        let [_, hy, _, hh] = hole.unwrap();
        assert!(hy + hh >= 900.0 - 1e-6, "edge {edge}: the hole reaches the window's bottom ({hy} + {hh})");
        for scale in [1.0, 1.5] {
            let size = PhysicalSize::new((1440.0 * scale) as u32, (900.0 * scale) as u32);
            for (band, y, want) in [("bottom", 900.0 * scale - 2.0, ResizeDirection::SouthEast), ("top", 2.0, ResizeDirection::NorthEast)] {
                for d in if edge { [3.0, 6.0] } else { [5.0, 6.0] } {
                    i_slint_backend_winit::falcon_set_resize_hole(hole.map(|[x, _, w, _]| [x, 0.0, w, 900.0]));
                    let got = i_slint_backend_winit::falcon_resize_direction(size, PhysicalPosition::new((1440.0 - d) * scale, y), ZONE, scale);
                    i_slint_backend_winit::falcon_set_resize_hole(None);
                    let edge_only = if band == "bottom" { ResizeDirection::South } else { ResizeDirection::North };
                    let want = Some(if d * scale < ZONE { want } else { edge_only });
                    assert_eq!(got, want, "edge {edge}, {} %, {band} band, {d} px in: the corner", scale * 100.0);
                }
            }
        }
        // the bar takes the press on its pixels in the zone: on the thumb (at the top, the roll at its start) and on
        // the empty track (lower down)
        let bar = by_id(&app, "RollStage::rollbar");
        let got = std::rc::Rc::new(std::cell::Cell::new(None::<f32>));
        let g = got.clone();
        app.on_roll_seek(move |f| g.set(Some(f)));
        let x = 1440.0 - if edge { 3.0 } else { 6.0 };
        assert!((bar.0..bar.0 + bar.2).contains(&x), "edge {edge}: {x} is on the bar {bar:?}");
        for (y, what) in [(bar.1 + 20.0, "the thumb"), (bar.1 + bar.3 * 0.8, "the track")] {
            click(&app, x, y);
            assert!(got.take().is_some(), "edge {edge}: a press on {what} at {x} asks for no position");
        }
        app.set_roll_bar_vis(1.0);
        flush();
        assert_eq!(crate::roll_bar_hole::hole(&app), None, "edge {edge}: the whole roll in view, no bar, no hole");
        app.set_library_view(false);
        flush();
        assert_eq!(crate::roll_bar_hole::hole(&app), None, "edge {edge}: the photo view, no hole");
        assert_eq!(at_d(None, 1.0, 6.0), Some(ResizeDirection::East), "no hole: 6 px in resizes");
    }
}

/// The settings record as the app saves it (`build_settings` off the window), as `library_settings_tests.rs` reads it.
fn snapshot(app: &ui::MainWindow) -> crate::support::Settings {
    crate::support::build_settings(app, true, true, &std::collections::HashMap::new(), "", "", &[], &[], "name.asc", &[], &[],
        &std::collections::BTreeMap::new(), false, crate::support::INFO_VIEW_STANDARD)
}

/// THE DEVELOPER ROW'S TWO STATES. Settings, DEVELOPER, "Library scroll bar at the window's edge": in DEVELOPER, under the
/// fold "Customize new glass UI" (open here, with the new glass; where it stands: `setfold_tests`); off at
/// the start; a click on it turns it on (the bar 0 px in, the layout's view laid
/// for it) and a second click off (4 px in); saved with the settings and read back at the start; an older settings file
/// without it reads as off; its words in Chinese.
///
/// FALSIFIERS (each run red with its message): main_window.slint `roll-bar-on-edge: true` ("off at the start");
/// settings_file.rs `roll_bar_on_edge: false` in `build_settings` ("click 0: saved"); main.rs the `set_roll_bar_on_edge`
/// line removed from `apply_library_settings` ("read back at the start"); inspection.rs `bar_inset` always `BAR_INSET`
/// ("click 0: the layout's view").
#[test]
fn edges_the_developer_row_puts_the_bar_on_the_edge_and_is_saved() {
    let settle = |app: &ui::MainWindow| {
        hover(app, 800.0, 400.0);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
        crate::test_rig::flush_tree();
        hover(app, 800.0, 400.0);
    };
    // as `library_settings_tests.rs` opens the sheet: a folder on screen, nothing else open
    let app = crate::test_rig::boot_title_row(960.0, 6000.0);
    app.set_file_assoc_visible(false);
    app.set_welcome_open(false);
    app.set_grid_open(false);
    app.set_sel_open(false);
    app.set_glass_on(true);
    app.set_dev_glass_open(true);
    app.set_settings_open(true);
    settle(&app);
    let (dev, row) = (by_id(&app, "MainWindow::dev-cap"), by_id(&app, "MainWindow::librarybaredgerow"));
    assert!(row.1 > dev.1, "the row stands in DEVELOPER");
    app.set_library_view(true);
    app.set_roll_bar_vis(0.25);
    settle(&app);
    assert!(!app.get_roll_bar_on_edge(), "off at the start");
    assert!(!snapshot(&app).roll_bar_on_edge, "off is saved as off");
    for (step, on) in [(0, true), (1, false)] {
        let row = by_id(&app, "MainWindow::librarybaredgerow");
        assert!(row.1 + row.3 < 6000.0, "the row is in the sheet's view ({row:?})");
        let (x, y) = mid(row);
        point_click(&app, x, y);
        assert_eq!(app.get_roll_bar_on_edge(), on, "click {step}");
        assert_eq!(snapshot(&app).roll_bar_on_edge, on, "click {step}: saved");
        let want = if on { BAR_INSET_EDGE } else { BAR_INSET };
        assert_eq!(crate::inspection::RollSize::viewport(&app).bar_inset, want, "click {step}: the layout's view");
    }
    let read = |json: &str| crate::support::normalize_loaded_settings(serde_json::from_str::<crate::support::Settings>(json).unwrap());
    assert!(read(r#"{"roll_bar_on_edge":true}"#).roll_bar_on_edge && !read("{}").roll_bar_on_edge, "the stored value; an older file reads off");
    crate::apply_library_settings(&app, &read(r#"{"roll_bar_on_edge":true}"#));
    assert!(app.get_roll_bar_on_edge(), "read back at the start");
    let zh: serde_json::Value = serde_json::from_str(include_str!("../translations/zh-CN.json")).unwrap();
    assert!(zh["Library scroll bar at the window's edge"].as_str().is_some_and(|t| !t.is_empty()), "its words in Chinese");
}

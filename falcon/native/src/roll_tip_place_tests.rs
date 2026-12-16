//! THE PATH ON THE HOVERED LIBRARY TILE (the owner, 1 December 2026: "the small tooltip when hovering over the image in
//! library should appear on that photo when there are sufficient spacing, and only show below if there's not enough
//! space to fit in"; then, of its look there: "use the file name's look to keep consistent"; roll.slint `path-inside`,
//! main_window.slint `roll-tip`). Rows through the window with the real pointer move: where the path's badge fits
//! beside the drawn file-name badge with the badges' 4 px gap, each 4 px in from the cell's edges, inside the cell's
//! width, the path is drawn ON the photo at its bottom left corner in the file-name badge's look (`hoverpath`, a
//! `TileBadge` as `hovername` is) and no tooltip shows; where it does not (a long name, the smallest tile) it shows
//! under the tile in the app's tooltip as before: its left edge 14 px in, its top 3 px under the cell; no badge.
//! Generated listings, no picture worker.
//!
//! A tile of the last row the window's lower edge cuts (the review of 1 December, R1): the badge would not lie wholly in
//! view, so the path is the tooltip, held inside the window as before (`path-in-view`).
//!
//! FALSIFIERS (roll.slint, `path-inside`): made `false` (always the tooltip under the tile: the first row red); made
//! `root.hover-path != ""` (always on the tile: the second row red); `root.path-in-view` left out of `path-inside` (the third row red).
use super::*;
use std::cell::RefCell;
use super::open::{in_window, mouse, shown, wired};

/// Where the tooltip is drawn, as its host on the glass registry reports it (window logical px; no size while hidden).
fn tip(app: &ui::MainWindow) -> ui::GlassRect {
    crate::glass_registry::report(app, crate::glass_registry::GlassId::Tip).rect
}
fn cell(app: &ui::MainWindow) -> (f32, f32, f32, f32) {
    (app.get_roll_hover_x(), app.get_roll_hover_y(), app.get_roll_hover_w(), app.get_roll_hover_h())
}
/// An element's place and size in the window, and its drawn opacity.
fn drawn(app: &ui::MainWindow, id: &str) -> ((f32, f32, f32, f32), f32) {
    let e = E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is in the window"));
    let (p, s) = (e.absolute_position(), e.size());
    ((p.x, p.y, s.width, s.height), e.computed_opacity())
}
/// The words a badge shows (its one `Text`).
fn words(app: &ui::MainWindow, id: &str) -> String {
    let e = E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is in the window"));
    let text = e.query_descendants().match_type_name("Text").find_first().expect("the badge's text");
    text.accessible_label().expect("a Text's words").to_string()
}
/// A Library of one folder named `folder`, at the tile size `tile_w`, and the pointer moved onto its tile `rank`.
fn hovered(folder: &str, tile_w: f32) -> (ui::MainWindow, Rc<RefCell<RollView>>) {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec![folder.into()], 40, None);
    let (view, _) = wired(&app, &tree, 1);
    app.set_roll_tile_w(tile_w);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 40, true);
    point(&app, &view, 1);
    (app, view)
}
fn point(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, rank: usize) {
    let t = shown(view).layout.tile_rect(rank).unwrap();
    let (x, y) = in_window(app, view, t.x + 3.0, t.y + 3.0);
    mouse(app, x, y, None);
    flush();
    flush();
}

#[test]
fn the_path_stands_on_the_tile_at_its_bottom_left_in_the_file_name_s_look_when_it_fits() {
    let (app, view) = hovered("Event", 190.0);
    for rank in [1, 2] {
        point(&app, &view, rank);
        let c = cell(&app);
        assert!(app.get_roll_hover_on() && app.get_roll_hover_path() == "Event", "tile {rank} hovered, its path Event");
        let (path, o) = drawn(&app, "RollStage::hoverpath");
        let (name, _) = drawn(&app, "RollStage::hovername");
        assert_eq!(o, 1.0, "tile {rank}: the path's badge shows at once");
        assert_eq!(words(&app, "RollStage::hoverpath"), "Event", "tile {rank}: the whole path");
        assert!(4.0 + path.2 + 4.0 + name.2 + 4.0 <= c.2, "tile {rank}: it fits: {path:?} beside {name:?} in {c:?}");
        assert!((path.0 - (c.0 + 4.0)).abs() < 0.01, "tile {rank}: its left edge 4 px in: {path:?} in {c:?}");
        assert!((path.1 + path.3 - (c.1 + c.3 - 4.0)).abs() < 0.01, "tile {rank}: its bottom 4 px up: {path:?} in {c:?}");
        assert_eq!((path.3, name.3), (16.0, 16.0), "tile {rank}: the file-name badge's height");
        assert_eq!(app.global::<ui::Tip>().get_text(), "", "tile {rank}: no tooltip");
        assert!(tip(&app).w == 0.0, "tile {rank}: no tooltip drawn");
    }
}

#[test]
fn the_path_stays_under_the_tile_in_the_tooltip_when_it_does_not_fit() {
    // A long name at the usual size, and a short one at the smallest size: neither fits beside the file name.
    for (folder, tile_w) in [("A folder of photos from a long trip", 190.0f32), ("Event", 94.0)] {
        let (app, _view) = hovered(folder, tile_w);
        let c = cell(&app);
        assert_eq!(app.get_roll_hover_path(), folder);
        let ((_, _, pw, _), o) = drawn(&app, "RollStage::hoverpath");
        let ((_, _, nw, _), _) = drawn(&app, "RollStage::hovername");
        assert!(4.0 + pw + 4.0 + nw + 4.0 > c.2, "{folder} at {tile_w}: it does not fit: {pw} beside {nw} in {c:?}");
        assert_eq!(o, 0.0, "{folder} at {tile_w}: no path badge on the tile");
        assert_eq!(app.global::<ui::Tip>().get_text(), folder, "{folder} at {tile_w}: the whole path in the tooltip");
        let g = tip(&app);
        assert!(g.w > 0.0, "{folder} at {tile_w}: the tooltip shows at once");
        assert!((g.x - (c.0 + 14.0)).abs() < 0.01, "{folder} at {tile_w}: its left edge 14 px in: {} vs {}", g.x, c.0 + 14.0);
        assert!((g.y - (c.1 + c.3 + 3.0)).abs() < 0.01, "{folder} at {tile_w}: its top 3 px under the cell: {} vs {}", g.y, c.1 + c.3 + 3.0);
    }
}

#[test]
fn on_a_tile_the_window_s_lower_edge_cuts_the_path_is_the_tooltip_held_in_the_window() {
    // 760 px tall: the sixth row (683 to 800 at the top of the roll) is cut 40 px above its lower edge.
    let window_h = 760.0;
    let app = boot(1280.0, window_h);
    let tree = Tree::new(vec!["Event".into()], 200, None);
    let (view, _) = wired(&app, &tree, 1);
    app.set_roll_tile_w(190.0);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 200, true);
    let roll = rect(&app, "MainWindow::rollstage").unwrap();
    let bottom = roll.1 + roll.3;
    // The first tile of the row the roll's lower edge cuts, with room on both sides of the edge (its left column: away
    // from the bar, which stands in the middle).
    let snapshot = shown(&view);
    let rank = (0..200)
        .find(|&r| {
            let t = snapshot.layout.tile_rect(r).unwrap();
            let (top, low) = (in_window(&app, &view, t.x, t.y).1, in_window(&app, &view, t.x, t.y + t.h).1);
            top + 12.0 < bottom && low - 12.0 > bottom
        })
        .expect("a row cut by the roll's lower edge at this size");
    // On a tile of the first row, wholly in view, the path stands on the tile: it fits across at this size.
    point(&app, &view, 1);
    assert_eq!(drawn(&app, "RollStage::hoverpath").1, 1.0, "the path on a tile wholly in view");
    point(&app, &view, rank);
    let c = cell(&app);
    assert!(app.get_roll_hover_on() && c.1 + c.3 - 4.0 > bottom, "the cut tile hovered: {c:?}, the roll's edge at {bottom}");
    // (A badge wholly outside the window is not found at all: not drawn.)
    let o = E::find_by_element_id(&app, "RollStage::hoverpath").next().map_or(0.0, |e| e.computed_opacity());
    assert_eq!(o, 0.0, "no path badge on the cut tile");
    assert_eq!(app.global::<ui::Tip>().get_text(), "Event", "the path in the tooltip");
    let g = tip(&app);
    assert!(g.w > 0.0, "the tooltip shows");
    assert!((g.x - (c.0 + 14.0)).abs() < 0.01, "its left edge 14 px in: {} vs {}", g.x, c.0 + 14.0);
    assert!((g.y + g.h - (window_h - 3.0)).abs() < 0.01, "held inside the window, 3 px above its edge: {g:?}");
}

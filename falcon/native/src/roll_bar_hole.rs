//! THE LIBRARY'S SCROLL BAR IN THE WINDOW'S RESIZE ZONE (27 November 2026). The borderless window's resize zone is
//! decided in the window backend, before the interface sees the pointer: on each pointer move the vendored
//! `i-slint-backend-winit` (`drag_resize_window.rs`) asks whether the pointer is within `resize-border-width` (8,
//! compared with the pointer's place in real pixels) of an edge, sets the resize cursor, and a left press there starts
//! the system's resize and never reaches the interface. The Library's scroll bar lies in that zone (its centre line
//! 8 px in from the right edge; on the edge with Settings, DEVELOPER, "Library scroll bar at the window's edge"), so
//! Falcon names the bar's rectangle as the zone's one hole (`falcon_set_resize_hole`, a Falcon patch of that backend):
//! a press on the bar's pixels reaches the bar (its thumb or its track), and the pixels right of the bar keep resizing
//! the window. With the bar on the edge the hole leaves the outermost `RESIZE_KEEP` px of the bar to the resize, so the
//! right edge can still be dragged. The backend leaves the zone's top and bottom bands out of the hole, so the window's
//! corners keep resizing where the bar reaches them (a press there would otherwise take the bar, whose track clamps a
//! press below it to the roll's end). The owner, 27 November 2026: "is sitting right on the edge possible? if possible
//! implement that as an option toggleable in dev settings".

use crate::roll_layout::{BAR_INSET, BAR_INSET_EDGE, BAR_W};
use crate::ui;

/// With the bar on the window's edge, the outermost strip (logical px) that still resizes the window.
pub(crate) const RESIZE_KEEP: f64 = 2.0;

/// The hole, `[x, y, width, height]` in the window's logical px: the bar's rectangle (`rollbar`, roll.slint, whose
/// place `BAR_INSET`, `BAR_INSET_EDGE` and `BAR_W` mirror) less any part within `RESIZE_KEEP` of the right edge; `None`
/// while the bar is not there (the Library not shown, or the whole roll in view). The front page of folder cards
/// scrolls with the same bar at the same place (front_page.slint, `pagebar`): while it is shown with a page taller than
/// its view, the hole is that bar's; and so does the start screen while its pinned folders do not fit (`startbar`).
pub(crate) fn hole(app: &ui::MainWindow) -> Option<[f64; 4]> {
    let inset = if app.get_roll_bar_on_edge() { BAR_INSET_EDGE } else { BAR_INSET };
    if !app.get_library_mounted() {
        let [right, y, h] = crate::front_page_view::bar_column(app)?;
        let kept = (RESIZE_KEEP - inset).max(0.0);
        return Some([right - inset - BAR_W, y, BAR_W - kept, h]);
    }
    if app.get_roll_bar_vis() >= 1.0 {
        return None;
    }
    let right = f64::from(app.get_roll_view_x() + app.get_roll_view_w());
    let kept = (RESIZE_KEEP - inset).max(0.0);
    let (y, h) = (f64::from(app.get_roll_view_y()), f64::from(app.get_roll_view_h()));
    Some([right - inset - BAR_W, y, BAR_W - kept, h])
}

/// Once a frame (the roll's draw callback): hands the hole to the window backend.
pub(crate) fn publish(app: &ui::MainWindow) {
    i_slint_backend_winit::falcon_set_resize_hole(hole(app));
}

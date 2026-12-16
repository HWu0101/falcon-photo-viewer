//! The Library's scroll bar: its centre line 8 px in from the window's right edge (27 November 2026; the owner: "no you
//! do not need to keep that much spacing for the resizing edge - if your theory is true why windows explorer does not
//! keep a huge spacing? at least the center of the scroll bar can sit on the edge of the 8px"). Rig tests (Slint's
//! testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is its child module,
//! so `main.rs` is not touched). The tiles' right edge, which keeps the bar off every tile, the bar on the window's
//! edge and the resize zone's hole are `edges_tests.rs`'s rows.

use std::cell::Cell;
use std::rc::Rc;

use super::{all, boot, by_id, click, hover};

/// THE BAR, ITS CENTRE LINE 8 PX IN FROM THE ROLL'S RIGHT EDGE, in the window and in the full view, in both looks: while
/// the roll is longer than the view the bar is 8 px wide, its right edge 4 px in from the roll's right edge (which is
/// the window's), so it lies half in the window's outer 8 px (`resize-border-width`, main_window.slint); a press on it
/// still asks for a position (`roll-seek`), the lower part of the bar a later one than the upper.
///
/// FALSIFIER (roll.slint): the bar's `x: parent.width - 16px` in place of 12 px (run red: "the bar (1424, 44, 8, 856)
/// ends 8 px in from the roll's right edge").
#[test]
fn the_scroll_bar_s_centre_line_is_8_px_in_from_the_edge() {
    for full in [false, true] {
        for glass in [false, true] {
            let at = format!("full view {full}, glass {glass}");
            let (w, h) = (1440.0f32, 900.0f32);
            let app = boot(w, h);
            app.set_stage_under_on(glass);
            app.set_library_view(true);
            app.set_immersive(full);
            app.set_roll_bar_vis(0.25);
            app.set_roll_bar_frac(0.0);
            hover(&app, w / 2.0, h / 2.0);
            let roll = all(&app, "RollStage");
            assert_eq!(roll.len(), 1, "{at}: the roll");
            let roll = roll[0];
            assert!((roll.0 + roll.2 - w).abs() < 1e-3, "{at}: the roll {roll:?} reaches the window's right edge");
            let bar = by_id(&app, "RollStage::rollbar");
            assert!((bar.2 - 8.0).abs() < 1e-3, "{at}: the bar is {} wide", bar.2);
            assert!((roll.0 + roll.2 - (bar.0 + bar.2) - 4.0).abs() < 1e-3, "{at}: the bar {bar:?} ends {} px in from the roll's right edge", roll.0 + roll.2 - (bar.0 + bar.2));
            let got: Rc<Cell<Option<f32>>> = Rc::default();
            let g = got.clone();
            app.on_roll_seek(move |f| g.set(Some(f)));
            let x = bar.0 + bar.2 / 2.0;
            click(&app, x, bar.1 + bar.3 * 0.3);
            let upper = got.take().unwrap_or_else(|| panic!("{at}: a press on the bar asks for no position"));
            click(&app, x, bar.1 + bar.3 * 0.8);
            let lower = got.take().unwrap_or_else(|| panic!("{at}: a press on the bar asks for no position"));
            assert!(lower > upper, "{at}: lower on the bar ({lower}) is later in the roll than higher ({upper})");
        }
    }
}

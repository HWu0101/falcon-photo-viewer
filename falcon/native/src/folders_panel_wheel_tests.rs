//! THE WHEEL BESIDE THE OPEN FOLDERS PANEL DOES WHAT IT DOES WITH THE PANEL CLOSED (panel24's fix, 1 December 2026).
//! The owner asked only for a CLICK outside the panel to close it ("clicking outsides the folder panel should close it
//! just like clicking outsides the settings panel closes settings"); the panel's outside zone takes no wheel step.
//! One row per view; each makes the same wheel steps with the panel closed and open and asks for the same effect.
//!
//! FALSIFIER for the three rows (folders_panel.slint, seen red): give `outzone` the handler
//! `scroll-event(e) => { return EventResult.accept; }` (with the panel open nothing under the zone moves).

use super::*;

/// A place on the view well right of the panel (the panel is 500 px wide at the window's left).
const BESIDE: (f32, f32) = (900.0, 420.0);

fn panel(app: &ui::MainWindow, open: bool) {
    app.set_motion_ui(false);
    app.set_folders_panel_open(open);
    flush();
    hover(app, BESIDE.0, BESIDE.1);
}

/// THE LIBRARY: the wheel scrolls the roll, and Ctrl + wheel changes the tile size.
#[test]
fn beside_the_open_panel_the_wheel_scrolls_the_library_and_ctrl_wheel_resizes_it() {
    let run = |open: bool| {
        let (app, sizes) = library(true);
        width(&app, 200.);
        panel(&app, open);
        wheel(&app, BESIDE, -120.);
        let scrolled = app.get_roll_band_y();
        ctrl(&app, true);
        wheel(&app, BESIDE, NOTCH);
        ctrl(&app, false);
        assert_eq!(app.get_folders_panel_open(), open, "the wheel never opens or closes the panel");
        (scrolled, sizes.target(&app))
    };
    let closed = run(false);
    assert_eq!(closed.0, -120., "the roll scrolls by the wheel's step");
    assert_ne!(closed.1, 200., "Ctrl + wheel changes the tile size");
    assert_eq!(run(true), closed, "with the panel open: the same scroll and the same tile size");
}

/// THE PHOTO VIEW: the wheel browses photos (one step asked per notch), and Ctrl + wheel zooms the photo.
#[test]
fn beside_the_open_panel_the_wheel_browses_photos_and_ctrl_wheel_zooms() {
    let run = |open: bool| {
        let app = boot(1200.0, 800.0);
        crate::inspection::wire_roll_size(&app, &Rc::new(Cell::new(Instant::now())), Rc::default(), |_, _, _| {});
        app.set_photo_ready(true);
        app.set_grid_open(false);
        app.set_film_visible(false);
        app.set_info_open(false);
        app.set_sel_open(false);
        app.set_wheel_nav(true);
        flush();
        let steps: Rc<Cell<(u32, i32)>> = Rc::default();
        app.on_navigate_step({ let s = steps.clone(); move |d| s.set((s.get().0 + 1, d)) });
        let zooms: Rc<Cell<u32>> = Rc::default();
        app.on_zoom_at({ let z = zooms.clone(); move |_, _, _| z.set(z.get() + 1) });
        panel(&app, open);
        wheel(&app, BESIDE, -NOTCH);
        ctrl(&app, true);
        wheel(&app, BESIDE, NOTCH);
        ctrl(&app, false);
        (steps.get(), zooms.get())
    };
    let closed = run(false);
    assert_eq!((closed.0 .0, closed.1), (1, 1), "one browse step and one zoom are asked");
    assert_eq!(run(true), closed, "with the panel open: the same step and the same zoom");
}

/// A FRONT PAGE (a folder that holds only folders): the wheel scrolls the page.
#[test]
fn beside_the_open_panel_the_wheel_scrolls_a_front_page() {
    let run = |open: bool| {
        let app = boot(1200.0, 800.0);
        app.set_front_page_folder("D:\\Photos\\2026".into());
        app.set_front_content_h(5000.0);
        flush();
        assert!(app.get_front_page_open(), "the front page shows");
        panel(&app, open);
        wheel(&app, BESIDE, -120.);
        app.get_front_scroll_y()
    };
    let closed = run(false);
    assert!(closed < 0.0, "the page scrolls: {closed}");
    assert_eq!(run(true), closed, "with the panel open: the same scroll");
}

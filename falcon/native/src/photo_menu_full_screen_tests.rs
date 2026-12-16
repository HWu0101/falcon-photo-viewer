//! THE PHOTO VIEW'S OWN FULL SCREEN: THE INFO PANEL, PHOTO GRID AND FILMSTRIP ROWS (the owner, 13 December 2026, question
//! 9, answer B, "Open the photo, leave full screen, and show the panel, grid or filmstrip (one already shown stays
//! shown)", and to whether that also holds in the photo view's own full screen: "yes"). `view_rows.rs` (`act`,
//! `leave_full_screen`), `menubar_model.rs` (`enabled_for`), `photo_menu_core.rs` (the info panel row's `view`) and
//! `photo_menu.rs` (`act`). A child module of `photo_menu_tests.rs` (its fixture and open sites). The window's own
//! `toggle-info-panel` body and the app's panel restore (`photo_details::apply_panels_restore`) run; `exit-immersive` is
//! a stand-in that switches `immersive` off as its handler does (`window_chrome.rs`; the window's geometry, the
//! handler's own, is not run) and records the call. The Mac's View menu is pressed as its photo view arm does
//! (`frame_control.rs`: `view_rows::act` with the row; that arm compiles on a Mac only) and read as its tick reads it
//! (`enabled_for` over the snapshot). Each row names the edit that makes it fail.
use super::*;
use crate::menubar_model::{self as mm, MenuSnapshot};
use crate::view_rows::ViewRow;
use std::cell::Cell;

/// The window's full screen left by a stand-in that records each call; the panel restore the app's own.
fn full_screen(app: &ui::MainWindow) -> Rc<RefCell<Vec<&'static str>>> {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (l, aw) = (log.clone(), app.as_weak());
    app.on_exit_immersive(move || {
        aw.upgrade().expect("the window").set_immersive(false);
        l.borrow_mut().push("exit-immersive");
        true
    });
    let (seen, aw) = (Rc::new(Cell::new((false, false, 0))), app.as_weak());
    app.on_restore_panels(move || crate::photo_details::apply_panels_restore(&aw.upgrade().expect("the window"), &seen));
    log
}

/// The info panel as the person sees it: (open, minimised).
fn panel(app: &ui::MainWindow) -> (bool, bool) {
    (app.get_info_open(), app.get_info_min())
}

/// THE MAC'S VIEW MENU IN THE PHOTO VIEW'S FULL SCREEN: the info panel row, Photo Grid and Filmstrip are lit with a photo
/// (dark under a dialog), and each press leaves full screen and shows its panel, grid or filmstrip; one already shown
/// stays as it was (the info panel minimised stays minimised, expanded stays expanded). Out of full screen the rows are
/// the switches they were.
///
/// FALSIFIERS (run red first): `menubar_model.rs`, `enabled_for`: `&& !s.immersive` back on the three rows (dark);
/// `view_rows.rs`, `act`: Filmstrip's `full ||` taken out (a filmstrip already on is switched off), or the info panel
/// row's `!(full && app.get_info_open())` taken out (an expanded panel is minimised).
#[test]
fn in_the_photo_view_s_full_screen_the_view_menu_rows_leave_it_and_show_theirs() {
    let app = boot(W, H);
    let log = full_screen(&app);
    let snapshot = |modal: bool| MenuSnapshot { has_photo: true, count: 8, at_fit: true, immersive: true, modal, ..Default::default() };
    for tag in [mm::TAG_INFO_PANEL, mm::TAG_GRID, mm::TAG_FILM] {
        assert!(mm::enabled_for(tag, &snapshot(false)), "tag {tag}: lit in full screen");
        assert!(!mm::enabled_for(tag, &snapshot(true)), "tag {tag}: dark under a dialog");
    }
    // The info panel: hidden, minimised, expanded.
    for (before, after) in [((false, false), (true, false)), ((true, true), (true, true)), ((true, false), (true, false))] {
        app.set_info_open(before.0);
        app.set_info_min(before.1);
        app.set_immersive(true);
        flush();
        crate::view_rows::act(&app, ViewRow::Info, -1);
        flush();
        assert_eq!((app.get_immersive(), panel(&app)), (false, after), "the info panel {before:?}: full screen left, shown");
        assert_eq!(log.take(), ["exit-immersive"], "the info panel {before:?}: left once");
    }
    // Photo Grid and Filmstrip, off and already on.
    for (row, before) in [(ViewRow::Grid, false), (ViewRow::Grid, true), (ViewRow::Film, false), (ViewRow::Film, true)] {
        let shows = |app: &ui::MainWindow| if row == ViewRow::Grid { app.get_grid_open() } else { app.get_film_visible() };
        if row == ViewRow::Grid { app.set_grid_open(before) } else { app.set_film_visible(before) }
        app.set_immersive(true);
        flush();
        crate::view_rows::act(&app, row, -1);
        flush();
        assert_eq!((app.get_immersive(), shows(&app)), (false, true), "{row:?} (shown {before}): full screen left, shown");
        assert_eq!(log.take(), ["exit-immersive"], "{row:?} (shown {before}): left once");
    }
    // Out of full screen: the switches.
    app.set_grid_open(true);
    crate::view_rows::act(&app, ViewRow::Grid, -1);
    app.set_film_visible(true);
    crate::view_rows::act(&app, ViewRow::Film, -1);
    app.set_info_open(true);
    app.set_info_min(false);
    crate::view_rows::act(&app, ViewRow::Info, -1);
    flush();
    assert_eq!((app.get_grid_open(), app.get_film_visible(), panel(&app)), (false, false, (true, true)),
        "out of full screen: Photo Grid and Filmstrip switch off, the expanded panel minimises");
    assert!(log.take().is_empty(), "out of full screen nothing is left");
}

/// THE PHOTO MENU'S INFO PANEL ROW IN THE PHOTO VIEW'S FULL SCREEN (a right press on the photo, Windows and a Mac): lit,
/// and a real click on it leaves full screen and shows the panel, one already shown staying as it was.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`, the info panel row: `!live.immersive &&` back in front
/// (greyed in full screen).
#[test]
fn in_the_photo_view_s_full_screen_the_photo_menu_s_info_panel_row_leaves_it_and_shows_the_panel() {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let log = full_screen(&app);
    for (before, after) in [((false, false), (true, false)), ((true, true), (true, true)), ((true, false), (true, false))] {
        start(&app, &folder);
        app.set_info_open(before.0);
        app.set_info_min(before.1);
        app.set_immersive(true);
        flush();
        open_at(&app, &folder, Site::Stage);
        assert!(app.get_ctx_open(), "the info panel {before:?}: the photo menu opened in full screen");
        let words = app.get_info_cmd_title().to_string();
        let row = E::find_by_element_type_name(&app, "MenuItem")
            .find(|e| e.accessible_label().is_some_and(|l| l == words.as_str()))
            .unwrap_or_else(|| panic!("the row {words}"));
        assert!(row.accessible_enabled().unwrap_or(true), "the info panel {before:?}: {words} is lit in full screen");
        row.mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!((app.get_immersive(), panel(&app)), (false, after), "the info panel {before:?}: full screen left, shown");
        assert_eq!(log.take(), ["exit-immersive"], "the info panel {before:?}: left once");
    }
}

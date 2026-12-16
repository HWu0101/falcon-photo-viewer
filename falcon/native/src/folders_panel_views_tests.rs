//! THE OPEN FOLDER'S PAIR OF VIEW BUTTONS IN THE FOLDERS PANEL: "Show all in photo view" and "Show all in library" (the
//! owner, 1 December 2026: "for some reason the open in library view is grayed out but clicking on the full block not
//! the icon still opens it in library view correctly, so: 1. fix the library view button, 2. add a photos view button
//! to view them all connected together"). In the window, with the real press on each icon, the real folder facts
//! service and generated folders. Rig tests (no window, no GPU). The helpers are the panel tests' own.

use std::cell::Cell;
use std::rc::Rc;

use super::tests::{harbour, until, Scratch};
use super::*;
use crate::test_rig::{boot_photo, find, flush, hover, press, rect, release, R};

fn real_click(app: &ui::MainWindow, r: R) {
    let (x, y) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    hover(app, x, y);
    crate::frame_control::pointer_pressed(app);
    press(app, x, y);
    release(app, x, y);
    flush();
}

/// ON A FOLDER THAT HOLDS ONLY FOLDERS (its front page shows; the open list has no photo): the open row has both
/// buttons, the photo view's 28 px left of the Library's, and both take a press: a real click on the Library's icon
/// shows the Library; a real click on the photo view's icon asks for "Show all in photo view". With the Library
/// shown, both stay live (the Library's is then the active one: `folders_panel_here_tests.rs`).
///
/// FALSIFIERS (main_window.slint `fpwrap`, each seen red): `library-live` without `|| root.front-page-open` (the
/// state before this fix: the click on the icon does nothing); `show-photo` does nothing.
#[test]
fn both_view_buttons_take_a_press_on_a_folder_of_folders() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let app = boot_photo(1600.0, 1000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    // The open folder as a folder of folders shows: no photo in the list, its front page up.
    app.set_empty_state(true);
    app.set_count_all(0);
    app.set_front_page_folder(open.to_string_lossy().as_ref().into());
    let asked = Rc::new(Cell::new(0));
    app.on_show_all_in_photo_view({ let a = asked.clone(); move || a.set(a.get() + 1) });
    // The Library's button has its own door (`folder_opening::wire_front`); on the open folder itself it is the title
    // bar's Library action, as here.
    let weak = app.as_weak();
    app.on_show_all_in_library(move || if let Some(a) = weak.upgrade() { a.invoke_toolbar_action("library".into(), 0., 0.) });
    app.set_folders_panel_open(true);
    flush();
    let facts = FolderFacts::for_test();
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && l.shape == Shape::Photos as i32) && !pending());
    let (photo, library) = (rect(&find(&app, "FolderTreeRow::photobtn")[0]), rect(&find(&app, "FolderTreeRow::libbtn")[0]));
    assert!((photo.0 + 28.0 - library.0).abs() < 0.01 && photo.1 == library.1, "the photo view's button left of the Library's ({photo:?}, {library:?})");
    real_click(&app, photo);
    assert_eq!(asked.get(), 1, "the photo view's icon asks for all photos in the photo view");
    assert!(!app.get_library_view());
    real_click(&app, library);
    assert!(app.get_library_view(), "the Library's icon shows the Library");
    // In the Library: the photo view's still asks.
    flush();
    real_click(&app, library);
    real_click(&app, photo);
    assert!(app.get_library_view());
    assert_eq!(asked.get(), 2, "the photo view's button stays live over the Library");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

//! THE OPEN ROW'S VIEW BUTTONS SAY WHICH VIEW SHOWS THE FOLDER (panel24, 1 December 2026; the owner: "use the active
//! state blue color to indicate it is already in library view and a hover says this message, and a click on it simply
//! returns to the beginning of the folder in the library view (reset to top)"; "The blue state is the active state,
//! NOT just for library"). In the window, with the real pointer on each icon, the app's own wiring of the pair
//! (`folder_opening::wire_front`), the real folder facts service and generated folders. The blue itself is the
//! picture lane's (the sheet); here each button's tooltip tells its state, which the same property sets.

use std::cell::Cell;
use std::rc::Rc;

use super::tests::{harbour, until, Scratch};
use super::*;
use crate::test_rig::{boot_photo, find, flush, hover, press, rect, release, R};

fn mid(r: R) -> (f32, f32) {
    (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
}

fn real_click(app: &ui::MainWindow, r: R) {
    let (x, y) = mid(r);
    hover(app, x, y);
    crate::frame_control::pointer_pressed(app);
    press(app, x, y);
    release(app, x, y);
    flush();
}

/// The tooltip a button shows under the pointer (the kit's button sets it at once; the delay is the bubble's).
fn tip_of(app: &ui::MainWindow, id: &str) -> String {
    hover(app, 900.0, 600.0);
    flush();
    let (x, y) = mid(rect(&find(app, id)[0]));
    hover(app, x, y);
    flush();
    app.global::<ui::Tip>().get_text().to_string()
}

/// WHICH BUTTON IS THE ACTIVE ONE, IN EACH PLACE. The photo view on the open folder's own photos: the photo view's
/// button says "Already in photo view", the Library's "Show all in library". The photo view on a list the Library
/// opened on a folder above: neither is "already" (the press narrows the list to the row's folder). The Library:
/// its button says "Already in library view", the photo view's "Show all in photo view", and BOTH stay live: a real
/// click on the Library's returns the Library to the folder's top (the roll's own seek, to 0) and leaves the Library
/// shown. A front page (a folder of folders): neither view shows, both say what they do.
///
/// FALSIFIER (main_window.slint `fpwrap`, seen red: the Library's button says "Show all in library" in the Library):
/// `library-here: false`.
#[test]
fn the_view_that_shows_the_folder_is_the_active_button() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let app = boot_photo(1600.0, 1000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    app.set_count_all(3);
    let memory = crate::folder_opening::FolderMemory::new(&crate::support::Settings::default(), "", 0);
    crate::folder_opening::wire_front(&app, &memory, Rc::new(|_, _| panic!("a view button reopened the folder")));
    let resets = Rc::new(Cell::new(0));
    app.on_roll_seek_top({ let n = resets.clone(); move || n.set(n.get() + 1) });
    app.on_roll_seek(|_| panic!("a reset to top was counted as a scrollbar seek"));
    app.set_folders_panel_open(true);
    flush();
    let facts = FolderFacts::for_test();
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && l.shape == Shape::Photos as i32) && !pending());
    let (photo, library) = ("FolderTreeRow::photobtn", "FolderTreeRow::libbtn");
    // The photo view shows the folder.
    assert!(!app.get_folders_panel_elsewhere(), "no Library list: the photo view shows the open folder's own");
    assert_eq!(tip_of(&app, photo), "Already in photo view");
    assert_eq!(tip_of(&app, library), "Show all in library");
    // The photo view shows a list the Library opened on a folder above.
    app.set_folders_panel_elsewhere(true);
    assert_eq!(tip_of(&app, photo), "Show all in photo view", "a list from a folder above: not the row's folder");
    assert_eq!(tip_of(&app, library), "Show all in library");
    app.set_folders_panel_elsewhere(false);
    // The Library shows the folder.
    app.set_library_view(true);
    flush();
    assert_eq!(tip_of(&app, library), "Already in library view");
    assert_eq!(tip_of(&app, photo), "Show all in photo view");
    real_click(&app, rect(&find(&app, library)[0]));
    assert_eq!(resets.get(), 1, "the click returns the Library to the folder's top");
    assert!(app.get_library_view(), "and the Library stays");
    app.set_library_view(false);
    // A front page: neither view shows the folder.
    app.set_empty_state(true);
    app.set_count_all(0);
    app.set_front_page_folder(open.to_string_lossy().as_ref().into());
    flush();
    assert_eq!(tip_of(&app, photo), "Show all in photo view", "a front page: no view shows the folder");
    assert_eq!(tip_of(&app, library), "Show all in library");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

//! A CLICK OUTSIDE THE FOLDERS PANEL CLOSES IT, AS A CLICK OUTSIDE SETTINGS CLOSES SETTINGS (panel24, 1 December 2026;
//! the owner: "clicking outsides the folder panel should close it just like clicking outsides the settings panel
//! closes settings"). The real press in the window (no window on screen).

use i_slint_core::items::PointerEventButton;

use super::*;
use crate::test_rig::{boot_photo, click, click_button, flush, rect_of, wheel};

fn shown() -> ui::MainWindow {
    let app = boot_photo(1600.0, 1000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    app.set_folders_panel_open(true);
    flush();
    app
}

/// A LEFT CLICK ON THE PHOTO BESIDE THE PANEL CLOSES IT; presses inside it, a right click outside, the wheel outside
/// and a press on the title bar leave it open (Settings' own behaviour, case by case). The closing click reaches
/// nothing under it (the photo's own press, which starts a drag of the photo, is not made).
///
/// FALSIFIER (folders_panel.slint, seen red): `outzone` without its `clicked` (the panel stays).
#[test]
fn a_click_outside_closes_the_panel_and_presses_inside_do_not() {
    let app = shown();
    let panel = rect_of(&app, "FoldersPanel::fppanel").expect("the panel");
    let (ox, oy) = (panel.0 + panel.2 + 400.0, panel.1 + 400.0);
    // Inside: the panel's own bare glass (its title's row).
    click(&app, panel.0 + 200.0, panel.1 + 30.0);
    assert!(app.get_folders_panel_open(), "a press inside the panel leaves it open");
    // Outside: a right click, the wheel (it goes on to the view: `folders_panel_wheel_tests.rs`), the title bar.
    click_button(&app, ox, oy, PointerEventButton::Right);
    wheel(&app, ox, oy, -120.0);
    click(&app, 800.0, app.get_content_top() / 2.0);
    flush();
    assert!(app.get_folders_panel_open(), "a right click, the wheel and the title bar leave it open");
    // Outside: the left click.
    let stage_clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    app.on_pan_start({ let n = stage_clicks.clone(); move || n.set(n.get() + 1) });
    click(&app, ox, oy);
    flush();
    assert!(!app.get_folders_panel_open(), "a click outside closes the panel");
    assert_eq!(stage_clicks.get(), 0, "and reaches nothing under it");
}

/// "NO FOLDER NAMED …" STARTS WHERE THE BUTTON UNDER IT STARTS (x 20 in the panel, the place before panel24: the pinned
/// rows' move was not asked for these words).
///
/// FALSIFIER (folders_panel.slint `FolderFindRow`, seen red): the words at `x: 40px - root.left`.
#[test]
fn the_words_no_folder_named_start_where_the_button_under_them_starts() {
    let app = shown();
    let line = |shape: i32, y: f32, h: f32, words: &str| ui::FindLine { shape, y, h, words: words.into(), ..Default::default() };
    let rows = vec![line(2, 0.0, 34.0, "No folder named zzz"), line(3, 34.0, 40.0, "Search folders next to 2026")];
    app.set_folders_find_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    app.set_folders_find_view(2);
    flush();
    let panel = rect_of(&app, "FoldersPanel::fppanel").expect("the panel");
    let (words, button) = (rect_of(&app, "FolderFindRow::nothing").expect("the words"), rect_of(&app, "FolderFindRow::nextbtn").expect("the button"));
    assert_eq!((words.0 - panel.0, button.0 - panel.0), (20.0, 20.0), "both start 20 px inside the panel");
}

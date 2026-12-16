//! The title bar's folder icon and the start screen's "Open photo or folder…" open the Folders panel (the owner, 30
//! November 2026: "a, the old image/folder should be gone from every place there's no point of keeping any of it as its
//! purpose is covered by the folders panel"). Each row sends the real press through the window: the icon in the start
//! screen, the photo view, the Library and a front page, in the new glass and in legacy blur, and through the Mac's
//! title-bar toolbar; a second press closes the panel; under a blocking dialog and in immersive view the icon does
//! nothing; the panel's own "Open folder…" and "Open image…" answer on the start screen.

use std::cell::Cell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::input::MouseEvent;
use i_slint_core::items::PointerEventButton;
use i_slint_core::lengths::LogicalPoint;
use slint::ComponentHandle;

use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, boot, boot_photo, click, find, flush, frame, hover, mid, rect, R};
use crate::ui;

/// Where the window stands when the icon is pressed.
#[derive(Clone, Copy, Debug)]
enum Place {
    StartScreen,
    PhotoView,
    Library,
    FrontPage,
}

const PLACES: [Place; 4] = [Place::StartScreen, Place::PhotoView, Place::Library, Place::FrontPage];

/// A 1440 x 900 window at `place`, in the new glass (`glass`) or legacy blur.
fn window_at(place: Place, glass: bool) -> ui::MainWindow {
    let app = match place {
        Place::PhotoView | Place::Library => boot_photo(1440.0, 900.0),
        Place::StartScreen | Place::FrontPage => boot(1440.0, 900.0),
    };
    crate::glass_trial::init_tb_glass(&app);
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    match place {
        Place::StartScreen => {
            app.set_empty_state(true);
            app.set_count_all(0);
        }
        Place::PhotoView => {}
        Place::Library => app.set_library_view(true),
        Place::FrontPage => {
            app.set_empty_state(true);
            app.set_count_all(0);
            app.set_path_text("D:/2026".into());
            app.set_front_page_folder("D:/2026/Coast".into());
            app.set_front_page_name("Coast".into());
        }
    }
    flush();
    frame(&app);
    flush();
    app
}

/// The tooltip the title bar shows now.
fn tip(app: &ui::MainWindow) -> String {
    app.global::<ui::Tip>().get_text().to_string()
}

/// The folder icon's middle: the title bar's button right after "Browse speed" (found by its tooltip under the pointer).
fn folder_icon(app: &ui::MainWindow) -> (f32, f32) {
    let mut cells: Vec<R> = E::find_by_element_type_name(app, "IconBtn").map(|e| rect(&e)).filter(|r| r.1 < 44.0 && r.2 > 0.0).collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let speed = cells
        .iter()
        .position(|r| {
            hover(app, mid(*r).0, mid(*r).1);
            tip(app) == "Browse speed"
        })
        .expect("the Browse speed button");
    let icon = mid(cells[speed + 1]);
    hover(app, 700.0, 500.0);
    icon
}

/// THE FOLDER ICON OPENS THE FOLDERS PANEL, AND A SECOND PRESS CLOSES IT, in every place the icon acts and in both
/// looks: the panel is drawn, its search field at rest (not asking for the keys), no menu open; the icon's tooltip says
/// "Folders panel". Under a blocking dialog and in immersive view the press does nothing, as before.
///
/// FALSIFIER: the icon's press sends what it sent before (`action("open", …)`, which opened the "Image… / Folder…" menu)
/// (BASE: red, the panel stays closed).
#[test]
fn the_folder_icon_opens_and_closes_the_folders_panel_everywhere() {
    for glass in [true, false] {
        for place in PLACES {
            let what = format!("{place:?}, glass {glass}");
            let app = window_at(place, glass);
            let (x, y) = folder_icon(&app);
            hover(&app, x, y);
            assert_eq!(tip(&app), "Folders panel", "{what}: the icon's tooltip");
            click(&app, x, y);
            frame(&app);
            flush();
            assert!(app.get_folders_panel_open(), "{what}: the icon opens the Folders panel");
            assert!(app.get_folders_panel_mounted() && !find(&app, "MainWindow::fpwrap").is_empty(), "{what}: the panel is drawn");
            assert!(!app.get_folders_find_ask() && !app.get_folders_find_typing(), "{what}: the search field at rest");
            assert!(!app.get_sort_open() && !app.get_row_menu_open() && !app.get_row_list_open(), "{what}: no menu opens");
            click(&app, x, y);
            flush();
            assert!(!app.get_folders_panel_open(), "{what}: a second press closes it");
        }
    }
    // Where the panel cannot show, the icon does nothing.
    let app = window_at(Place::PhotoView, true);
    let (x, y) = folder_icon(&app);
    ask_confirm(&app, ConfirmKind::CopyPicks);
    click(&app, x, y);
    assert!(!app.get_folders_panel_open(), "under a blocking dialog the icon does nothing");
    app.set_confirm_kind(0);
    app.set_immersive(true);
    flush();
    click(&app, x, y);
    app.invoke_toolbar_action("folders".into(), x, y);
    assert!(!app.get_folders_panel_open(), "in immersive view the icon does nothing");
}

/// One left press and release at (x, y) in the Mac's title-bar toolbar window.
fn click_bar(bar: &ui::MacToolbarWindow, x: f32, y: f32) {
    let w = i_slint_core::window::WindowInner::from_pub(bar.window());
    let position = LogicalPoint::new(x, y);
    let button = PointerEventButton::Left;
    w.process_mouse_input(MouseEvent::Moved { position, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
    flush();
}

/// THE MAC'S TITLE-BAR TOOLBAR: its folder icon (the third of its five left buttons, the same `MainToolbar`) passes its
/// press to the main window's same `toolbar-action`, as the app wires it, and the panel opens; a second press closes it.
///
/// FALSIFIER: as the row above (BASE: red).
#[test]
fn the_mac_toolbars_folder_icon_opens_the_folders_panel() {
    let app = window_at(Place::PhotoView, true);
    app.set_is_mac(true);
    let bar = ui::MacToolbarWindow::new().expect("the Mac toolbar window");
    bar.window().set_size(slint::LogicalSize::new(1440.0, 44.0));
    bar.set_host_width(1440.0);
    bar.set_host_height(44.0);
    bar.set_state(app.get_toolbar_state());
    let aw = app.as_weak();
    bar.on_action(move |a, x, y| aw.unwrap().invoke_toolbar_action(a, x, y));
    flush();
    let mut cells: Vec<R> = E::find_by_element_type_name(&bar, "IconBtn").map(|e| rect(&e)).collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (x, y) = mid(cells[2]);
    click_bar(&bar, x, y);
    assert!(app.get_folders_panel_open(), "the Mac toolbar's folder icon opens the Folders panel");
    click_bar(&bar, x, y);
    assert!(!app.get_folders_panel_open(), "and a second press closes it");
}

/// THE START SCREEN'S "Open photo or folder…" OPENS THE FOLDERS PANEL (the search field at rest), and no chooser opens by
/// itself; in both looks.
///
/// FALSIFIER: the button's press opens what it opened before (the "Image… / Folder…" menu) (BASE: red).
#[test]
fn the_start_screens_open_button_opens_the_folders_panel() {
    for glass in [true, false] {
        let app = window_at(Place::StartScreen, glass);
        let chooser = Rc::new(Cell::new(0));
        let c = chooser.clone();
        app.on_open_folder(move || c.set(c.get() + 1));
        let c = chooser.clone();
        app.on_open_folder_direct(move || c.set(c.get() + 1));
        let b = rect(&find(&app, "MainWindow::startscreen / StartScreen::openta")[0]);
        hover(&app, mid(b).0, mid(b).1);
        click(&app, mid(b).0, mid(b).1);
        frame(&app);
        flush();
        assert!(app.get_folders_panel_open() && app.get_folders_panel_mounted(), "glass {glass}: the button opens the Folders panel");
        assert!(!app.get_folders_find_ask() && !app.get_folders_find_typing(), "glass {glass}: the search field at rest");
        assert_eq!(chooser.get(), 0, "glass {glass}: no chooser opens by itself");
    }
}

/// ON THE START SCREEN THE PANEL'S OWN BUTTONS ANSWER: with the panel opened from the folder icon, a real press on "Open
/// folder…" asks for a folder (`open-folder-direct`) and one on "Open image…" for a photo (`open-folder`), once each.
///
/// FALSIFIER: as the first row (BASE: red, no panel to press in).
#[test]
fn on_the_start_screen_the_panels_open_buttons_answer() {
    for glass in [true, false] {
        let app = window_at(Place::StartScreen, glass);
        let folder = Rc::new(Cell::new(0));
        let image = Rc::new(Cell::new(0));
        let f = folder.clone();
        app.on_open_folder_direct(move || f.set(f.get() + 1));
        let i = image.clone();
        app.on_open_folder(move || i.set(i.get() + 1));
        let (x, y) = folder_icon(&app);
        click(&app, x, y);
        frame(&app);
        flush();
        let button = |label: &str| {
            find(&app, "ActionBtn::label-text")
                .into_iter()
                .find(|e| e.accessible_label().is_some_and(|s| s == label))
                .map(|e| mid(rect(&e)))
                .unwrap_or_else(|| panic!("glass {glass}: the panel's button {label}"))
        };
        let (fx, fy) = button("Open folder…");
        hover(&app, fx, fy);
        click(&app, fx, fy);
        assert_eq!((folder.get(), image.get()), (1, 0), "glass {glass}: Open folder… asks for a folder");
        let (ix, iy) = button("Open image…");
        hover(&app, ix, iy);
        click(&app, ix, iy);
        assert_eq!((folder.get(), image.get()), (1, 1), "glass {glass}: Open image… asks for a photo");
    }
}

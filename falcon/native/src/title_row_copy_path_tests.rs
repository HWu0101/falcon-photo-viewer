//! "COPY PATH" IN THE TITLE BAR'S FOLDER MENU (main_window.slint, `rowmenu`'s footer): right after "Folders panel",
//! with the copy-path drawing (`MenuGlyph` 27); it copies the menu's folder's path through the right click on a folder
//! name's own way (`title-crumb` 1: `library_bridge.rs`, its "Path copied" message) and closes the menu. Greyed while
//! the menu has no folder. The owner, 30 November 2026, asked whether to add the row: "yes" (the board of 15 November
//! puts it after "Folders panel"). A child module of `title_row_menu_tests.rs` (its rig).
use super::*;

/// THE ROW, both ways. FALSIFIERS (main_window.slint, `rowmenu`): the "Copy path" arm `root.title-crumb(0, …)` (it
/// opens the folder instead of copying), or drop its `root.row-menu-open = false;` (the menu stays open).
#[test]
fn the_folder_menus_copy_path_row_copies_the_menus_folder_and_closes() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        open_menu(&app);
        app.set_row_menu_path("".into());
        let ys: Vec<f32> = ["Folders panel", "Copy path", "Pin this folder to start screen"].iter().map(|l| rect(&labelled(&app, "rowmenu", l)).1).collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "way {way}: right after \"Folders panel\" ({ys:?})");
        assert_eq!(labelled(&app, "rowmenu", "Copy path").accessible_enabled(), Some(false), "way {way}: greyed with no folder");
        labelled(&app, "rowmenu", "Copy path").mock_single_click(PointerEventButton::Left);
        flush();
        assert!(app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: a click then does nothing");
        app.set_row_menu_path("D:\\Pictures".into());
        flush();
        let copy = labelled(&app, "rowmenu", "Copy path");
        assert_eq!(copy.accessible_enabled(), Some(true), "way {way}: live over a folder");
        copy.mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(log.borrow().clone(), vec![(1, "D:\\Pictures".to_string())], "way {way}: the menu's folder's path, as a right click on its name copies it");
        assert!(!app.get_row_menu_open(), "way {way}: the menu closed");
    }
}

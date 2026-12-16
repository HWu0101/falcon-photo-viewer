//! "GO TO FOLDER": THE FOLDERS PANEL'S SEARCH FIELD AND ITS LIST IN THE WINDOW (`folders_panel/find.rs`,
//! folders_panel.slint `FolderFindRow`, controls.slint `TextField`'s words kind, main_window.slint `go-to-folder`; 30
//! November 2026). The list's numbers as pure rows; the field, its keys, its doors and the list on temporary folders
//! of generated names with the real folder facts service as rig rows (no window, no GPU). The search's own rows
//! (what is found, in which order) are folders_panel_tests.rs's and folder_search.rs's.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use i_slint_core::items::PointerEventButton;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};

use super::*;
use crate::folder_facts::{Folder, FolderFacts, Own};
use crate::test_rig::{boot_photo, click, find, flush, frame, hover, key, press, rect, rect_of, release, E};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A temporary folder of this test's own, removed when the test ends.
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("falcon-foldersfind-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A result row as the search gives it, for the pure rows.
fn result(name: &str, photos: Option<usize>, folders: Option<usize>) -> ResultRow {
    ResultRow {
        folder: Folder { name: name.into(), path: PathBuf::from(name), own: Own::Ordinary, readable: true, cloud: false },
        parent: String::new(),
        emphasis: None,
        is_open: false,
        not_connected: false,
        photos,
        folders,
        photos_all_online_only: false,
        marks: None,
        cover: None,
        pinned: false,
    }
}

/// WHERE THE LIST'S PARTS STAND (the boards' numbers): a folder's row is 60 px; "Pinned" stands above the pinned folders
/// (32 px, the tree's name row), and not where nothing is pinned; "No folder named …" takes 34 px; the button's row (the
/// tree's 40 px, and the tree's 5 px under it) stands after the last folder and under those words while the search can
/// reach further, and never on the pinned list.
///
/// FALSIFIER (find.rs, seen red): `let heading = true;` in `plan` (a heading with nothing pinned).
#[test]
fn the_lists_parts_stand_at_the_boards_places() {
    let pinned = plan(Shown::Pinned, 3, true);
    assert_eq!((pinned.heading, pinned.rows_top, pinned.button_y, pinned.content_h), (true, 32.0, None, 212.0), "the pinned list");
    let none = plan(Shown::Pinned, 0, false);
    assert_eq!((none.heading, none.content_h), (false, 0.0), "nothing pinned: no heading");
    let found = plan(Shown::Results, 4, true);
    assert_eq!((found.rows_top, found.button_y, found.content_h), (0.0, Some(240.0), 285.0), "four folders and the button");
    let closed = plan(Shown::Results, 4, false);
    assert_eq!((closed.button_y, closed.content_h), (None, 240.0), "no further reach: no button");
    let nothing = plan(Shown::Nothing, 0, true);
    assert_eq!((nothing.message, nothing.button_y, nothing.content_h), (true, Some(34.0), 79.0), "the words, then the button");
    assert_eq!(plan(Shown::Tree, 9, true), Plan::default(), "the tree: no list");
}

/// ONLY THE ROWS NEAR THE VIEW: of 5000 folders a view 772 px tall asks for the rows it shows and two more each way,
/// wherever it is scrolled; Up and Down bring the keyboard's row into view by the least scroll (the first row: the
/// list's top).
///
/// The window's length depends on the view's height only ([`slots`]): the same at every scroll place.
///
/// FALSIFIER (find.rs, seen red): `slots` returns `total`.
#[test]
fn a_long_list_asks_only_for_the_rows_near_the_view() {
    let p = plan(Shown::Results, 5000, false);
    assert_eq!(slots(5000, 772.0), 18, "13 rows fit, one more for a view between two rows, two more each way");
    assert_eq!(slots(5, 772.0), 5, "a short list: all of it");
    assert_eq!(in_view(&p, 5000, 0.0, 772.0), 0..18, "at the top");
    assert_eq!(in_view(&p, 5000, 6000.0, 772.0), 98..116, "scrolled");
    assert_eq!(in_view(&p, 5000, 6030.0, 772.0), 98..116, "inside a row: the same rows");
    assert_eq!(in_view(&p, 5000, 6060.0, 772.0), 99..117, "one row further: one row leaves, one comes");
    assert_eq!(in_view(&p, 5000, 5000.0 * 60.0 - 772.0, 772.0), 4982..5000, "at the end");
    assert_eq!(in_view(&p, 0, 0.0, 772.0), 0..0);
    assert_eq!(in_view(&p, 5000, 0.0, 0.0), 0..0, "no view yet");
    let pins = plan(Shown::Pinned, 40, false);
    assert_eq!(in_view(&pins, 40, 0.0, 120.0), 0..7, "under the heading");
    assert_eq!(scroll_to(&p, 20, 0.0, 772.0), 20.0 * 60.0 + 60.0 - 772.0, "a row below the view: its bottom at the view's");
    assert_eq!(scroll_to(&p, 3, 600.0, 772.0), 180.0, "a row above the view: its top at the view's");
    assert_eq!(scroll_to(&p, 11, 600.0, 772.0), 600.0, "a row in view: nothing moves");
    assert_eq!(scroll_to(&pins, 0, 300.0, 120.0), 0.0, "the first row: the list's top, with its heading");
}

/// A ROW'S WORDS. The name in three runs around the typed part, by characters (an accented letter is one). The parent
/// path as its folders' names with "  ›  " between, the drive first with its own separator; too long for its room, it
/// is cut at its START behind "…", and the folder nearest the result always stays. The count: the photos with no
/// thousands comma; "N folders" for a folder with no photos of its own; nothing while unknown.
///
/// FALSIFIER (find.rs, seen red): `count_words`' folders arm returns the empty string.
#[test]
fn a_rows_name_path_and_count_words() {
    assert_eq!(runs("101CANON", Some(&(3..8))), ("101".into(), "CANON".into(), String::new()));
    assert_eq!(runs("Été 2026", Some(&(0..3))), (String::new(), "Été".into(), " 2026".into()), "characters, not bytes");
    assert_eq!(runs("Lake", None), ("Lake".into(), String::new(), String::new()));
    assert_eq!(runs("Lake", Some(&(2..2))).0, "Lake", "an empty range: the whole name plain");

    #[cfg(windows)]
    assert_eq!(path_parts(r"D:\Photos\2026"), ["D:\\", "Photos", "2026"], "the drive keeps its separator");
    let parts: Vec<String> = ["October", "Weekend trips", "Sydney", "Eastern suburbs"].map(String::from).to_vec();
    let wide = |words: &str| words.chars().count() as f32 * 6.0;
    assert_eq!(cut_start(&parts, 400.0, wide), "October  ›  Weekend trips  ›  Sydney  ›  Eastern suburbs", "it fits: whole");
    assert_eq!(cut_start(&parts, 260.0, wide), "…  ›  Sydney  ›  Eastern suburbs", "cut at its start");
    assert_eq!(cut_start(&parts, 10.0, wide), "…  ›  Eastern suburbs", "the nearest folder always stays");
    assert_eq!(cut_start(&parts[3..], 10.0, wide), "Eastern suburbs", "one folder: never a lone \"…\"");

    assert_eq!(count_words(&result("a", Some(318), Some(2))), "318");
    assert_eq!(count_words(&result("a", Some(45204), None)), "45204", "never a thousands comma");
    assert_eq!(count_words(&result("a", Some(0), Some(12))), "12 folders", "no photos of its own: its folders");
    assert_eq!(count_words(&result("a", Some(0), Some(1))), "1 folder");
    assert_eq!(count_words(&result("a", None, None)), "", "not known yet");
    let away = ResultRow { not_connected: true, ..result("a", Some(9), None) };
    assert_eq!(count_words(&away), "", "not connected: the row says that instead");
    assert!(has_bar(&away) && has_bar(&result("a", Some(9), None)) && !has_bar(&result("a", Some(0), Some(3))) && !has_bar(&result("a", None, None)));
}

/// A window of the photo view with the panel's Rust side wired as the app wires it, the welcome closed.
fn wired() -> ui::MainWindow {
    let app = boot_photo(1600.0, 1000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    super::super::wire(&app);
    flush();
    app
}

/// Ctrl+G as the keyboard sends it: Control down, "g", Control up.
fn ctrl_g(app: &ui::MainWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    key(app, "g");
    app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    flush();
    frame(app);
    flush();
}

/// Every plain key the photo view's ladder hands to Rust (`key-typed`), as a log.
fn typed_log(app: &ui::MainWindow) -> Rc<RefCell<Vec<String>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    app.on_key_typed(move |t, _| l.borrow_mut().push(t.to_string()));
    log
}

/// THE FIELD'S PLACE: always shown, 8 px inside the tree's block at its top, left and right, 32 px tall; the list
/// starts 8 px under it and ends where the block ends. The block itself stands where it stood (x 12, 68 px into the
/// panel, 476 wide, down to 66 px above the panel's bottom).
///
/// FALSIFIER (folders_panel.slint, seen red): `fpfield`'s `y: fpblock.y;` (it touches the block's top).
#[test]
fn the_field_stands_eight_px_inside_the_block_and_the_list_under_it() {
    let app = wired();
    app.set_folders_panel_open(true);
    flush();
    frame(&app);
    let (block, field, list) = (
        rect_of(&app, "FoldersPanel::fpblock").expect("the block"),
        rect_of(&app, "FoldersPanel::fpfield").expect("the field"),
        rect_of(&app, "FoldersPanel::fpflick").expect("the list"),
    );
    let top = app.get_content_top() + 3.0;
    assert!(near(block.0, 15.0) && near(block.1, top + 68.0) && near(block.2, 476.0), "the block has not moved ({block:?})");
    assert!(near(block.1 + block.3, 1000.0 - 3.0 - 66.0), "nor its bottom ({block:?})");
    assert!(near(field.0 - block.0, 8.0) && near(field.1 - block.1, 8.0), "8 px from the block's left and top ({field:?})");
    assert!(near(block.0 + block.2 - field.0 - field.2, 8.0) && near(field.3, 32.0), "8 px from its right; 32 tall ({field:?})");
    assert!(near(list.1 - field.1 - field.3, 8.0), "the list 8 px under the field ({list:?})");
    assert!(near(list.1 + list.3, block.1 + block.3) && near(list.0, block.0) && near(list.2, block.2), "to the block's end ({list:?})");
    assert!(near(app.get_folders_panel_view_h(), list.3), "and Rust is told the list's height");
}

/// CTRL+G AND THE FIELD'S KEYS. In the photo view Ctrl+G opens the Folders panel with the field holding the keyboard
/// (`folders-find-typing`); letters then go into the field and none reaches the photo's keys (`key-typed`). Esc in the
/// field clears it and gives the keys back with the panel still open (the next letter is the photo's). With the panel
/// open Ctrl+G only makes the field active; the next Esc after the field's own is the photo's (`escape-pressed`,
/// whose Rust side closes the panel). Ctrl+G does nothing in immersive and under a dialog that blocks the window; with
/// Settings open it closes Settings and opens the panel. In the Library it opens the panel too. The Ctrl of Ctrl+G is
/// released into the field, so the window's "Ctrl is held" (`ctrl-held`, the tiles' Ctrl-hover look) is cleared when
/// the field takes the keys.
///
/// FALSIFIER (main_window.slint, seen red): drop the `ctrl-held` line from `fpwrap`'s `find-focus`.
/// FALSIFIERS (main_window.slint, each seen red): drop `root.go-to-folder();` from the photo ladder's Ctrl+G arm (the
/// panel stays closed); drop `keys.focus();` from `changed folders-panel-mounted` (the Library's Ctrl+G, after a
/// panel closed under a typing field, finds no keys).
#[test]
fn ctrl_g_opens_the_panel_with_the_field_typing_and_esc_gives_the_keys_back() {
    let app = wired();
    let typed = typed_log(&app);
    let escapes = Rc::new(std::cell::Cell::new(0));
    let e = escapes.clone();
    app.on_escape_pressed(move || e.set(e.get() + 1));
    ctrl_g(&app);
    assert!(app.get_folders_panel_open(), "the panel is open");
    assert!(app.get_folders_find_typing(), "the field has the keyboard (ask {}, mounted {})", app.get_folders_find_ask(), app.get_folders_panel_mounted());
    assert!(!app.get_ctrl_held(), "Ctrl was released into the field: the window no longer holds it");
    key(&app, "x");
    key(&app, "1");
    assert_eq!(app.get_folders_find_text().as_str(), "x1", "the letters are the field's");
    assert!(typed.borrow().is_empty(), "and no key reached the photo ({:?})", typed.borrow());
    ctrl_g(&app);
    assert_eq!(app.get_folders_find_text().as_str(), "x1", "Ctrl+G in the field types nothing and changes nothing");
    key(&app, Key::Escape);
    assert!(app.get_folders_panel_open() && !app.get_folders_find_typing(), "Esc: the field at rest, the panel still open");
    assert_eq!(app.get_folders_find_text().as_str(), "", "and its text cleared");
    key(&app, "x");
    assert_eq!(*typed.borrow(), ["x"], "the keys are the photo's again");
    // Open already: the field takes the keyboard. Its Esc is its own; the next one is the photo's.
    ctrl_g(&app);
    assert!(app.get_folders_find_typing(), "the panel open: the field active");
    key(&app, Key::Escape);
    assert!(app.get_folders_panel_open() && !app.get_folders_find_typing() && escapes.get() == 0, "the field's Esc: at rest, nothing else");
    key(&app, Key::Escape);
    assert_eq!(escapes.get(), 1, "the next Esc is the photo view's own");
    // Not in immersive, not under a blocking dialog.
    app.set_folders_panel_open(false);
    flush();
    app.set_immersive(true);
    ctrl_g(&app);
    assert!(!app.get_folders_panel_open() && !app.get_folders_find_ask(), "nothing in immersive");
    app.set_immersive(false);
    app.set_rot_reminder_open(true);
    flush();
    assert!(app.get_modal_blocking(), "a dialog that blocks the window");
    ctrl_g(&app);
    assert!(!app.get_folders_panel_open() && !app.get_folders_find_ask(), "nothing under a blocking dialog");
    app.set_rot_reminder_open(false);
    flush();
    // Settings open: it closes and the panel opens.
    app.set_settings_open(true);
    flush();
    ctrl_g(&app);
    assert!(app.get_folders_panel_open() && !app.get_settings_open() && app.get_folders_find_typing(), "Settings gives way");
    // The Library.
    app.set_folders_panel_open(false);
    flush();
    assert!(!app.get_folders_find_typing(), "the panel's close gave the keys back");
    app.set_library_view(true);
    flush();
    frame(&app);
    flush();
    assert!(app.get_library_mounted(), "the Library shows");
    ctrl_g(&app);
    assert!(app.get_folders_panel_open() && app.get_folders_find_typing(), "in the Library too");
}

/// CTRL+O, THE FOLDERS PANEL'S KEY (the owner, 2 December 2026: the panel completely replaces the old open menu, its
/// key included; "⌘O" on a Mac, where the File menu's row "Folders Panel" calls the same door). In the photo view it
/// opens the panel on its tree (the search field stays at rest, unlike Ctrl+G); pressed again it stays open. Nothing
/// in immersive and under a dialog that blocks the window; with Settings open, Settings gives way. In the Library it
/// opens the panel too. The folder menu's row "Folders panel" carries the key's words as its chip.
///
/// FALSIFIERS (main_window.slint, not run red; each breaks an assertion above): drop `root.folders-panel-key();` from the photo ladder's
/// Ctrl+O arm (the panel stays closed); drop `root.modal-blocking ||` from `folders-panel-key` (the panel opens under
/// the dialog).
#[test]
fn ctrl_o_opens_the_panel_on_its_tree_in_the_photo_view_and_the_library() {
    let app = wired();
    let ctrl_o = |app: &ui::MainWindow| {
        app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        key(app, "o");
        app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        flush();
        frame(app);
        flush();
    };
    ctrl_o(&app);
    assert!(app.get_folders_panel_open(), "the panel is open");
    assert!(!app.get_folders_find_typing() && !app.get_folders_find_ask(), "on its tree: the field at rest");
    ctrl_o(&app);
    assert!(app.get_folders_panel_open(), "pressed again: it stays open");
    // Not in immersive, not under a blocking dialog.
    app.set_folders_panel_open(false);
    flush();
    app.set_immersive(true);
    ctrl_o(&app);
    assert!(!app.get_folders_panel_open(), "nothing in immersive");
    app.set_immersive(false);
    app.set_rot_reminder_open(true);
    flush();
    assert!(app.get_modal_blocking(), "a dialog that blocks the window");
    ctrl_o(&app);
    assert!(!app.get_folders_panel_open(), "nothing under a blocking dialog");
    app.set_rot_reminder_open(false);
    flush();
    // Settings open: it closes and the panel opens.
    app.set_settings_open(true);
    flush();
    ctrl_o(&app);
    assert!(app.get_folders_panel_open() && !app.get_settings_open(), "Settings gives way");
    // The Library.
    app.set_folders_panel_open(false);
    flush();
    app.set_library_view(true);
    flush();
    frame(&app);
    flush();
    assert!(app.get_library_mounted(), "the Library shows");
    ctrl_o(&app);
    assert!(app.get_folders_panel_open(), "in the Library too");
    // The folder menu's row carries the key.
    app.set_folders_panel_open(false);
    app.set_row_menu_parent(true);
    app.set_row_menu_open(true);
    flush();
    frame(&app);
    flush();
    let row = E::find_by_accessible_label(&app, "Folders panel")
        .find(|e| e.accessible_description().is_some())
        .expect("the folder menu's row \"Folders panel\" with a chip");
    assert_eq!(row.accessible_description().as_deref(), Some(if cfg!(windows) { "Ctrl+O" } else { "⌘O" }), "its key chip");
}

/// NO DEAD KEYBOARD. The panel unmounted under a typing field (immersive; another top-left panel taking its place; its
/// own close) gives the keys back to the photo: the next letter reaches `key-typed`. A press anywhere but on the field
/// (`folders-find-pressed`, which Rust calls from the window's pointer hook) puts the field at rest and keeps its
/// text; a press on the field leaves it typing.
///
/// FALSIFIER (main_window.slint, seen red): drop `keys.focus();` from `changed folders-panel-mounted` (the letter after
/// immersive goes nowhere).
#[test]
fn every_way_the_field_loses_its_panel_gives_the_keys_back() {
    let app = wired();
    let typed = typed_log(&app);
    for way in ["immersive", "settings", "close"] {
        ctrl_g(&app);
        key(&app, "q");
        assert!(app.get_folders_find_typing() && typed.borrow().is_empty(), "{way}: typing");
        match way {
            "immersive" => app.set_immersive(true),
            "settings" => app.set_settings_open(true),
            _ => app.set_folders_panel_open(false),
        }
        flush();
        frame(&app);
        flush();
        assert!(!app.get_folders_find_typing(), "{way}: the field no longer types");
        app.set_immersive(false);
        app.set_settings_open(false);
        flush();
        key(&app, "x");
        assert_eq!(typed.borrow().len(), 1, "{way}: the next letter is the photo's");
        typed.borrow_mut().clear();
        app.set_folders_panel_open(false);
        flush();
    }
    // A press beside the field: at rest, the text kept.
    ctrl_g(&app);
    key(&app, "q");
    let field = rect_of(&app, "FoldersPanel::fpfield").expect("the field");
    hover(&app, field.0 + 100.0, field.1 + field.3 / 2.0);
    app.invoke_folders_find_pressed();
    flush();
    assert!(app.get_folders_find_typing(), "a press on the field leaves it typing");
    hover(&app, 900.0, 500.0);
    app.invoke_folders_find_pressed();
    flush();
    assert!(!app.get_folders_find_typing(), "a press on the photo puts it at rest");
    assert_eq!(app.get_folders_find_text().as_str(), "q", "and its text stays");
}

/// THE POINTER LEFT OVER A CLOSED PANEL'S FIELD. A click in the field, a letter, Esc (the field's: at rest), Esc (the
/// photo's: the panel closes), the pointer never leaving the field's place. Later: Ctrl+G, a letter, a click on the
/// photo, "3". The click puts the field at rest and the "3" is the photo's: the closed panel's "the pointer is on the
/// search" does not outlive it. (The rig has no Rust Escape ladder: its `escape-pressed` closes the panel here.)
///
/// FALSIFIER (main_window.slint, seen red): drop `if (!self.folders-panel-mounted) { root.folders-find-hover = false; }`
/// from `changed folders-panel-mounted` (the "3" goes into the field).
#[test]
fn a_panel_closed_under_the_pointer_does_not_keep_the_next_fields_keys() {
    let app = wired();
    let typed = typed_log(&app);
    let weak = app.as_weak();
    app.on_escape_pressed(move || weak.unwrap().set_folders_panel_open(false));
    app.set_folders_panel_open(true);
    flush();
    frame(&app);
    let field = rect_of(&app, "FoldersPanel::fpfield").expect("the field");
    let (fx, fy) = (field.0 + 100.0, field.1 + field.3 / 2.0);
    real_click(&app, fx, fy, &|| ());
    assert!(app.get_folders_find_typing(), "a click in the field: typing");
    key(&app, "q");
    key(&app, Key::Escape);
    assert!(app.get_folders_panel_open() && !app.get_folders_find_typing(), "Esc: at rest");
    key(&app, Key::Escape);
    flush();
    frame(&app);
    flush();
    assert!(!app.get_folders_panel_mounted(), "Esc again: the panel closed, the pointer still where the field was");
    ctrl_g(&app);
    key(&app, "q");
    assert!(app.get_folders_find_typing() && typed.borrow().is_empty(), "typing again");
    real_click(&app, 900.0, 500.0, &|| ());
    key(&app, "3");
    assert_eq!(*typed.borrow(), ["3"], "the click on the photo gave the keys back: the 3 is the photo's");
    assert!(!app.get_folders_panel_open(), "and that click, outside the panel, closed it (as a click outside Settings)");
}

/// The folder menu's row and the field's two right ends. "Go to folder…" is the folder menu's first action row, with
/// the key's words as its chip, and opens the panel with the field typing. The field at rest shows the key's words;
/// typing or holding text it shows the cancel button, whose click clears the text, puts the field at rest and takes
/// its own tooltip with it. On a field that is typed in and EMPTY, a real click on it (the window's press hook first)
/// puts the field at rest and gives the keys back: the button is the field's own part, so the hook leaves the field
/// alone and the button's click does it. Its tooltip goes whenever the button goes, whatever took it.
///
/// FALSIFIERS (each seen red): controls.slint, `TextField`'s `@children` back outside `fta` (the click on the empty
/// field's button leaves the field typing); folders_panel.slint, drop the body of `changed cancel-shown` (the tooltip
/// stays after the button left).
/// FALSIFIER (folders_panel.slint, seen red): the cancel button's condition `fpfield.focused` alone (no button on a
/// field at rest that holds text).
#[test]
fn the_menu_row_opens_the_field_and_the_cancel_button_clears_it() {
    let app = wired();
    app.set_row_menu_parent(true); // the open folder's parent's menu (every folder menu holds the action rows)
    app.set_row_menu_open(true);
    flush();
    frame(&app);
    flush();
    let row = E::find_by_accessible_label(&app, "Go to folder…").next().expect("the menu's row");
    assert_eq!(row.accessible_description().as_deref(), Some(if cfg!(windows) { "Ctrl+G" } else { "⌘G" }), "its key chip");
    let folders = E::find_by_accessible_label(&app, "Folders panel").next().expect("the row under it");
    assert!(rect(&row).1 < rect(&folders).1, "above \"Folders panel\"");
    row.mock_single_click(PointerEventButton::Left);
    flush();
    frame(&app);
    flush();
    assert!(!app.get_row_menu_open() && app.get_folders_panel_open() && app.get_folders_find_typing(), "the panel, the field typing");
    let cancel = || rect_of(&app, "FoldersPanel::cancelbtn");
    assert!(cancel().is_some(), "typing: the cancel button");
    // Typed in and empty: a real click on the button.
    let typed = typed_log(&app);
    let tip = app.global::<ui::Tip>();
    let c = cancel().unwrap();
    let (cx, cy) = (c.0 + c.2 / 2.0, c.1 + c.3 / 2.0);
    real_click(&app, cx, cy, &|| { frame(&app); flush(); });
    frame(&app);
    flush();
    assert!(!app.get_folders_find_typing() && cancel().is_none(), "the empty field's button: at rest, the button gone");
    assert!(tip.get_text().is_empty(), "and no tooltip left behind ({})", tip.get_text());
    key(&app, "x");
    assert_eq!(*typed.borrow(), ["x"], "the keys are the photo's");
    // The button leaves under the pointer by another way (the field put at rest): its tooltip leaves with it.
    hover(&app, 900.0, 500.0);
    ctrl_g(&app);
    hover(&app, cx, cy);
    assert_eq!(tip.get_text().as_str(), "Cancel (Esc)", "the pointer on the button: its tooltip");
    app.invoke_folders_find_rest();
    flush();
    frame(&app);
    flush();
    assert!(cancel().is_none() && tip.get_text().is_empty(), "the button gone, its tooltip too ({})", tip.get_text());
    hover(&app, 900.0, 500.0);
    ctrl_g(&app);
    key(&app, "q");
    app.invoke_folders_find_rest();
    flush();
    frame(&app);
    assert!(!app.get_folders_find_typing() && cancel().is_some(), "at rest with text: still the cancel button");
    let c = cancel().unwrap();
    let field = rect_of(&app, "FoldersPanel::fpfield").unwrap();
    assert!(near(field.0 + field.2 - (c.0 + c.2 / 2.0), 16.75), "its cross's middle 16.75 px from the field's right edge ({c:?})");
    hover(&app, c.0 + c.2 / 2.0, c.1 + c.3 / 2.0);
    assert_eq!(tip.get_text().as_str(), "Cancel (Esc)", "its tooltip");
    assert!(near(tip.get_cy(), field.1 + field.3 + 6.0), "6 px under the field ({})", tip.get_cy());
    click(&app, c.0 + c.2 / 2.0, c.1 + c.3 / 2.0);
    frame(&app);
    flush();
    assert_eq!(app.get_folders_find_text().as_str(), "", "the text cleared");
    assert!(cancel().is_none() && tip.get_text().is_empty(), "the button gone, and its tooltip with it");
}

/// The list's rows in the window, from the top down (the model holds each folder in its own slot, in no order; a
/// slot with no folder yet is left out).
fn list(app: &ui::MainWindow) -> Vec<ui::FindLine> {
    let mut rows: Vec<ui::FindLine> = app.get_folders_find_rows().iter().filter(|r| r.shape != 4).collect();
    rows.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
    rows
}

/// A click as the real window delivers it: the pointer there, the window's press hook (`frame_control::
/// pointer_pressed`) BEFORE Slint's own press, then `held` (what runs while the button is down: a real click holds
/// several frames), then the release.
fn real_click(app: &ui::MainWindow, x: f32, y: f32, held: &dyn Fn()) {
    hover(app, x, y);
    crate::frame_control::pointer_pressed(app);
    press(app, x, y);
    held();
    release(app, x, y);
    flush();
}

/// THE LIST IN THE WINDOW, on generated folders under one pinned folder with no folder open (the start screen's
/// reach). The field active with nothing typed: "Pinned" and the pinned folder. Typing "ma": the two folders found, 60
/// px apart from the list's top, the first the keyboard's row, each name in three runs with its parent path's words.
/// Down moves the keyboard's row; Enter opens it through the tree rows' door (`title-crumb` 0), with the field
/// emptied and at rest. A name too long for its room ends before the count. "zzz": the words "No folder named “zzz”".
///
/// A press beside the field, on the panel's glass: the folders found stay and the keyboard's row no longer shows; Ctrl+G shows it again.
///
/// FALSIFIER (folders_panel.rs `wire`, seen red): `search::step(0)` (Down does not move the keyboard's row).
/// (find.rs, seen red): drop `.filter(|_| status.active)` from the keyboard's row (it stays washed at rest).
/// (folders_panel.slint, seen red: it was the first build's fault, found on the sheet): `nbefore`'s `width:` without its
/// `self.text == "" ? 0px :` (an empty run keeps a few px and the typed part starts to the right of x 80).
#[test]
fn the_list_shows_pins_then_results_and_enter_opens_the_keyboards_row() {
    let scratch = Scratch::new();
    let pin = scratch.0.join("pin");
    let long = format!("match2 {}", "long name ".repeat(12));
    let (first, second) = (pin.join("match1"), pin.join(long.trim()));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
    store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    let pins = crate::pinned_folders::screen::State::new(Some(store));
    let (app, facts) = (wired(), FolderFacts::for_test());
    let opened = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
    let o = opened.clone();
    app.on_title_crumb(move |kind, path| o.borrow_mut().push((kind, path.to_string())));
    let settle = |what: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            super::super::frame_tick(&app, &facts, None, Some(&pins), false);
            frame(&app);
            flush();
            if !super::super::pending() && done() { break; }
            assert!(
                Instant::now() < until,
                "{what}: not within 20 s (view {}, {} rows, typing {}, view-h {}, pending {}, total {:?})",
                app.get_folders_find_view(), list(&app).len(), app.get_folders_find_typing(), app.get_folders_panel_view_h(),
                super::super::pending(), search::status().map(|s| (s.total, s.active))
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    ctrl_g(&app);
    settle("the pinned list", &|| app.get_folders_find_view() == 1 && list(&app).len() == 2);
    let rows = list(&app);
    assert_eq!((rows[0].shape, rows[0].words.as_str(), rows[0].y), (1, "Pinned", 0.0), "the heading");
    assert_eq!((rows[1].shape, rows[1].line.name.as_str(), rows[1].y, rows[1].h), (0, "pin", 32.0, 60.0), "the pinned folder under it");

    key(&app, "m");
    key(&app, "a");
    settle("the folders found", &|| app.get_folders_find_view() == 2 && list(&app).len() == 2 && app.get_folders_find_lit() == 0);
    let rows = list(&app);
    assert_eq!((rows[0].y, rows[1].y, rows[0].index, rows[1].index), (0.0, 60.0, 0, 1), "60 px apart from the list's top");
    assert_eq!((rows[0].before.as_str(), rows[0].hit.as_str(), rows[0].after.as_str()), ("", "ma", "tch1"), "the typed part apart");
    assert!(rows[0].parent.ends_with("pin"), "the parent path's words end in the parent ({})", rows[0].parent);
    assert!(near(app.get_folders_find_content_h(), 120.0), "no button with nothing further to reach");
    // The long name ends 6 px before the row's pin button (x 448); the name starts 100 px into the panel.
    let runs: Vec<_> = find(&app, "FolderFindRow::nafter").iter().map(rect).collect();
    let long_run = runs.iter().max_by(|a, b| a.2.partial_cmp(&b.2).unwrap()).expect("the names");
    assert!(long_run.0 + long_run.2 <= 3.0 + 448.0 - 6.0 + 0.01, "the long name is cut 6 px before the pin button ({long_run:?})");
    let starts: Vec<_> = find(&app, "FolderFindRow::names").iter().map(rect).collect();
    assert!(starts.iter().all(|r| near(r.0, 3.0 + 100.0)), "the names from x 100 ({starts:?})");
    let hits: Vec<_> = find(&app, "FolderFindRow::nhit").iter().map(rect).collect();
    assert!(hits.iter().all(|r| near(r.0, 3.0 + 100.0)), "a typed part at a name's start stands at x 100 too: the empty run before it takes no room ({hits:?})");

    // The keyboard's row shows only while the field has the keyboard. The press is on the panel's own glass, beside
    // its title (a press outside the panel would close it).
    let glass = rect_of(&app, "FoldersPanel::fppanel").expect("the panel");
    real_click(&app, glass.0 + 200.0, glass.1 + 30.0, &|| ());
    settle("at rest", &|| !app.get_folders_find_typing() && app.get_folders_find_lit() == -1);
    assert_eq!((app.get_folders_find_view(), list(&app).len()), (2, 2), "the folders found stay");
    ctrl_g(&app);
    settle("active again", &|| app.get_folders_find_lit() == 0);

    key(&app, Key::DownArrow);
    settle("the keyboard's row", &|| app.get_folders_find_lit() == 1);
    key(&app, Key::Return);
    assert_eq!(*opened.borrow(), [(0, second.display().to_string())], "Enter opens the keyboard's row");
    assert_eq!(app.get_folders_find_text().as_str(), "", "the field emptied");
    assert!(!app.get_folders_find_typing() && app.get_folders_panel_open(), "at rest, the panel still open");

    ctrl_g(&app);
    for c in ["z", "z", "z"] {
        key(&app, c);
    }
    settle("nothing found", &|| app.get_folders_find_view() == 3);
    let rows = list(&app);
    assert_eq!((rows.len(), rows[0].shape, rows[0].words.as_str()), (1, 2, "No folder named “zzz”"));
}

/// A LONG LIST COSTS ITS ROWS IN VIEW: 300 folders found, and the window holds only the rows near the view (the view's
/// rows and two more each way) with the whole list's height beside them; scrolled, it holds the rows there.
///
/// SCROLLING COSTS THE ROWS THAT COME INTO VIEW: one row further writes that one row in place (never the whole
/// window), and the model is not made again. A press on the list's scroll bar is a press on the search: the field
/// keeps the keys.
///
/// FALSIFIERS (each seen red): find.rs, `slots` returns `total` (the window holds 300 rows); find.rs, a folder's slot
/// `i` instead of `index % n` (one row scrolled writes every row: 18); folders_panel.slint, `find-hovered` without its
/// scroll bar part (the press on the bar puts the field at rest).
#[test]
fn three_hundred_results_put_only_the_rows_in_view_into_the_window() {
    let scratch = Scratch::new();
    let pin = scratch.0.join("pin");
    for i in 0..300 {
        std::fs::create_dir_all(pin.join(format!("match{i:03}"))).unwrap();
    }
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
    store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    let pins = crate::pinned_folders::screen::State::new(Some(store));
    let (app, facts) = (wired(), FolderFacts::for_test());
    let settle = |what: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            super::super::frame_tick(&app, &facts, None, Some(&pins), false);
            frame(&app);
            flush();
            if !super::super::pending() && done() { break; }
            assert!(Instant::now() < until, "{what}: not within 30 s ({} rows, height {})", list(&app).len(), app.get_folders_find_content_h());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    ctrl_g(&app);
    for c in "match".chars() {
        key(&app, c.to_string());
    }
    settle("the folders found", &|| near(app.get_folders_find_content_h(), 300.0 * 60.0));
    let view_h = app.get_folders_panel_view_h();
    let most = (view_h / 60.0).ceil() as usize + 1 + 4;
    let rows = list(&app);
    assert!(!rows.is_empty() && rows.len() <= most, "{} rows for a view {view_h} px tall (at most {most})", rows.len());
    assert_eq!(rows[0].index, 0);
    app.set_folders_panel_scroll(-6000.0);
    settle("scrolled", &|| list(&app).first().is_some_and(|r| r.index == 98));
    let rows = list(&app);
    assert!(rows.len() <= most && near(rows[0].y, 98.0 * 60.0), "the rows there, at their own places ({} rows)", rows.len());
    for _ in 0..20 {
        super::super::frame_tick(&app, &facts, None, Some(&pins), false);
    }
    WRITES.with(|w| w.set((0, 0)));
    app.set_folders_panel_scroll(-6030.0);
    super::super::frame_tick(&app, &facts, None, Some(&pins), false);
    assert_eq!(WRITES.with(std::cell::Cell::get), (0, 0), "scrolled inside a row: nothing written");
    app.set_folders_panel_scroll(-6060.0);
    settle("one row further", &|| list(&app).first().is_some_and(|r| r.index == 99));
    let (made, written) = WRITES.with(std::cell::Cell::get);
    assert!(made == 0 && (1..=3).contains(&written), "one row scrolled: the model made again {made} times, {written} rows written (the one that came, and its facts)");
    // The scroll bar beside the list.
    let block = rect_of(&app, "FoldersPanel::fpblock").expect("the block");
    assert!(app.get_folders_find_typing());
    real_click(&app, block.0 + block.2 + 6.0, block.1 + 300.0, &|| ());
    assert!(app.get_folders_find_typing(), "a press on the list's scroll bar leaves the field typing");
}

/// A CLICK ON A PINNED FOLDER WITH A FOLDER OPEN. With a folder open, a field at rest with nothing typed shows the
/// tree, so a press that rested the field would take the pinned list away under the pointer before the release. A
/// real click (the window's press hook first, frames while the button is down) on a pinned row opens that folder,
/// puts the field at rest and gives the keys back.
///
/// FALSIFIER (folders_panel.slint, seen red): `find-hovered: fpfield.hovered` alone (the list turns into the tree and
/// nothing opens).
#[test]
fn a_click_on_a_pinned_folder_opens_it_with_a_folder_open() {
    let scratch = Scratch::new();
    let (pin, open) = (scratch.0.join("pin"), scratch.0.join("shoot").join("open"));
    std::fs::create_dir_all(&pin).unwrap();
    std::fs::create_dir_all(&open).unwrap();
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
    store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    let pins = crate::pinned_folders::screen::State::new(Some(store));
    let (app, facts) = (wired(), FolderFacts::for_test());
    let typed = typed_log(&app);
    let opened = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
    let o = opened.clone();
    app.on_title_crumb(move |kind, path| o.borrow_mut().push((kind, path.to_string())));
    let step = || {
        super::super::frame_tick(&app, &facts, Some(&open), Some(&pins), false);
        frame(&app);
        flush();
        std::thread::sleep(Duration::from_millis(2));
    };
    let settle = |what: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            step();
            if !super::super::pending() && done() { break; }
            assert!(Instant::now() < until, "{what}: not within 20 s (view {}, {} rows)", app.get_folders_find_view(), list(&app).len());
        }
    };
    app.set_folders_panel_open(true);
    flush();
    settle("the tree", &|| app.get_folders_panel_rows().row_count() > 0 && app.get_folders_find_view() == 0);
    ctrl_g(&app);
    settle("the pinned list", &|| app.get_folders_find_view() == 1 && list(&app).len() == 2);
    let row = find(&app, "FolderFindRow::names").iter().map(rect).next().expect("the pinned row's name");
    real_click(&app, row.0 + 20.0, row.1 + 10.0, &|| { for _ in 0..6 { step(); } });
    assert_eq!(*opened.borrow(), [(0, pin.display().to_string())], "the click opens the pinned folder");
    settle("the tree again", &|| app.get_folders_find_view() == 0);
    assert!(!app.get_folders_find_typing() && app.get_folders_panel_open(), "the field at rest, the panel open");
    key(&app, "x");
    assert_eq!(*typed.borrow(), ["x"], "the keys are the photo's");
}

/// THE MAC'S MENU BAR WHILE THE FIELD IS TYPED IN: its key equivalents run before the window sees a key, so every row
/// that acts on a photo greys (Undo ⌘Z and Copy ⌘C among them) and the key reaches the field; Settings, Open and Quit
/// stay.
///
/// FALSIFIER (menubar_model.rs, seen red): drop `&& !s.typing` from `TAG_UNDO`.
#[test]
fn the_macs_photo_rows_grey_while_the_field_is_typed_in() {
    use crate::menubar_model::{enabled_for, MenuSnapshot, UndoKind, TAG_COPY, TAG_FLAG, TAG_FOLDERS_PANEL, TAG_QUIT, TAG_RATE1, TAG_SETTINGS, TAG_UNDO};
    let at_rest = MenuSnapshot { has_photo: true, count: 5, undo: UndoKind::Delete, ..Default::default() };
    let typing = MenuSnapshot { typing: true, ..at_rest.clone() };
    for tag in [TAG_UNDO, TAG_COPY, TAG_RATE1, TAG_FLAG] {
        assert!(enabled_for(tag, &at_rest) && !enabled_for(tag, &typing), "tag {tag}: live at rest, grey while typing");
    }
    for tag in [TAG_SETTINGS, TAG_FOLDERS_PANEL, TAG_QUIT] {
        assert!(enabled_for(tag, &typing), "tag {tag} stays");
    }
}

/// FOR THE OWNER'S SHEET, NOT A CHECK (`FALCON_GOTO_DUMP=<folder>` and `FALCON_PANEL_PHOTOS=<the approved test photos>`,
/// run with `--ignored`): generated folders under `<folder>/gogen` (a shoot with its camera's folders open on
/// 101CANON; three pins: a folder of photos, a folder of folders, and one that does not exist, so "not connected"),
/// each folder's first photo one of the test set's real photos linked in under a generated name. The REAL search is
/// driven through the REAL field (Ctrl+G and typed keys) and the rows `find.rs` wrote into the window are written out
/// for the picture lane (`platform-tests/stage_look_goto.rs`): `find-<set>.txt` (`S`: the view, the list's height, the
/// keyboard's row, the field's text; then each row) and each thumbnail `find-<set>-<row>.rgba`, for the sets `pinned`
/// (nothing typed), `results` ("can", one Down), `nothing` ("zzz"), `path` (a whole path typed) and `odd` ("arch": a
/// long name under a long path, and the pin that is not connected).
/// TWO THINGS ARE REWRITTEN, both said on the sheet: the generated folders stand under a temporary folder, so every
/// path is shown as if they stood under `D:\Photos` (the parent paths are cut again by `cut_start` with the same
/// measuring); and the row "Archive online" is marked as only in the cloud (no cloud file is made: the tree's own
/// sheet did the same). No file name of the test set is printed or written. Without the variables it does nothing.
#[test]
#[ignore = "writes the sheet's rows; run by name with FALCON_GOTO_DUMP set"]
fn dump_the_search_for_the_sheet() {
    let (Some(out), Some(photos)) = (std::env::var_os("FALCON_GOTO_DUMP").map(PathBuf::from), std::env::var_os("FALCON_PANEL_PHOTOS").map(PathBuf::from)) else { return };
    let mut real: Vec<PathBuf> = Vec::new();
    let mut stack = vec![photos];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")) {
                real.push(p);
            }
        }
    }
    real.sort();
    assert!(real.len() >= 8, "the test set's photos");
    let made = out.join("gogen");
    let _ = std::fs::remove_dir_all(&made);
    let next = std::cell::Cell::new(0usize);
    // One real photo first (the folder's thumbnail), then `more` empty stills; `marks` of them marked.
    let fill = |dir: &std::path::Path, more: usize, marks: usize| {
        std::fs::create_dir_all(dir).unwrap();
        let k = next.get();
        next.set(k + 1);
        let to = dir.join("a0000.jpg");
        if std::fs::hard_link(&real[(k * 5 + 1) % real.len()], &to).is_err() {
            std::fs::copy(&real[(k * 5 + 1) % real.len()], &to).unwrap();
        }
        for i in 0..more {
            std::fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
        if marks > 0 {
            let mut body = String::from("{\"photos\":{");
            for m in 0..marks {
                let i = (m * 7919 + 13) % more;
                let what = if m % 5 == 2 { "reject" } else { "flag" };
                body += &format!("{}\"m{i:04}\":{{\"{what}\":true}}", if m == 0 { "" } else { "," });
            }
            body += "}}";
            std::fs::write(dir.join(crate::support::SELECTION_FILE), body).unwrap();
        }
    };
    let shoot = made.join("2026").join("2026-10-24 Harbour");
    let camera = shoot.join("EOS R5 II");
    fill(&camera.join("100CANON"), 47, 6);
    fill(&camera.join("101CANON"), 285, 15);
    fill(&camera.join("Canal side"), 31, 3);
    fill(&shoot.join("iPhone"), 63, 4);
    let market = made.join("2026").join("2026-11-02 Market");
    fill(&market, 75, 8);
    let client = made.join("Client work");
    fill(&client.join("2026-11-08 Studio").join("Canon R6 III"), 139, 12);
    for i in 1..=12 {
        std::fs::create_dir_all(client.join("Scans").join(format!("Roll {i:02}"))).unwrap();
    }
    fill(&client.join("Archive online"), 29, 0);
    let deep = client.join("2019").join("Europe").join("Italy and Switzerland by train").join("Second week in the mountains");
    fill(&deep.join("Architecture walk through the old town with the long lens and the tripod at dawn"), 19, 2);
    let away = made.join("Portable drive").join("Archive 2024");
    let open = camera.join("101CANON");

    let store = crate::pinned_folders::Store::for_file(out.join("goto-pins.json"));
    let _ = std::fs::remove_file(out.join("goto-pins.json"));
    for pin in [&market, &client, &away] {
        store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    }
    let pins = crate::pinned_folders::screen::State::new(Some(store));
    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    super::super::wire(&app);
    flush();
    let facts = FolderFacts::for_test();
    let step = || {
        super::super::frame_tick(&app, &facts, Some(&open), Some(&pins), false);
        frame(&app);
        flush();
        std::thread::sleep(Duration::from_millis(2));
    };
    // Until `done`, then until every folder with photos has its picture (15 s at most for those).
    let settle = |what: &str, done: &dyn Fn(&[ui::FindLine]) -> bool| -> Vec<ui::FindLine> {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            step();
            if !super::super::pending() && done(&list(&app)) { break; }
            assert!(Instant::now() < until, "{what}: not within 40 s (view {}, {} rows)", app.get_folders_find_view(), list(&app).len());
        }
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            step();
            let pictured = |l: &ui::FindLine| l.shape != 0 || l.away || !l.bar || l.line.thumb_valid;
            if !super::super::pending() && list(&app).iter().all(pictured) { break; }
        }
        for _ in 0..50 { step(); }
        list(&app)
    };
    let cards = std::env::var_os("FALCON_PINS_DUMP").map(|d| PathBuf::from(d).join("gen")).filter(|d| d.is_dir());
    let shown = |p: &str| {
        let p = p.replace(&made.display().to_string(), "D:\\Photos");
        match &cards {
            Some(c) => p.replace(&c.display().to_string(), "D:\\Photos"),
            None => p,
        }
    };
    let mut widths = Widths::default();
    let mut dump = |set: &str, rows: &[ui::FindLine]| {
        let mut text = format!("S\t{}\t{}\t{}\t{}\n", app.get_folders_find_view(), app.get_folders_find_content_h(), app.get_folders_find_lit(), shown(app.get_folders_find_text().as_str()));
        for (i, f) in rows.iter().enumerate() {
            let l = &f.line;
            let cloud = l.name == "Archive online";
            let marks: Vec<String> = l.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
            let (w, h) = match l.thumb.to_rgba8() {
                Some(px) if l.thumb_valid && !cloud => {
                    std::fs::write(out.join(format!("find-{set}-{i}.rgba")), px.as_bytes()).unwrap();
                    (px.width(), px.height())
                }
                _ => (0, 0),
            };
            // The parent path as if the folders stood under D:\Photos, cut by the same function with the same measuring.
            let parent = if f.shape == 0 {
                let whole = std::path::Path::new(l.path.as_str()).parent().map(|p| shown(&p.display().to_string())).unwrap_or_default();
                let facts_w = if f.away { crate::title_row::measure_at(&app, "not connected", 500) } else { widths.measure(&app, f.count.as_str(), 600) };
                cut_start(&path_parts(&whole), FACTS_RIGHT - facts_w - PATH_GAP - NAME_X, |words| widths.measure(&app, words, 0))
            } else {
                String::new()
            };
            text += &format!(
                "F\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{w}\t{h}\t{}\t{}\n",
                f.shape, f.index, f.y, f.h, f.before, f.hit, f.after, parent, f.count, u8::from(f.away), u8::from(f.bar), shown(f.words.as_str()),
                l.name, u8::from(l.open), u8::from(l.readable), l.own, l.picks, l.rejects, marks.join(","), u8::from(l.cloud || cloud),
                u8::from(l.thumb_valid && !cloud),
                // The folders icon's fact, then whether the folder is pinned (its pin button shows): the last columns.
                u8::from(l.only_folders && !cloud),
                u8::from(f.pinned),
            );
        }
        std::fs::write(out.join(format!("find-{set}.txt")), text).unwrap();
        println!("GOTO-DUMP: {set}: {} rows, view {}", rows.len(), app.get_folders_find_view());
    };
    let type_in = |text: &str| {
        for c in text.chars() {
            key(&app, c.to_string());
        }
    };
    // The tree first (the field needs the panel's feeder to know its reach).
    app.set_folders_panel_open(true);
    flush();
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until && (super::super::pending() || app.get_folders_panel_rows().row_count() < 4) { step(); }
    ctrl_g(&app);
    let rows = settle("the pinned list", &|r| app.get_folders_find_view() == 1 && r.len() == 4);
    dump("pinned", &rows);
    type_in("can");
    settle("the folders found", &|r| app.get_folders_find_view() == 2 && r.len() >= 4 && app.get_folders_find_lit() == 0);
    key(&app, Key::DownArrow);
    let rows = settle("the keyboard's row", &|_| app.get_folders_find_lit() == 1);
    dump("results", &rows);
    // The same list after a press beside the field (set `held`): at rest, the text kept, as the app then shows it.
    real_click(&app, 1800.0, 900.0, &|| ());
    let rows = settle("at rest, holding text", &|_| !app.get_folders_find_typing() && app.get_folders_find_lit() == -1);
    dump("held", &rows);
    ctrl_g(&app);
    key(&app, Key::Escape);
    ctrl_g(&app);
    type_in("zzz");
    let rows = settle("nothing found", &|_| app.get_folders_find_view() == 3);
    dump("nothing", &rows);
    key(&app, Key::Escape);
    ctrl_g(&app);
    type_in(&client.join("2026-11-08 Studio").display().to_string());
    let rows = settle("a whole path", &|r| app.get_folders_find_view() == 2 && r.iter().any(|l| l.line.name == "2026-11-08 Studio"));
    dump("path", &rows);
    key(&app, Key::Escape);
    ctrl_g(&app);
    type_in("arch");
    let rows = settle("long names", &|r| app.get_folders_find_view() == 2 && r.iter().any(|l| l.line.name.starts_with("Architecture")));
    dump("odd", &rows);
    app.set_folders_panel_open(false);
    super::super::frame_tick(&app, &facts, Some(&open), Some(&pins), false);
    flush();
    frame(&app);
    flush();
    // THE START SCREEN (`FALCON_PINS_DUMP=<folder>`: the start screen sheet's own generated folders, made before by
    // `start_screen_tests::dump_the_pins_for_the_sheet`): no folder open and its three pins pinned, the panel shows the
    // pinned folders at rest (set `start`).
    if let Some(c) = &cards {
        let store = crate::pinned_folders::Store::for_file(out.join("goto-start-pins.json"));
        let _ = std::fs::remove_file(out.join("goto-start-pins.json"));
        for name in ["2026-01-04 Harbour", "2026-02-11 Islands", "2026-04-19 Old town"] {
            store.pin(c.join(name)).recv_timeout(Duration::from_secs(3)).unwrap();
        }
        let pins = crate::pinned_folders::screen::State::new(Some(store));
        // This rig runs no start screen, whose own tick hands its pins to the panel: the field is made active once
        // (the search then reads the pins itself) and put at rest again.
        app.set_folders_panel_open(true);
        flush();
        ctrl_g(&app);
        super::super::frame_tick(&app, &facts, None, Some(&pins), false);
        app.invoke_folders_find_rest();
        flush();
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            super::super::frame_tick(&app, &facts, None, Some(&pins), false);
            frame(&app);
            flush();
            let rows = list(&app);
            if !super::super::pending() && app.get_folders_find_view() == 1 && rows.len() == 4 && rows.iter().all(|l| l.shape != 0 || !l.bar || l.line.thumb_valid) { break; }
            assert!(Instant::now() < until, "the start screen's pins: not within 40 s ({} rows, view {}, open {}, mounted {}, status {:?}, paths {})", rows.len(), app.get_folders_find_view(), app.get_folders_panel_open(), app.get_folders_panel_mounted(), search::status().map(|s| (s.total, s.active, s.text)), pins.paths().len());
            std::thread::sleep(Duration::from_millis(2));
        }
        dump("start", &list(&app));
        app.set_folders_panel_open(false);
        super::super::frame_tick(&app, &facts, None, Some(&pins), false);
    }
}

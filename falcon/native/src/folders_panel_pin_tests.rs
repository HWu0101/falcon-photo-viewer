//! THE FOLDERS PANEL'S PIN BUTTONS AND ITS PINNED LIST (the owner, 1 December 2026: "add a pin button to the right end
//! of the folder and a pinned list under a dividing line under current folders, so that the pinned list is always
//! accessible even out of the empty open window"). The plan's numbers as pure rows; the buttons and the list in the
//! window, with the real press (the window's press hook first), the real folder facts service, the pinned folders'
//! own state on a pins file of the test's, and generated folders. Rig tests (no window, no GPU). The helpers are the
//! panel tests' own (`folders_panel_tests.rs`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::find::{tail_in_view, tail_plan, HEADING_PITCH, LINE_PITCH, RESULT_PITCH};
use super::tests::{lines, png, Scratch};
use super::*;
use crate::pinned_folders::screen::State;
use crate::pinned_folders::PinRule;
use crate::test_rig::{boot_photo, find, flush, frame, hover, press, rect, release};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// FALSIFIER: compare stored path bytes on the Mac or strip the accent itself.
#[test]
fn the_tree_marks_pins_using_the_platform_rule() {
    let pins = [PathBuf::from("generated/Caf\u{E9}")];
    for (rule, separate_is_pinned, other_case_is_pinned) in
        [(PinRule::Mac, true, false), (PinRule::Windows, false, true)]
    {
        let keys = PinKeys::new(&pins, rule);
        assert!(is_pinned(&keys, &pins[0], Kind::Folder));
        assert!(!is_pinned(&keys, &pins[0], Kind::Button));
        assert_eq!(is_pinned(&keys, Path::new("generated/Cafe\u{301}"), Kind::Folder), separate_is_pinned);
        assert_eq!(is_pinned(&keys, Path::new("generated/CAF\u{C9}"), Kind::Folder), other_case_is_pinned);
        assert!(!is_pinned(&keys, Path::new("generated/Cafe"), Kind::Folder));
    }
}

/// THE PINNED LIST'S PLACES UNDER A TREE 400 px TALL: the dividing line's row at the tree's height (9 px), the
/// heading under it (32 px), then 60 px a folder, and the tree's 5 px under the last one. No pinned folder: nothing.
/// The pinned folders are asked only when the view comes near them.
///
/// FALSIFIERS (find.rs, each seen red): `tail_plan` puts the heading at the line's own y (`heading_y: tree_h`);
/// `tail_in_view` without its first test (the pinned folders are asked with the view at the tree's top).
#[test]
fn the_pinned_list_stands_under_the_tree_and_is_asked_only_near_the_view() {
    let plan = tail_plan(3, 400.0);
    assert_eq!((plan.line, plan.heading, plan.heading_y), (Some(400.0), true, 400.0 + LINE_PITCH));
    assert_eq!(plan.rows_top, 400.0 + LINE_PITCH + HEADING_PITCH);
    assert_eq!(plan.content_h, 441.0 + 3.0 * RESULT_PITCH + TOP_PAD);
    assert_eq!(tail_plan(0, 400.0), find::Plan::default(), "nothing pinned: no line, no heading, no room");
    // A tree 4000 px tall in a view 600 px tall.
    let far = tail_plan(3, 4000.0);
    assert_eq!(tail_in_view(&far, 3, 0.0, 600.0), 0..0, "at the tree's top the pinned folders are not asked");
    assert_eq!(tail_in_view(&far, 3, 3400.0, 600.0), 0..3, "near them, they are");
    assert_eq!(tail_in_view(&plan, 3, 0.0, 600.0), 0..3, "a short tree: in view at once");
}

struct Stage {
    app: ui::MainWindow,
    facts: FolderFacts,
    pins: Rc<RefCell<State>>,
    opened: Rc<RefCell<Vec<(i32, String)>>>,
    open: Option<PathBuf>,
    start: bool,
}

impl Stage {
    /// The photo view's window with the panel shown, the panel and the pinned folders wired as the app wires them,
    /// `pinned` in the test's own pins file.
    fn new(scratch: &Scratch, pinned: &[&Path], open: Option<&Path>) -> Self {
        let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
        for p in pinned {
            store.pin(p.to_path_buf()).recv_timeout(Duration::from_secs(3)).unwrap();
        }
        let pins = Rc::new(RefCell::new(State::new(Some(store))));
        let app = boot_photo(1600.0, 1000.0);
        app.set_motion_ui(false);
        app.set_welcome_open(false);
        wire(&app);
        crate::pinned_folders::screen::wire(&app, &pins, Rc::new(|_| ()));
        let opened = Rc::new(RefCell::new(Vec::new()));
        let o = opened.clone();
        app.on_title_crumb(move |kind, path| o.borrow_mut().push((kind, path.to_string())));
        app.set_folders_panel_open(true);
        flush();
        Stage { app, facts: FolderFacts::for_test(), pins, opened, open: open.map(Path::to_owned), start: open.is_none() }
    }

    fn step(&self) {
        self.pins.borrow_mut().tick(&self.app, &self.facts, self.start, self.open.as_deref());
        frame_tick(&self.app, &self.facts, self.open.as_deref(), Some(&self.pins.borrow()), false);
        frame(&self.app);
        flush();
        std::thread::sleep(Duration::from_millis(2));
    }

    fn settle(&self, what: &str, done: &dyn Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            self.step();
            if !pending() && !self.pins.borrow().pending() && done() {
                break;
            }
            assert!(
                Instant::now() < until,
                "{what}: not within 20 s (view {}, {} tree rows, list {:?})",
                self.app.get_folders_find_view(),
                lines(&self.app).len(),
                self.list().iter().map(|r| (r.shape, r.line.name.to_string(), r.pinned)).collect::<Vec<_>>()
            );
        }
    }

    /// The list's rows (the pinned list under the tree, or the search's), from the top.
    fn list(&self) -> Vec<ui::FindLine> {
        let mut rows: Vec<ui::FindLine> = self.app.get_folders_find_rows().iter().filter(|r| r.shape != 4).collect();
        rows.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
        rows
    }

    /// The pin button of the tree's row `name`, and of the list's row `name` (window px), with the pointer brought
    /// onto the row first (a row that is not pinned shows its button only under the pointer).
    fn tree_button(&self, name: &str) -> crate::test_rig::R {
        // The window's rows in its own order (its slots: one pointer area each, a slot with no row in it too).
        let areas = find(&self.app, "FolderTreeRow::ta");
        let slots: Vec<ui::TreeLine> = self.app.get_folders_panel_rows().iter().collect();
        assert_eq!(areas.len(), slots.len(), "a pointer area a row");
        let row = rect(&areas[slots.iter().position(|r| r.shape != Shape::Empty as i32 && r.line.name == name).expect("the row")]);
        self.button_in(row, "FolderTreeRow::pinbtn")
    }

    fn list_button(&self, name: &str) -> crate::test_rig::R {
        let areas = find(&self.app, "FolderFindRow::ta");
        let at = self.app.get_folders_find_rows().iter().position(|r| r.shape == 0 && r.line.name == name).expect("the row");
        self.button_in(rect(&areas[at]), "FolderFindRow::pinbtn")
    }

    fn button_in(&self, row: crate::test_rig::R, id: &str) -> crate::test_rig::R {
        hover(&self.app, row.0 + 150.0, row.1 + row.3 / 2.0);
        self.step();
        let inside = |b: &crate::test_rig::R| b.1 >= row.1 && b.1 + b.3 <= row.1 + row.3;
        let buttons: Vec<_> = find(&self.app, id).iter().map(rect).filter(inside).collect();
        assert_eq!(buttons.len(), 1, "the row under the pointer has its pin button");
        buttons[0]
    }

    /// A click as the real window delivers it: the pointer there, the window's press hook before Slint's press,
    /// frames while the button is down, the release.
    fn real_click(&self, x: f32, y: f32) {
        hover(&self.app, x, y);
        self.step();
        crate::frame_control::pointer_pressed(&self.app);
        press(&self.app, x, y);
        for _ in 0..4 {
            self.step();
        }
        release(&self.app, x, y);
        flush();
    }

    fn close(&self) {
        self.app.set_folders_panel_open(false);
        self.step();
    }
}

fn centre(r: crate::test_rig::R) -> (f32, f32) {
    (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
}

/// WITH A FOLDER OPEN: the tree, and under its last row the dividing line, the heading "Pinned" and the pinned folder.
/// Every folder's row has the pin button at its right end (its right edge at the panel's x 476, the count ending 6 px
/// before it); its icon shows on the row under the pointer and on a pinned folder's row. A real click on the button of
/// a folder beside the open one pins it: its row shows the pinned state, the pinned list gains its row, and the click
/// opens nothing. A real click on a pinned row's button unpins it and the row leaves the list. A click on a pinned
/// row opens that folder through the tree rows' own door.
///
/// FALSIFIERS (each seen red): main_window.slint, `fpwrap`'s `pin(p)` does nothing (the click pins nothing);
/// find.rs `sync`, `tree_h` always none (no pinned list under the tree); folders_panel.slint, the tree row's `count`
/// at `root.right - 10px` (the count stands under the pin button).
#[test]
fn the_pin_button_pins_and_unpins_and_the_pinned_list_stands_under_the_tree() {
    let scratch = Scratch::new();
    let (shoot, elsewhere) = (scratch.0.join("year").join("shoot"), scratch.0.join("elsewhere").join("kept"));
    for day in ["day1", "day2", "day3"] {
        std::fs::create_dir_all(shoot.join(day)).unwrap();
        png(&shoot.join(day).join("photo.png"), [30, 60, 90]);
    }
    std::fs::create_dir_all(&elsewhere).unwrap();
    png(&elsewhere.join("photo.png"), [90, 60, 30]);
    let open = shoot.join("day1");
    let s = Stage::new(&scratch, &[&elsewhere], Some(&open));
    let app = &s.app;
    s.settle("the tree and the pinned list", &|| lines(app).iter().filter(|l| l.line.thumb_valid).count() == 3 && s.list().len() == 3);

    // The pinned list under the tree.
    let tree_h = app.get_folders_panel_content_h();
    let list = s.list();
    assert_eq!(app.get_folders_find_view(), 0, "the tree shows");
    assert_eq!(list.iter().map(|r| r.shape).collect::<Vec<_>>(), [5, 1, 0], "the line, the heading, the folder");
    assert!(near(list[0].y, tree_h) && near(list[1].y, tree_h + 9.0) && near(list[2].y, tree_h + 41.0), "under the tree's last row");
    assert_eq!((list[1].words.as_str(), list[2].line.name.as_str(), list[2].pinned), ("Pinned", "kept", true));
    assert!(near(app.get_folders_find_content_h(), tree_h + 41.0 + 60.0 + 5.0), "the tree's and the list's height");
    assert!(lines(app).iter().all(|l| !l.pinned), "no folder of the tree is pinned");

    // The buttons' and the counts' places.
    let button = s.tree_button("day2");
    assert!(near(button.0 + button.2, 3.0 + 476.0) && near(button.2, 28.0), "the pin button ends 4 px inside the row's end ({button:?})");
    let counts: Vec<_> = find(app, "FolderTreeRow::count").iter().map(rect).filter(|r| r.2 > 0.0).collect();
    assert!(!counts.is_empty() && counts.iter().all(|r| near(r.0 + r.2, 3.0 + 442.0)), "the counts end 6 px before the button ({counts:?})");
    let list_button = s.list_button("kept");
    assert!(near(list_button.0 + list_button.2, 3.0 + 476.0), "the pinned row's button at the same place ({list_button:?})");

    // The button: on the pinned row always, on a tree row only under the pointer.
    hover(app, 900.0, 500.0);
    s.step();
    assert_eq!((find(app, "FolderTreeRow::pinbtn").len(), find(app, "FolderFindRow::pinbtn").len()), (0, 1));
    let (x, y) = centre(button);
    hover(app, x - 200.0, y);
    s.step();
    assert_eq!(find(app, "FolderTreeRow::pinbtn").len(), 1, "the row under the pointer shows its pin button");
    hover(app, x, y);
    s.step();
    assert_eq!(find(app, "FolderTreeRow::pinbtn").len(), 1, "and keeps it with the pointer on the button");
    assert_eq!(find(app, "FolderTreeRow::wash").len(), 1, "the row keeps its wash there");

    // Pin: the button's own click, never the row's.
    s.real_click(x, y);
    s.settle("day2 pinned", &|| lines(app).iter().any(|l| l.line.name == "day2" && l.pinned) && s.list().len() == 4);
    assert!(s.opened.borrow().is_empty(), "the click on the button opened nothing: {:?}", s.opened.borrow());
    assert_eq!(s.pins.borrow().paths(), [elsewhere.clone(), shoot.join("day2")], "pinned after the folders pinned before");
    let list = s.list();
    assert_eq!((list[2].line.name.as_str(), list[3].line.name.as_str()), ("kept", "day2"), "the list keeps the pins' order");

    // Unpin from the pinned list: the row leaves.
    let (x, y) = centre(s.list_button("kept"));
    s.real_click(x, y);
    s.settle("kept unpinned", &|| s.list().len() == 3);
    assert_eq!(s.list()[2].line.name.as_str(), "day2");
    assert_ne!(app.global::<ui::Tip>().get_text().as_str(), "Unpin", "no tooltip stays for a button that went");
    assert!(s.opened.borrow().is_empty());
    // (The next click is a click of its own, not the second of a double click.)
    std::thread::sleep(super::DOUBLE_CLICK);

    // Unpin from the tree's row.
    let (x, y) = centre(s.tree_button("day2"));
    s.real_click(x, y);
    s.settle("day2 unpinned", &|| lines(app).iter().all(|l| !l.pinned) && s.list().is_empty());
    assert_eq!(app.get_folders_find_content_h(), 0.0, "no pinned folder: no line, no list");
    assert!(s.opened.borrow().is_empty());

    // A click on a pinned row opens its folder.
    let (x, y) = centre(s.tree_button("day3"));
    s.real_click(x, y);
    // (A pinned row opens its folder once the folder has been looked at: until then it is not known to be readable,
    // and a click on it opens nothing. The wait names that state; the list's length alone comes a tick earlier.)
    s.settle("day3 pinned and looked at", &|| s.list().len() == 3 && s.list()[2].line.readable);
    let name = find(app, "FolderFindRow::names").iter().map(rect).next().expect("the pinned row's name");
    s.real_click(name.0 + 10.0, name.1 + 8.0);
    assert_eq!(*s.opened.borrow(), [(0, shoot.join("day3").display().to_string())], "the pinned row opens its folder");
    s.close();
}

/// ON THE START SCREEN (no folder open): the panel's list is the pinned folders under the heading "Pinned", with no
/// dividing line; each row has its pin button in the pinned state, and a real click on it unpins the folder: the row
/// leaves the list, and the start screen's own cards follow.
///
/// FALSIFIER (folders_panel.slint, seen red): the search row's pin button's `clicked` calls `pin` for a pinned folder
/// too (the click unpins nothing).
#[test]
fn on_the_start_screen_the_pinned_list_has_no_line_and_its_button_unpins() {
    let scratch = Scratch::new();
    let (one, two) = (scratch.0.join("one"), scratch.0.join("two"));
    for d in [&one, &two] {
        std::fs::create_dir_all(d).unwrap();
        png(&d.join("photo.png"), [30, 60, 90]);
    }
    let s = Stage::new(&scratch, &[&one, &two], None);
    let app = &s.app;
    s.settle("the pinned list", &|| s.list().len() == 3 && s.list().iter().filter(|r| r.line.thumb_valid).count() == 2);
    assert_eq!(app.get_folders_find_view(), 1, "the list \"Pinned\"");
    let list = s.list();
    assert_eq!(list.iter().map(|r| (r.shape, r.y)).collect::<Vec<_>>(), [(1, 0.0), (0, 32.0), (0, 92.0)], "the heading and the folders, no line");
    assert!(list[1].pinned && list[2].pinned);
    assert_eq!(find(app, "FolderFindRow::pinbtn").len(), 2, "each row shows its pin");
    assert_eq!(app.get_pinned_folder_cards().row_count(), 2, "the start screen's cards");
    let (x, y) = centre(s.list_button("one"));
    s.real_click(x, y);
    s.settle("one unpinned", &|| s.list().len() == 2);
    assert_eq!(s.list()[1].line.name.as_str(), "two");
    s.settle("the cards follow", &|| app.get_pinned_folder_cards().row_count() == 1);
    assert!(s.opened.borrow().is_empty(), "the click opened nothing");
    s.close();
}

/// A DOUBLE CLICK ON A PIN IN THE PINNED LIST UNPINS ONE FOLDER: the list closes up, the next folder's button stands
/// under the pointer, and the second click of the double click does not unpin it. A click after the double-click
/// time does.
///
/// FALSIFIER (folders_panel.rs `wire`, seen red): the second click goes through (`let again = false;`).
#[test]
fn a_double_click_on_a_pin_in_the_pinned_list_unpins_one_folder() {
    let scratch = Scratch::new();
    let (one, two) = (scratch.0.join("one"), scratch.0.join("two"));
    for d in [&one, &two] {
        std::fs::create_dir_all(d).unwrap();
        png(&d.join("photo.png"), [30, 60, 90]);
    }
    let s = Stage::new(&scratch, &[&one, &two], None);
    std::thread::sleep(super::DOUBLE_CLICK); // no earlier row's click counts here
    s.settle("the pinned list", &|| s.list().len() == 3);
    let (x, y) = centre(s.list_button("one"));
    s.real_click(x, y);
    s.settle("one unpinned", &|| s.list().len() == 2);
    assert_eq!(centre(s.list_button("two")), (x, y), "the next folder's button stands under the pointer");
    s.real_click(x, y);
    for _ in 0..40 {
        s.step();
    }
    assert_eq!(s.pins.borrow().paths(), std::slice::from_ref(&two), "the second click of the double click unpinned nothing");
    std::thread::sleep(super::DOUBLE_CLICK);
    s.real_click(x, y);
    s.settle("two unpinned", &|| s.list().is_empty());
    s.close();
}

/// A PINNED FOLDER WHOSE DRIVE COMES BACK WHILE THE PANEL SHOWS (the owner, 1 December 2026: "Fix that not connected
/// issue first"): first "not connected" in the pinned list under the tree; the folder appears (its drive plugged in) and
/// Windows sends its volume notice: the row turns connected with its picture, without closing the panel; the folder
/// goes again with a notice: "not connected" again.
///
/// FALSIFIER (folder_search.rs, seen red): `volumes_changed` returns at once (the row stays "not connected").
#[cfg(windows)]
#[test]
fn a_pinned_folder_turns_connected_when_its_drive_comes_back_while_the_panel_shows() {
    let scratch = Scratch::new();
    let (open, away) = (scratch.0.join("shoot"), scratch.0.join("drive").join("archive"));
    std::fs::create_dir_all(&open).unwrap();
    png(&open.join("photo.png"), [90, 60, 30]);
    let s = Stage::new(&scratch, &[&away], Some(&open));
    let row = || s.list().into_iter().find(|r| r.shape == 0 && r.line.name == "archive");
    s.settle("the pinned folder, not connected", &|| row().is_some_and(|r| r.away));
    std::fs::create_dir_all(&away).unwrap();
    png(&away.join("photo.png"), [30, 60, 90]);
    for _ in 0..30 {
        s.step();
    }
    assert!(row().is_some_and(|r| r.away), "nothing tells the panel before the notice");
    crate::roll_volumes::note_volume_change_for_test();
    s.settle("the pinned folder, connected with its picture", &|| row().is_some_and(|r| !r.away && r.line.thumb_valid));
    std::fs::remove_dir_all(scratch.0.join("drive")).unwrap();
    crate::roll_volumes::note_volume_change_for_test();
    s.settle("the pinned folder, not connected again", &|| row().is_some_and(|r| r.away));
    s.close();
}

// panel24 (1 December 2026): the pinned list's insets and its heading.
#[path = "folders_panel_pinned_inset_tests.rs"]
mod inset;

// MACFOLDERS (7 December 2026): the Mac's mount notice, from another thread, on this stage.
#[path = "folders_panel_mount_notice_tests.rs"]
mod mount_notice;

/// A PIN MADE WHILE THE PANEL WAS CLOSED IS IN THE FIRST PICTURE OF ITS NEXT OPENING. The panel closed on its folder at
/// rest; a folder beside the open one is pinned (as by the title bar's folder menu) and the pin has landed; the panel
/// opened again on the same folder shows that folder's row pinned in its very first picture, before any tick.
///
/// FALSIFIER (folders_panel.rs `frame_at_location`, seen red: "the first picture shows the pins of the close"): the
/// closed panel's ticks leave the kept pins as they were at the close.
#[test]
fn a_pin_made_while_the_panel_was_closed_is_in_the_first_picture_of_its_next_opening() {
    let scratch = Scratch::new();
    let shoot = scratch.0.join("year").join("shoot");
    for day in ["day1", "day2", "day3"] {
        std::fs::create_dir_all(shoot.join(day)).unwrap();
        png(&shoot.join(day).join("photo.png"), [30, 60, 90]);
    }
    let open = shoot.join("day1");
    let s = Stage::new(&scratch, &[], Some(&open));
    let app = &s.app;
    s.settle("the tree at rest", &|| lines(app).iter().filter(|l| l.line.thumb_valid).count() == 3);
    assert!(lines(app).iter().all(|l| !l.pinned), "nothing pinned");
    app.set_folders_panel_open(false);
    s.step();
    app.invoke_pin_folder(shoot.join("day2").display().to_string().into());
    s.settle("day2 pinned", &|| s.pins.borrow().paths() == [shoot.join("day2")]);
    app.invoke_toolbar_action("folders".into(), 0.0, 0.0);
    frame(app);
    flush();
    let first = lines(app);
    assert!(first.iter().any(|l| l.line.name == "day1"), "the first picture holds the kept rows ({} rows)", first.len());
    assert!(first.iter().any(|l| l.line.name == "day2" && l.pinned), "the first picture shows the pins of the close");
    app.set_folders_panel_open(false);
    s.step();
}

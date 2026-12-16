//! THE FOLDER'S MENU IS KEPT MADE WHILE IT IS CLOSED (lag12, 2 December 2026; the owner's report, finding 2: the
//! title bar's folder menu "builds all its rows at once, and again on every open"; the owner's answer: "B, build it,
//! with every one of your four points pinned identical to today"). A child of `row_menu_wiring_tests.rs` (its folders,
//! its service and its steps). The menu of the "›" before the open folder (the folders beside it), with 60 folders
//! made on disk and the 31st open, in the real window with the real wiring and the real folder facts service.
//!
//! THE COUNT: the rows a later opening makes (`ElementHandle::is_valid` of each row made at the first opening): all of
//! them before this change, 0 now; and the six action rows at the menu's bottom (Codex review 120, 2): all six
//! before, 0 now. A row's wash, though, is made at each showing, so no row is lit at an opening unless the pointer
//! is on it. The window: `main_window.slint`, `rowmenu` (`row-menu-kept`); Rust:
//! `row_menu.rs` (when the kept menu goes).

use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::items::PointerEventButton;
use slint::platform::WindowEvent;
use slint::ComponentHandle;

use super::*;
use crate::test_rig::find;

/// The folder rows the open menu holds (in view or not).
fn made(app: &ui::MainWindow) -> Vec<E> {
    find(app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all()).collect()
}

/// The row of the folder `name`, if the menu holds it.
fn row_of(app: &ui::MainWindow, name: &str) -> Option<E> {
    made(app).into_iter().find(|e| e.accessible_label().as_deref() == Some(name))
}

/// The top of the folder `name`'s row in the window.
fn y_of(app: &ui::MainWindow, name: &str) -> f32 {
    row_of(app, name).map(|e| e.absolute_position().y).unwrap_or(f32::NAN)
}

/// The six action rows of the menu (in view while it shows), in their order.
fn actions(app: &ui::MainWindow) -> Vec<E> {
    let all: Vec<E> = find(app, "MainWindow::rowmenu").iter().flat_map(|e| e.query_descendants().match_type_name("MenuItem").find_all()).collect();
    let rows: Vec<E> = ["Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"]
        .iter()
        .filter_map(|l| all.iter().find(|e| e.accessible_label().as_deref() == Some(*l)).cloned())
        .collect();
    assert_eq!(rows.len(), 6, "the six action rows");
    rows
}

/// The washes the menu's rows hold now (`kind`: "FolderRow" or "MenuItem").
fn washes(app: &ui::MainWindow, kind: &str) -> Vec<E> {
    find(app, &format!("MainWindow::rowmenu / {kind}::wash"))
}

/// The pointer at the middle of `e`.
fn point_at(app: &ui::MainWindow, e: &E) {
    let r = crate::test_rig::rect(e);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0) });
}

/// The tick and the window's pending work, a few times, with half a second of the window's clock (a wheel's scroll
/// glides).
fn settle(app: &ui::MainWindow, facts: &FolderFacts) {
    for _ in 0..5 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));
        row_menu::tick(app, facts);
        flush();
        crate::test_rig::frame(app);
    }
}

/// Closed as Escape and a press beside it close it (the open flag false), and the tick after.
fn close(app: &ui::MainWindow, facts: &FolderFacts) {
    app.set_row_menu_open(false);
    settle(app, facts);
    assert!(!app.get_row_menu_open(), "closed");
}

/// Sixty folders beside each other, "F00" to "F59", a photo of "F30" open, the menu of its parent opened and its
/// names in.
fn sixty() -> (Scratch, ui::MainWindow, FolderFacts) {
    let scratch = Scratch::new();
    for k in 0..60 {
        std::fs::create_dir(scratch.0.join(format!("F{k:02}"))).unwrap();
    }
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &scratch.0.join("F30"));
    row_menu::tick(&app, &facts);
    open_menu(&app);
    until(&app, &facts, "the names", |r| r.len() > 20);
    settle(&app, &facts);
    (scratch, app, facts)
}

/// A LATER OPENING MAKES NO ROW AND STANDS WHERE TODAY'S OPENING STANDS. Opened: the open folder's row in view.
/// Closed and opened again: no row is made again (each row of the first opening is the one shown), and the open
/// folder's row stands where it stood. Scrolled by the wheel, closed and opened again: the menu is made anew and stands
/// on the open folder's row again, as a menu opened for the first time does.
///
/// FALSIFIER (main_window.slint, seen red): the menu's `scrolled => { root.row-menu-kept = false; }` removed (a
/// scrolled menu is kept, and opens where the person left it).
#[test]
fn a_later_opening_makes_no_row_and_stands_where_a_new_menu_stands() {
    let (_scratch, app, facts) = sixty();
    let first = made(&app);
    let y0 = y_of(&app, "F30");
    assert!(first.len() > 10 && y0.is_finite(), "opened: {} rows, the open folder's row at {y0}", first.len());

    close(&app, &facts);
    assert!(first.iter().all(E::is_valid), "closed, the menu is kept made");
    open_menu(&app);
    settle(&app, &facts);
    assert_eq!(first.iter().filter(|e| !e.is_valid()).count(), 0, "a later opening makes no row");
    assert_eq!(y_of(&app, "F30"), y0, "it stands where the first opening stood: on the open folder's row");

    let p = crate::test_rig::rect(&find(&app, "MainWindow::rowmenu / MenuPanel::panel")[0]);
    let at = slint::LogicalPosition::new(p.0 + p.2 / 2.0, p.1 + p.3 / 2.0);
    app.window().dispatch_event(WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -600.0 });
    settle(&app, &facts);
    assert_ne!(y_of(&app, "F30"), y0, "the wheel moved the list");
    close(&app, &facts);
    open_menu(&app);
    settle(&app, &facts);
    assert_eq!(y_of(&app, "F30"), y0, "opened after a scroll: it stands on the open folder's row again");
    assert!(first.iter().all(|e| !e.is_valid()), "made anew after the person moved it");
}

/// A PRESS HELD ON A ROW WHILE THE MENU CLOSES OPENS NOTHING, AND THE MENU OPENS AGAIN WITH NOTHING PRESSED. A press
/// on a folder's row, the menu closed (Escape) while it is held, the press released on the same place: no folder
/// opens. Opened again, a click on a row opens that folder (the row was left as it was before the press).
///
/// FALSIFIER (main_window.slint, seen red): the row's `clicked` without its `if (root.row-menu-open)` (Slint gives the
/// release to the row the press went to, shown or not).
#[test]
fn a_press_held_on_a_row_while_the_menu_closes_opens_nothing() {
    let (_scratch, app, facts) = sixty();
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let log = opened.clone();
    app.on_title_crumb(move |_, path| log.borrow_mut().push(path.to_string()));
    let r = crate::test_rig::rect(&row_of(&app, "F31").expect("the row of F31"));
    let at = slint::LogicalPosition::new(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: at });
    app.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Left });
    close(&app, &facts);
    app.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Left });
    settle(&app, &facts);
    assert!(opened.borrow().is_empty() && !app.get_row_menu_open(), "a press held while the menu closed opens nothing ({:?})", opened.borrow());

    open_menu(&app);
    settle(&app, &facts);
    let r = crate::test_rig::rect(&row_of(&app, "F31").expect("the row of F31"));
    let at = slint::LogicalPosition::new(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: at });
    app.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Left });
    app.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Left });
    flush();
    assert!(opened.borrow().len() == 1 && opened.borrow()[0].ends_with("F31"), "opened again, a click opens its folder ({:?})", opened.borrow());
}

/// A CLOSED MENU SAYS NOTHING OF ITS PLACE, AND SAYS IT AGAIN WHEN IT SHOWS. Its rectangle (`placed`: the legacy
/// blur's crop of whichever menu is open, `context-menu-*`) as the open menu said it; closed, the window made shorter:
/// the rectangle is not written; opened again in the shorter window: the rectangle it is drawn at, as a menu opened
/// for the first time there says it.
///
/// FALSIFIER (main_window.slint, seen red): the menu's `placed` without its `if (root.row-menu-open)`.
#[test]
fn a_closed_menu_says_nothing_of_its_place() {
    let (_scratch, app, facts) = sixty();
    let crop = |app: &ui::MainWindow| (app.get_context_menu_x(), app.get_context_menu_y(), app.get_context_menu_w(), app.get_context_menu_h());
    let open = crop(&app);
    close(&app, &facts);
    app.window().set_size(slint::LogicalSize::new(1440.0, 640.0));
    settle(&app, &facts);
    assert_eq!(crop(&app), open, "closed: the window made shorter writes nothing");
    open_menu(&app);
    settle(&app, &facts);
    let p = crate::test_rig::rect(&find(&app, "MainWindow::rowmenu / MenuPanel::panel")[0]);
    let shown = crop(&app);
    assert!(shown.3 < open.3 && (shown.2 - p.2).abs() < 0.01 && (shown.3 - p.3).abs() < 0.01, "opened again: the rectangle it is drawn at ({shown:?}, {p:?})");
}

/// THE KEPT MENU GOES WHEN THE OPEN FOLDER CHANGES AND WHEN ITS ROWS BECOME ANOTHER FOLDER'S, so what is kept is
/// one menu's rows at most. Closed: kept. Another folder opened: gone (its rows with it). Opened and closed again, the
/// pointer then on another folder of the title bar's row (whose names the menu would show): gone.
///
/// FALSIFIER (row_menu.rs, seen red): both `app.set_row_menu_kept(false)` removed (in `tick` and `State::switch`).
#[test]
fn the_kept_menu_goes_with_the_open_folder_and_with_its_rows() {
    let (scratch, app, facts) = sixty();
    // (the rows are read while the menu shows: the test backend finds no element of a hidden one)
    let kept = made(&app);
    close(&app, &facts);
    assert!(app.get_row_menu_kept() && !kept.is_empty() && kept.iter().all(E::is_valid), "closed: kept");
    in_folder(&app, &scratch.0.join("F12"));
    settle(&app, &facts);
    assert!(!app.get_row_menu_kept() && kept.iter().all(|e| !e.is_valid()), "another open folder: the kept menu has gone");

    open_menu(&app);
    until(&app, &facts, "the names", |r| r.len() > 20);
    settle(&app, &facts);
    let kept = made(&app);
    close(&app, &facts);
    assert!(app.get_row_menu_kept() && !kept.is_empty() && kept.iter().all(E::is_valid), "closed again: kept");
    app.set_row_hover_path(scratch.0.join("F12").to_string_lossy().as_ref().into());
    settle(&app, &facts);
    assert!(!app.get_row_menu_kept() && kept.iter().all(|e| !e.is_valid()), "the rows become another folder's: the kept menu has gone");
}

/// A LATER OPENING MAKES NO ACTION ROW (Codex review 120, 2): the six action rows at the menu's bottom are kept with
/// the kept menu, so the menu's later opening makes none of them, and neither does the pin's answer that comes after
/// it (the pin row's words and state change in place).
///
/// FALSIFIER (main_window.slint, seen red): the shell given the rows as they are now (`footer: self.foot-rows;`: a
/// list that reads the pin's state, so every opening gives a new list and the shell makes its rows anew).
#[test]
fn a_later_opening_makes_no_action_row() {
    let (_scratch, app, facts) = sixty();
    let first = actions(&app);
    close(&app, &facts);
    open_menu(&app);
    settle(&app, &facts);
    app.set_row_menu_pin_known(true);
    app.set_row_menu_pinned(true);
    settle(&app, &facts);
    assert_eq!(first.iter().filter(|e| !e.is_valid()).count(), 0, "a later opening and the pin's answer make no action row");
    assert_eq!(first[3].accessible_label().as_deref(), Some("Unpin this folder from start screen"), "the pin row's words as they are now");
}

/// THE KEPT MENU MOVED TO ANOTHER ARROW SHOWS THAT FOLDER'S PIN WORDS AND MAKES NO ACTION ROW (the rows act on the
/// menu's own folder; the owner, 2 December 2026: "the folder where the menu is opened from"). With the real pins, the
/// open folder's parent pinned and "F30" (the open folder) not: the parent's menu reads "Unpin this folder from start
/// screen"; closed (kept hidden), then the press on the open folder's own arrow: the menu is that folder's and, in the
/// press's own picture, its pin row reads "Pin this folder to start screen", greyed until the pins are read again, then
/// live; none of the six action rows is made anew.
///
/// FALSIFIER (pinned_folders/screen.rs, seen red): `menu_folder` answers the row's active folder (the open folder), so
/// the parent's menu reads the open folder's words.
#[test]
fn the_kept_menu_moved_to_another_arrow_shows_that_folders_pin_words_and_makes_no_action_row() {
    let (scratch, app, facts) = sixty();
    // The six action rows as made at the first opening (the pins not read yet: the pin row reads "Pin").
    let first = actions(&app);
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("F00").join("pins.json"));
    store.pin(scratch.0.clone()).recv_timeout(Duration::from_secs(10)).unwrap();
    let pins = std::rc::Rc::new(std::cell::RefCell::new(crate::pinned_folders::screen::State::new(Some(store))));
    crate::pinned_folders::screen::wire(&app, &pins, std::rc::Rc::new(|_| {}));
    let read_pins = || {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            pins.borrow_mut().tick(&app, &facts, false, None);
            if !pins.borrow().pending() {
                break;
            }
            assert!(std::time::Instant::now() < until, "the pins did not answer");
            std::thread::sleep(Duration::from_millis(1));
        }
        flush();
    };
    // The parent's menu, opened again so that the pins are read.
    close(&app, &facts);
    open_menu(&app);
    read_pins();
    settle(&app, &facts);
    assert_eq!(first[3].accessible_label().as_deref(), Some("Unpin this folder from start screen"), "the parent's menu: the parent is pinned");
    close(&app, &facts);
    // The open folder's own arrow.
    let k = app.get_tb_row().iter().position(|i| i.active).expect("the open folder in the row");
    let p = super::super::title_row_menu_tests::arrow_pt(&app, k);
    super::super::click(&app, p.0, p.1);
    assert!(app.get_row_menu_open() && same_folder(Path::new(app.get_row_menu_path().as_str()), &scratch.0.join("F30")), "the open folder's own menu");
    assert_eq!(first[3].accessible_label().as_deref(), Some("Pin this folder to start screen"), "in the press's own picture: the open folder's words");
    assert_eq!(first[3].accessible_enabled(), Some(false), "greyed until the pins are read again");
    read_pins();
    settle(&app, &facts);
    assert_eq!((first[3].accessible_label().as_deref(), first[3].accessible_enabled()), (Some("Pin this folder to start screen"), Some(true)), "then live");
    assert_eq!(first.iter().filter(|e| !e.is_valid()).count(), 0, "no action row made anew");
}

/// A PRESS HELD ON AN ACTION ROW WHILE THE MENU CLOSES DOES NOTHING. A press on "Folders panel", the menu closed while
/// it is held, the press released on the same place: the Folders panel stays closed.
///
/// FALSIFIER (main_window.slint, seen red): `footer-clicked` without its `if (!root.row-menu-open) { return; }`.
#[test]
fn a_press_held_on_an_action_row_while_the_menu_closes_does_nothing() {
    let (_scratch, app, facts) = sixty();
    let r = crate::test_rig::rect(&actions(&app)[1]);
    let at = slint::LogicalPosition::new(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: at });
    app.window().dispatch_event(WindowEvent::PointerPressed { position: at, button: PointerEventButton::Left });
    close(&app, &facts);
    app.window().dispatch_event(WindowEvent::PointerReleased { position: at, button: PointerEventButton::Left });
    settle(&app, &facts);
    assert!(!app.get_folders_panel_open() && !app.get_row_menu_open(), "a press held while the menu closed does nothing");
}

/// NO FOLDER ROW IS LIT AT A LATER OPENING UNLESS THE POINTER IS ON IT (ANSWER-LAG12, point 2). The pointer on a row,
/// the menu closed, the pointer moved away, the menu opened again: every row's wash is made at that showing, so it
/// reads the current hover state and carries no colour from the previous opening, and none is left from the first
/// showing.
///
/// FALSIFIER (folder_parts.slint, seen red): `FolderRow`'s wash made once (`if root.live` → `if true`).
#[test]
fn no_folder_row_is_lit_at_a_later_opening_unless_the_pointer_is_on_it() {
    let (_scratch, app, facts) = sixty();
    point_at(&app, &row_of(&app, "F31").expect("the row of F31"));
    settle(&app, &facts);
    let first = washes(&app, "FolderRow");
    assert!(first.len() > 10, "every row has its wash ({})", first.len());
    close(&app, &facts);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(5.0, 600.0) });
    open_menu(&app);
    settle(&app, &facts);
    assert!(first.iter().all(|e| !e.is_valid()), "no wash is left from the first showing");
    assert_eq!(washes(&app, "FolderRow").len(), first.len(), "each row has its wash again");
}

/// NO ACTION ROW IS LIT AT A LATER OPENING UNLESS THE POINTER IS ON IT: the same for the six action rows, which are
/// kept with the menu (`MenuItem`'s `kept` and `live`).
///
/// FALSIFIER (menu.slint, seen red): the kept row's wash made once (`if root.kept && root.live` → `if root.kept`).
#[test]
fn no_action_row_is_lit_at_a_later_opening_unless_the_pointer_is_on_it() {
    let (_scratch, app, facts) = sixty();
    point_at(&app, &actions(&app)[2]);
    settle(&app, &facts);
    let first = washes(&app, "MenuItem");
    assert_eq!(first.len(), 6, "each action row has its wash");
    close(&app, &facts);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(5.0, 600.0) });
    open_menu(&app);
    settle(&app, &facts);
    assert!(first.iter().all(|e| !e.is_valid()), "no wash is left from the first showing");
    assert_eq!(washes(&app, "MenuItem").len(), 6, "each action row has its wash again");
}

/// A KEPT MENU OPENED AGAIN SAYS WHERE IT STANDS, SO THE ROWS IN VIEW TOLD TO THE FOLDER FACTS SERVICE ARE THE ROWS IT
/// DRAWS (the folder lists' rows in view, `row_menu::in_view`, read from `row-menu-scroll` and `row-menu-view-h`).
/// Closed, the menu has no rows in view: its request is dropped (`row_menu::tick`). The window made shorter while the
/// menu is closed moves the place a kept menu stands at (its list's binding follows the open folder's row); opened
/// again, the menu reports that place and its height, the same as a menu made new at that size.
///
/// FALSIFIER (main_window.slint): the menu's `changed body-scroll` written only while the menu is open (`if
/// (root.row-menu-open)`): the place the hidden menu moved to is never reported, and the rows in view are those of
/// the place before the resize.
#[test]
fn a_kept_menu_opened_again_after_a_resize_says_where_it_stands() {
    let (_scratch, app, facts) = sixty();
    let tall = app.get_row_menu_scroll();
    // The action rows show it is the same menu (its folder rows are written again for the shorter window, which holds
    // fewer of them).
    let first = actions(&app);
    close(&app, &facts);
    app.window().set_size(slint::LogicalSize::new(1440.0, 640.0));
    settle(&app, &facts);
    open_menu(&app);
    settle(&app, &facts);
    assert!(first.iter().all(E::is_valid), "the kept menu is shown again, not made anew");
    let kept = (app.get_row_menu_scroll(), app.get_row_menu_view_h());
    assert_ne!(kept.0, tall, "the shorter window moved where the menu stands");

    close(&app, &facts);
    app.set_row_menu_kept(false);
    settle(&app, &facts);
    open_menu(&app);
    settle(&app, &facts);
    assert!(first.iter().all(|e| !e.is_valid()), "made anew");
    assert_eq!(kept, (app.get_row_menu_scroll(), app.get_row_menu_view_h()), "the kept menu says what a new one says");
}

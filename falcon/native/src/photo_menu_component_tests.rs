//! THE ONE PHOTO MENU, DRAWN FROM THE ROWS RUST PUBLISHES (the clean-up's step 1.6 (c)): the rows of this step, over the
//! open folder: both mounts draw every row the door publishes in the order BASE drew, a dimmed row neither acts nor
//! closes its menu, a row's click closes its own menu, and a menu acts on the photo it was opened on after the other
//! menu was open on another. A child of `photo_menu_tests.rs`, whose fixture, sites and table it uses; the Library's half is
//! `photo_menu_component_library_tests.rs`, a child of `photo_menu_library_tests.rs` (the roll's rig is private there).
//!
//! THE MENU'S SIZE, RECORDED (an instrument, ignored in the suite): for every state of the open folder's table
//! (`photo_view_cases`) and every live term flipped with the menu open (`live_flips`), the open menu's panel in the
//! window, `x y w h`. `FALCON_MENU_SIZE=<file>` writes
//! the recording, `FALCON_MENU_SIZE_REF=<file>` compares it line for line with the file another build wrote. Made at
//! BASE `55e6debd` (the recording in the step's scratch folder), compared at its head.

use super::*;

/// The open menu's panel in the window: which menu, then `x y w h`.
pub(crate) fn panel_rect(app: &ui::MainWindow) -> String {
    frame(app);
    let review = app.get_sel_ctx_open();
    let host = if review { "MainWindow::sctxmenu / MenuPanel::panel" } else { "MainWindow::ctxmenu / MenuPanel::panel" };
    match find(app, host).first().map(rect) {
        Some((x, y, w, h)) => format!("{} {x} {y} {w} {h}", if review { "review" } else { "photo" }),
        None => "no menu".into(),
    }
}

/// Every state of the open folder's table, with every live term flipped with the menu open: the panel's rectangle.
fn the_open_folders_sizes() -> Vec<String> {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let mut lines = Vec::new();
    for (name, site, set) in photo_view_cases() {
        start(&app, &folder);
        set(&app, &folder);
        flush();
        open_at(&app, &folder, site);
        lines.push(format!("{name} | as opened: {}", panel_rect(&app)));
        for (term, flip) in live_flips() {
            let back = flip(&app);
            flush();
            lines.push(format!("{name} | {term}: {}", panel_rect(&app)));
            back(&app);
            flush();
        }
    }
    lines
}

/// THE MENU'S SIZE IN EVERY STATE OF THE OPEN FOLDER'S TABLE, as at BASE (the instrument above).
#[test]
#[ignore = "an instrument: FALCON_MENU_SIZE=<file> writes, FALCON_MENU_SIZE_REF=<file> compares"]
fn the_open_folders_menus_keep_their_size_in_every_state() {
    let lines = the_open_folders_sizes();
    assert!(lines.len() > 34 * 10, "the table ran ({} lines)", lines.len());
    super::act::keep_or_compare_at(&lines, std::env::var_os("FALCON_MENU_SIZE"), std::env::var_os("FALCON_MENU_SIZE_REF"));
}

// â”€â”€ THE ONE COMPONENT'S ROWS (the step's proof; each seen RED first in `cl16c-red`) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// The rows of each menu in the order the markup drew them before this step (BASE `55e6debd`; the owner's rulings in
/// the order tables' comments say why each stands where it does): the reference the order tables are held to.
/// 30 November 2026: "Copy path" and the separator under it added after Select all in both (the owner: "yes").
const PHOTO_MENU_AT_BASE: [Row; 35] = [
    Row::Header, Row::Separator,
    Row::Rating, Row::Flag, Row::Reject, Row::Unmark, Row::DeleteSelected, Row::Separator,
    Row::Undo, Row::Redo, Row::Separator,
    Row::Select, Row::SelectAll, Row::CopyPath, Row::Separator, Row::ClearSelection, Row::SelectNew, Row::Separator,
    Row::CompareA, Row::CompareB, Row::Separator,
    Row::CopyFinished, Row::CopyRaw, Row::CopyBoth, Row::Separator,
    Row::ZoomToFit, Row::RotateRight, Row::RotateLeft, Row::InfoPanel, Row::Immersive, Row::Separator,
    Row::ViewExif, Row::Reveal, Row::Separator,
    Row::DeleteThis,
];
const REVIEW_MENU_AT_BASE: [Row; 32] = [
    Row::Header, Row::Separator,
    Row::CompareA, Row::CompareB, Row::Separator,
    Row::CopyFinished, Row::CopyRaw, Row::CopyBoth, Row::Separator,
    Row::OpenInPhotoView, Row::Select, Row::SelectAll, Row::CopyPath, Row::Separator, Row::ClearSelection, Row::SelectNew, Row::Separator,
    Row::Rating, Row::Flag, Row::Reject, Row::Unmark, Row::DeleteSelected, Row::Separator,
    Row::Undo, Row::Redo, Row::Separator,
    Row::RotateRight, Row::RotateLeft, Row::ViewExif, Row::Reveal, Row::Separator,
    Row::DeleteThis,
];

/// The open menu's items, top to bottom, inside its mount's panel.
fn menu_items(app: &ui::MainWindow, review: bool) -> Vec<E> {
    frame(app);
    let host = if review { "MainWindow::sctxmenu / MenuPanel::panel" } else { "MainWindow::ctxmenu / MenuPanel::panel" };
    let p = find(app, host).first().map(rect).unwrap_or_else(|| panic!("the menu {host} is open"));
    let mut v: Vec<E> = E::find_by_element_type_name(app, "MenuItem")
        .filter(|e| {
            let (x, y) = mid(rect(e));
            x > p.0 && x < p.0 + p.2 && y > p.1 && y < p.1 + p.3
        })
        .collect();
    v.sort_by(|a, b| rect(a).1.total_cmp(&rect(b).1));
    v
}

/// The open menu's item that says `words`.
fn item(app: &ui::MainWindow, review: bool, words: &str) -> E {
    menu_items(app, review).into_iter().find(|e| e.accessible_label().is_some_and(|l| l == words))
        .unwrap_or_else(|| panic!("the row {words:?} is drawn"))
}

/// A window wired as the app wires the menus, over the fixture, with every row's callback recorded.
fn rig() -> (ui::MainWindow, Rc<Folder>, Rc<RefCell<Vec<String>>>) {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let log = super::act::listen(&app, Rc::new(std::cell::Cell::new(false)));
    (app, folder, log)
}

/// BOTH MOUNTS DRAW EVERY ROW THE DOOR PUBLISHES, IN THE ORDER BASE DREW: single and counted, the photo menu and the
/// Review tile's menu, each opened through its real site, its drawn rows against `photo_menu::view` (`compare`: a row
/// the model lacks is a row missing on screen), and each source's order against the order BASE's markup drew.
///
/// FALSIFIERS (run red first, `cl16c-red`): Undo left out of the door's model (`photo_menu::open`), and Flag and Reject
/// swapped in the photo menu's order table.
#[test]
fn both_mounts_draw_every_row_the_door_publishes_in_the_order_base_drew() {
    let (app, folder, _log) = rig();
    let mut faults = Vec::new();
    for (source, base) in [
        (Source::PhotoView, &PHOTO_MENU_AT_BASE[..]),
        (Source::ReviewTile, &REVIEW_MENU_AT_BASE[..]),
        (Source::LibraryTile, &PHOTO_MENU_AT_BASE[..]),
        (Source::LibraryReviewTile, &REVIEW_MENU_AT_BASE[..]),
    ] {
        let at_base: Vec<Row> = base.iter().copied().filter(|r| source.rules().has(*r)).collect();
        let now: Vec<Row> = rows(source).collect();
        if now != at_base {
            faults.push(format!("{source:?}: the rows' order {now:?}, at BASE {at_base:?}"));
        }
    }
    for (name, site, picks) in [
        ("the photo menu, one photo", Site::Stage, &[][..]),
        ("the photo menu, counted", Site::Film(5), &[2, 5, 7]),
        ("the Review tile's menu, one photo", Site::ReviewTile(1), &[]),
        ("the Review tile's menu, counted", Site::ReviewTile(5), &[2, 5, 7]),
    ] {
        start(&app, &folder);
        app.set_sel_row_count(1);
        folder.select(&app, picks);
        open_at(&app, &folder, site);
        compare(&app, name, &mut faults);
    }
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

/// A DIMMED ROW NEITHER ACTS NOR CLOSES ITS MENU, in both mounts: with nothing to redo, "Redo last change" is drawn
/// unavailable, and a click on it calls nothing and leaves the menu open.
///
/// FALSIFIER (run red first, `cl16c-red`): `enabled: true;` in place of `enabled: root.v.enabled;` on `PhotoMenuRow`'s
/// item.
#[test]
fn a_dimmed_row_neither_acts_nor_closes_its_menu() {
    let (app, folder, log) = rig();
    let mut faults = Vec::new();
    for (name, site, review) in [("the photo menu", Site::Stage, false), ("the Review tile's menu", Site::ReviewTile(1), true)] {
        start(&app, &folder);
        app.set_sel_row_count(1);
        app.set_can_cull_redo(false);
        open_at(&app, &folder, site);
        let redo = item(&app, review, "Redo last change");
        if redo.accessible_enabled() != Some(false) {
            faults.push(format!("{name}: Redo is drawn available with nothing to redo"));
        }
        log.borrow_mut().clear();
        redo.mock_single_click(PointerEventButton::Left);
        flush();
        let calls = std::mem::take(&mut *log.borrow_mut());
        if !calls.is_empty() {
            faults.push(format!("{name}: the dimmed Redo called {calls:?}"));
        }
        if (app.get_ctx_open(), app.get_sel_ctx_open()) != (!review, review) {
            faults.push(format!("{name}: the dimmed Redo closed its menu"));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// A ROW'S CLICK CLOSES ITS OWN MENU, in both mounts: Flag acts, and the menu it was clicked in closes (each mount
/// writes its own flag, `ctx-open` or `sel-ctx-open`); and while Settings captures a key a star's click is gated (it
/// calls nothing, so nothing in Rust closes a menu), and the click's own write closes the menu it was clicked in, as
/// at BASE (the recording's "capture-armed | click star 3: ... [10] => [00]").
///
/// FALSIFIER (run red first, `cl16c-red`): `open <=> root.sel-ctx-open;` on the mount `ctxmenu`.
#[test]
fn a_rows_click_closes_its_own_menu() {
    let (app, folder, log) = rig();
    let mut faults = Vec::new();
    for (name, site, review) in [("the photo menu", Site::Stage, false), ("the Review tile's menu", Site::ReviewTile(1), true)] {
        start(&app, &folder);
        app.set_sel_row_count(1);
        open_at(&app, &folder, site);
        log.borrow_mut().clear();
        item(&app, review, "Flag").mock_single_click(PointerEventButton::Left);
        flush();
        let calls = std::mem::take(&mut *log.borrow_mut());
        if !calls.iter().any(|c| c.starts_with("sel-toggle-flag(")) {
            faults.push(format!("{name}: Flag called {calls:?}"));
        }
        if app.get_ctx_open() || app.get_sel_ctx_open() {
            faults.push(format!("{name}: after Flag the flags are photo menu {}, Review tile's menu {}", app.get_ctx_open(), app.get_sel_ctx_open()));
        }
        start(&app, &folder);
        app.set_sel_row_count(1);
        open_at(&app, &folder, site);
        app.set_capture_armed(true);
        flush();
        let star = format!("MainWindow::{} / PhotoMenuRow::s3", if review { "sctxmenu" } else { "ctxmenu" });
        log.borrow_mut().clear();
        find(&app, &star).into_iter().next().unwrap_or_else(|| panic!("{star}")).mock_single_click(PointerEventButton::Left);
        flush();
        let calls = std::mem::take(&mut *log.borrow_mut());
        if calls.iter().any(|c| !c.starts_with("context-stale?")) {
            faults.push(format!("{name}: a star while a key is captured called {calls:?}"));
        }
        if app.get_ctx_open() || app.get_sel_ctx_open() {
            faults.push(format!("{name}: after a gated star the flags are photo menu {}, Review tile's menu {}", app.get_ctx_open(), app.get_sel_ctx_open()));
        }
        app.set_capture_armed(false);
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// A MENU ACTS ON THE PHOTO IT WAS OPENED ON, after the other menu was open on another (THE FAULT CLASS THE OWNER MET,
/// the point of step 1.6): the photo menu opened on photo 2 and dismissed, then the Review tile's menu opened on photo 5,
/// its Flag flags photo 5; and the other way round, the Review tile's menu on 5 then the photo menu on 2, its Flag
/// flags photo 2. Each menu opened through its real site.
///
/// FALSIFIER (run red first, `cl16c-red`): the door keeps the first menu's facts when another opens
/// (`photo_menu::open` writes its state only while it holds none).
#[test]
fn a_menu_acts_on_the_photo_it_was_opened_on_after_the_other_menu() {
    let (app, folder, log) = rig();
    let mut faults = Vec::new();
    for (name, first, then, review, photo) in [
        ("the photo menu on 2, then the Review tile's menu on 5", Site::Film(2), Site::ReviewTile(5), true, 5),
        ("the Review tile's menu on 5, then the photo menu on 2", Site::ReviewTile(5), Site::Film(2), false, 2),
    ] {
        start(&app, &folder);
        app.set_sel_row_count(1);
        open_at(&app, &folder, first);
        app.set_ctx_open(false); // dismissed (a press outside, Escape)
        app.set_sel_ctx_open(false);
        app.set_sel_open(false); // the Review panel the first open showed would cover the filmstrip
        flush();
        open_at(&app, &folder, then);
        log.borrow_mut().clear();
        item(&app, review, "Flag").mock_single_click(PointerEventButton::Left);
        flush();
        let calls = std::mem::take(&mut *log.borrow_mut());
        if !calls.iter().any(|c| c.starts_with(&format!("sel-toggle-flag({photo},"))) {
            faults.push(format!("{name}: Flag called {calls:?}, not on photo {photo}"));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

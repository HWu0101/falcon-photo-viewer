//! THE FOLDER ROW'S ARROWS, ITS MENUS AND THE LIST BEHIND ITS "…" (brief
//! `BRIEF-ROWMENU-the-folder-rows-menu-and-dots.md`, 29 November 2026; and
//! `BRIEF-CRUMB24-the-title-bars-folder-row-the-arrow-after-every-level.md`, 1 December 2026: the "›" after every
//! folder's name is that folder's arrow; every folder's menu holds the action rows since 2 December 2026). The "…" opens the
//! list of the folders that left the row, nearest first, the drive at the bottom. Rig tests (no window, no GPU), a
//! child module of `title_bar_ways_tests.rs`, on its helpers. What a person SEES (the glass, the inks) is the look
//! lane's and the sheet's; here: the places, the widths, the presses, the rows and their order. The arrows' own rows:
//! `title_row_arrows_tests.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::items::PointerEventButton;
use slint::{ComponentHandle, Model};

use super::{click, coast, coast_here, flush, glass_app, hover, items, listen, right_click, row, set_band, R, COAST_WALK, PICTURES};
use crate::test_rig::{find, frame, rect};
use crate::title_row::{self, Crumb, Item};
use crate::ui;

fn c(t: &str, p: &str, f: bool) -> Crumb {
    Crumb { text: t.into(), path: p.into(), file: f }
}

/// Eight levels and a file: D: › Photos › Archive › 2026 › Lake › Canon › Card 2 › 100CANON › IMG_1017.JPG.
fn deep() -> Vec<Crumb> {
    let names = ["Photos", "Archive", "2026", "Lake", "Canon", "Card 2", "100CANON"];
    let mut out = vec![c("D:", "D:\\", false)];
    let mut path = String::from("D:");
    for n in names {
        path = format!("{path}\\{n}");
        out.push(c(n, &path, false));
    }
    out.push(c("IMG_1017.JPG", &format!("{path}\\IMG_1017.JPG"), true));
    out
}

/// The shown parts of the row's items of one id (the hidden measuring row's lie at the bar's top with no height of
/// their item: above y 1), left to right.
pub(super) fn parts(app: &ui::MainWindow, id: &str) -> Vec<R> {
    let mut v: Vec<R> = E::find_by_element_id(app, id).map(|e| rect(&e)).filter(|r| r.1 > 1.0 && r.3 > 0.0).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v
}

/// The centre of the arrow's part after the name of the row's item `k`: it begins 4 px after the name and is 16 px
/// wide (`TbRow`).
pub(super) fn arrow_pt(app: &ui::MainWindow, k: usize) -> (f32, f32) {
    let t = parts(app, "TbRowItem::txt")[k];
    (t.0 + t.2 + 4.0 + 8.0, t.1 + t.3 / 2.0)
}

/// The place in the row of the open folder's parent (its menu: the folders beside the open folder, then the action
/// rows); the open folder itself where its parent is not in the row.
fn rows_menu_at(app: &ui::MainWindow) -> usize {
    // the open folder's parent (its menu: the folders beside the open folder), or the open folder where it is first
    let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
    let a = shown.iter().position(|i| i.active).expect("the open folder in the row");
    if a > 0 && shown[a - 1].kind == 0 { a - 1 } else { a }
}

/// A narrow window whose title bar still shows the open folder with its arrow beside the photo's name. Before the row
/// would give up a name the three numbers leave the bar and the row takes their room (at the owner's smallest window,
/// 960 px: `title_bar_ways_tests::at_the_smallest_window_the_numbers_leave_and_the_path_keeps_its_folders`); only in a
/// bar too narrow even then does the open folder leave the row (`title_row::narrowest`).
const WIDE: f32 = 1100.0;

pub(super) fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

pub(super) fn panel(app: &ui::MainWindow, menu: &str) -> R {
    frame(app);
    flush();
    let v = find(app, &format!("MainWindow::{menu} / MenuPanel::panel"));
    assert_eq!(v.len(), 1, "{menu}: its panel is mounted");
    rect(&v[0])
}

/// THE "›" AFTER EVERY FOLDER, AND THE ROW'S WIDTH AS RUST COUNTS IT IS THE WIDTH DRAWN, both ways, the photo view and
/// the Library. A "›" stands after every folder (whatever it holds), in a box 16 px wide that begins 4 px after the
/// name; the next name stands 25 px after a name's end; nothing stands after the file's name; in the Library on
/// "Pictures", the row's last folder below it ("Coast walk", with no name after it) has its "›" too, at once, with no
/// room after it for a next name. The row the window draws (its items' widths and the two ends) is exactly
/// `title_row::width_of` of the row Rust decided.
///
/// FALSIFIERS: `w += gaps.name_after + gaps.arrow;` → `w += gaps.arrow;` in `title_row::width_of` (seen red: the
/// drawn row is wider than Rust's); `out property <length> arrow-x: root.name-end;` in `TbRowItem` (toolbar.slint): the
/// "›" stands at the name's end.
#[test]
fn a_mark_stands_after_every_folder_and_rust_counts_its_room() {
    for way in [1, 2] {
        for library in [false, true] {
            let app = glass_app(way);
            app.set_library_view(library);
            let lib = library.then(|| std::path::Path::new(PICTURES));
            row(&app, &coast_here(), lib);
            let what = format!("way {way}, library {library}");
            let it = items(&app);
            let txt = parts(&app, "TbRowItem::txt");
            assert_eq!(txt.len(), it.len(), "{what}: a name an item");
            assert_eq!(it.len(), if library { 3 } else { 4 }, "{what}: the file's name only in the photo view");
            let arrows = parts(&app, "TbRowItem::arrow");
            assert_eq!(arrows.len(), 3, "{what}: a \"›\" after the drive, after \"Pictures\" and after \"Coast walk\" ({arrows:?})");
            assert_eq!(app.get_tb_row().iter().filter(|i| i.arrow).count(), arrows.len(), "{what}: each an arrow");
            for k in 0..2 {
                assert!(near(arrows[k].0, txt[k].0 + txt[k].2 + 4.0) && near(arrows[k].2, 16.0), "{what}: its box begins 4 px after the name, 16 px wide ({:?}, {:?})", arrows[k], txt[k]);
                assert!(near(txt[k + 1].0, txt[k].0 + txt[k].2 + 25.0), "{what}: the next name 25 px after the name's end");
                assert!(near(it[k].0, txt[k].0), "{what}: the name at its item's left");
            }
            if !library {
                assert!(near(txt[3].0, txt[2].0 + txt[2].2 + 25.0), "{what}: the file's name 25 px after the open folder's");
                assert!(near(it[3].2, txt[3].2), "{what}: nothing stands after the file's name");
            } else {
                assert!(near(it[2].2, txt[2].2 + 20.0), "{what}: the row's last folder has its arrow's room, with no room before a next name");
            }
            assert!(near(arrows[2].0, txt[2].0 + txt[2].2 + 4.0), "{what}: the last folder's \"›\" 4 px after its name");
            // Rust's width of this row is the drawn one.
            let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
            let bold = app.global::<ui::TbRow>().get_active_weight();
            let widths: Vec<f32> = shown.iter().map(|i| if i.room > 0.0 { i.room } else { title_row::measure_at(&app, &i.text, if i.active { bold } else { 0 }) }).collect();
            let r: Vec<Item> = (0..shown.len()).map(Item::Name).collect();
            let rust = title_row::width_of(&r, &widths, shown.iter().position(|i| i.file), title_row::gaps(&app), title_row::measure(&app, "…"));
            let drawn = it.iter().map(|r| r.2).sum::<f32>() + title_row::ROW_ENDS;
            assert!(near(rust, drawn), "{what}: Rust counts {rust}, the window draws {drawn}");
        }
    }
}

pub(super) fn line(name: &str, path: &str, open: bool) -> ui::FolderLine {
    ui::FolderLine { name: name.into(), path: path.into(), open, readable: true, ..Default::default() }
}

fn beside() -> Vec<ui::FolderLine> {
    vec![line("Beach", "D:\\Pictures\\Beach", false), line("Coast walk", "D:\\Pictures\\Coast walk", true), line("Zoo", "D:\\Pictures\\Zoo", false)]
}

/// Opens the open folder's parent's menu (the folders beside the open folder, then the action rows; the open folder's
/// own where its parent is not in the row): a click on its folder's arrow.
/// The app's own wiring of "Show in library view" (`folder_opening::wire_front`) with the open folder "Coast walk": the
/// folders it asks to open the ordinary way.
fn library_wired(app: &ui::MainWindow) -> Rc<RefCell<Vec<String>>> {
    let memory = crate::folder_opening::FolderMemory::new(&crate::support::Settings::default(), "", 0);
    *memory.open_folder.borrow_mut() = Some(std::path::PathBuf::from(COAST_WALK));
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    crate::folder_opening::wire_front(app, &memory, {
        let o = opened.clone();
        Rc::new(move |p, _| o.borrow_mut().push(p.to_string_lossy().into_owned()))
    });
    opened
}

pub(super) fn open_menu(app: &ui::MainWindow) -> R {
    let p = arrow_pt(app, rows_menu_at(app));
    click(app, p.0, p.1);
    assert!(app.get_row_menu_open(), "the arrow opens its folder's menu");
    panel(app, "rowmenu")
}

/// The one row of the open menu `menu` (`rowmenu`, `rowlist`) whose words are `label`: a button inside that menu's
/// panel (the row's own text and the title bar's names carry the same words and are not buttons of the menu).
fn labelled(app: &ui::MainWindow, menu: &str, label: &str) -> E {
    let want = label.to_string();
    let v: Vec<E> = find(app, &format!("MainWindow::{menu} / MenuPanel::panel"))
        .iter()
        .flat_map(|p| {
            let want = want.clone();
            p.query_descendants()
                .match_accessible_role(i_slint_backend_testing::AccessibleRole::Button)
                .match_predicate(move |e| e.accessible_label().as_deref() == Some(want.as_str()))
                .find_all()
        })
        .collect();
    assert_eq!(v.len(), 1, "{menu}: one row \"{label}\"");
    v.into_iter().next().unwrap()
}

/// A FOLDER'S MENU HANGS UNDER ITS ARROW'S PART, INSIDE THE WINDOW, at the usual window, at [`WIDE`] px and at that width and the smallest
/// window's height (half of a 1080p screen down), both ways: its left edge is the arrow's part's (4 px after the
/// folder's name), kept 8 px inside the window's right edge where that would pass it; its top 3 px under the title bar, as the
/// Sort menu's; 280 px wide; its bottom inside the window.
///
/// FALSIFIERS: `root.row-menu-x = x * 1px + 40px;` in the window's `row-menu` handler (seen red: 40 px off the part);
/// the dropdown's height not capped in `MenuPanel` (`min(root.full-height, root.height - root.dropdown-y)` →
/// `root.full-height`) with a long list: the panel passes the window's bottom.
#[test]
fn a_folders_menu_hangs_under_its_arrows_part_inside_the_window() {
    for way in [1, 2] {
        for (w, h) in [(1440.0, 900.0), (WIDE, 1080.0), (WIDE, 540.0)] {
            let app = glass_app(way);
            app.window().set_size(slint::LogicalSize::new(w, h));
            hover(&app, 100.0, 300.0);
            row(&app, &coast(), None);
            // A long list: more folders than the smallest window is tall.
            let many: Vec<ui::FolderLine> = (0..30).map(|i| line(&format!("Folder {i:02}"), &format!("D:\\Pictures\\Folder {i:02}"), false)).collect();
            app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(many)));
            let t = parts(&app, "TbRowItem::txt")[rows_menu_at(&app)];
            let p = open_menu(&app);
            let what = format!("way {way}, {w} x {h}");
            assert!(near(p.2, 280.0), "{what}: 280 px wide ({p:?})");
            let want = (t.0 + t.2 + 4.0).min(w - 280.0 - 8.0).max(8.0);
            assert!(near(p.0, want), "{what}: under the arrow's part's left edge, inside the window ({p:?}; the name {t:?})");
            assert!(near(p.1, app.get_content_top() + 3.0), "{what}: 3 px under the title bar ({p:?})");
            assert!(p.1 + p.3 <= h + 0.01 && p.0 + p.2 <= w - 8.0 + 0.01, "{what}: inside the window ({p:?})");
            assert!(p.3 < 30.0 * 42.0, "{what}: the long list scrolls inside the panel ({p:?})");
        }
    }
}

#[test]
fn cloud_folder_click_opens_the_title_menu_row() {
    let app = glass_app(1);
    let log = listen(&app);
    row(&app, &coast_here(), None);
    // row_menu::line gives a cloud directory its name without a cover or a count.
    let mut rows = beside();
    rows[0].readable = false;
    let target = rows[0].path.to_string();
    app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    open_menu(&app);
    labelled(&app, "rowmenu", "Beach").mock_single_click(PointerEventButton::Left);
    flush();
    assert_eq!(*log.borrow(), vec![(0, target)]);
}

/// THE MENU OF THE OPEN FOLDER'S PARENT: ITS ROWS, THEIR ORDER AND THEIR CLICKS, both ways. The folders beside the open folder in the order
/// given, a separator, then "Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view" and "Show in library view".
/// "Folders panel" opens the Folders panel (stage 6) and closes the menu ("Copy path": `title_row_copy_path_tests.rs`). The pin row is not available before Rust knows whether
/// the folder is pinned: a click on it then does nothing and the menu stays (its two states: the next row).
/// "Show in library view" shows the Library and closes the menu; it is greyed in the Library
/// (it shows that folder already) and in a folder with no photo of its own. A
/// click on a folder's row opens that folder (`title-crumb` 0, its path) and closes the menu; on the open folder's own
/// row it only closes. With no folder beside it (a drive's root, or before the facts arrive): the action rows alone, no
/// separator. Escape, a press beside the menu and a change of the open folder close it.
///
/// FALSIFIERS (main_window.slint, `rowmenu`): `enabled: false` on "Folders panel", or drop
/// `root.folders-panel-open = true;` from its `footer-clicked` arm (each seen red: the panel stays closed); `enabled: true`
/// on "Pin this folder to start screen" (seen red: the row answers);
/// `root.title-crumb(1, line.path)` in the folder row's click: a click copies; `if (!(line.open && root.row-menu-parent))` → `if (true)`: the open folder's
/// row opens it again; drop `root.row-menu-open = false;` from `close-bar-menus`: another bar button leaves it open;
/// drop `a.set_row_menu_open(false);` from `escape_popups_then_ask` (main.rs): Escape leaves it open.
#[test]
fn the_rows_menu_lists_the_folders_beside_then_its_actions() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        // The names in the platform's own form: "Show in library view" asks whether its folder is absolute, and the
        // Library's row names its folder by its components.
        row(&app, &coast_here(), None);
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(beside())));
        let p = open_menu(&app);
        let mut rows: Vec<R> = find(&app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all()).map(|e| rect(&e)).collect();
        rows.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        assert_eq!(rows.len(), 3, "way {way}: three folders beside");
        let ys: Vec<f32> = ["Beach", "Coast walk", "Zoo", "Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"].iter().map(|l| rect(&labelled(&app, "rowmenu", l)).1).collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "way {way}: the folders in their order, then the six actions in theirs ({ys:?})");
        assert!(near(ys[1] - ys[0], 44.0), "way {way}: the folder rows are 44 px apart ({ys:?})");
        assert!(rows.iter().all(|r| near(r.0, p.0) && near(r.2, p.2)), "way {way}: a folder row is as wide as the menu");
        let seps = find(&app, "MainWindow::rowmenu / MenuSep::sepline");
        assert_eq!(seps.len(), 1, "way {way}: one separator");
        let sy = rect(&seps[0]).1;
        assert!(ys[2] < sy && sy < ys[3], "way {way}: between the folders and the actions");
        let l = "Pin this folder to start screen";
        assert_eq!(labelled(&app, "rowmenu", l).accessible_enabled(), Some(false), "way {way}: \"{l}\" is not available before Rust knows");
        labelled(&app, "rowmenu", l).mock_single_click(PointerEventButton::Left);
        flush();
        assert!(app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: a click on \"{l}\" does nothing");
        // "Folders panel" opens the panel and closes the menu.
        assert_eq!(labelled(&app, "rowmenu", "Folders panel").accessible_enabled(), Some(true), "way {way}: \"Folders panel\" is live");
        labelled(&app, "rowmenu", "Folders panel").mock_single_click(PointerEventButton::Left);
        flush();
        assert!(app.get_folders_panel_open() && !app.get_row_menu_open(), "way {way}: it opens the Folders panel and closes the menu");
        assert!(log.borrow().is_empty(), "way {way}: and opens no folder");
        app.set_folders_panel_open(false);
        // "Show in library view" (the app's own wiring): the Library on the menu's folder ("Pictures", a folder above
        // the open one: nothing opened, `roll_open::show_above`); greyed where it cannot happen
        // (`title_row_action_rows_tests.rs`, every level).
        let opened = library_wired(&app);
        open_menu(&app);
        assert_eq!(labelled(&app, "rowmenu", "Show in library view").accessible_enabled(), Some(true), "way {way}: the photo view of a folder with photos");
        labelled(&app, "rowmenu", "Show in library view").mock_single_click(PointerEventButton::Left);
        flush();
        assert!(app.get_library_view() && !app.get_row_menu_open(), "way {way}: it shows the Library and closes the menu");
        assert!(opened.borrow().is_empty() && crate::roll_open::above_live(), "way {way}: on the menu's folder, nothing opened");
        // Greyed where it cannot happen: the menu of the folder the Library shows.
        row(&app, &coast_here(), Some(std::path::Path::new(COAST_WALK)));
        let p = arrow_pt(&app, 2);
        click(&app, p.0, p.1);
        assert_eq!(labelled(&app, "rowmenu", "Show in library view").accessible_enabled(), Some(false), "way {way}: the Library shows that folder already");
        app.set_row_menu_open(false);
        app.set_library_view(false);
        row(&app, &coast_here(), None);
        // The open folder with no photo of its own: its own menu.
        app.set_count_all(0);
        click(&app, p.0, p.1);
        frame(&app);
        flush();
        assert_eq!(labelled(&app, "rowmenu", "Show in library view").accessible_enabled(), Some(false), "way {way}: a folder with no photo of its own");
        app.set_count_all(40);
        app.set_row_menu_open(false);
        flush();
        // A folder's row opens it; the open folder's own row only closes.
        hover(&app, 100.0, 300.0);
        row(&app, &coast_here(), None);
        open_menu(&app);
        labelled(&app, "rowmenu", "Zoo").mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(*log.borrow(), vec![(0, "D:\\Pictures\\Zoo".to_string())], "way {way}: a click on a folder's row opens that folder");
        assert!(!app.get_row_menu_open(), "way {way}: and closes the menu");
        log.borrow_mut().clear();
        open_menu(&app);
        labelled(&app, "rowmenu", "Coast walk").mock_single_click(PointerEventButton::Left);
        flush();
        assert!(log.borrow().is_empty() && !app.get_row_menu_open(), "way {way}: the open folder's own row only closes the menu");
        // No folder beside: the actions alone.
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(Vec::<ui::FolderLine>::new())));
        open_menu(&app);
        assert_eq!(find(&app, "MainWindow::rowmenu / MenuSep::sepline").len(), 0, "way {way}: no folders, no separator");
        labelled(&app, "rowmenu", "Show in library view");
        // What closes it: Escape, a press beside it, another button of the bar, another open folder.
        assert!(crate::escape_popups_then_ask(&app) && !app.get_row_menu_open(), "way {way}: Escape closes it and is spent");
        let p = open_menu(&app);
        click(&app, p.0 - 60.0, p.1 + 200.0);
        assert!(!app.get_row_menu_open(), "way {way}: a press beside it closes it");
        open_menu(&app);
        app.invoke_toolbar_action("sort".into(), 500.0, 44.0);
        assert!(!app.get_row_menu_open() && app.get_sort_open(), "way {way}: the Sort menu takes its place");
        app.set_sort_open(false);
        open_menu(&app);
        let mut other = coast_here();
        other[2] = c("Zoo", "D:\\Pictures\\Zoo", false);
        other[3] = c("IMG_2001.JPG", "D:\\Pictures\\Zoo\\IMG_2001.JPG", true);
        title_row::set_crumbs(&app, &other);
        assert!(!app.get_row_menu_open(), "way {way}: another open folder closes it");
        // Stepping to the next photo of the folder does not.
        open_menu(&app);
        other[3] = c("IMG_2002.JPG", "D:\\Pictures\\Zoo\\IMG_2002.JPG", true);
        title_row::set_crumbs(&app, &other);
        assert!(app.get_row_menu_open(), "way {way}: the next photo of the same folder leaves it open");
    }
}

/// THE PIN ROW'S TWO STATES (the owner, 15 November 2026, PIN2 A), both ways: while Rust has not said whether the menu's
/// folder is pinned the row is greyed; then "Pin this folder to start screen" (its pin icon in outline) pins that
/// folder (`pin-folder` with its path) and closes the menu; while the folder is pinned the row reads "Unpin this folder
/// from start screen" (its pin icon blue, its head filled) and unpins it (`unpin-folder`).
///
/// FALSIFIERS (main_window.slint, `rowmenu`, each seen red): `if (root.row-menu-pinned) { root.unpin-folder(…) } else
/// { root.pin-folder(…) }` → `root.pin-folder(root.row-menu-path);` (the pinned row pins again); the pin row's
/// `text:` without its `root.row-menu-pinned ?` arm (the pinned row still says "Pin").
#[test]
fn the_pin_row_pins_or_unpins_the_menus_folder() {
    for way in [1, 2] {
        let app = glass_app(way);
        row(&app, &coast(), None);
        let calls: Rc<RefCell<Vec<(&str, String)>>> = Rc::default();
        app.on_pin_folder({ let c = calls.clone(); move |p| c.borrow_mut().push(("pin", p.to_string())) });
        app.on_unpin_folder({ let c = calls.clone(); move |p| c.borrow_mut().push(("unpin", p.to_string())) });
        let folder = "D:\\Pictures";
        open_menu(&app);
        assert_eq!(app.get_row_menu_path().as_str(), folder, "way {way}: the menu of the open folder's parent");
        assert_eq!(labelled(&app, "rowmenu", "Pin this folder to start screen").accessible_enabled(), Some(false), "way {way}: greyed until it is known");
        labelled(&app, "rowmenu", "Pin this folder to start screen").mock_single_click(PointerEventButton::Left);
        flush();
        assert!(calls.borrow().is_empty() && app.get_row_menu_open(), "way {way}: a click on it does nothing then");
        app.set_row_menu_pin_known(true);
        app.set_row_menu_pinned(false);
        flush();
        let pin = labelled(&app, "rowmenu", "Pin this folder to start screen");
        assert_eq!(pin.accessible_enabled(), Some(true), "way {way}: available once known");
        pin.mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(*calls.borrow(), vec![("pin", folder.to_string())], "way {way}: it pins the menu's folder");
        assert!(!app.get_row_menu_open(), "way {way}: and closes the menu");
        calls.borrow_mut().clear();
        app.set_row_menu_pinned(true);
        open_menu(&app);
        // Opening the menu asks Rust again (`refresh-row-menu-pin`); its answer.
        app.set_row_menu_pin_known(true);
        flush();
        let unpin = labelled(&app, "rowmenu", "Unpin this folder from start screen");
        assert_eq!(unpin.accessible_enabled(), Some(true), "way {way}: the pinned folder's row");
        unpin.mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(*calls.borrow(), vec![("unpin", folder.to_string())], "way {way}: it unpins the menu's folder");
        assert!(!app.get_row_menu_open(), "way {way}: and closes the menu");
    }
}

/// Thirty folders beside each other, the one at `open_at` the open folder (none below 0), in a window [`WIDE`] x 540 (the
/// smallest window's height): the row's menu opened on them. What comes back: the panel, the folder rows in the list's view by
/// their place (the rig finds no row scrolled out of the list's view), the fixed footer's separator and the six
/// action rows.
fn long_menu(app: &ui::MainWindow, open_at: i32) -> (R, std::collections::BTreeMap<usize, R>, R, Vec<R>) {
    app.set_row_menu_open(false);
    flush();
    let many: Vec<ui::FolderLine> = (0..30).map(|i| line(&format!("Folder {i:02}"), &format!("D:\\Pictures\\Folder {i:02}"), i == open_at)).collect();
    app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(many)));
    app.set_row_menu_open_at(open_at);
    let p = open_menu(app);
    let inside = |name: &str| -> Vec<R> {
        let mut v: Vec<R> = find(app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name(name).find_all()).map(|e| rect(&e)).collect();
        v.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        v
    };
    let rows = long_rows(app);
    let sep = inside("MenuSep");
    assert_eq!(sep.len(), 1, "one separator");
    let actions = ["Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"].iter().map(|l| rect(&labelled(app, "rowmenu", l))).collect();
    (p, rows, sep[0], actions)
}

/// THE ACTION ROWS STAY FIXED AT THE MENU'S BOTTOM WHILE THE FOLDERS SCROLL ABOVE THEM (the owner, 29 November 2026,
/// asked what a list of 82 folders does: "q1 d"), at the smallest window's height ([`WIDE`] x 540) with thirty folders. Wherever the list
/// stands (opened at its first folder, its middle or its last), the separator and the six action rows are at the
/// same place, inside the panel and the window, the last row one menu gap above the panel's bottom; and the list ends
/// at the separator: opened on the last folder, that folder's row ends above the separator, never under the action
/// rows.
///
/// FALSIFIER (menu_panel.slint, seen red): the scroll body's `height: parent.height - root.foot-height;` →
/// `height: parent.height;`: the last folder's row lies under the action rows.
#[test]
fn the_action_rows_stay_fixed_at_the_menus_bottom_while_the_folders_scroll() {
    let app = glass_app(1);
    app.window().set_size(slint::LogicalSize::new(WIDE, 540.0));
    hover(&app, 100.0, 300.0);
    row(&app, &coast(), None);
    let (p0, _, sep0, act0) = long_menu(&app, 0);
    assert!(near(p0.1 + p0.3, 540.0), "the long menu reaches the window's bottom ({p0:?})");
    assert!(sep0.1 > p0.1 && act0.windows(2).all(|w| w[0].1 < w[1].1) && sep0.1 + sep0.3 <= act0[0].1, "the separator, then the six action rows ({sep0:?}, {act0:?})");
    let last = *act0.last().unwrap();
    assert!(last.1 + last.3 < p0.1 + p0.3 && p0.1 + p0.3 - (last.1 + last.3) <= 6.0, "the last action row ends one menu gap above the panel's bottom ({last:?}, {p0:?})");
    for at in [15, 29] {
        let (p, rows, sep, act) = long_menu(&app, at);
        assert_eq!((p, sep, act), (p0, sep0, act0.clone()), "opened at folder {at}: the panel, the separator and the action rows stand where they stood");
        let open = *rows.get(&(at as usize)).unwrap_or_else(|| panic!("opened at folder {at}: its row is in the list's view ({:?})", rows.keys()));
        assert!(open.1 >= p.1 && open.1 + open.3 <= sep.1 + 0.01, "opened at folder {at}: its row is whole between the panel's top and the separator ({open:?}, {p:?}, {sep:?})");
    }
}

/// THE MENU OPENS WITH THE OPEN FOLDER'S ROW IN VIEW (the same pick, "q1 d"), with no animation: in the frame it
/// opens, the open folder's row is centred in the list's room (between the panel's top and the fixed footer) where the
/// list is long enough on both sides; the first folder's row stands at the list's top and the last folder's at its
/// end; with no open folder among the rows the list is at its top. When the open folder's place changes while the menu
/// is open (the rows arrived), the list moves to it.
///
/// FALSIFIER (menu_panel.slint, seen red): drop the scroll body's `viewport-y:` binding: the menu opens at its top.
#[test]
fn the_rows_menu_opens_with_the_open_folders_row_in_view() {
    let app = glass_app(1);
    app.window().set_size(slint::LogicalSize::new(WIDE, 540.0));
    hover(&app, 100.0, 300.0);
    row(&app, &coast(), None);
    let (p, rows, sep, _) = long_menu(&app, -1);
    let top = rows[&0].1;
    assert!(top > p.1 && top - p.1 <= 6.0, "no open folder among the rows: the list at its top ({:?}, {p:?})", rows[&0]);
    let (_, rows, _, _) = long_menu(&app, 0);
    assert!(near(rows[&0].1, top), "the first folder open: the list at its top");
    let (_, rows, _, _) = long_menu(&app, 15);
    let (mid, room) = (rows[&15].1 + rows[&15].3 / 2.0, (p.1 + sep.1) / 2.0);
    assert!((mid - room).abs() < 0.6, "the sixteenth folder open: its row is centred in the list's room ({mid}, {room})");
    let (_, rows, _, _) = long_menu(&app, 29);
    let end = rows[&29].1 + rows[&29].3;
    assert!(end <= sep.1 + 0.01 && sep.1 - end <= 6.0, "the last folder open: its row at the list's end ({:?}, {sep:?})", rows[&29]);
    // The open folder's place becomes known while the menu is open.
    let (_, rows, _, _) = long_menu(&app, -1);
    assert!(near(rows[&0].1, top));
    app.set_row_menu_open_at(15);
    frame(&app);
    flush();
    let moved = long_rows(&app);
    let m = *moved.get(&15).unwrap_or_else(|| panic!("the sixteenth folder's row is in view ({:?})", moved.keys()));
    assert!((m.1 + m.3 / 2.0 - room).abs() < 0.6, "the list moves to the open folder's row when its place arrives ({m:?})");
}

/// The folder rows of the long menu that are in the list's view, by their place among the thirty.
fn long_rows(app: &ui::MainWindow) -> std::collections::BTreeMap<usize, R> {
    find(app, "MainWindow::rowmenu / MenuPanel::panel")
        .iter()
        .flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all())
        .filter_map(|e| Some((e.accessible_label()?.strip_prefix("Folder ")?.parse().ok()?, rect(&e))))
        .collect()
}

/// The "…" items of the row as shown: (place in the row, the "…" text's rectangle).
fn dots(app: &ui::MainWindow) -> Vec<(usize, R)> {
    let txt = parts(app, "TbRowItem::txt");
    app.get_tb_row().iter().enumerate().filter(|(_, i)| i.kind == 1).map(|(k, _)| (k, txt[k])).collect()
}

fn list_rows(app: &ui::MainWindow) -> Vec<(String, String)> {
    app.get_row_list_rows().iter().map(|c| (c.text.to_string(), c.path.to_string())).collect()
}

/// THE "…" AND ITS LIST (the owner, 15 November 2026: "the ... next to the highest layer of folder visible ... so the
/// user can still access the higher level folders"; 27 November: "(b) pressed · nearest first"), both ways, a [`WIDE`] px
/// window and a path of eight levels. The "…" has its own hit zone: the pointer on it lays a wash of its width and
/// 6 px each side, with no tooltip; a click opens the list of the folders that left, the NEAREST FIRST and the drive at
/// the bottom, each row a folder icon's row with its name; the list hangs under the wash, inside the window; the wash
/// stays while it is open; a second click closes it. A left click on a row opens that folder, a right click copies the
/// path up to it, and each closes the list. A right click on the "…" does nothing. A change of the row's folders closes
/// the list.
///
/// FALSIFIERS: drop `.rev()` from `title_row::gone` (seen red: the drive first); `it.kind == 0 &&` back in the row
/// mount's `hot:` (toolbar.slint): the "…" has no wash and its click copies the path; `root.title-crumb(0, c.path)` in
/// the row's `right-clicked` (main_window.slint, `rowlist`): a right click opens.
#[test]
fn the_dots_open_the_list_of_the_folders_that_left_nearest_first() {
    for way in [1, 2] {
        let app = glass_app(way);
        title_row::wire(&app);
        app.window().set_size(slint::LogicalSize::new(WIDE, 800.0));
        hover(&app, 100.0, 300.0);
        let log = listen(&app);
        row(&app, &deep(), None);
        let d = dots(&app);
        assert_eq!(d.len(), 1, "way {way}: one \"…\", before the highest name shown ({:?})", app.get_tb_row().iter().map(|i| i.text.to_string()).collect::<Vec<_>>());
        let (at, t) = d[0];
        assert_eq!(at, 0, "way {way}: it stands first");
        let first_shown = app.get_tb_row().row_data(1).unwrap().path.to_string();
        let mut left: Vec<(String, String)> = deep().iter().take_while(|c| c.path != first_shown).map(|c| (c.text.clone(), c.path.clone())).collect();
        left.reverse();
        assert!(left.len() >= 2 && left.last().unwrap().0 == "D:", "way {way}: at least the drive and a folder left ({left:?})");
        let pt = (t.0 + t.2 / 2.0, t.1 + t.3 / 2.0);
        hover(&app, pt.0, pt.1);
        let w = parts(&app, "TbRowItem::namehover");
        assert!(w.len() == 1 && near(w[0].0, t.0 - 6.0) && near(w[0].2, t.2 + 12.0), "way {way}: the \"…\"'s wash is its width and 6 px each side ({w:?}, {t:?})");
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "", "way {way}: the \"…\" has no tooltip");
        right_click(&app, pt.0, pt.1);
        assert!(log.borrow().is_empty() && !app.get_row_list_open(), "way {way}: a right click on the \"…\" does nothing ({:?})", log.borrow());
        click(&app, pt.0, pt.1);
        assert!(app.get_row_list_open() && app.get_row_list_at() == 0, "way {way}: a click opens its list");
        assert!(log.borrow().is_empty(), "way {way}: and copies nothing ({:?})", log.borrow());
        assert_eq!(list_rows(&app), left, "way {way}: the folders that left, nearest first, the drive at the bottom");
        let p = panel(&app, "rowlist");
        assert!(near(p.0, t.0 - 6.0) && near(p.1, app.get_content_top() + 3.0), "way {way}: the list hangs under the \"…\"'s wash ({p:?}, {t:?})");
        assert!(p.2 >= 200.0 - 0.01 && p.0 + p.2 <= WIDE - 8.0 + 0.01 && p.1 + p.3 <= 800.0, "way {way}: 200 px or its longest name, inside the window ({p:?})");
        let ys: Vec<f32> = left.iter().map(|(name, _)| rect(&labelled(&app, "rowlist", name)).1).collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "way {way}: drawn in that order ({ys:?})");
        hover(&app, 100.0, 20.0);
        assert_eq!(parts(&app, "TbRowItem::namehover").len(), 1, "way {way}: the wash stays while the list is open");
        click(&app, pt.0, pt.1);
        assert!(!app.get_row_list_open(), "way {way}: a second click closes it");
        // A row: left opens, right copies.
        let (name, path) = left[0].clone();
        click(&app, pt.0, pt.1);
        frame(&app);
        labelled(&app, "rowlist", &name).mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(*log.borrow(), vec![(4, path.clone())], "way {way}: a hidden ancestor acts like its visible name");
        assert!(!app.get_row_list_open(), "way {way}: and closes the list");
        log.borrow_mut().clear();
        click(&app, pt.0, pt.1);
        frame(&app);
        labelled(&app, "rowlist", "D:").mock_single_click(PointerEventButton::Right);
        flush();
        assert_eq!(*log.borrow(), vec![(1, "D:\\".to_string())], "way {way}: a right click on a row copies the path up to it");
        assert!(!app.get_row_list_open(), "way {way}: and closes the list");
        // The row's menu and the list never stand together; Escape and a change of the row's folders close the list.
        click(&app, pt.0, pt.1);
        open_menu(&app);
        assert!(!app.get_row_list_open(), "way {way}: the row's menu takes the list's place");
        click(&app, pt.0, pt.1);
        assert!(app.get_row_list_open() && !app.get_row_menu_open(), "way {way}: and the list the menu's");
        assert!(crate::escape_popups_then_ask(&app) && !app.get_row_list_open(), "way {way}: Escape closes the list");
        click(&app, pt.0, pt.1);
        set_band(&app, 1400.0);
        title_row::tick(&app, None, None);
        assert!(!app.get_row_list_open(), "way {way}: the names came back into the row: the list closes");
    }
}

/// WHERE NAMES LEFT ON BOTH SIDES OF THE ACTIVE FOLDER, EACH "…" LISTS ITS OWN RUN (the Library on a folder high in the
/// path, the outlined photo's folder deep under it, a narrow bar), nearest first: the first "…" the folders above the
/// active one down to the drive, the second the folders between the active one and the last name, the deepest first.
/// And `title_row::gone` alone: a place that is no "…" lists nothing.
///
/// FALSIFIER: `map_or(0, |i| i + 1)` → `map_or(0, |_| 0)` in `title_row::gone` (seen red: the second "…" lists the
/// first one's folders too).
#[test]
fn each_of_two_dots_lists_its_own_run() {
    let app = glass_app(1);
    title_row::wire(&app);
    app.set_library_view(true);
    // Long names under the active folder, so the two "…" stand in a bar still wide enough to show the row. In the
    // platform's own form (the Library's row names its folder by its components): Windows from the drive "D:\", the Mac
    // from "/D".
    let drive = if cfg!(windows) { "D:" } else { "D" };
    let mut list = vec![if cfg!(windows) { c("D:", "D:\\", false) } else { c("D", "/D", false) }];
    let mut path = String::from(if cfg!(windows) { "D:" } else { "/D" });
    for n in ["Photos", "Archive", "2026", "Lake country journeys", "Canon camera bodies", "Card number two", "100CANON"] {
        path = if cfg!(windows) { format!("{path}\\{n}") } else { format!("{path}/{n}") };
        list.push(c(n, &path, false));
    }
    // The widest bar at which only the active folder and the last name are left, a "…" on each side of the active one.
    let want = vec![(1, "…".to_string()), (0, "2026".to_string()), (1, "…".to_string()), (0, "100CANON".to_string())];
    let kinds = |app: &ui::MainWindow| -> Vec<(i32, String)> { app.get_tb_row().iter().map(|i| (i.kind, i.text.to_string())).collect() };
    for band in (300..=900).rev().step_by(20) {
        set_band(&app, band as f32);
        row(&app, &list, Some(std::path::Path::new(if cfg!(windows) { "D:\\Photos\\Archive\\2026" } else { "/D/Photos/Archive/2026" })));
        if kinds(&app) == want {
            break;
        }
    }
    assert_eq!(kinds(&app), want, "\"…\", the active folder, \"…\", the last name");
    let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
    let names = |at: usize| -> Vec<String> { title_row::gone(&shown, &list, at).into_iter().map(|c| c.text).collect() };
    assert_eq!(names(0), vec!["Archive", "Photos", drive], "the first \"…\": above the active folder, the drive at the bottom");
    assert_eq!(names(2), vec!["Card number two", "Canon camera bodies", "Lake country journeys"], "the second \"…\": between the active folder and the last name, nearest the last first");
    assert!(names(1).is_empty() && names(3).is_empty() && names(9).is_empty(), "a place that is no \"…\" lists nothing");
    // Through the window: each "…" opens its own list, and a click on the other moves the list there.
    let d = dots(&app);
    assert_eq!(d.len(), 2, "two \"…\" drawn");
    let pt = |k: usize| (d[k].1 .0 + d[k].1 .2 / 2.0, d[k].1 .1 + d[k].1 .3 / 2.0);
    click(&app, pt(1).0, pt(1).1);
    assert!(app.get_row_list_open() && app.get_row_list_at() == 2, "the second \"…\" opens its list");
    assert_eq!(list_rows(&app).into_iter().map(|r| r.0).collect::<Vec<_>>(), vec!["Card number two", "Canon camera bodies", "Lake country journeys"]);
    let second = panel(&app, "rowlist");
    click(&app, pt(0).0, pt(0).1);
    assert!(app.get_row_list_open() && app.get_row_list_at() == 0, "a click on the first \"…\" moves the list to it");
    assert_eq!(list_rows(&app).into_iter().map(|r| r.0).collect::<Vec<_>>(), vec!["Archive", "Photos", drive]);
    let first = panel(&app, "rowlist");
    assert!(first.0 < second.0, "each list hangs under its own \"…\" ({first:?}, {second:?})");
}

// The arrows' own rows (1 December 2026): a child here for this file's rig.
#[path = "title_row_arrows_tests.rs"]
mod arrows;

// "Copy path" in the folder menu (30 November 2026): a child here for this file's rig.
#[path = "title_row_copy_path_tests.rs"]
mod copy_path;

// The action rows in every folder menu (lag12, 2 December 2026): a child here for this file's rig.
#[path = "title_row_action_rows_tests.rs"]
mod action_rows;

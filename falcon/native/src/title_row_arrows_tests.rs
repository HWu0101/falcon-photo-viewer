//! THE ARROW AFTER EVERY FOLDER OF THE TITLE BAR'S FOLDER ROW (1 December 2026; brief
//! `BRIEF-CRUMB24-the-title-bars-folder-row-the-arrow-after-every-level.md`). The owner: "the dropdown arrow should no
//! longer only always stay on the active folder but show as a hover on every folder level and it only lights up the
//! dropdown part instead of the whole thing (which means now it visually distinguishes a click on the folder name and a
//! click on the dropdown arrow"; their pick: "build U2, but do note that the divider line don't need to be there so just
//! the 2 rectangular highlights (as one cannot hover over both at the same time) ... my guess is 16px instead of U2's
//! 20px". The action rows are in every folder's menu (the owner, 2 December 2026: "the menu items should ALWAYS stay
//! there no matter how long the folder list is"). Rig tests (no window, no GPU), a child module of
//! `title_row_menu_tests.rs` (its rig). The lists the service sends: `row_menu_levels_tests.rs`. What a person SEES (the
//! drawn "›" turning white, its turn, the glass) is the sheet's.

use std::path::Path;

use i_slint_core::items::PointerEventButton;
use slint::{ComponentHandle, Model};

use super::super::{click, coast, coast_here, flush, glass_app, hover, items, listen, press_slide_release, right_click, row, set_band, R, COAST_WALK, DRIVE, PICTURES};
use super::{arrow_pt, c, deep, line, near, panel, parts};
use crate::test_rig::find;
use crate::title_row;
use crate::ui;

/// The bright parts and the quiet parts the row shows now.
fn lit(app: &ui::MainWindow) -> (Vec<R>, Vec<R>) {
    (parts(app, "TbPart::bright"), parts(app, "TbPart::quiet"))
}

/// Whether the part `r` runs from `p.0`, `p.1` px wide.
fn is(r: R, p: (f32, f32)) -> bool {
    near(r.0, p.0) && near(r.2, p.1)
}

/// How many rows of the open folder menu carry the words `label`.
fn labelled_rows(app: &ui::MainWindow, label: &str) -> usize {
    let want = label.to_string();
    find(app, "MainWindow::rowmenu / MenuPanel::panel")
        .iter()
        .flat_map(|p| {
            let want = want.clone();
            p.query_descendants()
                .match_accessible_role(i_slint_backend_testing::AccessibleRole::Button)
                .match_predicate(move |e| e.accessible_label().as_deref() == Some(want.as_str()))
                .find_all()
        })
        .count()
}

fn folder_rows(app: &ui::MainWindow) -> usize {
    find(app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all()).count()
}

/// A FOLDER'S NAME AND ITS "›" ARE TWO BUTTONS WITH TWO HIGHLIGHTS, both ways. The pointer on a folder (its name or
/// its "›") lays two parts side by side, touching: the name's, from 6 px before the name to 4 px after it, and the
/// arrow's, the 16 px after that, of one height; the one under the pointer is the bright one, the other the quiet one.
/// The name's zone begins where the folder before ends its arrow's part (5 px before the name) and the arrow's zone is
/// its part, so the pointer is always on exactly one folder. NO NAME MOVES when the pointer comes. A click on the name
/// opens its photos and no menu (tooltip: its path and "Show all in photo view"); a click on the "›" opens that folder's menu and
/// no folder (no tooltip); while the menu is open the arrow's part stays bright and the name's quiet, wherever the
/// pointer is; a second click on the "›" closes it; a click on another folder's "›" moves the menu there. A right click
/// on the "›" does nothing; on the name it copies the path. A press on the name released on the "›" does nothing. The
/// open folder's own name does nothing on a click (it is open) and copies its path on a right click.
///
/// FALSIFIERS (toolbar.slint, each seen red): `bright: root.hot-part == 1 && !root.menu-open;` → `bright: true;` on
/// `namepart` (both parts bright with the pointer on the "›"); `preferred-width: root.name-w + root.tail +
/// (root.menu-open ? 4px : 0px);` in `TbRowItem` (the names after it move when its menu opens; a width that follows
/// the pointer, `root.lit`, Slint refuses to build: a binding loop through the row's layout);
/// `hudclip.tb-hot-kind = self.hot-part == 2 ? 4 : …` → `… == 2 ? 0 : …` (a click on the "›" opens the folder);
/// the `tb-hot-kind == 4` arm of `pathta.clicked` calling `root.crumb(0, hudclip.tb-hot-path)` too (the "›" opens the
/// menu AND the folder); `hudclip.tb-hot-kind == self.press-kind` → `true` in `press-same` (a press on the name
/// released 1 px
/// further on the "›" opens the menu).
#[test]
fn a_folders_name_and_its_arrow_are_two_buttons_with_two_highlights() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        let rest = items(&app);
        let txt = parts(&app, "TbRowItem::txt");
        let t = txt[1];
        let y = t.1 + t.3 / 2.0;
        let (name, arrow) = ((t.0 + t.2 / 2.0, y), arrow_pt(&app, 1));
        let (np, ap) = ((t.0 - 6.0, t.2 + 10.0), (t.0 + t.2 + 4.0, 16.0));
        assert_eq!(lit(&app), (vec![], vec![]), "way {way}: no highlight at rest");
        for (what, p, on_name) in [
            ("its name", name, true),
            ("5 px before its name", (t.0 - 4.5, y), true),
            ("the last px before its arrow's part", (ap.0 - 0.5, y), true),
            ("its arrow", arrow, false),
            ("the arrow's part's first px", (ap.0 + 0.5, y), false),
            ("the arrow's part's last px", (ap.0 + 15.5, y), false),
        ] {
            hover(&app, p.0, p.1);
            let (b, q) = lit(&app);
            assert_eq!((b.len(), q.len()), (1, 1), "way {way}, the pointer on {what}: one bright part and one quiet part ({b:?}, {q:?})");
            let (want_b, want_q) = if on_name { (np, ap) } else { (ap, np) };
            assert!(is(b[0], want_b) && is(q[0], want_q), "way {way}, the pointer on {what}: the part under it is the bright one ({b:?}, {q:?}; the name {t:?})");
            assert!(near(b[0].1, q[0].1) && near(b[0].3, q[0].3) && near(b[0].3, rest[1].3 - 4.0), "way {way}, {what}: of one height, 2 px inside the row's");
            assert_eq!(items(&app), rest, "way {way}, the pointer on {what}: no name moves");
        }
        // Right after the arrow's part the next folder begins (the open folder, which has its own "›").
        hover(&app, ap.0 + 16.5, y);
        let (b, q) = lit(&app);
        assert!(b.len() == 1 && q.len() == 1 && near(b[0].0, txt[2].0 - 6.0), "way {way}: 5 px before the next name is the next folder's ({b:?}, {q:?})");
        hover(&app, name.0, name.1);
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "D:\\Pictures\nShow all in photo view", "way {way}: the name's tooltip");
        hover(&app, arrow.0, arrow.1);
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "", "way {way}: the \"›\" has no tooltip");
        // The name opens the folder; the "›" opens the menu.
        click(&app, name.0, name.1);
        assert_eq!(*log.borrow(), vec![(4, "D:\\Pictures".to_string())], "way {way}: a click on the name opens that folder");
        assert!(!app.get_row_menu_open(), "way {way}: and no menu");
        log.borrow_mut().clear();
        click(&app, arrow.0, arrow.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == "D:\\Pictures", "way {way}: a click on the \"›\" opens that folder's menu");
        assert!(log.borrow().is_empty(), "way {way}: and no folder ({:?})", log.borrow());
        for (what, p) in [("elsewhere", (100.0, 20.0)), ("on its name", name)] {
            hover(&app, p.0, p.1);
            let (b, q) = lit(&app);
            assert!(b.len() == 1 && q.len() == 1 && is(b[0], ap) && is(q[0], np), "way {way}, the menu open, the pointer {what}: the arrow's part bright, the name's quiet ({b:?}, {q:?})");
            assert_eq!(items(&app), rest, "way {way}, the menu open, the pointer {what}: no name moves");
        }
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "", "way {way}: no tooltip of the row over the open menu");
        click(&app, arrow.0, arrow.1);
        assert!(!app.get_row_menu_open(), "way {way}: a second click on the \"›\" closes it");
        let drive = arrow_pt(&app, 0);
        click(&app, drive.0, drive.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == "D:\\" && !app.get_row_menu_parent(), "way {way}: the drive's \"›\" opens the drive's menu");
        click(&app, arrow.0, arrow.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == "D:\\Pictures" && app.get_row_menu_parent(), "way {way}: another folder's \"›\" moves the menu to that folder");
        click(&app, arrow.0, arrow.1);
        assert!(!app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: closed again; the arrows opened no folder ({:?})", log.borrow());
        right_click(&app, arrow.0, arrow.1);
        assert!(!app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: a right click on the \"›\" does nothing ({:?})", log.borrow());
        press_slide_release(&app, PointerEventButton::Left, name, arrow);
        assert!(!app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: a press on the name released on the \"›\" does nothing ({:?})", log.borrow());
        // The same 1 px apart, across the line between the two parts (no drag: the hand's slack is 4 px).
        press_slide_release(&app, PointerEventButton::Left, (ap.0 - 0.5, y), (ap.0 + 0.5, y));
        assert!(!app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: pressed on the name's last px, released on the arrow's first: nothing ({:?})", log.borrow());
        press_slide_release(&app, PointerEventButton::Left, (ap.0 + 0.5, y), (ap.0 - 0.5, y));
        assert!(!app.get_row_menu_open() && log.borrow().is_empty(), "way {way}: pressed on the arrow's first px, released on the name's last: nothing ({:?})", log.borrow());
        right_click(&app, name.0, name.1);
        assert_eq!(*log.borrow(), vec![(1, "D:\\Pictures".to_string())], "way {way}: a right click on the name copies the path up to it");
        // The open folder's own name.
        log.borrow_mut().clear();
        let a = (txt[2].0 + txt[2].2 / 2.0, y);
        hover(&app, a.0, a.1);
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "D:\\Pictures\\Coast walk", "way {way}: the open folder's tooltip is its path");
        click(&app, a.0, a.1);
        assert!(log.borrow().is_empty() && !app.get_row_menu_open(), "way {way}: a click on the open folder's name does nothing: it is open");
        right_click(&app, a.0, a.1);
        assert_eq!(*log.borrow(), vec![(1, "D:\\Pictures\\Coast walk".to_string())], "way {way}: a right click copies its path");
    }
}

/// THE OPEN FOLDER ALWAYS HAS ITS OWN ARROW, both ways (the owner, 2 December 2026, asked whether the folder being
/// viewed should always have its own arrow: "yes"). In "D: › Pictures › Coast walk › IMG", whatever the open folder
/// holds: its "›" is an arrow at once, of the same kind as the others: 16 px, 4 px after its name; the
/// pointer on it lays the arrow's part bright and the name's quiet, as on "Pictures"; it has no tooltip; a click opens
/// its menu (the open folder's own, not the parent's) and no folder, a second closes it; the pointer on its name lays
/// the name's part bright and the arrow's quiet. In the Library on it (no name after it) its arrow shows too.
///
/// FALSIFIER (title_row.rs, `item_model`): `arrow: !list[i].file` → `arrow: !list[i].file && list.get(i + 1).is_some_and(|n| !n.file)`
/// (the open folder's arrow waits for a folder after it, as before 2 December) → "each an arrow, the open folder's too".
#[test]
fn the_open_folder_always_has_its_own_arrow() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        let rest = items(&app);
        let txt = parts(&app, "TbRowItem::txt");
        let marks = parts(&app, "TbRowItem::arrow");
        assert_eq!(marks.len(), 3, "way {way}: a \"›\" after each of the three folders ({marks:?})");
        assert_eq!(app.get_tb_row().iter().map(|i| i.arrow).collect::<Vec<_>>(), [true, true, true, false], "way {way}: each an arrow, the open folder's too");
        assert!(is(marks[2], (txt[2].0 + txt[2].2 + 4.0, 16.0)), "way {way}: the open folder's in the arrow's place ({:?}, the name {:?})", marks[2], txt[2]);
        // The same states as the arrow of "Pictures".
        let states = |k: usize| {
            let p = arrow_pt(&app, k);
            hover(&app, p.0, p.1);
            let (b, q) = lit(&app);
            let tip = app.global::<ui::Tip>().get_text().to_string();
            let t = parts(&app, "TbRowItem::txt")[k];
            hover(&app, t.0 + 3.0, p.1);
            let (nb, nq) = lit(&app);
            (b.iter().map(|r| r.2).collect::<Vec<_>>(), q.iter().map(|r| r.0 - t.0).collect::<Vec<_>>(), tip, nb.len(), nq.iter().map(|r| r.2).collect::<Vec<_>>())
        };
        let (open, parent) = (states(2), states(1));
        assert_eq!((open.0.clone(), open.2.clone(), open.3, open.4.clone()), (vec![16.0], String::new(), 1, vec![16.0]), "way {way}: on its arrow, the arrow's part bright, no tooltip; on its name, the name's bright and the arrow's quiet ({open:?})");
        assert_eq!(open.0, parent.0, "way {way}: as on the arrow of \"Pictures\"");
        assert_eq!((open.3, open.4.clone()), (parent.3, parent.4.clone()), "way {way}: its name's states as those of \"Pictures\"");
        let p = arrow_pt(&app, 2);
        click(&app, p.0, p.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == "D:\\Pictures\\Coast walk" && !app.get_row_menu_parent(), "way {way}: a click opens the open folder's own menu");
        assert!(log.borrow().is_empty(), "way {way}: and no folder");
        click(&app, p.0, p.1);
        assert!(!app.get_row_menu_open(), "way {way}: a second click closes it");
        assert_eq!(items(&app), rest, "way {way}: no name moved");
        // The Library on the open folder: its arrow shows, no name after it. (Its folder in the platform's own form: the
        // Library's row names it by its components.)
        app.set_library_view(true);
        row(&app, &coast_here()[..3], Some(Path::new(COAST_WALK)));
        assert_eq!(app.get_tb_row().iter().map(|i| i.arrow).collect::<Vec<_>>(), [true, true, true], "way {way}, the Library on the open folder: its arrow too");
    }
}

/// THE LIBRARY'S LAST FOLDER HAS ITS ARROW AND ITS MENU, both ways (drift item 11, 2 December 2026: the owner decided
/// every folder in the row has its arrow; "group 2 fix all"). The Library on "Pictures" stands at a photo of "Coast
/// walk", a folder that holds no folders: the row runs "D: › Pictures › Coast walk ›", and the "›" after "Coast walk"
/// is there at once, of the same kind as the others (16 px, 4 px after its name, the same highlights: the arrow's part
/// bright and the name's quiet on it, the name's bright and the arrow's quiet on the name; no tooltip). A click on it
/// opens the menu of "Coast walk" (its own, not its parent's) and no folder: the six action rows alone, as the photo
/// view's open folder with no folders inside shows; a second click closes it.
///
/// FALSIFIER (title_row.rs, `item_model`): `arrow: !list[i].file` → `arrow: !list[i].file && list.get(i +
/// 1).is_some_and(|n| !n.file)` (the folder below the Library's own, with no folder after it, waits, as before) → "its
/// arrow at once".
#[test]
fn the_librarys_last_folder_has_its_arrow_and_its_menu() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        app.set_library_view(true);
        row(&app, &coast_here()[..3], Some(Path::new(PICTURES)));
        let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
        assert_eq!(shown.iter().map(|i| (i.text.to_string(), i.active)).collect::<Vec<_>>(), [(DRIVE.0.to_string(), false), ("Pictures".to_string(), true), ("Coast walk".to_string(), false)], "way {way}: the row runs to the photo's folder");
        assert_eq!(shown.iter().map(|i| i.arrow).collect::<Vec<_>>(), [true, true, true], "way {way}: \"Coast walk\" has its arrow at once");
        let txt = parts(&app, "TbRowItem::txt");
        let marks = parts(&app, "TbRowItem::arrow");
        assert_eq!(marks.len(), 3, "way {way}: three \"›\" drawn ({marks:?})");
        assert!(is(marks[2], (txt[2].0 + txt[2].2 + 4.0, 16.0)), "way {way}: in the arrow's place ({:?}, the name {:?})", marks[2], txt[2]);
        let p = arrow_pt(&app, 2);
        hover(&app, p.0, p.1);
        let (b, q) = lit(&app);
        assert_eq!((b.iter().map(|r| r.2).collect::<Vec<_>>(), q.len()), (vec![16.0], 1), "way {way}: on its arrow, the arrow's part bright and the name's quiet");
        assert_eq!(app.global::<ui::Tip>().get_text().to_string(), "", "way {way}: no tooltip on the arrow");
        hover(&app, txt[2].0 + 3.0, p.1);
        let (b, q) = lit(&app);
        assert_eq!((b.len(), q.iter().map(|r| r.2).collect::<Vec<_>>()), (1, vec![16.0]), "way {way}: on its name, the name's part bright and the arrow's quiet");
        click(&app, p.0, p.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == COAST_WALK && !app.get_row_menu_parent(), "way {way}: a click opens the menu of \"Coast walk\"");
        assert!(log.borrow().is_empty(), "way {way}: and no folder");
        flush();
        assert_eq!(folder_rows(&app), 0, "way {way}: no folder rows (it holds none)");
        for label in ["Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"] {
            assert_eq!(labelled_rows(&app, label), 1, "way {way}: the action row \"{label}\"");
        }
        click(&app, p.0, p.1);
        assert!(!app.get_row_menu_open(), "way {way}: a second click closes it");
    }
}

/// EVERY FOLDER'S MENU HOLDS THE ACTION ROWS, both ways (the owner, 2 December 2026: "the menu items should ALWAYS stay
/// there no matter how long the folder list is"). In "D: › Pictures › Coast walk › IMG" (the open folder "Coast
/// walk"): the "›" after the drive, after "Pictures" (the open folder's parent) and after the open
/// folder each open the list with the six action rows under a separator. In the parent's menu the marked row is the
/// open folder's own and a click on it only closes the menu; in another folder's menu a click on the marked row opens
/// that folder. With a drive's root open the drive's "›" shows whatever the drive holds, and so does the open folder's
/// at a bar so narrow that its parent left the row (every folder has its arrow).
#[test]
fn every_folders_menu_holds_the_action_rows() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        title_row::tick(&app, None, None);
        hover(&app, 100.0, 300.0);
        let shown: Vec<bool> = app.get_tb_row().iter().map(|i| i.arrow).collect();
        assert_eq!(shown, [true, true, true, false], "way {way}: every folder has its \"›\"");
        let actions = ["Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"];
        for (k, parent) in [(0, false), (1, true), (2, false)] {
            // The folders inside that folder, the next one in the path marked (as Rust writes them).
            let inside = match k {
                0 => vec![line("Pictures", "D:\\Pictures", true), line("Video", "D:\\Video", false)],
                1 => vec![line("Beach", "D:\\Pictures\\Beach", false), line("Coast walk", "D:\\Pictures\\Coast walk", true)],
                _ => vec![line("Card 1", "D:\\Pictures\\Coast walk\\Card 1", false), line("Card 2", "D:\\Pictures\\Coast walk\\Card 2", false)],
            };
            app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside.clone())));
            let p = arrow_pt(&app, k);
            click(&app, p.0, p.1);
            assert!(app.get_row_menu_open() && app.get_row_menu_parent() == parent, "way {way}: the menu of folder {k}");
            panel(&app, "rowmenu");
            assert_eq!(folder_rows(&app), 2, "way {way}, folder {k}: its two folders");
            let have: Vec<usize> = actions.iter().map(|l| labelled_rows(&app, l)).collect();
            let seps = find(&app, "MainWindow::rowmenu / MenuSep::sepline").len();
            assert_eq!((have, seps), (vec![1; 6], 1), "way {way}, folder {k}: the six action rows under one separator");
            // A click on the marked row.
            if let Some(marked) = inside.iter().find(|l| l.open) {
                super::labelled(&app, "rowmenu", &marked.name).mock_single_click(PointerEventButton::Left);
                flush();
                assert!(!app.get_row_menu_open(), "way {way}, folder {k}: a click on the marked row closes the menu");
                let want = if parent { vec![] } else { vec![(0, marked.path.to_string())] };
                assert_eq!(*log.borrow(), want, "way {way}, folder {k}: the open folder's own row only closes; another marked row opens its folder");
                log.borrow_mut().clear();
            } else {
                click(&app, p.0, p.1);
                assert!(!app.get_row_menu_open());
            }
        }
        // A drive's root is open: no parent in the row.
        let app = glass_app(way);
        row(&app, &[c("D:", "D:\\", false), c("IMG_1017.JPG", "D:\\IMG_1017.JPG", true)], None);
        let shown: Vec<bool> = app.get_tb_row().iter().map(|i| i.arrow).collect();
        assert_eq!(shown, [true, false], "way {way}, a drive's root open: its \"›\" shows at once");
        let p = arrow_pt(&app, 0);
        click(&app, p.0, p.1);
        panel(&app, "rowmenu");
        assert_eq!(actions.iter().map(|l| labelled_rows(&app, l)).collect::<Vec<_>>(), vec![1; 6], "way {way}, a drive's root open: the six action rows");
        // A narrow bar: the open folder's parent left the row.
        let app = glass_app(way);
        let mut found = false;
        for band in (200..=900).rev().step_by(20) {
            set_band(&app, band as f32);
            row(&app, &deep(), None);
            let r: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
            if r.len() == 3 && r[0].kind == 1 && r[1].active {
                assert!(r[1].arrow, "way {way}, the parent left the row: the open folder's \"›\" shows");
                found = true;
                break;
            }
        }
        assert!(found, "way {way}: a bar that shows \"…\", the open folder and the file's name");
    }
}

/// A NARROW BAR (a centre band of 760 px, a path of eight levels), both ways: the higher folders fold into "…" as before, counted
/// with the new spacing: the row Rust decided is exactly as wide as the row the window draws, it fits the room the bar
/// gives with its 4 px to spare, and one more name would not fit. The "…" keeps its own wash and has a plain "›" after
/// it, 4 px after it in a 16 px box, that takes no highlight and opens nothing.
///
/// FALSIFIERS: `w += gaps.next;` dropped from `title_row::width_of` (seen red: Rust keeps a name the window has no
/// room for: the drawn row is wider than Rust's); `(root.it.arrow || !root.level)` → `root.it.arrow` on `arrow`
/// (toolbar.slint): no "›" after the "…".
#[test]
fn a_narrow_bar_folds_the_higher_folders_with_the_new_spacing() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        set_band(&app, 760.0);
        row(&app, &deep(), None);
        let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
        assert!(shown.len() >= 4, "way {way}: at least a folder beside the open one is shown ({})", shown.len());
        assert!(shown[0].kind == 1 && shown.iter().filter(|i| i.kind == 1).count() == 1, "way {way}: one \"…\", first ({:?})", shown.iter().map(|i| i.text.to_string()).collect::<Vec<_>>());
        assert_eq!(shown.last().map(|i| i.text.as_str()), Some("IMG_1017.JPG"), "way {way}: the file's name stays");
        let list = deep();
        let place = |it: &ui::TbItem| list.iter().position(|c| c.path == it.path.as_str()).unwrap();
        let first = place(&shown[1]);
        assert!(first >= 2, "way {way}: at least the drive and a folder left");
        let bold = app.global::<ui::TbRow>().get_active_weight();
        let active = list.len() - 2;
        let widths: Vec<f32> = list.iter().enumerate().map(|(i, c)| title_row::measure_at(&app, &title_row::limit_name(&c.text), if i == active { bold } else { 0 })).collect();
        let (g, ell, avail) = (title_row::gaps(&app), title_row::measure(&app, "…"), app.global::<ui::TbRow>().get_avail());
        let row_from = |from: usize| -> Vec<title_row::Item> { std::iter::once(title_row::Item::Ell).chain((from..list.len()).map(title_row::Item::Name)).collect() };
        let file = Some(list.len() - 1);
        let rust = title_row::width_of(&row_from(first), &widths, file, g, ell);
        let it = items(&app);
        let drawn = it.iter().map(|r| r.2).sum::<f32>() + title_row::ROW_ENDS;
        // the file's name is drawn in its pattern's room, at least its own width
        assert!(drawn >= rust - 0.02 && drawn + title_row::SLACK <= avail + 0.02, "way {way}: the drawn row ({drawn}) is Rust's ({rust}) or the file's pattern wider, within the bar's room ({avail})");
        assert!(title_row::width_of(&row_from(first - 1), &widths, file, g, ell) + title_row::SLACK > avail, "way {way}: one more name would not fit");
        // The "…": its own wash, a plain "›" after it.
        let txt = parts(&app, "TbRowItem::txt");
        let arrows = parts(&app, "TbRowItem::arrow");
        assert!(near(arrows[0].0, txt[0].0 + txt[0].2 + 4.0) && near(arrows[0].2, 16.0), "way {way}: a \"›\" after the \"…\" ({:?}, {:?})", arrows[0], txt[0]);
        assert!(near(txt[1].0, txt[0].0 + txt[0].2 + 25.0), "way {way}: the next name 25 px after the \"…\"");
        let p = arrow_pt(&app, 0);
        hover(&app, p.0, p.1);
        assert_eq!((lit(&app), parts(&app, "TbRowItem::namehover").len()), ((vec![], vec![]), 0), "way {way}: the \"›\" after the \"…\" takes no highlight");
        click(&app, p.0, p.1);
        assert!(!app.get_row_menu_open() && !app.get_row_list_open() && log.borrow().iter().all(|(k, _)| *k == 9), "way {way}: and opens nothing ({:?})", log.borrow());
    }
}

/// A FOLDER'S MENU CLOSES WHEN THE ROW REFOLDS AWAY FROM ITS ARROW, both ways (Codex review 110, 2), as a click beside
/// it closes it. A higher folder's menu stays open while the bar narrows and its arrow stays, and closes when its
/// folder folds into "…". The open folder's own menu stays open while the bar narrows until its parent leaves the row
/// and widens again (its arrow stays; every menu holds the action rows, so none moves), and opened at the narrow bar it
/// stays as the bar widens (its arrow shows at every width).
///
/// FALSIFIER (title_row.rs, seen red): the menu's check in `decide` back to "the menu's folder is a name of the
/// path" (`list.iter().any(|c| !c.file && c.path.as_str() == at.as_str())`).
#[test]
fn a_folders_menu_closes_when_the_row_refolds_away_from_its_arrow() {
    for way in [1, 2] {
        let app = glass_app(way);
        let list = deep();
        let at = |band: f32| -> Vec<ui::TbItem> {
            set_band(&app, band);
            row(&app, &list, None);
            app.get_tb_row().iter().collect()
        };
        let active_at = |r: &[ui::TbItem]| r.iter().position(|i| i.active).expect("the open folder in the row");
        let wide = 2400.0;
        let narrow = (200..=900).rev().step_by(20).map(|b| b as f32).find(|&b| {
            let r = at(b);
            r.len() == 3 && r[0].kind == 1 && r[1].active
        });
        let narrow = narrow.unwrap_or_else(|| panic!("way {way}: a bar that shows \"…\", the open folder and the file's name"));
        // A higher folder's menu while the bar narrows.
        let r = at(wide);
        assert!(r[1].arrow, "way {way}: \"{}\" has its arrow", r[1].text);
        let path = r[1].path.clone();
        let p = arrow_pt(&app, 1);
        click(&app, p.0, p.1);
        assert!(app.get_row_menu_open() && app.get_row_menu_path() == path, "way {way}: its menu is open");
        let mut band = wide;
        loop {
            band -= 20.0;
            let r = at(band);
            if !r.iter().any(|i| i.path == path) {
                break;
            }
            assert!(app.get_row_menu_open(), "way {way}, band {band}: the menu stays while its arrow stays");
        }
        assert!(!app.get_row_menu_open(), "way {way}: its folder folded into \"…\" at {band}: the menu closed");
        // The open folder's own menu: it stays while its arrow stays.
        let r = at(wide);
        let a = active_at(&r);
        assert!(r[a].arrow, "way {way}: the open folder's arrow");
        let p = arrow_pt(&app, a);
        click(&app, p.0, p.1);
        assert!(app.get_row_menu_open() && !app.get_row_menu_parent());
        let r = at(narrow);
        assert!(r[1].arrow && app.get_row_menu_open(), "way {way}: at the narrow bar the open folder's arrow stays, and its menu");
        let r = at(wide);
        assert!(r[active_at(&r)].arrow && app.get_row_menu_open(), "way {way}: wide again, still open");
        let p = arrow_pt(&app, active_at(&r));
        click(&app, p.0, p.1);
        assert!(!app.get_row_menu_open());
        // Opened at the narrow bar: its arrow stays at every width, and so does its menu.
        let r = at(narrow);
        assert!(r[1].arrow, "way {way}: at the narrow bar the open folder's arrow shows");
        let p = arrow_pt(&app, 1);
        click(&app, p.0, p.1);
        assert!(app.get_row_menu_open());
        let r = at(wide);
        assert!(r[active_at(&r)].arrow, "way {way}: wide again, the open folder's arrow stays");
        assert!(app.get_row_menu_open(), "way {way}: so its menu stays open");
    }
}

/// THE PATH'S ARROW IS THE BACK AND FORWARD BUTTONS' FORWARD ARROW, both ways (the owner, 2 December 2026: "Also I
/// noticed that you silently made the file path's arrow icons larger in build 24/25, and this should be reverted", then
/// "A simpler approach to the file path arrows is to reuse the arrow icons you just created for the back and forward
/// buttons"). In "D: › Pictures › Coast walk › IMG" each "›" is a `ChevronGlyph` the size of the Forward arrow in the
/// Back and Forward control (its own 14 px box), centred in the arrow's 16 px part. With the pointer on the name
/// "Pictures" its "›" is the heavier drawing (the owner, 1 December 2026: "heavier line for the arrow"): its line is
/// 1.8 px, and its box grows by what the line gains (14.4 px), because a `Path` fits its drawing into its box less its
/// line, so the shape keeps its size; on the same centre. The other arrows stay 14 px.
///
/// FALSIFIER (toolbar.slint, `TbRowItem`'s `ChevronGlyph`): its box `width: 6px; height: 10px;` (the size of the arrow
/// it replaced) → "the Forward arrow's size".
#[test]
fn the_paths_arrow_is_the_back_and_forward_buttons_arrow() {
    use crate::test_rig::rect;
    use i_slint_backend_testing::ElementHandle as E;
    let inside = |c: &R, w: &R| {
        let (x, y) = (c.0 + c.2 / 2.0, c.1 + c.3 / 2.0);
        x > w.0 && x < w.0 + w.2 && y > w.1 && y < w.1 + w.3
    };
    let chevrons = |app: &ui::MainWindow, w: &R| -> Vec<R> {
        E::find_by_element_type_name(app, "ChevronGlyph").map(|e| rect(&e)).filter(|c| inside(c, w)).collect()
    };
    for way in [1, 2] {
        let app = glass_app(way);
        row(&app, &coast(), None);
        let nav = E::find_by_element_type_name(&app, "NavPair").map(|e| rect(&e)).find(|r| r.3 > 0.0).expect("the Back and Forward control");
        let theirs = chevrons(&app, &nav);
        assert_eq!(theirs.len(), 2, "way {way}: Back and Forward draw two chevrons ({theirs:?})");
        let marks = parts(&app, "TbRowItem::arrow");
        assert_eq!(marks.len(), 3, "way {way}: a \"›\" after each of the three folders ({marks:?})");
        let mine = |app: &ui::MainWindow| -> Vec<R> {
            marks
                .iter()
                .map(|m| {
                    let c = chevrons(app, m);
                    assert_eq!(c.len(), 1, "way {way}: one chevron in the arrow's part {m:?} ({c:?})");
                    c[0]
                })
                .collect()
        };
        let centred = |c: &R, m: &R| near(c.0 + c.2 / 2.0, m.0 + m.2 / 2.0) && near(c.1 + c.3 / 2.0, m.1 + m.3 / 2.0);
        for (c, m) in mine(&app).iter().zip(&marks) {
            assert!(near(c.2, theirs[1].2) && near(c.3, theirs[1].3), "way {way}: the Forward arrow's size, {} x {} (the path's {c:?})", theirs[1].2, theirs[1].3);
            assert!(near(c.2, 14.0) && near(c.3, 14.0), "way {way}: the chevron's own 14 px box ({c:?})");
            assert!(centred(c, m), "way {way}: centred in the arrow's part ({c:?} in {m:?})");
        }
        // The pointer on the name "Pictures": its arrow in the heavier line, the shape the same size.
        let t = parts(&app, "TbRowItem::txt")[1];
        hover(&app, t.0 + 3.0, t.1 + t.3 / 2.0);
        let lit = mine(&app);
        for (k, (c, m)) in lit.iter().zip(&marks).enumerate() {
            let side = if k == 1 { 14.4 } else { 14.0 };
            assert!(near(c.2, side) && near(c.3, side), "way {way}: the arrow {k} is {side} px with the pointer on \"Pictures\" ({c:?})");
            assert!(centred(c, m), "way {way}: the arrow {k} on its centre ({c:?} in {m:?})");
        }
    }
}

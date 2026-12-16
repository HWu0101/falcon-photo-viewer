//! EACH FOLDER OF THE ROW HAS ITS OWN LIST, FROM THE FOLDER FACTS SERVICE (`row_menu.rs`; 1 December 2026; the owner:
//! "the dropdown arrow should no longer only always stay on the active folder but show as a hover on every folder
//! level", and of what a "›" lists: "it shows its subfolders nested/folded inside it ... instead of ones at same
//! level"). On temporary folders of generated files and the real service. A child module of
//! `row_menu_wiring_tests.rs` (its rig).

use super::super::title_row_menu_tests::arrow_pt;
use super::super::{click, hover, set_band};
use super::*;

/// `root/2026/Event 00 … Event <n-1>`, and in "Event 02" the folders "Canon" (holding "100CANON" and "101CANON") and
/// "Phone". Every folder that ends a branch holds one generated picture. Returns "Canon".
fn tree(root: &Path, n: usize) -> PathBuf {
    let year = root.join("2026");
    for i in 0..n {
        let dir = year.join(format!("Event {i:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        if i != 2 {
            png(&dir.join("shot0.png"), [40, 90, 160]);
        }
    }
    let canon = year.join("Event 02").join("Canon");
    for name in ["100CANON", "101CANON"] {
        std::fs::create_dir_all(canon.join(name)).unwrap();
        png(&canon.join(name).join("shot0.png"), [90, 40, 160]);
    }
    std::fs::create_dir(year.join("Event 02").join("Phone")).unwrap();
    png(&year.join("Event 02").join("Phone").join("shot0.png"), [90, 160, 40]);
    canon
}

/// The tick's own steps until nothing is owed (30 s at most).
fn settle(app: &ui::MainWindow, facts: &FolderFacts) {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        row_menu::tick(app, facts);
        flush();
        if !row_menu::pending() {
            break;
        }
        assert!(Instant::now() < limit, "the service's answers: not within 30 s");
        std::thread::sleep(Duration::from_millis(1));
    }
    row_menu::tick(app, facts);
    flush();
}

fn item_of(app: &ui::MainWindow, name: &str) -> (usize, ui::TbItem) {
    app.get_tb_row().iter().enumerate().find(|(_, i)| i.text == name).unwrap_or_else(|| panic!("\"{name}\" in the row"))
}

fn names(r: &[ui::FolderLine]) -> Vec<String> {
    r.iter().map(|l| l.name.to_string()).collect()
}

/// EACH "›" LISTS THE FOLDERS INSIDE ITS FOLDER, the folder next in the path marked. A photo of ".../2026/Event
/// 02/Canon" is open. THE POINTER on "2026" (a middle folder): its names arrive with no menu open and no menu's request
/// (the names only: no count, no picture), the five events with "Event 02" marked. A PRESS on its "›": the menu is
/// open with those five rows in the same step, before any answer; then their counts arrive. THE PARENT ("Event 02"):
/// "Canon" (marked: `row-menu-parent`, its click only closes) and "Phone". THE OPEN FOLDER ("Canon", the last "›"):
/// "100CANON" and "101CANON", none marked. (Every menu holds the action rows under its list: `title_row_arrows_tests`.)
/// With "100CANON" open (no folder inside) that folder has its "›" too: the open folder always has its own.
///
/// THE POINTER ON ANOTHER FOLDER ("Event 02") after "2026"'s menu closed: in that tick the rows are that folder's or
/// none, never "2026"'s (another folder's menu starts empty).
///
/// FALSIFIERS (row_menu.rs, each seen red): `Purpose::Beside` for `Purpose::Inside` in the menu's request (the
/// folders beside the menu's folder are listed); the warm request dropped (`if rested && !s.named &&
/// s.warm.is_none()` → `if false`): no names before the press; `let open_dir = self.folder.clone();` in
/// `State::names` (no row is marked); `self.clear(app);` dropped from `State::switch` (the pointer on "Event 02" still shows "2026"'s rows).
#[test]
fn each_arrow_lists_the_folders_inside_its_folder() {
    let scratch = Scratch::new();
    let canon = tree(&scratch.0, 5);
    let year = scratch.0.join("2026");
    let (app, facts) = (glass_app(1), service());
    set_band(&app, 2400.0);
    in_folder(&app, &canon);
    settle(&app, &facts);
    assert!(rows(&app).is_empty() && !row_menu::asking(), "nothing listed with the pointer off the row");
    let (k, it) = item_of(&app, "Canon");
    assert!(it.active && it.arrow, "the open folder holds folders: its \"›\" shows");
    // The pointer on a middle folder: its names, no menu.
    let (k_year, it_year) = item_of(&app, "2026");
    assert!(it_year.arrow);
    let p = arrow_pt(&app, k_year);
    hover(&app, p.0, p.1);
    assert!(same_folder(Path::new(app.get_row_hover_path().as_str()), &year), "the window says which folder the pointer is on ({})", app.get_row_hover_path());
    row_menu::tick(&app, &facts);
    assert!(!row_menu::asking(), "the pointer asks for names only: no menu's request");
    settle(&app, &facts);
    let warm = rows(&app);
    assert_eq!(names(&warm), ["Event 00", "Event 01", "Event 02", "Event 03", "Event 04"], "the folders inside \"2026\"");
    assert_eq!(warm.iter().map(|l| l.open).collect::<Vec<_>>(), [false, false, true, false, false], "the next folder in the path is marked");
    assert_eq!(app.get_row_menu_open_at(), 2);
    assert!(warm.iter().all(|l| !l.counted && !l.thumb_valid) && !app.get_row_menu_open(), "names only, and no menu");
    // The press: the menu with its names at once.
    click(&app, p.0, p.1);
    assert!(app.get_row_menu_open() && !app.get_row_menu_parent() && same_folder(Path::new(app.get_row_menu_path().as_str()), &year));
    assert_eq!(names(&rows(&app)), names(&warm), "the menu opens with the names, before any tick");
    let full = until(&app, &facts, "the counts", |r| r.len() == 5 && r.iter().all(|l| l.counted) && !row_menu::pending());
    assert_eq!(full.iter().map(|l| (l.photos, l.folders)).collect::<Vec<_>>(), [(1, 0), (1, 0), (0, 2), (1, 0), (1, 0)], "each folder's photos and folders");
    click(&app, p.0, p.1);
    assert!(!app.get_row_menu_open());
    // The pointer on another folder: its rows or none, never "2026"'s.
    let ev = arrow_pt(&app, item_of(&app, "Event 02").0);
    hover(&app, ev.0, ev.1);
    row_menu::tick(&app, &facts);
    let now = names(&rows(&app));
    assert!(now.is_empty() || now == ["Canon", "Phone"], "the pointer on \"Event 02\": none of \"2026\"'s rows ({now:?})");
    // The open folder's parent.
    let (k_ev, _) = item_of(&app, "Event 02");
    let p = arrow_pt(&app, k_ev);
    click(&app, p.0, p.1);
    assert!(app.get_row_menu_parent(), "the open folder's parent's menu");
    let beside = until(&app, &facts, "the parent's list", |r| r.len() == 2 && !row_menu::pending());
    assert_eq!(beside.iter().map(|l| (l.name.to_string(), l.open)).collect::<Vec<_>>(), [("Canon".to_string(), true), ("Phone".to_string(), false)], "the folders beside the open folder, its own row marked");
    click(&app, p.0, p.1);
    // The open folder: the last "›".
    let p = arrow_pt(&app, k);
    click(&app, p.0, p.1);
    assert!(!app.get_row_menu_parent(), "the open folder's own menu");
    let inside = until(&app, &facts, "the open folder's list", |r| r.len() == 2 && !row_menu::pending());
    assert_eq!(inside.iter().map(|l| (l.name.to_string(), l.open)).collect::<Vec<_>>(), [("100CANON".to_string(), false), ("101CANON".to_string(), false)], "the folders inside the open folder, none marked");
    assert_eq!(app.get_row_menu_open_at(), -1);
    click(&app, p.0, p.1);
    // The open folder with no folder inside has its "›" too (the owner, 2 December 2026: the folder being viewed
    // always has its own arrow).
    hover(&app, 100.0, 300.0);
    in_folder(&app, &canon.join("100CANON"));
    settle(&app, &facts);
    // the row decided again after the answer, as any later change of the row does
    title_row::decide(&app);
    let (_, leaf) = item_of(&app, "100CANON");
    assert!(leaf.active && leaf.arrow, "the open folder with no folder inside: its \"›\"");
    let (_, parent) = item_of(&app, "Canon");
    assert!(parent.arrow, "its parent's \"›\" shows");
}

/// SWITCHING ARROWS: A MENU NEVER SHOWS ANOTHER FOLDER'S ROWS (Codex review 110, 1). With "2026"'s menu open and
/// filled, a click on the "›" of "Event 02" moves the menu there, and in that same event, before any tick, the menu
/// holds no row and no marked place: none of "2026"'s rows can be seen or clicked. Then "Event 02"'s own rows arrive.
/// The same when the pointer had rested on "2026" (its names arrived, no menu open) and the press is on the "›" of
/// "Event 02".
///
/// FALSIFIER (main_window.slint, seen red): `root.row-menu-switched();` dropped from the window's `row-menu` handler.
#[test]
fn a_menu_moved_to_another_arrow_shows_none_of_the_old_rows() {
    let scratch = Scratch::new();
    let canon = tree(&scratch.0, 5);
    let (app, facts) = (glass_app(1), service());
    row_menu::wire(&app);
    set_band(&app, 2400.0);
    in_folder(&app, &canon);
    settle(&app, &facts);
    let year = arrow_pt(&app, item_of(&app, "2026").0);
    let event = arrow_pt(&app, item_of(&app, "Event 02").0);
    click(&app, year.0, year.1);
    until(&app, &facts, "the rows of \"2026\"", |r| r.len() == 5 && !row_menu::pending());
    assert_eq!(app.get_row_menu_open_at(), 2);
    click(&app, event.0, event.1);
    assert!(app.get_row_menu_open() && app.get_row_menu_parent(), "the menu moved to \"Event 02\"");
    assert!(rows(&app).is_empty() && app.get_row_menu_open_at() == -1, "in the same event: no row of \"2026\" and no marked place ({:?})", names(&rows(&app)));
    let own = until(&app, &facts, "the rows of \"Event 02\"", |r| r.len() == 2 && !row_menu::pending());
    assert_eq!(names(&own), ["Canon", "Phone"]);
    click(&app, event.0, event.1);
    assert!(!app.get_row_menu_open());
    // The pointer rested on "2026", then a press on the "›" of "Event 02".
    hover(&app, year.0, year.1);
    settle(&app, &facts);
    assert_eq!(rows(&app).len(), 5, "the names of the folder the pointer rested on");
    click(&app, event.0, event.1);
    assert!(rows(&app).is_empty() && app.get_row_menu_open_at() == -1, "a press on another folder's \"›\": none of the rested folder's rows ({:?})", names(&rows(&app)));
    let own = until(&app, &facts, "the rows of \"Event 02\" again", |r| r.len() == 2 && !row_menu::pending());
    assert_eq!(names(&own), ["Canon", "Phone"]);
}

/// THE NAMES ARE ASKED ONLY WHEN THE POINTER RESTS ON A FOLDER (Codex review 110, 3; [`row_menu::REST`], 150 ms). A
/// pointer crossing five folders of the row, on each name and each "›" with a tick, faster than the rest, asks
/// nothing; resting on one asks once, names only; leaving the row then retires that ticket: no request is live, and a
/// late answer makes no rows.
///
/// FALSIFIERS (row_menu.rs, each seen red): `let rested = true;` (every folder the pointer passes is asked);
/// `s.warm = None;` dropped from the arm where the pointer is off the row (the ticket outlives leaving).
#[test]
fn the_names_are_asked_only_when_the_pointer_rests_on_a_folder() {
    let scratch = Scratch::new();
    let canon = tree(&scratch.0, 5);
    let (app, facts) = (glass_app(1), service());
    set_band(&app, 2400.0);
    in_folder(&app, &canon);
    settle(&app, &facts);
    let (asked, _) = row_menu::warming();
    let txt = super::super::title_row_menu_tests::parts(&app, "TbRowItem::txt");
    let with_arrow: Vec<usize> = app.get_tb_row().iter().enumerate().filter(|(_, i)| i.arrow).map(|(k, _)| k).collect();
    assert!(with_arrow.len() >= 5, "five folders with a \"›\" ({})", with_arrow.len());
    for &k in &with_arrow[with_arrow.len() - 5..] {
        let t = txt[k];
        for p in [(t.0 + t.2 / 2.0, t.1 + t.3 / 2.0), arrow_pt(&app, k)] {
            hover(&app, p.0, p.1);
            row_menu::tick(&app, &facts);
        }
    }
    hover(&app, 100.0, 300.0);
    row_menu::tick(&app, &facts);
    assert_eq!(row_menu::warming(), (asked, false), "a pointer crossing five folders asks nothing");
    // At rest on "2026": once.
    let year = arrow_pt(&app, item_of(&app, "2026").0);
    hover(&app, year.0, year.1);
    row_menu::tick(&app, &facts);
    assert_eq!(row_menu::warming().0, asked, "not before the rest");
    std::thread::sleep(row_menu::REST + Duration::from_millis(30));
    row_menu::tick(&app, &facts);
    assert_eq!(row_menu::warming(), (asked + 1, true), "after the rest: one names request, live");
    let before = rows(&app);
    // Leaving the row retires it.
    hover(&app, 100.0, 300.0);
    row_menu::tick(&app, &facts);
    assert_eq!(row_menu::warming(), (asked + 1, false), "leaving the row retires the ticket");
    settle(&app, &facts);
    assert_eq!(names(&rows(&app)), names(&before), "a late answer makes no rows");
}

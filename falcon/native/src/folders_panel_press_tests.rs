//! A PRESS MOVES THE LIST AS IT ALWAYS DID (lag11, 1 December 2026; the reviews of the tree's hold). The panel holds
//! the rows in view where they are only when folder names arrive late by themselves (`folders_panel_steady_tests.rs`,
//! `folders_that_arrive_above_the_view_do_not_move_it`). What the person presses keeps its own, older picture: a
//! click on a folder closes the list up, and the button "Show folders next to …" pushes the list down. These two
//! rows pin both, as the panel did them before the hold existed. A child of `folders_panel_tests.rs` (its helpers,
//! and the presses of `folders_panel_stay_tests.rs`).

use super::stay::{make, press_name};
use super::*;

/// A few ticks with `open` the open folder, and the window's own work after each.
fn frames(app: &ui::MainWindow, facts: &FolderFacts, open: &Path, n: usize) {
    for _ in 0..n {
        tick(app, facts, Some(open));
        frame(app);
        flush();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A CLICK ON A FOLDER UNDER THE OPEN ONE CLOSES THE LIST UP. "day05" is open and holds six folders; the person
/// scrolls on until its row is above the view (its folders at the view's top) and clicks "day08". The six folders
/// leave the list above the clicked row: the list's place stays where the person left it and "day08" moves up by
/// their height, 324 px, as every row under them does. It is still in view, so nothing else moves.
///
/// FALSIFIER (folders_panel.rs `Panel::sync_tree`, seen red: "the list's place moved"): the rows in view are held
/// for every change of the list (`let hold = !listing;`), so the view follows the clicked row.
#[test]
fn a_click_on_a_folder_under_the_open_one_closes_the_list_up() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let days: Vec<PathBuf> = (0..40).map(|i| make(year.join(format!("day{i:02}")))).collect();
    let (open, next) = (days[5].clone(), days[8].clone());
    for i in 0..6 {
        make(open.join(format!("card{i}")));
    }
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.name == "card5") && !pending());
    // The person scrolls on: the open folder's row is just above the view.
    let row = named(&rows, "day05");
    app.set_folders_panel_scroll(-(row.y + row.h));
    frames(&app, &facts, &open, 3);
    let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
    let rows = lines(&app);
    let before = named(&rows, "day08").y - scroll;
    assert!(before > 6.0 * PHOTO_PITCH && before + PHOTO_PITCH < view_h, "day08 is in view under the six folders ({before} in {view_h})");
    press_name(&app, &rows, "day08");
    // The first tick with the new open folder, then the tree at rest.
    frames(&app, &facts, &next, 1);
    let place = |what: &str| {
        let now = -app.get_folders_panel_scroll();
        assert!(near(now, scroll), "the list's place moved {what}: from {scroll} to {now}");
        let at = named(&lines(&app), "day08").y - now;
        assert!(near(at, before - 6.0 * PHOTO_PITCH), "day08 stands six rows higher {what}: from {before} to {at}");
    };
    place("in the click's own picture");
    until(&app, &facts, &next, "day08 is open", |r| r.iter().any(|l| l.line.open && l.line.name == "day08") && !pending());
    place("at rest");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&next));
}

/// THE BUTTON "SHOW FOLDERS NEXT TO …" PUSHES THE LIST DOWN. "top" holds twelve folders and "mid"; "mid" holds thirty
/// folders and "zopen", the open folder, the last. The list is scrolled to its end, where the button stands, and the
/// person presses it: the twelve folders beside "mid" are listed above "mid", far above the view. The list's place
/// stays where the person left it, so everything in view moves down by their height, 648 px.
///
/// FALSIFIER (folders_panel.rs `Panel::sync_tree`, seen red: "the list's place moved"): the rows in view are held
/// for every change of the list (`let hold = !listing;`), so the view follows them and the button moves out of it.
#[test]
fn the_button_show_folders_next_to_pushes_the_list_down() {
    let scratch = Scratch::new();
    let top = scratch.0.join("top");
    for i in 0..12 {
        make(top.join(format!("a{i:02}")));
    }
    let mid = top.join("mid");
    for i in 0..30 {
        make(mid.join(format!("d{i:02}")));
    }
    let open = make(mid.join("zopen"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| button(r).is_some() && !pending());
    let (tree_h, view_h) = (app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
    assert!(tree_h > 1.5 * view_h, "the tree is taller than the view ({tree_h} in {view_h})");
    app.set_folders_panel_scroll(-(tree_h - view_h));
    frames(&app, &facts, &open, 3);
    let scroll = -app.get_folders_panel_scroll();
    let rows = lines(&app);
    let b = button(&rows).expect("the button at the list's end").clone();
    assert_eq!(b.words.to_string(), "Show folders next to mid");
    let (x, y) = at(&app, &b, b.name_x + 40.0);
    click(&app, x, y);
    until(&app, &facts, &open, "the folders beside mid", |_| app.get_folders_panel_content_h() > tree_h && !pending());
    assert!(near(app.get_folders_panel_content_h() - tree_h, 12.0 * PHOTO_PITCH), "twelve folders were listed above the view");
    let now = -app.get_folders_panel_scroll();
    assert!(near(now, scroll), "the list's place moved: from {scroll} to {now}");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

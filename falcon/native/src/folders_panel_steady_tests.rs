//! THE TREE HOLDS STEADY (lag11, 1 December 2026; the four faults the Codex review of the arrows found). Opening a
//! folder changes no level above it; folders that arrive above the view do not move it; the first picture after a
//! fold at the list's end, and the first after the search's results, has every row in view. The real presses and the
//! panel's own callbacks, on temporary folders of generated files and the real folder facts service. A child of
//! `folders_panel_tests.rs` (its helpers, and the presses of `folders_panel_stay_tests.rs`).

use super::stay::{buttons, folders, has, make, press_arrow, press_name};
use super::*;

/// FOLDING AND UNFOLDING A FOLDER ABOVE THE OPEN ONE DOES NOT WIDEN THE TREE AT THE NEXT CLICK. "top" holds "mid" and
/// "q"; "mid" holds "near" and "open" (the open folder). At rest only the path through "top" is drawn ("q" is hidden)
/// and the button says "Show folders next to mid". The person folds "top", unfolds it, and clicks "near": "q" stays
/// hidden and the button still names "mid", until it is pressed.
///
/// FALSIFIER (folder_tree/feeder.rs `set_open`, seen red: "a level nobody asked for is shown: q"): the levels kept are
/// read from the arrows' flags, the rule before (a folder above counts when it was the open one or `hand` says true).
#[test]
fn folding_and_unfolding_a_folder_above_shows_no_new_level_at_the_next_click() {
    let scratch = Scratch::new();
    let top = scratch.0.join("top");
    make(top.join("q"));
    let mid = make(top.join("mid"));
    let near = make(mid.join("near"));
    let open = make(mid.join("open"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the tree at rest", |r| has(r, "near") && button(r).is_some() && !pending());
    assert!(!has(&rows, "q"), "at rest only the path through \"top\" is drawn");
    let words = button(&rows).unwrap().words.to_string();
    assert_eq!(words, "Show folders next to mid");
    press_arrow(&app, &rows, "top");
    let rows = until(&app, &facts, &open, "top folded", |r| !has(r, "mid") && !pending());
    press_arrow(&app, &rows, "top");
    let rows = until(&app, &facts, &open, "top unfolded", |r| has(r, "near") && !pending());
    assert!(!has(&rows, "q"), "unfolding shows what the fold hid, no more");
    press_name(&app, &rows, "near");
    let rows = until(&app, &facts, &near, "near is open", |r| r.iter().any(|l| l.line.open && l.line.name == "near") && !pending());
    assert!(!has(&rows, "q"), "a level nobody asked for is shown: q");
    assert_eq!(button(&rows).map(|b| b.words.to_string()), Some(words), "the button names the same level until it is pressed");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&near));
}

/// A FOLDER OPENED THROUGH THE SEARCH INSIDE A FOLDED BRANCH KEEPS WHAT THE PERSON UNFOLDED. "mid" holds "open" (the
/// open folder), "other" and "xbranch"; the person unfolds "xbranch" ("xleaf", "ybranch"), unfolds "ybranch" ("yleaf",
/// "zebra"), then folds "mid": every row under it leaves the drawing. "Go to folder" finds "zebra" and opens it. "mid"
/// shows its folders again, "xbranch" and "ybranch" theirs, as before the fold; the one button names the level it
/// named before.
///
/// FALSIFIER (folder_tree/feeder.rs `set_open`, seen red: "a row from before the fold is missing: xleaf"): the levels
/// above are kept only for a folder that had a drawn row (`if self.tree.positions.contains_key(&folder)`, else none).
#[test]
fn a_folder_opened_through_the_search_inside_a_folded_branch_keeps_what_was_unfolded() {
    let scratch = Scratch::new();
    let mid = make(scratch.0.join("top").join("mid"));
    let open = make(mid.join("open"));
    make(mid.join("other"));
    let x = make(mid.join("xbranch"));
    make(x.join("xleaf"));
    let y = make(x.join("ybranch"));
    make(y.join("yleaf"));
    let zebra = make(y.join("zebra"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let arrow = |r: &[ui::TreeLine], name: &str| r.iter().any(|l| l.line.name == name && l.chevron_x >= 0.0);
    let rows = until(&app, &facts, &open, "xbranch knows its folders", |r| arrow(r, "xbranch") && !pending());
    press_arrow(&app, &rows, "xbranch");
    let rows = until(&app, &facts, &open, "xbranch's folders", |r| has(r, "xleaf") && arrow(r, "ybranch") && !pending());
    press_arrow(&app, &rows, "ybranch");
    let rows = until(&app, &facts, &open, "ybranch's folders", |r| has(r, "yleaf") && has(r, "zebra") && !pending());
    let before = folders(&rows);
    let words = button(&rows).expect("the button").words.to_string();
    press_arrow(&app, &rows, "mid");
    until(&app, &facts, &open, "mid folded", |r| !has(r, "open") && !has(r, "xbranch") && !pending());
    // "Go to folder": the field's own callbacks (the keyboard, the text, the choice of the first row).
    app.invoke_folders_find_focus(true);
    app.invoke_folders_find_edited("zebra".into());
    until(&app, &facts, &open, "the search found zebra", |_| {
        search::status().is_some_and(|s| matches!(s.view, crate::folder_search::View::Results { .. }) && s.total == 1) && !pending()
    });
    let chosen = app.invoke_folders_find_choose(0);
    assert_eq!(Path::new(chosen.as_str()), zebra.as_path(), "the search's choice is the folder to open");
    let rows = until(&app, &facts, &zebra, "zebra is open", |r| r.iter().any(|l| l.line.open && l.line.name == "zebra") && !pending());
    let after = folders(&rows);
    for path in &before {
        assert!(after.contains(path), "a row from before the fold is missing: {}", Path::new(path).file_name().unwrap().to_string_lossy());
    }
    assert_eq!(buttons(&rows), 1, "no button for a level that was shown");
    assert_eq!(button(&rows).unwrap().words.to_string(), words, "the button names the level it named before");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&zebra));
}

/// The folders in view, each with its place in the view (its top, from the view's top).
fn in_view(app: &ui::MainWindow) -> Vec<(String, f32)> {
    let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
    lines(app)
        .iter()
        .filter(|r| r.shape != Shape::Button as i32 && r.y + r.h > scroll && r.y < scroll + view_h)
        .map(|r| (r.line.name.to_string(), r.y - scroll))
        .collect()
}

/// FOLDERS THAT ARRIVE ABOVE THE VIEW DO NOT MOVE IT. The person presses the arrow of "a big one" (12 folders inside)
/// and scrolls on, past it, while its names are still being read (held here until the person has scrolled). The names
/// arrive: twelve rows, 648 px, are put in above the view. Every folder in view stands where it stood; the scroll
/// place moved by those 648 px. The press stands: scrolling away does not take it back, so the listing is not
/// cancelled and the folder is unfolded when the person comes back to it.
///
/// FALSIFIER (folders_panel.rs `TreePanel::refresh`, seen red: "a folder in view moved"): the rows in view are not
/// held (`self.shift = 0.0`).
#[test]
fn folders_that_arrive_above_the_view_do_not_move_it() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let big = make(year.join("a big one"));
    for i in 0..12 {
        make(big.join(format!("in{i:02}")));
    }
    let open = make(year.join("b open"));
    for i in 0..40 {
        make(year.join(format!("day{i:02}")));
    }
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the big folder knows its folders", |r| {
        r.iter().any(|l| l.line.name == "a big one" && l.chevron_x >= 0.0) && !pending()
    });
    let frames = |n: usize| {
        for _ in 0..n {
            tick(&app, &facts, Some(&open));
            frame(&app);
            flush();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    crate::folder_tree::hold_unfolds(true);
    press_arrow(&app, &rows, "a big one");
    frames(3);
    // The person scrolls on: the big folder's row is above the view now.
    app.set_folders_panel_scroll(-700.0);
    frames(20);
    let (tree_h, scroll) = (app.get_folders_panel_content_h(), -app.get_folders_panel_scroll());
    let before = in_view(&app);
    assert!(before.len() > 8 && before.iter().all(|(name, _)| name.starts_with("day")), "the view shows folders under the big one ({before:?})");
    crate::folder_tree::hold_unfolds(false);
    until(&app, &facts, &open, "the names arrived", |_| app.get_folders_panel_content_h() > tree_h && !pending());
    assert!(near(app.get_folders_panel_content_h() - tree_h, 12.0 * PHOTO_PITCH), "twelve rows came in above the view");
    let after = in_view(&app);
    assert_eq!(after.len(), before.len(), "the same folders are in view ({after:?})");
    for ((name, y), (had, y0)) in after.iter().zip(&before) {
        assert!(name == had && near(*y, *y0), "a folder in view moved: {had} from {y0} to {name} at {y}");
    }
    assert!(near(-app.get_folders_panel_scroll() - scroll, 12.0 * PHOTO_PITCH), "the scroll place moved with the rows put in above it");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE FIRST PICTURE AFTER A FOLD AT THE LIST'S END HAS EVERY ROW IN VIEW, with a pinned folder and without. The open
/// folder is the last of 31 and holds 6 folders; the list is scrolled to its very end (with a pinned folder, the end
/// of the pinned list under the tree). The person folds the open folder: the list is 324 px shorter. After ONE update
/// of the panel and the window's own flush, the scroll place is the list's new end and a row stands at every place
/// of the tree that is in view.
///
/// FALSIFIER (folders_panel.rs `TreePanel::view`, seen red: "no row from … in the first picture"): the scroll place
/// is brought back inside the list after the rows near the view were picked (the clamp moved under `near_view`).
#[test]
fn the_first_picture_after_a_fold_at_the_lists_end_has_every_row_in_view() {
    fold_at_the_lists_end(false);
}

/// The same with a pinned folder: the pinned list stands under the tree, and the list's end is the pinned list's.
#[test]
fn the_first_picture_after_a_fold_at_the_end_above_the_pinned_list_has_every_row_in_view() {
    fold_at_the_lists_end(true);
}

fn fold_at_the_lists_end(pinned: bool) {
    {
        let scratch = Scratch::new();
        let year = scratch.0.join("year");
        for i in 0..30 {
            make(year.join(format!("day{i:02}")));
        }
        let open = make(year.join("zlast"));
        for i in 0..6 {
            make(open.join(format!("card{i}")));
        }
        let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
        if pinned {
            store.pin(make(scratch.0.join("kept"))).recv_timeout(Duration::from_secs(3)).unwrap();
        }
        let pins = RefCell::new(crate::pinned_folders::screen::State::new(Some(store)));
        let (app, facts) = (shown(), FolderFacts::for_test());
        wire(&app);
        let step = || {
            pins.borrow_mut().tick(&app, &facts, false, Some(&open));
            frame_tick(&app, &facts, Some(&open), Some(&pins.borrow()), false);
            frame(&app);
            flush();
        };
        let whole = || app.get_folders_panel_content_h().max(app.get_folders_find_content_h());
        let settle = |what: &str, done: &dyn Fn() -> bool| {
            let limit = Instant::now() + Duration::from_secs(30);
            loop {
                step();
                if !pending() && !pins.borrow().pending() && done() {
                    break;
                }
                assert!(Instant::now() < limit, "{what}: not within 30 s (pinned {pinned})");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        settle("the tree at rest", &|| has(&lines(&app), "zlast") && (app.get_folders_find_content_h() > 0.0) == pinned);
        let view_h = app.get_folders_panel_view_h();
        assert!(whole() > 2.0 * view_h, "the list is taller than the view ({} in {view_h})", whole());
        app.set_folders_panel_scroll(-(whole() - view_h));
        settle("scrolled to the end", &|| has(&lines(&app), "card5"));
        let (tree_h, end) = (app.get_folders_panel_content_h(), whole() - view_h);
        press_arrow(&app, &lines(&app), "zlast");
        // The first picture after the press: one update of the panel, and what the window does by itself.
        step();
        let (scroll, tree_now) = (-app.get_folders_panel_scroll(), app.get_folders_panel_content_h());
        assert!(near(tree_h - tree_now, 6.0 * PHOTO_PITCH), "the fold took six rows (pinned {pinned}: {tree_h} to {tree_now})");
        assert!(near(scroll, end - 6.0 * PHOTO_PITCH), "the list stands at its new end (pinned {pinned}: {scroll}, the end {})", end - 6.0 * PHOTO_PITCH);
        no_gap(&app, &format!("pinned {pinned}"));
        app.set_folders_panel_open(false);
        step();
    }
}

/// A row stands at every place of the tree that is in view (`what`: the case, for the message).
fn no_gap(app: &ui::MainWindow, what: &str) {
    let (scroll, view_h, tree_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h(), app.get_folders_panel_content_h());
    let mut y = scroll.max(TOP_PAD);
    let last = (scroll + view_h).min(tree_h - TOP_PAD);
    for r in lines(app) {
        if r.y + r.h <= y {
            continue;
        }
        assert!(r.y <= y + 0.01, "no row from {y} to {} in the first picture ({what}; the view from {scroll})", r.y);
        y = r.y + r.h;
    }
    assert!(y >= last - 0.01, "no row from {y} to {last} in the first picture ({what}; the view from {scroll})");
}

/// COMING BACK FROM THE SEARCH'S RESULTS, THE FIRST PICTURE OF THE TREE IS COMPLETE. A tree of 40 folders, scrolled to
/// its very end. The person types in "Go to folder" and the results take the view; the window is made 300 px taller
/// while they show; the person presses Esc. In the first picture that shows the tree again (ONE update of the panel
/// and the window's own flush) the tree stands at its new end, not at the place kept for it, which now lies past that
/// end, and a row stands at every place in view.
///
/// FALSIFIER (folders_panel.rs `TreePanel::view`, seen red: "the tree stands at its end"): the place kept for the tree
/// is given back as it was kept (`if reported > 0.0 && back.is_none()` before the clamp).
#[test]
fn coming_back_from_the_search_the_tree_stands_inside_its_end_in_the_first_picture() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let days: Vec<PathBuf> = (0..40).map(|i| make(year.join(format!("day{i:02}")))).collect();
    let open = days[20].clone();
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open) && !pending());
    let step = || {
        tick(&app, &facts, Some(&open));
        frame(&app);
        flush();
    };
    let (tree_h, view_h) = (app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
    assert!(tree_h > 2.0 * view_h, "the tree is taller than the view ({tree_h} in {view_h})");
    app.set_folders_panel_scroll(-(tree_h - view_h));
    for _ in 0..3 {
        step();
    }
    assert!(has(&lines(&app), "day39"), "the tree's end is in view");
    // "Go to folder": the field's own callbacks; the results take the view.
    app.invoke_folders_find_focus(true);
    app.invoke_folders_find_edited("day1".into());
    until(&app, &facts, &open, "the search's results", |_| {
        search::status().is_some_and(|s| matches!(s.view, crate::folder_search::View::Results { .. }) && s.total > 0) && !pending()
    });
    assert!(app.get_folders_find_view() != 0, "the results have the view");
    // The window is made taller while the results show.
    app.window().set_size(slint::LogicalSize::new(1600.0, 1300.0));
    for _ in 0..3 {
        step();
    }
    let taller = app.get_folders_panel_view_h();
    assert!(taller > view_h + 100.0, "the view got taller ({view_h} to {taller})");
    assert!(near(app.get_folders_panel_content_h(), tree_h), "the tree is as tall as it was");
    app.invoke_folders_find_cancel();
    // The first picture that shows the tree again.
    step();
    assert_eq!(app.get_folders_find_view(), 0, "the tree shows again");
    let scroll = -app.get_folders_panel_scroll();
    assert!(near(scroll, tree_h - taller), "the tree stands at its end (at {scroll}; its end {})", tree_h - taller);
    no_gap(&app, "back from the search");
    app.set_folders_panel_open(false);
    step();
}

//! WHAT THE PERSON SEES STAYS WHEN THEY ACT ON IT (panel24's fixes after the data review, 1 December 2026): a click
//! on a row never removes rows that stood beside or above it; a fold or an unfold ends the panel's own aiming at the
//! open folder; folding at the list's end leaves rows in view. The real presses, on temporary folders of generated
//! files and the real folder facts service. A child of `folders_panel_tests.rs`.

use super::*;

pub(super) fn make(dir: PathBuf) -> PathBuf {
    std::fs::create_dir_all(&dir).unwrap();
    png(&dir.join("photo.png"), [30, 60, 90]);
    dir
}

pub(super) fn folders(rows: &[ui::TreeLine]) -> Vec<String> {
    rows.iter().filter(|r| r.shape != Shape::Button as i32).map(|r| r.line.path.to_string()).collect()
}

pub(super) fn buttons(rows: &[ui::TreeLine]) -> usize {
    rows.iter().filter(|r| r.shape == Shape::Button as i32).count()
}

pub(super) fn press_arrow(app: &ui::MainWindow, rows: &[ui::TreeLine], name: &str) {
    let row = named(rows, name);
    let (x, y) = at(app, row, row.chevron_x + 7.0);
    hover(app, x, y);
    click(app, x, y);
}

pub(super) fn press_name(app: &ui::MainWindow, rows: &[ui::TreeLine], name: &str) {
    let row = named(rows, name);
    let (x, y) = at(app, row, row.name_x + 10.0);
    hover(app, x, y);
    click(app, x, y);
}

pub(super) fn has(rows: &[ui::TreeLine], name: &str) -> bool {
    rows.iter().any(|r| r.line.name == name && r.shape != Shape::Button as i32)
}

/// OPENING A FOLDER TWO LEVELS BELOW THE OPEN ONE KEEPS EVERY ROW THAT WAS ON SCREEN. "open" is the open folder and
/// holds "inner", "p" and "q"; the person unfolds "inner" by its arrow (it holds "a", "deep", "b") and clicks "deep".
/// After the open, every folder's row from before the click is still there, and no "Show folders next to …" button
/// came for a level that was shown.
///
/// FALSIFIER (folder_tree/feeder.rs `set_open`, seen red): the levels drawn above the clicked row are not kept
/// (`let kept: Vec<PathBuf> = Vec::new();`).
#[test]
fn opening_a_folder_two_levels_down_keeps_the_rows_that_were_on_screen() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    for n in ["one", "two"] {
        make(year.join(n));
    }
    let open = make(year.join("open"));
    for n in ["p", "q"] {
        make(open.join(n));
    }
    let inner = make(open.join("inner"));
    for n in ["a", "b"] {
        make(inner.join(n));
    }
    let deep = make(inner.join("deep"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let log = Rc::new(RefCell::new(Vec::new()));
    app.on_title_crumb({
        let log = log.clone();
        move |k, p| log.borrow_mut().push((k, p.to_string()))
    });
    let rows = until(&app, &facts, &open, "inner knows its folders", |r| {
        r.iter().any(|l| l.line.name == "inner" && l.chevron_x >= 0.0) && !pending()
    });
    press_arrow(&app, &rows, "inner");
    let rows = until(&app, &facts, &open, "inner's folders", |r| has(r, "deep") && has(r, "a") && has(r, "b") && !pending());
    let (before, buttons_before) = (folders(&rows), buttons(&rows));
    press_name(&app, &rows, "deep");
    assert_eq!(*log.borrow(), vec![(0, deep.to_string_lossy().to_string())], "the click opens the folder two levels down");
    let rows = until(&app, &facts, &deep, "deep is open", |r| r.iter().any(|l| l.line.open && l.line.name == "deep") && !pending());
    let after = folders(&rows);
    for path in &before {
        assert!(after.contains(path), "a row that was on screen left with the click: {}", Path::new(path).file_name().unwrap().to_string_lossy());
    }
    assert_eq!(buttons(&rows), buttons_before, "no new \"Show folders next to\" button for a level that was shown");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&deep));
}

/// THE SAME FROM AN UNFOLDED NEIGHBOUR: "beside" stands above the open folder; the person unfolds it ("x", "mid",
/// "y"), unfolds "mid" ("m1", "m2") and clicks "m1". "beside"'s other folders and "mid"'s stay (what was unfolded by
/// hand stays while the same tree shows). The old open folder has no folders of its own here, so every row from
/// before the click must still stand.
///
/// FALSIFIER: the same as the row above (seen red).
#[test]
fn opening_a_folder_inside_an_unfolded_neighbour_keeps_what_was_unfolded() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let beside = make(year.join("beside"));
    let open = make(year.join("open"));
    make(year.join("other"));
    for n in ["x", "y"] {
        make(beside.join(n));
    }
    let mid = make(beside.join("mid"));
    make(mid.join("m2"));
    let m1 = make(mid.join("m1"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "beside knows its folders", |r| {
        r.iter().any(|l| l.line.name == "beside" && l.chevron_x >= 0.0) && !pending()
    });
    press_arrow(&app, &rows, "beside");
    let rows = until(&app, &facts, &open, "beside's folders", |r| r.iter().any(|l| l.line.name == "mid" && l.chevron_x >= 0.0) && !pending());
    press_arrow(&app, &rows, "mid");
    let rows = until(&app, &facts, &open, "mid's folders", |r| has(r, "m1") && has(r, "m2") && !pending());
    let (before, buttons_before) = (folders(&rows), buttons(&rows));
    press_name(&app, &rows, "m1");
    let rows = until(&app, &facts, &m1, "m1 is open", |r| r.iter().any(|l| l.line.open && l.line.name == "m1") && !pending());
    let after = folders(&rows);
    for path in &before {
        assert!(after.contains(path), "a row that was on screen left with the click: {}", Path::new(path).file_name().unwrap().to_string_lossy());
    }
    assert_eq!(buttons(&rows), buttons_before, "no new \"Show folders next to\" button for a level that was shown");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&m1));
}

/// A FOLD OR AN UNFOLD ENDS THE PANEL'S AIMING AT THE OPEN FOLDER. While the tree's facts still arrive, the panel
/// keeps the open folder's row in view (`aiming`). The arrow's press is the person's own act: after it the list is
/// theirs, so the rows that an unfold adds above the open row never make the list jump back to it.
///
/// FALSIFIER (folders_panel.rs `fold`, seen red): `fold` leaves `aiming` as it was.
#[test]
fn a_fold_ends_the_aiming_at_the_open_folder() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let above = make(year.join("above"));
    for i in 0..14 {
        make(above.join(format!("in{i:02}")));
    }
    let open = make(year.join("open"));
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    tick(&app, &facts, Some(&open));
    assert!(feeding().is_some() && tree_aiming(), "the fresh tree aims at the open folder");
    app.invoke_folders_panel_fold(above.to_string_lossy().to_string().into());
    assert!(!tree_aiming(), "the arrow's press ends the aiming");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// FOLDING AT THE LIST'S END LEAVES ROWS IN VIEW (a check after the data review). The open folder is the last of 40
/// and holds 12 folders; scrolled to the very end, the person folds it. The list is shorter than the scroll place
/// then: on the next picture the place is inside the list and the open folder's row is in view.
#[test]
fn folding_at_the_lists_end_leaves_rows_in_view() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    for i in 0..39 {
        make(year.join(format!("day{i:02}")));
    }
    let open = make(year.join("zlast"));
    for i in 0..12 {
        make(open.join(format!("card{i:02}")));
    }
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.name == "card00") && !pending());
    let (content_h, view_h) = (app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
    assert!(content_h > 2.0 * view_h, "the list is taller than the view ({content_h} in {view_h})");
    app.set_folders_panel_scroll(-(content_h - view_h));
    let rows = until(&app, &facts, &open, "scrolled to the end", |r| r.iter().any(|l| l.line.open));
    press_arrow(&app, &rows, "zlast");
    let rows = until(&app, &facts, &open, "folded", |r| !has(r, "card00") && !pending());
    frame(&app);
    flush();
    let (content_h, scroll) = (app.get_folders_panel_content_h(), -app.get_folders_panel_scroll());
    assert!(scroll <= (content_h - view_h).max(0.0) + 0.5, "the scroll place {scroll} is inside the list ({content_h} tall, the view {view_h})");
    let here = lines(&app).into_iter().find(|r| r.line.open).expect("the open folder's row is made");
    assert!(here.y >= scroll && here.y + here.h <= scroll + view_h, "and in view (at {}, the view from {scroll})", here.y);
    let _ = rows;
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

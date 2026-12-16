//! EVERY FOLDER FOLDS AND UNFOLDS BY ITS OWN ARROW (panel24, 1 December 2026; the owner: "every folder should show
//! the fold/expand on hover and it becomes an independent hover, and clicking on it only does folding/unfolding, and
//! does not change the current viewing folder"). The real press on a row's arrow, in the panel's tree on temporary
//! folders of generated files and the real folder facts service. A child of `folders_panel_tests.rs` (its scratch
//! folders, the board's example and its helpers).

use super::*;

/// The board's example with folders inside the open folder's neighbour: 100CANON › Day1 › Morning (a picture each).
fn harbour_with_days(root: &Path) -> PathBuf {
    let open = harbour(root);
    let day = open.parent().unwrap().join("100CANON").join("Day1");
    for dir in [day.clone(), day.join("Morning")] {
        std::fs::create_dir_all(&dir).unwrap();
        png(&dir.join("shot.png"), [200, 120, 40]);
    }
    open
}

fn has(rows: &[ui::TreeLine], name: &str) -> bool {
    rows.iter().any(|r| r.line.name == name && r.shape != Shape::Button as i32)
}

/// The middle of a row's arrow (its button: 24 px from 5 px before the chevron's box).
fn arrow_at(app: &ui::MainWindow, r: &ui::TreeLine) -> (f32, f32) {
    at(app, r, r.chevron_x + 7.0)
}

/// The log of what the rows asked the window for (a folder opened: kind 0; a path copied: kind 1).
fn opened(app: &ui::MainWindow) -> Rc<RefCell<Vec<(i32, String)>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    app.on_title_crumb({
        let log = log.clone();
        move |k, p| log.borrow_mut().push((k, p.to_string()))
    });
    log
}

/// A PRESS ON A NEIGHBOUR'S ARROW UNFOLDS IT AND OPENS NOTHING; A SECOND ONE FOLDS IT. 100CANON stands beside the open
/// folder and holds Day1, which holds Morning. Its arrow is drawn only while the pointer is on its row or on the
/// arrow, and the pointer on the arrow is not the pointer on the row (no row wash). The press: Day1 stands under it,
/// one step to the right, as a row with its thumbnail's place at once (no row moves when its count arrives); nothing
/// is opened, the open folder stays. Day1's own arrow unfolds it too (Morning). The second press on 100CANON's arrow
/// takes both away; a third brings both back (what the person unfolded stays while the tree shows). A press on the
/// name still opens the folder.
///
/// FALSIFIER (folder_tree.rs `child`, seen red: "Day1: not within 30 s"): no folders inside a folder the person
/// unfolded (`if false && (wish == Some(true) || …)`).
#[test]
fn a_press_on_a_neighbours_arrow_unfolds_it_and_opens_nothing() {
    let scratch = Scratch::new();
    let open = harbour_with_days(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let log = opened(&app);
    let rows = until(&app, &facts, &open, "100CANON knows its folder", |r| {
        r.iter().any(|l| l.line.name == "100CANON" && l.chevron_x >= 0.0) && !pending()
    });
    let beside = named(&rows, "100CANON").clone();
    assert!(beside.arrow_pointed && beside.folded, "a folded neighbour: its arrow shows under the pointer only");
    assert!(named(&rows, "Picks").chevron_x < 0.0, "a folder with no folder inside has no arrow");
    // The arrow's drawing: none with the pointer away, drawn with the pointer on the arrow, and no row wash there.
    hover(&app, 900.0, 500.0);
    flush();
    let always = find(&app, "FolderTreeRow::arrowglyph").len();
    let (x, y) = arrow_at(&app, &beside);
    hover(&app, x, y);
    flush();
    assert_eq!(find(&app, "FolderTreeRow::arrowglyph").len(), always + 1, "the arrow shows under the pointer");
    assert_eq!(find(&app, "FolderTreeRow::wash").len(), 0, "the pointer on the arrow is not the pointer on the row");
    let (nx, ny) = at(&app, &beside, beside.name_x + 10.0);
    hover(&app, nx, ny);
    flush();
    assert_eq!(find(&app, "FolderTreeRow::arrowglyph").len(), always + 1, "and with the pointer on the row");
    assert_eq!(find(&app, "FolderTreeRow::wash").len(), 1, "the row's own wash");
    // The press unfolds.
    hover(&app, x, y);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "Day1", |r| has(r, "Day1"));
    let (beside, day) = (named(&rows, "100CANON").clone(), named(&rows, "Day1").clone());
    assert!(!beside.folded && !beside.arrow_pointed, "unfolded: the arrow points down and stays");
    assert!(near(day.thumb_x, beside.thumb_x + 18.0) && day.shape == Shape::Photos as i32, "Day1 one step right, with its thumbnail's place");
    assert!(near(day.y, beside.y + beside.h), "directly under its folder");
    let places: Vec<(String, f32)> = rows.iter().filter(|r| r.shape != Shape::Button as i32).map(|r| (r.line.path.to_string(), r.y)).collect();
    let rows = until(&app, &facts, &open, "Day1 counted", |r| {
        for row in r.iter().filter(|r| r.shape != Shape::Button as i32) {
            if let Some((_, y)) = places.iter().find(|(p, _)| *p == row.line.path.as_str()) {
                assert!(near(row.y, *y), "{} moved when a later fact arrived", row.line.name);
            }
        }
        named(r, "Day1").chevron_x >= 0.0 && !pending()
    });
    assert!(log.borrow().is_empty(), "nothing is opened or copied");
    assert_eq!(feeding().as_deref(), Some(open.as_path()), "the open folder stays the open one");
    assert!(rows.iter().any(|r| r.line.open && r.line.name == "101CANON"), "and keeps its highlight");
    // A folder inside the unfolded neighbour unfolds too.
    let (dx, dy) = arrow_at(&app, named(&rows, "Day1"));
    hover(&app, dx, dy);
    click(&app, dx, dy);
    let rows = until(&app, &facts, &open, "Morning", |r| has(r, "Morning"));
    assert!(near(named(&rows, "Morning").thumb_x, beside.thumb_x + 36.0), "Morning two steps right");
    // The second press folds: both leave.
    let (x, y) = arrow_at(&app, named(&rows, "100CANON"));
    hover(&app, x, y);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "folded", |r| !has(r, "Day1"));
    assert!(!has(&rows, "Morning") && named(&rows, "100CANON").folded);
    // The third brings both back.
    click(&app, x, y);
    until(&app, &facts, &open, "unfolded again", |r| has(r, "Day1") && has(r, "Morning"));
    assert!(log.borrow().is_empty() && feeding().as_deref() == Some(open.as_path()), "still nothing opened");
    // A press on the name opens the folder, as before.
    click(&app, nx, ny);
    assert_eq!(*log.borrow(), vec![(0, beside.line.path.to_string())], "a press on the name opens the folder");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// FOLDING A FOLDER ABOVE THE OPEN ONE HIDES THE OPEN FOLDER'S ROW AND KEEPS IT OPEN: "EOS R5 II" holds the open
/// folder; its arrow always shows. The press: 100CANON and 101CANON leave the tree, the reveal button stays, nothing
/// is opened and the panel's open folder is the same. The second press: the open row is back, highlighted.
///
/// FALSIFIER (folder_tree.rs `drawing_order`, seen red: "folded: not within 30 s"): only the open folder folds
/// (`let inside = all || !shown || outline.unfolded(path) || path != outline.open;`).
#[test]
fn folding_a_folder_above_the_open_one_keeps_it_open() {
    let scratch = Scratch::new();
    let open = harbour_with_days(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let log = opened(&app);
    let rows = until(&app, &facts, &open, "the tree at rest", |r| has(r, "100CANON") && button(r).is_some() && !pending());
    let above = named(&rows, "EOS R5 II").clone();
    assert!(above.chevron_x >= 0.0 && !above.arrow_pointed && !above.folded, "a folder on the way down: its arrow always shows");
    let (x, y) = arrow_at(&app, &above);
    hover(&app, x, y);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "folded", |r| !has(r, "101CANON") && !pending());
    assert!(!has(&rows, "100CANON") && !has(&rows, "Picks") && button(&rows).is_some(), "its folders leave, the reveal button stays");
    assert!(named(&rows, "EOS R5 II").folded && named(&rows, "EOS R5 II").chevron_x >= 0.0, "it keeps its arrow, pointing right");
    assert!(log.borrow().is_empty(), "nothing is opened or copied");
    assert_eq!(feeding().as_deref(), Some(open.as_path()), "the open folder stays the open one");
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "unfolded", |r| has(r, "101CANON") && !pending());
    assert!(rows.iter().any(|r| r.line.open && r.line.name == "101CANON"), "the open row is back, highlighted");
    assert!(log.borrow().is_empty());
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE SHEET'S ROWS (run by name; `FALCON_PANEL24_DUMP`: where they go, `FALCON_PANEL_PHOTOS`: the approved test
/// set, whose names are never printed or written): generated folders holding linked real photos. The open folder
/// 101CANON with three folders inside (one with a photo, one empty, one that holds only a folder); beside it 100CANON,
/// unfolded by its arrow (two folders inside), and 102CANON, folded, with a folder inside. Written as set `arrows`
/// for the picture lane (`platform-tests/stage_look_panel24.rs`). Without the variables it does nothing.
#[test]
#[ignore = "writes the sheet's rows; run by name with FALCON_PANEL24_DUMP and FALCON_PANEL_PHOTOS"]
fn dump_the_arrows_for_the_sheet() {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let (Some(out), Some(photos)) = (var("FALCON_PANEL24_DUMP"), var("FALCON_PANEL_PHOTOS")) else { return };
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
    std::fs::create_dir_all(&out).unwrap();
    let made = out.join("gen-arrows");
    let _ = std::fs::remove_dir_all(&made);
    let next = std::cell::Cell::new(0usize);
    let fill = |dir: &Path, more: usize| {
        std::fs::create_dir_all(dir).unwrap();
        let k = next.get();
        next.set(k + 1);
        let (from, to) = (&real[(k * 5 + 2) % real.len()], dir.join("a0000.jpg"));
        if std::fs::hard_link(from, &to).is_err() {
            std::fs::copy(from, &to).unwrap();
        }
        for i in 0..more {
            std::fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
    };
    let camera = made.join("Photos").join("2026-10-24 Harbour").join("EOS R5 II");
    let open = camera.join("101CANON");
    fill(&camera.join("100CANON"), 47);
    fill(&camera.join("100CANON").join("Day 1"), 19);
    fill(&camera.join("100CANON").join("Day 2"), 27);
    fill(&open, 285);
    fill(&open.join("Selects"), 11);
    std::fs::create_dir_all(open.join("Scans")).unwrap();
    fill(&open.join("Trips").join("Coast"), 30);
    fill(&camera.join("102CANON"), 63);
    fill(&camera.join("102CANON").join("Morning"), 8);
    fill(&camera.join("103CANON"), 120);
    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    wire(&app);
    let facts = FolderFacts::for_test();
    let settled = |r: &[ui::TreeLine]| !pending() && r.iter().filter(|l| l.line.thumb_valid).count() >= 5;
    let rows = until(&app, &facts, &open, "the tree", |r| r.iter().any(|l| l.line.name == "100CANON" && l.chevron_x >= 0.0) && settled(r));
    let (x, y) = arrow_at(&app, named(&rows, "100CANON"));
    hover(&app, x, y);
    click(&app, x, y);
    hover(&app, 1800.0, 900.0);
    let rows = until(&app, &facts, &open, "100CANON unfolded", |r| {
        has(r, "Day 2") && r.iter().filter(|l| l.line.thumb_valid).count() >= 7 && named(r, "102CANON").chevron_x >= 0.0 && !pending()
    });
    super::smooth::dump_rows(&out, "arrows", &rows, app.get_folders_panel_content_h());
    println!("PANEL24-DUMP: arrows: {} rows", rows.len());
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// Measure the actual washes, including a neighbour's arrow which appears only under the pointer.
#[test]
fn the_arrow_wash_follows_the_picture_row_and_only_that_row() {
    let scratch = Scratch::new();
    let open = harbour_with_days(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "arrows", |r| has(r, "100CANON") && !pending());
    let in_row = |id, y: f32| find(&app, id).iter().map(rect)
        .find(|r| near(r.1 + r.3 / 2., y)).unwrap_or_else(|| panic!("missing {id} at {y}"));
    let photo = rect(&find(&app, "FolderTreeRow::photobtn")[0]);
    let other = rect(&find(&app, "FolderTreeRow::photobtn / IconBtn::iconwash")[0]);
    assert_eq!(other, (photo.0 + 2., photo.1 + 2., 24., 24.));
    for name in ["EOS R5 II", "101CANON", "100CANON"] {
        let row = named(&rows, name);
        let (x, y) = arrow_at(&app, row);
        hover(&app, x, y);
        flush();
        let button = in_row("FolderTreeRow::arrowbtn", y);
        let wash = in_row("FolderTreeRow::arrowbtn / IconBtn::iconwash", y);
        let glyph = in_row("FolderTreeRow::arrowglyph", y);
        assert_eq!(button, (x - 12., y - row.h / 2., 24., row.h));
        assert!(near(glyph.0 + glyph.2 / 2., x));
        if row.h == 32. {
            assert_eq!(wash, (x - 10., button.1 + 6., 20., 20.));
        } else {
            assert_eq!(row.h, 54.);
            assert_eq!(wash, (x - 10., button.1 + 4., 20., 46.));
            assert!(near(in_row("FolderTreeRow::thumb", y).0 - wash.0 - wash.2, 3.));
            if row.line.open {
                let h = in_row("FolderTreeRow::highlight", y);
                assert_eq!((wash.0 - h.0, wash.1 - h.1, h.1 + h.3 - wash.1 - wash.3), (3., 3., 3.));
            }
        }
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

//! THE OPEN FOLDER'S ROW FOLDS (fix21, 30 November 2026; the owner: "on folders panel the down arrow cannot be clicked
//! to fold the opened folder, it should be able to collapse the opened one so that the user can see the rest of the
//! folders at the same level instead of needing to scroll down a lot to see the next folder if the active folder has a
//! lot of subfolders"). The real press on the open folder's chevron, in the panel's tree on temporary folders of
//! generated files and the real folder facts service. A child of `folders_panel_tests.rs` (its scratch folders, the
//! board's example and its helpers).

use super::*;

/// The open folder's row (101CANON in the board's example).
fn open_row(rows: &[ui::TreeLine]) -> ui::TreeLine {
    rows.iter().find(|r| r.line.open).cloned().expect("the open folder's row")
}

fn has(rows: &[ui::TreeLine], name: &str) -> bool {
    rows.iter().any(|r| r.line.name == name && r.shape != Shape::Button as i32)
}

/// A PRESS ON THE OPEN FOLDER'S CHEVRON FOLDS ITS ROW, AND A SECOND ONE UNFOLDS IT: its folder inside (Picks) leaves the
/// tree and the reveal button follows the open folder's row directly; the open folder stays the open one (nothing is
/// opened, the reveal button names the same level); unfolded, Picks comes back with its count at once. The press's
/// target is the chevron's 24 px across the row's height: its outer edges fold too, a press on the row's name does not,
/// and a right click there copies the path as the row does. Another folder opened: the fold is forgotten.
///
/// FALSIFIER (seen red at BASE, no target on the chevron: "folded: not within 30 s", Picks stays).
#[test]
fn a_press_on_the_open_folders_chevron_folds_and_unfolds_it() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let log = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
    app.on_title_crumb({
        let log = log.clone();
        move |k, p| log.borrow_mut().push((k, p.to_string()))
    });
    let rows = until(&app, &facts, &open, "Picks counted", |r| {
        r.iter().any(|l| l.line.name == "Picks" && l.count == "1") && button(r).is_some()
    });
    let words = button(&rows).unwrap().words.clone();
    let here = open_row(&rows);
    assert!(here.chevron_x >= 0.0, "the open folder has its chevron");
    // The target's left edge (5 px before the chevron's box).
    let (x, y) = at(&app, &here, here.chevron_x - 4.0);
    hover(&app, x, y);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "folded", |r| !has(r, "Picks"));
    let here = open_row(&rows);
    let i = rows.iter().position(|r| r.line.open).unwrap();
    assert_eq!(rows[i + 1].shape, Shape::Button as i32, "the reveal button follows the folded row directly");
    assert_eq!(button(&rows).unwrap().words, words, "the reveal button names the same level");
    assert!(here.chevron_x >= 0.0, "the folded row keeps its chevron");
    assert!(log.borrow().is_empty(), "nothing is opened or copied");
    assert_eq!(feeding().as_deref(), Some(open.as_path()), "the open folder stays the open one");
    // A press on the open row's name neither opens nor unfolds.
    let (nx, ny) = at(&app, &here, here.name_x + 10.0);
    click(&app, nx, ny);
    let rows = until(&app, &facts, &open, "still folded", |_| true);
    assert!(!has(&rows, "Picks") && log.borrow().is_empty(), "a press on the name leaves the fold alone");
    // A right click on the chevron copies the path, as on the rest of the row, and leaves the fold alone.
    let (cx, cy) = at(&app, &here, here.chevron_x + 7.0);
    click_button(&app, cx, cy, PointerEventButton::Right);
    assert_eq!(*log.borrow(), vec![(1, here.line.path.to_string())], "a right click on the chevron copies the path");
    log.borrow_mut().clear();
    let rows = until(&app, &facts, &open, "still folded", |_| true);
    assert!(!has(&rows, "Picks"), "the right click leaves the fold alone");
    // The target's right edge unfolds; Picks is back with its count at once.
    let (x, y) = at(&app, &here, here.chevron_x + 18.0);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "unfolded", |r| has(r, "Picks"));
    assert_eq!(named(&rows, "Picks").count, "1", "Picks comes back with its count");
    // Folded, then another folder opened and this one again: it opens unfolded.
    let here = open_row(&rows);
    let (x, y) = at(&app, &here, here.chevron_x + 7.0);
    click(&app, x, y);
    until(&app, &facts, &open, "folded again", |r| !has(r, "Picks"));
    let other = open.parent().unwrap().join("100CANON");
    until(&app, &facts, &other, "100CANON open", |r| r.iter().any(|l| l.line.open && l.line.name == "100CANON"));
    until(&app, &facts, &open, "101CANON open again, unfolded", |r| has(r, "Picks"));
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}


/// A FOLDER INSIDE THE FOLDED OPEN FOLDER, OPENED ANOTHER WAY (the front page, "Go to folder"), IS STILL THE TREE'S: the
/// tree stays (its top line Harbour, as unfolded), the highlight moves to it, and the fold is forgotten (the new open
/// folder's level shows).
///
/// FALSIFIER (seen red without the fix: the top line "EOS R5 II"): `TreePanel::holds` reading only the drawn rows.
#[test]
fn a_folder_inside_the_folded_folder_opened_elsewhere_keeps_the_tree() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "Picks", |r| has(r, "Picks") && button(r).is_some());
    let here = open_row(&rows);
    let (x, y) = at(&app, &here, here.chevron_x + 7.0);
    click(&app, x, y);
    until(&app, &facts, &open, "folded", |r| !has(r, "Picks"));
    let picks = open.join("Picks");
    let rows = until(&app, &facts, &picks, "Picks open", |r| r.iter().any(|l| l.line.open && l.line.name == "Picks"));
    let first = rows.iter().find(|r| r.shape != Shape::Button as i32).map(|r| r.line.name.to_string());
    assert_eq!(first.as_deref(), Some("Harbour"), "the tree stays: its top line");
    assert_eq!(feeding().as_deref(), Some(picks.as_path()), "the feeder is open on Picks");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&picks));
}

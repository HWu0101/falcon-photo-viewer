//! "COPY PATH" IN THE PHOTO MENU OVER THE OPEN FOLDER (`Row::CopyPath`, `clipboard.rs` `menu_paths` and
//! `paths_copied_words`): the row sits directly after Select all in the photo menu and in the Review tile's menu (the
//! same component), and copies the path of the photo the menu was opened on (its JPG's, else its RAW's), or on the
//! counted menu every chosen photo's path, one a line in the list's order. The owner, 30 November 2026, asked whether
//! to add the row to both menus: "yes" (the board's card 19 puts it "beside Select all"). A child module of
//! `photo_menu_tests.rs` (its fixture and open sites).
use super::act::{click_target, targets, Target};
use super::*;

/// The open menu's rows' words, top to bottom.
fn words(app: &ui::MainWindow, review: bool) -> Vec<String> {
    targets(app, review).into_iter().filter_map(|t| if let Target::Item(_, w) = t { Some(w) } else { None }).collect()
}

/// A real click on the open menu's row with these words.
fn press(app: &ui::MainWindow, review: bool, row: &str) {
    let all = words(app, review);
    let t = targets(app, review).into_iter().find(|t| matches!(t, Target::Item(_, w) if w == row));
    assert!(click_target(app, review, &t.unwrap_or_else(|| panic!("the row {row} (rows: {all:?})"))), "{row} on screen");
}

/// THE ROW: in both menus "Copy path" comes right after Select all; on one photo it asks for the photo the menu was
/// opened on (the filmstrip's photo 1 while photo 0 is shown), on the counted menu for the selection; the paths are the
/// JPG's of a RAW + JPG pair, the RAW's of a RAW alone, the selection's in the list's order however it was chosen; one
/// path says "Path copied — …", several say how many.
///
/// FALSIFIERS: `photo_menu.rs` `act`: `(Row::CopyPath, false) => app.invoke_copy_shot_paths(f.idx, false)` (the counted
/// menu copies one path); `clipboard.rs` `shot_path`: the RAW first (the pair copies its RAW).
#[test]
fn copy_path_sits_after_select_all_and_copies_the_menus_photo_or_the_chosen_photos() {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let calls: Rc<RefCell<Vec<(i32, bool)>>> = Rc::default();
    let c = calls.clone();
    app.on_copy_shot_paths(move |idx, plural| c.borrow_mut().push((idx, plural)));
    for (site, review, set) in [
        (Site::Film(1), false, None),
        (Site::Film(5), false, Some([2, 5, 7])),
        (Site::ReviewTile(1), true, None),
        (Site::ReviewTile(5), true, Some([2, 5, 7])),
    ] {
        start(&app, &folder);
        if review {
            app.set_sel_row_count(1);
        }
        if let Some(picks) = set {
            folder.select(&app, &picks);
        }
        open_at(&app, &folder, site);
        let rows = words(&app, review);
        let at = rows.iter().position(|w| w == "Select all").unwrap_or_else(|| panic!("{site:?}: Select all ({rows:?})"));
        assert_eq!(rows.get(at + 1).map(String::as_str), Some("Copy path"), "{site:?}: Copy path right after Select all");
        press(&app, review, "Copy path");
        let idx = match site { Site::Film(i) | Site::ReviewTile(i) => i, _ => unreachable!() };
        assert_eq!(calls.take(), vec![(idx, set.is_some())], "{site:?}: the menu's photo, counted with a selection");
    }
    let shots = folder.shots.lock().unwrap();
    let none = crate::support::SelectSet::default();
    let one = |idx: i32, current: usize| crate::clipboard::menu_paths(&shots, current, &none, idx, false);
    assert_eq!(one(1, 0), ["X:/generated/p0001.nef"], "a RAW alone: its RAW");
    assert_eq!(one(2, 0), ["X:/generated/p0002.jpg"], "a RAW + JPG pair: its JPG");
    assert_eq!(one(-1, 5), ["X:/generated/p0005.jpg"], "no photo of its own (-1): the photo shown");
    let mut chosen = crate::support::SelectSet::default();
    for i in [7, 2, 5] {
        chosen.toggle(i);
    }
    assert_eq!(crate::clipboard::menu_paths(&shots, 0, &chosen, 5, true),
        ["X:/generated/p0002.jpg", "X:/generated/p0005.jpg", "X:/generated/p0007.jpg"], "the selection, in the list's order");
    assert_eq!(crate::clipboard::paths_copied_words("X:/a.jpg", 1), "Path copied — X:/a.jpg");
    assert_eq!(crate::clipboard::paths_copied_words("X:/a.jpg\nX:/b.jpg\nX:/c.jpg", 3), "3 paths copied");
}

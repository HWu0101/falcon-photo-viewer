//! "COPY PATH" IN THE PHOTO MENU ON A ROLL TILE (`roll_menu.rs` `RollRows::copy_path`): the row right after Select
//! all copies the path of the tile the menu was opened on (its JPG's, else its RAW's), or on the counted menu every
//! chosen photo's path, one a line in the roll's order, through the path copy's one body (`copy-paths`, a recorder
//! here: the clipboard is the system's). A child module of `roll_menu_tests.rs` (its rig).
use super::*;

/// THE ROW. FALSIFIER: `roll_menu.rs` `copy_path`: the menu's photo also on the counted row (one path, not three).
#[test]
fn copy_path_on_a_roll_tile_copies_its_photo_or_the_chosen_photos_in_the_rolls_order() {
    let rig = menu_rig(&["a", "b"], 3);
    let got: Rc<RefCell<Vec<(String, i32)>>> = Rc::default();
    let g = got.clone();
    rig.app.on_copy_paths(move |text, count| g.borrow_mut().push((text.to_string(), count)));
    rig.outline(0);
    let path = |rank: usize| {
        let s = rig.shown();
        let key = s.order.photos[rank];
        let node = &s.folders[&key.folder];
        let shot = node.record.shot(&node.path, key.row as usize);
        shot.jpg.or(shot.raw).expect("a file").display().to_string()
    };
    let r = rig.rank_of("b", 1);
    rig.menu_on(r);
    let words = rig.menu_words();
    let at = words.iter().position(|w| w == "Select all").unwrap_or_else(|| panic!("Select all ({words:?})"));
    assert_eq!(words.get(at + 1).map(String::as_str), Some("Copy path"), "right after Select all");
    assert!(rig.row_enabled("Copy path"));
    rig.press_row("Copy path");
    assert_eq!(got.take(), vec![(path(r), 1)], "the tile's photo, not the outlined one");
    assert!(!rig.app.get_ctx_open(), "the menu closed");
    let picks = [rig.rank_of("b", 2), rig.rank_of("a", 0), rig.rank_of("a", 2)];
    for &p in &picks {
        rig.click_with(p, true, false);
    }
    assert_eq!(rig.chosen().len(), 3, "three chosen");
    rig.menu_on(picks[0]);
    assert!(crate::photo_menu::facts(&rig.app).plural, "the counted menu");
    rig.press_row("Copy path");
    let mut ranks = picks.to_vec();
    ranks.sort_unstable();
    let all = ranks.iter().map(|&r| path(r)).collect::<Vec<_>>().join("\n");
    assert_eq!(got.take(), vec![(all, 3)], "every chosen photo, one a line, in the roll's order");
}

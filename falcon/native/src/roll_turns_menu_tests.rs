//! The Library menus' Rotate rows (`roll_menu.rs`'s `RollRows::turn`, `photo_menu.rs`; the brief LTURN, 24 November
//! 2026): the photo menu on a roll tile and the Review tile's menu over the Library, on the menu rows' rig (real
//! generated folders, the real manager, a real right press, a real click on a row found by its words). A child module of
//! `roll_review_tests.rs`. THE REFERENCE is the photo view's menus: the same rows, labels, counted bold rows, keys and
//! words. Each row names the edit that makes it fail.
use super::*;
use crate::roll_view::TurnsPhotoSide;

impl Rig {
    /// The journal's pending turn of the photo of `rank` (its folder's editing session), 0 when it has none.
    fn turns_of(&self, rank: usize) -> u8 {
        let s = self.shown();
        let key = s.order.photos[rank];
        let node = &s.folders[&key.folder];
        crate::library_persistence::sessions().unwrap().borrow().turn_of(node.record.folder, node.record.name(key.row as usize)).unwrap_or(0)
    }
}

/// THE PHOTO MENU ON A ROLL TILE: Rotate right and Rotate left are lit, with the photo view's words and keys; a click on
/// one turns the MENU's photo in its own folder and, the photo not being the outlined one, says the photo view's
/// "Rotated — NAME"; on a selection of three across two folders the counted rows ("Rotate 3 left") are lit and turn the
/// three as ONE action (one Undo) with the photo view's counted sentence; R with the menu open turns the menu's photo.
///
/// FALSIFIER: `photo_menu_core.rs`, `view`: the Rotate rows not enabled over the Library (`roll.is_some()`): dimmed.
#[test]
fn the_photo_menu_on_a_roll_tile_turns_its_photo_and_the_selection() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.outline(0);
    let x = rig.rank_of("b", 2);
    rig.menu_on(x);
    assert!(rig.row_enabled("Rotate right") && rig.row_enabled("Rotate left"), "lit over the Library");
    rig.press_row("Rotate right");
    assert_eq!((rig.turns_of(x), rig.turns_of(0)), (1, 0), "the menu's photo turned, not the outlined one");
    assert_eq!(rig.last_said(), crate::support::edit_on_subject("Rotated", &rig.stem(x)), "the photo view's words for a photo not on screen");
    rig.menu_on(x);
    assert!(rig.app.invoke_menu_action("rotcw".into(), true), "R with the menu open is the menu's");
    assert_eq!(rig.turns_of(x), 2, "R turned the menu's photo");
    assert!(!rig.app.get_ctx_open(), "and closed the menu");
    for (shoot, row) in [("a", 0), ("a", 1), ("b", 0)] { rig.click_with(rig.rank_of(shoot, row), true, false); }
    rig.menu_on(rig.rank_of("a", 1));
    let words = crate::support::bulk_rotate_label(3, false);
    assert!(rig.row_enabled(&words), "the counted row is lit");
    rig.press_row(&words);
    let three = [rig.rank_of("a", 0), rig.rank_of("a", 1), rig.rank_of("b", 0)].map(|r| rig.turns_of(r));
    assert_eq!(three, [3, 3, 3], "the three turned a quarter left");
    assert_eq!(rig.last_said(), crate::support::bulk_rotate_sentence(3, false, 0, 0, 0), "the photo view's counted sentence");
    rig.ctrl("z");
    let three = [rig.rank_of("a", 0), rig.rank_of("a", 1), rig.rank_of("b", 0)].map(|r| rig.turns_of(r));
    assert_eq!(three, [0, 0, 0], "ONE Undo took the three back");
}

/// THE REVIEW TILE'S MENU OVER THE LIBRARY: its Rotate right is lit and turns that tile's photo in its own folder.
///
/// FALSIFIER: `photo_menu_core.rs`, `view`: the Rotate rows not enabled over the Library (`roll.is_some()`, the Review
/// tile's menu over the Library too): dimmed.
#[test]
fn the_review_tile_s_menu_over_the_library_turns_its_photo() {
    let rig = panel_rig(&["a", "b"], 6);
    rig.outline(0);
    let x = rig.clear_of_panel(1);
    rig.click_with(x, true, false);
    rig.panel_open(3);
    right(&rig.app, rig.tile_at(0, 0));
    assert!(rig.app.get_sel_ctx_open(), "the Review tile's menu opened on the panel's tile");
    assert!(rig.row_enabled("Rotate right") && rig.row_enabled("Rotate left"), "lit over the Library");
    rig.press_row("Rotate right");
    rig.timer(1);
    assert_eq!((rig.turns_of(x), rig.turns_of(0)), (1, 0), "the tile's photo turned, not the outlined one");
}

/// THE SINGLE ROTATE ROW IS DIMMED EXACTLY WHEN THE PHOTO VIEW'S IS: for a PROVEN animated GIF (its verdict remembered
/// by folder and name, `roll_turns::proven_animated`), and not for an unchecked photo.
///
/// FALSIFIER (run red, `redA`): `roll_menu.rs`, `menu_for`: `rotate_blocked: false` (the row stays lit).
#[test]
fn a_proven_animated_gif_dims_the_library_menu_s_single_rotate_row() {
    let rig = menu_rig(&["a"], 4);
    let anim: Rc<RefCell<crate::tick::AnimatedGifs>> = Rc::default();
    crate::roll_view::wire_turns_photo(TurnsPhotoSide { anim: anim.clone(), mirror: Box::new(|_| {}) });
    let (r, s) = (rig.rank_of("a", 2), rig.shown());
    let node = &s.folders[&s.order.photos[r].folder];
    anim.borrow_mut().note_named(node.record.folder, node.record.name(s.order.photos[r].row as usize), true);
    rig.menu_on(r);
    assert!(!rig.row_enabled("Rotate right") && !rig.row_enabled("Rotate left"), "dimmed for the proven animated GIF");
    rig.app.set_ctx_open(false);
    rig.menu_on(rig.rank_of("a", 1));
    assert!(rig.row_enabled("Rotate right"), "lit for a photo nobody has proven animated");
}

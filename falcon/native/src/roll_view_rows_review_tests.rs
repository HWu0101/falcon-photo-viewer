//! VIEW EXIF ON A REVIEW PANEL TILE OVER THE LIBRARY, its photo one of several chosen photos (the brief ROWOPEN2, item 2):
//! `photo_menu_core.rs` (`view`: the row lit over the Library on the counted menu), `photo_menu.rs` and `roll_menu.rs`
//! (the Library's View EXIF opens the menu's own photo, `open_for_row`), `roll_open.rs` (`at_landing`). A child module of
//! `roll_review_tests.rs` for its panel rig (the real panel over the real roll, a real right press on its tile, a real
//! click on the row found by its words; the engine records the ranks it is asked). The landing and the photo view's
//! recorded callbacks are `roll_view_rows_tests.rs`'s (`land`, `record`).
use super::*;
use super::super::super::view_rows_rows::{asked, land, record, take};

/// A right press on a Review panel tile whose photo is one of two chosen photos opens the counted Review tile menu; its
/// View EXIF is lit and opens THAT tile's photo (not the first chosen, not the outlined one), and at the landing the
/// photo view's own row opens the floating EXIF panel for it, by its place in the landed list, at the right press's
/// point of the window. The chosen photos stay chosen.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`: View EXIF `!f.plural || roll.is_none()` (dark on the counted
/// menu over the Library).
#[test]
fn view_exif_on_a_review_tile_opens_its_photo_among_several_chosen() {
    let rig = panel_rig(&["a", "b"], 6);
    let log = record(&rig);
    rig.outline(0);
    let x = rig.clear_of_panel(1);
    let y = rig.clear_of_panel(x + 1);
    rig.click_with(x, true, false);
    rig.click_with(y, true, false);
    let chosen = rig.chosen();
    assert_eq!(chosen, [x, y]);
    rig.panel_open(3);
    let at = rig.tile_at(1, 1);
    right(&rig.app, at);
    assert!(rig.app.get_sel_ctx_open() && crate::photo_menu::facts(&rig.app).plural, "the counted Review tile menu opened on the second chosen photo");
    assert!(rig.row_enabled("View EXIF"), "View EXIF is lit on one of several chosen photos");
    rig.press_row("View EXIF");
    assert_eq!(asked(&rig), [y], "the right-clicked tile's photo is opened");
    assert!(take(&log).is_empty(), "nothing before the landing");
    let keys = rig.shown().order.photos.to_vec();
    land(&rig, &keys);
    assert_eq!(take(&log), [format!("float-exif-open{:?}", (y as i32, at.0, at.1))], "the photo's EXIF panel at the right press's point");
    assert_eq!(rig.chosen(), chosen, "the chosen photos stay chosen");
}

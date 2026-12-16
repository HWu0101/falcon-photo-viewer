//! THE ONE PHOTO MENU OVER THE LIBRARY (the clean-up's step 1.6 (c)): the Library's half of
//! `photo_menu_component_tests.rs`, on the roll's rig (a child of `photo_menu_library_tests.rs`, whose table it walks).
//!
//! THE MENU'S SIZE, RECORDED (an instrument, ignored in the suite): for every state of the Library's table
//! (`library_cases`) and every live term flipped with the menu open (`live_flips`), the open
//! menu's panel in the window. `FALCON_MENU_SIZE_LIB=<file>` writes, `FALCON_MENU_SIZE_LIB_REF=<file>` compares. Made at
//! BASE `55e6debd`, compared at its head.

use super::*;

/// THE MENU'S SIZE IN EVERY STATE OF THE LIBRARY'S TABLE, as at BASE (the instrument above).
#[test]
#[ignore = "an instrument: FALCON_MENU_SIZE_LIB=<file> writes, FALCON_MENU_SIZE_LIB_REF=<file> compares"]
fn the_librarys_menus_keep_their_size_in_every_state() {
    let rig = menus_rig();
    let mut lines = Vec::new();
    for (name, open, _) in library_cases(&rig) {
        rig.calm();
        open(&rig);
        lines.push(format!("{name} | as opened: {}", pm::component::panel_rect(&rig.app)));
        for (term, flip) in pm::live_flips() {
            let back = flip(&rig.app);
            flush();
            lines.push(format!("{name} | {term}: {}", pm::component::panel_rect(&rig.app)));
            back(&rig.app);
            flush();
        }
    }
    assert!(lines.len() > 11 * 10, "the table ran ({} lines)", lines.len());
    pm::act::keep_or_compare_at(&lines, std::env::var_os("FALCON_MENU_SIZE_LIB"), std::env::var_os("FALCON_MENU_SIZE_LIB_REF"));
}

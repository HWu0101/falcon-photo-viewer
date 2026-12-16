//! The corner stub, `CornerStub` (ui/panels.slint; the clean-up, step 1.4 f, 23 November 2026): the one declared option
//! no other row holds both values of, its second glass source (`second`). The rest of the stub is held by the rows that
//! name `magstub` and `infostub` (`float_gap_tests.rs`, `glass_wire_tests.rs`, `tipgeom_glass_tests.rs`,
//! `tipgeom_info_develop_tests.rs`, `tipgeom_keys_compare_tests.rs`, `tipgeom_theme_pixels_tests.rs`) and by the
//! glass pictures lane (`platform-tests/stage_look_glasspics.rs`). Mounted from `float_gap_tests.rs` (the corner surfaces).

use crate::glass_wire_tests::items_with_id;
use crate::test_rig::{boot, frame};

/// THE SECOND GLASS SOURCE IS THE "i" STUB'S ALONE: with the new glass chosen and both panels minimised (Panels at
/// Today's), each stub mounts its glass picture from the scene model's canvas; the "i" stub (`second: true`) also
/// mounts its picture through the real backdrop, for A/B Compare, and the magnifier stub (`second` left false) does not.
/// With legacy blur neither stub mounts a picture.
///
/// FALSIFIER (panels.slint): drop `&& root.second` from the `dpicture` mount in `CornerStub` (the magnifier stub mounts a
/// second picture), or `second: true;` from the `infostub` host in main_window.slint (the "i" stub loses it).
#[test]
fn the_corner_stubs_second_glass_source_is_the_info_stubs_alone() {
    let app = boot(1400.0, 900.0);
    app.set_glass_on(true);
    app.set_glass_pills(false);
    app.set_raw_open(true);
    app.set_raw_min(true);
    app.set_info_open(true);
    app.set_info_min(true);
    frame(&app);
    assert!(app.get_raw_stub_mounted() && app.get_info_stub_mounted(), "premise: both stubs are on screen");
    // Every item of the part, drawn or not (`items_with_id`: a picture whose slot is not planned is mounted but hidden).
    let n = |id: &str| items_with_id(&app, id).len();
    assert_eq!(
        (n("MainWindow::magstub / CornerStub::picture"), n("MainWindow::magstub / CornerStub::dpicture")),
        (1, 0),
        "the magnifier stub: its scene picture, and no second source"
    );
    assert_eq!(
        (n("MainWindow::infostub / CornerStub::picture"), n("MainWindow::infostub / CornerStub::dpicture")),
        (1, 1),
        "the \"i\" stub: its scene picture and its real-backdrop picture"
    );
    app.set_glass_on(false);
    frame(&app);
    for id in [
        "MainWindow::magstub / CornerStub::picture",
        "MainWindow::magstub / CornerStub::dpicture",
        "MainWindow::infostub / CornerStub::picture",
        "MainWindow::infostub / CornerStub::dpicture",
    ] {
        assert_eq!(n(id), 0, "{id}: no picture with legacy blur");
    }
}

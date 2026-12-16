//! THE TITLE BAR'S COUNTER AND COUNT CHIPS IN A LIBRARY ENTERED WITH NO PHOTO EVER OPENED (30 November 2026; brief
//! `BRIEF-FIX21B-three-things-in-the-library-and-on-the-start-screen.md`, job 2; the owner: "before opening a photo in
//! photo view, if I just start and stay in library the 3 buttons (count, flag, reject) are missing"). The groups' rig
//! (`roll_groups_tests`: the real `MainWindow` under Slint's testing backend, the real `RollModel` over a made-up tree):
//! the photo view never had a list (`count-all` stays 0, as when Falcon starts into the Library); the Library's numbers
//! are the ones its own frame writes. Then the REAL presses on the three through the window.

use super::*;
use crate::test_rig::{all, point_click};

/// With no photo ever opened, the Library's title bar shows the counter ("1/132", the roll's first photo of its 132)
/// and the flag and reject counts (the whole Library's, 0 and 0); a press on the counter opens the Sort menu with the
/// folder overview, a press on either count opens the Review panel over the Library, as they do once a photo has been
/// opened.
///
/// FALSIFIER (main_window.slint, seen red): the `MainToolbar` mount's `count-all: root.rv-count-all` back to
/// `root.count-all` (the photo view's 0: the three are not mounted).
#[test]
fn the_counter_and_both_counts_show_and_answer_in_a_library_entered_with_no_photo_opened() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    show(&app, &view);
    assert_eq!(app.get_count_all(), 0, "premise: the photo view never had a list");
    let mut chips: Vec<_> = all(&app, "HudChip").into_iter().filter(|r| r.1 < 44.0 && r.2 > 0.0).collect();
    chips.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(chips.len(), 3, "the counter and the two counts: {chips:?}");
    let labels: Vec<String> = E::find_by_element_id(&app, "HudChip::hudlabel")
        .map(|e| e.accessible_label().unwrap_or_default().to_string()).collect();
    assert_eq!(labels, [format!("1/{R_PHOTOS}"), "0".to_owned(), "0".to_owned()], "the Library's own numbers");
    let mid = |r: (f32, f32, f32, f32)| (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    // The counter: the Sort menu, with the folder overview.
    let (x, y) = mid(chips[0]);
    point_click(&app, x, y);
    assert!(app.get_sort_open() && app.get_sort_overview_shown(), "the counter opens the Sort menu with the overview");
    app.set_sort_open(false);
    flush();
    // The flag count and the reject count: the Review panel over the Library.
    for (i, what) in [(1, "the flag count"), (2, "the reject count")] {
        let (x, y) = mid(chips[i]);
        point_click(&app, x, y);
        assert!(app.get_sel_open(), "{what} opens the Review panel");
        app.set_sel_open(false);
        flush();
    }
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

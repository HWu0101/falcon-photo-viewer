//! THE REVIEW PANEL'S FIRST PICTURE WHEN IT OPENS (the lag round, 1 December 2026, item 2: the first response after
//! rest). The photo view's rig of the parent file (`PhotoRig`): the panel at rest, closed, the person browses to
//! another photo, and opens it again. Picture 0 is what the window paints before any tick has run (the window's own
//! work only); every picture after it follows one tick of the panel's frame work.

use super::PhotoRig;
use crate::review_rows::Source;
use crate::test_rig::{flush, frame};

/// A picture of the panel: (list place, first photo of the rows, last photo of the rows, heading count).
type Shown = (i32, Option<i32>, Option<i32>, i32);

/// What a picture of the panel shows: where its list stands, the first and last photo of the model's real rows, and
/// the count in its heading.
fn shown(rig: &PhotoRig) -> Shown {
    use slint::Model;
    let (vp_y, _) = Source::Folder.view(&rig.app);
    let rows = rig.app.get_sel_rows();
    let idx: Vec<i32> = (0..rows.row_count()).filter_map(|r| rows.row_data(r)).filter(|r| r.a.valid).map(|r| r.a.idx).collect();
    (vp_y.round() as i32, idx.first().copied(), idx.last().copied(), rig.app.get_count_out_col1())
}

/// The pictures from the open (picture 0, no tick yet) until the panel stands as at rest: the first picture that
/// shows the rest's state, and the states seen.
fn from_open(rig: &PhotoRig) -> (Option<usize>, Vec<Shown>) {
    rig.app.set_sel_open(true);
    flush();
    frame(&rig.app);
    let mut seen = vec![shown(rig)];
    for _ in 0..6 {
        rig.tick();
        seen.push(shown(rig));
    }
    let rest = *seen.last().unwrap();
    (seen.iter().position(|s| *s == rest), seen)
}

/// THE MEASURE (run by name): 1000 photos listed of 1250. The panel at rest on photo 900, closed (a tick sees it
/// closed); opened again on the same photo, and opened again after the person browsed to photo 200 with it closed.
#[test]
#[ignore = "a measurement; run by name"]
fn measure_the_review_panel_opened_again() {
    let rig = PhotoRig::open(1000);
    rig.current.set(900);
    rig.ticks(4);
    for (what, to) in [("on the same photo", 900usize), ("after browsing to photo 200", 200)] {
        rig.app.set_sel_open(false);
        rig.ticks(2);
        rig.current.set(to);
        rig.ticks(1);
        let (first, seen) = from_open(&rig);
        println!("LAG13-REVIEW opened again {what}: the first picture as at rest: {first:?}; pictures (list place, first and last photo of the rows, heading count): {seen:?}");
    }
}

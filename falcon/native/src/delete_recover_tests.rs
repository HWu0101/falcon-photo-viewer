use crate::tipgeom_tests::SlideRig;
use crate::tipgeom_tests::{numbered_photos};

/// R46, "It costs nothing when it isn't showing", measured the way the movement's was (debug build, so an upper bound
/// on the release build; the drawing isn't measured, as the test backend has no renderer). At 16,000 photos on
/// HWU_8000: the tick's step with nothing lit (the usual case: one borrow and a test), the landing's reading of 1,000
/// photos an Undo move brought back from all over the folder, and the worst lit frame judging all 1,000 on the strip
/// and the grid. Printed for the record; the bounds are loose on purpose.
///
/// FALSIFIER (L28): match the files with a pass over them per photo (a list, not a set): the landing's bound. That an
/// unlit edge is never judged at all is pinned by source (`the_blue_edge_is_read_at_the_landing_and_judged_after_the_grid`),
/// as an empty judgement is too cheap to time.
#[test]
fn the_blue_edge_costs_nothing_unlit_at_16000_photos() {
    let all = numbered_photos(16_000);
    let rig = SlideRig::new(all.clone(), "HWU_8000", true, true);
    let stage = crate::blue_edge::Stage { current: 8000, halves: None };
    let unlit = (0..2_000).map(|_| {
        let t = std::time::Instant::now();
        crate::delete_recover::step_blue_edge(&rig.app, &rig.land.film, rig.now.get(), stage, 8000.0, all.len());
        t.elapsed()
    }).max().unwrap();
    // Every 16th photo, 1,000 of them, back at once, none of them on the stage.
    let back: Vec<std::path::PathBuf> = (8..16_000).step_by(16).map(|i| std::path::PathBuf::from(format!("HWU_{i:04}.jpg"))).collect();
    let identity: Vec<Option<usize>> = (0..all.len()).map(Some).collect();
    let t = std::time::Instant::now();
    rig.land.film.edge.borrow_mut().landed(Some(&identity), &back, &all, stage);
    let read = t.elapsed();
    let mut lit = std::time::Duration::ZERO;
    for _ in 0..30 {
        let t = std::time::Instant::now();
        crate::delete_recover::step_blue_edge(&rig.app, &rig.land.film, rig.now.get(), stage, 8000.0, all.len());
        lit = lit.max(t.elapsed());
    }
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_7992"), "premise: lit, the nearest on the left");
    eprintln!(
        "blue edge cost at 16,000 photos (debug build): unlit step worst {:.4} ms, landing's read of 1,000 back {:.3} ms, lit frame worst {:.3} ms",
        unlit.as_secs_f64() * 1e3, read.as_secs_f64() * 1e3, lit.as_secs_f64() * 1e3,
    );
    // Wall-clock bounds are judged on the developer PC only (Windows), where these numbers are the record.
    // The Mac build runs on a shared 3-core machine beside other tests, where one call's worst time is the
    // scheduler's doing; there the run still happens and prints.
    if cfg!(windows) {
        assert!(unlit < std::time::Duration::from_millis(1), "unlit, the step is a borrow and a test: {unlit:?}");
        assert!(read < std::time::Duration::from_millis(50), "the read is one pass over the list: {read:?}");
        assert!(lit < std::time::Duration::from_millis(5), "a lit frame: {lit:?}");
    }
}

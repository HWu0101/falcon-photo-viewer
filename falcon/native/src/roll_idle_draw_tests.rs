//! IDLEDRAW (27 November 2026): A SETTLED LIBRARY ASKS FOR NO FRAME. The owner, told that the Library redrew the window
//! about 120 times a second while nothing moved: "fix the idle redraw too in this round".
//!
//! The roll draws in Slint's `BeforeRendering`, which Slint calls INSIDE the frame's property tracking (the window's
//! redraw tracker, `WindowInner::draw_contents`): every Slint property the roll reads with tracking while it draws
//! becomes a reason for the next frame. Slint's animation clock is such a property, and Slint writes it at every turn
//! of its event loop (`update_timers_and_animations`); a tracked read of it in the draw (it was `roll_outline::now`)
//! made every turn ask for a frame, for ever. These rows evaluate the roll's real draw under a tracker as Slint's frame
//! does, then advance Slint's clock a tick at a time (16 ms) and count the ticks that ask for a frame.
//!
//! FALSIFIER: `roll_outline.rs`, `now`: read the clock with tracking (`i_slint_core::animations::current_tick()`
//! outside `evaluate_no_tracking`): the settled roll asks for a frame at every tick (180 of 180).
use super::*;
use std::pin::Pin;

pub(super) type Tracker = Pin<Box<i_slint_core::properties::PropertyTracker>>;

/// One frame as Slint draws it: the roll's draw inside the window's tracker.
pub(super) fn frame(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, tracker: &Tracker) {
    tracker.as_ref().evaluate_as_dependency_root(|| view.render(app, Some((&gpu.0, &gpu.1, &gpu.2))));
}

/// `ticks` turns of Slint's clock, 16 ms each: whether each asked for a frame (and that frame drawn when it did).
pub(super) fn asked(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, tracker: &Tracker, ticks: usize) -> Vec<bool> {
    (0..ticks)
        .map(|_| {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
            let ask = tracker.as_ref().is_dirty();
            if ask {
                frame(app, view, gpu, tracker);
            }
            ask
        })
        .collect()
}

/// A roll of 12 photos with its tiles landed, the first photo current and its outline's fade ended: nothing to show.
fn settled(gpu: Gpu) -> (Gpu, ui::MainWindow, RollView, Tracker) {
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 12, true);
    let first = view.shown_snapshot().unwrap().order.photos[0];
    view.session.as_mut().unwrap().current = Current::Photo(first);
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        crate::roll_picture::PICTURE_WORK.with(|n| n.set(0));
        draw(&app, &mut view, &gpu);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
        if crate::roll_picture::PICTURE_WORK.with(|n| n.get()) == 0 && !view.picture().unwrap().outline_pending() {
            break;
        }
        assert!(Instant::now() < end, "the picture never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    let tracker: Tracker = Box::pin(Default::default());
    frame(&app, &mut view, &gpu, &tracker);
    (gpu, app, view, tracker)
}

/// THE ROW: three seconds of a settled roll's ticks (180 at 16 ms) ask for no frame.
#[test]
fn a_settled_roll_asks_for_no_frame_while_the_clock_runs() {
    let Some(gpu) = require_gpu() else { return };
    let (gpu, app, mut view, tracker) = settled(gpu);
    let n = asked(&app, &mut view, &gpu, &tracker, 180).into_iter().filter(|&a| a).count();
    assert_eq!(n, 0, "frames asked by a settled roll over 180 ticks of Slint's clock");
}

/// What must still move does, at every tick and from the first: the current photo's outline moving to another tile
/// fades, and each tick of its fade asks for the next frame until it lands; then the roll is quiet again.
#[test]
fn the_outlines_fade_asks_every_tick_until_it_lands_then_none() {
    let Some(gpu) = require_gpu() else { return };
    let (gpu, app, mut view, tracker) = settled(gpu);
    let second = view.shown_snapshot().unwrap().order.photos[1];
    view.session.as_mut().unwrap().current = Current::Photo(second);
    frame(&app, &mut view, &gpu, &tracker); // the frame the move asks for (`RollView::moved_to`'s request)
    assert!(view.picture().unwrap().outline_pending(), "the outline fades to the second tile");
    let ticks = asked(&app, &mut view, &gpu, &tracker, 120);
    let moving = ticks.iter().take_while(|&&a| a).count();
    assert!(moving >= 2, "the fade asks for its frames: {moving} ticks");
    assert!(!view.picture().unwrap().outline_pending(), "the fade landed");
    assert!(ticks[moving..].iter().all(|&a| !a), "after it lands no tick asks: {ticks:?}");
}

//! THE REVIEW PANEL OPENS AT THE CURRENT PHOTO, WHICHEVER RUNS FIRST AFTER THE OPEN (Codex reviews 121 and 123, 2
//! December 2026). The photo view's rig of the parent file (`PhotoRig`), and for the first picture after a rest a
//! window the app's renderer draws (`test_rig::boot_drawn`) with the real tick at rest
//! (`frame_control::tick_wake_tests::Resting`) whose body is the panel's frame work. The input wakes the tick; the
//! window's draw or the wake's zero-delay timer takes the wake, makes the panel (`frame_control::make_tree`), runs the
//! tick, and the draw runs the handlers of what the tick wrote, so the list takes the place the tick asks for (its
//! `changed feed`) in the first picture. At full rate a tick can come between the open and the making of the panel's
//! list; the opening's scroll waits for that list (`sel-vp-live`).

use super::PhotoRig;
use crate::frame_control::tick_wake_tests::{step, Resting};
use crate::test_rig::boot_drawn;
use slint::Model;
use std::cell::Cell;
use std::rc::Rc;

/// What a picture of the panel shows: where its list stands, and the first and last photo of its rows.
fn shown(rig: &PhotoRig) -> (i32, Option<i32>, Option<i32>) {
    let photos: Vec<i32> = rig.model.iter().flat_map(|r| std::iter::once(r.a.idx).chain(r.has_b.then_some(r.b.idx))).collect();
    (rig.app.get_sel_vp_y().round() as i32, photos.first().copied(), photos.last().copied())
}

/// THE FIRST PICTURE OF THE REVIEW PANEL OPENED BY ITS KEY AFTER A REST STANDS AT THE CURRENT PHOTO. 1000 photos
/// listed of 1250, motion off. The panel open at photo 0, closed; the person browses to photo 900 with it closed and
/// leaves the app alone; then presses the panel's key (its action, `toggle-sel-panel`). The first picture, drawn by the
/// app's renderer, shows the list where the panel then stands at rest: well down the list, with photo 900 among its
/// rows. `timer_first`: the wake's zero-delay timer is served before that picture (the Mac's display link serves timers
/// before it draws; winit serves them as a turn of the event loop begins), else the picture comes before any timer.
///
/// The draw's hook is set here as the posture sets it (`TickPosture::arm_wake`), so the draw-first row stands on the
/// renderer's order alone (the posture's own setting is `tick_wake_tests`' row).
fn first_picture_after_the_key_at_rest(timer_first: bool) {
    let (app, drawn) = boot_drawn(1200.0, 800.0);
    let rig = Rc::new(PhotoRig::open_on(1000, app));
    rig.app.set_sel_open(false);
    rig.ticks(2);
    rig.current.set(900);
    rig.ticks(1);
    drawn.draw();
    // The rest: the tick's body is the panel's frame work.
    let (r, runs) = (rig.clone(), Rc::new(Cell::new(0u32)));
    let n = runs.clone();
    let tick = Resting::new(&rig.app, move || {
        n.set(n.get() + 1);
        r.frame_work(None);
    });
    i_slint_renderer_femtovg::before_draw::set(Some(crate::frame_control::wake_at_draw));
    // The key: the window's event hook notes the input, then Slint runs the key's action; then the picture.
    runs.set(0);
    tick.input();
    rig.app.invoke_toggle_sel_panel();
    if timer_first {
        step(1);
        assert_eq!(runs.get(), 1, "premise: the wake's timer ran the tick before the picture");
    }
    drawn.draw();
    let first = shown(&rig);
    assert!(rig.app.get_sel_open(), "premise: the key opened the panel");
    // Where the panel stands at rest on photo 900.
    rig.ticks(6);
    drawn.draw();
    let rest = shown(&rig);
    assert!(rest.0 < -1000 && rest.1.is_some_and(|a| a <= 900) && rest.2.is_some_and(|b| b >= 900),
        "premise: at rest the list stands well down, photo 900 among its rows ({rest:?})");
    assert_eq!(first, rest, "the first picture after the key stands where the panel stands at rest (list place, first and last photo of the rows)");
}

/// [`first_picture_after_the_key_at_rest`], the picture before any timer: the window's draw takes the wake.
///
/// FALSIFIER (vendor/i-slint-renderer-femtovg/lib.rs `internal_render_with_post_callback`, seen red: "the first
/// picture after the key stands where the panel stands at rest"): the hook runs where the window's "before rendering"
/// hook is told (`before_draw::run(..)` moved to just before `RenderingState::BeforeRendering` is notified, inside
/// `draw_contents`), the state before review 121's fix: the tick asks for the place after Slint ran the frame's
/// `changed` handlers, and the first picture shows the list at its top.
#[test]
fn the_first_picture_of_the_review_panel_opened_by_its_key_after_a_rest_stands_at_the_current_photo() {
    first_picture_after_the_key_at_rest(false);
}

/// [`first_picture_after_the_key_at_rest`], the wake's timer served before the picture: the timer takes the wake.
///
/// FALSIFIER (frame_control.rs `serve_wake`, seen red: "the first picture after the key stands where the panel stands
/// at rest"): the timer's taker runs the tick without making the window's tree (`make_tree` only for a draw): the
/// tick finds the panel's list not made and waits for it, and the first picture shows the list at its top.
#[test]
fn the_first_picture_of_the_review_panel_opened_by_its_key_after_a_rest_stands_at_the_current_photo_when_the_timer_comes_first() {
    first_picture_after_the_key_at_rest(true);
}

/// THE REVIEW PANEL OPENED AGAIN AT FULL RATE STANDS AT THE CURRENT PHOTO, ALSO WHEN THE TICK COMES BETWEEN THE OPEN
/// AND THE MAKING OF ITS LIST (Codex review 123, the second finding). 1000 photos listed of 1250. The panel open at
/// photo 0, closed; the person browses to photo 900 and presses the panel's key within 2 seconds of other input: the
/// regular tick (16 ms) runs before the next picture makes the panel's list, with the list's height kept from the
/// earlier opening. Then the pictures and ticks go on: the list stands well down, photo 900 among its rows.
///
/// FALSIFIER (review_selection.rs `step_selection`, seen red: "the list stands at the current photo"): the opening's
/// scroll takes the kept height as the made list's (`&& app.get_sel_vp_live()` removed): the tick asks for the place
/// before the list is made, the list's making takes that request unapplied, and the list stays at its top.
#[test]
fn the_review_panel_opened_again_with_a_tick_before_its_list_is_made_stands_at_the_current_photo() {
    let rig = PhotoRig::open(1000);
    rig.app.set_sel_open(false);
    rig.ticks(2);
    rig.current.set(900);
    rig.ticks(1);
    assert!(rig.app.get_sel_vp_h() > 0.0, "premise: the list's height is kept from the earlier opening");
    // The key, then the regular tick before the next picture.
    rig.app.invoke_toggle_sel_panel();
    rig.frame_work(None);
    rig.ticks(6);
    let at = shown(&rig);
    assert!(rig.app.get_sel_open(), "premise: the key opened the panel");
    assert!(at.0 < -1000 && at.1.is_some_and(|a| a <= 900) && at.2.is_some_and(|b| b >= 900),
        "the list stands at the current photo, well down, photo 900 among its rows ({at:?})");
}

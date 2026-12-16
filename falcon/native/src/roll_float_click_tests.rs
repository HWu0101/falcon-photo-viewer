//! THE FLOATING HEADING TAKES THE CLICK (30 November 2026; brief
//! `BRIEF-FIX21B-three-things-in-the-library-and-on-the-start-screen.md`, job 3; the owner: "Clicking on the floating
//! glass folder name in library when scrolled down should return to the top of that folder instead of doing nothing and
//! let the mouse click through it onto the photo behind it"). The groups' rig (`roll_groups_tests`: the real
//! `MainWindow` under Slint's testing backend, the real `RollModel` over a made-up tree), and the REAL presses through
//! the window.

use super::*;
use i_slint_core::items::PointerEventButton;
use std::cell::Cell;

/// The floating heading's box in the window, `[x, y, w, h]`.
fn float_box(app: &ui::MainWindow) -> [f32; 4] {
    boxes(app, "RollStage::floathead")[0]
}

/// Scrolls down into the slice named `name` (its heading wholly out above the roll's top, 60 px of its tiles above it
/// too) and answers its heading's top in the roll.
fn down_into(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, name: &str) -> f64 {
    let snap = show(app, view);
    let at = snap.order.slices.iter().position(|x| crate::roll_headings::name_words(x) == name).unwrap();
    let y = snap.layout.heading_rect(at).unwrap().y;
    let total = TOP_PAD + snap.layout.height() + END_PAD;
    app.invoke_roll_seek(((y + 24.0 + 60.0 + TOP_PAD) / (total - f64::from(app.get_roll_view_h()))) as f32);
    show(app, view);
    assert!(app.get_roll_float_on(), "premise: the floating heading shows");
    assert_eq!(app.get_roll_float().name.as_str(), name, "premise: it names {name}");
    y
}

/// A click on the floating heading brings its folder's own heading back to the roll's top, where the roll's first
/// heading stands at the very top (6 px under the roll's upper edge), at once; the floating heading goes; nothing under
/// it is pressed (no tile's press or release reaches the roll, so no photo opens and nothing is chosen). The pointer
/// over it shows no tile's hover. A right press on it does nothing (no photo menu, no move); a drag that starts on it
/// and ends on a tile presses nothing and moves nothing; the wheel over it still scrolls the roll.
///
/// FALSIFIERS (each seen red): in roll.slint drop the floating heading's branch of `rollpointer`'s `pointer-event` (the
/// press goes through to the tile under it: the roll hears it, the roll does not move); or in roll_view.rs make
/// `Seek::Heading(y)` stand the roll at `y - TOP_PAD` (the heading at the roll's very edge, not where the first heading
/// stands).
#[test]
fn a_click_on_the_floating_heading_brings_its_folder_back_to_the_top_and_presses_nothing_under_it() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    // What the roll hears of the pointer.
    let heard: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let h = heard.clone();
    app.on_roll_tile_pointer(move |_, _, _, _| h.borrow_mut().push("tile-pointer"));
    let h = heard.clone();
    app.on_roll_tile_choose(move |_, _, _, _| h.borrow_mut().push("tile-choose"));
    let h = heard.clone();
    app.on_roll_tile_menu(move |_, _, _, _| { h.borrow_mut().push("tile-menu"); false });
    let hover_on = Rc::new(Cell::new(None));
    let o = hover_on.clone();
    app.on_roll_hover_changed(move |on, _, _| o.set(Some(on)));
    let roll_top = boxes(&app, "MainWindow::rollstage")[0][1];

    let trip = down_into(&app, &view, "Trip");
    let f = float_box(&app);
    let (cx, cy) = (f[0] + f[2] / 2.0, f[1] + f[3] / 2.0);
    // The pointer over it: no tile's hover under it.
    pointer(&app, cx, cy + 300.0, None);
    pointer(&app, cx, cy, None);
    assert_eq!(hover_on.get(), Some(false), "no tile's hover under the floating heading");
    // A right press: nothing.
    let at = view.borrow().pos(&app);
    crate::test_rig::click_button(&app, cx, cy, PointerEventButton::Right);
    show(&app, &view);
    assert_eq!((heard.borrow().clone(), view.borrow().pos(&app)), (vec![], at), "a right press does nothing");
    // A drag that starts on it and ends on a tile: nothing.
    pointer(&app, cx, cy, Some(true));
    pointer(&app, cx, cy + 300.0, None);
    pointer(&app, cx, cy + 300.0, Some(false));
    show(&app, &view);
    assert_eq!((heard.borrow().clone(), view.borrow().pos(&app)), (vec![], at), "a drag from it presses and moves nothing");
    // The click.
    pointer(&app, cx, cy, None);
    pointer(&app, cx, cy, Some(true));
    pointer(&app, cx, cy, Some(false));
    show(&app, &view);
    assert_eq!(heard.borrow().as_slice(), &[] as &[&str], "nothing under it hears the press");
    assert_eq!(view.borrow().pos(&app), trip, "the roll stands at Trip's heading");
    assert!((top_of(&app, "Trip") - roll_top - TOP_PAD as f32).abs() < 0.5,
        "Trip's heading {} px under the roll's top, as the first heading at the very top", top_of(&app, "Trip") - roll_top);
    assert!(!app.get_roll_float_on(), "the floating heading goes (its folder's own heading is in view)");
    // The wheel over it scrolls the roll.
    down_into(&app, &view, "Trip");
    let at = view.borrow().pos(&app);
    let f = float_box(&app);
    crate::test_rig::wheel(&app, f[0] + f[2] / 2.0, f[1] + f[3] / 2.0, -120.0);
    show(&app, &view);
    assert!(view.borrow().pos(&app) > at, "the wheel over it scrolls the roll ({} after {at})", view.borrow().pos(&app));
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// A PERSON CLICKS THE LIBRARY'S UP BUTTON (drift item 2, 2 December 2026; the owner's NV5, 15 November 2026: "an up
/// button that takes the user to the 1st photo of the currently browsed folder(subfolder, not the whole year's top if
/// opened a huge multilayered folder)"). At the very top the roll already stands at its first folder's first photo:
/// the button is held and a click moves nothing. Scrolled down into Trip with the floating heading showing, it is ready,
/// and a click brings Trip's heading to the roll's top where the first heading stands at the very top (6 px under the
/// roll's upper edge), at once, never the Library's top; then it is held. With Trip's heading only partly above the
/// roll's top (the floating heading not showing) a click does the same.
///
/// FALSIFIERS: in roll_view.rs the Up click reads `float_heading_top` (the partly-above click moves nothing; seen red);
/// in roll_headings.rs `up_at` without `pos - top >= near` (never held: ready at the very top).
#[test]
fn the_up_button_brings_the_folder_at_the_rolls_top_back_to_its_first_photo() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    let roll_top = boxes(&app, "MainWindow::rollstage")[0][1];
    let up = boxes(&app, "LibraryBottomBar::upbutton")[0];
    let (cx, cy) = (up[0] + up[2] / 2.0, up[1] + up[3] / 2.0);
    let click_up = |app: &ui::MainWindow| {
        pointer(app, cx, cy, None);
        pointer(app, cx, cy, Some(true));
        pointer(app, cx, cy, Some(false));
    };
    // The very top: held, and a click moves nothing.
    let snap = show(&app, &view);
    let at = view.borrow().pos(&app);
    assert!(!app.get_roll_up_ready(), "at the very top the Up button is held");
    click_up(&app);
    show(&app, &view);
    assert_eq!(view.borrow().pos(&app), at, "a click on the held button moves nothing");
    // Down into Trip, the floating heading showing: ready; a click brings Trip back to its first photo.
    let trip = down_into(&app, &view, "Trip");
    assert!(app.get_roll_up_ready(), "inside Trip the Up button is ready");
    click_up(&app);
    show(&app, &view);
    assert_eq!(view.borrow().pos(&app), trip, "the roll stands at Trip's heading");
    assert!((top_of(&app, "Trip") - roll_top - TOP_PAD as f32).abs() < 0.5,
        "Trip's heading {} px under the roll's top, as the first heading at the very top", top_of(&app, "Trip") - roll_top);
    assert!(!app.get_roll_up_ready(), "at Trip's first photo the button is held");
    // Trip's heading only partly above the roll's top: no floating heading, and Up does the same.
    let total = TOP_PAD + snap.layout.height() + END_PAD;
    app.invoke_roll_seek(((trip + 10.0) / (total - f64::from(app.get_roll_view_h()))) as f32);
    show(&app, &view);
    assert!(!app.get_roll_float_on(), "premise: no floating heading");
    assert!(view.borrow().pos(&app) > trip + 5.0, "premise: Trip's heading partly above the roll's top");
    assert!(app.get_roll_up_ready(), "partly above, the Up button is ready");
    click_up(&app);
    show(&app, &view);
    assert_eq!(view.borrow().pos(&app), trip, "the roll stands at Trip's heading again");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

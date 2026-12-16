//! The Library's bottom bar in the full view (19 November 2026; the owner, 18 November: "yes to both"): while the
//! Library is shown in the full view the bar is hidden; a movement of the pointer shows it; it hides again when the
//! wait (`reveal-linger-sec`) has passed without one, except while the pointer is on the bar. In the window nothing of
//! it is active. A hidden bar takes no input. The floating heading stands 8 px under the window's top edge in the full
//! view. A child module of `roll_view_tests.rs`: its window, its generated tree and its helpers; the pointer and the
//! recording engine are `roll_open_tests.rs`'s. Each row names the edit that makes it fail. "Interface motion" is off
//! (the rig's `boot`) unless a row says otherwise, so the bar is shown or hidden at once.

use super::*;
use super::open::{mouse, wired};
use slint::platform::Key;
use std::cell::RefCell;

type Asked = Rc<RefCell<Vec<(Arc<RollSnapshot>, usize)>>>;
const BAR: &str = "RollStage::bottombar";

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}
fn full(app: &ui::MainWindow, on: bool) {
    app.set_immersive(on);
    flush();
}
/// The clock moves by `ms` (animations and timers).
fn tick(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    flush();
}
fn bar(app: &ui::MainWindow) -> (f32, f32, f32, f32) {
    rect(app, BAR).expect("the bar is mounted")
}
fn opacity(app: &ui::MainWindow) -> f32 {
    E::find_by_element_id(app, BAR).next().expect("the bar is mounted").computed_opacity()
}
fn shown_bar(app: &ui::MainWindow) -> bool {
    let o = opacity(app);
    assert!(o == 0.0 || o == 1.0, "with motion off the bar is wholly shown or wholly hidden ({o})");
    o == 1.0
}
/// The pointer moves to `at`.
fn move_to(app: &ui::MainWindow, at: (f32, f32)) {
    mouse(app, at.0, at.1, None);
    flush();
}
/// A press and a release at `at`, with no movement before them.
fn tap(app: &ui::MainWindow, at: (f32, f32)) {
    mouse(app, at.0, at.1, Some(true));
    flush();
    mouse(app, at.0, at.1, Some(false));
    flush();
}
/// Whether a press and release at `at` reached the roll (the engine was asked for the tile under it).
fn reaches_roll(app: &ui::MainWindow, asked: &Asked, at: (f32, f32)) -> bool {
    asked.borrow_mut().clear();
    tap(app, at);
    !asked.borrow().is_empty()
}
/// A wheel step at `at` (where the pointer is).
fn wheel_at(app: &ui::MainWindow, at: (f32, f32), dy: f32) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(at.0, at.1),
        delta_x: 0.0,
        delta_y: dy,
        phase: i_slint_core::input::TouchPhase::Cancelled,
    });
    flush();
}
/// The Library over one shoot of 600 photos, wired to a recording engine, in the look asked for.
fn setup(glass: bool) -> (ui::MainWindow, Rc<RefCell<RollView>>, Asked) {
    let app = boot(1280.0, 800.0);
    looks(&app, glass);
    let tree = Tree::new(vec!["a".into()], 600, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 600, true);
    (app, view, asked)
}
/// A point inside the bar's place that is also inside a tile (a click there reaches a tile when the bar lets it).
fn bar_point(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) -> (f32, f32) {
    let b = bar(app);
    let snap = super::open::shown(view);
    for rank in 0..snap.order.photos.len() {
        let t = snap.layout.tile_rect(rank).expect("a tile");
        let (x0, y0) = super::open::in_window(app, view, t.x, t.y);
        let (x1, y1) = (x0 + t.w as f32, y0 + t.h as f32);
        let (l, r, top, bot) = (x0.max(b.0 + 2.0), x1.min(b.0 + b.2 - 2.0), y0.max(b.1 + 2.0), y1.min(b.1 + b.3 - 2.0));
        if l + 4.0 < r && top + 4.0 < bot {
            return ((l + r) / 2.0, (top + bot) / 2.0);
        }
    }
    panic!("no tile under the bar's place");
}
const ROLL: (f32, f32) = (400.0, 300.0);

/// IN THE WINDOW the bar is shown and takes a click, whatever the pointer does, after any time.
///
/// FALSIFIER: in roll.slint make `bar-live` `root.bar-up` alone (the hiding active outside the full view): the bar is
/// hidden from the start.
#[test]
fn full_view_bar_in_the_window_is_always_shown_and_takes_a_click() {
    for glass in [false, true] {
        let (app, view, asked) = setup(glass);
        let at = bar_point(&app, &view);
        assert!(shown_bar(&app), "glass {glass}: shown at the start");
        move_to(&app, ROLL);
        tick(20_000);
        assert!(shown_bar(&app), "glass {glass}: shown long after a movement");
        move_to(&app, at);
        tick(20_000);
        assert!(shown_bar(&app) && !reaches_roll(&app, &asked, at), "glass {glass}: shown and taking the click");
        wheel_at(&app, at, -120.0);
        tick(20_000);
        assert!(shown_bar(&app) && !reaches_roll(&app, &asked, at), "glass {glass}: still, after a wheel step and time");
    }
}

/// ENTERING THE FULL VIEW with a still pointer (resting on the bar's place): the bar is hidden at once and a click at a
/// point inside its place reaches the roll.
///
/// FALSIFIER: in roll.slint drop the `changed full-view` handler's `root.bar-up = false;` and start `bar-up` true (the
/// bar left shown), or leave the bar's input on while hidden (`live: root.bar-live` → `live: true`).
#[test]
fn full_view_entering_hides_the_bar_and_its_place_is_the_rolls() {
    for glass in [false, true] {
        let (app, view, asked) = setup(glass);
        // Choose a tile under the full-view bar first. The roll moves under a stationary pointer
        // on entry; recomputing the click position after entry would move that pointer.
        full(&app, true);
        let at = bar_point(&app, &view);
        full(&app, false);
        let b = bar(&app);
        assert!(at.0 >= b.0 && at.0 < b.0 + b.2 && at.1 >= b.1 && at.1 < b.1 + b.3);
        move_to(&app, at);
        assert!(!reaches_roll(&app, &asked, at), "glass {glass}: in the window the bar takes the click");
        full(&app, true);
        assert!(!shown_bar(&app), "glass {glass}: hidden on entering");
        assert!(reaches_roll(&app, &asked, at), "glass {glass}: a click at the bar's place reaches the roll");
        assert!(!shown_bar(&app), "glass {glass}: the click without a movement does not show it");
    }
}

/// A MOVEMENT over the roll shows the bar; before the wait has passed it is still shown; after it, hidden. A later
/// movement starts the wait again.
///
/// FALSIFIERS: in roll.slint give `bartimer` `running: false` (the timer never started: shown forever); drop the
/// `bartimer.restart()` in `pointer-at` (the timer not restarted by a later movement: hidden 3 s after the first).
#[test]
fn full_view_a_movement_shows_the_bar_until_the_wait_has_passed() {
    for glass in [false, true] {
        let (app, _view, _) = setup(glass);
        move_to(&app, ROLL);
        full(&app, true);
        assert!(!shown_bar(&app));
        move_to(&app, (ROLL.0 + 10.0, ROLL.1));
        assert!(shown_bar(&app), "glass {glass}: a movement shows it");
        tick(2_900);
        assert!(shown_bar(&app), "glass {glass}: before the wait");
        tick(200);
        assert!(!shown_bar(&app), "glass {glass}: after the wait");
        move_to(&app, (ROLL.0 + 20.0, ROLL.1));
        tick(2_000);
        move_to(&app, (ROLL.0 + 30.0, ROLL.1));
        tick(2_000);
        assert!(shown_bar(&app), "glass {glass}: a later movement starts the wait again");
        tick(1_100);
        assert!(!shown_bar(&app), "glass {glass}: the wait after the later movement");
    }
}

/// THE WAIT FOLLOWS THE SETTING: with 5 seconds the bar is still shown after 4 and hidden after 5.
///
/// FALSIFIER: in the window's mount give the roll `bar-wait: 3s` (a fixed 3).
#[test]
fn full_view_the_wait_follows_the_setting() {
    let (app, _view, _) = setup(true);
    app.set_reveal_linger_sec(5);
    move_to(&app, ROLL);
    full(&app, true);
    move_to(&app, (ROLL.0 + 10.0, ROLL.1));
    tick(4_000);
    assert!(shown_bar(&app), "shown after 4 s");
    tick(1_000);
    assert!(!shown_bar(&app), "hidden after 5 s");
}

/// THE POINTER ON THE BAR keeps it past the wait; after it leaves the bar the wait starts and then the bar hides.
///
/// FALSIFIER: in roll.slint drop `&& !root.on-bar` from `bartimer`'s `running` (the exception removed).
#[test]
fn full_view_the_pointer_on_the_bar_keeps_it() {
    for glass in [false, true] {
        let (app, _view, _) = setup(glass);
        move_to(&app, ROLL);
        full(&app, true);
        move_to(&app, (ROLL.0 + 10.0, ROLL.1));
        let b = bar(&app);
        let on = (b.0 + 3.0, b.1 + 3.0);
        move_to(&app, on);
        assert!(shown_bar(&app));
        tick(10_000);
        assert!(shown_bar(&app), "glass {glass}: the pointer on the bar keeps it");
        move_to(&app, ROLL);
        tick(2_900);
        assert!(shown_bar(&app), "glass {glass}: the wait starts when the pointer leaves the bar");
        tick(200);
        assert!(!shown_bar(&app), "glass {glass}: hidden after the wait");
    }
}

/// A WHEEL STEP AND A KEY ALONE do not show the bar.
///
/// FALSIFIER: in roll.slint count every change of the pointer's place as a movement (drop the
/// `x != root.ptr-x || y != root.ptr-y` test in `pointer-at`): the wheel step's own event shows it after the pointer
/// was last seen elsewhere by the other layer.
#[test]
fn full_view_a_wheel_step_or_a_key_does_not_show_the_bar() {
    for glass in [false, true] {
        let (app, view, _) = setup(glass);
        let at = bar_point(&app, &view);
        move_to(&app, at);
        full(&app, true);
        assert!(!shown_bar(&app));
        wheel_at(&app, at, -120.0);
        assert!(!shown_bar(&app), "glass {glass}: a wheel step does not show it");
        tick(500);
        assert!(!shown_bar(&app), "glass {glass}: nor later");
        super::open::hold(&app, Key::RightArrow, true);
        super::open::hold(&app, Key::RightArrow, false);
        flush();
        assert!(!shown_bar(&app), "glass {glass}: a key does not show it");
        let _ = view;
    }
}

/// LEAVING THE FULL VIEW while the bar is hidden: shown and taking a click at once.
///
/// FALSIFIER: in roll.slint make `bar-live` `root.bar-up` (the hidden state kept on leaving).
#[test]
fn full_view_leaving_shows_the_bar_at_once() {
    for glass in [false, true] {
        let (app, view, asked) = setup(glass);
        let at = bar_point(&app, &view);
        move_to(&app, at);
        full(&app, true);
        assert!(!shown_bar(&app));
        full(&app, false);
        let at = {
            let b = bar(&app);
            let _ = at;
            (b.0 + 3.0, b.1 + 3.0)
        };
        assert!(shown_bar(&app), "glass {glass}: shown at once");
        assert!(!reaches_roll(&app, &asked, at), "glass {glass}: and taking the click at once");
        tick(20_000);
        assert!(shown_bar(&app), "glass {glass}: and kept (the timer stopped)");
    }
}

/// WITH "INTERFACE MOTION" OFF the bar's opacity is 0 or 1 at every moment; with it on, the bar fades (an opacity
/// between) on `chip-reveal`'s time.
///
/// FALSIFIER: in roll.slint make `bar-eff` `root.bar-k` (the fade not gated).
#[test]
fn full_view_with_motion_off_the_bar_never_fades() {
    let (app, _view, _) = setup(true);
    move_to(&app, ROLL);
    full(&app, true);
    for step in 0..40 {
        let o = opacity(&app);
        assert!(o == 0.0 || o == 1.0, "motion off, step {step}: opacity {o}");
        if step == 5 {
            move_to(&app, (ROLL.0 + 10.0, ROLL.1));
        }
        tick(100);
    }
    let o = opacity(&app);
    assert!(o == 0.0 || o == 1.0, "motion off, the end: opacity {o}");
    // With motion on the same steps pass through a fade (the row proves the gate, not only a missing fade).
    app.set_motion_ui(true);
    flush();
    assert_eq!(opacity(&app), 0.0, "motion on: hidden before the movement");
    move_to(&app, (ROLL.0 + 20.0, ROLL.1));
    let seen: Vec<f32> = (0..30).map(|_| { tick(16); opacity(&app) }).collect();
    assert!(seen.iter().any(|&o| o > 0.0 && o < 1.0) && seen.last() == Some(&1.0), "motion on: a fade to 1 ({seen:?})");
}

/// THE FLOATING HEADING in the full view stands 8 px under the window's top edge, on the tiles' left edge, while the
/// first heading in view is scrolled out, as it stands 8 px under the roll's upper edge in the window.
///
/// FALSIFIER: in roll_headings.rs make `FLOAT_TOP` 9.0 (both places move by 1 px).
#[test]
fn full_view_the_floating_heading_stands_8_px_under_the_windows_top() {
    for glass in [false, true] {
        let app = boot(1280.0, 800.0);
        looks(&app, glass);
        let tree = Tree::new(vec!["a".into(), "b".into()], 300, None);
        let (view, _) = wired(&app, &tree, 1);
        library(&app, true);
        until(&app, &mut view.borrow_mut(), 600, true);
        wheel(&app, -400.0, i_slint_core::input::TouchPhase::Cancelled);
        for on in [false, true] {
            full(&app, on);
            // One tick, then the headings placed as `RollView::render` places them (the rig draws no picture).
            view.borrow_mut().frame(&app, Some(Path::new("R")));
            let v = crate::roll_picture::View {
                pos: view.borrow().pos(&app),
                width: f64::from(app.get_roll_view_w()),
                height: f64::from(app.get_roll_view_h()),
                reach: f64::from(app.get_under_top()),
                scale: f64::from(app.window().scale_factor()),
            };
            crate::roll_headings::place(&app, &super::open::shown(&view), &v);
            flush();
            assert!(app.get_roll_float_on(), "glass {glass}, full view {on}: the floating heading shows");
            let stage = rect(&app, "MainWindow::rollstage").expect("the roll");
            let head = rect(&app, "RollStage::floathead").expect("the floating heading");
            let left = super::open::shown(&view).layout.tile_rect(0).expect("a tile").x as f32;
            assert_eq!(head.1 - stage.1, 8.0, "glass {glass}, full view {on}: 8 px under the roll's upper edge");
            assert_eq!(head.0 - stage.0, left + 2.0, "glass {glass}, full view {on}: 2 px right of the tiles' left edge");
            if on {
                assert_eq!((stage.0, stage.1), (0.0, 0.0), "glass {glass}: the roll fills the window");
                assert_eq!(head.1, 8.0, "glass {glass}: 8 px under the window's top edge");
            }
        }
    }
}

/// THE POINTER ON THE UPPER BAR of a narrow window (library_narrow_bar_tests.rs) keeps the bars past the wait, as on the
/// bar; after it leaves, the wait starts and then both hide.
///
/// FALSIFIER: in roll.slint drop `levelsarea.has-hover ||` from `on-bar`.
#[test]
fn full_view_the_pointer_on_the_upper_bar_keeps_the_bars() {
    let (app, _view, _) = setup(true);
    app.window().set_size(slint::LogicalSize::new(560.0, 800.0));
    app.set_roll_levels_ready(4);
    app.set_roll_timeline(true);
    flush();
    move_to(&app, ROLL);
    full(&app, true);
    move_to(&app, (ROLL.0 + 10.0, ROLL.1));
    let b = rect(&app, "RollStage::levelsbar").expect("the upper bar");
    move_to(&app, (b.0 + 3.0, b.1 + 3.0));
    assert!(shown_bar(&app));
    tick(10_000);
    assert!(shown_bar(&app), "the pointer on the upper bar keeps the bars");
    move_to(&app, ROLL);
    tick(2_900);
    assert!(shown_bar(&app), "the wait starts when the pointer leaves the upper bar");
    tick(200);
    assert!(!shown_bar(&app), "hidden after the wait");
}

//! THE FIRST INPUT AFTER REST IS SERVED BY A TICK AT ONCE (the lag round, 1 December 2026, item 2: "the first response
//! after rest is not a tick late"). The posture of the real tick ([`TickPosture`]) on a Slint timer under the testing
//! backend, its clock moved by hand ([`Resting`]): at rest the tick runs 8 times a second; an input snaps it back to
//! full rate and, because it was resting, runs the tick's body at once: at the start of the window's next picture
//! (`wake_at_draw`, the renderer's draw entry), or by a zero-delay single shot, which the event loop runs right after
//! the input's own handling, rather than 16 ms later.

use super::TickPosture;
use crate::test_rig::boot_drawn;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// THE REAL TICK AT REST, for the rows of this file and of others (the Review panel's, `review_wake_tests.rs`): `body`
/// is the tick's body, on a Slint timer started at the full rate and run as `start` runs it (`regular_tick`: a pending
/// wake is taken first, its window's tree made), given to the posture with the window it serves as `start` gives them
/// ([`TickPosture::arm_wake`]); then the posture rests and two seconds of quiet pass on the testing backend's clock.
/// The timer stops when this is dropped.
pub(crate) struct Resting {
    timer: Rc<slint::Timer>,
    posture: Rc<TickPosture>,
}

impl Resting {
    pub(crate) fn new(app: &crate::ui::MainWindow, body: impl FnMut() + 'static) -> Self {
        crate::test_rig::backend();
        let timer = Rc::new(slint::Timer::default());
        let posture = Rc::new(TickPosture { timer: Rc::downgrade(&timer), full: Cell::new(true), last_activity: Cell::new(Instant::now()), wake: RefCell::default() });
        let body: Rc<super::TickBody> = Rc::new(RefCell::new(body));
        posture.arm_wake(&body, app);
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(super::support::TICK_FULL_MS), move || super::regular_tick(&body));
        posture.set_full(false, "quiet");
        step(2000);
        Self { timer, posture }
    }

    /// An input reaches the window: the window's event hook notes it before Slint handles the event.
    pub(crate) fn input(&self) {
        self.posture.note_activity(Instant::now(), "window event");
    }
}

impl Drop for Resting {
    fn drop(&mut self) {
        self.timer.stop();
    }
}

/// The testing backend's clock moves on by `ms` (its timers fire on the way).
pub(crate) fn step(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// THE FIRST TICK AFTER AN INPUT AT REST COMES AT ONCE, AND AN INPUT AT FULL RATE ADDS NO TICK. The tick rests (8 a
/// second) for two seconds; an input comes and the window draws nothing: the tick's body runs within the next
/// millisecond of the window's clock, and again 16 ms after the input (the full rate, counted from the input). A second
/// input at full rate runs nothing extra: the next tick is the full rate's.
///
/// FALSIFIER (frame_control.rs `TickPosture::note_activity`, seen red: "the first tick after an input at rest"): the
/// snap only restarts the timer at full rate (`if was_resting { self.wake_now(); }` removed): the tick comes 16 ms
/// after the input (the figure of the code before this round).
#[test]
fn the_first_tick_after_an_input_at_rest_comes_at_once() {
    let now_ms = i_slint_backend_testing::get_mocked_time;
    let app = crate::test_rig::boot(400.0, 300.0);
    let runs = Rc::new(RefCell::new(Vec::<u64>::new()));
    let r = runs.clone();
    let tick = Resting::new(&app, move || r.borrow_mut().push(now_ms()));
    let at = now_ms();
    runs.borrow_mut().clear();
    tick.input();
    for _ in 0..20 {
        step(1);
    }
    let seen: Vec<u64> = runs.borrow().iter().map(|t| t - at).collect();
    assert!(seen.first().is_some_and(|&t| t <= 1), "the first tick after an input at rest came within 1 ms of it (ms after the input: {seen:?})");
    assert!(seen.contains(&16), "the full rate follows, counted from the input (ms after the input: {seen:?})");
    // At full rate: an input adds no tick.
    let at = now_ms();
    runs.borrow_mut().clear();
    tick.input();
    for _ in 0..15 {
        step(1);
    }
    let seen: Vec<u64> = runs.borrow().iter().map(|t| t - at).collect();
    assert!(seen.len() <= 1, "an input at full rate adds no tick (ms after the input: {seen:?})");
}

/// THE PICTURE AN INPUT AT REST ASKS FOR IS DRAWN AFTER ITS TICK. After a quiet spell the window can draw the input's
/// picture in the same turn of the event loop, before Slint serves its timers (the Windows redraw throttle asks for an
/// immediate paint; Codex review 118). The order driven here is that one: the input, then the picture, drawn by the
/// app's renderer through its own draw entry (`test_rig::Drawn::draw`), and only then the timers. The tick's body has
/// run when the picture is drawn; a second picture, the zero-delay timer and the next 15 ms add no second run for the
/// same input; the regular tick follows 16 ms after the input. A picture of ANOTHER window on the same thread (on the
/// Mac the toolbar's own window) drawn first leaves the wake for the window it serves (Codex review 123).
///
/// FALSIFIER (frame_control.rs `TickPosture::arm_wake`, seen red: "the tick ran before the picture"): the posture does
/// not set the draw's hook (`i_slint_renderer_femtovg::before_draw::set(Some(wake_at_draw))` removed): no call at the
/// draw entry, the wake waits for the zero-delay timer, after the picture.
/// FALSIFIER (frame_control.rs `serve_wake`, seen red: "a picture of another window"): the window drawn is not
/// compared with the wake's (`if drawn.is_some_and(..) { return; }` removed): the other window's draw runs the tick.
#[test]
fn the_picture_an_input_at_rest_asks_for_is_drawn_after_its_tick() {
    let (app, drawn) = boot_drawn(400.0, 300.0);
    let (_other_app, other) = boot_drawn(200.0, 100.0);
    drawn.draw();
    other.draw();
    let runs = Rc::new(Cell::new(0u32));
    let r = runs.clone();
    let tick = Resting::new(&app, move || r.set(r.get() + 1));
    runs.set(0);
    tick.input();
    other.draw();
    assert_eq!(runs.get(), 0, "a picture of another window leaves the wake for the window it serves");
    // The input's picture, before any timer is served.
    drawn.draw();
    assert_eq!(runs.get(), 1, "the tick ran before the picture");
    drawn.draw();
    for _ in 0..15 {
        step(1);
    }
    assert_eq!(runs.get(), 1, "no second run for the same input (a second picture and the zero-delay timer find none)");
    step(1);
    assert_eq!(runs.get(), 2, "the regular tick follows 16 ms after the input");
}

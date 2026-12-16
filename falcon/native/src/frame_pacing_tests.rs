//! ZOOMFIX (27 November 2026): how the window asks for its frames on Windows and Linux (the vendored winit backend's
//! timer throttle, `vendor/i-slint-backend-winit/frame_throttle.rs`, `FalconPacer`), driven with the rows' own clock.
//!
//! The owner (27 November 2026, on the Review jump list's zoom): "what the user is currently interacting always comes
//! first". What was measured (agent_scratch/jumpzoom/PROGRESS-ZOOMFIX.md): the timer's period does not add to a
//! frame's cost (Slint's repeated timer counts from its own firing, so a frame longer than the period is followed at
//! once, and asking at the end of each frame gave the same frames a second); what the throttle did cost was the first
//! frame of every hover, click or wheel turn coming a whole period after the ask, and one more frame nobody asked
//! for at the end of every run of frames. These rows hold the two decisions that remove them, and the pace while
//! frames are wanted.

use std::time::{Duration, Instant};

use i_slint_backend_winit::{FalconAsk, FalconPacer, FalconTick};

/// The period at 120 Hz as the throttle computes it (whole milliseconds, Slint's timers).
const PERIOD: Duration = Duration::from_millis(8);

/// The first ask after a quiet spell is drawn at once; an ask within a period of the last frame asked waits for the
/// timer's tick, so frames are never asked faster than the period.
/// FALSIFIER: `FalconPacer::ask` always answering `AtTick` (upstream: the first frame a period after the ask) fails
/// "the first ask".
#[test]
fn the_first_ask_after_a_quiet_spell_is_drawn_at_once() {
    let t0 = Instant::now();
    let mut p = FalconPacer::default();
    assert_eq!(p.ask(t0, PERIOD), FalconAsk::Now, "the first ask: drawn at once, not a period later");
    assert_eq!(p.ask(t0 + Duration::from_millis(3), PERIOD), FalconAsk::AtTick, "an ask 3 ms after a frame was asked waits for the tick");
    assert_eq!(p.ask(t0 + PERIOD, PERIOD), FalconAsk::Now, "an ask a whole period after: a quiet spell again, drawn at once");
    // a tick that asked a frame is the last ask: within a period of it, the next ask waits
    let t1 = t0 + Duration::from_millis(40);
    assert_eq!(p.tick(t1, true), FalconTick::Redraw);
    assert_eq!(p.ask(t1 + Duration::from_millis(5), PERIOD), FalconAsk::AtTick, "an ask 5 ms after a tick's frame waits for the tick");
}

/// While frames are wanted every tick asks one (an animation, or a pointer that keeps moving: the pace is the
/// period's, as upstream's); the first tick that finds nothing pending asks nothing and stops the timer, so a run of
/// frames ends with the last frame that was asked for.
/// FALSIFIER: `FalconPacer::tick` always answering `Redraw` (upstream asked the window at every tick before it
/// looked) fails "the tick with nothing pending".
#[test]
fn a_tick_asks_a_frame_only_while_one_is_pending() {
    let t0 = Instant::now();
    let mut p = FalconPacer::default();
    let _ = p.ask(t0, PERIOD); // the first ask starts the timer (`the_first_ask_after_a_quiet_spell_is_drawn_at_once`)
    // an animation: something is pending at each of ten ticks
    let mut asked = 0;
    for k in 1..=10u32 {
        if p.tick(t0 + PERIOD * k, true) == FalconTick::Redraw {
            asked += 1;
        }
    }
    assert_eq!(asked, 10, "every tick with a frame pending asks for it");
    assert_eq!(p.tick(t0 + PERIOD * 11, false), FalconTick::Stop, "the tick with nothing pending: no frame, the timer stops");
}

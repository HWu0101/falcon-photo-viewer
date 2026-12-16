//! ZOOMFIX part 2 (27 November 2026): speculative loading steps back while the person drives frames, and is back the
//! moment the hand stops. The owner: "what the user is currently interacting always comes first". The clock is the
//! vendored winit backend's (`falcon_interaction.rs`: a frame drawn after an input); the hold is the publish gate's
//! `Driven` row (`publish_gate::driven_publish_arm`), which parks speculative full-res publishes and holds the fast
//! tier's speculation, the displayed photo and the other exempt work going on.

use std::time::{Duration, Instant};

use crate::support::{self, GateArm, PublishGate};

fn ms(v: u64) -> Option<Duration> {
    Some(Duration::from_millis(v))
}

/// The ladder as the tick asks it, with no Settings sheet, the interaction arm armed and no efficiency posture.
fn arm(since_motion: Option<Duration>, since_input: Option<Duration>, since_driven: Option<Duration>) -> GateArm {
    support::driven_publish_arm(
        support::efficiency_publish_arm(support::speculative_publish_arm(false, since_motion, since_input, true), false),
        since_motion,
        since_driven,
    )
}

/// While a frame the person drove is recent (a hover over the jump list: no browse, no drag), speculative work is not
/// handed out: the full-res publishes park and the fast tier's speculative frames are held; the displayed photo's are
/// not. When the frame ages past the window, speculation is handed out again at the ladder's own answer. A browse
/// (whose steps are driven frames too) keeps its runway, and a drag keeps its own row.
/// FALSIFIER: `driven_publish_arm` returning `arm` unchanged fails "a frame driven 100 ms ago".
#[test]
fn a_frame_the_person_drove_holds_speculation_until_it_ages() {
    // a hover: the last browse 5 s ago, no stage input, a frame driven 100 ms ago
    let a = arm(ms(5_000), ms(60_000), ms(100));
    assert_eq!(a, GateArm::Driven, "a frame driven 100 ms ago: speculation steps back");
    assert_eq!(a.gate(), PublishGate::Park, "the full-res publishes park");
    let hold = support::fast_hold_engaged(a, ms(5_000), ms(60_000));
    assert!(hold, "the fast tier's speculation is held");
    assert!(support::fast_speculation_held(hold, false), "a speculative fast frame waits");
    assert!(!support::fast_speculation_held(hold, true), "the displayed photo's frame does not");
    // the hand stopped: past the window the ladder's own answer is back, nothing held
    let quiet = arm(ms(5_000), ms(60_000), ms(support::DRIVEN_WINDOW_MS + 50));
    assert_eq!(quiet, GateArm::Quiet, "a frame driven {} ms ago: speculation is back", support::DRIVEN_WINDOW_MS + 50);
    assert_eq!(quiet.gate(), PublishGate::Full);
    assert!(!support::fast_hold_engaged(quiet, ms(5_000), ms(60_000)), "nothing held once the hand has stopped");
    // a wheel browse 50 ms ago, its frame 40 ms ago: the browse row, never parked
    assert_eq!(arm(ms(50), ms(60_000), ms(40)), GateArm::Browse, "a live browse keeps its runway");
    // a browse that ended 400 ms ago, then a hover: the hover is the newer, it holds
    assert_eq!(arm(ms(400), ms(60_000), ms(100)), GateArm::Driven, "a hover after a browse holds");
    // the last frame driven by the browse itself, older than the browse step: not a hover
    assert_eq!(arm(ms(300), ms(60_000), ms(310)), GateArm::Quiet, "the browse's own last frame does not hold");
    // a stage drag keeps its own row; the disarm lever disarms this row too
    assert_eq!(arm(ms(5_000), ms(100), ms(90)), GateArm::Gesture, "a drag in hand stays a gesture");
    let disarmed = support::driven_publish_arm(support::speculative_publish_arm(false, ms(5_000), ms(60_000), false), ms(5_000), ms(100));
    assert_eq!(disarmed, GateArm::Disarmed, "FALCON_INTERACT_PACE=0 disarms it");
}

/// The clock: a frame drawn after an input is one the person drove; a frame with no input since the last (an
/// animation, a thumbnail landing) stamps nothing, so the clock keeps the last driven frame's time.
/// FALSIFIER: `falcon_frame` stamping whether or not an input came fails "a frame with no input since".
#[test]
fn a_frame_is_driven_only_after_an_input() {
    use i_slint_backend_winit::{falcon_frame, falcon_input, falcon_interaction_age};
    // The clock's origin is set at its first use. That use comes before `t0`, so none of this row's times lies before
    // the origin (one that did would be moved up to it, and the ages below would be short by that much).
    falcon_input();
    let t0 = Instant::now();
    falcon_frame(t0);
    let age = falcon_interaction_age(t0 + Duration::from_millis(10)).expect("a driven frame was stamped");
    assert!(age <= Duration::from_millis(11), "the frame after an input: driven (age {age:?})");
    falcon_frame(t0 + Duration::from_millis(500)); // no input since
    let age = falcon_interaction_age(t0 + Duration::from_millis(600)).expect("still stamped");
    assert!(age >= Duration::from_millis(599), "a frame with no input since stamps nothing (age {age:?})");
}

// Falcon patch (FALCON-CHANGES.md, 27 November 2026, ZOOMFIX part 2): when the person last drove a frame.
//
// The owner (27 November 2026): "what the user is currently interacting always comes first". A frame drawn after an
// input event reached the window (the pointer, a button, the wheel, a key, a touch or a gesture) is a frame the person
// drove; this keeps the time of the last one, for the work that steps back while the person interacts (Falcon's
// speculative loading). A pointer moving over something that does not change draws no frame and stamps nothing.
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static ORIGIN: OnceLock<Instant> = OnceLock::new();
/// The last frame an input drove: microseconds since `ORIGIN`, plus one (0: none yet).
static LAST: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static INPUT: Cell<bool> = const { Cell::new(false) };
}

fn origin() -> Instant {
    *ORIGIN.get_or_init(Instant::now)
}

/// An input event reached a window (the event loop). Not used by the app.
#[doc(hidden)]
pub fn falcon_input() {
    let _ = origin();
    INPUT.with(|i| i.set(true));
}

/// A window draws a frame at `now` (the adapter's draw): a frame the person drove when an input arrived since the last
/// frame. Not used by the app.
#[doc(hidden)]
pub fn falcon_frame(now: Instant) {
    if INPUT.with(|i| i.replace(false)) {
        let us = now.saturating_duration_since(origin()).as_micros().min(u128::from(u64::MAX - 1)) as u64;
        LAST.store(us + 1, Ordering::Relaxed);
    }
}

/// How long before `now` the last frame an input drove was drawn (any thread may ask); None before the first.
pub fn falcon_interaction_age(now: Instant) -> Option<Duration> {
    let v = LAST.load(Ordering::Relaxed);
    (v != 0).then(|| now.saturating_duration_since(origin() + Duration::from_micros(v - 1)))
}

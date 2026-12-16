//! The process-wide quiet interval for work ahead: on unless `FALCON_HANDS_CLOCK=0` (the owner, 2 December 2026,
//! after the timing of test build 24: on by default). Input is stamped on the UI thread.
//! Workers sample a monotonic deadline at admission. A single UI timer wakes folder/thumbnail
//! condition variables at release, even when no folder or photo is mounted.
use std::{
    sync::{atomic::{AtomicU64, Ordering}, LazyLock},
    time::{Duration, Instant},
};
use i_slint_backend_winit::winit::event::{ElementState, WindowEvent};

const QUIET: Duration = Duration::from_millis(crate::IDLE_DEEPEN_MS);

struct Clock {
    enabled: bool,
    origin: Instant,
    // Nanoseconds from origin. Zero until the first input.
    deadline: AtomicU64,
}

impl Clock {
    fn new(enabled: bool, origin: Instant) -> Self {
        Self { enabled, origin, deadline: AtomicU64::new(0) }
    }

    fn ticks(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.origin).as_nanos() as u64
    }

    fn stamp(&self, now: Instant) {
        if self.enabled {
            self.deadline.fetch_max(self.ticks(now) + QUIET.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    fn at(&self, now: Instant) -> State {
        let expiry = self.deadline.load(Ordering::Relaxed);
        let release = (self.enabled && expiry > self.ticks(now))
            .then(|| self.origin + Duration::from_nanos(expiry));
        State { enabled: self.enabled, release }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct State {
    pub(crate) enabled: bool,
    release: Option<Instant>,
}

impl State {
    pub(crate) fn active(self) -> bool { self.release.is_some() }

    pub(crate) fn restricts_slot(self, slot: usize, moving_width: usize) -> bool {
        self.active() && slot >= moving_width
    }

    pub(crate) fn ahead_width(self, full: usize, moving: usize) -> usize {
        if self.active() { full.min(moving) } else { full }
    }

    /// A worker blocked by the clock can wake at release even without a new submission.
    pub(crate) fn wait<'a, T>(self, cv: &std::sync::Condvar, guard: std::sync::MutexGuard<'a, T>)
        -> std::sync::MutexGuard<'a, T>
    {
        if let Some(release) = self.release {
            cv.wait_timeout(guard, release.saturating_duration_since(Instant::now())).unwrap_or_else(|e| e.into_inner()).0
        } else {
            cv.wait(guard).unwrap_or_else(|e| e.into_inner())
        }
    }
}

/// On unless the variable is `0`.
fn enabled_from_env(value: Option<&str>) -> bool { value.map(str::trim) != Some("0") }

#[cfg(not(test))]
fn enabled_at_start() -> bool { enabled_from_env(std::env::var("FALCON_HANDS_CLOCK").ok().as_deref()) }
/// The test process shares this one clock among rows that run side by side, and some of them stamp input: there it
/// stays off unless a row's own child process asks for it with `FALCON_HANDS_CLOCK=1` (`png_pool_tests.rs`). The
/// rule's own rows inject their clock (`panel_cases`).
#[cfg(test)]
fn enabled_at_start() -> bool { std::env::var("FALCON_HANDS_CLOCK").ok().as_deref().map(str::trim) == Some("1") }

static CLOCK: LazyLock<Clock> = LazyLock::new(|| Clock::new(enabled_at_start(), Instant::now()));

pub(crate) fn init() { LazyLock::force(&CLOCK); }
pub(crate) fn enabled() -> bool { CLOCK.enabled }
pub(crate) fn now() -> State {
    if enabled() { CLOCK.at(Instant::now()) } else { State { enabled: false, release: None } }
}

pub(crate) fn input_event(ev: &WindowEvent, held: u32) -> bool {
    match ev {
        WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => true,
        WindowEvent::KeyboardInput { event, is_synthetic, .. } => !is_synthetic && event.state == ElementState::Pressed,
        WindowEvent::CursorMoved { .. } => held != 0,
        _ => false,
    }
}

pub(crate) fn window_input(ev: &WindowEvent, held: u32) {
    if enabled() && input_event(ev, held) { touch(Instant::now()); }
}

thread_local! { static TIMER_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

fn wake_at_release(after: Duration) {
    slint::Timer::single_shot(after.max(Duration::from_millis(1)), || {
        let state = now();
        if let Some(release) = state.release {
            wake_at_release(release.saturating_duration_since(Instant::now()));
        } else {
            TIMER_ARMED.set(false);
            crate::thumb_width::SEATS.changed();
        }
    });
}

pub(crate) fn touch(at: Instant) {
    if enabled() {
        CLOCK.stamp(at);
        if !TIMER_ARMED.replace(true) {
            wake_at_release(QUIET);
        }
    }
}

#[cfg(test)]
pub(crate) fn hold_folder_press_for_test() {
    // The isolated first-screen test holds worker permits. Keep its input active through the
    // synchronization timeout, independent of the build machine's load.
    use i_slint_backend_winit::winit::event::{DeviceId, MouseButton};
    let press = WindowEvent::MouseInput { device_id: DeviceId::dummy(), state: ElementState::Pressed, button: MouseButton::Left };
    assert!(input_event(&press, 0));
    CLOCK.stamp(Instant::now() + Duration::from_secs(30));
}

/// An injected clock's state now: the rule on and a press just made (`on`, hands on the app), or the rule switched off.
#[cfg(test)]
pub(crate) fn injected(on: bool) -> State {
    let now = Instant::now();
    let clock = Clock::new(on, now);
    clock.stamp(now);
    clock.at(now)
}

#[cfg(test)]
pub(crate) fn panel_cases(mut check: impl FnMut(State, bool)) {
    use i_slint_backend_winit::winit::event::{DeviceId, MouseButton};
    let start = Instant::now();
    let press = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(), state: ElementState::Pressed, button: MouseButton::Left,
    };
    for enabled in [false, true] {
        let clock = Clock::new(enabled, start);
        check(clock.at(start), false);
        for at in [start, start + QUIET / 2] {
            // A press has no photo-view gesture and no dependency on which panel owns the pointer.
            if input_event(&press, 0) { clock.stamp(at); }
            check(clock.at(at), enabled);
        }
        let release = start + QUIET / 2 + QUIET;
        check(clock.at(release - Duration::from_nanos(1)), enabled);
        check(clock.at(release), false);
    }
}

#[cfg(test)]
#[path = "hands_clock_tests.rs"]
mod tests;

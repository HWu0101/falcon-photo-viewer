// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Falcon patch: first-demand attribution and surface wall times, gated before clocks and TLS.
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub enum Cause {
    Animation,
    Property,
    Windows,
    Tick,
    Glass,
    Roll,
    Falcon,
    #[default]
    Other,
}
pub const NAMES: [&str; 8] = [
    "slint_anim",
    "slint_property",
    "windows",
    "falcon_tick",
    "falcon_glass",
    "falcon_roll",
    "falcon_other",
    "other",
];
pub type WindowKey = usize;
/// Identity is the adapter allocation, never a title or native handle. No owner is retained.
pub fn key(window: &i_slint_core::api::Window) -> WindowKey {
    Rc::as_ptr(&i_slint_core::window::WindowInner::from_pub(window).window_adapter()) as *const ()
        as usize
}
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub window: WindowKey,
    /// Falcon patch: unique draw identity, independent of diagnostic/window resets.
    pub id: u64,
    pub cause: Cause,
    /// Further actual requests merged into this frame's first demand.
    pub coalesced: u32,
    pub acquire_us: Vec<f64>,
    pub present_us: Option<f64>,
    pub presented: bool,
    /// Falcon patch: actual present completion, captured before observer/logging work.
    pub presented_at: Option<Instant>,
    /// Falcon patch: when this frame was first asked for (its first demand), if a request was seen.
    pub requested_at: Option<Instant>,
    drawn: bool,
    reported: bool,
}
#[derive(Default)]
struct Demand {
    cause: Cause,
    extra: u32,
    at: Option<Instant>,
}
type Observer = Rc<dyn Fn(&Frame)>;
#[derive(Default)]
struct State {
    epoch: u64,
    pending: HashMap<WindowKey, Demand>,
    callers: Vec<(WindowKey, Cause)>,
    drawing: Vec<Rc<RefCell<Frame>>>,
    observer: Option<Observer>,
}
static NEXT_FRAME: AtomicU64 = AtomicU64::new(1);
static EPOCH: AtomicU64 = AtomicU64::new(0);
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }
/// A toggle discards demand and active scopes from the previous diagnostic interval.
pub fn set_enabled(on: bool) {
    let current = EPOCH.load(Ordering::Relaxed);
    if (current & 1 != 0) != on {
        EPOCH.store(((current & !1) + 2) | u64::from(on), Ordering::Relaxed);
    }
}
/// Adapter destruction removes stale demand before its address can be reused.
pub fn forget(window: WindowKey) {
    if !enabled() {
        return;
    }
    let _ = STATE.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.pending.remove(&window);
        }
    });
}
/// The enabled diagnostic interval, for consumers that aggregate completed frames.
pub fn interval() -> Option<u64> {
    let epoch = EPOCH.load(Ordering::Relaxed);
    (epoch & 1 != 0).then_some(epoch)
}
pub fn enabled() -> bool {
    EPOCH.load(Ordering::Relaxed) & 1 != 0
}
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let epoch = EPOCH.load(Ordering::Relaxed);
    if epoch & 1 == 0 {
        return None;
    }
    Some(STATE.with_borrow_mut(|s| {
        if s.epoch != epoch {
            s.pending.clear();
            s.callers.clear();
            s.drawing.clear();
            s.epoch = epoch;
        }
        f(s)
    }))
}
pub fn set_observer(observer: impl Fn(&Frame) + 'static) {
    STATE.with_borrow_mut(|s| s.observer = Some(Rc::new(observer)));
}
/// Classify only real requests, including synchronous property invalidation in a caller scope.
pub fn slint_request(window: &i_slint_core::api::Window, already_pending: impl FnOnce() -> bool) {
    if !enabled() {
        return;
    }
    request(
        key(window),
        if window.has_active_animations() {
            Cause::Animation
        } else {
            Cause::Property
        },
        already_pending(),
    );
}
pub fn request(window: WindowKey, default: Cause, already_pending: bool) {
    with_state(|s| {
        let cause = s
            .callers
            .iter()
            .rev()
            .find(|(w, _)| *w == window)
            .map_or(default, |(_, c)| *c);
        match s.pending.entry(window) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                e.get_mut().extra += 1;
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                let at = Some(Instant::now());
                e.insert(if already_pending {
                    Demand {
                        cause: Cause::Other,
                        extra: 1,
                        at,
                    }
                } else {
                    Demand {
                        cause,
                        extra: 0,
                        at,
                    }
                });
            }
        }
    });
}
pub struct Caller {
    epoch: Option<u64>,
}
pub fn caller(window: &i_slint_core::api::Window, cause: Cause) -> Caller {
    // The disabled caller path does not inspect the window or enter TLS.
    if EPOCH.load(Ordering::Relaxed) & 1 == 0 {
        return Caller { epoch: None };
    }
    let window = key(window);
    Caller {
        epoch: with_state(|s| {
            s.callers.push((window, cause));
            s.epoch
        }),
    }
}
impl Drop for Caller {
    fn drop(&mut self) {
        if let Some(epoch) = self.epoch {
            with_state(|s| {
                if s.epoch == epoch {
                    s.callers.pop();
                }
            });
        }
    }
}
/// A backend draw takes pending demand before rendering can ask for the next frame.
pub struct Draw {
    frame: Option<Rc<RefCell<Frame>>>,
    epoch: Option<u64>,
}
pub fn begin_draw(window: WindowKey, native_requested: Option<bool>) -> Draw {
    let state = with_state(|s| {
        let demand = s.pending.remove(&window);
        let (cause, coalesced, requested_at) = demand.map_or(
            (
                if native_requested == Some(false) {
                    Cause::Windows
                } else {
                    Cause::Other
                },
                0,
                None,
            ),
            |d| (d.cause, d.extra, d.at),
        );
        let frame = Rc::new(RefCell::new(Frame {
            window,
            id: NEXT_FRAME.fetch_add(1, Ordering::Relaxed),
            cause,
            coalesced,
            requested_at,
            ..Default::default()
        }));
        s.drawing.push(frame.clone());
        (frame, s.epoch)
    });
    match state {
        Some((f, e)) => Draw {
            frame: Some(f),
            epoch: Some(e),
        },
        None => Draw {
            frame: None,
            epoch: None,
        },
    }
}
/// Offscreen renderers enter the same path without a native paint or a surface present.
pub fn render(window: impl FnOnce() -> WindowKey) -> Draw {
    if EPOCH.load(Ordering::Relaxed) & 1 == 0 {
        return Draw {
            frame: None,
            epoch: None,
        };
    }
    let window = window();
    if with_state(|s| {
        s.drawing
            .last()
            .is_some_and(|f| f.borrow().window == window)
    })
    .unwrap_or(false)
    {
        Draw {
            frame: None,
            epoch: None,
        }
    } else {
        begin_draw(window, None)
    }
}
/// Falcon patch: frame-local evidence can only qualify the draw that owns it.
pub fn current_frame() -> Option<u64> {
    with_state(|s| s.drawing.last().map(|f| f.borrow().id)).flatten()
}
pub fn drawn() {
    with_state(|s| {
        if let Some(f) = s.drawing.last() {
            f.borrow_mut().drawn = true;
        }
    });
}
fn report(frame: &Rc<RefCell<Frame>>) {
    let report = {
        let mut f = frame.borrow_mut();
        if !f.drawn || f.reported {
            return;
        }
        f.reported = true;
        f.clone()
    };
    let observer = with_state(|s| s.observer.clone()).flatten();
    if let Some(observer) = observer {
        observer(&report);
    }
}
impl Drop for Draw {
    fn drop(&mut self) {
        let Some(frame) = self.frame.take() else {
            return;
        };
        if self.epoch != Some(EPOCH.load(Ordering::Relaxed)) {
            return;
        }
        report(&frame);
        with_state(|s| {
            if Some(s.epoch) == self.epoch {
                let f = s.drawing.pop().expect("balanced frame trace");
                debug_assert!(Rc::ptr_eq(&f, &frame));
            }
        });
    }
}
#[derive(Clone, Copy)]
pub enum Call {
    Acquire,
    Present,
}
/// The closure is the actual API call. Held images and snapshots never enter this helper.
pub fn surface_call<R>(call: Call, f: impl FnOnce() -> R) -> R {
    if EPOCH.load(Ordering::Relaxed) & 1 == 0 {
        return f();
    }
    let start = Instant::now();
    let result = f();
    // Falcon patch: preserve the completion instant even if an observer takes time.
    let completed_at = Instant::now();
    let us = completed_at.duration_since(start).as_secs_f64() * 1e6;
    let frame = with_state(|s| {
        let frame = s.drawing.last()?.clone();
        {
            let mut f = frame.borrow_mut();
            match call {
                Call::Acquire => f.acquire_us.push(us),
                Call::Present => {
                    f.present_us = Some(us);
                    f.presented = true;
                    f.presented_at = Some(completed_at);
                }
            }
        }
        Some(frame)
    })
    .flatten();
    // AfterRendering precedes this callback; this is a real present completion for this window.
    if matches!(call, Call::Present) {
        if let Some(frame) = frame {
            report(&frame);
        }
    }
    result
}

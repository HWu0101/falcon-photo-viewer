// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use i_slint_core::timers::{Timer, TimerMode};

#[cfg(target_vendor = "apple")]
mod apple_display_link;

use crate::winitwindowadapter::WinitWindowAdapter;

pub fn create_frame_throttle(
    window_adapter: Weak<WinitWindowAdapter>,
    _winit_window: &winit::window::Window,
    _is_wayland: bool,
) -> Box<dyn FrameThrottle> {
    if _is_wayland {
        WinitBasedFrameThrottle::create()
    } else {
        #[cfg(target_vendor = "apple")]
        if let Some(throttle) =
            apple_display_link::try_create(window_adapter.clone(), _winit_window)
        {
            return throttle;
        }
        TimerBasedFrameThrottle::create(window_adapter)
    }
}

pub trait FrameThrottle {
    fn request_throttled_redraw(&self, winit_window: &winit::window::Window);
}

/// Falcon patch (FALCON-CHANGES.md, 27 November 2026): the timer throttle's two decisions, apart from the timer so a
/// row can drive them with its own clock (`falcon_pacing_tests.rs` in Falcon).
///
/// - An ask that comes after a quiet spell (no frame asked of the window for a whole period) is drawn at once, and
///   the period runs from that ask. Upstream waited a whole period first, so the first frame of every hover, click
///   or wheel turn came a period late.
/// - At each tick of the period a frame is asked only while one is pending; with none pending the timer stops.
///   Upstream asked the window for a frame at every tick before it looked, so every run of frames ended with one
///   more frame that nobody asked for.
///
/// The pace while frames are wanted is upstream's: the period is re-armed at each tick (Slint's repeated timer counts
/// from its own firing), so a frame that takes longer than the period is followed at once, and a cheaper one waits for
/// the next tick, where the swapchain's vsync holds it to the screen's refresh.
#[derive(Debug, Default)]
pub struct FalconPacer {
    last_ask: Option<Instant>,
}

/// What [`FalconPacer::ask`] decides when a frame is asked and the timer is not running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FalconAsk {
    /// Draw now (a quiet spell ended), and start the timer for the asks that follow.
    Now,
    /// Start the timer; its first tick asks for the frame.
    AtTick,
}

/// What [`FalconPacer::tick`] decides at a tick of the period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FalconTick {
    /// A frame is pending: ask the window for it, keep the timer.
    Redraw,
    /// Nothing is pending: ask nothing, stop the timer.
    Stop,
}

impl FalconPacer {
    /// A frame is asked and the timer is not running.
    pub fn ask(&mut self, now: Instant, period: Duration) -> FalconAsk {
        if self.last_ask.is_none_or(|t| now.saturating_duration_since(t) >= period) {
            self.last_ask = Some(now);
            FalconAsk::Now
        } else {
            FalconAsk::AtTick
        }
    }

    /// A tick of the period; `pending`: a frame was asked and not drawn yet.
    pub fn tick(&mut self, now: Instant, pending: bool) -> FalconTick {
        if pending {
            self.last_ask = Some(now);
            FalconTick::Redraw
        } else {
            FalconTick::Stop
        }
    }
}

struct TimerBasedFrameThrottle {
    window_adapter: Weak<WinitWindowAdapter>,
    timer: Rc<Timer>,
    // Falcon patch: the two decisions (`FalconPacer`).
    pacer: Rc<Cell<FalconPacer>>,
}

impl TimerBasedFrameThrottle {
    fn create(window_adapter: Weak<WinitWindowAdapter>) -> Box<dyn FrameThrottle> {
        Box::new(Self {
            window_adapter,
            timer: Rc::new(Timer::default()),
            pacer: Rc::new(Cell::new(FalconPacer::default())),
        })
    }
}

impl FrameThrottle for TimerBasedFrameThrottle {
    fn request_throttled_redraw(&self, winit_window: &winit::window::Window) {
        if self.timer.running() {
            return;
        }
        let refresh_interval_millihertz = winit_window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .unwrap_or(60000) as u64;
        let window_adapter = self.window_adapter.clone();
        let timer = Rc::downgrade(&self.timer);
        let interval = Duration::from_millis((1000 * 1000) / refresh_interval_millihertz);
        // Falcon patch: an ask after a quiet spell is drawn at once (`FalconPacer::ask`).
        let mut pacer = self.pacer.take();
        let ask = pacer.ask(Instant::now(), interval);
        self.pacer.set(pacer);
        if ask == FalconAsk::Now {
            winit_window.request_redraw();
        }
        let pacer = self.pacer.clone();
        self.timer.start(TimerMode::Repeated, interval, move || {
            let Some(timer) = timer.upgrade() else { return };
            let Some(adapter) = window_adapter.upgrade() else { return };
            // Falcon patch: a frame is asked only while one is pending (`FalconPacer::tick`).
            let mut p = pacer.take();
            let tick = p.tick(Instant::now(), adapter.pending_redraw());
            pacer.set(p);
            match tick {
                FalconTick::Redraw => redraw_now(&window_adapter),
                FalconTick::Stop => timer.stop(),
            }
        });
    }
}

fn redraw_now(window_adapter: &Weak<WinitWindowAdapter>) {
    let Some(winit_window) = window_adapter.upgrade().and_then(|adapter| adapter.winit_window())
    else {
        return;
    };
    winit_window.request_redraw();
}

struct WinitBasedFrameThrottle;

impl WinitBasedFrameThrottle {
    fn create() -> Box<dyn FrameThrottle> {
        Box::new(Self)
    }
}

impl FrameThrottle for WinitBasedFrameThrottle {
    fn request_throttled_redraw(&self, winit_window: &winit::window::Window) {
        winit_window.request_redraw();
    }
}

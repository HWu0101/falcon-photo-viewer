//! THE PROGRESS BARS' MOTION: the reading line's bar (Date taken: reading the capture dates) and the export card's bar.
//!
//! Each change of a bar's value eases over 120 ms with CSS `ease`, the motion a Slint `animate width { duration:
//! Theme.anim; easing: ease; }` gave it. But Slint's animation starts again from where the bar stands at every change,
//! and an ease starts slowly: while the counts moved at every tick (16 ms) the bar slowed down 62 times a second, and on
//! a 120 or 144 Hz screen its steps alternated between about one and two (the lag round, 1 December 2026: the owner's
//! report, section 4, "Progress bars (reading dates, export) stutter because their motion restarts 62 times a
//! second"). Here each change keeps its own 120 ms ease from the moment it came, and the bar stands at the sum of
//! them: one change alone moves exactly as before, many in a row move at an even speed, and none starts another again.
//!
//! - The tick gives a bar its value ([`Bars::to`]) or, when the bar's card appears, puts it there at once
//!   ([`Bars::snap`]: a card's first width is not animated, as an element's first value never was).
//! - ONCE PER PICTURE, before it is drawn (the window's "before rendering" hook in `window_render.rs`; a row calls it
//!   at its picture's time), [`before_picture`] writes where each bar stands at that moment and says whether one still
//!   moves, for which the caller asks for the next picture.
//! - Only a bar on screen eases: one whose card is not shown stands at its latest value and asks for no picture.
//! - At rest a bar stands exactly at the value the tick gave it (the same number the tick wrote before), so the
//!   pictures at rest are the same pixels. With counts that only grow, a bar never moves back and never shows more than
//!   the true value.
//!
//! The state is the interface thread's own (`thread_local`): the tick and the picture hook both run there.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::ui::MainWindow;

/// `Theme.anim`: the length of one change's ease.
pub(crate) const EASE: Duration = Duration::from_millis(120);

/// CSS `ease`, as Slint draws it.
fn ease(p: f32) -> f32 {
    i_slint_core::animations::easing_curve(&i_slint_core::animations::EasingCurve::CubicBezier([0.25, 0.1, 0.25, 1.0]), p)
}

/// One bar: the value the tick gave it, and the changes whose ease still runs.
#[derive(Default)]
pub(crate) struct Bar {
    value: f32,
    /// When each change came and by how much it moved the value, oldest first.
    moving: VecDeque<(Instant, f32)>,
}

impl Bar {
    /// Stands at `value` at once.
    fn snap(&mut self, value: f32) {
        self.value = value;
        self.moving.clear();
    }

    /// The tick's value at `now`: a change eases from now on, beside the changes still easing.
    fn to(&mut self, now: Instant, value: f32) {
        if value != self.value {
            self.moving.push_back((now, value - self.value));
            self.value = value;
        }
    }

    /// Where the bar stands at `now`, and whether it still moves.
    pub(crate) fn at(&mut self, now: Instant) -> (f32, bool) {
        while self.moving.front().is_some_and(|&(t, _)| now.saturating_duration_since(t) >= EASE) {
            self.moving.pop_front();
        }
        let behind: f32 = self
            .moving
            .iter()
            .map(|&(t, d)| d * (1.0 - ease(now.saturating_duration_since(t).as_secs_f32() / EASE.as_secs_f32())))
            .sum();
        (self.value - behind, !self.moving.is_empty())
    }
}

/// The two bars.
#[derive(Clone, Copy)]
pub(crate) enum Which {
    /// The reading line's fraction read (`dates-reading-frac`).
    Reading,
    /// The export card's photos done (`export-bar-done`, drawn against `export-total`).
    Export,
}

#[derive(Default)]
pub(crate) struct Bars {
    reading: Bar,
    export: Bar,
}

thread_local! {
    static BARS: RefCell<Bars> = RefCell::default();
}

impl Bars {
    fn bar(&mut self, which: Which) -> &mut Bar {
        match which {
            Which::Reading => &mut self.reading,
            Which::Export => &mut self.export,
        }
    }

    /// The bar's card appears: the bar stands at `value` at once, and the window has it.
    pub(crate) fn snap(app: &MainWindow, which: Which, value: f32) {
        BARS.with(|b| b.borrow_mut().bar(which).snap(value));
        write(app, which, value);
    }

    /// The tick's value for the bar at `now`; the next picture starts its ease. A bar that is not on screen takes
    /// the value at once and asks for no picture ([`shown`]).
    pub(crate) fn to(app: &MainWindow, which: Which, now: Instant, value: f32) {
        if !shown(app, which) {
            BARS.with(|b| b.borrow_mut().bar(which).snap(value));
            return;
        }
        let moved = BARS.with(|b| {
            let mut b = b.borrow_mut();
            let bar = b.bar(which);
            let was = bar.value;
            bar.to(now, value);
            bar.value != was
        });
        if moved {
            slint::ComponentHandle::window(app).request_redraw();
        }
    }
}

/// Whether the bar's card is on screen: the reading line's mount condition (`dates-bar-shown`, the same property its
/// `if` reads: it gives way to the export card and to any dialog) or the export card's (`export-running`). A bar that
/// is not on screen does not ease: it stands at its latest value, and when its card comes back it shows that value at
/// once, as the card's first width was never animated (Codex review 118: with the export sheet open during a long
/// read, the unmounted reading bar kept asking for pictures).
fn shown(app: &MainWindow, which: Which) -> bool {
    match which {
        Which::Reading => app.get_dates_bar_shown(),
        Which::Export => app.get_export_running(),
    }
}

fn write(app: &MainWindow, which: Which, v: f32) {
    match which {
        Which::Reading => {
            if app.get_dates_reading_frac() != v {
                app.set_dates_reading_frac(v);
            }
        }
        Which::Export => {
            if app.get_export_bar_done() != v {
                app.set_export_bar_done(v);
            }
        }
    }
}

/// ONCE PER PICTURE, before it is drawn: each bar where it stands at `now`. Whether one still moves.
pub(crate) fn before_picture(app: &MainWindow, now: Instant) -> bool {
    BARS.with(|b| {
        let mut b = b.borrow_mut();
        let mut live = false;
        for which in [Which::Reading, Which::Export] {
            let bar = b.bar(which);
            if !shown(app, which) {
                let v = bar.value;
                bar.snap(v);
            }
            let (v, moving) = bar.at(now);
            write(app, which, v);
            live |= moving;
        }
        live
    })
}

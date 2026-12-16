//! Diagnostic-only Windows scroll episodes. This measures motion and never changes it.
#[cfg(windows)]
mod core;
#[cfg(windows)]
mod windows {
    use super::core::{Message, Phase, Positions, Trace};
    use crate::{glass_trial::Glass, support, ui};
    use i_slint_backend_winit::{
        winit::{event::TouchPhase, falcon_pump, falcon_scroll},
        WinitWindowAccessor,
    };
    use slint::ComponentHandle;
    use std::{
        cell::{Cell, RefCell},
        rc::{Rc, Weak},
        time::{Duration, Instant},
    };

    struct State {
        trace: RefCell<Trace>,
        origin: Instant,
        timer: slint::Timer,
        app: slint::Weak<ui::MainWindow>,
        // Diagnostic state never keeps graphics alive until thread-local destruction.
        glass: Weak<RefCell<Glass>>,
        strip_drawn: Rc<Cell<Option<f32>>>,
        drawn: Cell<Positions>,
    }
    thread_local! { static STATE: RefCell<Option<Rc<State>>> = const { RefCell::new(None) }; }
    fn positions(app: &ui::MainWindow, strip_drawn: &Cell<Option<f32>>) -> Positions {
        [
            app.get_settings_open().then(|| app.get_scroll_settings_y()),
            (app.get_grid_open()
                && !app.get_immersive()
                && !app.get_empty_state()
                && app.get_photo_view_shown())
            .then(|| app.get_grid_vp_y()),
            app.get_notif_open().then(|| app.get_scroll_events_y()),
            // The virtual row's local x wraps when its base changes; the centre position does not. The place the
            // strip was drawn at in this picture (`filmstrip::before_picture`), not the tick's.
            app.get_film_drawn()
                .then(|| -strip_drawn.get().unwrap_or(0.0) * crate::tile_slide::STRIP_PITCH),
            (app.get_sel_open() && app.get_photo_view_shown()).then(|| app.get_sel_vp_y()),
        ]
    }
    impl State {
        fn ms(&self, at: Instant) -> u64 {
            at.saturating_duration_since(self.origin)
                .as_millis()
                .min(u64::MAX as u128) as u64
        }
        fn emit(&self, episode: Option<super::core::Episode>) {
            if let Some(episode) = episode {
                let Some(glass) = self.glass.upgrade() else {
                    return;
                };
                glass
                    .borrow_mut()
                    .scroll_line(format!("{}{}", episode.line(), falcon_pump::finish()));
            }
        }
    }
    pub(super) fn install(
        app: &ui::MainWindow,
        glass: Rc<RefCell<Glass>>,
        strip_drawn: Rc<Cell<Option<f32>>>,
    ) {
        let state = Rc::new(State {
            trace: RefCell::new(Trace::default()),
            origin: falcon_pump::origin(),
            timer: slint::Timer::default(),
            app: app.as_weak(),
            glass: Rc::downgrade(&glass),
            strip_drawn,
            drawn: Cell::new([None; 5]),
        });
        let weak = Rc::downgrade(&state);
        falcon_scroll::set_observer(move |raw| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let Some(app) = state.app.upgrade() else {
                return;
            };
            // Other windows (including a toolbar host) never become main-window evidence.
            if app.window().with_winit_window(|w| w.id()) != Some(raw.window_id) {
                return;
            }
            let phase = match raw.phase {
                TouchPhase::Started => Phase::Started,
                TouchPhase::Moved => Phase::Moved,
                TouchPhase::Ended => Phase::Ended,
                TouchPhase::Cancelled => Phase::Cancelled,
            };
            let closed = state.trace.borrow_mut().message(
                Message {
                    at: state.ms(raw.at),
                    raw: raw.raw,
                    horizontal: raw.horizontal,
                    phase,
                },
                state.drawn.get(),
            );
            state.emit(closed);
            falcon_pump::wheel(raw.at, raw.details);
            if !state.timer.running() {
                state.timer.restart();
            }
        });
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        enabled(support::diagnostic_logging_enabled());
    }
    pub(super) fn enabled(on: bool) {
        falcon_scroll::set_enabled(on);
        STATE.with(|slot| {
            let slot = slot.borrow();
            let Some(state) = slot.as_ref() else {
                return;
            };
            state.timer.stop();
            state.trace.borrow_mut().reset();
            state.drawn.set([None; 5]);
            if let Some(app) = state.app.upgrade() {
                app.set_scroll_trace_on(on);
            }
            if on {
                let weak = Rc::downgrade(state);
                state.timer.start(
                    slint::TimerMode::Repeated,
                    Duration::from_millis(50),
                    move || {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        if state.app.upgrade().is_some() {
                            // Polling closes the episode without requesting or waiting for another draw.
                            let closed = state
                                .trace
                                .borrow_mut()
                                .finish_if_ready(state.ms(Instant::now()));
                            state.emit(closed);
                            if state.trace.borrow().episode.is_none() {
                                state.timer.stop();
                            }
                        }
                    },
                );
                // Keep the installed callback, but do not wake an idle window before input.
                state.timer.stop();
            }
        });
    }
    pub(super) fn frame(app: &ui::MainWindow, frame: &i_slint_renderer_femtovg::frame_trace::Frame) {
        STATE.with(|slot| {
            if let Some(state) = slot.borrow().as_ref() {
                let drawn = positions(app, &state.strip_drawn);
                state.drawn.set(drawn);
                state
                    .trace
                    .borrow_mut()
                    .frame_with_cause(state.ms(Instant::now()), drawn, frame.cause as usize, frame.coalesced);
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{rc::Weak, sync::mpsc};

        /// The window, its glass, and the cell the strip's drawn place is kept in (`Film.strip_drawn`).
        type Fixture = (ui::MainWindow, Rc<RefCell<Glass>>, Rc<Cell<Option<f32>>>);

        fn fixture() -> Fixture {
            let app = crate::test_rig::boot(1200.0, 800.0);
            let glass = Glass::with_values(&app, Default::default(), None, None);
            let film = Rc::new(Cell::new(None));
            install(&app, glass.clone(), film.clone());
            (app, glass, film)
        }

        /// Falsifier: State owns Glass strongly instead of keeping a weak reference.
        #[test]
        fn trace_state_does_not_keep_glass_or_window_alive() {
            std::thread::spawn(|| {
                let (app, glass, film) = fixture();
                let glass_weak = Rc::downgrade(&glass);
                let app_weak = app.as_weak();
                drop(glass);
                drop(app);
                assert!(
                    app_weak.upgrade().is_none(),
                    "the trace does not own its window"
                );
                assert!(
                    glass_weak.upgrade().is_none(),
                    "the trace does not own its glass"
                );
                STATE.with(|slot| {
                    let slot = slot.borrow();
                    let state = slot.as_ref().expect("the trace stays installed");
                    assert_eq!(Rc::strong_count(state), 1, "callbacks hold State weakly");
                    assert_eq!(
                        Rc::strong_count(&film),
                        2,
                        "only the plain position Cell stays shared"
                    );
                    let mut trace = Trace::default();
                    trace.message(
                        Message {
                            raw: 120,
                            ..Default::default()
                        },
                        [None; 5],
                    );
                    let episode = trace
                        .finish_if_ready(1000)
                        .expect("a complete generated episode");
                    state.emit(Some(episode));
                });
            })
            .join()
            .expect("the ownership row thread exits");
        }

        struct AtExit {
            glass: Weak<RefCell<Glass>>,
            state: Weak<State>,
            result: mpsc::Sender<(bool, bool)>,
        }
        impl Drop for AtExit {
            fn drop(&mut self) {
                // Observe before STATE drops; an assertion here would panic inside TLS destruction.
                let _ = self.result.send((
                    self.glass.upgrade().is_some(),
                    self.state.upgrade().is_some(),
                ));
            }
        }
        thread_local! {
            static AT_EXIT: RefCell<Option<AtExit>> = const { RefCell::new(None) };
        }

        /// Falsifier: State owns Glass strongly; the exit witness then sees live glass.
        /// Leave the real armed Timer and State to ordinary TLS destruction without clearing either.
        #[test]
        fn trace_state_and_armed_timer_end_the_thread_without_a_panic() {
            let (send, receive) = mpsc::channel();
            let thread = std::thread::spawn(move || {
                let (app, glass, _film) = fixture();
                enabled(true);
                STATE.with(|slot| {
                    let slot = slot.borrow();
                    let state = slot.as_ref().unwrap();
                    state.timer.restart();
                    assert!(
                        state.timer.running(),
                        "the installed repeated timer stays armed at exit"
                    );
                    AT_EXIT.with(|witness| {
                        *witness.borrow_mut() = Some(AtExit {
                            glass: Rc::downgrade(&glass),
                            state: Rc::downgrade(state),
                            result: send,
                        });
                    });
                });
                drop(glass);
                drop(app);
                falcon_scroll::set_enabled(false);
            });
            let (glass_alive, state_alive) = receive
                .recv_timeout(Duration::from_secs(30))
                .expect("the thread reaches its TLS exit witness");
            thread
                .join()
                .expect("State and the armed Slint Timer drop without a panic");
            assert!(state_alive, "the witness precedes State destruction");
            assert!(!glass_alive, "no glass reaches thread-local destruction");
        }
    }
}
#[cfg(windows)]
pub(crate) fn install(
    app: &crate::ui::MainWindow,
    glass: std::rc::Rc<std::cell::RefCell<crate::glass_trial::Glass>>,
    strip_drawn: std::rc::Rc<std::cell::Cell<Option<f32>>>,
) {
    windows::install(app, glass, strip_drawn);
}
#[cfg(windows)]
pub(crate) fn enabled(on: bool) {
    windows::enabled(on);
}
#[cfg(windows)]
pub(crate) fn frame(app: &slint::Weak<crate::ui::MainWindow>, frame: &i_slint_renderer_femtovg::frame_trace::Frame) {
    // Logging Off: no clock, property read, TLS, or episode work per frame.
    if !crate::support::diagnostic_logging_enabled() {
        return;
    }
    if let Some(app) = app.upgrade() {
        windows::frame(&app, frame);
    }
}

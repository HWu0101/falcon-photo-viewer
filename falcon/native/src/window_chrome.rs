//! Window chrome, native geometry, window controls and immersive transitions.
//! Early observers keep their original registration order. The frame and native
//! event dispatcher call the individual chrome effects at their existing sites.
//!
//! Readable by others: restore uses `want_max` and `restore_validating`, the render
//! notifier reads `chrome_settle` and `dbg_chrome_armed`, and the Mac menu reads
//! `mac_os_fullscreen`. Keyboard calls the Chrome-owned Escape action.

use std::cell::OnceCell;

use crate::*;

type EscapeAction = dyn Fn(&MainWindow);

pub(crate) struct State {
    pub(crate) want_max: Rc<Cell<bool>>,
    last_remax: Rc<RefCell<Instant>>,
    #[cfg(target_os = "macos")]
    pub(crate) restore_validating: Rc<Cell<bool>>,
    pub(crate) chrome_settle: Rc<ChromeSettle>,
    pub(crate) dbg_chrome_armed: bool,
    immersive_saved: Rc<Cell<Option<ImmersiveSaved>>>,
    #[cfg(target_os = "macos")]
    immersive_transition: Rc<Cell<Option<ImmTransition>>>,
    #[cfg(target_os = "macos")]
    immersive_owns_fs: Rc<Cell<bool>>,
    #[cfg(target_os = "macos")]
    pub(crate) mac_os_fullscreen: Rc<Cell<bool>>,
    escape: OnceCell<Rc<EscapeAction>>,
    local: Local,
}

struct Local {
    #[cfg(windows)]
    icon_done: Cell<bool>,
    #[cfg(target_os = "macos")]
    fs_polled_t: Cell<Option<Instant>>,
    last_screen_t: Cell<(f32, f32)>,
    last_probe_at_t: Cell<Option<Instant>>,
    last_probe_geom_t: Cell<(u32, u32, u32)>,
    #[cfg(windows)]
    last_style_t: Cell<Option<isize>>,
}

impl State {
    pub(crate) fn new() -> Self {
        // Recovery for the spurious un-maximize: the user's intended maximized state, and a
        // throttle so re-asserting it can't fight in a tight loop.
        let want_max = Rc::new(Cell::new(false));
        let last_remax = Rc::new(RefCell::new(Instant::now()));
        // v0.9.62 (B1.4): TRUE while the macOS post-show restore validator owns the window. The
        // re-maximize watchdog below and that validator are two owners of one window state — the
        // watchdog fires every 250 ms on a `want_max` intent and reads a window the validator is about
        // to resize — so the watchdog stands down for the ~800 ms the validator runs. macOS-only: the
        // validator only exists there (`RestoreDecision::ApplyUnvalidated` is a mac-only outcome), and
        // the watchdog's Windows condition must stay byte-identical.
        #[cfg(target_os = "macos")]
        let restore_validating = Rc::new(Cell::new(false));
        // v0.8.23 chrome-settle (corner round 3): see the ChromeSettle doc. dbg flag read ONCE here
        // and reused by every settle/DWM log site plus the v0.8.21 instrumentation arming below.
        let chrome_settle = Rc::new(ChromeSettle {
            active: Cell::new(false),
            pending_release: Cell::new(false),
            deadline: Cell::new(Instant::now()),
            last_size: Cell::new((0, 0)),
            dwm_round: Cell::new(false),
        });
        let dbg_chrome_armed = std::env::var("FALCON_DEBUG_CHROME").ok().as_deref() == Some("1");
        // v0.8.25: the immersive restore bounds (see the ImmersiveSaved doc) — Some between an
        // enter and its exit; the enter/exit helper pair is the ONLY reader/writer.
        let immersive_saved: Rc<Cell<Option<ImmersiveSaved>>> = Rc::new(Cell::new(None));
        // v0.9.10 (Mac fix 1): native macOS fullscreen is ASYNC (the Spaces animation). This latch holds
        // the Instant a macOS enter/exit REQUESTED an OS fullscreen transition; a second F while it is
        // Some() is IGNORED. v0.9.11 (comment-only correction, audit YELLOW): the latch is DEFENSE-IN-
        // DEPTH, not the mid-animation set_fullscreen guard it originally claimed to be — winit 0.30.13's
        // `window.fullscreen()` reflects the REQUESTED state synchronously (window_delegate.rs stores the
        // new state at request time), so the tick's `os_fs == target` check clears this latch on the
        // first tick after the request (~16 ms), long before the Spaces animation lands. The ACTUAL
        // mid-transition protection is winit's own `in_fullscreen_transition` deferral: armed between
        // windowWillEnter/ExitFullScreen and the matching Did… notification, and a set_fullscreen made
        // while armed is parked in `target_fullscreen` and replayed after the transition ends
        // (window_delegate.rs:115-121 / 296-310 in the locked winit). What the latch still buys:
        // same-tick double-toggle absorption, independence from winit internals, and the 1.5 s safety
        // timeout that keeps a transition that never lands from wedging the F key (owner: no hangs).
        // Since v0.9.11 the ENTER/EXIT HELPERS arm it, and only when an OS transition was actually
        // requested — a chrome-only toggle inside green-button fullscreen never arms it. macOS-only:
        // the whole latch (and its clones/uses) is cfg'd out on Windows, where the immersive-state flag
        // alone already gates the SYNCHRONOUS toggle.
        // v0.9.67 (fix tail, R2): the payload is `ImmTransition` — the Instant PLUS the os_fullscreen
        // value the arming site asked for. See that type's doc for why the target can no longer be
        // inferred from `immersive`.
        #[cfg(target_os = "macos")]
        let immersive_transition: Rc<Cell<Option<ImmTransition>>> = Rc::new(Cell::new(None));
        // v0.9.11 (traffic lights): does immersive OWN the current OS fullscreen? true only when
        // immersive_enter itself requested it (F from a normal window); false when F was pressed inside
        // a green-button fullscreen the user started. immersive_exit releases the OS state only when
        // true; the tick's external-exit reconciliation resets it. Decision table =
        // immersive_fs_transition (pure, unit-tabled).
        #[cfg(target_os = "macos")]
        let immersive_owns_fs: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        // v0.9.63 (B-R5-2): the LAST OBSERVED NSWindow fullscreen state, cached from the tick's existing
        // 4 Hz poll (`support::fs_poll_due`) so the menu bar's "Enter/Exit Full Screen" row can say which
        // one F will do WITHOUT a second AppKit round-trip. It is deliberately the cached value and not a
        // fresh read: the v0.9.60 W2-1 snapshot assembly is the allocation-free scalar half of the tick's
        // hot path, and putting an objc call in it would undo exactly what that wave bought. The staleness
        // is the same ≤250 ms the reconciliation branch below already declares and pays for.
        #[cfg(target_os = "macos")]
        let mac_os_fullscreen: Rc<Cell<bool>> = Rc::new(Cell::new(false));

        // v0.9.60 (W2-2): when that reconciliation last ASKED AppKit. None = never — the first tick
        // polls, so nothing about the first reconciliation changes.
        #[cfg(target_os = "macos")]
        let fs_polled_t: Cell<Option<Instant>> = Cell::new(None);
        // v0.3.61: one-shot flag for setting the WINDOW icon (Alt-Tab / taskbar thumbnail preview) —
        // the exe resource covers the taskbar BUTTON, but the window itself never had an icon.
        #[cfg(windows)]
        let icon_done: Cell<bool> = Cell::new(false);
        // (U1 retired the upload-turn governor + the 16 MB detail banding: the staging memcpys now
        //  live on the upload thread, so the tick no longer needs to ration them across ticks.)
        // v0.8.32 (§64): `thumb_failed_t` folded into `film_t` above (reached via `film_t.failed`).
        // v0.8.21 (Bug A): last (w,h) LOGICAL monitor size pushed to the UI — the chrome-square
        // latch's screen-filling classifier reads it (ui.rs). Cell-guarded so the 60 Hz tick only
        // touches the Slint properties when the monitor/scale actually changes.
        let last_screen_t: Cell<(f32, f32)> = Cell::new((-1.0, -1.0));
        // v0.8.151 (YELLOW-9): the monitor probe's own state — when it last ran, and the window
        // geometry it last ran against. See `monitor_probe_due`: the syscall now runs on a change or on
        // a CHROME_SETTLE/2 backstop instead of 62.5 times a second.
        let last_probe_at_t: Cell<Option<Instant>> = Cell::new(None);
        let last_probe_geom_t: Cell<(u32, u32, u32)> = Cell::new((0, 0, 0)); // (win w, win h, scale×1000)
        // v0.8.25 style-bit probe state: last observed GWL_STYLE, so the tick logs CHANGES only.
        #[cfg(windows)]
        let last_style_t: Cell<Option<isize>> = Cell::new(None);

        Self {
            want_max, last_remax,
            #[cfg(target_os = "macos")]
            restore_validating,
            chrome_settle, dbg_chrome_armed, immersive_saved,
            #[cfg(target_os = "macos")]
            immersive_transition,
            #[cfg(target_os = "macos")]
            immersive_owns_fs,
            #[cfg(target_os = "macos")]
            mac_os_fullscreen,
            escape: OnceCell::new(),
            local: Local {
                #[cfg(windows)]
                icon_done,
                #[cfg(target_os = "macos")]
                fs_polled_t,
                last_screen_t, last_probe_at_t, last_probe_geom_t,
                #[cfg(windows)]
                last_style_t,
            },
        }
    }

    pub(crate) fn bind_escape(&self) {
        let escape = escape_action(
            self.chrome_settle.clone(), self.dbg_chrome_armed, self.immersive_saved.clone(),
            #[cfg(target_os = "macos")]
            self.immersive_transition.clone(),
            #[cfg(target_os = "macos")]
            self.immersive_owns_fs.clone(),
        );
        assert!(self.escape.set(escape).is_ok());
    }
}

impl Shared {
    pub(crate) fn exit_immersive_from_escape(&self, app: &MainWindow) {
        (self.window_chrome.escape.get().unwrap())(app);
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let state = &shared.window_chrome;
    let want_max = &state.want_max;
    let chrome_settle = &state.chrome_settle;
    let dbg_chrome_armed = state.dbg_chrome_armed;
    let immersive_saved = &state.immersive_saved;
    #[cfg(target_os = "macos")]
    let immersive_transition = &state.immersive_transition;
    #[cfg(target_os = "macos")]
    let immersive_owns_fs = &state.immersive_owns_fs;
    #[cfg(target_os = "macos")]
    let mac_os_fullscreen = &state.mac_os_fullscreen;

    // ── window chrome ──
    let aw = app.as_weak();
    app.on_titlebar_pressed(move || {
        if let Some(a) = aw.upgrade() {
            a.window().with_winit_window(|w| {
                let _began = w.drag_window().is_ok();
                // On a Mac, AppKit may never send the release of a window drag. Once Slint has handled the move that
                // began it, the backend ends the press before the handlers of the next event of a window it tracks run
                // (or before its loop waits): its own pressed flag and Control-click latch first, then Slint (Exit), then
                // the raw handlers, the app's raw event filter included, which are handed a left release. AppKit's own
                // views are not touched. Only when that next event is the drag's own left release is the drag left to
                // it. So the next click is an ordinary click (`falcon_mac_pointer.rs` in the vendored backend).
                #[cfg(target_os = "macos")]
                if _began {
                    i_slint_backend_winit::falcon_window_drag_began(w.id());
                }
            });
        }
    });
    // (settings_quit::wire registers on_close_requested later — after the close reminder's ack is in reach (`rot.row().rot_acked`) — so the close handler
    //  can gate the S2 "unapplied rotations" reminder as well as the N24 finish-op-first path.)
    let aw = app.as_weak();
    app.on_minimize_requested(move || {
        if let Some(a) = aw.upgrade() {
            a.window().set_minimized(true);
        }
    });
    let aw = app.as_weak();
    let wm_max = want_max.clone();
    #[cfg(not(target_os = "macos"))]
    let cs_mx = chrome_settle.clone();
    app.on_maximize_requested(move || {
        if let Some(a) = aw.upgrade() {
            #[cfg(target_os = "macos")]
            {
                use objc2::{msg_send, runtime::AnyObject};
                let action = mac_titlebar_action::requested_action();
                if action == mac_titlebar_action::Action::None { return; }
                if let Some(view) = mac_ns_view_of(a.window()) {
                    unsafe {
                        let window: *mut AnyObject = msg_send![view.cast::<AnyObject>(), window];
                        if let Some(window) = window.as_ref() {
                            // AppKit owns the resulting zoom/fill/minimise state. Clear
                            // the old intent BEFORE dispatch so the watchdog cannot undo it.
                            wm_max.set(false);
                            mac_titlebar_action::perform(window, action);
                        }
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
            let nm = !a.window().is_maximized();
            // v0.8.23 M-2: raise the DWM transition mask BEFORE the OS state change so the
            // whole maximize/restore animation runs under the system's own rounding.
            chrome_transition_begin(&a, &cs_mx, dbg_chrome_armed, "maximize-button");
            a.window().set_maximized(nm);
            wm_max.set(nm); // remember intent so the tick can re-assert it if winit drops it
            }
        }
    });

    // immersive toggle — v0.8.25 (Windows): MANUAL borderless coverage, NOT winit fullscreen. The style
    // probe proved set_fullscreen(false) re-applies WS_CAPTION|WS_THICKFRAME on every exit
    // (0x16000000 → 0x16cf0000 in the dbg-style log) and the OS paints the basic decorated
    // frame for a few frames — the user-reported "bright corner" root cause. Geometry-only
    // enter/exit never touches the style (see immersive_enter/immersive_exit docs). v0.9.10 (Mac fix 1):
    // macOS diverges — it uses NATIVE fullscreen (async Spaces), gated by the transition latch below.
    let awz = app.as_weak();
    let cs_fs = chrome_settle.clone();
    let imm_fs = immersive_saved.clone();
    #[cfg(target_os = "macos")]
    let imm_trans = immersive_transition.clone();
    #[cfg(target_os = "macos")]
    let imm_owns = immersive_owns_fs.clone();
    #[cfg(target_os = "macos")]
    let mac_fs_key = mac_os_fullscreen.clone(); // v0.9.63 (B-R5-2): the tick's cached NSWindow state
    app.on_toggle_fullscreen(move || {
        if let Some(a) = awz.upgrade() {
            // v0.9.10 (Mac fix 1, F-toggle trace): the tester's SECOND F (to EXIT immersive) never toggled
            // — the log showed exactly one enter/exit and the exit came from the context menu, so the key
            // most plausibly never reached this handler (a keyboard-focus / key-window loss after enter).
            // No definite focus-stealing cause is visible in the .slint focus graph (`changed immersive`
            // resets hover flags but moves no focus) or the Rust enter path, so the leading suspect is the
            // clamped manual re-frame the Mac arm above now REPLACES with native fullscreen. This trace
            // (Mac arm only — Windows byte-identical) pinpoints, on the next tester run, whether the key
            // arrives: an `immersive=…` entry proves the F reached the handler.
            #[cfg(target_os = "macos")]
            log_event(&format!("immersive toggle: key received (immersive={})", a.get_immersive()));
            // v0.9.10 (Mac fix 1): native fullscreen is async — ignore a second toggle while the Spaces
            // transition is in flight so we never call set_fullscreen mid-animation (which wedges the
            // NSWindow). The latch is armed below and cleared by the tick once the OS state settles.
            #[cfg(target_os = "macos")]
            if imm_trans.get().is_some() {
                log_event("immersive toggle: ignored (native-fullscreen transition in flight)");
                return;
            }
            // ── v0.9.67 (OWNER RULING 08-08 (ii)): F ON A SCREEN WITH NO PHOTOGRAPH ─────────────
            // The gate that used to make F inert here is opened in `.slint` (`modal-open-fs`); this
            // is what F then DOES, and it is deliberately not the normal toggle. There is no
            // photograph to immerse in, so entering immersive would take the chrome down over the
            // welcome guide (or the empty stage) and leave a fullscreen window with no bar and no
            // lights — the very trap the rest of this wave exists to close. F here toggles the OS
            // fullscreen and NOTHING else: `immersive` stays false, so the posture table's
            // `(true, false)` row applies and Falcon's bar keeps the traffic lights (Held).
            //
            // v0.9.69 (OWNER RULING §8b item 2): the gate is `mac_plain_fullscreen_arm`, which is the
            // welcome MODAL **or the no-folder empty state**. The tester's "welcome screen" was the
            // second one, and it was the half this arm never covered — see the fn's own doc.
            // v0.9.69 TAIL (T1): …AND `!immersive`, without which this arm won over `Exit` on a
            // stage that emptied under a live immersive. Also in the fn's doc.
            //
            // `owns` is deliberately NOT set: immersive does not own this fullscreen, so if the user
            // opens a folder while fullscreen, the photo-less screen goes and F falls through to the
            // `LeaveForeign` arm below — the same command with the same meaning, one state later.
            // The latch is armed because this IS a real async Spaces transition.
            #[cfg(target_os = "macos")]
            if mac_plain_fullscreen_arm(a.get_immersive(), a.get_welcome_open(), a.get_empty_state(), a.get_library_mounted()) {
                use i_slint_backend_winit::winit::window::Fullscreen;
                let mut went: Option<bool> = None;
                a.window().with_winit_window(|w| {
                    let was = w.fullscreen().is_some();
                    chrome_transition_begin(&a, &cs_fs, dbg_chrome_armed, "welcome-fullscreen");
                    if was {
                        w.set_fullscreen(None);
                    } else {
                        w.set_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                    // ── v0.9.67 (fix tail, R2): THE ARM THAT BROKE THE OLD INFERENCE ─────────────
                    // This branch deliberately never sets `immersive` (see the ruling above), so a
                    // latch whose target was read from `app.get_immersive()` asked the tick to wait
                    // for `os_fs == false` while the window was going fullscreen. It never matched:
                    // F was swallowed for the full 1.5 s and the timeout then logged a failure about
                    // a transition that had landed. The target is the direction we just toggled.
                    imm_trans.set(Some(ImmTransition { armed: Instant::now(), target_fs: !was }));
                    mac_fs_key.set(!was);
                    went = Some(!was);
                });
                // v0.9.69: the line NAMES which photo-less screen it was, so the tester log settles
                // the §8 ambiguity ("the welcome screen") instead of re-creating it.
                //
                // v0.9.69 TAIL (T1): …and it names it out of `empty-text`, which is the very string
                // the empty card is showing, rather than out of a hand-written guess. The guess was
                // wrong: it said "no folder open" on every non-welcome pass, including the case a
                // user reaches by culling a folder down to nothing — where a folder IS open and the
                // card says "No photos". A log that mis-describes the state it was written to
                // capture is worse than no log, and quoting the card cannot drift from it.
                //
                // The "immersive stays false" half needs no hedge any more: with T1's `!immersive`
                // term this arm cannot be reached while immersive is true, so the sentence is a
                // fact of the branch rather than a hope about it.
                let which = if a.get_welcome_open() {
                    "the welcome guide".to_string()
                } else {
                    // Language packs (round 2): the card shows its message translated; the log names it
                    // by the English message recorded where it was published (logs stay English).
                    format!("the empty stage (\"{}\")", support::empty_stage_text_english())
                };
                match went {
                    Some(now_fs) => log_event(&format!(
                        "immersive toggle: F on {which} → OS fullscreen {} (immersive stays false — the bar and its lights stay up)",
                        if now_fs { "ON" } else { "OFF" }
                    )),
                    None => log_event(&format!("immersive toggle: F on {which} — no winit window, nothing sent")),
                }
                return;
            }
            // ── v0.9.63 (B-R5-2): F IS THE FULLSCREEN TOGGLE, WHOEVER STARTED THE FULLSCREEN ────
            // The one state F used to get wrong: the window is natively fullscreen (green button,
            // ⌃⌘F, a Spaces swipe) and `immersive` is false, so `!immersive` said "enter" and the
            // composition rule made that enter chrome-only — the window stayed fullscreen for ever
            // and the tester reported exactly that. Here F means what its menu row says: leave.
            // `immersive` is already false, so no chrome transition is needed — the window comes
            // back out of fullscreen wearing the chrome it already had. See `mac_f_key_intent`.
            #[cfg(target_os = "macos")]
            if mac_f_key_intent(a.get_immersive(), mac_fs_key.get()) == FKeyIntent::LeaveForeign {
                let mut left = false;
                a.window().with_winit_window(|w| {
                    // Re-read the OS before MUTATING. The cached value is honest enough to title a
                    // menu row and not honest enough to send `set_fullscreen(None)` at a window that
                    // left fullscreen 200 ms ago by some other route — that would be a no-op today
                    // and a latch armed for a transition that never comes.
                    if w.fullscreen().is_none() {
                        mac_fs_key.set(false);
                        log_event("immersive toggle: F over a stale fullscreen read — the window is already windowed, nothing sent");
                        return;
                    }
                    chrome_transition_begin(&a, &cs_fs, dbg_chrome_armed, "leave-native-fullscreen");
                    w.set_fullscreen(None);
                    // the Spaces animation is async — the same latch. v0.9.67 (fix tail, R2): target
                    // = windowed. `immersive` is already false on this arm by construction (it IS
                    // the LeaveForeign precondition), so this matches the old inference exactly.
                    imm_trans.set(Some(ImmTransition { armed: Instant::now(), target_fs: false }));
                    mac_fs_key.set(false);
                    left = true;
                });
                if left {
                    log_event("immersive toggle: F left the NATIVE fullscreen nobody in Falcon owned (green button / ⌃⌘F) — back to a normal window");
                }
                return;
            }
            let on = !a.get_immersive();
            // v0.8.23 M-2: mask up BEFORE the geometry change; kept post-round-4 as the
            // belt-and-braces for compositor-owned transients (and it still owns the M-1
            // release debounce window).
            chrome_transition_begin(&a, &cs_fs, dbg_chrome_armed, "toggle-fullscreen");
            a.set_immersive(on);
            a.set_settings_open(false);
            a.set_loading_open(false);
            a.set_ctx_open(false);
            a.set_sel_ctx_open(false); // v0.8.34 (C2): entering immersive closes the Selection-tile menu too
            // v0.9.11: the Mac helpers take the ownership flag + the latch and arm the latch
            // THEMSELVES, only when an OS fullscreen transition was actually requested (a
            // chrome-only toggle inside green-button fullscreen must not hold F hostage for the
            // latch timeout). Windows call byte-identical.
            #[cfg(target_os = "macos")]
            if on {
                immersive_enter(&a, &imm_fs, &imm_owns, &imm_trans);
            } else {
                immersive_exit(&a, &imm_fs, &imm_owns, &imm_trans);
            }
            #[cfg(not(target_os = "macos"))]
            if on {
                immersive_enter(&a, &imm_fs);
            } else {
                immersive_exit(&a, &imm_fs);
            }
        }
    });

    // v0.8.125 (C5 / the M9 immersive question): LEAVE immersive, on the exact path Esc uses — the
    // early DWM transition mask, the flag, then the geometry-only restore. It exists because a
    // BUTTON that says "Open Selection" has to open the Selection panel, and that panel's mount
    // gate carries `!immersive`: the rotation reminder (which does mount in immersive) offered it
    // as its primary action and it opened nothing at all. Slint cannot run this sequence — the
    // flag alone would leave the window borderless-full with chrome painted over it — so the
    // shared `open-sel-panel()` body calls in here first. One dispatch, so every invoker of that
    // body (the reminder's button, the reminder's Enter arm, the two count chips) gets the same
    // behaviour (ledger L26).
    let awz = app.as_weak();
    let cs_xi = chrome_settle.clone();
    let imm_xi = immersive_saved.clone();
    // v0.9.56 (Mac arm): the same two handles the F toggle and the Esc path carry — the Mac helper
    // releases the OS fullscreen only when immersive OWNS it, and arms the transition latch only on
    // a real release. Both are macOS-only declarations, so the clones carry the same cfg.
    #[cfg(target_os = "macos")]
    let imm_owns_xi = immersive_owns_fs.clone();
    #[cfg(target_os = "macos")]
    let imm_trans_xi = immersive_transition.clone();
    //
    // v0.8.126 / v0.9.57 (judge-first k / audit N8): it REPORTS. `true` = immersive is not (or is
    // no longer) on, so the caller may proceed; `false` = the exit was REFUSED and nothing changed.
    // THIS TRUNK IS WHY THE SIGNATURE HAD TO CHANGE: the macOS arm below already refused while a
    // native-fullscreen transition was in flight, and it refused SILENTLY — so `open-sel-panel()`
    // fell through, set `sel-open` true behind the Selection panel's own `!immersive` mount gate,
    // and dismissed the rotation reminder on the way, leaving nothing on screen to retry from.
    // That is the C5 bug surviving in the one window C5 could not cover.
    app.on_exit_immersive(move || -> bool {
        let Some(a) = awz.upgrade() else { return false };
        if !a.get_immersive() {
            return true; // already out - the caller's precondition holds
        }
        // v0.9.10 (Mac fix 1), applied to the THIRD exit path: never toggle set_fullscreen
        // mid-animation. Inert on Windows (the latch is never armed there).
        #[cfg(target_os = "macos")]
        if imm_trans_xi.get().is_some() {
            log_event("immersive exit: ignored (native-fullscreen transition in flight)");
            return false; // v0.9.57: …and the caller hears it now
        }
        chrome_transition_begin(&a, &cs_xi, dbg_chrome_armed, "exit-immersive");
        a.set_immersive(false);
        #[cfg(target_os = "macos")]
        immersive_exit(&a, &imm_xi, &imm_owns_xi, &imm_trans_xi);
        #[cfg(not(target_os = "macos"))]
        immersive_exit(&a, &imm_xi); // v0.8.25: geometry-only (see the toggle)
        true
    });

    {
        // v0.8.33 (M8): typed immersive reveal linger (the DEVELOPER CustomSeg's Custom slot). Parse-
        // rejecting like the cone setter above (garbage/blank leaves the value untouched); a trailing
        // "s" from re-typing the shown value is tolerated. Clamps 1..10 s. LIVE: step_immersive_reveal
        // reads reveal-linger-sec each tick; persistence rides the ~1 s periodic save (build_settings).
        let awz = app.as_weak();
        app.on_set_reveal_linger_custom(move |t| {
            if let (Ok(v), Some(a)) = (t.trim().trim_end_matches('s').trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() {
                    a.set_reveal_linger_sec((v.round() as i32).clamp(1, 10));
                }
            }
        });
    }
}

pub(crate) fn wire_transition_observers(app: &MainWindow, state: &State) {
    let chrome_settle = &state.chrome_settle;
    let dbg_chrome_armed = state.dbg_chrome_armed;

    // ── v0.8.23 chrome-settle sinks (corner round 3) ── the ui.rs edges/release sites call
    // these; the 60Hz tick closes the window (see the ChromeSettle doc + the tick block).
    let aw_cse = app.as_weak();
    let cs_edge = chrome_settle.clone();
    app.on_chrome_transition_begun(move || {
        if let Some(a) = aw_cse.upgrade() {
            // covers OS-driven edges too (Win+Up, aero-snap, taskbar) — the app-side handlers
            // above only see app-driven ones. Idempotent with them by construction.
            chrome_transition_begin(&a, &cs_edge, dbg_chrome_armed, "state-edge");
        }
    });
    let aw_csr = app.as_weak();
    let cs_rel = chrome_settle.clone();
    app.on_square_release_requested(move || {
        if let Some(a) = aw_csr.upgrade() {
            cs_rel.pending_release.set(true);
            chrome_transition_begin(&a, &cs_rel, dbg_chrome_armed, "release-request");
            if dbg_chrome_armed {
                log_event("dbg-chrome release-requested (debounced by the settle window)");
            }
        }
    });

    // ── v0.8.21 debug instrumentation sinks (env-gated; ship in release) ──
    // FALCON_DEBUG_CHROME=1 arms the ui.rs taps: every immersive/maximized/size/latch/
    // chrome-square transition and every HUD-chip state change lands in falcon.log with a
    // millisecond timestamp — the log-level repro harness for window-state bugs (Bug A/B,
    // v0.8.21). Unset, the ui.rs guard bool is false and these callbacks never fire.
    if dbg_chrome_armed {
        app.set_dbg_chrome(true);
        log_event("dbg: FALCON_DEBUG_CHROME armed — chrome/chip transitions log below");
    }
    let aw_dbg = app.as_weak();
    app.on_dbg_chrome_log(move |tag, w, h, imm, max, sticky, lw, lh, square, filling| {
        // physical size + scale come from the window itself so a logical/physical mismatch
        // (DPI-scale bugs) is visible in the same line as the logical numbers the UI computed.
        let (pw, ph, sf) = aw_dbg
            .upgrade()
            .map(|a| {
                let s = a.window().size();
                (s.width, s.height, a.window().scale_factor())
            })
            .unwrap_or((0, 0, 0.0));
        log_event(&format!(
            "dbg-chrome {tag}: logical={w:.0}x{h:.0} physical={pw}x{ph} scale={sf:.2} \
             immersive={imm} maximized={max} sticky={sticky} latch={lw:.0}x{lh:.0} \
             chrome-square={square} radius={} screen-filling={filling}",
            if square { 0 } else { 16 }
        ));
    });
    app.on_dbg_chips_log(move |hudw, barw, rootw, pill_show, show, eff, count, pos_set, meter| {
        // chip-mounts derives the pill's + the three HudChips' actual mount conditions
        // (main_window.slint hudclip) so a mount/opacity disagreement with pill-show/chips-show
        // is visible without reading the UI source. v0.8.87 (four tiers): + pill-show — the
        // pill mounts on ITS gate alone (no count-all term, unlike the count chips).
        log_event(&format!(
            "dbg-chips hudclip.w={hudw:.0} bar.w={barw:.0} root.w={rootw:.0} pill-show={pill_show} \
             chips-show={show} chips-eff={eff:.2} count-all={count} hud-pos-set={pos_set} \
             meter-mounted={meter} chip-mounts: pill={} pos={} picks={} rejects={}",
            pill_show,
            show && count > 0 && pos_set,
            show && count > 0,
            show && count > 0
        ));
    });
}

pub(crate) fn wire_ime(app: &MainWindow) {
    // v0.9.21 (item 1): the root `set-ime(bool)` callback — driven by the .slint focus observers
    // (the two REAL text fields, `wtin`/`pin`, want IME ON while focused; the `keys` nav scope
    // re-asserts OFF whenever it regains focus, which every panel-close path triggers via
    // keys.focus()). macOS-only body: with a composing IME (Pinyin) active, macOS otherwise eats
    // every unmodified printable key into composition, winit emits Ime events, and the FocusScope's
    // KeyEvent.text-matched shortcuts starve — the owner-confirmed "keyboard dead under CJK input".
    // Windows is a deliberate NO-OP (the owner's Windows CJK setup works today — do not perturb).
    // Numeric TextFields (input-type: number) deliberately do NOT re-enable IME — digits arrive as
    // plain KeyboardInput with IME disallowed.
    {
        #[cfg(target_os = "macos")]
        let awz_ime = app.as_weak();
        app.on_set_ime(move |allowed| {
            #[cfg(target_os = "macos")]
            if let Some(a) = awz_ime.upgrade() {
                a.window().with_winit_window(|w| w.set_ime_allowed(allowed));
                support::set_ime_allowed_flag(allowed); // mirror for the starvation diagnostic gate
            }
            #[cfg(not(target_os = "macos"))]
            let _ = allowed;
        });
    }
}

fn escape_action(
    cs_esc: Rc<ChromeSettle>,
    dbg_chrome_armed: bool,
    imm_esc: Rc<Cell<Option<ImmersiveSaved>>>,
    #[cfg(target_os = "macos")] imm_trans_esc: Rc<Cell<Option<ImmTransition>>>,
    #[cfg(target_os = "macos")] imm_owns_esc: Rc<Cell<bool>>,
) -> Rc<dyn Fn(&MainWindow)> {
    let exit_from_escape = move |a: &MainWindow| {
                // v0.9.10 (Mac fix 1): Esc is the second immersive-exit path — guard it against the async
                // native-fullscreen transition exactly like the F toggle (never toggle set_fullscreen
                // mid-animation). Inert on Windows (latch never armed).
                #[cfg(target_os = "macos")]
                if imm_trans_esc.get().is_some() {
                    log_event("immersive toggle: ignored (native-fullscreen transition in flight)");
                    return;
                }
                // v0.8.23 M-2: same early mask as the F11 toggle (this is the second exit path).
                chrome_transition_begin(a, &cs_esc, dbg_chrome_armed, "esc-exit");
                a.set_immersive(false);
                // v0.9.11: the Mac helper releases the OS fullscreen only if immersive OWNS it and
                // arms the latch only on a real release (see the F-toggle). Windows byte-identical.
                #[cfg(target_os = "macos")]
                immersive_exit(a, &imm_esc, &imm_owns_esc, &imm_trans_esc);
                #[cfg(not(target_os = "macos"))]
                immersive_exit(a, &imm_esc); // v0.8.25: geometry-only (see the toggle)
    };
    Rc::new(exit_from_escape)
}

#[cfg(windows)]
pub(crate) fn backstop_event(
    aw_backstop: &slint::Weak<MainWindow>,
    ev: &i_slint_backend_winit::winit::event::WindowEvent,
) {
    // Lane F: a shown fullscreen backstop hides at once when the window leaves the cover (before
    // Slint handles the event), and is put back beneath the window when it takes the foreground.
    if let Some(a) = aw_backstop.upgrade() {
        fs_backstop::on_window_event(&a, ev);
    }
}

pub(crate) fn record_geometry(
    win: &slint::Window, awz_ev: &slint::Weak<MainWindow>,
    last_phys_size: &Cell<(u32, u32)>, pos: Option<(i32, i32)>, size: Option<(u32, u32)>,
) {
    if let Some(s) = size {
        last_phys_size.set(s);
    }
    // `win` here is the SLINT window (the hook's first parameter) — its
    // is_minimized/is_fullscreen/is_maximized/position mirror the winit state in the
    // same physical-px space the immersive save/restore uses.
    let immersive = awz_ev.upgrade().is_none_or(|a| a.get_immersive());
    if immersive || win.is_minimized() || win.is_fullscreen() {
        return;
    }
    // HONEST LIMIT (N1, unresolved by design): `is_maximized()` has no event payload —
    // AppKit/winit report the zoom through the same state Slint has not updated yet, so
    // on the Resized that ACCOMPANIES a zoom this can still read false for one event.
    // It is left as the only available source rather than replaced by a guess; what
    // changed is that the branch below can no longer overwrite a saved rect with one of
    // OUR OWN placements, which is what made a stale read expensive.
    if win.is_maximized() {
        let mut g = support::win_geom_snapshot().unwrap_or_default();
        g.max = true;
        if g.w > 0 && g.h > 0 {
            support::set_win_geom(g); // flag only — a never-latched rect stays absent
        }
        return;
    }
    let (x, y) = pos.unwrap_or_else(|| {
        let p = win.position();
        (p.x, p.y)
    });
    let (w, h) = size.unwrap_or_else(|| match last_phys_size.get() {
        (0, 0) => {
            let s = win.size();
            (s.width, s.height)
        }
        seen => seen,
    });
    if w == 0 || h == 0 {
        return;
    }
    let rect = (x, y, w, h);
    // v0.9.62 (B1.2): PROVENANCE FIRST — was this rect OURS? Every programmatic
    // set_size/set_position records what it asked for, so its arrival is absorbed here
    // instead of being latched as if the user had done it. Compile-time `false` off
    // macOS (N4), so the Windows latch reaches the shared gate exactly as before.
    //
    // ONE expectation, and a placement typically arrives as TWO events (a Resized and a
    // Moved). That is deliberate rather than an oversight: the first matching event is
    // absorbed and the second latches — and what it latches is the rect the window
    // ACHIEVED, which is either identical to the one we asked for (harmless, and it
    // stamps the live scale onto the record) or is the window manager's clamp, which
    // B1.5 wants latched so the next launch asks for something true. Recording two
    // half-expectations instead would absorb both events and leave the clamp unrecorded
    // until the 800 ms validator noticed it.
    if support::absorb_self_placement(rect, support::SELF_PLACE_TOL_PX) {
        return;
    }
    // v0.8.66 (C3 audit): the latch gate. Normally `Live` → latches every move.
    // After a monitor-unplug restore it is armed to SWALLOW the app's own default
    // placement (and its DPI/frame settle) so it can't overwrite the saved rect —
    // normal latching resumes the instant the user makes a real move (see
    // support::latch_gate_advance). UNCHANGED, including its Deny-branch arming.
    if support::latch_gate_advance(rect, support::SELF_PLACE_TOL_PX) {
        support::set_win_geom(support::SavedWinGeom {
            x,
            y,
            w,
            h,
            max: false,
            // v0.9.62 (B1.1): stamp the divisor this rect was measured by, so the next
            // boot can convert it without asking a screen which one it belongs to.
            scale: latch_scale(win),
        });
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn resize_native_chrome(a: &MainWindow, view: *mut std::ffi::c_void) {
    // No fullscreen gate: IN native fullscreen the buttons take a harmless
    // frame-set, and the EXIT transition's own Resized re-applies over whatever
    // AppKit reset — so the cluster is centered again the moment the bar
    // returns, whichever event ordering AppKit uses.
    // v0.9.65 (mac fullscreen chrome): this is ALSO the posture's main edge —
    // entering and leaving native fullscreen both surface here as Resized,
    // whoever started them (green button, F, ⌃⌘F, Mission Control, a Spaces
    // swipe), and the applier re-derives the posture from the window's live
    // styleMask rather than from any memory of ours. That is what makes the
    // demotion total: there is no edge to miss, because there is no latch.
    if a.get_native_window_controls() {
        support::apply_mac_window_chrome(
            view,
            a.get_immersive(),
            a.get_titlebar_h() as f64,
            a.get_titlebar_leading_inset() as f64, // v0.9.59 (S3): the live clamp
        );
    }
}

/// What runs on a Mac at one of the main window's own notifications (`MAC_WINDOW_BUTTON_MOMENTS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MacWindowMoment {
    /// The whole posture pass (`support::apply_mac_window_chrome`'s): where the three window buttons live, Apple's
    /// strip at the top in the Mac's own full screen, then the buttons' placement. The end of a full-screen transition.
    Posture,
    /// Only the buttons' placement in Falcon's bar (`mac_titlebar::center`), by the full-screen state and posture the
    /// last posture pass settled (remembered, not read again); nothing of Apple's strip. It skips when that posture left
    /// the buttons to AppKit's strip in full screen (`mac_cluster_placement`), and `center` can refuse (no window, an
    /// unreadable frame, a button in a window that is not Falcon's). The window becoming or ceasing to be the key window
    /// and the main window; its return from the Dock.
    Placement,
    /// The window begins to close: from then on no moment runs anything. Whether AppKit posts it before or after the
    /// window stops being the key and the main window is not known.
    Closing,
}

/// The main window's own notifications (`NSNotificationCenter`, scoped to that window) the full-screen observer
/// subscribes to (`mac_window.rs`, `install_fullscreen_observers`), and what each runs. Besides a resize (the hook
/// above), the first pass after the window appears, Falcon's own full-screen edges and its poll while the Mac's own
/// full screen is on (`FS_POLL_MS`), these are the moments at which Falcon places the three window buttons in its bar
/// again: macOS lays the title bar out again at each and puts the buttons back at its own place. The names are AppKit's spelling: a typo compiles and never fires.
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAC_WINDOW_BUTTON_MOMENTS: [(&str, MacWindowMoment); 8] = [
    ("NSWindowDidEnterFullScreenNotification", MacWindowMoment::Posture),
    ("NSWindowDidExitFullScreenNotification", MacWindowMoment::Posture),
    ("NSWindowDidBecomeKeyNotification", MacWindowMoment::Placement),
    ("NSWindowDidResignKeyNotification", MacWindowMoment::Placement),
    ("NSWindowDidBecomeMainNotification", MacWindowMoment::Placement),
    ("NSWindowDidResignMainNotification", MacWindowMoment::Placement),
    ("NSWindowDidDeminiaturizeNotification", MacWindowMoment::Placement),
    ("NSWindowWillCloseNotification", MacWindowMoment::Closing),
];

/// The observer's state across the moments: whether the window has begun to close.
#[derive(Debug, Default)]
#[cfg(any(target_os = "macos", test))]
pub(crate) struct MacWindowMoments {
    closing: bool,
}

#[cfg(any(target_os = "macos", test))]
impl MacWindowMoments {
    /// The pass the notification `name` runs (`Posture` or `Placement`), `None` for none: a name not in the list, the
    /// window's close, and every moment after the close began.
    pub(crate) fn run(&mut self, name: &str) -> Option<MacWindowMoment> {
        let (_, moment) = MAC_WINDOW_BUTTON_MOMENTS.into_iter().find(|(n, _)| *n == name)?;
        if moment == MacWindowMoment::Closing {
            self.closing = true;
        }
        (!self.closing).then_some(moment)
    }
}

#[cfg(windows)]
pub(crate) fn try_window_icon(frame: &Frame<'_>) {
    let app = frame.app;
    let icon_done = &frame.shared.window_chrome.local.icon_done;

    // v0.3.61: set the WINDOW icon ONCE from the exe's embedded icon resource (ordinal 1, the
    // one winresource embeds) — fixes the generic icon in Alt-Tab + the taskbar thumbnail hover
    // preview (user report). The window exists by the first tick; retry if not yet realized.
    #[cfg(windows)]
    if !icon_done.get() {
        let ran = app.window().with_winit_window(|w| {
            use i_slint_backend_winit::winit::platform::windows::IconExtWindows;
            match i_slint_backend_winit::winit::window::Icon::from_resource(1, None) {
                Ok(icon) => w.set_window_icon(Some(icon)),
                Err(e) => log_event(&format!("window icon from_resource(1) failed: {e}")),
            }
        });
        if ran.is_some() {
            icon_done.set(true); // the closure ran (success or logged) — don't retry
        }
    }
}

pub(crate) fn probe_monitor(frame: &Frame<'_>, now: Instant, display_resolved: bool) {
    let app = frame.app;
    let chrome_settle_t = &frame.shared.window_chrome.chrome_settle;
    let local = &frame.shared.window_chrome.local;
    let last_probe_at_t = &local.last_probe_at_t;
    let last_probe_geom_t = &local.last_probe_geom_t;
    let last_screen_t = &local.last_screen_t;

    // v0.8.21 (Bug A): feed the UI the CURRENT monitor's size in LOGICAL px so the
    // chrome-square latch can tell "genuinely restored" from "still screen-filling"
    // (multi-step F11-exit resizes — see the ui.rs classifier doc). (0,0) = unknown →
    // the classifier degrades to the v0.8.20 release rule, never a stuck latch.
    // v0.8.151 (YELLOW-9): …but not with a SYSCALL PER TICK. `current_monitor()` is the call
    // this file elsewhere goes out of its way to make exactly once (`window_display_facts`), and
    // it sat here ungated at 62.5 Hz because the change-detect was written AFTER it. The gate is
    // `monitor_probe_due` (pure, tested); every one of its "ask now" terms is free to read.
    {
        let s = app.window().size();
        let sf = app.window().scale_factor();
        let geom = (s.width, s.height, (sf * 1000.0) as u32);
        let due = monitor_probe_due(
            last_probe_at_t.get().is_some(),
            geom != last_probe_geom_t.get(),
            chrome_settle_t.active.get(),
            display_resolved,
            last_probe_at_t.get().map_or(Duration::ZERO, |at| now.duration_since(at)),
        );
        // The screen's refresh rate, by which a late picture is judged (`late_frames`): asked for only while the
        // recorder or the frame profile is on, and then once, and again when the window's display was resolved anew.
        // A resize asks nothing; with the instruments off this is one check of their switch.
        if late_frames::refresh_read_due(display_resolved) {
            late_frames::set_refresh_mhz(
                app.window().with_winit_window(|w| w.current_monitor().and_then(|m| m.refresh_rate_millihertz())).flatten(),
            );
        }
        if due {
            last_probe_at_t.set(Some(now));
            last_probe_geom_t.set(geom);
            let (sw, sh) = current_monitor_phys_wh(app);
            let (lw, lh) = if sw > 0 && sh > 0 && sf > 0.1 {
                (sw as f32 / sf, sh as f32 / sf)
            } else {
                (0.0, 0.0)
            };
            let last = last_screen_t.get();
            if (lw - last.0).abs() > 0.5 || (lh - last.1).abs() > 0.5 {
                last_screen_t.set((lw, lh));
                app.set_screen_w(lw);
                app.set_screen_h(lh);
            }
        }
    }
    // The `current_monitor()` SYSCALL — the one YELLOW-9 just gated. Its own label so the gate's
    // effect is readable rather than argued: it should now be 0 µs on nearly every tick.
}

#[cfg(windows)]
pub(crate) fn log_window_style(frame: &Frame<'_>) {
    let app = frame.app;
    let dbg_chrome_armed = frame.shared.window_chrome.dbg_chrome_armed;
    let last_style_t = &frame.shared.window_chrome.local.last_style_t;

    // v0.8.25 style-bit probe (FALCON_DEBUG_CHROME=1): poll GWL_STYLE at 60Hz and log every
    // change with decoded frame bits — the decorated-frame-flash diagnostic (see fn doc).
    #[cfg(windows)]
    if dbg_chrome_armed {
        if let Some(bits) = win_style_bits(app) {
            if last_style_t.get() != Some(bits) {
                last_style_t.set(Some(bits));
                let b = bits as u64;
                log_event(&format!(
                    "dbg-style GWL_STYLE=0x{:08x} caption={} thickframe={} popup={} visible={}",
                    b & 0xffff_ffff,
                    b & 0x00C0_0000 == 0x00C0_0000, // WS_CAPTION (= WS_BORDER|WS_DLGFRAME)
                    b & 0x0004_0000 != 0,           // WS_THICKFRAME
                    b & 0x8000_0000 != 0,           // WS_POPUP
                    b & 0x1000_0000 != 0,           // WS_VISIBLE
                ));
            }
        }
    }
}

pub(crate) fn settle_transition(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let dbg_chrome_armed = frame.shared.window_chrome.dbg_chrome_armed;
    let chrome_settle_t = &frame.shared.window_chrome.chrome_settle; // v0.8.23: the tick closes the settle window

    // v0.8.23 (corner round 3): the chrome-settle debounce — the tick IS the clock. While a
    // transition/release window is open: any window resize pushes the deadline; once the
    // window has been resize-quiet for CHROME_SETTLE, (M-1) a pending sticky-square release
    // lands via finish-square-release() (which re-checks conditions LIVE) and (M-2) the
    // transient DWM ROUND mask drops back to DONOTROUND. Zero work when inactive.
    if chrome_settle_t.active.get() {
        let s = app.window().size();
        let sz = (s.width, s.height);
        if sz != chrome_settle_t.last_size.get() {
            chrome_settle_t.last_size.set(sz);
            chrome_settle_t.deadline.set(now + CHROME_SETTLE);
        } else if now >= chrome_settle_t.deadline.get() {
            chrome_settle_t.active.set(false);
            let released = chrome_settle_t.pending_release.take();
            if released {
                app.invoke_finish_square_release();
            }
            if chrome_settle_t.dwm_round.replace(false) {
                #[cfg(windows)]
                set_dwm_corner_pref(app, false);
                if dbg_chrome_armed {
                    log_event(&format!(
                        "dbg-dwm DONOTROUND (settled after quiet {}ms; release-attempted={released})",
                        CHROME_SETTLE.as_millis()
                    ));
                }
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn fullscreen_backstop(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let chrome_settle_t = &frame.shared.window_chrome.chrome_settle;

    // Lane F: the fullscreen backstop (show once the cover has landed and settled, asking for the
    // frames it needs; hide when it is lost; re-assert its place slowly). Returns at once outside
    // fullscreen. It counts its own frames (`fs_backstop::note_frame`), not `present_frames`.
    #[cfg(windows)]
    fs_backstop::step(app, chrome_settle_t.dwm_round.get(), now);
}

pub(crate) fn remax_watchdog(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let state = &frame.shared.window_chrome;
    let want_max_t = &state.want_max;
    let last_remax_t = &state.last_remax;
    #[cfg(target_os = "macos")]
    let restore_validating_t = &state.restore_validating; // v0.9.62 (B1.4): the watchdog's stand-down

    // Keep the window maximized if winit SPURIOUSLY dropped the MAXIMIZED flag (Slint clears it
    // when it pushes set_min/max_inner_size on a layout-constraint change). Throttled so it can't
    // fight in a tight loop; skipped while minimized/immersive. CRUCIAL: only re-assert when the
    // window is STILL ~full-screen — a spurious drop leaves the geometry maximized, whereas an
    // intentional OS snap (Win+←/→ → half) or restore RESIZES it. If the size shrank, the user
    // moved on, so clear the intent instead of fighting the snap (the half-screen-while-maximized
    // bug). The title-bar glyph reads the builtin `maximized` property, kept in OS sync by Slint.
    // v0.9.62 (B1.4): …and it STANDS DOWN while the macOS post-show restore validator owns the
    // window (leg 2 of the restored-maximized kill: the watchdog would otherwise read a window
    // mid-validation and fight the check). A compile-time `false` off macOS, so the Windows
    // condition below is codegen-identical to v0.8.x.
    #[cfg(target_os = "macos")]
    let remax_stood_down = restore_validating_t.get();
    #[cfg(not(target_os = "macos"))]
    let remax_stood_down = false;
    if want_max_t.get()
        && !remax_stood_down
        && !app.window().is_maximized()
        && !app.window().is_minimized()
        && !app.get_immersive()
        && now.duration_since(*last_remax_t.borrow()) > Duration::from_millis(250)
    {
        *last_remax_t.borrow_mut() = now;
        let (sw, sh) = current_monitor_phys_wh(app); // #12: the window's monitor, not the primary
        let sz = app.window().size();
        // still filling the screen (flag dropped but geometry intact) → re-assert; else the user
        // snapped/restored → drop the maximized intent so the OS snap sticks.
        if sw > 0 && sh > 0 && sz.width as f32 >= sw as f32 * 0.90 && sz.height as f32 >= sh as f32 * 0.80 {
            app.window().set_maximized(true);
        } else {
            want_max_t.set(false);
        }
    }
    // The re-maximize watchdog — throttled to 250 ms, and the SECOND `current_monitor()` call
    // site (main.rs's own #12). Left ungated deliberately: it only runs when the maximized flag
    // has actually been dropped, which is not a cadence.
}

#[cfg(target_os = "macos")]
pub(crate) fn poll_native_fullscreen(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let state = &frame.shared.window_chrome;
    let fs_polled_t = &state.local.fs_polled_t;
    let imm_trans_t = &state.immersive_transition;
    let imm_saved_t = &state.immersive_saved;
    let imm_owns_t = &state.immersive_owns_fs;
    let mac_fs_t = &state.mac_os_fullscreen;

    // v0.9.10 (Mac fix 1): reconcile our immersive state with the OS's NATIVE-fullscreen state — one
    // cheap window.fullscreen() read per tick (the house window-state-watchdog pattern, cf. want_max
    // above). While the async Spaces transition is in flight (latch armed) wait for the OS to reach
    // the requested state, then clear the latch (a 1.5 s timeout force-clears a transition that never
    // lands, so the F key can't wedge). Once settled, if the OS left fullscreen WITHOUT us — a Space
    // swipe or the green button (live since the v0.9.11 traffic-lights round) — exit immersive
    // cleanly so the chrome returns; NO set_fullscreen(None) call (we are already out), and the
    // ownership flag resets (v0.9.11: whatever fullscreen existed is gone — nobody owns one now).
    // The reverse (OS fullscreen while we are NOT immersive) is left ALONE: the valid green-button-
    // with-chrome state, not an error. NOTE the latch's exit-side semantics stay EXACTLY v0.9.10:
    // a chrome-only enter/exit (green-button composition) never arms it, so this branch is reached
    // directly in those states.
    // v0.9.60 (W2-2 / findings energy item 2b): that "one cheap window.fullscreen() read per
    // tick" is an AppKit round-trip 62.5 times a second for the life of the process, on an app
    // that is otherwise asleep. It polls at 4 Hz now — except while the Spaces transition latch
    // is armed, where it stays per-tick because that is the state the poll exists to resolve
    // (`support::fs_poll_due`). The BEHAVIOUR of every branch below is untouched; only how
    // often the question is asked changed.
    // v0.9.62 (audit J13 — THE HONEST PRICE OF THAT SAVING): "only how often the question is
    // asked" is true and incomplete. One branch below reacts to a state change the app did not
    // cause — the user leaving fullscreen by a Space swipe or the green button — and that
    // branch now learns about it up to FS_POLL_MS (250 ms) late, so the chrome comes back up to
    // a quarter-second after the Space does. That is a real, deliberate cost, paid to stop 62.5
    // AppKit round-trips a second on an idle app; it is invisible at the 62.5 Hz sampling rate
    // and it is why this comment says it rather than leaving the next reader to measure it.
    // Removing the latency needs the AppKit notification (NSWindowDidExitFullScreenNotification)
    // rather than a faster poll — event plumbing this round deliberately does not do.
    #[cfg(target_os = "macos")]
    {
        // v0.9.67 (fix tail, R2): this is Falcon's CHROME flag, and since the welcome arm it is
        // no longer the transition latch's target — the latch carries its own (`ImmTransition`).
        // Here it means only what the external-exit arm below needs it to mean: "Falcon believes
        // it is immersive", so an OS fullscreen that ended without us has to be reconciled.
        let target = app.get_immersive();
        let since_ms = fs_polled_t
            .get()
            .map(|t| now.duration_since(t).as_millis() as u64)
            .unwrap_or(u64::MAX);
        let due = support::fs_poll_due(since_ms, imm_trans_t.get().is_some());
        if due {
            fs_polled_t.set(Some(now));
        }
        // ── v0.9.67 (d): THE LATCH'S FORCE-CLEAR, UN-NESTED (L43) ────────────────────────────
        // This 1.5 s safety clear used to live INSIDE the `if let Some(os_fs)` below, i.e. it
        // only ran on a tick where the poll was due AND `with_winit_window` handed back an
        // answer. Both conditions are outside our control: one `None` on the due tick and the
        // latch is never force-cleared again, because the ONLY other clear needs `os_fs ==
        // target` — which is exactly what a transition that never landed will never satisfy.
        // The consequence was the S1 candidate the tester reported: every later F logs `ignored
        // (native-fullscreen transition in flight)` and returns, for the life of the process,
        // with no way out but quitting. A time-based escape hatch must not depend on the very
        // read whose absence it exists to survive, so it runs on EVERY tick now.
        //
        // ── v0.9.67 (fix tail, O1): …AND THE IN-BAND ANSWER IS ASKED FIRST ───────────────────
        // Un-nesting the timeout put it AHEAD of the poll, which handed it the boundary tick:
        // a transition that landed at exactly the deadline was cleared as a timeout and logged
        // as a failure. The state was right and the log was a lie, which is the worse half —
        // this is the one line a tester greps for. Both clears now live in one place, and
        // `imm_latch_verdict` (pure, tabled) says which applies: the poll's answer wins wherever
        // it exists, and the timeout is what happens when it does not or does not agree.
        // `os_fs_now` is `None` on a tick with no reading — exactly the case the timeout must
        // survive without consulting it. `mac_fs_t` is the last KNOWN window state (possibly
        // stale — the line says so) purely so the timeout stays diagnosable.
        let os_fs_now =
            due.then(|| app.window().with_winit_window(|w| w.fullscreen().is_some())).flatten();
        if let Some(os_fs) = os_fs_now {
            // v0.9.63 (B-R5-2): cache it. The F arm and the menu bar's Enter/Exit Full Screen
            // row both need to know whether the WINDOW is fullscreen, and this poll is already
            // paying for that question — reading it a second time from the snapshot assembly
            // would put an AppKit round-trip back into the allocation-free half of the tick that
            // v0.9.60 (W2-1) went to some trouble to clear.
            mac_fs_t.set(os_fs);
        }
        // The external-exit arm below is gated on the latch as it stood at the TOP of this tick,
        // not after the clear — a transition resolving this tick must not also be reconciled as
        // an external exit in the same pass. (v0.9.10 semantics, preserved verbatim.)
        let was_armed = imm_trans_t.get().is_some();
        if let Some(tr) = imm_trans_t.get() {
            let elapsed = now.duration_since(tr.armed).as_millis() as u64;
            match imm_latch_verdict(elapsed, os_fs_now, tr.target_fs) {
                LatchVerdict::Hold => {}
                LatchVerdict::ClearLanded => {
                    imm_trans_t.set(None); // the async transition reached the requested state
                }
                LatchVerdict::ClearTimeout => {
                    imm_trans_t.set(None); // safety: a transition that never landed must not wedge F
                    log_event(&format!(
                        "immersive transition: latch timeout (last-known os-fullscreen={} target={})",
                        mac_fs_t.get(),
                        tr.target_fs
                    ));
                }
            }
        }
        if !was_armed {
            if let Some(os_fs) = os_fs_now {
                if !os_fs && target {
                    app.set_immersive(false); // the `changed immersive` .slint handler restores the chrome
                    imm_saved_t.set(None); // keep the enter/exit bookkeeping consistent for the next enter
                    imm_owns_t.set(false); // v0.9.11: the OS fullscreen ended — no one owns one anymore
                    // ── v0.9.67 (fix tail, C-Y-1): REFRESH THE OBSERVER'S REPLAY CACHE ───────
                    // This is the ONE `set_immersive(false)` in the app with no applier pass
                    // behind it, and since v0.9.67 (a) that matters: the AppKit fullscreen
                    // observer cannot read a Slint property, so it replays the flags the LAST
                    // UI-thread pass recorded. Flip immersive here without a pass and the cache
                    // still says `immersive = true` — a later DidEnter (the user re-entering
                    // fullscreen by the green button) would then replay a stale posture and hide
                    // the lights in a window whose chrome is up. Running the pass refreshes the
                    // cache and re-derives the posture from the live styleMask in one go, which
                    // is what every other immersive edge already does.
                    mac_apply_window_chrome(app, false);
                    log_event("immersive exit: external (system fullscreen ended)");
                }
            }
        }
        // ── v0.9.68 (§7 P4): THE CHROME-UP EDGE ─────────────────────────────────────────────
        // The band neutralization needs an edge that fires while a fullscreen simply SITS there,
        // and there isn't one. The DidEnter notification fires once, at a moment when AppKit may
        // not have built its fullscreen toolbar window yet; a static fullscreen produces no
        // `Resized` at all; and the immersive edges only fire when the user toggles the chrome.
        // Left there, the primary arm would depend on the band existing at exactly the instant
        // of one notification.
        // v0.9.69 (§8b): this justification used to name `top-hot` / `mac_bar_reveal_ctx` as the
        // reason no edge arrives with the chrome UP — a live argument when Falcon's own immersive
        // top-edge reveal existed to provide one with the chrome DOWN. That reveal is retired and
        // both identifiers are deleted, so the argument is now simpler and STRONGER rather than
        // stale: NO fullscreen flavour of any kind produces a Falcon-side edge any more, which is
        // exactly why this poll carries the whole primary arm.
        // v0.9.68 fix tail (T2): and that dependence used to be fatal, because a first-pass miss
        // was scored as a FAILURE and demoted to the §6b fallback. It no longer is — `Absent` is
        // its own state now, the posture stays primary through it, and this poll is what turns
        // "not built yet" into "neutralized" within 250 ms of the band appearing.
        //
        // So it rides the poll that is already running. `os_fs_now` is `Some` only on a due tick
        // (`fs_poll_due`, 250 ms — v0.9.60's own cadence), so this is 4 re-assertions a second
        // while fullscreen and ZERO otherwise: no new timer, no new wakeup, and nothing at all on
        // the idle-tick path the round-7 measurement just proved. The pass is idempotent by
        // construction (it re-derives everything from the live styleMask and re-reads every
        // parent) and both its log lines are change-only, so a held fullscreen stays silent.
        // This is also what makes the demotion honestly re-derivable: a band that becomes
        // identifiable a moment after the transition re-promotes on the next poll.
        if os_fs_now == Some(true) {
            mac_apply_window_chrome(app, app.get_immersive());
        }
    }
}

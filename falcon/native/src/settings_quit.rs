//! Settings snapshots, the quit gates, and the one save sequence for every exit.
//! `wire` registers the component and native window close callbacks. `frame` runs
//! at the timer's existing persistence, close-wait, and panic-rescue positions.
//! `save_sequence` returns the stack-owned callable shared by the two exit routes.
//!
//! Readable by others: startup seeds `last_settings_json`. The timer reads
//! `quit_is_pending` and `review_is_quiescing` for its cadence. Keyboard resets
//! request the next settings save through `Shared::save_settings_next_tick`.
//! Folder opening calls `record_panel_min_toggle` before the outgoing row flush.

use crate::*;
use crate::photo_marks::ReviewFlushClock;

pub(crate) struct State {
    quit_when_idle: Rc<Cell<bool>>,
    #[cfg(target_os = "macos")]
    immediate_quit: Rc<Cell<bool>>,
    pub(crate) last_settings_json: Rc<RefCell<String>>,
    save_ctr: Rc<Cell<u32>>,
    last_sel_gen: Rc<Cell<u64>>,
    quiesce_ctr: Rc<Cell<u32>>,
    local: Local,
}

struct Local {
    close_wait: RefCell<library_notices::CloseWait>,
    save_warned: RefCell<HashSet<(u64, String)>>,
    last_flush_gen: Cell<u64>,
    flush_backstop: Cell<u32>,
}

impl State {
    pub(crate) fn new() -> Self {
        // N24: the user closed the window while a copy/move/export worker was mid-run — finish the op
        // first (the tick quits once every busy flag clears); a second close press force-quits.
        let quit_when_idle = Rc::new(Cell::new(false));
        // v0.9.59 (OWNER RULING 08-02 — "⌘Q always kills process; people don't press cmd+q for no
        // reason"): once past the pending-save gate, macOS ⌘Q exits immediately without
        // a rotation reminder. It still runs the graceful exit (settings save + selection flush +
        // writer barrier). This latch tells the shutdown tail that ⌘Q ended the loop, so it can
        // honour an in-flight file operation's safe boundary (support::await_file_op_boundary).
        #[cfg(target_os = "macos")]
        let immediate_quit = Rc::new(Cell::new(false));
        // periodic-persistence bookkeeping (write only when the serialized state changes)
        let last_settings_json = Rc::new(RefCell::new(String::new()));
        let save_ctr = Rc::new(Cell::new(0u32));
        // Ratings quiescence-flush state (Phase G): mirror of `sel_gen` + a settle countdown.
        let last_sel_gen = Rc::new(Cell::new(0u64));
        let quiesce_ctr = Rc::new(Cell::new(0u32));
        // A close waiting on the photo folder's or Library's saves.
        let close_wait_t = RefCell::new(library_notices::CloseWait::default());
        // Set once when a selection (ratings/flags) save fails (read-only/locked card, disk full) so the
        // warning banner + log aren't re-spammed every retry; cleared on the next successful save.
        let save_warned = RefCell::new(std::collections::HashSet::<(u64, String)>::new());
        // Dirty-gate for the periodic selection flush (see step_persistence): the sel_gen last flushed
        // + the ~15 s unconditional-backstop counter.
        let last_flush_gen = Cell::new(0u64);
        let flush_backstop = Cell::new(0u32);
        Self {
            quit_when_idle,
            #[cfg(target_os = "macos")]
            immediate_quit,
            last_settings_json,
            save_ctr,
            last_sel_gen,
            quiesce_ctr,
            local: Local { close_wait: close_wait_t, save_warned, last_flush_gen, flush_backstop },
        }
    }

    pub(crate) fn quit_is_pending(&self) -> bool {
        self.quit_when_idle.get()
    }

    pub(crate) fn review_is_quiescing(&self) -> bool {
        self.quiesce_ctr.get() > 0
    }

    // The loop has ended: run the save sequence. On the Mac, take it back from the terminate hook's
    // storage first. A system quit that ran it successfully ended the process inside AppKit, so this
    // line is never reached after one. `Err(state)` means a system quit already took it: `Failed`
    // (logged then) — a partly run sequence is not retried, its `Once` may be poisoned.
    pub(crate) fn save_after_loop(
        &self,
        #[cfg(not(target_os = "macos"))] save_sequence: support::SaveSequence,
    ) -> Result<(), Box<dyn Error>> {
        #[cfg(target_os = "macos")]
        let save_sequence = macos_open::take_save_sequence();
        #[cfg(not(target_os = "macos"))]
        let save_sequence: Result<support::SaveSequence, support::SystemQuitState> = Ok(save_sequence);
        #[cfg(target_os = "macos")]
        let immediate = self.immediate_quit.get() || macos_open::terminate_was_requested();
        #[cfg(not(target_os = "macos"))]
        let immediate = false; // no ⌘Q, no terminate hook; fix round 1: a file op in flight still waits (save sequence)
        let saved = match save_sequence {
            Ok(save) => {
                save(support::SaveRoute::AfterLoop { immediate });
                #[cfg(target_os = "macos")]
                macos_open::note_saved_after_loop();
                true
            }
            Err(state) => {
                log_event(&format!("shutdown: the save sequence was already taken by a system quit ({state:?}) — not run again"));
                state == support::SystemQuitState::Complete
            }
        };
        // Review R2: an incomplete save is never reported as a clean exit (no `clean shutdown` line, no
        // "state flushed" device-loss message). The process ends with an error status; there is no
        // dialog, and nothing more can be saved safely from here.
        if !saved {
            log_event("shutdown: exiting WITHOUT a complete save (the system-quit save stopped with an error, logged above) — not a clean shutdown");
            return Err("the quit-time save did not complete".into());
        }
        Ok(())
    }
}

impl Shared {
    pub(crate) fn save_settings_next_tick(&self) {
        self.settings_quit.save_ctr.set(60);
    }
}

fn close_saves(app: &MainWindow, shared: &window_state::WindowState) -> library_persistence::SaveState {
    let library = app.get_library_mounted() || library_open::library_installed();
    let unflushed = shared.review_selection.sel_gen.get() != shared.settings_quit.local.last_flush_gen.get();
    library_persistence::state(library).with_photo(&shared.photos.folders.row(), &shared.photos.review, unflushed)
}

fn defer_close(app: &MainWindow, shared: &window_state::WindowState) -> bool {
    let latch = &shared.settings_quit.quit_when_idle;
    !latch.get() && close_saves(app, shared).defer_close(latch)
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    {
        // "Close anyway" from the unapplied-rotations reminder → acknowledge + quit.
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_reminder_close_anyway(move || {
            let rot = &shared.photos.rot; // v0.9.4 (§66/P4a): re-baseline the row's rot_acked
            rot.acknowledge_close_reminder(); // subsequent closes stay quiet
            if let Some(a) = awz.upgrade() {
                a.set_rot_reminder_open(false);
                // Acknowledging unapplied turns does not discard unsaved review data.
                if defer_close(&a, &shared) { return; }
            }
            let _ = slint::quit_event_loop();
        });
    }
    {
        // The reminder's "Open Review" (its button and Enter, `reminder-open-review` in main_window.slint) opened the
        // Review panel on its Rotated tab: it stands at the turned photo nearest the person's place (the owner, 24
        // November 2026): the outlined photo in the Library, the photo on stage in the photo view.
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_reminder_review_opened(move || {
            let Some(a) = awz.upgrade() else { return };
            if a.get_library_mounted() {
                if let Ok(mut roll) = shared.library.roll.try_borrow_mut() {
                    roll.review_toward_outline();
                }
            } else {
                review_selection::review_toward_current();
            }
        });
    }
    {
        // N24 (finish-op-first) + S2 (unapplied-rotations reminder) close gate. Panic-rescue never shows
        // a dialog — it only flushes JSON — so the reminder lives purely on this graceful close-request path.
        let shared = shared.clone();
        // v0.8.121 (Round-B fix F6 = audit A10/A22 + Y1/Y8): the refusal channel + its rate limiter
        // (the cull gate's own 1.5 s shape, so a repeated × cannot spray).
        let close_toast_at: RefCell<Option<Instant>> = RefCell::new(None);
        let awz = app.as_weak();
        app.on_close_requested(move || {
            let busy_cl = &shared.transfers.busy;
            let queue_cl = &shared.transfers.queue; // R16
            let prog_cl = &shared.transfers.progress;
            let quit_cl = &shared.settings_quit.quit_when_idle;
            let notif_cl = &shared.notices;
            let rot_cl = &shared.photos.rot; // the close reminder reads and re-baselines the folder row's `rot_acked`
            let tcu_cr = &shared.notices.toast_counts_unread;
            let toast_left_cr = &shared.notices.toast_left;
            if quit_cl.get() {
                let _ = slint::quit_event_loop(); // already committed (2nd press / quit-when-idle) → force
                return;
            }
            let ops_running = busy_cl.load(Ordering::Relaxed) || !queue_cl.quiet() || prog_cl.running.load(Ordering::Relaxed);
            if ops_running {
                // N24: first press with a copy/move/export/apply worker mid-write — finish it, quit when idle.
                quit_cl.set(true);
                log_event("close requested mid-op — finishing the file operation first");
                notif_cl.push_pending(|| NotifEntry::success(
                    i18n::tr("Finishing the file operation — Falcon closes when it's done (close again to force)"),
                    Instant::now(),
                ));
                return;
            }
            if let Some(a) = awz.upgrade() {
                // v0.8.120 (Y63 / L18) + v0.8.121 (F2, F21): a live BASIC-SHORTCUTS rebind and a
                // live export-preset edit are STAGED edits, and quitting used to persist them.
                //
                // v0.8.122 (M1 = the v0.8.121 verify's S2 finding): the revert is NOT here any
                // more. This handler is one of FOUR routes to `quit_event_loop` — the reminder's
                // "Close anyway", the tick's quit-when-idle and the force-quit second × below all
                // bypass it — so a closure invoked from this arm covered a quarter of the problem.
                // It converges in the shared save sequence instead (`save_sequence` below:
                // `revert_staged_edits`, called immediately before the settings snapshot is read),
                // which is the one point EVERY route passes through. This arm therefore just quits;
                // the disposition below still decides WHETHER it quits, and that is all it decides.
                let reminder_open = a.get_rot_reminder_open();
                // The open folder's turns need the reminder: today's rule.
                let open_count = rot_cl.count_rotated();
                let pending_here = open_count > 0 && rot_cl.rotations_snapshot() != *rot_cl.row().rot_acked.borrow();
                // …or the Library's count is KNOWN and above zero, in every folder of its roll (the owner, 15 November
                // 2026: "in every folder"; `library_rotations.rs`). No roll session: no Library part. Still counting:
                // the close waits on the tick, at most a second, and is asked again (`None` here).
                let library = if reminder_open {
                    library_rotations::ClosePart::Unknown // the reminder is up: this close acknowledges it
                } else {
                    let Some(part) = library_rotations::close_part(&shared.rotation.library, &shared.library.roll) else { return };
                    part
                };
                let pending = pending_here || matches!(library, library_rotations::ClosePart::Known { photos, .. } if photos > 0);
                // One count of photos, never one photo twice (risk R3), and the folders holding them.
                let outside = library_rotations::outside_the_library(&shared.library.roll, rot_cl.row().folder);
                let (number, folders) = library_rotations::reminder_count(library, if pending_here { open_count } else { 0 }, outside);
                // v0.8.121 (F2 / F23i): the disposition is a PURE decision (support::
                // close_request_action) so the "exactly one arm quits, and only that arm reverts"
                // invariant has a test with a real falsifier — this handler is a Slint callback the
                // rig cannot install, which is why the ordering defect went unseen.
                if support::close_request_action(reminder_open, pending, a.get_modal_blocking())
                    == support::CloseAction::Quit
                {
                    if reminder_open {
                        // X pressed again while the reminder is up → treat as acknowledge + quit.
                        rot_cl.acknowledge_close_reminder();
                        a.set_rot_reminder_open(false);
                    }
                    // (the staged-edit revert runs in the shared save sequence — see M1 above)
                } else {
                    // v0.8.120 (design-sweep O9): never stack a SECOND scrim on an open modal. The
                    // reminder mounts AFTER the confirm overlay with its own Theme.scrim, so with
                    // (say) "Discard rotations" up and the window × clicked the user got two
                    // centred panels under two scrims, the dialog double-dimmed beneath — and Esc
                    // then closed the HIDDEN one while the visible reminder did not move. (The Esc
                    // ladder's order is fixed in main_window.slint; this is the other half.) The
                    // reminder is DEFERRED, not lost: the close request is refused, and the next
                    // × / ⌘Q after the dialog resolves raises it normally. Logged, so a refused
                    // close is never a mystery in the field.
                    //
                    // v0.8.121 (Round-B fix F6 = audit A10/A22 + Y1/Y8/Y13): BOTH refusal arms are
                    // AUDIBLE now. The × is not modal-gated (it must stay live above every scrim, by
                    // the title-bar rule), so it rendered fully lit red, painted its danger hover
                    // wash, consumed the press — and did nothing at all, with a falcon.log line as
                    // the only trace. That is the exact silent no-op this round exists to close, on
                    // the one control whose whole meaning is "quit". The toast layer paints UNDER a
                    // confirm scrim, so on the modal arm it reads dimmed — accepted: a dimmed cue
                    // beats no cue, and `log_event` stays as the durable field record. Rate-limited
                    // on the delete key's 1.5 s shape so repeated × presses cannot spray.
                    //
                    // v0.8.122 (M4 = the v0.8.121 verify's S6 finding): the toast narrows to the
                    // DEFER-FOR-MODAL arm, which is the arm with no other feedback. The RAISE arm
                    // had one too, and it was wrong twice over: the reminder panel it raises IS the
                    // feedback (a 392px modal with the count in display type), so the toast said the
                    // same thing again, dimmed, under the reminder's own scrim, and could outlive
                    // it; and because the 1.5 s latch was SHARED and armed BEFORE the branch, an
                    // ordinary raise then SILENCED the deferral arm's toast for the next 1.5 s —
                    // the one case where the toast is the only thing the user gets. The latch now
                    // lives inside the arm that uses it, so it can only ever rate-limit itself.
                    if a.get_modal_blocking() {
                        // v0.8.121 (F6 / audit Y2+Y13): the 30-space run inside this literal was a
                        // wrapped-source artefact that reached falcon.log verbatim and broke the one
                        // greppable phrase the refusal produces.
                        log_event(
                            "close requested with a modal open — deferring the unapplied-rotations reminder until it resolves (no second scrim)",
                        );
                        let now = Instant::now();
                        let recent = close_toast_at.borrow().is_some_and(|t: Instant| {
                            now.duration_since(t) < Duration::from_millis(support::REFUSAL_TOAST_GAP_MS)
                        });
                        if !recent {
                            *close_toast_at.borrow_mut() = Some(now);
                            show_transient_toast(
                                &a,
                                tcu_cr,
                                toast_left_cr,
                                i18n::tr("Finish the open dialog first — Falcon still has unapplied rotations to review."),
                                10_000,
                            );
                        }
                        return;
                    }
                    a.set_rot_reminder_count(i32::try_from(number).unwrap_or(i32::MAX));
                    a.set_rot_reminder_folders(i32::try_from(folders).unwrap_or(i32::MAX));
                    // "Open Review" (the owner's pick, 24 November 2026): the photo view's own panel when every
                    // counted turn is in its list, else the Library's (the switch to the Library, standing at the
                    // photo the person is on).
                    a.set_rot_reminder_library(!a.get_library_mounted() && number > open_count);
                    a.set_rot_reminder_open(true); // show the reminder — do NOT quit yet
                    return;
                }
                if defer_close(&a, &shared) { return; }
            }
            let _ = slint::quit_event_loop();
        });
    }
    {
        // ── v0.8.128 (W-4, owner Q-D verification finding 08-02): THE WINDOW-LEVEL CLOSE DOOR ─────
        //
        // THE HOLE: the callback wired immediately above (`close-requested`, a MainWindow component
        // callback) carries every one of this app's close semantics — the N24 finish-op-first gate,
        // the S2 unapplied-rotations reminder, the modal deferral, quit-when-idle, and the
        // force-quit second press. And until this line it was invoked from exactly ONE place: the
        // custom title-bar's × (main_window.slint's `clicked => { … root.close-requested(); }`).
        //
        // Falcon draws its own title bar, but the OS window underneath still has its own close
        // requests: Alt+F4, the taskbar's right-click → Close, "Close window" from a shell, and the
        // task-switcher. Those arrive at the WINDOW, not at our chip — and because nothing was ever
        // registered on `window().on_close_requested`, they took Slint's unregistered default
        // (HideWindow → loop exit) and walked straight past the reminder path. A photographer with
        // twenty unapplied rotations who pressed Alt+F4 was never asked; a copy batch mid-write was
        // never finished first. The reminder is not a nicety — it is the only thing standing between
        // a pending rotation set and its silent loss.
        //
        // THE FIX is deliberately thin: this handler DECIDES NOTHING. It forwards to the one
        // component handler that owns the whole disposition and then returns `KeepWindowShown`,
        // because that handler — not this one — decides whether this close actually closes:
        //   * Quit arm            → it calls `quit_event_loop()` itself; `KeepWindowShown` does not
        //                           countermand a queued loop exit, so the app closes as before.
        //   * ops-running arm     → sets `quit_when_idle`; the window MUST stay up (that is the
        //                           whole point), and the tick quits when the worker lands.
        //   * reminder arm        → raises the reminder; the window MUST stay up so it can be read.
        //   * modal-deferral arm  → refuses with a toast; the window MUST stay up.
        //   * force-quit (2nd)    → `quit_when_idle` already set → quits immediately.
        // Returning anything else here would fork the decision in two places, which is exactly the
        // L14/L26 shape ("one arbiter, and every invoker mirrors its guard") this repo already
        // rules against — and `HideWindow` in particular would hide the reminder it just raised.
        //
        // The handle is WEAK: this closure is stored on the window, which the `app` owns, so a
        // strong clone would be a reference cycle that never drops.
        let awz_win = app.as_weak();
        app.window().on_close_requested(move || {
            if let Some(a) = awz_win.upgrade() {
                log_event("window: OS-level close request (Alt+F4 / taskbar / shell) — routing through the close-requested disposition");
                a.invoke_close_requested();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
}

pub(crate) enum Step<'a> {
    Persist { shots: &'a [Shot], roll_sizes: &'a inspection::RollSize, now: Instant },
    DeveloperCounts,
    QuitWhenIdle(Instant),
    PanicRescue,
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::Persist { shots, roll_sizes, now } => persist(frame, shots, roll_sizes, now),
        Step::DeveloperCounts => step_dev_fold_counts(frame.app),
        Step::QuitWhenIdle(now) => quit_when_idle(frame, now),
        Step::PanicRescue => rescue_review(frame),
    }
}

fn persist(frame: &Frame<'_>, shots_now: &[Shot], roll_sizes_tick: &inspection::RollSize, now: Instant) {
    let app = frame.app;
    let shared = frame.shared;
    let state = &shared.settings_quit;
    let save_ctr_t = &state.save_ctr;
    let lsj_t = &state.last_settings_json;
    let last_sel_gen_t = &state.last_sel_gen;
    let quiesce_ctr_t = &state.quiesce_ctr;
    let save_warned = &state.local.save_warned;
    let last_flush_gen = &state.local.last_flush_gen;
    let flush_backstop = &state.local.flush_backstop;
    let nvjpeg_choice_t = &shared.render.cells.nvjpeg_choice; // 1.0.15: the periodic save persists the choice
    let auto_orient_t = &shared.photos.auto_orient; // v0.8.0: persisted by step_persistence
    let keymap_t = &shared.keyboard.keymap;
    let cur_dir_t = &shared.folder_opening.memory.cur_dir;
    let folders_t = &shared.photos.folders; // `row()` is the open folder's row, asked for where it is read
    let export_image_path_t = &shared.export_editor.export_image_path;
    let export_presets_t = &shared.export_editor.export_presets;
    let review_t = shared.photos.review.as_ref();
    let sel_gen_t = &shared.review_selection.sel_gen;
    let notif_pending_t = &shared.notices.pending;
    let viewed_lru_t = &shared.folder_opening.memory.viewed_lru; // D2 (v0.3.61): per-folder resume LRU (settings)
    // v0.8.49: the sort machinery's tick handles (dwell routing, persistence, the sort-pick drain).
    let sort_lru_t = &shared.folder_opening.memory.sort_lru;
    let sort_last_used_t = &shared.folder_opening.memory.sort_last_used;
    let panel_lru_t = &shared.photo_details.panel_lru; // v0.8.89: panel-min MRU + last-seen pair into the tick recorder
    let panel_min_seen_t = &shared.photo_details.panel_min_seen;
    let info_view_pref_t = &shared.photo_details.info_view_pref; // v1.0.0-rc (item 33): the persisted FLOOR
    let dcol_t = &shared.display_colour.display_colors;
    let dmig_t = &shared.display_colour.display_migrated;
    let checking_return = !app.get_library_mounted() && !app.get_library_list()
        && shared.folder_opening.rereads.reread.borrow().returning_to(Path::new(&folders_t.row().spelling));
    step_persistence(
        app, shots_now, review_t.index().folders(), save_ctr_t, nvjpeg_choice_t, auto_orient_t, keymap_t,
        cur_dir_t, &folders_t.row(), export_image_path_t, export_presets_t, lsj_t, review_t,
        review_t, save_warned, sel_gen_t, last_sel_gen_t, quiesce_ctr_t,
        last_flush_gen, flush_backstop, notif_pending_t, viewed_lru_t,
        sort_lru_t, sort_last_used_t, // v0.8.49
        panel_lru_t, panel_min_seen_t, // v0.8.89: floating-panel min-state memory
        info_view_pref_t, // v1.0.0-rc (item 33): the info-view FLOOR (2.4a)
        dcol_t,        // v0.8.107: the per-display colour map
        dmig_t,        // v0.8.108: the one-time legacy-migration marker
        roll_sizes_tick,
        checking_return,
        state.quit_is_pending(),
        Some(review_t),
        support::enqueue_review_data,
        now,
    );
}

fn quit_when_idle(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let shared = frame.shared;
    let quit_when_idle_t = &shared.settings_quit.quit_when_idle; // N24
    let close_wait_t = &shared.settings_quit.local.close_wait;
    let toast_counts_unread_t = &shared.notices.toast_counts_unread; // v0.8.120 (Y43)
    let toast_left_t = &shared.notices.toast_left;
    let sel_busy_qt = &shared.transfers.busy; // N24 (quit gate)
    let file_queue_t = &shared.transfers.queue;
    let export_progress_qt = &shared.transfers.progress; // N24 (quit gate)
    // A close waiting on saves says so past one second, in the
    // notification style, with the button "Close anyway" (the notice kind with a button, `show_button_toast`); nothing
    // while no close is pending (the first term is a `Cell` read). While the bell's list covers the card nothing is
    // written, and the words are said again at the next tick. The same words and button stand as one entry in the bell's
    // list while the wait lasts.
    let saves = quit_when_idle_t.get().then(|| close_saves(app, shared));
    let waiting = saves.as_ref().is_some_and(|s| s.outstanding() != 0);
    {
        let live_dir = shared.folder_opening.memory.scanned_dir.borrow();
        let list = library_notices::BellList { log: &shared.notices.log, model: &shared.notices.model, live_dir: &live_dir };
        library_notices::step_close_notice(app, close_wait_t, waiting, now, || {
            let saves = saves.as_ref().expect("only asked for a waiting close");
            library_notices::close_words(saves.outstanding(), &saves.failed)
        }, toast_counts_unread_t, toast_left_t, &list);
    }
    // N24: a close was requested while a file op ran — quit as soon as every op is done
    // (the graceful-shutdown flush after app.run() then runs normally).
    if quit_when_idle_t.get()
        && !sel_busy_qt.load(Ordering::Relaxed)
        && file_queue_t.quiet()
        && !waiting
        && !export_progress_qt.running.load(Ordering::Relaxed)
    {
        let _ = slint::quit_event_loop();
    }
}

fn rescue_review(frame: &Frame<'_>) {
    let app = frame.app;
    let folders_t = &frame.shared.photos.folders;
    let shots_t = &frame.shared.photos.shots;
    let review_t = &frame.shared.photos.review;
    let row = folders_t.row();
    let snap = shots_t.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // The one shared save, as the rescue asks for it (`SaveReason::Rescue`): on this
    // cadence, straight from here, outside the pipeline that is panicking. It always
    // writes (N1, as every review save: the open folder's own file, and only with
    // photos loaded) and advances the baseline, like every review write.
    library_persistence::flush(library_persistence::Flush::Rescue,
        app.get_library_mounted() || library_open::library_installed(), Path::new(&row.spelling),
        library_open::recording_allowed(), || {
        support::save_row(
            support::SaveReason::Rescue,
            &support::RowView {
                row: &row,
                shots: &snap,
                folders: review_t.index().folders(),
                ratings: &review_t.ratings(),
                marks: &review_t.marks(),
                xmp_sync: false, // the rescue saves the review file alone
            },
            support::enqueue_review_data,
        );
    });
}

/// Menu and Dock Quit commit to stopping the batch even if saving marks delays exit.
/// The window close button instead lets the whole batch finish.
#[cfg(any(target_os = "macos", test))]
fn defer_mac_quit(op_cancel: &AtomicBool, export_cancel: &AtomicBool, wait_for_saves: impl FnOnce() -> bool) -> bool {
    export_cancel.store(true, Ordering::Relaxed);
    op_cancel.store(true, Ordering::Relaxed);
    wait_for_saves()
}

/// Returns false while the native menu must keep waiting for saves.
#[cfg(target_os = "macos")]
pub(crate) fn quit_from_menu(frame: &Frame<'_>) -> bool {
    let app = frame.app;
    let shared = frame.shared;
    if defer_mac_quit(&shared.transfers.cancel, &shared.transfers.progress.cancel, || defer_close(app, shared)) {
        return false;
    }
    shared.settings_quit.immediate_quit.set(true);
    log_event(
        "menubar: quit — IMMEDIATE graceful quit (⌘Q, owner ruling 08-02): no deferral, no reminder; queued export remainder cancelled, flush tail runs",
    );
    let _ = slint::quit_event_loop();
    true
}

/// Periodic persistence (~1 s) writes settings/ratings only when the serialized state changed.
/// Marks the ratings cache clean ONLY on a successful write, so a failed write is retried (no silent loss).
pub(crate) fn step_persistence(
    app: &MainWindow,
    shots: &[Shot],
    // Whose each photo of `shots` is (`identity::ShotIndex::folders`, of the review store's own
    // ids): only the row's own photos go into its file.
    list_folders: crate::identity::ListFolders<'_>,
    save_ctr: &Cell<u32>,
    nvjpeg_choice: &AtomicBool, // 1.0.15: the saved GPU-decoding CHOICE (not the runtime flag)
    auto_orient: &AtomicBool, // v0.8.0: persisted like use_nvjpeg/raw_mode
    keymap: &RefCell<HashMap<String, String>>,
    cur_dir: &RefCell<String>,
    // The open folder's row (`folder_table::FolderRow`): everything of the folder the review save
    // reads and writes (its spelling is where its review file is, NOT `cur_dir`, which is
    // next-launch memory and the panel recorder's folder: the two are the same string whenever
    // photos are loaded, and with none loaded nothing is saved; its attrs, its leftovers, its
    // turns, its baseline, its XMP journal), and whose photos of the list go into that file.
    row: &crate::folder_table::FolderRow,
    export_image_path: &RefCell<String>,
    export_presets: &RefCell<Vec<WmPreset>>,
    last_settings_json: &RefCell<String>,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    save_warned: &RefCell<std::collections::HashSet<(u64, String)>>,
    sel_gen: &Cell<u64>,
    last_sel_gen: &Cell<u64>,
    quiesce_ctr: &Cell<u32>,
    last_flush_gen: &Cell<u64>,
    flush_backstop: &Cell<u32>,
    notif_pending: &RefCell<Vec<NotifEntry>>,
    viewed_lru: &RefCell<Vec<(String, String)>>, // v0.3.61: per-folder resume LRU → settings
    // v0.8.49: the sort machinery — the per-folder sort MRU (settings), the CURRENT folder's live
    // json-resident attrs, whether its selection JSON exists (routing), and the global last-picked
    // sort spec (persisted via build_settings below).
    sort_lru: &RefCell<Vec<(String, String)>>,
    sort_last_used: &RefCell<String>,
    // v0.8.89: the per-folder floating-panel min-state memory — the capped settings MRU (for non-journal
    // folders) + the last (info-min, raw-min) the recorder observed (a change vs this = a user toggle to
    // record; v0.8.98: EVERY non-arrangement write reseeds it — the two folder opens, the Settings
    // panels seg's apply, v1.0.0-rc (item 33)'s info-view seg's apply, and the recovery-from-Hidden
    // — so none of them is ever mistaken for a toggle; the full list is on reseed_panel_min_seen).
    panel_lru: &RefCell<Vec<(String, String)>>,
    panel_min_seen: &Cell<(bool, bool, i32)>,
    // v1.0.0-rc (queue item 33, OWNER RULING 2.4a): the info panel view's LAUNCH DEFAULT, written
    // only by the Settings seg (`apply_info_view_seg`) and read here for `build_settings` — which
    // must not read the live `info-view`, because a folder open writes that (see the field's doc).
    info_view_pref: &Cell<i32>,
    // v0.8.107: the per-display colour map — threaded straight through to `build_settings` like the
    // watermark presets, NOT read from a process-global, so the C8 whole-record settings test can
    // keep comparing it (its exclusion list is global-sourced fields only).
    display_colors: &RefCell<BTreeMap<String, crate::support::DisplayColor>>,
    // v0.8.108 (audit A1): the persisted one-time legacy-migration marker, threaded for the same
    // reason — a PERSISTED decision has to ride inside the compared record.
    display_migrated: &Cell<bool>,
    roll_sizes: &crate::inspection::RollSize,
    checking_return: bool,
    closing: bool,
    // The review store, in the app: the tick's save is then the live one (`support::save_row_live`). `None` (a unit
    // that keeps its stars and marks in plain lists) saves through `enqueue_review` off the list.
    live: Option<&crate::review_store::ReviewStore>,
    enqueue_review: impl Fn(&Path, Vec<u8>) -> std::io::Result<()>,
    now: Instant,
) {
    // v0.8.89: per-folder floating-panel min-state — RECORD a user toggle for the CURRENT folder. The two
    // panel min-states (info-min, raw-min) are toggled inside .slint (four TouchAreas, no callback); the
    // tick observes them and records a CHANGE vs the last-seen pair — the ONE shared body
    // (`record_panel_min_toggle`, v0.8.90) also run by apply_scan's cross-folder pre-flush capture, so
    // a toggle in the final frame before a folder swap is never lost (ordering invariant documented on
    // the fn). Journal folders keep it in folder_attrs AND bump `sel_gen` (v0.8.90 audit fix: the attr
    // write alone changes NO generation — both flush gates below read sel_gen, so pre-v0.8.90 only the
    // ~15 s backstop / swap / quit wrote a panel-only toggle); other folders use the capped settings
    // MRU (persisted via build_settings' own 1 s dirty compare). v0.8.98 (v0.8.97-audit
    // C1/C6/C7/C11): the folder-open restore, the Settings seg's apply and the
    // recovery-from-Hidden all reseed `panel_min_seen` (photo_details::reseed_panel_min_seen), so what
    // reaches this recorder is only what the user ARRANGED panel by panel. Shares the SORT cap
    // (cap 0 = memory off → don't record). Never-recorded / empty-dir → no-op.
    record_panel_min_toggle(
        (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
        eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize,
        panel_min_seen,
        // v0.8.98-close — KNOWN EDGE, accepted, do not "fix" this to `last_scanned_dir` without
        // reading this first. Attribution is deliberately `cur_dir` ("the last folder that had
        // PHOTOS"), NOT the scan domain's memory: this recorder writes into the DISPLAYED folder's
        // per-folder memory (its falcon_review_data.json attrs, or its MRU slot), and a photo-less
        // folder has no photos, no journal worth creating and nothing to come back to — so
        // `cur_dir` is the right subject for a WRITE, exactly where it was the wrong subject for
        // the same-folder GATE (v0.8.98 C9) and the sort merge (v0.8.98-close M2).
        //
        // The edge that leaves: while a photo-less folder is on screen, `cur_dir` still names the
        // last photo-bearing folder, so a panel min-toggle made right then is attributed to THAT
        // folder. Reachability is low — the panels' own controls are the only way to toggle, and
        // the photo-less screen is the empty state with no photo under them — and the blast radius
        // is one remembered min-flag pair on a folder the user was just in. Sending it to the
        // photo-less folder instead would be worse: it would mint a journal (or burn a capped MRU
        // slot) for a folder with nothing in it. Accepted as-is; no behaviour change.
        &cur_dir.borrow(),
        row.had_file.get(),
        &row.attrs,
        panel_lru,
        sel_gen,
    );

    // The open folder's review save, as the tick asks for it: the one shared body
    // (`support::save_row`) under the tick's own rule (`SaveReason::Tick`: the snapshot differs from
    // the baseline, or the folder's newest save failed). v0.8.69 (E/H2): when "Sync ratings to XMP"
    // is on, the same flush enqueues the sidecar writes, so ratings ride the same cadence. The
    // schedule is `ReviewFlushClock`'s, just below; this closure is only what is asked for then.
    let flush_sel = || crate::library_persistence::flush(crate::library_persistence::Flush::Tick,
        app.get_library_mounted() || crate::library_open::library_installed(), Path::new(&row.spelling),
        crate::library_open::recording_allowed(), || {
        let reason = crate::support::SaveReason::Tick(crate::support::TickSave { viewed_lru, sort_lru, panel_lru, save_warned, notif_pending, now });
        let view = crate::support::RowView {
            row,
            shots,
            folders: list_folders,
            ratings: &ratings.read(),
            marks: &marks.read(),
            xmp_sync: app.get_xmp_sync(),
        };
        // The app's own tick: the store's kept map gives the row's photos, and the writer makes the file's text
        // (`support::save_row_live`), so this thread neither looks at the whole list nor writes the file out.
        match live {
            Some(store) => crate::support::save_row_live(reason, &view, store, crate::support::enqueue_review_snapshot),
            None => crate::support::save_row(reason, &view, &enqueue_review),
        };
    });
    let clock = ReviewFlushClock { sel_gen, last_sel_gen, quiesce_ctr, last_flush_gen, flush_backstop };

    // Keep the outstanding save on its clock while the worker checks the disk baseline.
    // Once it lands, the first due save includes both this window's and the outside edits.
    if !checking_return {
        let step = if closing { photo_marks::PersistenceStep::Closing } else { photo_marks::PersistenceStep::Quiet };
        photo_marks::frame(&clock, step, &flush_sel);
    }

    save_ctr.set(save_ctr.get() + 1);
    if save_ctr.get() >= 60 {
        save_ctr.set(0);
        let s = build_settings(
            app,
            nvjpeg_choice.load(Ordering::Relaxed),
            auto_orient.load(Ordering::Relaxed),
            &keymap.borrow(),
            &cur_dir.borrow(),
            &export_image_path.borrow(),
            &export_presets.borrow(),
            &viewed_lru.borrow(),
            &sort_last_used.borrow(), // v0.8.49
            &sort_lru.borrow(),
            &panel_lru.borrow(), // v0.8.89
            &display_colors.borrow(), // v0.8.107
            display_migrated.get(), // v0.8.108
            info_view_pref.get(), // v1.0.0-rc (item 33): the FLOOR, not the live view
        );
        let s = roll_sizes.remembered_settings(app, s);
        if let Ok(j) = serde_json::to_string_pretty(&s) {
            if *last_settings_json.borrow() != j {
                save_settings(&s);
                *last_settings_json.borrow_mut() = j;
            }
        }
        // The one-second round of the review save, after the settings: the dirty gate on `sel_gen`
        // and the ~15 s backstop (`ReviewFlushClock::round`).
        if !checking_return { photo_marks::frame(&clock, photo_marks::PersistenceStep::Round, &flush_sel); }
    }
}

/// v1.0.0-rc (queue item 33, sheet 2.4b) — PUBLISH THE DEVELOPER FOLDS' "· N changed" COUNTS: Advanced and Legacy
/// (below), and the fold "Customize new glass UI": its card's rows and the five entries under it (the function's last
/// lines).
///
/// The levers ARE live Slint properties, so this is eight property reads and a comparison against
/// `Settings::default()` — the ONE place those defaults are written (ledger L28/L29: no literal
/// default in `support::dev_fold_counts` and none in the markup). The GPU pin goes through
/// `support::sel_to_override`, the same function `build_settings` persists it with, so the count
/// asks the question the file answers rather than a re-spelling of it.
///
/// EVERY TICK, unconditionally: Slint dedups a set to an unchanged value (`i-slint-core-1.17.0`,
/// `properties.rs:1005–1034` — `Property::set` compares the stored value first and calls
/// `mark_dirty` only when it changed; read from the source by item 33's skeptic), and a dirty gate here
/// would be one more thing to keep in step with eight writers (L44's enumerated-sites trap) for
/// no measurable gain.
///
/// The two headers render these through a state-derived string (ledger L20), so a lever flipped
/// weeks ago announces itself before the fold is opened — the 08-12 F5-4 finding.
pub(crate) fn step_dev_fold_counts(app: &MainWindow) {
    let levers = support::DevLevers {
        async_blur: app.get_async_blur(),
        ram_l2: app.get_ram_l2(),
        detail_sched: app.get_detail_sched(),
        frost_thumb: app.get_frost_thumb(),
        pool18: app.get_pool18(),
        direct_bulk_rating: app.get_direct_bulk_rating(),
        film_drag_cone_deg: app.get_film_cone_deg(),
        gpu_backend_override_set: support::sel_to_override(app.get_gpu_backend_sel()).is_some(),
    };
    let defaults = support::Settings::default();
    let (advanced, legacy) = support::dev_fold_counts(&levers, &defaults);
    app.set_dev_advanced_changed(advanced);
    app.set_dev_legacy_changed(legacy);
    // The third fold, "Customize new glass UI" (shown only with the new glass). Its card's rows are saved in their own
    // file, so their count is read the same way, off the live rows the window shows (`glass-rows`, which
    // `glass_trial::Glass` fills at launch from that file and updates at every pick), against each row's starting
    // step (`glass_trial::ROWS[i].start`); the five entries under the card are settings, counted against
    // `Settings::default()` (`support::dev_glass_entries_changed`). This is the one writer of the fold's count, and it
    // sets the whole sum.
    let rows = app.get_glass_rows();
    let entries = support::DevGlassEntries {
        roll_bar_on_edge: app.get_roll_bar_on_edge(),
        title_bar_way: app.get_title_bar_way(),
        menu_glass_way: app.get_menu_glass_way(),
        strip_frame_way: app.get_strip_frame_way(),
        grid_frame_way: app.get_grid_frame_way(),
    };
    app.set_dev_glass_changed(
        crate::glass_trial::rows_changed(slint::Model::iter(&rows).map(|r| usize::try_from(r.sel).unwrap_or(usize::MAX)))
            + support::dev_glass_entries_changed(&entries, &defaults),
    );
}

/// v0.8.90 (v0.8.89-audit FIX 3): the ONE floating-panel min-state recorder body — compare the live
/// `(info-min, raw-min)` pair against the last-seen pair and record a CHANGE into the current
/// folder's memory. Journal folders: `folder_attrs.panel_min` + a `sel_gen` bump (audit FIX 2 —
/// the attr write alone changes no generation, and the quiescence/periodic flush gates read
/// `sel_gen`, so without the bump only the ~15 s backstop would write a panel-only toggle). Other
/// folders: the capped settings MRU (build_settings' own 1 s dirty compare persists it). Extracted
/// from the step_persistence tick recorder so apply_scan's CROSS-FOLDER pre-flush capture runs the
/// IDENTICAL logic — the two sites cannot drift.
///
/// ORDERING INVARIANT (both call sites): the tick recorder is DEFERRED, so a toggle made in the
/// final frame before a ScanDone drain has not been recorded when apply_scan runs. apply_scan MUST
/// call this for the OUTGOING folder BEFORE `flush_old()` reads `folder_attrs` — after the swap the
/// `panel_min_seen` reseed makes the pending toggle unobservable and it would be silently lost.
/// Pure over its arguments (no MainWindow) — unit-tested (`panel_min_recorder_*`).
///
/// v0.8.98 (v0.8.97-audit C1/C6/C7/C11): WHAT THIS RECORDS is now a decided thing, not an accident
/// of which writes happen to move the pair. It records USER ARRANGEMENTS — the i key, a `−` button,
/// a stub click. It does NOT record a global preference click or a recovery-from-Hidden: those
/// reseed `panel_min_seen` themselves (`reseed_panel_min_seen`, from `apply_panels_seg` /
/// `apply_info_view_seg` / `apply_panels_restore`), exactly as the two folder-OPEN choke points
/// always have. SEVEN reseed sites as of v1.0.0-rc (item 33), one body — the list is on
/// `reseed_panel_min_seen` itself; rig-tested from both directions in
/// `panels_writes_are_invisible_to_the_folder_recorder` and, for the info-view row, in
/// `the_settings_view_is_a_floor_only_the_settings_row_moves` part (3).
pub(crate) fn record_panel_min_toggle(
    cur_min: (bool, bool, i32), // v0.8.138 (X3): (info-min, raw-min, info-view)
    cap: usize,
    panel_min_seen: &Cell<(bool, bool, i32)>,
    dir: &str,
    sel_json_present: bool,
    folder_attrs: &RefCell<FolderAttrs>,
    panel_lru: &RefCell<Vec<(String, String)>>,
    sel_gen: &Cell<u64>,
) {
    if cur_min == panel_min_seen.get() {
        return; // no change since the last observation — the common per-tick no-op
    }
    panel_min_seen.set(cur_min);
    if !crate::library_open::recording_allowed() { return; }
    if !dir.is_empty() && cap > 0 {
        if sel_json_present {
            folder_attrs.borrow_mut().panel_min = Some(cur_min);
            // FIX 2: trip the SAME dirty signal a cull/rotation edit trips, so the existing
            // ~250 ms-quiescence + 1 s-periodic flush cadence writes the toggle (no new timing).
            sel_gen.set(sel_gen.get().wrapping_add(1));
        } else {
            lru_upsert(
                &mut panel_lru.borrow_mut(),
                dir,
                &encode_panel_min(cur_min.0, cur_min.1, cur_min.2),
                cap,
            );
        }
    }
}

/// v0.8.122 (M1 = the v0.8.121 verify's S2 finding): **the staged-edit revert, for EVERY quit.**
///
/// A BASIC-shortcuts rebind and an export-preset edit are both STAGED edits: they live-commit into
/// the keymap / the watermark recipe while the section is unlocked, and every dismiss gesture the
/// app offers reverts them (L18 — Esc, the gear, click-away, Cancel). Quitting must too, because
/// the graceful shutdown flush reads the LIVE keymap: an abandoned rebind that survives to
/// `build_settings` is persisted, on keys that are load-bearing for culling.
///
/// v0.8.121 (F2) put this body behind `on_close_requested`'s Quit arm, which is exactly ONE of the
/// four routes that reach `slint::quit_event_loop`. The other three — the rotation reminder's
/// "Close anyway" (`on_reminder_close_anyway`), the tick's quit-when-idle after a file op finishes,
/// and the force-quit second × (`quit_when_idle` already set) — all walked straight past it and
/// persisted the abandoned edit. The revert now converges in the shared save sequence immediately
/// before the settings snapshot is read. This covers every loop exit, including device loss, and
/// the Mac's system quit hook. That placement also parks `apply_wm_recipe`'s synchronous disk I/O (an
/// image/text preset revert re-reads the watermark PNG) AFTER the window is already gone, where it
/// cannot be seen as a hitch.
///
/// Idempotent and self-gating: with no staged edit live both arms are false and this is a no-op, so
/// it costs a quit nothing. The export arm runs the SAME verb every other dismiss path runs
/// (`export-editor-cancel`), so the editor has exactly two semantics — commit (Save) or revert.
fn revert_staged_edits(
    app: &MainWindow,
    keymap: &Rc<RefCell<HashMap<String, String>>>,
    snapshot: &Rc<RefCell<Vec<(String, String)>>>,
    capturing: &Rc<RefCell<Option<String>>>,
    bind_conflict: &Rc<RefCell<Option<(String, String)>>>,
    keybind_model: &Rc<slint::VecModel<KeybindRow>>,
    basic_model: &Rc<slint::VecModel<KeybindRow>>,
) {
    if app.get_basics_edit() {
        keyboard::revert_basics_edit(app, keymap, snapshot, capturing, bind_conflict, keybind_model, basic_model);
        app.set_basics_edit(false);
        log_event("quitting mid-BASIC-shortcuts edit — reverted the staged rebinds before the settings flush (Cancel semantics)");
    }
    if app.get_export_open() && app.get_export_mode() == 1 {
        app.invoke_export_editor_cancel();
        log_event("quitting mid-preset-editor edit — reverted the staged recipe (Cancel semantics)");
    }
}

// ── THE SAVE SEQUENCE (1.0.16, Mac log-out) ───────────────────────────────────────────────────
// Everything an exit must do before the process ends — the Mac title-bar cleanup, stopping
// unfinished export work, the ordered shutdown tail, and the completed export records — built
// ONCE as a callable over owned handles, so the two exits share it instead of copying it:
// * after the event loop ends (every route on Windows; window ×, ⌘Q, Dock → Quit and any other
//   ordinary quit on the Mac), with the same steps, arguments and order as before 1.0.16;
// * on the Mac, inside `applicationShouldTerminate:` when macOS is logging out, restarting or
//   shutting down. That save must finish BEFORE Falcon answers yes, because after a yes AppKit
//   ends the process without returning from `app.run()` (`macos_open.rs`).
// Whichever exit runs first takes it; the process `Once` inside `graceful_shutdown` is the second
// guard. Owned clones, not borrows: the Mac keeps it in main-thread storage during the loop.
pub(crate) fn save_sequence(
    app: &MainWindow,
    shared: &Shared,
    tick: &Rc<slint::Timer>,
    roll_shutdown: Rc<RefCell<roll_view::RollView>>,
    glass_t: &Rc<RefCell<glass_trial::Glass>>,
) -> support::SaveSequence {
    let sel_busy = &shared.transfers.busy;
    let file_queue = &shared.transfers.queue;
    let op_cancel = &shared.transfers.cancel;
    let export_progress = &shared.transfers.progress;
    let rot = &shared.photos.rot;
    let undo_stack = &shared.transfers.undo_stack;
    let icc_pick_key = &shared.display_colour.icc_pick_key;
    let display_colors = &shared.display_colour.display_colors;
    let display_active = &shared.display_colour.display_active;
    let display_live = &shared.display_colour.display_live;
    let display_open = &shared.display_colour.display_open;
    let display_failed = &shared.display_colour.display_failed;
    let notif_pending = &shared.notices.pending;
    let export_image_path = &shared.export_editor.export_image_path;
    let keymap = &shared.keyboard.keymap;
    let basics_snap = &shared.keyboard.basics_snap;
    let capturing = &shared.keyboard.capturing;
    let bind_conflict = &shared.keyboard.bind_conflict;
    let keybind_model = &shared.keyboard.keybind_model;
    let basic_model = &shared.keyboard.basic_model;
    let nvjpeg_choice = &shared.render.cells.nvjpeg_choice;
    let auto_orient = &shared.photos.auto_orient;
    let cur_dir = &shared.folder_opening.memory.cur_dir;
    let export_presets = &shared.export_editor.export_presets;
    let viewed_lru = &shared.folder_opening.memory.viewed_lru;
    let sort_last_used = &shared.folder_opening.memory.sort_last_used;
    let sort_lru = &shared.folder_opening.memory.sort_lru;
    let panel_lru = &shared.photo_details.panel_lru;
    let display_migrated = &shared.display_colour.display_migrated;
    let info_view_pref = &shared.photo_details.info_view_pref;
    let shots = &shared.photos.shots;
    let review = &shared.photos.review;
    let folders = &shared.photos.folders;
    let last_settings_json = &shared.settings_quit.last_settings_json;
    let panel_min_seen = &shared.photo_details.panel_min_seen;
    let sel_gen = &shared.review_selection.sel_gen;
    let current = &shared.photos.current;
    let export_editor_at_shutdown = shared.clone();
    let pins_at_shutdown = shared.pinned.clone();
    let library_at_shutdown = shared.clone(); // the Library's rotation job, finished in the file-operation step
    let app = app.clone_strong();
    // Fix round 1 (1 November, CS-32): both platforms — every exit stops and waits for a file op.
    let sel_busy = sel_busy.clone();
    let file_queue = file_queue.clone();
    let op_cancel = op_cancel.clone();
    let tick = tick.clone();
    let export_progress = export_progress.clone();
    let rot = rot.clone();
    let generation = shared.folder_opening.generation().clone();
    let undo_stack = undo_stack.clone();
    let pick_rx = shared.folder_opening.picker().pick_rx.clone();
    let icc_pick_key = icc_pick_key.clone();
    let display_colors = display_colors.clone();
    let display_active = display_active.clone();
    let display_live = display_live.clone();
    let display_open = display_open.clone();
    let display_failed = display_failed.clone();
    let notif_pending = notif_pending.clone();
    let export_image_path = export_image_path.clone();
    let keymap = keymap.clone();
    let basics_snap = basics_snap.clone();
    let capturing = capturing.clone();
    let bind_conflict = bind_conflict.clone();
    let keybind_model = keybind_model.clone();
    let basic_model = basic_model.clone();
    let nvjpeg_choice = nvjpeg_choice.clone();
    let auto_orient = auto_orient.clone();
    let cur_dir = cur_dir.clone();
    let export_presets = export_presets.clone();
    let viewed_lru = viewed_lru.clone();
    let sort_last_used = sort_last_used.clone();
    let sort_lru = sort_lru.clone();
    let panel_lru = panel_lru.clone();
    let display_migrated = display_migrated.clone();
    let info_view_pref = info_view_pref.clone();
    let shots = shots.clone();
    let review = review.clone();
    let folders = folders.clone();
    // Issue #11 batch B1: the final saves' comparison baselines.
    let last_settings_json = last_settings_json.clone();
    // 1.1.0 (Codex R1): the panel recorder's state, for the last-frame capture in SaveSettings.
    let panel_min_seen = panel_min_seen.clone();
    let sel_gen = sel_gen.clone();
    let current = current.clone(); // 17 November 2026: the close records the photo the person is on
    let glass_end = glass_t.clone(); // 18 November 2026: the frame-rate judge's summary
    Box::new(move |route: support::SaveRoute| {
        let started = std::time::Instant::now();
        let mut writer_deadline = None;
        let (route_name, immediate) = match route {
            support::SaveRoute::AfterLoop { immediate } => ("after-loop", immediate),
            // A system quit is an immediate quit: a copy may be mid-file, so wait for its boundary.
            support::SaveRoute::System => ("system", true),
        };
        log_event(&format!("shutdown: save sequence begin route={route_name}"));
        window_glass::governor_summary(&glass_end);
        if route == support::SaveRoute::System {
            // The event loop is still alive underneath this callback, so stop the tick and hide
            // the window first — the hide `app.run()` does before every other route's save (the
            // owner approved the same look here, 22 Oct). Hidden, not destroyed: the snapshots
            // below still read the window's state.
            support::guard_teardown("hiding the window", || {
                tick.stop();
                let _ = app.hide();
            });
        }
        // Review R2: the presentation steps write nothing, so a failure in one is logged and
        // the durable save below still runs (`support::guard_teardown`).
        #[cfg(target_os = "macos")]
        support::guard_teardown("restoring the Mac title bar", mac_experiment::shutdown);
        // Any loop-exit route (including device loss) stops unfinished export work. UI Cancel remains
        // nonblocking; completed output provenance is flushed below after the existing shutdown tail.
        export_progress.cancel.store(true, Ordering::Relaxed);
        // Fix round 1 (1 November, CS-32): …and Copy picks, Move rejected and Apply rotations stop
        // after the file or photo in flight, on every route (before, only ⌘Q and the Mac terminate
        // hook raised it; a Windows force-quit killed the worker wherever it was).
        op_cancel.store(true, Ordering::SeqCst);
        // Date taken sort: closing is never delayed by a date read. A cancelled read writes nothing.
        folder_opening::cancel_date_taken_on_close(&folders);

        // ── THE SHUTDOWN TAIL (v0.8.128, J10 + A1.2) ──────────────────────────────────────────────────
        // Every route out of the event loop lands here (1.0.16: and a Mac system log-out, restart or
        // shut-down, from inside the terminate hook), and the ORDER of what follows is load-bearing:
        // the staged-edit revert must precede the settings snapshot it protects, the two worker hand-offs
        // must be drained before the selection flush that persists them, and the writer barrier must be
        // last or the flushes it exists to make durable are not. That order is now
        // `support::graceful_shutdown` — what follows is only its dispatcher, so the sequence has a test
        // (`the_shutdown_tail_runs_its_steps_in_the_one_correct_order`) instead of being a run of
        // statements nothing could assert. The `Once` inside it is what stops a second arrival — the
        // `applicationShouldTerminate:` hook and the ⌘Q key equivalent are two doors into this one exit —
        // from re-running the whole flush over state a first pass already wrote.
        let mut final_shots: Arc<Vec<Shot>> = Arc::new(Vec::new());
        // Fix round 1 (1 November, CS-32): wait whenever a file operation is still running, not
        // only after ⌘Q — a second × mid-Apply on Windows, a device-lost exit.
        let wait_for_op = support::shutdown_waits_for_file_op(immediate, sel_busy.load(Ordering::SeqCst) || !file_queue.quiet());
        support::graceful_shutdown(wait_for_op, &mut |st| match st {
            support::ShutdownStep::AwaitFileOpBoundary => {
                // v0.9.59 (OWNER RULING 08-02 — ⌘Q): the immediate-quit path exits the loop the instant
                // the key is pressed, so a copy/move/export worker can still be mid-write here. The
                // WINDOW is already gone (nothing is being deferred in front of the user); this bounded
                // wait exists so the process does not tear a worker off mid-file. v0.9.61 (A1.3): the
                // copy/move worker polls a cancel flag between FILES now, so this converges after one
                // file rather than being bounded only by the stopwatch.
                // Fix round 1 (1 November, CS-32): every platform, whenever a file operation is still
                // running at exit (a Windows second × or device-lost exit included). Apply rotations
                // polls `op_cancel` (raised above) before each photo, so this returns after the photo
                // in flight, and the drain below then takes every photo the worker wrote.
                // Stage 5 (risk R1, LQ14 A): the Library's Apply or Discard holds the same busy flag, and only its
                // owner here can bring it down: it is cancelled after the photo in flight, finished, and its partial
                // result handled as any result (`library_rotations::finish_for_quit`), before the wait below.
                library_rotations::finish_for_quit(&app, &library_at_shutdown);
                // The photo view's Apply leaves its result and the busy flag for the timer until its journal is
                // written; no timer runs now, so they are released here (`rotation_controls::ApplyEnd`). A worker
                // still writing its last photo lets go itself. The journal is the flush and the barrier below.
                rotation_controls::finish_for_quit(&library_at_shutdown);
                let waiting_since = Instant::now();
                support::await_file_op_boundary(&sel_busy, std::time::Duration::from_secs(10));
                // Delete round, Stage B: a job not yet started still runs, within the same bound.
                support::await_file_op_boundary(file_queue.busy_flag(), std::time::Duration::from_secs(10).saturating_sub(waiting_since.elapsed()));
            }
            support::ShutdownStep::DrainAppliedRotations => {
                // v0.9.61 (A1.2): the apply-rotations worker publishes each written shot into
                // `rot.apply_slot` and the TICK drains it — but ⌘Q exits the loop BETWEEN ticks, so the
                // last shots the worker wrote stayed listed as pending in this folder's journal, and the
                // next Apply here would rotate those files a second time. `lock()`, not `try_lock`:
                // there is no UI left to protect, and the worker holds this mutex only long enough to
                // push a four-field tuple. `rebase_only`, not the tick's closure: that closure would
                // also drop GPU/EXIF caches nothing will read again, run its OWN `save_selection` and
                // take a SECOND 10 s writer barrier — up to 30 s of exit to produce state the flush two
                // steps below writes anyway.
                //
                // v0.9.62 (WAVE B ADDENDUM B4-a): UN-GATED. Wave A scoped this to macOS because ⌘Q is
                // the mac door, but the hole is not the door — it is the loop exiting between ticks with
                // written shots still listed as pending, and Windows reaches that state too (a second
                // click on the title-bar ×, a device-lost loop exit, any route that leaves the loop while
                // the apply worker has published). Deliberately certified as an INTENDED shared change,
                // the same class as A1.1's per-shot publishing: it can only ever REMOVE entries the
                // worker has proven are already on disk.
                if let Some((batch_gen, applied)) = rot.take_apply_batch() {
                    if batch_gen == generation.load(Ordering::Relaxed) && !applied.is_empty() {
                        log_event(&format!(
                            "shutdown: rebasing {} applied rotation(s) the tick never got to drain",
                            applied.len()
                        ));
                        support::rebase_only(&rot, &undo_stack, &applied);
                    }
                }
            }
            support::ShutdownStep::DrainPickerResults => {
                // v0.8.128 (A1.2): a colour profile or a watermark chosen in the last frame is still
                // sitting in the picker channel, and BOTH feed `build_settings` one step below — so
                // quitting used to discard a choice the user had just made in a native dialog.
                // `OpenFolder` is deliberately NOT acted on: starting a folder swap inside the shutdown
                // tail is the one drain that would be actively harmful.
                //
                // v0.9.62 (WAVE B ADDENDUM B4-a): UN-GATED, for the same reason. A colour profile or a
                // watermark chosen in the last frame is a real user choice sitting in a channel, and
                // Windows discards it on exit exactly as macOS did. Intended shared change.
                while let Ok((kind, picked)) = pick_rx.try_recv() {
                    let Some(path) = picked else { continue };
                    match kind {
                        PickKind::PinFolder => pins_at_shutdown.borrow_mut().pin(path),
                        PickKind::OpenFolder => {
                            log_event("shutdown: a folder pick arrived as we were quitting — not opened");
                        }
                        PickKind::Icc => {
                            let key = icc_pick_key.borrow().clone();
                            log_event(&format!(
                                "shutdown: applying the colour profile picked in the last frame ({})",
                                path.display()
                            ));
                            display_colour::apply_picked_icc(
                                &app, &key, &path, &display_colors, &display_active, &display_live,
                                &display_open, &display_failed, &notif_pending,
                            );
                        }
                        PickKind::Watermark => export_editor_at_shutdown.finish_picked_watermark(&app, path),
                    }
                }
            }
            support::ShutdownStep::RevertStagedEdits => {
                revert_staged_edits(
                    &app,
                    &keymap,
                    &basics_snap,
                    &capturing,
                    &bind_conflict,
                    &keybind_model,
                    &basic_model,
                );
            }
            support::ShutdownStep::SaveSettings => {
                // 1.1.0 (Codex R1): capture a panel arrangement from the FINAL frame first, as the
                // folder switch has since v0.8.90 (apply_scan's pre-flush capture). The tick
                // recorder is deferred, and the system route has already stopped the tick, so an
                // Info/RAW minimise or Info-view change made after the last tick would reach
                // neither snapshot. Once, here: this step precedes FlushSelection, so the journal
                // route (the row's attrs, read there) and the settings MRU (`panel_lru`, read by
                // build_settings below) both see it. The same body as the tick's, so memory off
                // (cap 0) and the reseeded programmatic writes behave exactly as they do there.
                record_panel_min_toggle(
                    (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
                    eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize,
                    &panel_min_seen,
                    &cur_dir.borrow(),
                    folders.row().had_file.get(),
                    &folders.row().attrs,
                    &panel_lru,
                    &sel_gen,
                );
                // 17 November 2026 (the owner: "2. fix"): the resume position, the same way. The tick
                // records the photo the person is on only once it has run with the view at rest, so a
                // close right after arriving on a photo saved the one before it. Recorded here, through
                // the tick's own function (the cap, the review file or the settings' list), before both
                // snapshots read it. An empty list on screen records nothing.
                {
                    let on_screen = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if let Some(s) = on_screen.get(*current.borrow()) {
                        folder_opening::record_resume_position(
                            &app, &cur_dir.borrow(), &s.name, folders.row().had_file.get(), &folders.row().attrs, &viewed_lru,
                        );
                    }
                }
                // best-effort final flush on graceful close. Issue #11 batch B1: built once, and
                // written only if it changed since the last load or save, or that save is pending
                // or failed, so a window that changed nothing can't revert another window's settings.
                let s = build_settings(
                    &app,
                    nvjpeg_choice.load(Ordering::Relaxed), // 1.0.15: the choice, not the runtime flag
                    auto_orient.load(Ordering::Relaxed),
                    &keymap.borrow(),
                    &cur_dir.borrow(),
                    &export_image_path.borrow(),
                    &export_presets.borrow(),
                    &viewed_lru.borrow(),
                    &sort_last_used.borrow(), // v0.8.49
                    &sort_lru.borrow(),
                    &panel_lru.borrow(), // v0.8.89
                    &display_colors.borrow(), // v0.8.107
                    display_migrated.get(), // v0.8.108
                    info_view_pref.get(), // v1.0.0-rc (item 33): the FLOOR, not the live view
                );
                let s = roll_shutdown.borrow().sizes.remembered_settings(&app, s);
                if support::settings_final_save_needed(&last_settings_json.borrow(), &s, support::SETTINGS_SAVES.status()) {
                    save_settings(&s);
                } else {
                    log_event("shutdown: settings unchanged since the last save — not rewritten");
                }
            }
            support::ShutdownStep::FlushSelection => {
                final_shots = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // The open folder's row: its review file is in its own folder (the row's spelling).
                // `cur_dir`, read for the settings one step up, is next-launch memory only.
                let row = folders.row();
                // The one shared save, as the shutdown asks for it (`SaveReason::Quitting`).
                // N1: skipped when nothing is loaded (empty/photo-less current folder): an empty map is
                // never written (`save_target`, inside). Aimed at `cur_dir`, which is kept on the last
                // photo'd folder, such a write would wipe THAT folder's ratings. The last real folder
                // was already saved by its own swap-away flush. v0.8.69 (E/H2): any pending rating
                // deltas go to their XMP sidecars first (when sync is ON), so the barrier below makes
                // them durable before the writer thread is torn down. Issue #11 batch B1: the folder
                // switch's gate (the final flushes' rule in `support::save_row`).
                library_persistence::flush(library_persistence::Flush::Quit,
                    app.get_library_mounted() || library_open::library_installed(), Path::new(&row.spelling),
                    library_open::recording_allowed(), || {
                    support::save_row(
                        support::SaveReason::Quitting,
                        &support::RowView {
                            row: &row,
                            shots: &final_shots,
                            folders: review.index().folders(),
                            ratings: &review.ratings(),
                            marks: &review.marks(),
                            xmp_sync: app.get_xmp_sync(),
                        },
                        support::enqueue_review_data,
                    );
                });
            }
            support::ShutdownStep::RemoveDateCaches => {
                // Share the existing ten-second writer deadline; no extra quit delay.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                writer_deadline = Some(deadline);
                roll_shutdown.borrow_mut().leave(&app);
                support::date_cache_lifecycle::finish_all(deadline);
                support::close_date_cache_removals();
            }
            support::ShutdownStep::WriterBarrier => {
                // v0.8.36 (ITEM 1, barrier c): DRAIN the writer so the final settings + selection saves
                // above are durable before the process exits (the writer thread would otherwise be torn
                // down mid-write). Log+proceed on timeout — a hung network drive must never wedge exit.
                crate::ui_thread::allowed("quitting waits on the interface thread until the last saves are on disk", 250,
                    || support::writer_barrier_for(Vec::new(), writer_deadline.map_or(std::time::Duration::from_secs(10), |d| d.saturating_duration_since(std::time::Instant::now()))));
            }
            support::ShutdownStep::UnregisterFolder => {
                support::unregister_open_folder(); // v0.8.36 (ITEM 3): drop our open-folders registry entry
            }
        });

        // RAW decode can outlive the Mac's bounded file-operation wait. This snapshot is synchronized
        // with the final rename, and the cancel flag prevents any later unfinished output publishing.
        export_progress.stop_and_flush_completed();

        // NOTE (v0.8.122 / M1, preserved from the pre-extraction tail): `RevertStagedEdits` is
        // deliberately the step BEFORE `SaveSettings`. `build_settings` reads `&keymap.borrow()`, so an
        // abandoned rebind still live at that point is an abandoned rebind written to settings.json —
        // which is precisely why the order above is a tested object now and not a run of statements.
        let _ = &final_shots; // the FlushSelection step owns it; kept named for the reader
        log_event(&format!(
            "shutdown: save sequence complete route={route_name} elapsed_ms={}",
            started.elapsed().as_millis()
        ));
    })
}

// v0.9.61 (A1.5): …and `applicationShouldTerminate:` beside it, by the same technique. This is
// the quit door that does NOT depend on the menu graft being current — the Dock's Quit, a
// polite SIGTERM-shaped quit, an Apple-events quit, and ⌘Q in the window between muda replacing
// the bar and our next re-graft all arrive through it, and all of them used to reach
// `terminate:` and kill the process before the flush tail could run. Registered flags: the
// copy/move file-boundary latch and the web export's own cancel, so the hook stops in-flight
// batches at a safe boundary exactly as the ⌘Q menu arm does.
#[cfg(target_os = "macos")]
pub(crate) fn install_mac_quit_hooks(app: &MainWindow, shared: &Shared, save_sequence: support::SaveSequence) {
    let op_cancel = &shared.transfers.cancel;
    let export_progress = &shared.transfers.progress;
    let oc = op_cancel.clone();
    macos_open::register_quit_cancel(Box::new(move || oc.store(true, Ordering::Relaxed)));
    let ep = export_progress.clone();
    macos_open::register_quit_cancel(Box::new(move || ep.cancel.store(true, Ordering::Relaxed)));
    // 1.0.16: the save sequence goes in BEFORE the hook, so no request can find it missing.
    let close_window = app.as_weak();
    let close_shared = shared.downgrade();
    macos_open::register_library_close_wait(move || {
        let Some(shared) = close_shared.upgrade() else { return false };
        defer_mac_quit(&shared.transfers.cancel, &shared.transfers.progress.cancel, || {
            close_window.upgrade().is_some_and(|a| defer_close(&a, &shared))
        })
    });
    macos_open::register_save_sequence(save_sequence);
    macos_open::install_terminate_handler();
}

#[cfg(test)]
#[path = "settings_quit_tests.rs"]
mod tests;

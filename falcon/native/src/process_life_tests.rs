//! Tests of `process_life.rs`, mounted from it as `tests`: the system quit, the shutdown steps, the config caps and the
//! diagnostic log.
use super::*;

#[cfg(test)]
mod system_quit_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    fn code(c: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*c)
    }
    const QUIT_EVENT: Option<(u32, u32)> = Some((AE_CORE_EVENT_CLASS, AE_QUIT_APPLICATION));

    /// 1.0.16: each listed reason is recognised on its own; nothing else is a system quit.
    /// FALSIFIERS: drop the event-class check → the `"a reason on another event"` rows redden;
    /// treat every nonzero reason as system → the `"unknown reason"` row reddens; byte-swap
    /// `four_char_code` (`from_le_bytes`) → the literal-value rows redden; delete a row from
    /// `SYSTEM_QUIT_REASONS` → its row below reddens.
    #[test]
    fn only_a_quit_event_with_a_listed_reason_is_a_system_quit() {
        assert_eq!(AE_CORE_EVENT_CLASS, 0x6165_7674, "'aevt' in the Apple Event Manager's byte order");
        assert_eq!(AE_QUIT_APPLICATION, 0x7175_6974, "'quit'");
        assert_eq!(AE_QUIT_REASON, 0x7768_793F, "'why?'");
        for (bytes, name) in [
            (b"quia", "quit all"),
            (b"shut", "shut down"),
            (b"rest", "restart"),
            (b"rlgo", "log out"),
            (b"logo", "log out"),
            (b"rrst", "restart"),
            (b"rsdn", "shut down"),
        ] {
            assert_eq!(
                classify_quit_request(QUIT_EVENT, Some(code(bytes))),
                QuitRequest::System { reason: code(bytes), name },
                "{} is a system quit",
                four_char_code_text(code(bytes))
            );
        }
        assert_eq!(SYSTEM_QUIT_REASONS[3].0, 0x726C_676F, "kAEReallyLogOut = 'rlgo'");
        assert_eq!(classify_quit_request(None, None), QuitRequest::Ordinary, "⌘Q / terminate: from code: no event");
        assert_eq!(classify_quit_request(QUIT_EVENT, None), QuitRequest::Ordinary, "Dock → Quit: a quit event, no reason");
        assert_eq!(classify_quit_request(QUIT_EVENT, Some(0)), QuitRequest::Ordinary, "a zero reason");
        assert_eq!(classify_quit_request(QUIT_EVENT, Some(code(b"stat"))), QuitRequest::Ordinary, "unknown reason");
        assert_eq!(
            classify_quit_request(Some((AE_CORE_EVENT_CLASS, code(b"odoc"))), Some(code(b"rlgo"))),
            QuitRequest::Ordinary,
            "a reason on another event (open documents) is not a quit"
        );
        assert_eq!(
            classify_quit_request(Some((code(b"misc"), AE_QUIT_APPLICATION)), Some(code(b"rlgo"))),
            QuitRequest::Ordinary,
            "a reason on another event class is not a quit"
        );
    }

    /// One recorder for every hook, so a row can assert the ORDER things happened in.
    #[derive(Default)]
    struct Record {
        seen: RefCell<Vec<&'static str>>,
        save: RefCell<Option<SaveSequence>>,
    }

    fn answer(request: QuitRequest, first: bool, state: &Cell<SystemQuitState>, rec: &Rc<Record>) -> TerminateReply {
        let (r1, r2, r3) = (rec.clone(), rec.clone(), rec.clone());
        let mut raise = move || r1.seen.borrow_mut().push("cancels");
        let mut leave = move || r2.seen.borrow_mut().push("leave loop");
        let mut take = move || {
            r3.seen.borrow_mut().push("take");
            r3.save.borrow_mut().take()
        };
        answer_terminate_request(
            request,
            first,
            state,
            &mut TerminateHooks { raise_cancels: &mut raise, leave_loop: &mut leave, take_save: &mut take },
        )
    }

    fn recording_save(rec: &Rc<Record>) -> SaveSequence {
        let r = rec.clone();
        Box::new(move |route| {
            assert_eq!(route, SaveRoute::System, "the callback runs the system route");
            r.seen.borrow_mut().push("save");
        })
    }

    const LOG_OUT: QuitRequest = QuitRequest::System { reason: 0x726C_676F, name: "log out" };

    /// 1.0.16: a system quit raises the cancels, runs the WHOLE save sequence, and only then says
    /// Now; an ordinary quit is exactly the pre-1.0.16 Cancel + leave-the-loop.
    /// FALSIFIERS: answer Now before running the save (or without it) → the `"saved before Now"`
    /// row reddens; leave the loop on the system route → its sequence row reddens; take the save
    /// again on a second request → the `"not taken twice"` row reddens; skip raising cancels → the
    /// sequence rows redden.
    #[test]
    fn a_system_quit_saves_before_it_says_now_and_an_ordinary_quit_is_unchanged() {
        let rec = Rc::new(Record::default());
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(QuitRequest::Ordinary, true, &state, &rec), TerminateReply::Cancel);
        assert_eq!(*rec.seen.borrow(), ["cancels", "leave loop"], "ordinary first request: unchanged");
        assert_eq!(state.get(), SystemQuitState::Idle, "an ordinary quit does not touch the system state");
        rec.seen.borrow_mut().clear();
        assert_eq!(answer(QuitRequest::Ordinary, false, &state, &rec), TerminateReply::Cancel);
        assert!(rec.seen.borrow().is_empty(), "a repeated ordinary request does nothing");

        let rec = Rc::new(Record::default());
        *rec.save.borrow_mut() = Some(recording_save(&rec));
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(LOG_OUT, true, &state, &rec), TerminateReply::Now);
        assert_eq!(*rec.seen.borrow(), ["cancels", "take", "save"], "saved before Now, without leaving the loop");
        assert_eq!(state.get(), SystemQuitState::Complete);
        rec.seen.borrow_mut().clear();
        assert_eq!(answer(LOG_OUT, false, &state, &rec), TerminateReply::Now, "complete: yes again is safe");
        assert!(rec.seen.borrow().is_empty(), "the save is not taken twice");

        // A system quit after an ordinary one (the loop has not ended yet): the cancels are already
        // up, so it goes straight to the save.
        let rec = Rc::new(Record::default());
        *rec.save.borrow_mut() = Some(recording_save(&rec));
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(LOG_OUT, false, &state, &rec), TerminateReply::Now);
        assert_eq!(*rec.seen.borrow(), ["take", "save"]);

        // The after-loop route already saved (main marks the state Complete): a later system
        // request, e.g. during the device-lost dialog, says yes without a second save.
        let rec = Rc::new(Record::default());
        let state = Cell::new(SystemQuitState::Complete);
        assert_eq!(answer(LOG_OUT, false, &state, &rec), TerminateReply::Now);
        assert!(rec.seen.borrow().is_empty());
    }

    /// 1.0.16: the exceptional branches never claim a save. FALSIFIERS: answer Now when nothing is
    /// registered → the `"missing"` row reddens; drop the `catch_unwind` → the test itself panics;
    /// let `Running` fall through to the save → the nested row records a second `take`; let
    /// `Failed` answer Now → the `"after a failure"` row reddens.
    #[test]
    fn a_missing_panicking_or_nested_save_never_says_now_early() {
        let rec = Rc::new(Record::default());
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(LOG_OUT, true, &state, &rec), TerminateReply::Cancel, "missing: refuse");
        assert_eq!(*rec.seen.borrow(), ["cancels", "take", "leave loop"], "missing: leave the old way");
        assert_eq!(state.get(), SystemQuitState::Failed);
        rec.seen.borrow_mut().clear();
        assert_eq!(answer(LOG_OUT, false, &state, &rec), TerminateReply::Cancel, "after a failure: still no");
        assert!(rec.seen.borrow().is_empty(), "after a failure: nothing re-run");

        let rec = Rc::new(Record::default());
        let r = rec.clone();
        *rec.save.borrow_mut() = Some(Box::new(move |_| {
            r.seen.borrow_mut().push("save");
            panic!("simulated failure inside the save sequence");
        }));
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(LOG_OUT, true, &state, &rec), TerminateReply::Cancel, "panicked: refuse");
        assert_eq!(*rec.seen.borrow(), ["cancels", "take", "save", "leave loop"]);
        assert_eq!(state.get(), SystemQuitState::Failed);

        // A second system request arrives from a nested loop WHILE the save runs: it must say no
        // and must not take or start the save; the outer request then says Now.
        let rec = Rc::new(Record::default());
        let state = Rc::new(Cell::new(SystemQuitState::Idle));
        let nested_reply = Rc::new(Cell::new(None));
        let (r, s, n) = (rec.clone(), state.clone(), nested_reply.clone());
        *rec.save.borrow_mut() = Some(Box::new(move |_| {
            r.seen.borrow_mut().push("save begins");
            n.set(Some(answer(LOG_OUT, false, &s, &r)));
            r.seen.borrow_mut().push("save ends");
        }));
        assert_eq!(answer(LOG_OUT, true, &state, &rec), TerminateReply::Now);
        assert_eq!(nested_reply.get(), Some(TerminateReply::Cancel), "nested while running: not yet");
        assert_eq!(*rec.seen.borrow(), ["cancels", "take", "save begins", "save ends"], "no second take");
        assert_eq!(state.get(), SystemQuitState::Complete);
    }

    /// 1.0.16 (review R2): a failure while hiding the window or restoring the Mac title bar is
    /// logged and the durable save still runs — the shape `main()`'s save sequence has (guarded
    /// presentation steps, then the unguarded save). FALSIFIER: make `guard_teardown` call the step
    /// without `catch_unwind` → the hide panic escapes the sequence, the reply is Cancel and the
    /// `"the save still runs"` assert reddens.
    #[test]
    fn a_failed_presentation_step_does_not_skip_the_save() {
        let rec = Rc::new(Record::default());
        let r = rec.clone();
        *rec.save.borrow_mut() = Some(Box::new(move |_| {
            let hid = guard_teardown("hiding the window", || panic!("simulated failure while hiding"));
            let r2 = r.clone();
            let cleaned = guard_teardown("restoring the Mac title bar", move || r2.seen.borrow_mut().push("cleanup"));
            r.seen.borrow_mut().push(if hid || !cleaned { "wrong guard result" } else { "durable save" });
        }));
        let state = Cell::new(SystemQuitState::Idle);
        assert_eq!(answer(LOG_OUT, true, &state, &rec), TerminateReply::Now, "saved, so yes");
        assert_eq!(*rec.seen.borrow(), ["cancels", "take", "cleanup", "durable save"], "the save still runs");
        assert_eq!(state.get(), SystemQuitState::Complete);
    }
}

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    /// v0.8.151 (F3) — **THE 25 s HEARTBEAT'S fsync NEVER RUNS ON THE CALLER.**
    ///
    /// The hardening wave's surviving stall class, causally pinned by V2: an idle-run heartbeat
    /// spike `hbprof: total=24.2ms fsync=22.6ms` matched its window's `worst_tick=24ms
    /// worst_step=persist+notif` to 0.1 ms — in a window that decoded nothing and presented
    /// nothing. `write_atomic`'s own doc and `logic.md` §4.12 both said this could not happen; both
    /// were false, and both are corrected in the same commit as this row.
    ///
    /// The routing is a TABLE ([`registry_fsync_inline`]) rather than three habits, so there is one
    /// place to read and one place to break — and the third caller is here beside them, because it
    /// is inline for a REASON, not by default: the shutdown write runs after the writer barrier has
    /// already drained the queue it would otherwise be enqueued behind.
    ///
    /// v0.8.153 (skeptic A / O1): the FOLDER-OPEN row flipped. v0.8.151 kept it inline on an
    /// argument that was inverted — see `a_queued_heartbeat_can_never_land_on_top_of_a_later_folder_open`,
    /// which is the property that row now buys.
    ///
    /// FALSIFIER (L28): make [`RegistryCaller::Heartbeat`] answer `true` — v0.8.150 exactly — and
    /// the first row reddens. Make `Shutdown` answer `false` and the third reddens (that one is not
    /// style: it would exit with this instance still listed as holding the folder open).
    #[test]
    fn the_heartbeats_fsync_never_runs_on_the_caller() {
        assert!(
            !registry_fsync_inline(RegistryCaller::Heartbeat),
            "the tick's 25 s registry refresh goes to the durable writer thread — an fsync on a \
             cold disk is 22.6 ms of UI thread, on a cadence, for the whole time a folder is open"
        );
        assert!(
            !registry_fsync_inline(RegistryCaller::FolderOpen),
            "the folder-open write rides the SAME FIFO as the heartbeat, so it is ORDERED after any \
             heartbeat already queued instead of racing it; the collision warning comes out of the \
             READ, which stays on the caller either way"
        );
        assert!(
            registry_fsync_inline(RegistryCaller::Shutdown),
            "the tail's write runs AFTER ShutdownStep::WriterBarrier — enqueuing it would put it \
             behind a barrier that has already acked, and the process would exit still listed"
        );
    }

    /// v0.8.151 (F3), the ordering half: the tail drains the writer BEFORE it unregisters, so a
    /// heartbeat payload still in the FIFO can never land on top of the removal.
    ///
    /// FALSIFIER (L28): swap `WriterBarrier` and `UnregisterFolder` in [`graceful_shutdown_steps`]
    /// and this reddens — which is precisely the state in which routing the heartbeat off-thread
    /// would resurrect the entry the tail just deleted.
    #[test]
    fn the_writer_barrier_precedes_the_unregister_that_the_heartbeat_now_queues_behind() {
        let mut seen: Vec<ShutdownStep> = Vec::new();
        graceful_shutdown_steps(false, &mut |s| seen.push(s));
        let barrier = seen.iter().position(|s| *s == ShutdownStep::WriterBarrier);
        let unreg = seen.iter().position(|s| *s == ShutdownStep::UnregisterFolder);
        assert!(
            matches!((barrier, unreg), (Some(b), Some(u)) if b < u),
            "the writer must be drained before the registry entry is removed: {seen:?}"
        );
    }

    // Falsifier: default the new field to true or omit it from serialization.
    // Falsifier: rotate/truncate before permission is enabled, or initialize on
    // every Off->On; compare actual files rather than a callback-count mirror.
    #[test]
    fn diagnostic_log_files_survive_off_and_resume_without_truncation() {
        let dir = std::env::temp_dir().join(format!("falcon-log-permission-{}-{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("falcon.log");
        let backup = log_backup_path(&path);
        std::fs::write(&path, "previous session").unwrap();
        std::fs::write(&backup, "older session").unwrap();
        let gate = crate::diagnostic_log::LogGate::new();
        gate.set_enabled(false, || initialize_log_file(&path, true));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous session");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "older session");
        gate.set_enabled(true, || initialize_log_file(&path, true));
        let ticket = gate.ticket().unwrap();
        let written = AtomicU64::new(0);
        gate.emit(ticket, || log_append_capped(&path, "first\n", 1_000_000, &written));
        gate.set_enabled(false, || initialize_log_file(&path, true));
        gate.emit(ticket, || log_append_capped(&path, "stale\n", 1_000_000, &written));
        gate.set_enabled(true, || initialize_log_file(&path, true));
        gate.emit(gate.ticket().unwrap(), || log_append_capped(&path, "second\n", 1_000_000, &written));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "previous session");
        std::fs::remove_file(path).unwrap(); std::fs::remove_file(backup).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    /// `reap_stale_temps` keeps a FRESH temp (< 60 s — could be a concurrent instance's in-flight write)
    /// and never touches non-temp files.
    #[test]
    fn reap_keeps_fresh_temp_and_real_files() {
        let dir = std::env::temp_dir().join(format!("falcon_reap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fresh = dir.join("live.falcontmp");
        let real = dir.join("falcon_review_data.json");
        std::fs::write(&fresh, b"t").unwrap();
        std::fs::write(&real, b"{}").unwrap();
        reap_stale_temps(&dir);
        assert!(fresh.exists(), "a just-created temp (a possible concurrent write) is NOT reaped");
        assert!(real.exists(), "a real file is never touched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M15 (v0.8.63): the boot log-rotation naming — the FULL filename gains `.1` (falcon.log →
    /// falcon.log.1, a pid log → falcon-<pid>.log.1), never truncating the `.log` extension, and the
    /// `.1` lands on the filename, not the parent directory.
    #[test]
    fn log_backup_names() {
        assert_eq!(log_backup_path(Path::new("falcon.log")), PathBuf::from("falcon.log.1"));
        assert_eq!(log_backup_path(Path::new("falcon-1234.log")), PathBuf::from("falcon-1234.log.1"));
        let p = Path::new("dir").join("falcon.log");
        assert_eq!(log_backup_path(&p), Path::new("dir").join("falcon.log.1"));
    }

    /// v0.9.21 (item 6): the Mac primary-log-home shape detection — a bundled exe resolves to the
    /// folder CONTAINING the .app; a bare binary to its own dir; degenerate paths never panic.
    /// (The old repoint-rotation test left with the retired mac_repoint_log_to_folder machinery.)
    #[test]
    fn mac_bundle_log_dir_shapes() {
        // The bundle shape: …/Apps/Falcon.app/Contents/MacOS/falcon → …/Apps.
        let exe = Path::new("/Users/t/Apps/Falcon.app/Contents/MacOS/falcon");
        assert_eq!(mac_bundle_log_dir(exe), Some(PathBuf::from("/Users/t/Apps")));
        // Case-insensitive .app match (APFS default is case-insensitive).
        let exe = Path::new("/Users/t/Apps/Falcon.APP/Contents/MacOS/falcon");
        assert_eq!(mac_bundle_log_dir(exe), Some(PathBuf::from("/Users/t/Apps")));
        // A bare (non-bundled) binary keeps the plain exe dir.
        let exe = Path::new("/Users/t/bin/falcon");
        assert_eq!(mac_bundle_log_dir(exe), Some(PathBuf::from("/Users/t/bin")));
        // Near-miss shapes are NOT bundles (wrong dir names) → exe dir.
        let exe = Path::new("/Users/t/Falcon.app/Contents/Resources/falcon");
        assert_eq!(
            mac_bundle_log_dir(exe),
            Some(PathBuf::from("/Users/t/Falcon.app/Contents/Resources"))
        );
        let exe = Path::new("/Users/t/NotABundle/Contents/MacOS/falcon");
        assert_eq!(mac_bundle_log_dir(exe), Some(PathBuf::from("/Users/t/NotABundle/Contents/MacOS")));
        // A bundle at the filesystem root still resolves (the .app's parent is "/").
        let exe = Path::new("/Falcon.app/Contents/MacOS/falcon");
        assert_eq!(mac_bundle_log_dir(exe), Some(PathBuf::from("/")));
        // A bare filename with no parent → None (choose_log_dir then reports "couldn't be resolved").
        assert_eq!(mac_bundle_log_dir(Path::new("falcon")), Some(PathBuf::from("")));
    }

    /// v0.8.82 (owner): the central-log decision — exe dir primary, Downloads fallback,
    /// config dir last resort; the fallback note is None only on the primary, and every
    /// fallback sentence names why the earlier tier lost (the log's honest first line).
    #[test]
    fn choose_log_dir_tiers() {
        let exe = || Some(PathBuf::from("C:/apps/falcon"));
        let dl = || Some(PathBuf::from("C:/users/x/Downloads"));
        let cfg = || Some(PathBuf::from("C:/users/x/AppData/Local/Falcon"));
        let all: &dyn Fn(&Path) -> bool = &|_| true;
        let none: &dyn Fn(&Path) -> bool = &|_| false;

        // primary: the exe dir wins with NO note.
        let (d, note) = choose_log_dir(exe(), dl(), cfg(), all).unwrap();
        assert_eq!(d, PathBuf::from("C:/apps/falcon"));
        assert!(note.is_none(), "the primary carries no fallback note");

        // exe dir unwritable → Downloads, note names the app folder.
        let ro_exe: &dyn Fn(&Path) -> bool = &|p| p != Path::new("C:/apps/falcon");
        let (d, note) = choose_log_dir(exe(), dl(), cfg(), ro_exe).unwrap();
        assert_eq!(d, PathBuf::from("C:/users/x/Downloads"));
        let note = note.expect("the fallback carries the honest sentence");
        assert!(note.contains("C:/apps/falcon") && note.contains("isn't writable"));
        assert!(note.contains("Downloads"));

        // exe dir UNRESOLVABLE → Downloads, note says so.
        let (d, note) = choose_log_dir(None, dl(), cfg(), all).unwrap();
        assert_eq!(d, PathBuf::from("C:/users/x/Downloads"));
        assert!(note.unwrap().contains("couldn't be resolved"));

        // exe dir unwritable AND no Downloads → the config dir keeps logging alive.
        let (d, note) = choose_log_dir(exe(), None, cfg(), ro_exe).unwrap();
        assert_eq!(d, PathBuf::from("C:/users/x/AppData/Local/Falcon"));
        assert!(note.unwrap().contains("Downloads is unavailable"));

        // nothing writable at all → None (stderr-only logging, never a crash).
        assert!(choose_log_dir(exe(), dl(), cfg(), none).is_none());
        assert!(choose_log_dir(None, None, None, all).is_none());
    }

    /// v0.8.83: the SPLIT — the primary `falcon.log` rides the central log HOME (exe dir → Downloads
    /// → config), but the secondary per-pid logs (and their reaper) live in the APP-PRIVATE config
    /// dir, so `clean_old_pid_logs` never deletes files in a user-facing folder. Reverting
    /// `pid_log_path` to the home (the v0.8.82 form) fails the pid-dir assertion below.
    #[test]
    fn pid_logs_stay_in_config_dir_while_main_log_rides_the_home() {
        if let Some(cfg) = config_dir() {
            let pid = pid_log_path().expect("a resolvable config dir → a pid-log path");
            assert_eq!(pid.parent(), Some(cfg.as_path()), "pid logs live in the config dir");
            let name = pid.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                name.starts_with("falcon-")
                    && name.ends_with(".log")
                    && name.contains(&std::process::id().to_string()),
                "pid log is named falcon-<pid>.log, got {name}"
            );
        }
        if let Some(home) = log_dir() {
            let main = log_path().expect("a resolvable log home → a falcon.log path");
            assert_eq!(main, home.join("falcon.log"), "the primary log rides the central home");
        }
    }

    /// v0.8.151 — the CONFIG-dir reads get the byte cap their two shoot-folder peers have
    /// carried since v0.8.x, for the reason those peers state: `read_to_string` sizes its buffer
    /// from the file length, so an unbounded file is an unbounded allocation — and
    /// `preserve_corrupt_file` cannot help, because it only runs after the read is attempted.
    ///
    /// FALSIFIER (L28): make `over_config_cap` answer `false` for `Some(huge)` and a 2 GB
    /// `settings.json` is a boot-time allocation attempt again.
    #[test]
    fn the_config_reads_are_capped_like_their_peers() {
        assert!(!over_config_cap(None), "a failed stat reads as under-cap — the real IO error wins");
        assert!(!over_config_cap(Some(0)));
        assert!(!over_config_cap(Some(CONFIG_MAX_BYTES)), "exactly at the cap is allowed");
        assert!(over_config_cap(Some(CONFIG_MAX_BYTES + 1)));
        assert!(over_config_cap(Some(2 * 1024 * 1024 * 1024)));
        assert_eq!(CONFIG_MAX_BYTES, SELECTION_MAX_BYTES, "one cap, one number, one reason");
    }

    /// **W10 — falcon.log HAS A SESSION BUDGET.**
    ///
    /// RED-FIRST — RUN. Against the shipped sink (boot rotation only) the crossing row reads
    /// `the log grows without bound for as long as the loop runs`.
    #[test]
    fn the_log_rotates_when_it_fills_its_budget() {
        assert!(!log_rotate_due(0, 200, 1_000), "an empty log takes the line");
        assert!(!log_rotate_due(799, 200, 1_000), "…and so does the one that exactly fills it");
        assert!(
            log_rotate_due(900, 200, 1_000),
            "the log grows without bound for as long as the loop runs"
        );
        // The real numbers: the 2026-08-13 owner log's ~27 lines/s at ~150 B is ~9 MB/h, so the
        // 64 MB cap is ~7 hours of a CHURN and far beyond an ordinary session.
        assert!(log_rotate_due(LOG_SIZE_CAP_BYTES, 150, LOG_SIZE_CAP_BYTES));
        assert!(!log_rotate_due(9 * 1024 * 1024, 150, LOG_SIZE_CAP_BYTES), "an hour of churn is not a rotation");
    }

    /// **W10, THE SINK ITSELF — A SESSION THAT OVERRUNS ITS BUDGET ENDS WITH TWO BOUNDED FILES.**
    ///
    /// The cap and the counter are injected because a row cannot wait for 64 MB; everything else is
    /// the shipped path, including the rename helper the boot rotation uses.
    ///
    /// RED-FIRST — RUN. With `log_rotate_due` answering `false` (the shipped sink: one boot rotation
    /// and nothing after it) the row reads `the log is one unbounded file`.
    #[test]
    fn a_long_session_leaves_two_bounded_logs() {
        let dir = std::env::temp_dir().join(format!("falcon-w10-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("falcon.log");
        let cap = 1_000u64;
        let written = AtomicU64::new(0);
        let line = format!("{}\n", "x".repeat(99)); // 100 B, ~two-thirds of a real log line
        for _ in 0..25 {
            log_append_capped(&p, &line, cap, &written);
        }
        let live = std::fs::metadata(&p).expect("the session log exists").len();
        let backup = std::fs::metadata(log_backup_path(&p)).map(|m| m.len());
        assert!(
            backup.is_ok(),
            "the log is one unbounded file — 2500 B written under a {cap} B cap, no .1 generation"
        );
        assert!(live <= cap, "the live log stays inside its budget ({live} B)");
        assert!(backup.as_ref().unwrap() <= &(cap + line.len() as u64), "…and so does the generation behind it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

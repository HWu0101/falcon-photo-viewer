//! Tests of `durable_writer.rs`, mounted from it as `tests`: the writer thread, `write_atomic`, and the review save's
//! recovery.
use super::*;

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// v0.8.153 (skeptic A / O1) — **A HEARTBEAT ALREADY IN THE QUEUE CAN NEVER LAND ON TOP OF A
    /// FOLDER OPENED AFTER IT.**
    ///
    /// v0.8.151 sent `Heartbeat` to the writer thread and left `FolderOpen` inline, arguing that
    /// enqueuing the open "would let a heartbeat payload built 25 s ago land on top of the folder the
    /// user just opened". That is exactly backwards. Both payloads are BUILT on the caller — the read
    /// half of the read-modify-write never moved — so build order is enqueue order, and one FIFO with
    /// same-target last-write-wins puts the LAST-BUILT payload on disk. It is the INLINE write that
    /// races: it can complete while the older heartbeat is still queued, and that heartbeat then
    /// overwrites the entry naming the folder just opened, leaving a second instance with no
    /// collision warning until the next heartbeat — up to 25 s.
    ///
    /// This drives the queue with the two payloads in the order the app produces them, through the
    /// same injected-sink rig as `writer_fifo_same_target_ordering_and_barrier`, and asserts the
    /// OPEN is what survives.
    ///
    /// FALSIFIER (L28): make [`registry_fsync_inline`] answer `true` for `FolderOpen` — v0.8.151
    /// exactly — and the routing assertion below reddens; that routing is the only thing standing
    /// between this ordering and the inversion.
    #[test]
    fn a_queued_heartbeat_can_never_land_on_top_of_a_later_folder_open() {
        assert!(
            !registry_fsync_inline(RegistryCaller::FolderOpen),
            "the open must ride the queue — an inline open races the heartbeat that is already in it"
        );
        let (tx, rx) = channel::<WriteMsg>();
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let recorded: Arc<Mutex<Vec<(PathBuf, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
        let rec = recorded.clone();
        let sink = move |p: &Path, d: &[u8]| -> std::io::Result<()> {
            rec.lock().unwrap().push((p.to_path_buf(), d.to_vec()));
            Ok(())
        };
        let xmp_sink = |_p: &Path, _r: u8| -> std::io::Result<()> { Ok(()) };
        let on_fail = |_p: &Path, _e: std::io::Error, _is_xmp: bool| panic!("no failure expected");
        let log_sink = |_p: &Path, _l: &str, _ticket: u64| {};
        let h = std::thread::spawn(move || {
            writer_loop(rx, sink, xmp_sink, on_fail, |d: &Path| d.join(SELECTION_FILE), log_sink)
        });

        // ONE target — `open_folders.json` — and the two payloads in the order the app builds them:
        // the tick's refresh (which knows nothing of the folder about to be opened), then the open.
        let reg = PathBuf::from("open_folders.json");
        tx.send(WriteMsg::Write { target: reg.clone(), data: b"heartbeat-only".to_vec() }).unwrap();
        tx.send(WriteMsg::Write { target: reg.clone(), data: b"heartbeat+open".to_vec() }).unwrap();
        let (btx, brx) = channel();
        tx.send(WriteMsg::Barrier(btx)).unwrap();
        brx.recv_timeout(std::time::Duration::from_secs(5)).expect("barrier acked before timeout");

        let r = recorded.lock().unwrap();
        let last = r.iter().rev().find(|(p, _)| p == &reg).map(|(_, d)| d.clone());
        assert_eq!(
            last,
            Some(b"heartbeat+open".to_vec()),
            "the registry must end up holding the OPEN's payload, not the older heartbeat's: {r:?}"
        );
        drop(r);
        drop(tx);
        h.join().unwrap();
    }

    /// The writer's FIFO discipline: same-target writes apply in enqueue order (last-write-wins), a
    /// mixed-target stream keeps arrival order, and a Barrier acks only AFTER every prior write. Uses an
    /// injected recording sink — no real disk (the queue logic is testable in isolation).
    // Falsifier: gate the whole writer loop when diagnostics are off instead of
    // only the Log sink; the durable writes/barrier must still complete.
    #[test]
    fn disabled_diagnostics_do_not_disable_settings_review_or_xmp_writes() {
        let (tx, rx) = channel::<WriteMsg>();
        tx.send(WriteMsg::Log { target: "falcon.log".into(), line: "discard".into(), ticket: 1 }).unwrap();
        tx.send(WriteMsg::Write { target: "settings.json".into(), data: vec![7] }).unwrap();
        tx.send(WriteMsg::ReviewData { dir: "photos".into(), data: vec![8].into(), ticket: 0, library: false }).unwrap();
        tx.send(WriteMsg::XmpRating { sidecar: "photo.xmp".into(), rating: 5 }).unwrap();
        let (ack, done) = channel();
        tx.send(WriteMsg::Barrier(ack)).unwrap();
        drop(tx);
        let gate = crate::diagnostic_log::LogGate::new();
        let writes = std::cell::RefCell::new(Vec::new());
        let ratings = std::cell::RefCell::new(Vec::new());
        writer_loop(rx,
            |p, d| { writes.borrow_mut().push((p.to_path_buf(), d.to_vec())); Ok(()) },
            |p, n| { ratings.borrow_mut().push((p.to_path_buf(), n)); Ok(()) },
            |_, _, _| panic!("unexpected save failure"),
            |dir| dir.join(SELECTION_FILE),
            |_, _, ticket| gate.emit(ticket, || panic!("disabled diagnostic output")));
        done.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(*writes.borrow(), vec![(PathBuf::from("settings.json"), vec![7]),
            (PathBuf::from("photos").join(SELECTION_FILE), vec![8])]);
        assert_eq!(*ratings.borrow(), vec![(PathBuf::from("photo.xmp"), 5)]);
    }

    #[test]
    fn writer_fifo_same_target_ordering_and_barrier() {
        let (tx, rx) = channel::<WriteMsg>();
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let recorded: Arc<Mutex<Vec<(PathBuf, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
        let rec = recorded.clone();
        let sink = move |p: &Path, d: &[u8]| -> std::io::Result<()> {
            rec.lock().unwrap().push((p.to_path_buf(), d.to_vec()));
            Ok(())
        };
        // v0.8.69 (E/H2): record XmpRating messages as a synthetic byte (the rating) so the FIFO ordering
        // vs plain writes AND the barrier drain both cover the new message variant.
        let rec_x = recorded.clone();
        let xmp_sink = move |p: &Path, rating: u8| -> std::io::Result<()> {
            rec_x.lock().unwrap().push((p.to_path_buf(), vec![rating]));
            Ok(())
        };
        let on_fail = |_p: &Path, _e: std::io::Error, _is_xmp: bool| panic!("no failure expected");
        // v0.8.151 (F2): log lines ride the SAME FIFO, recorded here as their own bytes so the
        // ordering assertion below covers them beside the writes.
        let rec_l = recorded.clone();
        let log_sink = move |p: &Path, line: &str, _ticket: u64| {
            rec_l.lock().unwrap().push((p.to_path_buf(), line.as_bytes().to_vec()));
        };
        let h = std::thread::spawn(move || {
            writer_loop(rx, sink, xmp_sink, on_fail, |d: &Path| d.join(SELECTION_FILE), log_sink)
        });

        let a = PathBuf::from("A");
        tx.send(WriteMsg::Write { target: a.clone(), data: vec![1] }).unwrap();
        tx.send(WriteMsg::Write { target: a.clone(), data: vec![2] }).unwrap();
        tx.send(WriteMsg::Write { target: a.clone(), data: vec![3] }).unwrap();
        tx.send(WriteMsg::Write { target: PathBuf::from("B"), data: vec![9] }).unwrap();
        // an xmp:Rating write rides the SAME FIFO — drained by the barrier below like any other message.
        tx.send(WriteMsg::XmpRating { sidecar: PathBuf::from("C.xmp"), rating: 5 }).unwrap();
        // v0.8.151 (F2): …and so does a LOG line, which is what makes "a line logged before a save
        // appears before it" true rather than hoped for.
        tx.send(WriteMsg::Log { target: PathBuf::from("falcon.log"), line: "[1] hello\n".into(), ticket: 1 })
            .unwrap();
        // Barrier drains: it acks only once the five writes above are done (FIFO).
        let (btx, brx) = channel();
        tx.send(WriteMsg::Barrier(btx)).unwrap();
        brx.recv_timeout(std::time::Duration::from_secs(5)).expect("barrier acked before timeout");

        let r = recorded.lock().unwrap();
        assert_eq!(r.len(), 6, "all four writes + the xmp:Rating + the log line ran before the barrier acked");
        assert_eq!(r[0], (a.clone(), vec![1]));
        assert_eq!(r[1], (a.clone(), vec![2]));
        assert_eq!(r[2], (a.clone(), vec![3]));
        assert_eq!(r[3], (PathBuf::from("B"), vec![9]));
        assert_eq!(r[4], (PathBuf::from("C.xmp"), vec![5]), "the xmp:Rating message drained in FIFO order");
        assert_eq!(
            r[5],
            (PathBuf::from("falcon.log"), b"[1] hello\n".to_vec()),
            "the log line drained in FIFO order too — one queue, one order"
        );
        // Same-target last-write-wins: the final value observed for A is the last enqueued (3).
        let last_a = r.iter().rev().find(|(p, _)| p == &a).map(|(_, d)| d.clone());
        assert_eq!(last_a, Some(vec![3]));
        drop(tx);
        h.join().unwrap();
    }

    /// A failing write is retried EXACTLY once, then surfaced (never a silent drop). A subsequent good
    /// write still lands — one bad payload doesn't wedge the queue.
    #[test]
    fn writer_retries_once_then_surfaces() {
        let (tx, rx) = channel::<WriteMsg>();
        let attempts = Arc::new(AtomicU64::new(0));
        let at = attempts.clone();
        let sink = move |p: &Path, _d: &[u8]| -> std::io::Result<()> {
            at.fetch_add(1, Ordering::Relaxed);
            if p == Path::new("fail") {
                Err(std::io::Error::other("boom"))
            } else {
                Ok(())
            }
        };
        // v0.8.69 (E/H2): the xmp:Rating sink follows the SAME retry-once-then-surface discipline — a
        // failing sidecar is attempted twice then surfaced, so a rating-sidecar failure never wedges the
        // queue (and never aborts culling). `at` is shared so its attempts count into the total.
        let at2 = attempts.clone();
        let xmp_sink = move |p: &Path, _rating: u8| -> std::io::Result<()> {
            at2.fetch_add(1, Ordering::Relaxed);
            if p == Path::new("xfail.xmp") {
                Err(std::io::Error::other("xboom"))
            } else {
                Ok(())
            }
        };
        let fails: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let f2 = fails.clone();
        let on_fail = move |p: &Path, e: std::io::Error, _is_xmp: bool| f2.lock().unwrap().push(format!("{} {e}", p.display()));
        // v0.8.151 (F2): a log line is NEVER retried and NEVER surfaced — a failing log that raised
        // an events-centre entry (which logs) would be a loop. It contributes nothing to `attempts`.
        let log_sink = |_p: &Path, _l: &str, _ticket: u64| {};
        let h = std::thread::spawn(move || {
            writer_loop(rx, sink, xmp_sink, on_fail, |d: &Path| d.join(SELECTION_FILE), log_sink)
        });

        tx.send(WriteMsg::Write { target: PathBuf::from("fail"), data: vec![0] }).unwrap();
        tx.send(WriteMsg::Write { target: PathBuf::from("ok"), data: vec![1] }).unwrap();
        tx.send(WriteMsg::XmpRating { sidecar: PathBuf::from("xfail.xmp"), rating: 3 }).unwrap();
        tx.send(WriteMsg::XmpRating { sidecar: PathBuf::from("xok.xmp"), rating: 4 }).unwrap();
        let (btx, brx) = channel();
        tx.send(WriteMsg::Barrier(btx)).unwrap();
        brx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();

        // "fail" → 2 attempts; "ok" → 1; "xfail.xmp" → 2; "xok.xmp" → 1 = 6 total.
        assert_eq!(attempts.load(Ordering::Relaxed), 6, "one retry on each failing target; the good ones ran once");
        assert_eq!(fails.lock().unwrap().len(), 2, "each failure surfaced exactly once after its retry");
        drop(tx);
        h.join().unwrap();
    }

    /// The writer thread resolves a `ReviewData` payload's target ITSELF, at write time. The row is
    /// differential: the same message, two folder states, two targets.
    ///
    /// FALSIFIER (L28): resolve at enqueue time (bake `dir.join(SELECTION_FILE)` into the message
    /// and send `Write`) and the legacy row reddens.
    #[test]
    fn the_writer_resolves_review_data_at_write_time() {
        use std::sync::mpsc::channel;
        let (tx, rx) = channel::<WriteMsg>();
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let seen: Rc<RefCell<Vec<(PathBuf, Vec<u8>)>>> = Rc::new(RefCell::new(Vec::new()));
        let sink_seen = seen.clone();
        // The folder's state as the WRITER sees it when it gets there: legacy-only for the first
        // message, converted by the time the second is written.
        let converted = Rc::new(Cell::new(false));
        let conv = converted.clone();
        tx.send(WriteMsg::ReviewData { dir: PathBuf::from("/f"), data: vec![1].into(), ticket: 0, library: false }).unwrap();
        tx.send(WriteMsg::ReviewData { dir: PathBuf::from("/f"), data: vec![2].into(), ticket: 0, library: false }).unwrap();
        drop(tx);
        writer_loop(
            rx,
            |p, d| {
                sink_seen.borrow_mut().push((p.to_path_buf(), d.to_vec()));
                Ok(())
            },
            |_, _| Ok(()),
            |_, _, _| panic!("no failures in this row"),
            move |dir| {
                let name = review_write_name(conv.get(), !conv.get());
                conv.set(true); // the conversion lands between the two writes
                dir.join(name)
            },
            |_, _, _| {}, // v0.8.151 (F2): no log lines in this row
        );
        let got = seen.borrow();
        assert_eq!(got[0].0, PathBuf::from("/f").join(LEGACY_SELECTION_FILE), "written where the folder was");
        assert_eq!(got[1].0, PathBuf::from("/f").join(SELECTION_FILE), "…and where it is now — same message shape");
        assert_eq!((got[0].1.clone(), got[1].1.clone()), (vec![1], vec![2]), "payloads keep FIFO order");
    }

    /// F-P3 rule 9: what a give-up SAYS. The review-data arm names the data and the folder, never
    /// `falcon_selection.json` — the name this round is removing from the user's vocabulary.
    ///
    /// FALSIFIER (L28): drop the `is_review` branch and the first two rows redden.
    #[test]
    fn a_writer_give_up_names_review_data_by_its_folder() {
        let shoot = Path::new("D:/Shoots/Kanazawa");
        let m = writer_fail_message(&shoot.join(SELECTION_FILE), "os error 5", false);
        assert!(m.starts_with("Review data FAILED to save for Kanazawa"), "got: {m}");
        let l = writer_fail_message(&shoot.join(LEGACY_SELECTION_FILE), "os error 5", false);
        assert!(!l.contains("falcon_selection"), "the legacy FILENAME never reaches the user: {l}");
        assert!(l.contains("Kanazawa"));
        // Everything else keeps the original text verbatim.
        let s = writer_fail_message(Path::new("C:/cfg/settings.json"), "os error 5", false);
        assert!(s.starts_with("Save FAILED for"), "got: {s}");
        let x = writer_fail_message(Path::new("D:/Shoots/IMG_1.xmp"), "os error 5", true);
        assert!(x.contains("XMP sidecar for IMG_1") && x.contains("safe in Falcon"), "got: {x}");
    }

    #[test]
    fn write_atomic_durable_no_leftover_temp() {
        let dir = std::env::temp_dir().join(format!("falcon_wa_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("data.json");
        for i in 0..5u8 {
            write_atomic(&target, &[i]).unwrap(); // rapid repeats → unique temps, no collision
        }
        assert_eq!(std::fs::read(&target).unwrap(), vec![4u8], "last write wins, content intact");
        let temps = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("falcontmp"))
            .count();
        assert_eq!(temps, 0, "a successful write leaves no temp behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod review_save_recovery_tests {
    use super::*;
    fn pending(dir: &Path) -> u64 {
        let ticket = REVIEW_TICKET.fetch_add(1, Ordering::Relaxed);
        REVIEW_SAVES.lock().unwrap().insert(dir.to_owned(), ReviewSaveRecord {
            ticket, status: ReviewSaveStatus::Pending,
        });
        ticket
    }
    /// 1.0.15 (SAVE-O2, review R2): through the real `writer_loop` and the real writer failure
    /// surface (`report_writer_failure`), a failing save shows ONCE however often it is retried; a
    /// write to the same file that succeeds ends the failure, and the next failure shows again — for
    /// review data, settings and an XMP sidecar alike. Two folders with the same name are two
    /// failures (the messages read the same), and a new folder visit lets a save that is still
    /// failing show once more. Nothing here resets the shown failures by hand except the visit.
    ///
    /// FALSIFIER (L28): drop `save_failure_ended` from the writer's JSON or XMP arm and that kind's
    /// count drops to 1; make `save_failure_starts` always true and the retries show; key it by the
    /// file NAME and the same-name folders row drops to 1; drop the reset from `begin_review_visit`
    /// and the visit row reddens.
    #[test]
    fn a_failing_save_shows_once_until_that_file_saves_again() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        begin_review_visit();
        let notices: Mutex<Vec<String>> = Mutex::new(Vec::new());
        // One message through the real writer loop; both tries fail or both succeed.
        let write = |msg: WriteMsg, fail: bool| {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(msg).unwrap();
            drop(tx);
            let outcome = || if fail { Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)) } else { Ok(()) };
            writer_loop(rx, |_, _| outcome(), |_, _| outcome(),
                |p, e, xmp| report_writer_failure(p, &e, xmp, &notices),
                |d| d.join(SELECTION_FILE), |_, _, _| {});
        };
        let shown = || std::mem::take(&mut *notices.lock().unwrap());
        let root = Path::new("/falcon-save-failure-test");
        let (shoot_a, shoot_b) = (root.join("a").join("shoot"), root.join("b").join("shoot"));
        let review = |dir: &Path| WriteMsg::ReviewData { dir: dir.to_path_buf(), data: b"{}".as_slice().into(), ticket: 0, library: false };
        let settings = || WriteMsg::Write { target: root.join("settings.json"), data: b"{}".to_vec() };
        let xmp = || WriteMsg::XmpRating { sidecar: root.join("a").join("IMG_1.xmp"), rating: 3 };
        let kinds: [(&str, &dyn Fn() -> WriteMsg); 3] =
            [("review data", &|| review(&shoot_a)), ("settings", &settings), ("XMP sidecar", &xmp)];
        for (kind, msg) in kinds {
            for fail in [true, true, false, true] {
                write(msg(), fail);
            }
            assert_eq!(shown().len(), 2, "{kind}: failed, retried quietly, saved, failed again");
        }
        write(review(&shoot_b), true); // a different folder that happens to share the name
        assert_eq!(shown().len(), 1, "two folders with the same name are two failures");
        write(review(&shoot_a), true);
        assert!(shown().is_empty(), "a save that is still failing stays quiet…");
        begin_review_visit(); // the user opens the folder again
        write(review(&shoot_a), true);
        assert_eq!(shown().len(), 1, "…until a new visit");
        begin_review_visit(); // hygiene
    }
    /// …and the same on the inline route (no background writer: its start-up failed). The tick asks
    /// `save_failure_starts` for the folder's review file when `save_selection` fails (a census in
    /// main.rs pins that line); `enqueue_review_data`'s successful inline write ends the failure.
    /// FALSIFIER (L28): drop `save_failure_ended` from `enqueue_review_data` and the last row reddens.
    #[test]
    fn an_inline_review_save_failure_shows_once_until_it_saves() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        begin_review_visit();
        let dir = std::env::temp_dir().join(format!("falcon-review-fail-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join(SELECTION_FILE);
        // What the tick does with a save's result.
        let tick_shows = |r: std::io::Result<()>| r.is_err() && save_failure_starts(&review_write_target(&dir));
        std::fs::create_dir(&target).unwrap(); // a folder where the file must go: every write fails
        assert!(tick_shows(enqueue_review_data(&dir, b"one".to_vec())), "the first failure shows");
        assert!(!tick_shows(enqueue_review_data(&dir, b"two".to_vec())), "its retry stays quiet");
        std::fs::remove_dir(&target).unwrap();
        assert!(enqueue_review_data(&dir, b"three".to_vec()).is_ok(), "the save succeeds");
        std::fs::remove_file(&target).unwrap();
        std::fs::create_dir(&target).unwrap();
        assert!(tick_shows(enqueue_review_data(&dir, b"four".to_vec())), "the next failure shows again");
        std::fs::remove_dir_all(&dir).unwrap();
        begin_review_visit(); // hygiene
    }
    #[test]
    fn failed_visit_cannot_retry_empty_folder_or_later_visit() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap();
        begin_review_visit();
        let dir = Path::new("/review-visit-test"); let first_visit = review_visit();
        let first = pending(dir); review_save_complete(dir, first, false);
        assert!(review_save_needs_retry(dir, true));
        // An empty photo list can still have this cur_dir; do not serialize it.
        assert!(!review_save_needs_retry(dir, false));
        begin_review_visit();
        assert_ne!(review_visit(), first_visit);
        // `pending` makes a visit record only. A real save's newest attempt also reaches
        // REVIEW_LATEST, and a failed one there is still retried (CS-53).
        assert!(!review_save_needs_retry(dir, true));
        let later = pending(dir);
        review_save_complete(dir, first, false); review_save_complete(dir, first, true);
        assert_eq!(review_save_status(dir), Some(ReviewSaveStatus::Pending));
        review_save_complete(dir, later, true);
        assert_eq!(review_save_status(dir), Some(ReviewSaveStatus::Saved));
        begin_review_visit();
        assert_eq!(review_save_status(dir), None);
    }
    #[test]
    fn newest_ticket_only_controls_retry_and_disk_acknowledgement() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap();
        let dir = Path::new("/review-ticket-test");
        let first = pending(dir); let latest = pending(dir);
        review_save_complete(dir, first, false); review_save_complete(dir, first, true);
        assert_eq!(review_save_status(dir), Some(ReviewSaveStatus::Pending));
        review_save_complete(dir, latest, false); assert!(review_save_needs_retry(dir, true));
        let retry = pending(dir); review_save_complete(dir, latest, true);
        assert_eq!(review_save_status(dir), Some(ReviewSaveStatus::Pending));
        review_save_complete(dir, retry, true); assert!(!review_save_needs_retry(dir, true));
    }
    #[test]
    fn every_final_failure_is_reported_including_old_visit_and_apply_journal() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap();
        use std::sync::mpsc::channel;
        let dir = Path::new("/review-final-failure");
        let old = pending(dir); begin_review_visit(); let new = pending(dir);
        let (tx, rx) = channel();
        for (ticket, bytes) in [(old, b"old visit".as_slice()), (new, b"Apply rebased".as_slice()), (new, b"exit".as_slice())] {
            tx.send(WriteMsg::ReviewData { dir: dir.into(), data: bytes.into(), ticket, library: false }).unwrap();
        }
        drop(tx);
        let mut failures = Vec::new(); let mut attempts = 0;
        writer_loop(rx, |_, _| { attempts += 1; Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "locked")) },
            |_, _| Ok(()), |path, error, xmp| failures.push((path.to_owned(), error.kind(), xmp)),
            |dir| dir.join(SELECTION_FILE), |_, _, _| {});
        assert_eq!(attempts, 6, "each message retains its immediate retry");
        assert_eq!(failures.len(), 3, "stale/repeated/final failures must never be suppressed");
        assert!(failures.iter().all(|(path, kind, xmp)| path == &dir.join(SELECTION_FILE)
            && *kind == std::io::ErrorKind::PermissionDenied && !xmp));
    }
    #[test]
    fn failed_inline_save_propagates_and_can_recover() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("falcon-review-recovery-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join(SELECTION_FILE); std::fs::create_dir(&target).unwrap();
        assert!(enqueue_review_data(&dir, b"pending".to_vec()).is_err());
        assert!(review_save_needs_retry(&dir, true)); assert!(target.is_dir());
        std::fs::remove_dir(&target).unwrap();
        enqueue_review_data(&dir, b"recovered".to_vec()).unwrap();
        assert_eq!(review_save_status(&dir), Some(ReviewSaveStatus::Saved));
        assert_eq!(std::fs::read(&target).unwrap(), b"recovered");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ── Issue #11 batch B1: the final saves (shutdown, folder switch) ──
    fn b1_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("falcon-b1-{tag}-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn stars(photos: &[(&str, u8)]) -> BTreeMap<String, Sel> {
        photos.iter().map(|&(name, rating)| (name.to_string(), Sel { rating, ..Sel::default() })).collect()
    }
    fn on_disk(dir: &Path) -> BTreeMap<String, Sel> {
        let file: SelectionFile = serde_json::from_slice(&std::fs::read(review_write_target(dir)).unwrap()).unwrap();
        file.photos
    }
    fn no_memo() -> GpuMemo {
        GpuMemo { backend: String::new(), adapter: String::new(), timings: String::new() }
    }
    fn denied() -> std::io::Error {
        std::io::Error::from(std::io::ErrorKind::PermissionDenied)
    }

    /// Falsifier: `changed && pending_or_failed`, or drop either term (in `final_flush_needed`, or in
    /// `settings_final_save_needed`'s status test).
    #[test]
    fn final_flush_decisions() {
        assert!(!final_flush_needed(false, false), "unchanged, nothing pending or failed: skip");
        assert!(final_flush_needed(true, false), "changed: write");
        assert!(final_flush_needed(false, true), "pending or failed: write");
        assert!(final_flush_needed(true, true));
        let s = Settings::default();
        let baseline = serde_json::to_string_pretty(&s).unwrap();
        for (status, writes) in [(None, false), (Some(ReviewSaveStatus::Saved), false),
            (Some(ReviewSaveStatus::Pending), true), (Some(ReviewSaveStatus::Failed), true)] {
            assert_eq!(settings_final_save_needed(&baseline, &s, status), writes, "unchanged settings, {status:?}");
        }
        let mut changed = s.clone();
        changed.wheel_nav = !changed.wheel_nav;
        assert!(settings_final_save_needed(&baseline, &changed, Some(ReviewSaveStatus::Saved)), "changed: always");
    }

    /// Two windows on one folder (generated data; no writer thread, so saves are the inline durable
    /// write). Both loaded the same file; window B (another process) saves its edit; window A, which
    /// changed nothing, then closes or switches folder: B's file stays. When A really edits, its flush
    /// writes (both-edited windows stay last-writer-wins, the stated limit).
    /// Falsifier: make `final_flush_needed` always true (the old unconditional final write).
    #[test]
    fn an_untouched_window_never_overwrites_another_windows_review_data() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("untouched");
        let (rots, attrs) = (BTreeMap::new(), FolderAttrs::default());
        let loaded = stars(&[("IMG_1", 2)]);
        save_selection(&dir, &loaded, &rots, &attrs).unwrap(); // the file both windows opened
        forget_review_attempts(&dir); // window A's fresh open: no attempt of its own
        let a_baseline = RefCell::new(Baseline::from(selection_dirty_json(&loaded, &rots, &attrs)));
        let b = stars(&[("IMG_1", 2), ("IMG_2", 5)]);
        // Window B's save, from its own process: nothing in this process's attempt records.
        save_selection_via(&dir, &b, &rots, &attrs, |d, data| write_atomic(&review_write_target(d), &data)).unwrap();
        assert_eq!(final_review_flush(&dir, &loaded, &rots, &attrs, &a_baseline, enqueue_review_data), Ok(false));
        assert_eq!(on_disk(&dir), b, "the untouched window left B's ratings alone");
        let edited = stars(&[("IMG_1", 4)]);
        assert_eq!(final_review_flush(&dir, &edited, &rots, &attrs, &a_baseline, enqueue_review_data), Ok(true));
        assert_eq!(on_disk(&dir), edited, "a real edit is written");
        assert_eq!(*a_baseline.borrow(), selection_dirty_json(&edited, &rots, &attrs), "and becomes the baseline");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Through the real `writer_loop` and `write_atomic`: a periodic write still queued when the
    /// final flush runs (nothing changed since) gets one more attempt; the folder swap's visit runs
    /// between; the writer fails both tries of the first write and the final attempt lands. Then a
    /// same-folder rescan clears the visit before a write fails: the exit flush still retries. A fresh
    /// open after a save that landed forgets it. Falsifier: ignore the status in `final_review_flush`, or read the
    /// visit's `review_save_status` there instead of `review_final_status`, or make
    /// `forget_review_attempts` a no-op.
    #[test]
    fn a_pending_or_failed_review_write_keeps_its_final_attempt() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("pending");
        let (rots, attrs) = (BTreeMap::new(), FolderAttrs::default());
        let run = |rx: std::sync::mpsc::Receiver<WriteMsg>, failing_tries: usize| {
            let mut tries = 0;
            writer_loop(rx, |p, d| { tries += 1; if tries <= failing_tries { Err(denied()) } else { write_atomic(p, d) } },
                |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
            tries
        };
        forget_review_attempts(&dir);
        let baseline = RefCell::new(Baseline::default());
        // The tick's flush queues an edit and advances the baseline: an enqueue, not a save.
        let edit = stars(&[("IMG_1", 4)]);
        let (tx, rx) = std::sync::mpsc::channel();
        let via = |d: &Path, data: Vec<u8>| enqueue_review_data_via(Some(&tx), d, data);
        save_selection_via(&dir, &edit, &rots, &attrs, via).unwrap();
        *baseline.borrow_mut() = selection_dirty_json(&edit, &rots, &attrs).into();
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Pending));
        assert_eq!(final_review_flush(&dir, &edit, &rots, &attrs, &baseline, via), Ok(true), "pending: one more attempt");
        begin_review_visit(); // the folder swap
        drop(tx);
        assert_eq!(run(rx, 2), 3, "the first write failed twice, the final attempt once");
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Saved), "the newest attempt decides");
        assert_eq!(on_disk(&dir), edit);

        // Same folder: a sort pick's rescan clears the visit, then the queued write fails.
        let edit = stars(&[("IMG_1", 5)]);
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &edit, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        *baseline.borrow_mut() = selection_dirty_json(&edit, &rots, &attrs).into();
        begin_review_visit();
        drop(tx);
        run(rx, usize::MAX);
        assert_eq!(review_save_status(&dir), None, "the visit forgot it");
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Failed), "the final flushes still know");
        assert_eq!(final_review_flush(&dir, &edit, &rots, &attrs, &baseline, enqueue_review_data), Ok(true), "the exit retries");
        assert_eq!(on_disk(&dir), edit);

        // A fresh open after a save that landed reads disk and forgets the attempt. (R1: after a save
        // that failed it reads that save's bytes instead and keeps the attempt; see
        // `a_failed_save_survives_leaving_and_reopening_the_folder`.)
        let edit = stars(&[("IMG_1", 1)]);
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &edit, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        drop(tx);
        run(rx, 0);
        forget_review_attempts(&dir);
        assert_eq!(review_final_status(&dir), None, "a saved attempt is forgotten");
        let reloaded = RefCell::new(Baseline::from(selection_dirty_json(&edit, &rots, &attrs)));
        assert_eq!(final_review_flush(&dir, &edit, &rots, &attrs, &reloaded, enqueue_review_data), Ok(false));
        let _ = std::fs::remove_dir_all(&dir);
        begin_review_visit(); // hygiene
    }

    // ── R1 (1 November safety round): a quick return never adopts stale review data ──
    fn r1_shot(name: &str) -> Shot {
        Shot { id: 0, name: name.into(), jpg: Some(PathBuf::from(format!("{name}.jpg"))), raw: None,
            has_jpg: true, has_raw: false, kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
    }
    /// What `apply_scan` makes the load's baseline (folder_opening.rs; a census there pins the wiring).
    fn r1_baseline(map: &BTreeMap<String, Sel>, attrs: &FolderAttrs, from_ledger: bool) -> RefCell<Baseline> {
        RefCell::new(if adopted_baseline_stays_dirty(from_ledger, true, false, &Baseline::default()) { Baseline::default() }
            else { selection_dirty_json(map, &BTreeMap::new(), attrs).into() })
    }

    /// A → B → A while A's outgoing save is still queued, through the production pieces: the save
    /// record, the folder-open read, the real `writer_loop` and `write_atomic`, the XMP journal reseed
    /// and the final flush. The file says 1★; A was left at 5★. The reopen reads 5★ (the file is still
    /// 1★); the journal reseeds to the 5★ the sidecars already hold; an OLDER save landing meanwhile
    /// keeps the newer bytes; the queued save then lands between the read and the acceptance, which
    /// releases them; browsing (a new resume position) writes 5★, never 1★.
    /// FALSIFIER: skip the record in `load_selection_through_ledger`, record no bytes in
    /// `enqueue_review_data_via`, or release them on any ticket's success in `review_save_complete`.
    #[test]
    fn a_quick_return_reads_the_queued_save_not_the_older_file() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("r1-queued");
        let (rots, attrs) = (BTreeMap::new(), FolderAttrs::default());
        let (one, three, five) = (stars(&[("IMG_1", 1)]), stars(&[("IMG_1", 3)]), stars(&[("IMG_1", 5)]));
        save_selection(&dir, &one, &rots, &attrs).unwrap(); // the file as A was opened
        forget_review_attempts(&dir);
        let land = |rx: std::sync::mpsc::Receiver<WriteMsg>| writer_loop(rx, write_atomic, |_, _| Ok(()),
            |_, _, _| panic!("no failures in this row"), review_write_target, |_, _, _| {});
        // In A: a 3★ save queued, then leaving A queues 5★. Neither has reached the disk.
        let (older_tx, older_rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &three, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&older_tx), d, data)).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &five, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        drop(older_tx);
        land(older_rx); // the older save lands first: 3★ on disk, and it says nothing about 5★
        assert_eq!(on_disk(&dir), three);
        // Reopen A: the read both loaders share.
        let slot = Mutex::new(None);
        let (map, _rots, loaded_attrs, from_ledger, _load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
        assert_eq!((&map, from_ledger), (&five, true), "the reopen reads the queued 5★, not the file");
        assert!(slot.lock().unwrap().is_none(), "no notice");
        // The XMP journal reseeds from the ratings that land, so it matches the 5★ sidecars.
        let shots = [r1_shot("IMG_1")];
        let (ratings, _marks) = apply_selection(&map, &shots);
        let journal = RefCell::new(HashMap::new());
        reseed_xmp_journal(&shots, &ratings, &journal);
        assert_eq!(journal.borrow().get("IMG_1"), Some(&5));
        assert!(xmp_rating_deltas(&shots, &ratings, &mut journal.borrow_mut()).is_empty(), "no sidecar writes on open");
        // The queued save lands between the read and the acceptance: its own ticket releases the bytes.
        drop(tx);
        land(rx);
        assert_eq!(on_disk(&dir), five);
        assert!(unsaved_review_bytes(&dir).is_none(), "written: released");
        // The acceptance: a fresh visit (begin_review_visit, forget, the dirty baseline).
        begin_review_visit();
        forget_review_attempts(&dir);
        assert_eq!(review_final_status(&dir), None);
        let baseline = r1_baseline(&map, &loaded_attrs, from_ledger);
        let browsed = FolderAttrs { resume_shot: Some("IMG_1".into()), ..loaded_attrs };
        assert_eq!(final_review_flush(&dir, &map, &rots, &browsed, &baseline, enqueue_review_data), Ok(true));
        assert_eq!(on_disk(&dir), five, "browsing the reopened folder keeps 5★");
        let _ = std::fs::remove_dir_all(&dir);
        begin_review_visit(); // hygiene
    }

    /// The failed-write variant: leaving A queues 5★ and the writer fails both tries (the file stays
    /// 1★, the user saw one "not saved" notice). Today the bytes died with the message. Now they stay
    /// on the save record, the reopen reads them, the fresh open keeps the attempt, the backstop's
    /// question (the dirty baseline) says write, and the write lands 5★ and releases them.
    /// FALSIFIER: release the bytes on a failure in `review_save_complete`, let
    /// `forget_review_attempts` drop unsaved bytes, or make `adopted_baseline_stays_dirty` false.
    #[test]
    fn a_failed_save_survives_leaving_and_reopening_the_folder() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("r1-failed");
        let (rots, attrs) = (BTreeMap::new(), FolderAttrs::default());
        let (one, five) = (stars(&[("IMG_1", 1)]), stars(&[("IMG_1", 5)]));
        save_selection(&dir, &one, &rots, &attrs).unwrap();
        forget_review_attempts(&dir);
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &five, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        begin_review_visit(); // the swap to B
        drop(tx);
        let mut failures = 0;
        writer_loop(rx, |_, _| Err(denied()), |_, _| Ok(()), |_, _, _| failures += 1, review_write_target, |_, _, _| {});
        assert_eq!((failures, on_disk(&dir)), (1, one.clone()), "one notice; the file is still 1★");
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Failed));
        // Back to A.
        let slot = Mutex::new(None);
        let (map, _rots, loaded_attrs, from_ledger, _load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
        assert_eq!((&map, from_ledger), (&five, true), "the failed save's 5★, not the file's 1★");
        begin_review_visit();
        forget_review_attempts(&dir);
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Failed), "kept while its bytes are unsaved");
        let baseline = r1_baseline(&map, &loaded_attrs, from_ledger);
        // The tick's backstop question (a fresh visit has no retry of its own).
        let j = selection_dirty_json(&map, &rots, &loaded_attrs);
        assert!(*baseline.borrow() != j || review_save_needs_retry(&dir, true), "the backstop writes it again");
        assert_eq!(final_review_flush(&dir, &map, &rots, &loaded_attrs, &baseline, enqueue_review_data), Ok(true));
        assert_eq!(on_disk(&dir), five);
        assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Saved));
        assert!(unsaved_review_bytes(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
        begin_review_visit(); // hygiene
    }

    /// CS-53 (fix 8a): a save fails while the folder is on screen (the file is locked), then a
    /// same-folder rescan (a sort pick, a delete, a move, an undo) runs: `flush_old`'s final flush
    /// retries once and fails again, the swap starts a new visit (clearing the visit's record), and
    /// the landing's baseline matches the map it read. The tick's backstop must still retry, and stop
    /// once the write lands. FALSIFIER: drop the `review_final_status` term of `review_save_needs_retry`.
    #[test]
    fn a_failed_save_is_still_retried_after_a_same_folder_rescan() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("cs53-rescan");
        let (rots, attrs) = (BTreeMap::new(), FolderAttrs::default());
        let (one, five) = (stars(&[("IMG_1", 1)]), stars(&[("IMG_1", 5)]));
        save_selection(&dir, &one, &rots, &attrs).unwrap(); // the file as the folder was opened
        forget_review_attempts(&dir);
        begin_review_visit();
        let fail_all = |rx: std::sync::mpsc::Receiver<WriteMsg>| writer_loop(rx, |_, _| Err(denied()),
            |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
        // The tick saves 5★ and advances its baseline; the writer fails both tries.
        let baseline = RefCell::new(Baseline::default());
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &five, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        *baseline.borrow_mut() = selection_dirty_json(&five, &rots, &attrs).into();
        drop(tx);
        fail_all(rx);
        assert!(review_save_needs_retry(&dir, true), "the visit that saw the failure retries");
        // A sort pick: `flush_old` retries once (queued), then the swap starts a new visit.
        let (tx, rx) = std::sync::mpsc::channel();
        let via = |d: &Path, data: Vec<u8>| enqueue_review_data_via(Some(&tx), d, data);
        assert_eq!(final_review_flush(&dir, &five, &rots, &attrs, &baseline, via), Ok(true), "unsure: one more attempt");
        begin_review_visit();
        assert_eq!(review_save_status(&dir), None, "the new visit has no record of its own");
        // The rescan reads the queued bytes; a same-folder landing with a baseline keeps it clean.
        let slot = Mutex::new(None);
        let (map, _rots, loaded_attrs, from_ledger, _load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
        assert_eq!((&map, from_ledger), (&five, true));
        assert!(!adopted_baseline_stays_dirty(from_ledger, true, true, &baseline.borrow()));
        *baseline.borrow_mut() = selection_dirty_json(&map, &rots, &loaded_attrs).into();
        drop(tx);
        fail_all(rx); // the retry fails too
        assert_eq!(on_disk(&dir), one, "the file is still 1★");
        // The tick's backstop question, with nothing changed since the rescan.
        let j = selection_dirty_json(&map, &rots, &loaded_attrs);
        assert_eq!(*baseline.borrow(), j);
        assert!(review_save_needs_retry(&dir, true), "the 15-second retry goes on after the rescan");
        assert!(!review_save_needs_retry(&dir, false), "an empty view still never retries");
        // The lock clears: the tick's retry writes 5★, and the retries stop.
        save_selection_via(&dir, &map, &rots, &loaded_attrs, enqueue_review_data).unwrap();
        assert_eq!(on_disk(&dir), five);
        assert!(!review_save_needs_retry(&dir, true), "written: no more retries");
        let _ = std::fs::remove_dir_all(&dir);
        begin_review_visit(); // hygiene
    }

    // ── Safety round review R1 (1 November): clearing the last mark supersedes an unsaved save ──
    /// The photos and rotations of `dir`'s review file.
    fn rv1_on_disk(dir: &Path) -> (BTreeMap<String, Sel>, BTreeMap<String, u8>) {
        let file: SelectionFile = serde_json::from_slice(&std::fs::read(review_write_target(dir)).unwrap()).unwrap();
        (file.photos, file.rotations)
    }

    /// A folder with NO review file on media that refuses writes: the first mark (a star, or a manual
    /// turn) fails to save, so its bytes stay on the save record. Clearing it must queue the empty
    /// state over them, or leaving and reopening the folder reads the cleared mark back. An untouched
    /// folder (no save record) still queues nothing and gets no file, attrs or not (owner rule).
    /// FALSIFIER: drop `review_save_unsettled` from `save_selection_via`'s clean-folder skip.
    #[test]
    fn clearing_the_last_mark_after_a_failed_first_save_stays_cleared() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let none = (BTreeMap::new(), BTreeMap::new());
        let attrs = FolderAttrs { sort: Some("rating.desc".into()), resume_shot: Some("IMG_1".into()), panel_min: None };
        let untouched = |_: &Path, _: Vec<u8>| -> std::io::Result<()> { panic!("an untouched folder queued a save") };
        let rotated: BTreeMap<String, u8> = [("IMG_1".to_string(), 1u8)].into();
        for (what, map, rots) in [("a star", stars(&[("IMG_1", 1)]), BTreeMap::new()), ("a turn", BTreeMap::new(), rotated)] {
            let dir = b1_dir("rv1-failed");
            begin_review_visit();
            // Untouched: nothing queued, no file, attrs or not.
            assert_eq!(save_selection_via(&dir, &none.0, &none.1, &attrs, untouched), Ok(0), "{what}");
            assert!(!review_data_exists(&dir) && review_final_status(&dir).is_none(), "{what}: an untouched folder stays clean");
            // The first mark: queued, and the writer fails both tries.
            let (tx, rx) = std::sync::mpsc::channel();
            save_selection_via(&dir, &map, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
            drop(tx);
            writer_loop(rx, |_, _| Err(denied()), |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
            assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Failed), "{what}");
            assert!(unsaved_review_bytes(&dir).is_some() && !review_data_exists(&dir), "{what}: kept in memory only");
            // Clear it: the empty state is queued as the newest save.
            let (tx, rx) = std::sync::mpsc::channel();
            let mut queued = 0;
            save_selection_via(&dir, &none.0, &none.1, &attrs, |d, data| {
                queued += 1;
                enqueue_review_data_via(Some(&tx), d, data)
            }).unwrap();
            assert_eq!((queued, review_final_status(&dir)), (1, Some(ReviewSaveStatus::Pending)), "{what}: the clear is queued");
            // Leave and reopen the folder (its save still queued): nothing comes back.
            begin_review_visit();
            let slot = Mutex::new(None);
            let (map2, rots2, _attrs, _from_ledger, _load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
            assert_eq!((&map2, &rots2), (&none.0, &none.1), "{what}: the cleared mark stays cleared on reopening");
            // The media is writable again: the empty state lands and releases the bytes.
            drop(tx);
            writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("no failure here"), review_write_target, |_, _, _| {});
            assert_eq!(rv1_on_disk(&dir), none, "{what}: the file holds the empty state");
            assert_eq!(review_final_status(&dir), Some(ReviewSaveStatus::Saved), "{what}");
            assert!(unsaved_review_bytes(&dir).is_none(), "{what}: released");
            let _ = std::fs::remove_dir_all(&dir);
        }
        begin_review_visit(); // hygiene
    }

    /// The still-queued variant (a slow disk; older than this round): the first star's save is queued
    /// and has not landed when the star is cleared. The clear queues behind it, so the old write can't
    /// be the last word: a reopen before either lands reads no star, and the disk ends empty.
    /// FALSIFIER: as above.
    #[test]
    fn clearing_the_last_mark_while_its_first_save_is_queued_stays_cleared() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("rv1-queued");
        let (empty, rots, attrs) = (BTreeMap::new(), BTreeMap::new(), FolderAttrs::default());
        begin_review_visit();
        let (tx, rx) = std::sync::mpsc::channel();
        let via = |d: &Path, data: Vec<u8>| enqueue_review_data_via(Some(&tx), d, data);
        save_selection_via(&dir, &stars(&[("IMG_1", 1)]), &rots, &attrs, via).unwrap();
        save_selection_via(&dir, &empty, &rots, &attrs, via).unwrap(); // cleared before the first save lands
        let slot = Mutex::new(None);
        let (map, _rots, _attrs, _from_ledger, _load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
        assert!(map.is_empty(), "a reopen before either save lands reads no star");
        drop(tx);
        writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("no failure here"), review_write_target, |_, _, _| {});
        assert_eq!(rv1_on_disk(&dir), (empty, rots), "the old star's write landed first; the clear lands last");
        assert!(unsaved_review_bytes(&dir).is_none(), "released");
        let _ = std::fs::remove_dir_all(&dir);
        begin_review_visit(); // hygiene
    }

    /// Which landings start dirty. FALSIFIER: drop any term of `adopted_baseline_stays_dirty`.
    #[test]
    fn only_an_adopted_landing_with_photos_starts_its_baseline_dirty() {
        let clean = "{\"photos\":{}}";
        for (from_ledger, has_photos, same_folder, baseline, dirty, why) in [
            (true, true, false, clean, true, "a fresh visit read unsaved bytes"),
            (false, true, false, clean, false, "a fresh visit read the file"),
            (true, false, false, clean, false, "an empty landing: cur_dir is still the previous folder"),
            (true, true, true, clean, false, "a same-folder rescan carries live state, just flushed"),
            (true, true, true, "", true, "a photo-first open's later batch keeps the first batch's dirt"),
            (false, true, true, "", false, "nothing read from the record"),
        ] {
            assert_eq!(adopted_baseline_stays_dirty(from_ledger, has_photos, same_folder, &baseline.into()), dirty, "{why}");
        }
    }

    /// A journal folder opened with MRU memory to migrate (or a rescan keeping live attrs not yet on
    /// disk): the load's baseline is the file's attrs, so the merged attrs read as changed and the
    /// final flush writes them. Falsifier: baseline the load from the merged attrs (`apply_scan`'s
    /// `disk_attrs`; a census in main.rs pins it).
    #[test]
    fn the_load_baseline_excludes_unsaved_folder_attrs() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("attrs");
        let (map, rots, disk) = (stars(&[("IMG_1", 3)]), BTreeMap::new(), FolderAttrs::default());
        save_selection(&dir, &map, &rots, &disk).unwrap();
        forget_review_attempts(&dir);
        let merged = FolderAttrs { sort: Some("rating.desc".into()), resume_shot: Some("IMG_1".into()), panel_min: None };
        let baseline = RefCell::new(Baseline::from(selection_dirty_json(&map, &rots, &disk)));
        assert_eq!(final_review_flush(&dir, &map, &rots, &merged, &baseline, enqueue_review_data), Ok(true));
        let file: SelectionFile = serde_json::from_slice(&std::fs::read(review_write_target(&dir)).unwrap()).unwrap();
        assert_eq!((file.sort.as_deref(), file.resume_shot.as_deref()), (Some("rating.desc"), Some("IMG_1")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Both inline fallbacks (the writer never started; the writer gone) and the early returns
    /// record their outcome, and a later success clears it. An isolated attempt record.
    /// Falsifier: `let _ = write_atomic(…)` in `enqueue_settings`'s fallback, or drop a `fail_now`
    /// from one of `save_settings_with`'s early returns.
    #[test]
    fn settings_save_failures_are_recorded_and_recover() {
        let saves: &'static SettingsSaves = Box::leak(Box::new(SettingsSaves::new()));
        let (s, memo, root) = (Settings::default(), no_memo(), b1_dir("settings-inline"));
        let blocked = root.join("blocked");
        std::fs::create_dir_all(blocked.join("settings.json")).unwrap(); // a folder where the file must go
        assert_eq!(saves.status(), None, "nothing attempted yet");
        save_settings_with(saves, None, Some(&blocked), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Failed), "no writer");
        save_settings_with(saves, None, Some(&root), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Saved));
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx); // the writer is gone
        save_settings_with(saves, Some(&tx), Some(&blocked), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Failed), "writer gone");
        save_settings_with(saves, Some(&tx), Some(&root), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Saved));
        save_settings_with(saves, None, None, &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Failed), "no config folder");
        save_settings_with(saves, None, Some(&root), &s, &memo);
        save_settings_with(saves, None, Some(&root.join("settings.json").join("sub")), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Failed), "a config folder that can't be made");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Through `writer_loop`: an older queued save lands after a newer one failed before reaching the
    /// writer. Falsifier: drop the ticket check from `SettingsSaves::complete`.
    #[test]
    fn an_older_settings_completion_never_clears_a_newer_failure() {
        let saves: &'static SettingsSaves = Box::leak(Box::new(SettingsSaves::new()));
        let (s, memo, root) = (Settings::default(), no_memo(), b1_dir("settings-order"));
        let (tx, rx) = std::sync::mpsc::channel();
        save_settings_with(saves, Some(&tx), Some(&root), &s, &memo);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Pending), "queued");
        save_settings_with(saves, Some(&tx), None, &s, &memo); // the next one fails before the writer
        drop(tx);
        writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| {}, |d| d.to_path_buf(), |_, _, _| {});
        assert!(root.join("settings.json").is_file(), "the older save landed");
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Failed), "the newer failure stands");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The queued-failure case for settings, through `writer_loop`: a periodic save still queued when
    /// the shutdown's save runs with nothing changed; the first write fails both tries and the final
    /// attempt lands. Falsifier: ignore the status in `settings_final_save_needed`.
    #[test]
    fn a_pending_settings_write_keeps_its_final_attempt() {
        let saves: &'static SettingsSaves = Box::leak(Box::new(SettingsSaves::new()));
        let (s, memo, root) = (Settings::default(), no_memo(), b1_dir("settings-pending"));
        let baseline = serde_json::to_string_pretty(&s).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        save_settings_with(saves, Some(&tx), Some(&root), &s, &memo); // the periodic save, queued
        assert!(settings_final_save_needed(&baseline, &s, saves.status()), "pending: one more attempt");
        save_settings_with(saves, Some(&tx), Some(&root), &s, &memo); // the shutdown's
        drop(tx);
        let mut tries = 0;
        writer_loop(rx, |p, d| { tries += 1; if tries <= 2 { Err(denied()) } else { write_atomic(p, d) } },
            |_, _| Ok(()), |_, _, _| {}, |d| d.to_path_buf(), |_, _, _| {});
        assert_eq!(tries, 3);
        assert_eq!(saves.status(), Some(ReviewSaveStatus::Saved));
        assert!(root.join("settings.json").is_file());
        assert!(!settings_final_save_needed(&baseline, &s, saves.status()), "saved and unchanged: skip");
        let _ = std::fs::remove_dir_all(&root);
    }
    // ── R6 (1 November safety round): a review file that exists but can't be read is never replaced ──
    // The owner-approved warnings, word for word.
    const R6_READ: &str = "Couldn't read this folder's review data — it may be only in the cloud while you're offline, open in another program, or blocked by folder permissions. It's left untouched, and changes made here won't be saved. Reopen the folder to try again.";
    const R6_DAMAGED: &str = "This folder's review data looks damaged, and Falcon couldn't set it aside — another program may have it open. It's left untouched, and changes made here won't be saved. Reopen the folder to try again.";
    const R6_LARGE: &str = "This folder's review data is too large to read (over 16 MB), which usually means it's damaged. It's left untouched, and changes made here won't be saved. To start fresh, move falcon_review_data.json out of the folder.";

    /// Another program holding the review file while it is opened. `readable`: it still lets others
    /// read it, but not rename it (so setting it aside fails); otherwise it can't be read at all.
    #[cfg(windows)]
    fn r6_hold(file: &Path, readable: bool) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1) allows reads but no rename; no sharing (0) refuses reads too.
        std::fs::OpenOptions::new().read(true).share_mode(if readable { 1 } else { 0 }).open(file).unwrap()
    }
    /// The same two holds elsewhere: a folder that refuses renames, or a file with no read permission.
    #[cfg(unix)]
    struct R6Hold(PathBuf, u32);
    #[cfg(unix)]
    impl Drop for R6Hold {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
        }
    }
    #[cfg(unix)]
    fn r6_hold(file: &Path, readable: bool) -> R6Hold {
        use std::os::unix::fs::PermissionsExt;
        let (target, held, restore) =
            if readable { (file.parent().unwrap().to_path_buf(), 0o555, 0o755) } else { (file.to_path_buf(), 0o000, 0o644) };
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(held)).unwrap();
        R6Hold(target, restore)
    }

    /// The open finds a review file it can't use: locked, damaged while another program holds it (in
    /// text or not UTF-8), or over the cap. The hold clears before the visit's first save, the moment
    /// 1.1.0 replaced the file with the visit's state. Through the production pieces: the read both
    /// loaders share, the landing's mark and warning, and every save route (the choke point asked
    /// three times as the backstop would, the tick's `save_selection`, the switch/quit
    /// `final_review_flush`). The file stays byte for byte, nothing is queued or kept for a later
    /// open to adopt (no forced rewrite), and the warning is the approved sentence for the cause.
    /// Reopening once the cause is gone reads it again (or starts fresh), clears the mark, and saves.
    /// FALSIFIER: ignore the mark in `save_selection_via`; read a read error, an over-cap file or an
    /// unpreserved damaged one as absent; send text that isn't UTF-8 to the absent arm; never set or
    /// never clear the mark in `note_review_load`.
    #[test]
    fn a_review_file_that_cant_be_read_is_never_replaced() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let three = br#"{"photos":{"IMG_1":{"rating":3}}}"#;
        for case in ["locked", "damaged, held", "not UTF-8, held", "over the cap"] {
            let dir = b1_dir("r6-unread");
            let file = dir.join(SELECTION_FILE);
            match case {
                "damaged, held" => std::fs::write(&file, b"{ \"photos\": { \"IMG_1\": ").unwrap(),
                "not UTF-8, held" => std::fs::write(&file, b"{\"photos\":{\"IMG_1\":{\"rating\":3}}}\xff").unwrap(),
                _ => std::fs::write(&file, three).unwrap(),
            }
            if case == "over the cap" {
                std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(SELECTION_MAX_BYTES + 1).unwrap();
            }
            let original = std::fs::read(&file).unwrap();
            let (why, warning) = match case {
                "locked" => (ReviewUnreadable::ReadError, R6_READ),
                "over the cap" => (ReviewUnreadable::TooLarge, R6_LARGE),
                _ => (ReviewUnreadable::Damaged, R6_DAMAGED),
            };
            // The open, with the file held as the case says.
            let slot = Mutex::new(None);
            let hold = (case != "over the cap").then(|| r6_hold(&file, case != "locked"));
            let (map, rots, attrs, from_ledger, load) = load_selection_through_ledger(review_data_state(&dir), &dir, &slot);
            drop(hold);
            assert_eq!((map.len(), rots.len(), from_ledger, load), (0, 0, false, ReviewLoad::Unresolved(why)), "{case}");
            assert!(slot.lock().unwrap().is_none(), "{case}: no red 'starting fresh' line");
            assert!(!adopted_baseline_stays_dirty(from_ledger, true, false, &Baseline::default()), "{case}: no forced rewrite");
            // The landing marks the folder and gives the amber warning for the cause.
            assert_eq!(note_review_load(&dir, load).as_deref(), Some(warning), "{case}");
            assert!(review_data_unresolved(&dir), "{case}");
            // The visit: a star and a resume position. Every save route refuses; nothing is queued.
            let edit = stars(&[("IMG_1", 5)]);
            let browsed = FolderAttrs { resume_shot: Some("IMG_1".into()), ..attrs };
            let baseline = RefCell::new(Baseline::from(selection_dirty_json(&map, &rots, &FolderAttrs::default())));
            let mut queued = 0;
            for _ in 0..3 {
                let refused = save_selection_via(&dir, &edit, &rots, &browsed, |_, _| { queued += 1; Ok(()) });
                assert_eq!(refused, Err(ReviewSaveError::Unreadable), "{case}: the backstop's save");
            }
            assert_eq!(save_selection(&dir, &edit, &rots, &browsed), Err(ReviewSaveError::Unreadable), "{case}: the tick's save");
            let last = final_review_flush(&dir, &edit, &rots, &browsed, &baseline, |_, _| { queued += 1; Ok(()) });
            assert_eq!(last, Err(ReviewSaveError::Unreadable), "{case}: the folder switch and quit");
            assert_eq!(queued, 0, "{case}: nothing reaches the writer");
            assert!(unsaved_review_bytes(&dir).is_none() && review_final_status(&dir).is_none(), "{case}: nothing to adopt later");
            assert!(std::fs::read(&file).unwrap() == original, "{case}: the file is untouched");
            // Reopen once the cause is gone (the oversized file moved out of the folder).
            if case == "over the cap" {
                std::fs::rename(&file, dir.join("moved-out.json")).unwrap();
            }
            let (reread, _, _, _, again) = load_selection_through_ledger(review_data_state(&dir), &dir, &Mutex::new(None));
            let expect = if case == "locked" { (ReviewLoad::Loaded, stars(&[("IMG_1", 3)])) } else { (ReviewLoad::Absent, BTreeMap::new()) };
            assert_eq!((again, reread), expect, "{case}: reopened");
            assert_eq!(note_review_load(&dir, again), None, "{case}: no warning");
            assert!(!review_data_unresolved(&dir), "{case}: the mark is cleared");
            save_selection(&dir, &edit, &rots, &browsed).expect("saves again once the file reads");
            assert_eq!(on_disk(&dir), edit, "{case}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A review file that isn't UTF-8 (disk or sync damage, a hand edit saved as UTF-16) is a damaged
    /// file: set aside as `.corrupt` with the red "kept as" line, and the folder starts fresh. 1.1.0
    /// read it as missing, with no copy and no message, and the next save replaced it.
    /// FALSIFIER: send text that isn't UTF-8 to the absent arm.
    #[test]
    fn review_data_that_isnt_utf8_is_set_aside_like_any_damaged_file() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("r6-utf8");
        let file = dir.join(SELECTION_FILE);
        let bytes = b"\xff\xfe{\x00\"\x00p\x00";
        std::fs::write(&file, bytes).unwrap();
        let slot = Mutex::new(None);
        let (map, _rots, _attrs, load) = load_selection(review_data_state(&dir), &dir, &slot);
        assert_eq!((map.len(), load), (0, ReviewLoad::Absent), "set aside: a clean start");
        assert!(!file.exists(), "moved aside, so nothing can overwrite it");
        assert_eq!(std::fs::read(dir.join(format!("{SELECTION_FILE}.corrupt"))).unwrap(), bytes, "kept for recovery");
        let (msg, severity, _, _) = slot.lock().unwrap().take().expect("the red line");
        assert_eq!((msg.as_str(), severity), ("Review data was unreadable — kept as falcon_review_data.json.corrupt and starting fresh", OpSeverity::Error));
        assert_eq!(note_review_load(&dir, load), None, "no amber warning, no mark");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fix 2's rule still holds over a file that can't be read: this process's unsaved save for the
    /// folder wins without the file being touched, so the open is `Loaded` (from the ledger), no mark
    /// is set, and the queued save lands as fix 2 designed.
    /// FALSIFIER: skip the save record in `load_selection_through_ledger`.
    #[test]
    fn unsaved_bytes_still_win_over_a_review_file_that_cant_be_read() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = b1_dir("r6-ledger");
        let (rots, attrs, five) = (BTreeMap::new(), FolderAttrs::default(), stars(&[("IMG_1", 5)]));
        let file = dir.join(SELECTION_FILE);
        std::fs::write(&file, br#"{"photos":{"IMG_1":{"rating":3}}}"#).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        save_selection_via(&dir, &five, &rots, &attrs, |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(SELECTION_MAX_BYTES + 1).unwrap();
        let (map, _rots, _attrs, from_ledger, load) = load_selection_through_ledger(review_data_state(&dir), &dir, &Mutex::new(None));
        assert_eq!((&map, from_ledger, load), (&five, true, ReviewLoad::Loaded), "the queued 5★, not the oversized file");
        assert_eq!(note_review_load(&dir, load), None);
        assert!(!review_data_unresolved(&dir), "no mark: the visit saves");
        drop(tx);
        writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("no failures in this row"), review_write_target, |_, _, _| {});
        assert_eq!(on_disk(&dir), five);
        assert!(unsaved_review_bytes(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The mark is per folder: one folder's unreadable file never stops another folder's saves. Each
    /// cause has its own approved sentence; a refused save is logged once per mark; a read that
    /// isn't `Unresolved` clears it.
    /// FALSIFIER: never set or never clear the mark; log every refusal.
    #[test]
    fn the_unreadable_mark_is_per_folder_and_the_next_read_clears_it() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (a, b) = (b1_dir("r6-mark-a"), b1_dir("r6-mark-b"));
        for (why, sentence) in [(ReviewUnreadable::ReadError, R6_READ), (ReviewUnreadable::Damaged, R6_DAMAGED),
            (ReviewUnreadable::TooLarge, R6_LARGE)] {
            assert_eq!(note_review_load(&a, ReviewLoad::Unresolved(why)).as_deref(), Some(sentence));
            assert_eq!((review_save_refused(&a), review_save_refused(&a)), (Some(true), Some(false)), "{why:?}: logged once");
            assert_eq!(review_save_refused(&b), None, "{why:?}: the other folder saves");
        }
        assert!(review_data_unresolved(&a) && !review_data_unresolved(&b));
        assert_eq!(save_selection(&b, &stars(&[("IMG_1", 2)]), &BTreeMap::new(), &FolderAttrs::default()), Ok(1));
        for clean in [ReviewLoad::Absent, ReviewLoad::Loaded] {
            note_review_load(&a, ReviewLoad::Unresolved(ReviewUnreadable::ReadError));
            assert_eq!(note_review_load(&a, clean), None);
            assert!(!review_data_unresolved(&a) && review_save_refused(&a).is_none(), "{clean:?} clears the mark");
        }
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    /// Safety round review R2 (1 November, owner: grey it out): Apply rotations waits exactly while
    /// the folder it acts on is marked unreadable, through the real reads and `note_review_load`. The
    /// folder is named as `apply_scan` names it: the mark under `PathBuf::from(dir.display().to_string())`,
    /// Apply's `cur_dir` as `dir.display().to_string()`. A review file holding one pending turn is
    /// locked at the open, then released with the mark kept (Apply still waits: the old turn is still
    /// unseen); a folder with no file, one that reads, and one served from this window's unsaved save
    /// over a file it can't read never wait; the reopen that reads brings the old turn back and ends
    /// the wait. The handlers and the button ask this one function (census in `main.rs`, rig row in
    /// `tipgeom_export_dialogs_tests.rs`).
    /// FALSIFIER: never wait; ask another folder than Apply's; never clear the mark.
    #[test]
    fn apply_rotations_waits_exactly_while_the_review_file_cant_be_read() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let land = |dir: &Path| {
            let load = load_selection_through_ledger(review_data_state(dir), dir, &Mutex::new(None));
            note_review_load(&PathBuf::from(dir.display().to_string()), load.4);
            load
        };
        let shown = b1_dir("rv2-apply");
        let cur_dir = shown.display().to_string();
        let file = shown.join(SELECTION_FILE);
        std::fs::write(&file, br#"{"photos":{},"rotations":{"IMG_1.jpg":1}}"#).unwrap();
        assert!(!apply_rotations_waits(""), "no folder open: nothing waits");
        assert!(!apply_rotations_waits(&cur_dir), "never opened: not marked");
        // The open, with another program holding the file: no turn is loaded, the folder is marked.
        let hold = r6_hold(&file, false);
        let (_, rots, _, _, load) = land(&shown);
        drop(hold);
        assert_eq!((rots.len(), load), (0, ReviewLoad::Unresolved(ReviewUnreadable::ReadError)));
        assert!(apply_rotations_waits(&cur_dir), "marked: Apply waits");
        assert!(apply_rotations_waits(&cur_dir), "the lock is gone but the mark stays until a reopen reads");
        // Folders that aren't marked never wait, and never end another folder's wait.
        let absent = b1_dir("rv2-absent");
        assert_eq!(land(&absent).4, ReviewLoad::Absent);
        let loaded = b1_dir("rv2-loaded");
        std::fs::write(loaded.join(SELECTION_FILE), br#"{"photos":{},"rotations":{"IMG_2.jpg":3}}"#).unwrap();
        assert_eq!(land(&loaded).4, ReviewLoad::Loaded);
        let ledger = b1_dir("rv2-ledger");
        let ledger_file = ledger.join(SELECTION_FILE);
        std::fs::write(&ledger_file, br#"{"photos":{}}"#).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let turned = BTreeMap::from([("IMG_3.jpg".to_string(), 1u8)]);
        save_selection_via(&ledger, &BTreeMap::new(), &turned, &FolderAttrs::default(),
            |d, data| enqueue_review_data_via(Some(&tx), d, data)).unwrap();
        std::fs::OpenOptions::new().write(true).open(&ledger_file).unwrap().set_len(SELECTION_MAX_BYTES + 1).unwrap();
        let (_, rots, _, from_ledger, load) = land(&ledger);
        assert_eq!((rots, from_ledger, load), (turned, true, ReviewLoad::Loaded), "this window's unsaved save, not the file");
        for other in [&absent, &loaded, &ledger] {
            assert!(!apply_rotations_waits(&other.display().to_string()), "{other:?}: not marked, Apply works");
        }
        assert!(apply_rotations_waits(&cur_dir), "the marked folder still waits");
        // The reopen reads: the old turn comes back, and Apply works again.
        let (_, rots, _, _, load) = land(&shown);
        assert_eq!((rots, load), (BTreeMap::from([("IMG_1.jpg".to_string(), 1u8)]), ReviewLoad::Loaded));
        assert!(!apply_rotations_waits(&cur_dir), "the reopen that reads ends the wait");
        drop(tx);
        writer_loop(rx, write_atomic, |_, _| Ok(()), |_, _, _| panic!("no failures in this row"), review_write_target, |_, _, _| {});
        for dir in [&shown, &absent, &loaded, &ledger] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    // ── The one shared save and each caller's own gate (the Library's foundation, step 9) ──
    //    Every row below goes through the production `save_row`, the production `photo_marks::ReviewFlushClock`,
    //    the real `save_selection_via`, and the real `writer_loop` with `write_atomic`.

    /// Who asks for the save.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Ask {
        Tick,
        Leaving,
        Quitting,
        ApplyFinished,
        Rescue,
    }

    /// The open folder as the app holds it for a save, without a window: a real row of a real
    /// table, its list with stars and marks, the tick's clock and what the tick keeps beside it.
    struct SaveRig {
        dir: PathBuf,
        row: Rc<crate::folder_table::FolderRow>,
        shots: Vec<Shot>,
        ratings: RefCell<Vec<i32>>,
        marks: RefCell<Vec<u8>>,
        sel_gen: Cell<u64>,
        last_sel_gen: Cell<u64>,
        quiesce_ctr: Cell<u32>,
        last_flush_gen: Cell<u64>,
        flush_backstop: Cell<u32>,
        save_ctr: Cell<u32>,
        lrus: [RefCell<Vec<(String, String)>>; 3],
        warned: RefCell<std::collections::HashSet<(u64, String)>>,
        notices: RefCell<Vec<crate::tick::NotifEntry>>,
        /// How many saves reached the writer's queue.
        queued: Cell<usize>,
        tx: RefCell<Option<std::sync::mpsc::Sender<WriteMsg>>>,
        rx: RefCell<Option<std::sync::mpsc::Receiver<WriteMsg>>>,
        /// A session for another folder, alive beside this open one (`WITH_A_SESSION_BESIDE`).
        beside: Option<Beside>,
    }

    thread_local! {
        /// While set, every rig opens with a session for another folder alive beside its open
        /// folder, in the rig's own table and writer queue, and that session is edited and saved
        /// around every save of the open folder. How often one has acted on this thread.
        static WITH_A_SESSION_BESIDE: Cell<bool> = const { Cell::new(false) };
        static BESIDE_ACTED: Cell<usize> = const { Cell::new(0) };
    }

    /// A folder that is not the open one, with its session, a list of its own that holds a photo
    /// of the open folder's first file name, and the store and the commands over that list.
    struct Beside {
        dir: PathBuf,
        session: crate::review_session::FolderSession,
        list: Vec<Shot>,
        store: Rc<crate::review_store::ReviewStore>,
        commands: crate::review_store::ReviewCommands,
        stars: Cell<i32>,
    }

    impl Beside {
        /// The folder has no review file yet, so its first edit goes through today's door.
        fn start(table: &Rc<crate::folder_table::FolderTable>) -> Beside {
            let dir = b1_dir("beside");
            let session = crate::review_session::FolderSession::begin(table, &dir.display().to_string(), crate::review_peek::review_peek(&dir)).expect("a folder beside the open one");
            let list = vec![Shot { jpg: Some(dir.join("IMG_1.jpg")), ..r1_shot("IMG_1") }];
            let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
            store.install(Arc::new(crate::identity::ShotIndex::first(1).owned_each(vec![session.folder()])), vec![0], vec![0]);
            let commands = crate::review_store::ReviewCommands::new(store.clone(), Default::default(), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
            Beside { dir, session, list, store, commands, stars: Cell::new(0) }
        }

        /// A person changes the stars of the folder's photo, and the session saves it into `tx`.
        fn edit_and_save(&self, tx: Option<&std::sync::mpsc::Sender<WriteMsg>>) {
            let said = self.session.before_edit(&self.list, &self.store);
            self.stars.set(self.stars.get() % 5 + 1);
            self.commands.set_rating(self.store.id_at(0).expect("its photo"), self.stars.get());
            let (saved, said_at_save) = self.session.save(&self.list, &self.store, false, |d, data| enqueue_review_data_via(tx, d, data));
            assert!(saved == RowSaved::Written && said.is_empty() && said_at_save.is_empty(), "the session's own edit is saved, and its door has nothing to say");
            BESIDE_ACTED.with(|n| n.set(n.get() + 1));
        }
    }

    impl SaveRig {
        /// With a session alive beside: it is edited and saved now, and nothing the open folder's
        /// saves read has moved: its save status in this visit and in any, the guard, the visit
        /// itself, and its own row.
        fn beside_acts(&self) {
            let Some(beside) = &self.beside else { return };
            let open_folder = || (
                review_save_status(&self.dir), review_final_status(&self.dir), review_data_unresolved(&self.dir), review_visit(),
                self.row.baseline.borrow().clone(), self.row.leftovers.borrow().clone(), self.row.attrs.borrow().clone(),
                self.row.touched.get(), self.row.had_file.get(), self.row.review_load.get(),
            );
            let before = open_folder();
            beside.edit_and_save(self.tx.borrow().as_ref());
            assert!(before == open_folder(), "a session beside moved what the open folder's saves read");
        }

        /// A folder of `names`, opened; `on_disk` is the review state its file holds (`None`: it
        /// has no review file). As after a landing whose saves have settled: the baseline is what
        /// was loaded, and no attempt is remembered.
        fn open(tag: &str, names: &[&str], on_disk: Option<&[(&str, u8)]>) -> Self {
            let dir = b1_dir(tag);
            forget_review_attempts(&dir);
            let table = Rc::new(crate::folder_table::FolderTable::new());
            let row = table.land_open(&dir.display().to_string(), false);
            let mut ratings = vec![0; names.len()];
            if let Some(saved) = on_disk {
                let map = stars(saved);
                save_selection(&dir, &map, &BTreeMap::new(), &FolderAttrs::default()).expect("the file as the folder was opened");
                forget_review_attempts(&dir);
                // As a landing leaves them: a photo of the list has its stars, and the entry of a
                // file that is not in the list waits in the row's leftovers.
                for (name, rating) in saved {
                    match names.iter().position(|n| n == name) {
                        Some(at) => ratings[at] = i32::from(*rating),
                        None => { row.leftovers.borrow_mut().insert(name.to_string(), Sel { rating: *rating, ..Sel::default() }); }
                    }
                }
                row.had_file.set(true);
                *row.baseline.borrow_mut() = selection_dirty_json(&map, &BTreeMap::new(), &FolderAttrs::default()).into();
            } else {
                *row.baseline.borrow_mut() = selection_dirty_json(&BTreeMap::new(), &BTreeMap::new(), &FolderAttrs::default()).into();
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let beside = WITH_A_SESSION_BESIDE.with(|on| on.get()).then(|| Beside::start(&table));
            let rig = SaveRig {
                dir, row, shots: names.iter().map(|n| r1_shot(n)).collect(), marks: RefCell::new(vec![0; names.len()]), ratings: RefCell::new(ratings),
                sel_gen: Cell::new(0), last_sel_gen: Cell::new(0), quiesce_ctr: Cell::new(0), last_flush_gen: Cell::new(0), flush_backstop: Cell::new(0),
                save_ctr: Cell::new(0), lrus: Default::default(), warned: Default::default(), notices: Default::default(), queued: Cell::new(0),
                tx: RefCell::new(Some(tx)), rx: RefCell::new(Some(rx)), beside,
            };
            rig.beside_acts();
            rig
        }

        /// The shared save, asked for by `who`, into the real writer's queue.
        fn save(&self, who: Ask) -> RowSaved {
            self.beside_acts();
            let reason = match who {
                Ask::Tick => SaveReason::Tick(TickSave {
                    viewed_lru: &self.lrus[0], sort_lru: &self.lrus[1], panel_lru: &self.lrus[2],
                    save_warned: &self.warned, notif_pending: &self.notices, now: Instant::now(),
                }),
                Ask::Leaving => SaveReason::Leaving,
                Ask::Quitting => SaveReason::Quitting,
                Ask::ApplyFinished => SaveReason::ApplyFinished,
                Ask::Rescue => SaveReason::Rescue,
            };
            let view = RowView {
                row: &self.row, shots: &self.shots, folders: crate::identity::ListFolders::One(self.row.folder),
                ratings: &self.ratings.borrow(), marks: &self.marks.borrow(), xmp_sync: false,
            };
            let tx = self.tx.borrow();
            save_row(reason, &view, |d, data| {
                self.queued.set(self.queued.get() + 1);
                enqueue_review_data_via(tx.as_ref(), d, data)
            })
        }

        /// One tick of the review half of `settings_quit::step_persistence`, in its order: the quiet point,
        /// then, every 60th tick, the one-second round. What each save that was asked for did.
        fn tick(&self) -> Vec<RowSaved> {
            let clock = crate::photo_marks::ReviewFlushClock {
                sel_gen: &self.sel_gen, last_sel_gen: &self.last_sel_gen, quiesce_ctr: &self.quiesce_ctr,
                last_flush_gen: &self.last_flush_gen, flush_backstop: &self.flush_backstop,
            };
            let mut asked = Vec::new();
            if clock.quiet_point() {
                asked.push(self.save(Ask::Tick));
            }
            self.save_ctr.set(self.save_ctr.get() + 1);
            if self.save_ctr.get() >= 60 {
                self.save_ctr.set(0);
                if clock.round() {
                    asked.push(self.save(Ask::Tick));
                }
            }
            asked
        }

        /// `rounds` whole one-second rounds of ticks: every save that was asked for, with the
        /// round it was asked in (1 = the first).
        fn rounds(&self, rounds: usize) -> Vec<(usize, RowSaved)> {
            (1..=rounds).flat_map(|round| (0..60).flat_map(|_| self.tick()).map(move |did| (round, did)).collect::<Vec<_>>()).collect()
        }

        /// A person's edit: the stars of the photo named, and the bump every edit makes.
        fn star(&self, name: &str, rating: i32) {
            let at = self.shots.iter().position(|s| s.name == name).expect("a photo of the folder");
            self.ratings.borrow_mut()[at] = rating;
            self.sel_gen.set(self.sel_gen.get() + 1);
        }

        /// The writer runs over everything queued so far; its first `failing_tries` tries fail.
        fn writer(&self, failing_tries: usize) {
            let (tx, rx) = std::sync::mpsc::channel();
            drop(self.tx.borrow_mut().replace(tx));
            let queued = self.rx.borrow_mut().replace(rx).expect("a queue");
            let mut tries = 0;
            writer_loop(queued, |p, d| { tries += 1; if tries <= failing_tries { Err(denied()) } else { write_atomic(p, d) } },
                |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
        }

        fn file(&self) -> Option<SelectionFile> {
            std::fs::read(review_write_target(&self.dir)).ok().map(|bytes| serde_json::from_slice(&bytes).expect("a review file"))
        }

        fn close(self) {
            if let Some(beside) = &self.beside {
                let _ = std::fs::remove_dir_all(&beside.dir);
            }
            let _ = std::fs::remove_dir_all(&self.dir);
            begin_review_visit(); // hygiene
        }
    }

    /// A folder that owes nothing is never written, by each caller's own rule: the tick's (at the
    /// quiet point and at the backstop), a folder being left, the quit. A finished Apply and the
    /// rescue always write: that is their rule. And with none of the folder's photos loaded no
    /// reason writes or even looks, except a finished Apply, which asks only for a folder, as it
    /// always has (it runs for a batch of the photos on screen).
    ///
    /// FALSIFIER (run): in `save_row`, give the tick's reason the ungated write (replace
    /// `if same && !failed {` by `if false {`): the tick's two "never writes"
    /// asserts redden. Or send `Leaving` down the `ApplyFinished | Rescue` arm: the leaving assert.
    #[test]
    fn a_folder_that_owes_nothing_is_never_written_by_any_callers_own_rule() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rig = SaveRig::open("owes-nothing", &["IMG_1", "IMG_2"], Some(&[("IMG_1", 3)]));
        let stamp = std::fs::metadata(review_write_target(&rig.dir)).unwrap().modified().unwrap();
        // The tick: an edit that changes nothing in the end (a star put on and taken off again)
        // reaches the quiet point, and the save finds the snapshot equal to the baseline.
        rig.star("IMG_2", 4);
        rig.star("IMG_2", 0);
        let asked: Vec<RowSaved> = (0..16).flat_map(|_| rig.tick()).collect();
        assert_eq!((asked, rig.queued.get()), (vec![RowSaved::Unchanged], 0), "the quiet point asks, and nothing is owed");
        // Sixteen rounds with no edit: the backstop asks once, at the fifteenth, and nothing is owed.
        assert_eq!((rig.rounds(16), rig.queued.get()), (vec![(15, RowSaved::Unchanged)], 0), "the backstop asks, and nothing is owed");
        assert_eq!((rig.save(Ask::Leaving), rig.save(Ask::Quitting), rig.queued.get()), (RowSaved::Unchanged, RowSaved::Unchanged, 0), "leaving and quitting: unchanged and settled");
        assert_eq!(std::fs::metadata(review_write_target(&rig.dir)).unwrap().modified().unwrap(), stamp, "the file was not touched");
        // Their own rule: always.
        assert_eq!((rig.save(Ask::ApplyFinished), rig.save(Ask::Rescue), rig.queued.get()), (RowSaved::Written, RowSaved::Written, 2));
        rig.writer(0);
        let dir = rig.dir.clone();
        rig.close();

        // None of the folder's photos is loaded (an empty folder, or a list of another folder's).
        let _ = std::fs::remove_dir_all(dir);
        let mut empty = SaveRig::open("nothing-loaded", &[], Some(&[("IMG_1", 3)]));
        empty.row.attrs.borrow_mut().resume_shot = Some("IMG_1".into()); // a change, were anything loaded
        for who in [Ask::Tick, Ask::Leaving, Ask::Quitting, Ask::Rescue] {
            assert_eq!((empty.save(who), empty.queued.get()), (RowSaved::NothingLoaded, 0), "{who:?}: an empty list is never serialized");
        }
        assert_eq!(empty.file().expect("still there").photos, stars(&[("IMG_1", 3)]), "and the file keeps what it held");
        assert_eq!(empty.save(Ask::ApplyFinished), RowSaved::Written, "a finished Apply asks only for a folder");
        empty.shots = vec![r1_shot("IMG_9")];
        *empty.ratings.borrow_mut() = vec![5];
        *empty.marks.borrow_mut() = vec![0];
        let other = crate::identity::FolderIx::of("another folder's spelling");
        {
            let (ratings, marks) = (empty.ratings.borrow(), empty.marks.borrow());
            let view = RowView { row: &empty.row, shots: &empty.shots, folders: crate::identity::ListFolders::One(other), ratings: &ratings, marks: &marks, xmp_sync: false };
            assert_eq!(save_row(SaveReason::Leaving, &view, |_, _| panic!("another folder's photos are not this folder's to save")), RowSaved::NothingLoaded);
        }
        empty.writer(0);
        empty.close();
    }

    /// "Nothing to save" is not "no marks": clearing the last mark of a folder whose file exists
    /// writes the empty state over it, and so does clearing it while the folder's first save is
    /// still queued (its unsaved bytes are what the next open would read). A folder that never had
    /// a mark and has no file gets none, whatever else changed.
    ///
    /// FALSIFIER (run): in `save_row`, return `RowSaved::Unchanged` for an empty snapshot
    /// (`if map.is_empty() && rots.is_empty() { return RowSaved::Unchanged; }` after the snapshot):
    /// both "the empty state is written" asserts redden.
    #[test]
    fn clearing_the_last_mark_still_writes_the_empty_state() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // The file exists.
        let rig = SaveRig::open("last-mark", &["IMG_1", "IMG_2"], Some(&[("IMG_1", 3)]));
        rig.star("IMG_1", 0);
        let asked: Vec<RowSaved> = (0..16).flat_map(|_| rig.tick()).collect();
        assert_eq!((asked, rig.queued.get()), (vec![RowSaved::Written], 1), "the empty state is written");
        rig.writer(0);
        assert_eq!(rig.file().expect("the file stays").photos, BTreeMap::new(), "over the star it held");
        rig.close();

        // No file yet, and the first save not settled.
        let rig = SaveRig::open("last-mark-unsettled", &["IMG_1"], None);
        rig.star("IMG_1", 2);
        assert_eq!(((0..16).flat_map(|_| rig.tick()).collect::<Vec<_>>(), rig.queued.get()), (vec![RowSaved::Written], 1), "the first star is queued");
        assert!(rig.file().is_none(), "premise: nothing is on disk yet");
        rig.star("IMG_1", 0);
        assert_eq!(((0..16).flat_map(|_| rig.tick()).collect::<Vec<_>>(), rig.queued.get()), (vec![RowSaved::Written], 2), "the empty state is written behind it");
        rig.writer(0);
        assert_eq!(rig.file().expect("the first save made the file").photos, BTreeMap::new(), "and it is what the file ends with");
        rig.close();

        // Never a mark, no file: attrs alone create none, by any reason.
        let rig = SaveRig::open("no-marks", &["IMG_1"], None);
        rig.row.attrs.borrow_mut().resume_shot = Some("IMG_1".into());
        for who in [Ask::Tick, Ask::Leaving, Ask::Quitting, Ask::ApplyFinished, Ask::Rescue] {
            rig.save(who);
        }
        rig.writer(0);
        assert!(rig.queued.get() == 0 && rig.file().is_none(), "a folder with no marks gets no file");
        rig.close();
    }

    /// The stopped-on photo alone. A folder with a review file, its saves settled; the person
    /// moves to another photo and stops, which changes the folder's remembered photo and bumps
    /// nothing. The quiet flush never asks (no edit was made), the one-second rounds ask nothing
    /// for fourteen rounds, and the backstop finds the change at the fifteenth and writes it. A
    /// folder being left writes it, and so does the quit.
    ///
    /// FALSIFIER (run): in `save_row`, make the row's `touched` note a gate
    /// (`if !row.touched.get() { return RowSaved::Unchanged; }`): all three rows redden. Or drop
    /// the backstop from `photo_marks::ReviewFlushClock::round` (`|| backstop >= Self::BACKSTOP_ROUNDS`):
    /// the backstop row reddens.
    #[test]
    fn the_photo_a_person_stopped_on_is_saved_by_the_backstop_and_by_leaving_and_quitting() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for how in ["the backstop", "leaving", "quitting"] {
            let rig = SaveRig::open("stopped-on", &["IMG_1", "IMG_2"], Some(&[("IMG_1", 3)]));
            assert_eq!(rig.rounds(16), [(15, RowSaved::Unchanged)], "{how}: premise: settled, nothing owed");
            // The settled-photo recorder: the remembered photo, with no `sel_gen` bump and no row touched.
            rig.row.attrs.borrow_mut().resume_shot = Some("IMG_2".into());
            assert!(!rig.row.touched.get());
            match how {
                "the backstop" => {
                    // Up to the round before the backstop: no quiet flush, no periodic one.
                    assert_eq!((rig.rounds(13), rig.queued.get()), (vec![], 0), "{how}: nothing asks before it");
                    assert_eq!((rig.rounds(1), rig.queued.get()), (vec![(1, RowSaved::Written)], 1), "{how}: the backstop looks with no edit made, and writes");
                }
                "leaving" => assert_eq!((rig.save(Ask::Leaving), rig.queued.get()), (RowSaved::Written, 1), "{how}"),
                _ => assert_eq!((rig.save(Ask::Quitting), rig.queued.get()), (RowSaved::Written, 1), "{how}"),
            }
            rig.writer(0);
            let file = rig.file().expect("the review file");
            assert_eq!((file.resume_shot.as_deref(), &file.photos), (Some("IMG_2"), &stars(&[("IMG_1", 3)])), "{how}: the photo is remembered, the star untouched");
            rig.close();
        }
    }

    /// An accepted save that fails on disk. The edit reaches the quiet point, the writer accepts
    /// it (the baseline advances: an enqueue, not a save) and then fails every try. With no new
    /// edit the backstop writes it again, and "Ratings saved." is said once, when a write has
    /// really landed. A folder being left with a failed save forces the write, and so does the quit.
    ///
    /// FALSIFIER (run): in `save_row`, drop the failed-save term from the tick's rule
    /// (`if same {`): the backstop row reddens (nothing is written again).
    /// Or send `Leaving | Quitting` through `write_snapshot` behind a plain "changed" test: the
    /// leaving and quitting rows.
    #[test]
    fn an_accepted_save_that_fails_on_disk_is_retried_by_the_backstop_and_forced_by_leaving_and_quitting() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for how in ["the backstop", "leaving", "quitting"] {
            let rig = SaveRig::open("fails-on-disk", &["IMG_1", "IMG_2"], Some(&[("IMG_1", 3)]));
            rig.star("IMG_2", 5);
            let asked: Vec<RowSaved> = (0..16).flat_map(|_| rig.tick()).collect();
            assert_eq!((asked, rig.queued.get()), (vec![RowSaved::Written], 1), "{how}: the quiet point queues the edit");
            let edited = stars(&[("IMG_1", 3), ("IMG_2", 5)]);
            assert_eq!(*rig.row.baseline.borrow(), selection_dirty_json(&edited, &BTreeMap::new(), &FolderAttrs::default()), "{how}: the baseline is the queued snapshot");
            rig.writer(usize::MAX);
            assert_eq!((review_final_status(&rig.dir), rig.file().expect("the old file").photos), (Some(ReviewSaveStatus::Failed), stars(&[("IMG_1", 3)])), "{how}: premise: it failed on disk");
            match how {
                "the backstop" => {
                    // No new edit. The rest of the first round asks nothing more...
                    let mut asked = Vec::new();
                    let mut rounds = 0;
                    while asked.is_empty() && rounds < 20 {
                        rounds += 1;
                        asked = rig.rounds(1);
                    }
                    assert_eq!((asked, rig.queued.get()), (vec![(1, RowSaved::Written)], 2), "{how}: a round with nothing changed writes the failed save again");
                    assert!(rounds <= 15, "{how}: within the backstop's fifteen rounds ({rounds})");
                    rig.writer(0);
                    assert_eq!(rig.notices.borrow().iter().filter(|n| n.text == i18n::tr("Ratings saved.")).count(), 0, "{how}: not said on the enqueue");
                    rig.rounds(15);
                    assert_eq!(rig.notices.borrow().iter().filter(|n| n.text == i18n::tr("Ratings saved.")).count(), 1, "{how}: said once the write has landed");
                    assert_eq!(rig.queued.get(), 2, "{how}: and nothing more is written");
                }
                "leaving" => {
                    assert_eq!((rig.save(Ask::Leaving), rig.queued.get()), (RowSaved::Written, 2), "{how}: a failed newest attempt forces the write");
                    rig.writer(0);
                }
                _ => {
                    assert_eq!((rig.save(Ask::Quitting), rig.queued.get()), (RowSaved::Written, 2), "{how}: a failed newest attempt forces the write");
                    rig.writer(0);
                }
            }
            assert_eq!((rig.file().expect("the review file").photos, review_final_status(&rig.dir)), (edited, Some(ReviewSaveStatus::Saved)), "{how}: the edit is on disk");
            rig.close();
        }
    }

    /// A failed departed photo-folder ticket must stay dormant in the ordinary app, then
    /// the same Library pass must retry both the active row and the departed bytes.
    #[test]
    fn only_library_retries_failed_saves_of_departed_sessions() {
        let _lock = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let name = 1.to_string();
        let current = SaveRig::open("step50-current", &[&name], None);
        let departed = SaveRig::open("step50-departed", &[&name], None);
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
        let live = Arc::new(Mutex::new(crate::identity::LiveList::new(
            Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::default()))));
        let _saving = crate::library_persistence::bind(Rc::new(Cell::new(0)), table, live, store, Rc::new(|| {}));
        for rig in [&current, &departed] {
            rig.star(&name, 3);
            rig.save(Ask::Tick);
            rig.writer(usize::MAX);
            assert_eq!(review_final_status(&rig.dir), Some(ReviewSaveStatus::Failed));
        }
        let stale = REVIEW_LATEST.lock().unwrap()[&departed.dir].attempt.ticket;
        for library in [false, true] {
            crate::library_persistence::flush(crate::library_persistence::Flush::Tick, library,
                &current.dir, true, || { current.save(Ask::Tick); });
            current.writer(0);
            writer_barrier(std::time::Duration::from_secs(5));
            assert_eq!(review_final_status(&current.dir), Some(ReviewSaveStatus::Saved));
            let expected = if library { ReviewSaveStatus::Saved } else { ReviewSaveStatus::Failed };
            assert_eq!(review_final_status(&departed.dir), Some(expected));
            if !library {
                current.star(&name, 4);
                current.save(Ask::Tick);
                current.writer(usize::MAX);
            }
        }
        assert_eq!(departed.file().unwrap().photos[&name].rating, 3);
        let latest = REVIEW_LATEST.lock().unwrap()[&departed.dir].attempt.ticket;
        retry_library_ticket(&departed.dir, stale);
        assert_eq!(REVIEW_LATEST.lock().unwrap()[&departed.dir].attempt.ticket, latest);
        current.close();
        departed.close();
    }

    fn persist_step(rig: &SaveRig, app: &crate::MainWindow, checking_return: bool, closing: bool,
        enqueue: impl Fn(&Path, Vec<u8>) -> std::io::Result<()>) {
        let panel = Cell::new((app.get_info_min(), app.get_raw_min(), app.get_info_view()));
        crate::settings_quit::step_persistence(app, &rig.shots, crate::identity::ListFolders::One(rig.row.folder),
            &rig.save_ctr, &AtomicBool::new(false), &AtomicBool::new(true), &RefCell::default(),
            &RefCell::new(rig.row.spelling.clone()), &rig.row, &RefCell::default(), &RefCell::default(),
            &RefCell::default(), &rig.ratings, &rig.marks, &rig.warned, &rig.sel_gen, &rig.last_sel_gen,
            &rig.quiesce_ctr, &rig.last_flush_gen, &rig.flush_backstop, &rig.notices,
            &rig.lrus[0], &rig.lrus[1], &RefCell::default(), &rig.lrus[2], &panel, &Cell::new(0),
            &RefCell::default(), &Cell::new(false), &Default::default(), checking_return, closing, None,
            enqueue, Instant::now());
    }

    /// F20.2. Waiting for the quiet point misses an immediate close. Treating every
    /// waiting tick as a new edit would resubmit failed ratings ahead of the backstop.
    #[test]
    fn photo_close_submits_once_after_return_and_keeps_the_newest_edit() {
        let _lock = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::test_rig::backend();
        let app = crate::test_rig::bare();
        let rig = SaveRig::open("photo-close", &["1"], None);
        let tick = |checking| persist_step(&rig, &app, checking, true, |dir, bytes| {
            rig.queued.set(rig.queued.get() + 1);
            enqueue_review_data_via(rig.tx.borrow().as_ref(), dir, bytes)
        });
        tick(false);
        assert_eq!(rig.queued.get(), 0, "clean");
        rig.star("1", 3);
        tick(true);
        assert_eq!(rig.queued.get(), 0, "wait for the other window's marks");
        tick(false);
        assert_eq!(review_final_status(&rig.dir), Some(ReviewSaveStatus::Pending));
        rig.writer(usize::MAX);
        for _ in 0..20 { tick(false); }
        assert_eq!(rig.queued.get(), 1);
        assert_eq!(review_final_status(&rig.dir), Some(ReviewSaveStatus::Failed));
        rig.star("1", 4);
        tick(false);
        rig.star("1", 5);
        tick(false);
        tick(false);
        assert_eq!(rig.queued.get(), 3);
        rig.writer(0);
        assert_eq!(review_final_status(&rig.dir), Some(ReviewSaveStatus::Saved));
        assert_eq!(rig.file().unwrap().photos["1"].rating, 5);
        rig.close();
    }

    /// Record the messages at the actual persistence step. Removing either clock edge,
    /// emitting a second snapshot, or serializing a different field changes this sequence.
    #[test]
    fn one_folder_persistence_emits_the_ordinary_bytes_in_edit_order() {
        let _lock = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::test_rig::backend();
        let app = crate::test_rig::bare(); // the window as the rig makes it (the dialog stack wired)
        let name = 1.to_string();
        let rig = SaveRig::open("step50", &[&name], None);
        let actual = RefCell::new(Vec::new());
        let expected = RefCell::new(Vec::new());
        for rating in [2, 5] {
            rig.star(&name, rating);
            for _ in 0..17 {
                persist_step(&rig, &app, false, false, |d, b| { assert!(d == rig.dir); actual.borrow_mut().push(b); Ok(()) });
            }
            let map = BTreeMap::from([(name.clone(), Sel { rating: rating as u8, ..Sel::default() })]);
            save_selection_via(&rig.dir, &map, &BTreeMap::new(), &Default::default(), |_, b| {
                expected.borrow_mut().push(b); Ok(())
            }).unwrap();
        }
        assert_eq!(actual.into_inner(), expected.into_inner());
        rig.close();
    }

    /// Moving the roll order and landing a Library window preserve both ledgers. The ordinary
    /// landing then starts a new visit and makes exactly the same failure eligible again.
    #[test]
    fn roll_order_and_library_landing_keep_the_visit_and_shown_failures() {
        let _lock = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("review-visit-{}", std::process::id()));
        let file = review_write_target(&dir);
        begin_review_visit();
        let visit = review_visit();
        pending(&dir);
        assert!(save_failure_starts(&file));
        crate::roll_model::reorder_for_review_test();
        begin_review_landing(true);
        assert_eq!(review_visit(), visit);
        assert!(review_save_status(&dir).is_some());
        assert!(!save_failure_starts(&file));
        begin_review_landing(false);
        assert!(review_save_status(&dir).is_none());
        assert!(save_failure_starts(&file));
        save_failure_ended(&file);
    }

    /// A session for another folder never disturbs the open folder. The four rows above run
    /// again, as they are, with a session alive beside the open folder in the same table and the
    /// same writer queue: the session goes through today's door at its first edit, and is edited
    /// and saved at every rig's opening and before every save of the open folder. Each time, the
    /// open folder's save status (in this visit and in any), the guard, the visit and the open
    /// row are what they were (`SaveRig::beside_acts`), and every assert of the four rows holds.
    ///
    /// FALSIFIER (run): in `review_session::FolderSession::through_the_door`, start a visit as a
    /// landing does (`support::begin_review_visit();`): the visit has moved at the first rig's
    /// opening. Or in `FolderSession::take`, write the open row (`self.table.row()` in place of
    /// `&self.row`): the open row's baseline has moved.
    #[test]
    fn a_session_beside_the_open_folder_disturbs_none_of_its_saves() {
        WITH_A_SESSION_BESIDE.with(|on| on.set(true));
        let acted = BESIDE_ACTED.with(|n| n.get());
        a_folder_that_owes_nothing_is_never_written_by_any_callers_own_rule();
        clearing_the_last_mark_still_writes_the_empty_state();
        the_photo_a_person_stopped_on_is_saved_by_the_backstop_and_by_leaving_and_quitting();
        an_accepted_save_that_fails_on_disk_is_retried_by_the_backstop_and_forced_by_leaving_and_quitting();
        WITH_A_SESSION_BESIDE.with(|on| on.set(false));
        assert!(BESIDE_ACTED.with(|n| n.get()) >= acted + 20, "premise: the session was alive and saving through all four");
    }

    /// "Would a final flush write?" is the flush's own rule, asked without writing: the answer
    /// is yes exactly where the flush then writes. Changed; unchanged with its save still
    /// pending; unchanged with its save failed on disk. And never for a row with none of its
    /// photos loaded.
    ///
    /// FALSIFIER (run): in `final_save_owed`, ask only whether the snapshot changed
    /// (`!row.baseline.borrow().holds(..)` in place of the shared rule): the pending and the failed
    /// rows redden. Or drop its `save_target` guard: the nothing-loaded row.
    #[test]
    fn whether_a_final_flush_is_owed_is_the_flushs_own_rule() {
        let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rig = SaveRig::open("owed", &["IMG_1", "IMG_2"], Some(&[("IMG_1", 3)]));
        let owed_for = |folder: crate::identity::FolderIx| {
            let (ratings, marks) = (rig.ratings.borrow(), rig.marks.borrow());
            final_save_owed(&RowView { row: &rig.row, shots: &rig.shots, folders: crate::identity::ListFolders::One(folder), ratings: &ratings, marks: &marks, xmp_sync: false })
        };
        let owed = || owed_for(rig.row.folder);
        assert_eq!((owed(), rig.save(Ask::Leaving)), (false, RowSaved::Unchanged), "settled and unchanged");
        rig.star("IMG_2", 5);
        assert!(!owed_for(crate::identity::FolderIx::of("another folder's spelling")), "none of its photos is loaded: never");
        assert_eq!((owed(), rig.save(Ask::Leaving)), (true, RowSaved::Written), "changed");
        assert_eq!((owed(), review_final_status(&rig.dir)), (true, Some(ReviewSaveStatus::Pending)), "unchanged, its save still pending");
        rig.writer(usize::MAX);
        assert_eq!((owed(), review_final_status(&rig.dir)), (true, Some(ReviewSaveStatus::Failed)), "unchanged, its save failed on disk");
        assert_eq!(rig.save(Ask::Quitting), RowSaved::Written, "and the flush writes it again");
        rig.writer(0);
        assert_eq!((owed(), rig.save(Ask::Leaving), rig.queued.get()), (false, RowSaved::Unchanged, 2), "settled");
        rig.close();
    }
}

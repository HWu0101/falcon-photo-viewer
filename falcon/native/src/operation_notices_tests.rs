use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, hover};
use crate::tipgeom_tests::boot;
use crate::ui;

#[cfg(test)]
mod toast_counter_tests {
    use super::super::{toast_spend, toast_supersede_count};

    // D1: the superseded-"+N" state machine (chain-end reset lives in the callers, not here).
    #[test]
    fn fresh_lone_toast_shows_no_chip() {
        // Nothing live, one notification arrives → nothing was superseded.
        assert_eq!(toast_supersede_count(0, false, 1), 0);
    }

    #[test]
    fn fresh_batch_counts_all_but_the_newest() {
        // 3 arrive in one tick with nothing live → 2 never got their own dwell; only the newest shows.
        assert_eq!(toast_supersede_count(0, false, 3), 2);
    }

    #[test]
    fn replacing_a_live_toast_accumulates() {
        // A toast is up; each new arrival replaces it before its timeout → the count climbs by 1.
        assert_eq!(toast_supersede_count(0, true, 1), 1);
        assert_eq!(toast_supersede_count(1, true, 1), 2);
        assert_eq!(toast_supersede_count(2, true, 1), 3);
    }

    #[test]
    fn live_batch_adds_the_replaced_plus_the_batch_extras() {
        // A toast is up (running count 5); a batch of 3 arrives → replaced live (+1) + 2 intra-batch.
        assert_eq!(toast_supersede_count(5, true, 3), 8);
    }

    #[test]
    fn an_empty_tick_leaves_the_count_untouched() {
        assert_eq!(toast_supersede_count(4, true, 0), 4);
        assert_eq!(toast_supersede_count(4, false, 0), 4);
    }

    /// v0.8.155 (D2, owner ruling 2 + Q27): the toast countdown spends WALL CLOCK, and spends
    /// nothing at all while a dialog covers the card.
    ///
    /// FALSIFIER (L28), per assert: make the countdown `left - 1` again (a tick count) and the
    /// `idle cadence` assert reddens — 125 ms of real time must cost 125, not 1, or a toast lasts
    /// 8x too long on the idle clock this wave puts it on. Delete the `blocked` arm and the
    /// `blocked` assert reddens — a 5 s dialog would eat half of a 10 s Recover offer the user
    /// could not reach. Drop the `.max(0)` and the `clock stepped backwards` assert reddens.
    #[test]
    fn toast_spends_wall_clock_and_freezes_under_a_dialog() {
        assert_eq!(toast_spend(10_000, 125, false), 9_875, "idle cadence: 125 ms costs 125 ms");
        assert_eq!(toast_spend(10_000, 16, false), 9_984, "active cadence: 16 ms costs 16 ms");
        assert_eq!(toast_spend(10_000, 5_000, true), 10_000, "blocked: a covered card spends nothing");
        assert!(toast_spend(100, 125, false) <= 0, "the deadline really does arrive");
        assert_eq!(toast_spend(10_000, -5, false), 10_000, "clock stepped backwards: never a refund");
    }
}


/// A4's "fires ONCE, and reaches the events centre" leg — plus, since v0.8.104 (Round-A C7), the
/// leg that actually mattered: the boot warn must SURVIVE the same-tick supersede.
///
/// On the ordinary returning-photographer boot (last folder restored, remembered shot != landing
/// index) the A4 warn is pushed in the boot block and the D2 "resume where you were?" ask is pushed a
/// few lines later in the SAME synchronous block. Both were in `notif_pending` before the first tick,
/// the fold was plain newest-wins, and the warn was folded into a bare non-interactive "+1" chip —
/// so the ONE surface the affected user cannot miss never drew. He then culled a whole session in
/// sRGB believing he was in his calibrated profile, which is verbatim the harm A4 exists to prevent.
/// v0.8.100's test could not see this: it constructed `pending` with the warn as the only entry.
///
/// FALSIFIERS (L28): restore the newest-wins fold (`toast_pick` → always the last index) and block 2
/// fails — the toast text would be the resume ask; drop the `with_open_settings` builder on the boot
/// push and block 3's pill assert fails; drop the push entirely and block 1 fails; push it from a
/// per-tick site instead of the one-shot boot arm and the "no duplicate" row fails.
#[test]
fn custom_icc_boot_notice_reaches_the_events_centre_once() {
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Instant;

    let app = boot();
    let (_gamut, warn, _) = crate::custom_icc_failure_state(4, "D:/profiles/Dell_S2725QS.icc", "");
    let now = Instant::now();
    let cur_dir = RefCell::new(String::new()); // empty ⇒ no open-folder heartbeat (no disk I/O)
    // v0.8.121 (F20): the SCAN domain's folder — the cell the O6 folder-identity rule reads.
    let live_dir = RefCell::new(String::new());
    let sel_slot: Mutex<Option<crate::support::OpResult>> = Mutex::new(None);
    // THE REAL BOOT BATCH, in main()'s own push order: the A4 warn first, the D2 resume ask second.
    let pending = RefCell::new(vec![
        crate::tick::NotifEntry::warn(warn.clone(), now).with_open_settings(),
        crate::tick::NotifEntry::info("You were at 12 last time — resume?", now).with_resume(12, "12"),
    ]);
    let log: RefCell<VecDeque<crate::tick::NotifEntry>> = RefCell::new(VecDeque::new());
    let (unread, toast_left, refresh) = (Cell::new(0i32), Cell::new(0i32), Cell::new(0u32));
    let toast_prev: Cell<Option<Instant>> = Cell::new(None); // v0.8.155 (D2)
    let model = slint::VecModel::<ui::NotifRow>::default();
    // v0.8.120: the three arguments the O7 / O6 / Y43 fixes added — the busy authority, the live
    // toast's origin folder, and "is the visible toast a counted event".
    let busy = std::sync::atomic::AtomicBool::new(false);
    let toast_dir = RefCell::new(String::new());
    let counts_unread = Cell::new(false);
    let tick = |now: Instant| {
        crate::operation_notices::step_notifs(
            &app, now, &cur_dir, &live_dir, &sel_slot, &pending, &log, &unread, &toast_left, &refresh,
            &model, &busy, &toast_dir, &counts_unread,
            &toast_prev, // v0.8.155 (D2): the wall-clock countdown's previous-tick Instant
            &RefCell::new(crate::support::FileHistory::default()),
            &|| None, // v0.8.186 (U3): no move record in this fixture, so no stamp to tag with
        );
    };
    let rows = || (0..model.row_count()).filter_map(|i| model.row_data(i)).collect::<Vec<_>>();

    // ── (1) both events reach the centre, newest first, and the warn is a warn ──
    tick(now);
    let r = rows();
    assert_eq!(r.len(), 2, "both boot events must appear in the events centre");
    let warn_row = r.iter().find(|x| x.kind == 2).expect("the profile warn must be one of the rows");
    assert_eq!(warn_row.text.as_str(), warn, "…verbatim — the card and the toast share one sentence");
    assert_eq!(warn_row.jump_to, -1, "no Resume on the warn — its route is the Settings pill");

    // ── (2) C7: the TOAST is the warn, not the info pushed after it ──
    assert!(app.get_toast_show(), "the toast is raised (a calm timed card, never a modal)");
    assert!(toast_left.get() > 0);
    assert_eq!(
        app.get_toast_text().as_str(),
        warn,
        "a same-tick info must not bury the one notice the affected user cannot miss"
    );
    assert_eq!(app.get_toast_kind(), 2, "…and it is raised AS a warning");
    assert_eq!(app.get_toast_jump(), -1, "the resume ask's Resume pill must not leak onto it");

    // ── (3) C12: the toast carries a real route — the recovery is visible, not recalled ──
    assert!(app.get_toast_settings(), "the boot failure toast must offer 'Open Settings'");
    // v0.8.121 (Round-B fix F19 = audit Y16): …and so does its PERSISTED row. Before this it was
    // the only toast action with no row twin: one background warning inside the dwell window
    // replaced the toast and the route went with it, leaving a logged row that states the colour
    // problem and offers nothing. FALSIFIER (L28): drop the Open Settings mapping from
    // `rebuild_notif_model` (operation_notices.rs) and this line reddens.
    assert!(
        warn_row.open_settings,
        "the persisted row must keep the route too — Undo, Resume and Recover all have row twins"
    );

    // …the resume ask is not LOST: it keeps its own Resume button on its persisted events row.
    let ask = r.iter().find(|x| x.kind == 0).expect("the resume ask still reaches the centre");
    assert_eq!(ask.jump_to, 12, "…and stays actionable there");

    // ── (4) it does NOT repeat. There is no background retry loop, so no later tick re-pushes it.
    tick(now + std::time::Duration::from_secs(5));
    assert_eq!(rows().len(), 2, "a second tick must not mint duplicates");
    assert_eq!(unread.get(), 2, "…and the bell counts the two boot events, not a stream");

    // The colour warning carries the same display key on both surfaces, and never
    // leaves its action on a later unrelated card.
    let mut warning = crate::tick::NotifEntry::warn("Colour warning", now);
    warning.acm_key = "screen-a".into();
    pending.borrow_mut().push(warning);
    tick(now + std::time::Duration::from_secs(6));
    assert_eq!(app.get_toast_acm_key(), "screen-a");
    assert_eq!(rows()[0].acm_key, "screen-a");
    assert!(!app.get_toast_settings());
    crate::show_transient_toast(&app, &counts_unread, &toast_left, "Other", 1000);
    assert!(app.get_toast_acm_key().is_empty());
}

// ───────────────────────────────────────────────────────────────────────────────────
// v0.8.120 — ROUND B, WAVE 2 (routing, focus, modal arbitration, behavioural).
// Design-sweep items O5, O6, O7, O8, O9, O16, O21, Y43, Y44, Y48, Y67, Y71, Y75.
// The events-centre rows drive `step_notifs` directly (the wave-1 precedent set by
// `custom_icc_boot_notice_reaches_the_events_centre_once`). The wave's title-bar rows stay
// in `tipgeom_title_bar_tests.rs`; they drive REAL synthetic clicks at the 44px cell centres, so what
// they prove is what the pointer does.
// ───────────────────────────────────────────────────────────────────────────────────

/// v0.8.120 (design-sweep O5 + O6 + O7 + Y43): the events centre's four new contracts, on the ONE
/// step that owns all of them. Each block states the defect it pins.
///
/// v0.8.121 (Round-B fixes F1 / F20 / F23a / F23d / F23f) reworked it: the delete entry is built by
/// the PRODUCTION constructor, folder identity rides the scan-domain cell, and two blocks were
/// added for the newest-only Recover rule and the photo-less swap.
///
/// FALSIFIERS (L28) — each names the assert it reddens:
///  • O5 — drop the `if can_recover { ev = ev.with_recover(); }` arm from
///    `operation_notices::delete_result_entry` (the pure fn `on_delete_recycle` now calls, extracted for exactly
///    this reason — the old test hand-built its own entry, so the falsifier it NAMED could not
///    fire) and block 1's `toast_recover` + `row.recover` asserts fail. Restore step_notifs'
///    hardcoded `app.set_toast_recover(false)` and block 1's `toast_recover` assert alone fails
///    (`row.recover` comes from `rebuild_notif_model`, not from that write — v0.8.121/F23d
///    corrects the v0.8.120 doc, which named both). Drop the `e.recover && e.clean_delete().is_none()` term
///    in the `toast_pick` call and block 1c's "a Recover outranks a plain red" assert fails; drop
///    `|| recover` from the linger ladder and its 10 s assert fails.
///  • Delete round — put a demote back in step_notifs' FOLD (`if e.recover { … old.recover = false }`)
///    and block 1b fails: an older row loses the Recover its own record still offers.
///  • O6 — return `e.jump_to` unconditionally in `rebuild_notif_model` (i.e. delete the
///    `resume_target` call) and block 2's row assert fails; delete the toast-retire block at the
///    end of step_notifs and block 2's `toast_jump` assert fails.
///  • F20 (v0.8.121, audit Y3) — pass `cur_dir` instead of `live_dir` to `rebuild_notif_model` /
///    the toast-retire check and block 2 fails: `cur_dir` never moves on a photo-LESS landing (it
///    is the photos-only next-launch memory), so the offer would survive a swap it cannot serve.
///  • O7 — restore `app.set_sel_busy(false)` inside the slot drain, or delete the re-derive at the
///    top of step_notifs, and block 3 fails (the UI would report "idle" mid-op).
///  • Y43 — delete `toast_counts_unread.set(!clean)` where a logged toast is raised and BLOCK 1c's
///    `counts_unread` assert fails (v0.8.121/F23d corrects the v0.8.120 doc, which named block 4 —
///    block 4 asserts the flag is FALSE after a timeout, which a deleted `set(true)` also
///    satisfies). The transient half is `show_transient_toast` in operation_notices.rs, which clears the flag.
#[test]
fn the_events_centre_keeps_its_recover_its_folder_and_its_busy_flag() {
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Instant;

    let app = boot();
    let now = Instant::now();
    // v0.8.121 (Round-B fix F23f): `cur_dir` stays EMPTY for the WHOLE test. step_notifs
    // heartbeats the real open-folders registry ON DISK whenever it is not, which this test's own
    // "no disk I/O" comment already forbade and the v0.8.120 version broke the moment block 1 set
    // it to "D:/shoot". Folder identity now rides `live_dir` (F20) — the cell the O6 rule actually
    // reads — so the folder blocks below drive the real predicate and touch nothing.
    let cur_dir = RefCell::new(String::new());
    let live_dir = RefCell::new(String::new());
    let sel_slot: Mutex<Option<crate::support::OpResult>> = Mutex::new(None);
    let pending: RefCell<Vec<crate::tick::NotifEntry>> = RefCell::new(Vec::new());
    let log: RefCell<VecDeque<crate::tick::NotifEntry>> = RefCell::new(VecDeque::new());
    let (unread, toast_left, refresh) = (Cell::new(0i32), Cell::new(0i32), Cell::new(0u32));
    let toast_prev: Cell<Option<Instant>> = Cell::new(None); // v0.8.155 (D2)
    let model = slint::VecModel::<ui::NotifRow>::default();
    let busy = AtomicBool::new(false);
    let toast_dir = RefCell::new(String::new());
    let counts_unread = Cell::new(false);
    // Delete round: a delete's result is only as true as its record (R9).
    let history = RefCell::new(crate::support::FileHistory::default());
    let filed = |seq: u64| history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "IMG", 0, Vec::new(), seq, Vec::new()));
    let tick = |now: Instant| {
        crate::operation_notices::step_notifs(
            &app, now, &cur_dir, &live_dir, &sel_slot, &pending, &log, &unread, &toast_left, &refresh,
            &model, &busy, &toast_dir, &counts_unread,
            &toast_prev, // v0.8.155 (D2): the wall-clock countdown's previous-tick Instant
            &history,
            &|| None, // v0.8.186 (U3): no move record in this fixture, so no stamp to tag with
        );
    };
    let rows = || (0..model.row_count()).filter_map(|i| model.row_data(i)).collect::<Vec<_>>();

    // ── (1) O5: a DELETE result is an event, keeps its Recover, and outranks a same-tick info ──
    // Before: on_delete_recycle wrote the toast properties directly and pushed nothing, so the
    // delete never reached notif_log — and any later notification cleared `toast_recover`, closing
    // the ~30 s recovery window with no trace anywhere.
    *live_dir.borrow_mut() = "D:/shoot".to_string();
    pending.borrow_mut().push(crate::tick::NotifEntry::info("a background copy finished", now));
    // v0.8.121 (F23a): the PRODUCTION constructor — `on_delete_recycle` calls this exact fn, so the
    // "drop `.with_recover()`" falsifier the doc names can finally fire.
    filed(1);
    pending.borrow_mut().push(crate::operation_notices::delete_result_entry(
        "Moved 1 file to the Recycle Bin",
        0, // fail count 0 ⇒ a CLEAN recycle ⇒ kind 1 and a Recover
        "D:/shoot",
        true,
        1, // v0.8.186 (U3): the act stamp of the record this row describes
        now,
    ));
    tick(now);
    assert!(app.get_toast_recover(), "the delete's Recover must ride its toast");
    assert_eq!(
        app.get_toast_text().as_str(),
        "Moved 1 file to the Recycle Bin",
        "the newer of the two takes the card"
    );
    assert_eq!(toast_left.get(), crate::support::CLEAN_DELETE_CARD_MS, "R29: a clean delete's card is short");
    assert!(!counts_unread.get(), "R30: it fed no badge, so its × has nothing to take off");
    let r = rows();
    assert_eq!(r.len(), 2, "both events reach the centre");
    let del = r.iter().find(|x| x.recover).expect("the delete row carries a Recover");
    assert_eq!(del.text.as_str(), "Moved 1 file to the Recycle Bin");

    // ── (1b) the Delete round: every delete's row keeps its own Recover ──
    // v0.8.121 (F1) demoted older rows because one record answered every pill, so the older row
    // restored the newer delete's files. The pill takes its own record by stamp now, so an older
    // row can bring back its own photo while it is in the bin.
    filed(2);
    pending.borrow_mut().push(crate::operation_notices::delete_result_entry(
        "Sent 2 file(s) to the Recycle Bin",
        0,
        "D:/shoot",
        true,
        2, // v0.8.186 (U3): a NEWER delete ⇒ a newer stamp
        now,
    ));
    tick(now);
    let r = rows();
    let with_pill: Vec<&ui::NotifRow> = r.iter().filter(|x| x.recover).collect();
    assert_eq!(with_pill.len(), 2, "two records, two offers");
    assert_eq!(
        with_pill.iter().map(|x| (x.text.as_str(), x.seq)).collect::<Vec<_>>(),
        [("Sent 2 file(s) to the Recycle Bin", 2), ("Moved 1 file to the Recycle Bin", 1)],
        "…newest first, each naming its own"
    );
    // ── (1c) a Recover that goes with a problem: the top band of the ladder, with the long linger ──
    filed(4);
    pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Sent the RAW of IMG", 1, "D:/shoot", true, 4, now));
    pending.borrow_mut().push(crate::tick::NotifEntry::error("a plain red line, pushed after it", now));
    tick(now);
    assert_eq!(app.get_toast_text().as_str(), "Sent the RAW of IMG", "a Recover outranks a plain red: losing it loses a recovery");
    // v0.8.155 (D2): the undoable-move linger is the ruled 10 s of WALL CLOCK, not 1800 ticks —
    // and this rig calls `tick` with a FIXED `now`, so the raise-then-spend inside the same call
    // charges zero elapsed time. (1799 stood here: 1800 frames minus the one tick it spent.)
    assert_eq!(toast_left.get(), 10_000, "…and it lingers like an Undo, because that is what it is");
    // v0.8.160 (Y11): …AND THE COUNTDOWN ACTUALLY RUNS. The line above only proves the raise; with
    // a FIXED `now` the whole rig could pass against a timer that never ticked, which is the
    // vacuous-latch class the D2 rework is most exposed to (its clock is wall time now, read from
    // `toast_prev`, not a frame count). Advance the clock and assert the SPEND.
    tick(now + std::time::Duration::from_millis(3_000));
    let after_3s = toast_left.get();
    assert!(
        (after_3s - 7_000).abs() <= 50,
        "3 s of wall clock must cost the toast 3 s of its linger (got {after_3s} ms left)"
    );
    // …and a tick with NO elapsed time spends nothing, so the clock is the source and not the call.
    tick(now + std::time::Duration::from_millis(3_000));
    assert_eq!(toast_left.get(), after_3s, "a zero-elapsed tick charges nothing");
    toast_left.set(10_000); // restore the state the blocks below were written against
    assert!(counts_unread.get(), "Y43: a LOGGED toast may discount the badge when dismissed");
    assert_eq!(rows().len(), 5, "all of them reach the centre");
    // A partial/failed recycle records nothing, so it changes no offer either.
    pending.borrow_mut().push(crate::operation_notices::delete_result_entry(
        "Sent 0 file(s) to the Recycle Bin — 1 FAILED",
        1,
        "D:/shoot",
        false,
        3, // v0.8.186 (U3): nothing recorded ⇒ no act, whatever the press's stamp
        now,
    ));
    tick(now);
    assert_eq!(
        rows().iter().filter(|x| x.recover).count(),
        3,
        "a FAILED recycle overwrote no record, so the live offers stand"
    );

    // ── (2) O6: a Resume offer is scoped to the folder it was made in ──
    // Before: the row kept a live Resume pill after a folder swap and `on_sel_jump` only
    // bounds-checked against the NEW folder's length, so the click landed on an unrelated photo.
    pending.borrow_mut().push(
        crate::tick::NotifEntry::info("You were at DSC_0912.NEF last time — resume?", now)
            .with_resume(47, "DSC_0912")
            .in_dir("D:/shoot"),
    );
    tick(now);
    assert_eq!(app.get_toast_jump(), 47, "same folder ⇒ the offer stands");
    assert_eq!(
        rows().iter().find(|x| x.jump_to >= 0).map(|x| x.jump_to),
        Some(47),
        "…on the persisted row too"
    );
    // v0.8.121 (F20 = audit Y3): the swap is written to the SCAN cell only — which is exactly what
    // a PHOTO-LESS landing looks like, because `cur_dir` (the photos-only next-launch memory) is
    // deliberately not written there. Under the v0.8.120 wiring the offer survived that swap with a
    // live pill whose click could only bounce off an empty shot list, silently.
    *live_dir.borrow_mut() = "E:/other-shoot".to_string();
    assert!(cur_dir.borrow().is_empty(), "…and the photos-only memory has NOT moved: the Y3 case");
    tick(now);
    assert_eq!(app.get_toast_jump(), -1, "the live toast's Resume is retired by the swap");
    // The ROW is re-decided at every moment it can be clicked: a new event, the bell's own open
    // (`on_toggle_notif`), or the ~1 s refresh while the panel is up. Drive the last one — the
    // panel-open path is the same `rebuild_notif_model(…, cur_dir)` call.
    app.set_notif_open(true);
    for _ in 0..61 {
        tick(now);
    }
    assert!(
        rows().iter().all(|x| x.jump_to < 0),
        "…and no persisted row offers to jump THIS folder to the other one's index"
    );
    app.set_notif_open(false);

    // ── (3) O7: the busy flag is the ATOMIC's, every tick ──
    // Before: the drain treated any value in sel_status_slot as "the op finished", so a clipboard
    // confirmation written into that slot mid-copy cleared sel-busy and re-lit the destructive
    // Selection buttons while the copy was still writing files.
    busy.store(true, Ordering::SeqCst);
    tick(now);
    assert!(app.get_sel_busy(), "an op is running, so the UI says so");
    pending
        .borrow_mut()
        .push(crate::tick::NotifEntry::success("Filename copied — IMG_0001.CR3", now));
    tick(now);
    assert!(app.get_sel_busy(), "a clipboard EVENT must not end the op the UI is reporting");
    busy.store(false, Ordering::SeqCst);
    tick(now);
    assert!(!app.get_sel_busy(), "…and it clears the moment the atomic does");

    // ── (4) Y43: a timed-out toast leaves nothing to discount ──
    // v0.8.155 (D2): 1 ms left, and 50 ms of real time passes — the expiry is a WALL-CLOCK fact
    // now, so this advances the clock instead of relying on a per-tick decrement.
    toast_left.set(1);
    tick(now + std::time::Duration::from_millis(50));
    assert!(!app.get_toast_show(), "the countdown expired");
    assert!(!counts_unread.get(), "an IGNORED toast stays unread — its × must not decrement later");
}

/// v0.8.104 (Round-A C7): the toast-pick ladder itself, as a pure table. `step_notifs` raises ONE
/// entry per tick; which one is this decision, and every row below is a batch that really occurs.
///
/// FALSIFIERS (L28): return the LAST index unconditionally (the pre-v0.8.104 fold) and rows 2 and 3
/// fail; drop the undoable band and row 4 fails — a time-limited Undo would be buried by a same-tick
/// warning, losing the user a reversal rather than an announcement; break the ties-to-newest rule and
/// row 1 fails, which is the behaviour of every ordinary multi-info batch.
#[test]
fn a_warning_outranks_a_same_tick_info_for_the_toast() {
    use crate::operation_notices::toast_pick;
    // 1) the common case is UNCHANGED: same priority ⇒ newest wins, exactly as before.
    assert_eq!(toast_pick(&[(0, false), (0, false), (0, false)]), Some(2));
    assert_eq!(toast_pick(&[(1, false), (1, false)]), Some(1));
    assert_eq!(toast_pick(&[]), None, "an empty batch raises nothing");
    assert_eq!(toast_pick(&[(0, false)]), Some(0));

    // 2) THE BOOT BATCH: the A4 warn (kind 2), then the D2 resume ask (kind 0) pushed after it.
    assert_eq!(
        toast_pick(&[(2, false), (0, false)]),
        Some(0),
        "the profile warning must not be superseded by a routine info in the same tick"
    );
    // 3) an error outranks a warn, and both outrank info — whatever the push order.
    assert_eq!(toast_pick(&[(0, false), (3, false), (2, false)]), Some(1));
    assert_eq!(toast_pick(&[(3, false), (3, false)]), Some(1), "…ties still go to the newest");
    // 4) an UNDOABLE result outranks everything: its button is time-limited, so burying it costs the
    //    user a reversal rather than an announcement (the announcement survives in the events centre).
    assert_eq!(toast_pick(&[(1, true), (2, false)]), Some(0));
    assert_eq!(toast_pick(&[(3, false), (1, true)]), Some(1));
}

/// v0.8.155 (D2 / owner ruling Q27): the toast's countdown freezes under anything that PAINTS OVER
/// the toast card, which is not the same set as `modal-blocking`.
///
/// FALSIFIER (L28): change `toast-blocked`'s declaration to plain `modal-blocking` and the
/// welcome-panel row reddens — that is the surface the convenience predicate omits, and it is the
/// one a first-run user meets a toast under.
#[test]
fn the_toast_countdown_pauses_under_everything_that_covers_it() {
    let app = boot();
    assert!(!app.get_toast_blocked(), "at rest nothing covers the toast");
    ask_confirm(&app, ConfirmKind::CopyPicks);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_toast_blocked(), "a confirm dialog covers the toast");
    app.set_confirm_kind(0);
    app.set_welcome_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_toast_blocked(), "the welcome panel covers the toast (NOT in modal-blocking)");
    app.set_welcome_open(false);
    // The two panels that mount BELOW the toast must NOT pause it — the card stays clickable there,
    // and a paused countdown would leave an offer standing over a surface it is reachable from.
    app.set_settings_open(true);
    app.set_loading_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(
        !app.get_toast_blocked(),
        "Settings / Browse-speed mount below the toast — it is usable, so its clock runs"
    );
    app.set_settings_open(false);
    app.set_loading_open(false);

    // ── v1.0.0-rc (queue item 30, §1.B / §2 R3): …AND WHILE THE POINTER IS ON THE CARD. ────────
    //
    // Q27 froze the seconds the user COULD NOT spend (a modal owns the screen). The owner's 2.3a
    // ruling extends that to the seconds they are DEMONSTRABLY spending: a question about twelve
    // photographs must not expire under the finger that is hovering its [Yes]. It applies to every
    // toast, not the ask alone — one card, one countdown, one predicate — so a [Recover] the
    // pointer rests on is covered by the same term.
    //
    // Every position below is an ELEMENT'S OWN BOX (ledger L49), never a literal: the card, the
    // "Yes" pill, the "Recover" pill and the dismiss ×, each found and each hovered at its centre.
    app.set_motion_ui(false); // `toastcard.hot` snaps true — the rig has no animation clock
    app.set_toast_show(true);
    app.set_toast_text("Rate all 12 photos 3\u{2605}?".into());
    app.set_toast_bulk_ask(true);
    app.set_toast_recover(true);
    hover(&app, 600.0, 400.0); // solve the layout, off the card
    assert!(!app.get_toast_blocked(), "the pointer is on the stage — the clock runs");

    let el = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted while the card is up"))
    };
    let lbl = |t: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t)
            .next()
            .unwrap_or_else(|| panic!("the '{t}' pill is mounted while the card is up"))
    };
    let at_centre = |h: &i_slint_backend_testing::ElementHandle| {
        let (p, s) = (h.absolute_position(), h.size());
        hover(&app, p.x + s.width / 2.0, p.y + s.height / 2.0);
    };

    let card = el("MainWindow::toastcard");
    at_centre(&card);
    assert!(app.get_toast_blocked(), "the pointer is on the card's own body");
    at_centre(&lbl("Yes"));
    assert!(
        app.get_toast_blocked(),
        "…and on the [Yes] pill, which is a CHILD of the body TouchArea — the seconds spent \
         deciding are the seconds this freeze exists for"
    );
    at_centre(&lbl("Recover"));
    assert!(app.get_toast_blocked(), "…and on an action pill of an ordinary notice");
    at_centre(&el("MainWindow::tdisa"));
    assert!(app.get_toast_blocked(), "…and on the dismiss ×");

    // 10 px BELOW the card's own bottom edge — off the card, and the clock runs again.
    let (cp, cs) = (card.absolute_position(), card.size());
    hover(&app, cp.x + cs.width / 2.0, cp.y + cs.height + 10.0);
    assert!(!app.get_toast_blocked(), "one pointer-height below the card is not on the card");

    // THE SPEND, through the countdown's own function: a hovered card spends nothing.
    at_centre(&card);
    assert!(app.get_toast_blocked());
    assert_eq!(
        crate::operation_notices::toast_spend(10_000, 5_000, app.get_toast_blocked()),
        10_000,
        "five seconds under the pointer cost the offer nothing"
    );

    // A HIDDEN card is not hovered: the body TouchArea is gated on `toastcard.hot`, so a card that
    // has gone leaves no latch behind to freeze the NEXT one for ever (the L22/L43 shape).
    app.set_toast_show(false);
    at_centre(&card);
    assert!(!app.get_toast_blocked(), "no card, nothing to hover");
    assert_eq!(
        crate::operation_notices::toast_spend(10_000, 5_000, app.get_toast_blocked()),
        5_000,
        "…and an unblocked countdown spends real elapsed milliseconds"
    );
    app.set_toast_bulk_ask(false);
    app.set_toast_recover(false);
}

/// v1.0.0-rc (queue item 30, sheet 2.3a — §1.A + §1.C) — **THE QUESTION KEEPS ITS OWN CLOCK, AND
/// WHATEVER DISPLACES IT SAYS SO.**
///
/// Two halves of one raiser pair, so one row. (a) `show_ask_toast` is the only door that sets a
/// linger the notice clamp does not touch: the 10 s cap is for NOTICES (v0.8.155 ruling 2), and a
/// QUESTION about N photographs is paced by the person reading it (owner ruling 2.3a). (b) the two
/// DISPLACEMENT teardowns — a newer transient here, `step_notifs`' logged raise in the sibling row
/// below — name the question they killed on a second line of their own card. Today it dies in
/// silence: the user pressed 5 with 40 photos selected, a scan landed, and nothing was rated with
/// nothing said.
///
/// The ABSENCES are asserted here too, because they are the design: a newer QUESTION is not a
/// cancellation notice (it says so by being a question), and a DISMISSAL — the ×, Esc, [No], the
/// bell, Clear-all — is a silent No, which is what the "teardown writes no sentence" assert pins.
///
/// FALSIFIER (L28): give `show_ask_toast` the `ms.min(TOAST_MS_MAX)` clamp its sibling has and the
/// first assert reads `left: 10000 right: 20000`; drop the composition from `show_transient_toast`
/// and the two-line assert reads `left: "Path copied"`; move the composition INTO
/// `support::clear_bulk_ask` and the silent-dismissal assert reddens; make that function report the
/// arming FLAG instead of the capture and the `[Yes]`-shaped assert at the end reddens.
#[test]
fn the_ask_keeps_its_own_linger_and_a_displacement_names_the_question_it_killed() {
    use std::cell::Cell;
    let app = boot();
    let tcu = Cell::new(true);
    let tleft = Cell::new(0i32);

    // ── (1) the ask's own linger, through the PRODUCTION raiser (never by writing the property).
    crate::show_ask_toast(&app, &tcu, &tleft, "Rate all 12 photos 3\u{2605}?");
    assert_eq!(
        tleft.get(),
        crate::support::ASK_MS,
        "the question keeps its own linger — the notice clamp does not reach it"
    );
    assert_eq!(crate::support::ASK_MS, 20_000, "the ruled 20 s (owner, 2.3a)");
    assert_eq!(
        crate::support::ASK_MS.min(crate::support::TOAST_MS_MAX),
        crate::support::TOAST_MS_MAX,
        "…which is the whole point: the clamp every notice is held to WOULD shorten this one"
    );
    assert_eq!(app.get_toast_text().as_str(), "Rate all 12 photos 3\u{2605}?");
    assert_eq!(app.get_toast_kind(), 0, "the same informational card — one card write, two lingers");
    assert!(app.get_toast_show());
    assert!(!tcu.get(), "a raised question is not a counted event (Y43)");

    // ── (2) …and the clamp still holds for NOTICES, in both directions.
    crate::show_transient_toast(&app, &tcu, &tleft, "Path copied", 5_000);
    assert_eq!(tleft.get(), 5_000, "a notice under the cap keeps what it asked for");
    crate::show_transient_toast(&app, &tcu, &tleft, "Path copied", 60_000);
    assert_eq!(tleft.get(), crate::support::TOAST_MS_MAX, "…and one over it is clamped");

    // The ask, armed the way `bulk_rate_request` arms it: raise FIRST, capture SECOND (F-P5 rule 1).
    let arm = |stars: i32, n: usize| {
        crate::show_ask_toast(&app, &tcu, &tleft, &crate::support::bulk_rate_ask(n, stars));
        crate::support::arm_bulk_ask(
            &app,
            crate::support::BulkAsk {
                stars,
                targets: (0..n).collect(),
                select_gen: 1,
                generation: 1,
                dir: "D:/A".into(),
                via: crate::support::BulkArmSource::Keys,
            },
        );
    };

    // ── (3) THE DISPLACEMENT: a newer transient takes the card and names what it killed.
    arm(3, 12);
    crate::show_transient_toast(&app, &tcu, &tleft, "Path copied", 5_000);
    assert_eq!(
        app.get_toast_text().as_str(),
        "Path copied\nRating question cancelled — the 12 photos are unchanged",
        "the notice rides the displacing card, on its own second line"
    );
    assert!(!app.get_toast_bulk_ask(), "…and the question is gone, flag and all");
    assert_eq!(crate::support::take_bulk_ask(), None, "…subject included");

    // stars 0 is a CLEAR, and n == 1 is one photograph — the composer's other two states, reached
    // through the same production path rather than by calling it directly.
    arm(0, 12);
    crate::show_transient_toast(&app, &tcu, &tleft, "Path copied", 5_000);
    assert_eq!(
        app.get_toast_text().as_str(),
        "Path copied\nClear-rating question cancelled — the 12 photos are unchanged",
        "a clear-rating question cancels as a clear-rating question"
    );
    arm(3, 1);
    crate::show_transient_toast(&app, &tcu, &tleft, "Path copied", 5_000);
    assert_eq!(
        app.get_toast_text().as_str(),
        "Path copied\nRating question cancelled — the photo is unchanged",
        "one photograph is not \"1 photos\""
    );

    // ── (4) ABSENCE: a newer QUESTION supersedes an older one and says so by BEING a question.
    arm(3, 12);
    crate::show_ask_toast(&app, &tcu, &tleft, "Rate all 12 photos 5\u{2605}?");
    assert_eq!(
        app.get_toast_text().as_str(),
        "Rate all 12 photos 5\u{2605}?",
        "4 then 5 reads as the new question and nothing else"
    );
    assert_eq!(tleft.get(), crate::support::ASK_MS, "…with the question's linger, not a notice's");

    // ── (5) ABSENCE: a DISMISSAL is a silent No. This is the × / Esc / [No] / bell / Clear-all
    //        path — `support::clear_bulk_ask` — and it must write no sentence anywhere.
    arm(3, 12);
    let before = app.get_toast_text().to_string();
    let killed = crate::support::clear_bulk_ask(&app);
    assert!(killed.is_some(), "the ONE teardown reports the capture it cleared");
    assert_eq!(
        app.get_toast_text().as_str(),
        before,
        "a dismissal says nothing — the notice belongs to the two DISPLACEMENT raisers, not to the \
         teardown every dismissal shares (L18: one verb, and that verb is a silent No)"
    );
    assert!(!app.get_toast_bulk_ask());

    // ── (6) THE [Yes] SHAPE: the capture is taken first, and its own dismissal must not report a
    //        cancellation. The CAPTURE is the test, not the arming flag.
    arm(5, 3);
    assert_eq!(
        crate::support::take_bulk_ask().map(|a| a.stars),
        Some(5),
        "[Yes] takes the capture before it dismisses (photo_marks.rs on_bulk_rate_yes)"
    );
    assert!(app.get_toast_bulk_ask(), "…and the flag is still up: that is the state its dismiss runs from");
    assert!(
        crate::support::clear_bulk_ask(&app).is_none(),
        "so the teardown reports NOTHING to cancel — a Yes that applied 3 photos must never also \
         say the question was cancelled"
    );
    app.set_toast_show(false);
}

/// v1.0.0-rc (queue item 30, §1.C) — **THE SECOND DISPLACEMENT SITE: THE TICK'S LOGGED RAISE.**
///
/// `show_transient_toast` is the raiser every non-logged site uses; `step_notifs` is the other one,
/// and a scan landing is exactly the event that kills a question the photographer is still reading.
/// The card carries the notice; the LOG ROW does not — the row IS the event, and the cancellation is
/// a fact about the card, not about the scan.
///
/// It also pins the TIMEOUT's absence: an ask that reaches 20 s is still a silent No (§1.G, on the
/// veto list), so the card hides with no clause added.
///
/// FALSIFIER (L28): drop the composition from the tick's raise and the two-line assert reads
/// `left: "Scan finished"`; compose the LOG entry as well and the log-row assert reddens; add the
/// clause at the timeout teardown and the last block reddens.
#[test]
fn a_logged_event_that_displaces_the_question_names_it_and_the_log_row_does_not() {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    let now = Instant::now();
    let cur_dir = RefCell::new(String::new()); // empty ⇒ no open-folder heartbeat (no disk I/O)
    let live_dir = RefCell::new(String::new());
    let sel_slot: Mutex<Option<crate::support::OpResult>> = Mutex::new(None);
    let pending: RefCell<Vec<crate::tick::NotifEntry>> = RefCell::new(Vec::new());
    let log: RefCell<VecDeque<crate::tick::NotifEntry>> = RefCell::new(VecDeque::new());
    let (unread, toast_left, refresh) = (Cell::new(0i32), Cell::new(0i32), Cell::new(0u32));
    let toast_prev: Cell<Option<Instant>> = Cell::new(None);
    let model = slint::VecModel::<ui::NotifRow>::default();
    let busy = std::sync::atomic::AtomicBool::new(false);
    let toast_dir = RefCell::new(String::new());
    let counts_unread = Cell::new(false);
    let tick = |at: Instant| {
        crate::operation_notices::step_notifs(
            &app, at, &cur_dir, &live_dir, &sel_slot, &pending, &log, &unread, &toast_left,
            &refresh, &model, &busy, &toast_dir, &counts_unread, &toast_prev,
            &RefCell::new(crate::support::FileHistory::default()), &|| None,
        );
    };
    let arm = |stars: i32, n: usize| {
        crate::show_ask_toast(&app, &counts_unread, &toast_left, &crate::support::bulk_rate_ask(n, stars));
        crate::support::arm_bulk_ask(
            &app,
            crate::support::BulkAsk {
                stars,
                targets: (0..n).collect(),
                select_gen: 1,
                generation: 1,
                dir: "D:/A".into(),
                via: crate::support::BulkArmSource::Keys,
            },
        );
    };

    // ── (1) a logged event lands over a live question.
    arm(3, 12);
    pending.borrow_mut().push(crate::tick::NotifEntry::info("Scan finished", now));
    tick(now);
    assert_eq!(
        app.get_toast_text().as_str(),
        "Scan finished\nRating question cancelled — the 12 photos are unchanged",
        "the tick's raiser is the second displacement site and carries the same notice"
    );
    assert!(!app.get_toast_bulk_ask());
    assert_eq!(crate::support::take_bulk_ask(), None);
    assert_eq!(
        log.borrow().front().map(|e| e.text.clone()).unwrap_or_default(),
        "Scan finished",
        "the LOGGED row is the event itself — the cancellation is a fact about the card"
    );

    // ── (2) the TIMEOUT stays a silent No: the card hides, no clause is written anywhere.
    arm(3, 12);
    let question = app.get_toast_text().to_string();
    assert_eq!(toast_left.get(), crate::support::ASK_MS);
    tick(now); // seed toast_prev with a known Instant
    tick(now + Duration::from_millis(crate::support::ASK_MS as u64 + 1_000));
    assert!(!app.get_toast_show(), "20 s of wall clock and the card is gone");
    assert_eq!(app.get_toast_text().as_str(), question, "…with the question's own words unchanged");
    assert_eq!(crate::support::take_bulk_ask(), None, "the timeout is still a No, subject and all");
}

/// THE PHOTO VIEW'S EXPORT AND ITS "SHOW" (the owner's list of 6 December 2026, line 6: "when every file you chose was
/// skipped, so that no export folder was made, 'Show' still offers a folder that does not exist"; the photo view's case,
/// known issues O5): the photo view makes its export folder before its first photo, so the folder is missing after a
/// run only when it could not be made. A person exports in a folder where a file named `export` stands in its place: the
/// run writes nothing, and its notice offers no "Show" (before: "Show" on `<folder>/export`, which is not a folder). A
/// run that wrote a file still offers "Show" on its export folder (passing before and after).
///
/// FALSIFIER (run red): `operation_notices.rs`, `export_show_origin`: `first` whatever `first_there` says, the origin
/// always the run's folder as before ("no Show").
#[test]
fn the_photo_view_s_export_offers_show_only_on_an_export_folder_that_is_there() {
    use std::time::Instant;
    let run = |blocked: bool| {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "falcon-notices3-show-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pixels: Vec<u8> = (0..48 * 32 * 3).map(|p| (p * 13 % 256) as u8).collect();
        std::fs::write(dir.join("p000000.jpg"), falcon_decode::encode_jpeg_rgb(&pixels, 48, 32, 90).unwrap()).unwrap();
        if blocked {
            std::fs::write(dir.join(crate::support::EXPORT_SUBFOLDER), b"a generated file in the export folder's place").unwrap();
        }
        let shots = [falcon_decode::Shot {
            id: 0, name: "p000000".into(), has_raw: false, has_jpg: true, raw: None, jpg: Some(dir.join("p000000.jpg")),
            kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        }];
        let progress = crate::support::ExportProgress::default();
        let (msg, fail) = crate::support::export_web_run(
            &dir, &shots, &[1], 1, 1, 320, 80, None, false, &std::collections::HashMap::new(), None,
            falcon_decode::WebFormat::Jpeg, false, crate::support::WebCollide::NotAsked, &progress,
        );
        let d = dir.display().to_string();
        let entry = super::op_result_notification(crate::transfers::web_result(&d, msg, fail), "", false, None, Instant::now());
        let _ = std::fs::remove_dir_all(&dir);
        (entry.reveal_path, dir.join(crate::support::EXPORT_SUBFOLDER).display().to_string(), entry.text)
    };
    let (show, _, text) = run(true);
    assert!(text.starts_with("Export failed"), "the export folder could not be made: {text}");
    assert_eq!(show, "", "no Show on an export folder that is not there");
    let (show, export, text) = run(false);
    assert!(text.starts_with("Exported 1"), "a file written: {text}");
    assert_eq!(show, export, "Show on the export folder that received it");
}

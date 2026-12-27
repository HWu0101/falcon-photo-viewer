use super::*;
use crate::test_rig::hover;
use crate::tipgeom_tests::{boot, panel_seen};

#[test]
fn mac_quit_stops_both_batches_before_waiting_for_marks() {
    let op = AtomicBool::new(false);
    let export = support::ExportProgress::default();
    assert!(defer_mac_quit(&op, &export.cancel, || {
        assert!(op.load(Ordering::Relaxed), "stop after the current file");
        assert!(export.cancel.load(Ordering::Relaxed), "stop the export");
        true
    }));
    assert!(!defer_mac_quit(&op, &export.cancel, || false), "a second quit can proceed");
}

// v0.8.90 (v0.8.89-audit FIX 2+3): the ONE panel-min recorder body, shared by the tick recorder and
// apply_scan's cross-folder pre-flush capture. Pure over its arguments — tested directly.
#[cfg(test)]
mod panel_min_recorder_tests {
    use super::*;

    struct H {
        seen: Cell<(bool, bool, i32)>,
        attrs: RefCell<FolderAttrs>,
        lru: RefCell<Vec<(String, String)>>,
        gen: Cell<u64>,
    }
    impl H {
        fn new() -> H {
            H {
                seen: Cell::new((false, false, support::INFO_VIEW_STANDARD)),
                attrs: RefCell::new(FolderAttrs::default()),
                lru: RefCell::new(Vec::new()),
                gen: Cell::new(10),
            }
        }
        fn record(&self, cur: (bool, bool, i32), cap: usize, dir: &str, json: bool) {
            record_panel_min_toggle(cur, cap, &self.seen, dir, json, &self.attrs, &self.lru, &self.gen);
        }
    }

    /// FIX 2: a journal-folder toggle records the attr AND bumps sel_gen — the signal BOTH flush
    /// gates read, so the toggle reaches disk on the existing ~250 ms-quiescence / 1 s-periodic
    /// cadence (pre-v0.8.90 the attr write bumped nothing and only the ~15 s backstop caught it).
    #[test]
    fn json_folder_toggle_bumps_sel_gen() {
        let h = H::new();
        h.record((true, false, support::INFO_VIEW_STANDARD), 10, "D:\\shoot", true);
        assert_eq!(h.attrs.borrow().panel_min, Some((true, false, support::INFO_VIEW_STANDARD)), "journal folder → attr");
        assert_eq!(h.gen.get(), 11, "FIX 2: the toggle trips the flush gates' dirty signal");
        assert_eq!(h.seen.get(), (true, false, support::INFO_VIEW_STANDARD), "observation reseeds");
        assert!(h.lru.borrow().is_empty(), "journal folder consumes no MRU slot");
        // no change → per-tick no-op (no re-bump, no rewrite)
        h.record((true, false, support::INFO_VIEW_STANDARD), 10, "D:\\shoot", true);
        assert_eq!(h.gen.get(), 11, "unchanged pair never re-bumps");
    }

    /// A non-journal folder records into the capped settings MRU — persisted by build_settings' own
    /// 1 s dirty compare, so NO sel_gen bump (a selection flush would be a pointless no-op there).
    #[test]
    fn mru_folder_toggle_skips_sel_gen() {
        let h = H::new();
        h.record((false, true, support::INFO_VIEW_STANDARD), 10, "D:\\other", false);
        assert_eq!(h.gen.get(), 10, "MRU route leaves the selection dirty signal alone");
        assert_eq!(h.attrs.borrow().panel_min, None);
        assert_eq!(
            h.lru.borrow().first().map(|(d, v)| (d.clone(), v.clone())),
            Some(("D:\\other".to_string(), encode_panel_min(false, true, support::INFO_VIEW_STANDARD))),
            "v0.8.138 (X3): the MRU token is the 3-char form the moment this build writes one",
        );
    }

    /// cap 0 (memory off) and the empty-dir state observe (reseed `seen`) but record NOTHING —
    /// byte-identical to the pre-extraction v0.8.89 inline recorder's gating.
    #[test]
    fn cap_zero_and_empty_dir_record_nothing() {
        let h = H::new();
        h.record((true, true, support::INFO_VIEW_STANDARD), 0, "D:\\shoot", true);
        assert_eq!(h.seen.get(), (true, true, support::INFO_VIEW_STANDARD), "still observed (a later cap-on toggle diffs from here)");
        assert_eq!(h.attrs.borrow().panel_min, None);
        assert!(h.lru.borrow().is_empty());
        assert_eq!(h.gen.get(), 10);
        let h = H::new();
        h.record((true, true, support::INFO_VIEW_STANDARD), 10, "", false);
        assert_eq!(h.seen.get(), (true, true, support::INFO_VIEW_STANDARD));
        assert!(h.lru.borrow().is_empty());
        assert_eq!(h.gen.get(), 10);
    }
}

/// 1.1.0 (Codex R1): A PANEL CHANGE IN THE LAST FRAME REACHES BOTH QUIT SAVES. The recorder is a
/// deferred tick observer and the quit gets no further tick, so the shutdown's SaveSettings step runs
/// it once before the two snapshots (`the_quit_captures_a_last_frame_panel_change_before_both_snapshots`
/// checks the shutdown order). This row drives that call, with the shutdown's inputs, on both routes and
/// with no tick in between:
/// - a journal folder: without the capture, B1's final review flush skips the file as unchanged;
///   with it, the flush writes the new arrangement;
/// - any other folder: the settings MRU (`panel_folders`) gains the arrangement, so the settings
///   snapshot is no longer equal to the last save.
///
/// FALSIFIER (L28): in `settings_quit::record_panel_min_toggle`, drop the `folder_attrs…panel_min = Some(…)`
/// write and the journal route's "with the capture" assert reddens (the flush stays skipped); drop the
/// `lru_upsert` and the settings route's MRU assert reddens. The order row
/// (`the_quit_captures_a_last_frame_panel_change_before_both_snapshots`) covers the step that makes the call.
#[test]
fn a_last_frame_panel_change_reaches_both_quit_saves() {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    let app = boot();
    let cap = crate::support::eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize;
    assert!(cap > 0, "precondition: folder memory is on by default");
    // The shutdown's capture, exactly as the SaveSettings arm calls it.
    let quit_capture = |pms: &Cell<(bool, bool, i32)>, dir: &str, json: bool, attrs: &RefCell<crate::support::FolderAttrs>,
                        lru: &RefCell<Vec<(String, String)>>, gen: &Cell<u64>| {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            crate::support::eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize,
            pms, dir, json, attrs, lru, gen,
        );
    };

    // ── The journal route: the folder has a review file, so the arrangement lives in its attrs.
    let dir = "C:/rig/r1-quit-journal";
    let pms = panel_seen();
    crate::photo_details::reseed_panel_min_seen(&app, &pms); // the folder open seeded the recorder
    let map = BTreeMap::from([("IMG_1".to_string(), crate::support::Sel { rating: 4, ..Default::default() })]);
    let rotations = BTreeMap::new();
    let attrs = RefCell::new(crate::support::FolderAttrs::default());
    let lru = RefCell::new(Vec::new());
    let gen = Cell::new(0u64);
    let baseline = RefCell::new(crate::support::Baseline::from(crate::support::selection_dirty_json(&map, &rotations, &attrs.borrow())));
    let min = !app.get_info_min();
    app.set_info_min(min); // the user parks the Info panel in the final frame; no tick follows
    let flush = |written: &RefCell<Option<Vec<u8>>>| {
        crate::support::final_review_flush(std::path::Path::new(dir), &map, &rotations, &attrs.borrow(), &baseline,
            |_, bytes| { *written.borrow_mut() = Some(bytes); Ok(()) })
    };
    let written = RefCell::new(None);
    assert_eq!(flush(&written), Ok(false), "precondition: without the capture, the change reaches no snapshot");
    quit_capture(&pms, dir, true, &attrs, &lru, &gen);
    assert_eq!(flush(&written), Ok(true), "with the capture, the final review flush writes the new arrangement");
    let file: crate::support::SelectionFile =
        serde_json::from_slice(written.borrow().as_deref().expect("the bytes the flush enqueued")).expect("a review file");
    assert_eq!(file.info_min, Some(min), "the written file holds the last frame's Info panel state");
    assert!(lru.borrow().is_empty(), "a journal folder keeps its arrangement in the file, not the settings MRU");

    // ── The settings route: no review file, so the arrangement rides the settings MRU.
    let dir = "C:/rig/r1-quit-settings";
    let pms = panel_seen();
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    let attrs = RefCell::new(crate::support::FolderAttrs::default());
    let lru = RefCell::new(Vec::<(String, String)>::new());
    let gen = Cell::new(0u64);
    let km: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let snapshot = |lru: &[(String, String)]| crate::support::build_settings(
        &app, true, true, &km, dir, "", &[], &[], "name.asc", &[], lru,
        &BTreeMap::new(), false, crate::support::INFO_VIEW_STANDARD,
    );
    let last_save = serde_json::to_string_pretty(&snapshot(&lru.borrow())).expect("settings serialize");
    let raw = !app.get_raw_min();
    app.set_raw_min(raw); // the user parks the RAW panel in the final frame; no tick follows
    assert!(snapshot(&lru.borrow()).panel_folders.is_empty(), "precondition: without the capture, the MRU is unchanged");
    quit_capture(&pms, dir, false, &attrs, &lru, &gen);
    let s = snapshot(&lru.borrow());
    let saved = s.panel_folders.iter().find(|(d, _)| d == dir).map(|(_, v)| crate::support::decode_panel_min(v));
    assert_eq!(saved, Some(Some((app.get_info_min(), raw, app.get_info_view()))), "the MRU holds the last frame's arrangement");
    assert!(crate::support::settings_final_save_needed(&last_save, &s, None), "so the final settings save writes it");
    assert_eq!((attrs.borrow().panel_min, gen.get()), (None, 0), "a plain folder's attrs and generation stay untouched");
}

/// v0.8.122 (M1 = the v0.8.121 verify's S2 finding): **an abandoned rebind never reaches
/// settings.json — on EVERY quit route, including "Close anyway".**
///
/// A BASIC-shortcuts rebind live-commits into the keymap the moment it is captured; the section's
/// Save is just a re-lock and every dismiss gesture reverts (L18). v0.8.121/F2 hung that revert off
/// `on_close_requested`'s Quit arm — one of FOUR routes to `quit_event_loop`. The rotation
/// reminder's "Close anyway" button (`on_reminder_close_anyway`), the tick's quit-when-idle after a
/// file op finishes, and the force-quit second × all call `quit_event_loop` DIRECTLY, so the repro
/// "rotate → Settings → Edit → rebind → × → reminder → Close anyway" walked straight past it and
/// the shutdown flush persisted the rebind the user had just abandoned.
///
/// v0.8.122 converges the revert at the post-`app.run()` tail, now the shared save sequence
/// (`settings_quit::save_sequence`), immediately above the `build_settings` call it protects. THAT ORDERING is what this row measures, on the two real
/// functions in the real order: `revert_staged_edits` then `build_settings`, with the abandoned
/// rebind asserted absent from the `Settings` record that `save_settings` writes.
///
/// (The four routes themselves are Slint callbacks + `app.run()`, which no rig can install or
/// drive; `support::close_request_action`'s own table pins the disposition half, and the
/// convergence is what removes the need to enumerate them at all — the tail is the single point
/// every route passes through.)
///
/// FALSIFIER (L28): delete the `if app.get_basics_edit()` arm from `revert_staged_edits` (i.e. the
/// pre-v0.8.122 shape as reached from "Close anyway", where nothing reverted) and block 1 reddens
/// with the abandoned key still in `Settings::keybinds`; drop `app.set_basics_edit(false)` and
/// block 2 reddens; make the revert unconditional and block 3 reddens — a rebind the user SAVED
/// (edit mode already closed) must survive a quit, which is the difference between a revert and a
/// data-loss bug.
#[test]
fn quitting_mid_rebind_never_persists_the_abandoned_key() {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, HashMap};
    use std::rc::Rc;

    let app = boot();
    let keymap: Rc<RefCell<HashMap<String, String>>> = Rc::new(RefCell::new(HashMap::new()));
    let capturing: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let bind_conflict: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(None));
    let keybind_model = Rc::new(slint::VecModel::<ui::KeybindRow>::default());
    let basic_model = Rc::new(slint::VecModel::<ui::KeybindRow>::default());
    // The shipped defaults, as `main` seeds them: "next" is Right.
    for (id, _, d) in crate::BASIC_ACTIONS {
        keymap.borrow_mut().insert((*id).to_string(), (*d).to_string());
    }
    // Edit-press: the section snapshots what the user could see, then unlocks.
    let snap: Rc<RefCell<Vec<(String, String)>>> =
        Rc::new(RefCell::new(crate::basics_snapshot(&keymap.borrow())));
    app.set_basics_edit(true);
    // …the user captures a new key for "Next photo". It is LIVE in the keymap from this instant —
    // that is what makes an unreverted quit a persistence bug rather than a cosmetic one.
    keymap.borrow_mut().insert("next".into(), "q".into());

    let persisted = |km: &HashMap<String, String>| -> BTreeMap<String, String> {
        crate::support::build_settings(
            &app, false, true, km, "", "", &[], &[], "", &[], &[], &BTreeMap::new(), false,
            crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
        )
        .keybinds
    };
    assert_eq!(
        persisted(&keymap.borrow()).get("next").map(String::as_str),
        Some("q"),
        "setup: the staged rebind really is live in the record the shutdown flush writes"
    );

    // ── the quit. This is the save sequence's order, verbatim: revert, THEN snapshot. ──
    crate::settings_quit::revert_staged_edits(
        &app,
        &keymap,
        &snap,
        &capturing,
        &bind_conflict,
        &keybind_model,
        &basic_model,
    );
    let out = persisted(&keymap.borrow());

    // ── (1) the abandoned rebind is NOT in what gets written ──
    assert_eq!(
        out.get("next").map(String::as_str),
        Some("Right"),
        "an abandoned rebind must never reach settings.json — this is the \"Close anyway\" repro"
    );
    assert!(
        !out.values().any(|v| v == "q"),
        "…and no other basic action quietly inherited it either"
    );

    // ── (2) …and the section is out of edit mode, so a relaunch does not resume mid-edit ──
    assert!(!app.get_basics_edit(), "the staged edit is closed, not merely rolled back");

    // ── (3) a COMMITTED rebind survives the same quit (Save already re-locked the section) ──
    keymap.borrow_mut().insert("next".into(), "q".into());
    assert!(!app.get_basics_edit());
    crate::settings_quit::revert_staged_edits(
        &app,
        &keymap,
        &snap,
        &capturing,
        &bind_conflict,
        &keybind_model,
        &basic_model,
    );
    assert_eq!(
        persisted(&keymap.borrow()).get("next").map(String::as_str),
        Some("q"),
        "a SAVED rebind is the user's decision — quitting must persist it, not undo it"
    );
}

/// v1.0.0-rc (queue item 33, §2 R5 — OWNER RULING 2.4b) — **EACH FOLD HEADER SAYS HOW MANY OF ITS
/// OWN LEVERS ARE OFF THEIR DEFAULT.**
///
/// The 08-12 F5-4 finding: the fold's header was a literal and the fold resets closed on every
/// open, so a lever flipped weeks ago had ZERO on-screen trace in the state the section is always
/// in. The suffix is STATE-DERIVED (ledger L20) and it is part of the header's own `Text` — not a
/// chip, which is this app's grammar for a value you can act on (L8).
///
/// Driven through the REAL publisher, `settings_quit::step_dev_fold_counts`, so the row measures the whole
/// chain the app runs: live property → `support::DevLevers` → `dev_fold_counts` against
/// `Settings::default()` → the published int → the rendered string.
///
/// FALSIFIER (L28): make either header text a literal again and its "· N changed" assertion fails
/// while the plain-name assertion still passes; count `direct_bulk_rating` into the LEGACY side of
/// `dev_fold_counts` and block (2) fails on both headers at once; count Simulate VRAM (set
/// `sim-vram-gb` and re-run the step) and block (4) fails.
#[test]
fn the_two_developer_folds_carry_their_own_change_counts() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    let seen = |t: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t).count()
    };

    // ── (1) A FRESH INSTALL HAS NOTHING TO ANNOUNCE. The properties are born at the defaults the
    //        markup declares, and the step confirms it against `Settings::default()`.
    crate::settings_quit::step_dev_fold_counts(&app);
    hover(&app, 600.0, 300.0);
    assert_eq!((app.get_dev_advanced_changed(), app.get_dev_legacy_changed()), (0, 0));
    assert_eq!(seen("Advanced"), 1, "the plain name, with no suffix at all");
    assert_eq!(seen("Legacy"), 1, "…and the same for its twin");

    // ── (2) TWO ADVANCED LEVERS — the owner's own laptop state.
    app.set_direct_bulk_rating(true);
    app.set_film_cone_deg(30);
    crate::settings_quit::step_dev_fold_counts(&app);
    hover(&app, 600.0, 300.0);
    assert_eq!(seen("Advanced (2 changed)"), 1, "the header counts its OWN fold's levers");
    assert_eq!(seen("Advanced"), 0, "…and the plain name is gone, not joined by a second Text");
    assert_eq!(seen("Legacy"), 1, "…while the other fold, unchanged, still reads plainly");

    // ── (3) AND THE OTHER SIDE, independently.
    app.set_pool18(false);
    crate::settings_quit::step_dev_fold_counts(&app);
    hover(&app, 600.0, 300.0);
    assert_eq!(seen("Legacy (1 changed)"), 1, "one engine lever off its default, counted once");
    assert_eq!(seen("Advanced (2 changed)"), 1, "…with the first fold's count untouched");

    // ── (4) WHAT IS NOT COUNTED, AND WHY. Simulate VRAM and the posture benchmark are not
    //        persisted — `build_settings` builds no field from either — and "N changed" is a claim
    //        about what survives a restart. A diagnostic the next launch forgets would make the
    //        badge lie the moment the app reopens.
    app.set_sim_vram_gb(4);
    crate::settings_quit::step_dev_fold_counts(&app);
    hover(&app, 600.0, 300.0);
    assert_eq!(
        seen("Advanced (2 changed)"),
        1,
        "Simulate VRAM is a session diagnostic, not a persisted lever — it must not move the badge"
    );

    // ── (5) THE COUNT SURVIVES THE FOLD BEING CLOSED, which is the entire point: the header is
    //        the only trace a non-default lever has in the state a fresh start opens Settings in.
    assert!(!app.get_dev_advanced_open() && !app.get_dev_legacy_open(), "both folds are shut");
    assert_eq!(seen("Direct bulk rating (no ask)"), 0, "the lever itself is unmounted…");
    assert_eq!(seen("Advanced (2 changed)"), 1, "…and its header still says so");
    app.set_settings_open(false);
}

/// 1.1.0 (Codex R1): THE QUIT CAPTURES A LAST-FRAME PANEL CHANGE BEFORE BOTH SNAPSHOTS. The
/// shutdown's SaveSettings step runs the panel recorder (a last-frame Info/RAW minimise or
/// Info-view change), so it must run before FlushSelection for the journal's attrs to carry the
/// change too. This test checks that order in the shutdown's own step list. What the capture does
/// on each route is `a_last_frame_panel_change_reaches_both_quit_saves`.
///
/// FALSIFIER (L28): swap SaveSettings and FlushSelection in `support::graceful_shutdown_steps`.
#[test]
fn the_quit_captures_a_last_frame_panel_change_before_both_snapshots() {
    let mut order = Vec::new();
    support::graceful_shutdown_steps(false, &mut |st| order.push(st));
    let at = |st: support::ShutdownStep| order.iter().position(|s| *s == st).expect("the step runs");
    assert!(at(support::ShutdownStep::SaveSettings) < at(support::ShutdownStep::FlushSelection),
        "the capture in SaveSettings precedes the journal's snapshot");
}

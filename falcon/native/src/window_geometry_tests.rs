//! Tests of `window_geometry.rs`, mounted from it as `tests`: the saved window rectangle and the Mac round's pure
//! cores.
use super::*;

#[cfg(test)]
mod wingeom_tests {
    use super::*;

    const PRIMARY: (i32, i32, u32, u32) = (0, 0, 2560, 1440);
    const LEFT_4K: (i32, i32, u32, u32) = (-3840, -400, 3840, 2160); // a second monitor left of primary

    #[test]
    fn rect_on_a_live_monitor_is_usable() {
        assert!(saved_rect_usable(100, 100, 1440, 900, &[PRIMARY]));
        assert!(saved_rect_usable(-2000, 0, 1440, 900, &[PRIMARY, LEFT_4K]), "second monitor counts");
        // Windows maximized rects sit at slightly negative offsets — still on-screen
        assert!(saved_rect_usable(-8, -8, 2576, 1456, &[PRIMARY]));
    }

    #[test]
    fn rect_on_an_unplugged_monitor_is_rejected() {
        // saved on the left 4K, which is now gone → fall back to default placement
        assert!(!saved_rect_usable(-2000, 0, 1440, 900, &[PRIMARY]));
    }

    #[test]
    fn unreachable_title_bar_is_rejected() {
        // body intersects but the whole top-44px band is above every screen → user can't drag it back
        assert!(!saved_rect_usable(100, -900, 1440, 1000, &[PRIMARY]));
        // barely-visible sliver (less than 120px horizontal overlap) is as good as lost
        assert!(!saved_rect_usable(2560 - 60, 100, 1440, 900, &[PRIMARY]));
    }

    #[test]
    fn degenerate_inputs_are_rejected() {
        assert!(!saved_rect_usable(0, 0, 100, 900, &[PRIMARY]), "sub-200px width = corrupt");
        assert!(!saved_rect_usable(0, 0, 1440, 40000, &[PRIMARY]), "absurd height = corrupt");
        assert!(!saved_rect_usable(0, 0, 1440, 900, &[]), "no monitors enumerable → never usable");
    }

    /// v0.9.21 (item 4): the platform-split restore decision. Windows stays strict (empty list =
    /// deny); macOS trusts a SANE rect when nothing is enumerable pre-show and defers validation;
    /// with real monitors both platforms behave identically; the sanity gate always denies first.
    #[test]
    fn restore_decision_platform_split() {
        use RestoreDecision::*;
        // Empty enumeration: Windows denies, macOS trusts-with-deferred-validation.
        assert_eq!(restore_decision(false, &[], 100, 100, 1440, 900), Deny);
        assert_eq!(restore_decision(true, &[], 100, 100, 1440, 900), ApplyUnvalidated);
        // A corrupt rect is denied on BOTH platforms before any trust applies.
        assert_eq!(restore_decision(true, &[], 0, 0, 100, 900), Deny, "sub-200px w never trusted");
        assert_eq!(restore_decision(true, &[], 0, 0, 1440, 40000), Deny, "absurd h never trusted");
        // With real monitors the platforms agree: usable applies, off-screen denies.
        assert_eq!(restore_decision(true, &[PRIMARY], 100, 100, 1440, 900), Apply);
        assert_eq!(restore_decision(false, &[PRIMARY], 100, 100, 1440, 900), Apply);
        assert_eq!(restore_decision(true, &[PRIMARY], -2000, 0, 1440, 900), Deny);
        assert_eq!(restore_decision(false, &[PRIMARY], -2000, 0, 1440, 900), Deny);
        // The sanity helper itself.
        assert!(saved_rect_sane(200, 200) && saved_rect_sane(32768, 32768));
        assert!(!saved_rect_sane(199, 900) && !saved_rect_sane(900, 32769));
    }

    /// v0.9.59 (OWNER RULING 08-02 — ⌘Q): the safe-boundary barrier actually WAITS, and it is
    /// actually BOUNDED. ⌘Q exits the loop immediately; this is what stops the process from tearing
    /// a copy/move/export worker off mid-file on the way out, without ever wedging exit.
    /// FALSIFIER: delete the `while busy.load(..)` loop from `await_file_op_boundary` (return true
    /// once the early-out is passed) — row 2's "it waited for the worker" assert reddens, and row 3
    /// reddens on both the returned value and the elapsed time.
    #[test]
    fn await_file_op_boundary_waits_for_the_worker_but_never_forever() {
        use std::sync::atomic::AtomicBool;
        use std::time::{Duration, Instant};
        // 1) Nothing running: instant true, no waiting, no log noise.
        let idle = AtomicBool::new(false);
        let t = Instant::now();
        assert!(await_file_op_boundary(&idle, Duration::from_secs(5)));
        if cfg!(windows) {
            assert!(t.elapsed() < Duration::from_millis(200), "an idle app must not wait at all");
        }

        // 2) A worker that finishes: the barrier waits for IT, then proceeds.
        let busy = std::sync::Arc::new(AtomicBool::new(true));
        let worker = busy.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            worker.store(false, Ordering::Relaxed);
        });
        let t = Instant::now();
        assert!(await_file_op_boundary(&busy, Duration::from_secs(5)), "it reached the boundary");
        if cfg!(windows) {
            let waited = t.elapsed();
            assert!(waited >= Duration::from_millis(100), "it must actually WAIT, waited {waited:?}");
            assert!(waited < Duration::from_secs(4), "…and return as soon as the worker is done");
        }
        assert!(!busy.load(Ordering::Acquire), "the worker reached its boundary before the wait returned");
        h.join().unwrap();

        // 3) A worker that never finishes: bounded, and it says so by returning false.
        let stuck = AtomicBool::new(true);
        let t = Instant::now();
        assert!(!await_file_op_boundary(&stuck, Duration::from_millis(150)), "budget exhausted");
        if cfg!(windows) {
            let waited = t.elapsed();
            assert!(waited >= Duration::from_millis(140), "it honoured the budget, waited {waited:?}");
            assert!(waited < Duration::from_secs(3), "a hung drive can never wedge exit");
        }
    }

    // ── v0.9.60 (WAVE 2): the energy predicates ──────────────────────────────────────────────

    /// v0.9.60 (W2-2): the native-fullscreen poll is 4 Hz at rest and per-tick while a Spaces
    /// transition is in flight. At the 16 ms tick that is 4 AppKit round-trips a second instead of
    /// 62.5, with no change to how fast a real transition settles.
    ///
    /// v0.9.61 (J2): THE RATE ROW NOW SIMULATES THE PRODUCTION LOOP. v0.9.60 counted
    /// `fs_poll_due(t * 16 % FS_POLL_MS, false)` — a modular sawtooth that no caller produces — and
    /// asserted `polls <= 5`, which is satisfied by a poll rate of ONE per second as easily as by
    /// four. The tick's real shape is a RESETTING clock: it polls when `now - last >= FS_POLL_MS`
    /// and then sets `last = now`. Simulated below, over one second of 16 ms ticks, the answer is
    /// exactly 4 — asserted as an equality, so a slower rate fails as loudly as a faster one.
    /// FALSIFIERS (assert granularity): drop the `transition_armed ||` term →
    /// `assert!(fs_poll_due(0, true))` reddens (a live transition would be sampled at 4 Hz); make
    /// the comparison `>` instead of `>=` → `assert!(fs_poll_due(FS_POLL_MS, false), "the window
    /// elapsed")` reddens; change `FS_POLL_MS` to 1000 → `assert_eq!(polls, 4)` reddens with 1;
    /// change it to 16 → the same assert reddens with 62.
    #[test]
    fn fullscreen_polls_at_four_hertz_unless_a_transition_is_in_flight() {
        assert!(!fs_poll_due(0, false), "same tick as the last poll: nothing to ask");
        assert!(!fs_poll_due(FS_POLL_MS - 1, false), "just inside the window");
        assert!(fs_poll_due(FS_POLL_MS, false), "the window elapsed");
        assert!(fs_poll_due(u64::MAX, false), "never polled → poll");
        // Armed: EVERY tick, at any elapsed time — the latch is what the poll resolves.
        assert!(fs_poll_due(0, true));
        assert!(fs_poll_due(16, true));
        // THE PRODUCTION LOOP: 62 ticks of 16 ms = one second, with the clock RESET on every poll,
        // exactly as the tick arm does it. `last = None` is "never polled", the boot state.
        let mut last: Option<u64> = None;
        let mut polls = 0usize;
        for tick in 0..62u64 {
            let now = tick * 16;
            let since = last.map_or(u64::MAX, |l| now - l);
            if fs_poll_due(since, false) {
                polls += 1;
                last = Some(now);
            }
        }
        assert_eq!(polls, 4, "exactly 4 AppKit round-trips in a second of idle ticks, not 62.5");
        // The armed latch is the deliberate exception: every tick, for as long as it is armed.
        let mut armed_polls = 0usize;
        let mut last: Option<u64> = None;
        for tick in 0..62u64 {
            let now = tick * 16;
            let since = last.map_or(u64::MAX, |l| now - l);
            if fs_poll_due(since, true) {
                armed_polls += 1;
                last = Some(now);
            }
        }
        assert_eq!(armed_polls, 62, "an armed transition is resolved at full tick rate");
    }

    /// v0.9.59 (S2 ruling 2): the physical->logical conversion the pre-show restore now applies on
    /// macOS. The tester's actual numbers: a 3052x1732 PHYSICAL rect on a 2.0-scale panel is
    /// 1526x866 POINTS. Feeding Slint the physical value pre-show made AppKit see 3052x1732 points
    /// (4x the panel area) and clamp — the whole of findings §B.
    /// FALSIFIER: drop the `/ s` division in `phys_to_logical_size` (return the raw px as points) —
    /// the first assert reddens with 3052 instead of 1526.
    #[test]
    fn phys_to_logical_size_divides_by_the_backing_scale() {
        let (w, h) = phys_to_logical_size(3052, 1732, 2.0);
        assert!((w - 1526.0).abs() < 1e-3 && (h - 866.0).abs() < 1e-3, "got {w}x{h}, want 1526x866");
        // A 1.0-scale (non-Retina) display is the identity — the Windows-shaped case.
        let (w, h) = phys_to_logical_size(1440, 900, 1.0);
        assert!((w - 1440.0).abs() < 1e-3 && (h - 900.0).abs() < 1e-3);
        // Garbage scales degrade to the identity, never to a wilder number.
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY, 99.0] {
            let (w, h) = phys_to_logical_size(1440, 900, bad);
            assert!((w - 1440.0).abs() < 1e-3 && (h - 900.0).abs() < 1e-3, "scale {bad} must be inert");
        }
    }

    /// v0.9.59 (S2 ruling 4): the FIT predicate the old validator never had. `saved_rect_usable`
    /// answers "does this rect still OVERLAP a live monitor" — a rect twice the screen passes it
    /// trivially, which is why "restored rect valid" was logged over a 4x-oversized window (L30).
    /// This one answers the size half, against the LIVE rect.
    /// FALSIFIER: invert the comparison in `rect_fits_monitor` (`w >= mon_w …`) — the first assert
    /// (a window comfortably inside its screen) reddens.
    #[test]
    fn rect_fits_monitor_catches_the_oversized_live_rect() {
        assert!(rect_fits_monitor(1526, 866, 3024, 1964, 8), "a normal window fits");
        assert!(rect_fits_monitor(3024, 1964, 3024, 1964, 8), "exactly the screen fits");
        assert!(rect_fits_monitor(3028, 1968, 3024, 1964, 8), "within tolerance fits");
        assert!(!rect_fits_monitor(6104, 3464, 3024, 1964, 8), "the 4x pre-show collapse does NOT");
        assert!(!rect_fits_monitor(3040, 1964, 3024, 1964, 8), "past tolerance on ONE axis is enough");
        assert!(rect_fits_monitor(6104, 3464, 0, 0, 8), "an unknown monitor never accuses");
    }

    /// v0.9.62 (B1.4 / S1): A MAXIMIZED RESTORE IS VERIFIED, NEVER RE-SIZED. v0.9.59's post-show
    /// re-assert ran unconditionally, so a window restored maximized was handed its UN-maximize rect
    /// while still flagged maximized — the validator destroying the state it was validating.
    /// FALSIFIER (assert granularity): make `maximize_verdict` return `NotMaximized` for
    /// `(true, true)` → the `"a maximized window is never re-sized"` assert reddens and the S1
    /// defect is back; return `ReIssueZoom` for `(false, false)` → the `"a normal restore falls
    /// through to the size re-assert"` assert reddens and every ordinary restore would maximize
    /// itself; return `Took` for `(true, false)` → the `"a zoom that did not take is re-issued"`
    /// assert reddens and a restored-maximized window silently comes back un-maximized.
    #[test]
    fn a_maximized_restore_is_verified_and_never_resized() {
        assert_eq!(
            maximize_verdict(true, true),
            MaxVerdict::Took,
            "a maximized window is never re-sized"
        );
        assert_eq!(
            maximize_verdict(true, false),
            MaxVerdict::ReIssueZoom,
            "a zoom that did not take is re-issued — as a ZOOM, not a size"
        );
        assert_eq!(
            maximize_verdict(false, true),
            MaxVerdict::Took,
            "the user maximized during validation: still never re-sized"
        );
        assert_eq!(
            maximize_verdict(false, false),
            MaxVerdict::NotMaximized,
            "a normal restore falls through to the size re-assert"
        );
    }

    /// v0.9.62 (B1.5): SHRINK-TO-FIT — the honest answer to "saved on a bigger screen".
    /// FALSIFIER (assert granularity): change `w.min(mon_w)` to `w` in [`shrink_to_fit`] — the
    /// `"the 6K rect comes back inside the laptop panel"` assert reddens with 5120; change the
    /// `mon_w == 0` arm to shrink anyway → the `"unknown monitor changes nothing"` assert reddens
    /// with a 0-wide window.
    #[test]
    fn shrink_to_fit_brings_a_bigger_screens_rect_home() {
        assert_eq!(
            shrink_to_fit(5120, 2880, 3024, 1890),
            (3024, 1890),
            "the 6K rect comes back inside the laptop panel"
        );
        assert_eq!(shrink_to_fit(1526, 866, 3024, 1890), (1526, 866), "a fitting rect is untouched");
        // Per AXIS (C6): a rect too wide but short enough loses only its width.
        assert_eq!(shrink_to_fit(4000, 800, 3024, 1890), (3024, 800));
        assert_eq!(shrink_to_fit(1526, 2400, 3024, 1890), (1526, 1890));
        assert_eq!(shrink_to_fit(5120, 2880, 0, 0), (5120, 2880), "unknown monitor changes nothing");
    }

    /// v0.9.62 (B1.2): PROVENANCE. The ≥95% guard this replaces asked a question about SIZE and got
    /// both directions wrong (a permanent one-way refusal for a user who never maximizes, trivially
    /// disarmed for one who does). The expectation set asks the only question that decides it: did
    /// WE ask for this rect?
    ///
    /// FALSIFIERS (assert granularity): make `place_matches` return `true` when both halves are
    /// `None` → the `"an expectation naming nothing absorbs nothing"` assert reddens; drop the
    /// `pending.remove(i)` (peek instead of consume) → the `"an expectation is consumed once"`
    /// assert reddens (the second arrival would be absorbed too); delete the `retain` TTL line →
    /// the `"an expectation that never landed stops absorbing"` assert reddens; require BOTH halves
    /// to be present in `place_matches` → the `"a size-only request is matched by its size"` assert
    /// reddens.
    #[test]
    fn a_self_placement_is_absorbed_once_and_a_user_move_always_latches() {
        const TOL: i32 = SELF_PLACE_TOL_PX;
        let at = |ms: u64, pos, size, why| PendingPlace { pos, size, why, at_ms: ms };

        // The boot restore names BOTH halves; its arrival is ours.
        let mut v = vec![at(1000, Some((258, 236)), Some((3052, 1732)), PlaceWhy::BootRestore)];
        assert_eq!(
            place_absorb(&mut v, (258, 236, 3052, 1732), TOL, 1050),
            Some(PlaceWhy::BootRestore)
        );
        assert!(v.is_empty(), "an expectation is consumed once, never re-used");
        // …so the SAME rect arriving again is a user event and latches.
        assert_eq!(place_absorb(&mut v, (258, 236, 3052, 1732), TOL, 1060), None);

        // A size-only re-assert says nothing about position: the WM's chosen origin must not
        // stop it matching.
        let mut v = vec![at(0, None, Some((3052, 1732)), PlaceWhy::PostShowReassert)];
        assert_eq!(
            place_absorb(&mut v, (999, -40, 3052, 1732), TOL, 10),
            Some(PlaceWhy::PostShowReassert),
            "a size-only request is matched by its size"
        );

        // A CLAMP is not what we asked for → it latches, which is what B1.5 adopts.
        let mut v = vec![at(0, None, Some((5120, 2880)), PlaceWhy::BootRestore)];
        assert_eq!(place_absorb(&mut v, (0, 0, 3024, 1890), TOL, 10), None, "a clamp is not ours");
        assert_eq!(v.len(), 1, "…and an unmatched expectation is still pending");

        // Within tolerance = the same placement settling (DPI/frame rounding).
        let mut v = vec![at(0, Some((258, 236)), Some((3052, 1732)), PlaceWhy::BootRestore)];
        assert!(place_absorb(&mut v, (258 + TOL, 236 - TOL, 3052, 1732 + TOL as u32), TOL, 10).is_some());
        // …one pixel past it is not.
        let mut v = vec![at(0, Some((258, 236)), Some((3052, 1732)), PlaceWhy::BootRestore)];
        assert!(place_absorb(&mut v, (258 + TOL + 1, 236, 3052, 1732), TOL, 10).is_none());

        // TTL: a request the OS silently dropped must not swallow the user's drag for ever.
        let mut v = vec![at(0, None, Some((1440, 900)), PlaceWhy::OffMonitorReplace)];
        assert_eq!(
            place_absorb(&mut v, (0, 0, 1440, 900), TOL, SELF_PLACE_TTL_MS + 1),
            None,
            "an expectation that never landed stops absorbing"
        );
        assert!(v.is_empty(), "…and is dropped rather than accumulating");

        // An expectation naming neither half could otherwise absorb every event in the session.
        let empty = at(0, None, None, PlaceWhy::OffMonitorReplace);
        assert!(
            !place_matches(&empty, (0, 0, 1, 1), TOL),
            "an expectation naming nothing absorbs nothing"
        );
    }

    /// v0.9.62 (B1.2 / N4): the WINDOWS half of the same layer — it does not exist there. The shared
    /// hook calls `absorb_self_placement` on every platform; off macOS it is a compile-time `false`,
    /// so the Windows latch falls straight through to `latch_gate_advance` with its v0.8.66
    /// semantics untouched. A DIFFERENTIAL row (J1): the same recorded expectation is absorbed on
    /// macOS and ignored off it, so neither platform's arm is taken on trust.
    /// FALSIFIER (assert granularity): make the `#[cfg(not(target_os = "macos"))]` arm return `true`
    /// → this assert reddens on the Windows host, and in the field Windows would stop remembering
    /// its window at all (every event absorbed, nothing ever latched).
    /// SECOND FALSIFIER: delete the `#[cfg(target_os = "macos")]` body's `place_absorb` call (return
    /// `false` unconditionally) → the assert reddens on a Mac host instead.
    #[test]
    fn the_expectation_layer_absorbs_on_mac_and_is_inert_off_it() {
        let rect = (10, 10, 1440, 900);
        expect_self_placement(Some((rect.0, rect.1)), Some((rect.2, rect.3)), PlaceWhy::OffMonitorReplace);
        assert_eq!(
            absorb_self_placement(rect, SELF_PLACE_TOL_PX),
            cfg!(target_os = "macos"),
            "the layer is macOS-only by construction — Windows must reach the shared gate unchanged"
        );
        // Whatever the platform, the set must not be left holding a stale expectation for the next
        // test in this process (macOS consumed it; off macOS nothing ever reads it — clear it).
        SELF_PLACE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn geometry_keys_absent_while_off_and_roundtrip_while_on() {
        // OFF (the default) serializes NO geometry keys — settings.json byte-identical to
        // pre-v0.8.65 (the owner gate: default-state boots write nothing new).
        let j = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!j.contains("remember_geometry"), "OFF must not write the toggle key");
        assert!(!j.contains("win_geom"), "OFF must not write a rect");
        // ON round-trips both fields (maximized flag included).
        let mut s = Settings::default();
        s.remember_geometry = true;
        s.win_geom = Some(SavedWinGeom { x: -8, y: 32, w: 1440, h: 900, max: true, scale: 1.5 });
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.remember_geometry);
        assert_eq!(
            back.win_geom,
            Some(SavedWinGeom { x: -8, y: 32, w: 1440, h: 900, max: true, scale: 1.5 })
        );
        // an old file without the keys → default OFF/None (no migration)
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.remember_geometry);
        assert_eq!(old.win_geom, None);
    }

    /// v0.9.62 (B1.1): a LEGACY rect — one written by any build before this wave — deserializes with
    /// `scale == 0.0`, which is the sentinel the restore reads as "no divisor recorded, take the
    /// pre-v0.9.62 path". The field is `#[serde(default)]`, so an old settings.json still loads.
    /// FALSIFIER (assert granularity): drop the `#[serde(default)]` on `SavedWinGeom::scale` — the
    /// deserialize `.expect` panics and this test reddens; give the field a non-zero default → the
    /// `"a legacy rect carries the no-scale sentinel"` assert reddens and a legacy rect would be
    /// converted by a divisor nobody measured.
    #[test]
    fn a_legacy_saved_rect_loads_with_the_no_scale_sentinel() {
        let legacy: Settings = serde_json::from_str(
            r#"{"remember_geometry":true,"win_geom":{"x":258,"y":236,"w":3052,"h":1732,"max":false}}"#,
        )
        .expect("a pre-v0.9.62 settings.json must still load");
        let g = legacy.win_geom.expect("the rect survives the missing key");
        assert_eq!(g.scale, 0.0, "a legacy rect carries the no-scale sentinel");
        assert_eq!((g.x, g.y, g.w, g.h), (258, 236, 3052, 1732));
        // …and the round-trip of a v0.9.62 record hands the divisor back unchanged.
        let stamped = SavedWinGeom { scale: 2.0, ..g };
        let back: SavedWinGeom =
            serde_json::from_str(&serde_json::to_string(&stamped).unwrap()).unwrap();
        assert_eq!(back.scale, 2.0);
        assert_eq!(phys_to_logical_size(back.w, back.h, back.scale as f64), (1526.0, 866.0));
    }

    /// v0.8.128 (W-5): THE WINDOWS DPI RESTORE ROUND-TRIP.
    ///
    /// The defect, in one line: Slint's winit adapter converts a pre-show `set_size` with
    /// `scale_factor == 1.0` (there is no window yet), so a PHYSICAL rect handed to the restore is
    /// stored as a LOGICAL one and multiplied by the real scale at creation. On the owner's 4 K
    /// @ 150 % display a remembered 2880x1620 window came back asking for 4320x2430 — every launch.
    ///
    /// This pins the whole mechanism as one story: the rect a 150 % session latches, what the
    /// restore must hand Slint for the window to come back the size it was, and the legacy record
    /// that must keep behaving exactly as it did before this version.
    ///
    /// FALSIFIERS (assert granularity): drop the `/ s` division in `phys_to_logical_size` → the
    /// `"a 150% rect must be asked for in logical px"` assert reddens with 2880; make the restore
    /// convert a `scale: 0.0` record too (divide by 0 → inf, or by a probed screen) → the
    /// `"a legacy record is untouched"` assert reddens; drop `#[serde(default)]` from `scale` → the
    /// `"a pre-v0.8.128 settings.json still parses"` assert reddens (a hard deserialize error);
    /// widen the sanity clamp to accept 0.0 → the `"a corrupt scale degrades to the identity"`
    /// assert reddens with an infinite size.
    #[test]
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "the negated comparison is also true for NaN; the plain one would not be")]
    fn a_dpi_scaled_window_rect_round_trips_through_its_own_recorded_scale() {
        // 1) THE CONVERSION. The owner's case: a 2880x1620 physical rect latched at 150 %.
        let (lw, lh) = phys_to_logical_size(2880, 1620, 1.5);
        assert!(
            (lw - 1920.0).abs() < 1e-3 && (lh - 1080.0).abs() < 1e-3,
            "a 150% rect must be asked for in logical px, got {lw}x{lh}, want 1920x1080"
        );
        // …and Slint/winit multiplies that back by the live scale at creation, landing on the rect
        // the user actually had. THIS is the round-trip the defect broke.
        assert!(((lw * 1.5) - 2880.0).abs() < 1e-3, "logical x scale returns the saved physical rect");
        // 100 % is the identity — which is exactly why this hid for so long.
        let (lw, lh) = phys_to_logical_size(1440, 900, 1.0);
        assert!((lw - 1440.0).abs() < 1e-3 && (lh - 900.0).abs() < 1e-3);
        // 2) A CORRUPT/ABSENT scale degrades to the identity, never to a wilder number. `0.0` is the
        //    legacy sentinel and must never reach a division.
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY, 99.0] {
            let (w, h) = phys_to_logical_size(1440, 900, bad);
            assert!(
                (w - 1440.0).abs() < 1e-3 && (h - 900.0).abs() < 1e-3,
                "a corrupt scale degrades to the identity, got {w}x{h} for scale {bad}"
            );
        }
        // 3) THE LEGACY RECORD. A settings.json written before this version has no `scale` key at
        //    all; it must parse, and it must read as the 0.0 sentinel the restore routes down the
        //    unchanged pre-v0.8.128 path.
        let old: SavedWinGeom =
            serde_json::from_str(r#"{"x":10,"y":20,"w":1600,"h":1000,"max":false}"#)
                .expect("a pre-v0.8.128 settings.json still parses (scale is #[serde(default)])");
        assert_eq!(
            old,
            SavedWinGeom { x: 10, y: 20, w: 1600, h: 1000, max: false, scale: 0.0 },
            "a pre-v0.8.128 settings.json still parses, with the legacy sentinel"
        );
        assert!(
            !(old.scale > 0.0),
            "a legacy record is untouched by the conversion — it takes the old physical path"
        );
        // 4) A record written by THIS version carries its divisor through a full save/load.
        let fresh = SavedWinGeom { x: -8, y: 32, w: 2880, h: 1620, max: false, scale: 1.5 };
        let back: SavedWinGeom =
            serde_json::from_str(&serde_json::to_string(&fresh).unwrap()).unwrap();
        assert_eq!(back, fresh, "the scale survives the settings round-trip");
        let (lw, lh) = phys_to_logical_size(back.w, back.h, back.scale as f64);
        assert!((lw - 1920.0).abs() < 1e-3 && (lh - 1080.0).abs() < 1e-3);
    }

    /// v0.8.69 (E/H2): the XMP-sync toggle persists off/on the same skip-when-false rule — a default-OFF
    /// install writes NO `xmp_sync_ratings` key (pre-v0.8.69 settings.json stays byte-identical), and ON
    /// round-trips.
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn xmp_sync_key_absent_while_off_and_roundtrips_while_on() {
        let j = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!j.contains("xmp_sync_ratings"), "OFF must not write the toggle key");
        let mut s = Settings::default();
        s.xmp_sync_ratings = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.xmp_sync_ratings, "ON round-trips");
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.xmp_sync_ratings, "old file → default OFF (no migration)");
    }

    #[test]
    fn latch_gate_suppresses_self_placement_until_real_move() {
        const TOL: i32 = SELF_PLACE_TOL_PX;
        // Live always latches (the common path: toggle OFF, or a usable restore).
        let (latch, g) = latch_gate_step(LatchGate::Live, (10, 10, 1440, 900), TOL);
        assert!(latch);
        assert_eq!(g, LatchGate::Live);

        // Armed after an unusable restore (monitor unplugged). The app default-places at D.
        let armed = LatchGate::SuppressUntilMoved { placed: None };
        let d = (300, 200, 1280, 800);
        // (1) first event = the app's own placement → recorded, NOT latched.
        let (latch, g) = latch_gate_step(armed, d, TOL);
        assert!(!latch, "self-placement must never latch over the saved rect");
        assert_eq!(g, LatchGate::SuppressUntilMoved { placed: Some(d) });
        // (2) the same rect again (no user touch) → still swallowed → saved rect survives → redock
        //     relaunch would restore B.
        let (latch, g2) = latch_gate_step(g, d, TOL);
        assert!(!latch);
        assert_eq!(g2, g);
        // (3) a few-px DPI/frame settle → within tolerance → still swallowed.
        let (latch, _) = latch_gate_step(g, (d.0 + TOL, d.1 - TOL, d.2, d.3), TOL);
        assert!(!latch);
        // (4) a genuine user move (far from D) → latch it AND resume normal latching.
        let moved = (900, 500, 1280, 800);
        let (latch, g3) = latch_gate_step(g, moved, TOL);
        assert!(latch, "a real move must win");
        assert_eq!(g3, LatchGate::Live);
        // (5) once Live, every later event latches (the new rect owns the memory).
        assert!(latch_gate_step(g3, (901, 501, 1280, 800), TOL).0);

        // a resize past tolerance also counts as a real move.
        let (latch, g4) = latch_gate_step(
            LatchGate::SuppressUntilMoved { placed: Some(d) },
            (d.0, d.1, d.2 + 200, d.3),
            TOL,
        );
        assert!(latch);
        assert_eq!(g4, LatchGate::Live);
    }

    /// v0.9.21 (item 4, addendum): the post-show validation re-place must NOT clobber a user drag
    /// latched during the 0–800 ms window. `user_moved_during_validation` is the guard.
    #[test]
    fn user_move_during_validation_beats_reposition() {
        const TOL: i32 = SELF_PLACE_TOL_PX;
        let applied = SavedWinGeom { x: 100, y: 100, w: 1440, h: 900, max: false, scale: 2.0 };
        // No latch yet (untouched) → not a user move → existing re-place behavior runs.
        assert!(!user_moved_during_validation(applied, None, TOL));
        // Latch still equals the boot-applied rect → not a user move.
        assert!(!user_moved_during_validation(applied, Some(applied), TOL));
        // DPI/frame settle within tolerance → not a user move.
        let settle = SavedWinGeom { x: 100 + TOL, y: 100 - TOL, ..applied };
        assert!(!user_moved_during_validation(applied, Some(settle), TOL));
        // A genuine drag past tolerance → IS a user move → keep their placement.
        let dragged = SavedWinGeom { x: 640, y: 480, ..applied };
        assert!(user_moved_during_validation(applied, Some(dragged), TOL));
        // A genuine resize past tolerance also counts.
        let resized = SavedWinGeom { w: 1440 + 200, ..applied };
        assert!(user_moved_during_validation(applied, Some(resized), TOL));
        // v0.9.62 (B1.2): the SCALE is not part of "did the user move it" — a display-scale change
        // alone must not read as a drag (the rect compare is x/y/w/h, and stays so).
        assert!(!user_moved_during_validation(applied, Some(SavedWinGeom { scale: 1.0, ..applied }), TOL));
    }
}

#[cfg(test)]
mod mac_round_core_tests {
    use super::*;

    #[test]
    fn printable_physical_key_classes() {
        for k in ["KeyA", "KeyQ", "KeyZ", "Digit0", "Digit5", "Digit9"] {
            assert!(printable_physical_key(k), "{k} is a printable class");
        }
        for k in [
            "ArrowLeft", "F11", "Space", "Enter", "Backquote", "Minus", "Numpad0", "KeyAB",
            "Key", "Digit", "Digit10", "Keya", "ShiftLeft", "",
        ] {
            assert!(!printable_physical_key(k), "{k} is NOT a printable class");
        }
    }

    #[test]
    fn ime_starve_throttle_first_then_10s_summaries() {
        let mut t = ImeStarveThrottle::new();
        // First starved key logs immediately, covering exactly itself.
        assert_eq!(t.on_starved_key(1_000), Some(1));
        // A burst inside the window stays quiet…
        assert_eq!(t.on_starved_key(1_100), None);
        assert_eq!(t.on_starved_key(2_000), None);
        assert_eq!(t.on_starved_key(9_000), None);
        // …and the first key at/after +10 s emits ONE summary covering the burst + itself.
        assert_eq!(t.on_starved_key(11_000), Some(4));
        // Quiet period then a lone key well past the window → immediate single-key line again.
        assert_eq!(t.on_starved_key(60_000), Some(1));
        // Clock weirdness (now < last) never panics and stays throttled.
        assert_eq!(t.on_starved_key(0), None);
    }

    #[test]
    fn traffic_light_geometry_centers_in_bar() {
        // 800-pt window, 44-pt bar, 16-pt buttons: bottom edge at 800-44+14 = 770.
        let y = traffic_light_window_y(800.0, 44.0, 16.0);
        assert!((y - 770.0).abs() < 1e-9);
        // Flipped superview spanning the window: the converted point is 800-770 = 30 from the top;
        // frame.origin (top edge) = 30-16 = 14 → the button spans 14..30 inside the 0..44 bar.
        assert!((traffic_light_origin_y(30.0, 16.0, true) - 14.0).abs() < 1e-9);
        // Unflipped: origin IS the bottom edge → 770 (spans 770..786 inside 756..800).
        assert!((traffic_light_origin_y(770.0, 16.0, false) - 770.0).abs() < 1e-9);
        // The default ~28-pt AppKit bar for contrast: centered there means bottom = 800-28+6 = 778;
        // our 44-pt target moves the cluster DOWN by (44-28)/2 = 8 pts, as the fix intends.
        assert!((traffic_light_window_y(800.0, 28.0, 16.0) - 778.0).abs() < 1e-9);
    }

    /// v0.9.59 (S3, OWNER RULING 08-02): the horizontal delta puts the close button's CENTRE at the
    /// macOS-standard 20 pt, and it is ONE delta, so AppKit's inter-button spacing survives.
    /// Geometry: AppKit's stock cluster is close.x = 7 with 14x16 buttons at x 7/27/47, so
    /// cluster_right = 61 and the centre sits at 14 pt → dx = +6 lands it at 20 pt, and the whole
    /// cluster's right edge moves 61 → 67, still 13 pt clear of the 80 pt inset.
    /// FALSIFIER: in `traffic_light_dx`, replace `let target_left = (target_centre - close_w/2.0)…`
    /// with `let target_left = close_x;` (i.e. keep AppKit's inset — the v0.9.21 behaviour) — dx
    /// becomes 0.0 and the first assert reddens.
    #[test]
    fn traffic_light_dx_puts_the_close_centre_at_the_macos_standard() {
        let dx = traffic_light_dx(7.0, 14.0, 61.0, TRAFFIC_LIGHT_TARGET_CENTRE_PT, 80.0, TRAFFIC_LIGHT_GAP_PT);
        assert!((dx - 6.0).abs() < 1e-9, "dx {dx} != +6 (20-pt centre − AppKit's 14-pt centre)");
        // The achieved CENTRE is the ruling's number, measured the way the ruling states it.
        let achieved_centre = 7.0 + dx + 14.0 / 2.0;
        assert!(
            (achieved_centre - 20.0).abs() < 1e-9,
            "close-button centre {achieved_centre} != the macOS-standard 20pt"
        );
        // Spacing preserved: the same delta moves every button, so the 20-pt origin pitch is intact.
        assert!(((27.0 + dx) - (7.0 + dx) - 20.0).abs() < 1e-9);
        // …and the shifted cluster still clears the chips by more than the required gap.
        assert!(61.0 + dx + TRAFFIC_LIGHT_GAP_PT <= 80.0, "the 20-pt target FITS inside the 80px inset");
    }

    /// v0.9.59 (S3): the clamp. The cluster's right edge plus the 8-pt chip gap may never pass the
    /// LIVE `titlebar-leading-inset` (80 px this round) — a cluster that already ends at 72 has zero
    /// headroom and must stay exactly where AppKit put it rather than slide under the Settings chip.
    /// FALSIFIER (L28, at ASSERT granularity — v0.9.61 / J5 corrected this; the v0.9.59 wording
    /// named an edit that changes nothing): replace `want.clamp(lo, hi)` with `want.max(lo)`, i.e.
    /// drop the UPPER half of the clamp → `assert!(dx.abs() < 1e-9, "no headroom → dx must be 0")`
    /// reddens with +6, and `assert!((dx - 4.0).abs() < 1e-9, "partial headroom → dx must cap at 4")`
    /// reddens with +6 too.
    /// HONEST GAP, stated rather than papered over: the `.min(hi)` inside `let lo = (-close_x).min(hi)`
    /// — which the old doc named — is INERT for every reachable input. `hi` is `.max(0.0)` and
    /// `-close_x` is ≤ 0 for any real frame, so `lo` is always `-close_x` and deleting that `.min`
    /// changes no row here. It is a belt against a negative `close_x` (a frame read that cannot
    /// occur), and this test does not falsify it.
    #[test]
    fn traffic_light_dx_clamped_by_the_leading_inset() {
        let tc = TRAFFIC_LIGHT_TARGET_CENTRE_PT;
        // Zero headroom: 72 + 8 == 80.
        let dx = traffic_light_dx(7.0, 14.0, 72.0, tc, 80.0, TRAFFIC_LIGHT_GAP_PT);
        assert!(dx.abs() < 1e-9, "no headroom → dx must be 0, got {dx}");
        // Partial headroom: right edge 68 leaves 80-8-68 = 4 pt, so the +6 want is capped at +4.
        let dx = traffic_light_dx(7.0, 14.0, 68.0, tc, 80.0, TRAFFIC_LIGHT_GAP_PT);
        assert!((dx - 4.0).abs() < 1e-9, "partial headroom → dx must cap at 4, got {dx}");
        // A cluster ALREADY overflowing the inset is never dragged left to fit (AppKit owns it).
        let dx = traffic_light_dx(7.0, 14.0, 90.0, tc, 80.0, TRAFFIC_LIGHT_GAP_PT);
        assert!(dx.abs() < 1e-9, "overflowing cluster stays put, got {dx}");
        // And the inset the .slint layout actually reserves is the one this clamp reads: at inset 0
        // (the WINDOWS property default) nothing may move at all.
        assert!(traffic_light_dx(7.0, 14.0, 61.0, tc, 0.0, TRAFFIC_LIGHT_GAP_PT).abs() < 1e-9);
        // FLAGGED FOR THE OWNER: reading the ruling's 20 pt as the frame ORIGIN instead of the
        // centre wants dx = +13, which the 80-pt inset cannot grant — it clamps to +11 (right edge
        // 61 + 11 + 8 = 80). Pinned so the trade-off is visible if the inset is ever revisited.
        let origin_reading = traffic_light_dx(7.0, 14.0, 61.0, 20.0 + 7.0, 80.0, TRAFFIC_LIGHT_GAP_PT);
        assert!((origin_reading - 11.0).abs() < 1e-9, "origin reading clamps at +11, got {origin_reading}");
    }

    /// v0.9.59 (S3): degenerate inputs move nothing, and a leftward correction stops at the window
    /// edge instead of pushing the close button off-screen.
    /// FALSIFIER: delete the `is_finite()` guard block at the top of `traffic_light_dx` — the NaN
    /// row returns NaN and its assert reddens (NaN != 0.0 on any comparison).
    #[test]
    fn traffic_light_dx_degenerate_inputs_move_nothing() {
        let tc = TRAFFIC_LIGHT_TARGET_CENTRE_PT;
        assert!(traffic_light_dx(f64::NAN, 14.0, 61.0, tc, 80.0, 8.0).abs() < 1e-9);
        assert!(traffic_light_dx(7.0, 14.0, f64::INFINITY, tc, 80.0, 8.0).abs() < 1e-9);
        assert!(traffic_light_dx(7.0, 0.0, 61.0, tc, 80.0, 8.0).abs() < 1e-9, "zero-width button");
        assert!(traffic_light_dx(7.0, 14.0, 61.0, 0.0, 80.0, 8.0).abs() < 1e-9, "no target");
        // A target LEFT of where AppKit put the cluster: move left, but stop at the window edge.
        let dx = traffic_light_dx(4.0, 14.0, 58.0, 2.0, 80.0, 8.0);
        assert!((dx + 4.0).abs() < 1e-9, "leftward move stops at x=0, got {dx}");
    }

    /// v0.9.69 (OWNER RULING §8b — THE DECOUPLED MODEL): the posture table, rewritten around the
    /// two facts that are left, and the ONE property the whole model rests on: **the lights exist
    /// somewhere in every reachable state, and Falcon never holds a hidden one.**
    ///
    /// v0.9.65's version rested on the opposite claim ("the cluster is HELD in BOTH fullscreen
    /// states — that is what leaves AppKit's auto-revealing strip with nothing of ours to show"),
    /// and v0.9.67 bolted a third input on to give the hidden half a way back. The owner's ruling
    /// replaces both: the strip is not something to empty, it is what a mac fullscreen IS, and the
    /// only question left is whether Falcon's own chrome is up beside it.
    ///
    /// THE ROWS THE RULING FLIPPED, and what each one is:
    ///   * `(true, true)` was `HeldHidden` and is now `Released` — TRUE IMMERSIVE hands the lights
    ///     home to the stock band container. This is the round's red-first row.
    ///   * `(true, false)` is `Held`, unchanged — the MAXIMIZE workspace the owner ruled: full
    ///     chrome, every title-bar button live, the lights in Falcon's own bar.
    ///   * `revealed` is gone with the reveal it described (see the fn's own doc).
    ///
    /// THE NAMED FALSIFIERS:
    ///   * make `(true, true)` return `Held` again (adopt in immersive and hide) → the immersive row
    ///     reddens, and with it the `mac_band_action` composition below: the band would be
    ///     neutralized under a chrome-down window, i.e. a fullscreen with NO window controls
    ///     anywhere on screen. That is the L43 stranding this table exists to make impossible.
    ///   * make `(false, true)` return `Held` (hold whenever the chrome is down, fullscreen or not)
    ///     → the windowed loop reddens.
    ///   * make `(true, false)` return `Released` (the "let the strip do everything" shortcut) → the
    ///     chrome-up row and the neutralize composition redden together.
    #[test]
    fn mac_cluster_posture_table_and_its_demotion_edges() {
        use MacClusterPosture::*;
        assert_eq!(mac_cluster_posture(false, false), Released);
        assert_eq!(mac_cluster_posture(false, true), Released, "immersive w/o an OS fullscreen asserts nothing");
        assert_eq!(mac_cluster_posture(true, false), Held, "green button / ⌃⌘F / F on a photo-less screen: chrome is up");
        assert_eq!(
            mac_cluster_posture(true, true),
            Released,
            "§8b: true immersive rides the STANDARD system strip — the lights go home to its container"
        );
        // Ours in exactly one state: fullscreen with our chrome up.
        assert!(mac_cluster_posture(true, false).holds(), "the maximize workspace carries its own lights");
        assert!(!mac_cluster_posture(true, true).holds(), "immersive gives the cluster back");
        // L43 — EVERY way out of fullscreen (green button, F on either arm, ⌃⌘F, Mission Control, a
        // Spaces swipe, an external restore) arrives as os_fullscreen=false whatever the immersive
        // flag says, and every one of them fully demotes: released, and therefore shown.
        for imm in [false, true] {
            let p = mac_cluster_posture(false, imm);
            assert!(!p.holds(), "windowed posture must release the cluster ({p:?})");
        }
        // The log tags are distinct, so a tester log names the posture unambiguously.
        assert_ne!(Released.tag(), Held.tag());
    }

    /// v0.9.69 (§8b): THE BAND DECISION, COMPOSED — this is the round's actual ruling, and the point
    /// of the row is that `mac_band_action` did not have to change to carry it.
    ///
    /// The owner's words are "neutralize ⇔ chrome-up fullscreen; stock ⇔ immersive fullscreen", and
    /// what the code does is ask the posture table and then ask the band table. So the composition
    /// is what has to be pinned: either half could drift and each would still pass its own rows.
    ///
    /// FALSIFIERS: any mutation that makes `mac_cluster_posture(true, true)` hold reddens the stock
    /// row here (an immersive fullscreen whose system strip has been made invisible and
    /// click-through, with our lights hidden inside a bar that no longer exists — the exact state
    /// §8b's L43 clause forbids); any mutation that makes `(true, false)` release reddens the
    /// neutralize row (a maximize workspace showing BOTH Falcon's controls and the system strip's).
    #[test]
    fn the_8b_band_decision_neutralize_chrome_up_stock_immersive() {
        use MacBandAction::*;
        use MacBandState::*;
        // CHROME-UP FULLSCREEN → neutralize: the strip would double the chrome that is already up.
        assert_eq!(
            mac_band_action(true, mac_cluster_posture(true, false), Neutralized, 0),
            (Neutralize, 0),
            "maximize workspace: silence AppKit's band, Falcon's bar carries the lights"
        );
        // TRUE IMMERSIVE → stock: the strip IS the chrome, hands off, whatever we found.
        for b in [Absent, Neutralized, FoundUnneutralizable] {
            for m in [0, 1, 9] {
                assert_eq!(
                    mac_band_action(true, mac_cluster_posture(true, true), b, m),
                    (Restore, 0),
                    "immersive (band={b:?}, misses={m}): the system strip is the design — give it back"
                );
            }
        }
        // …and a band we neutralized with the chrome UP is restored on the very pass the chrome goes
        // DOWN, so the immersive strip is stock from its first reveal rather than an invisible one.
        assert!(!mac_band_action(true, mac_cluster_posture(true, true), Neutralized, 0).0.keeps_band());
        // WINDOWED is unchanged by the ruling: never write to AppKit's chrome.
        for imm in [false, true] {
            assert_eq!(
                mac_band_action(false, mac_cluster_posture(false, imm), Neutralized, 0),
                (Restore, 0)
            );
        }
    }

    /// v0.9.69 (§8b): DOES THIS PASS LAY THE CLUSTER OUT? — one row per cell of a 2×2.
    ///
    /// It exists because the decoupled model made fullscreen-Released a STEADY STATE, and `center`'s
    /// v0.9.67 (c) foreign-window refusal would have fired on every pass of it: the log would have
    /// read `center=refused` for the whole of an immersive fullscreen that was working exactly as
    /// ruled. Placement is a decision, so it is a row.
    ///
    /// FALSIFIERS: `return true` (v0.9.68's behaviour) → the fullscreen-Released row reddens, and
    /// the field consequence is the false refusal above. `return posture.holds()` — the tempting
    /// one-liner — reddens the WINDOWED-Released row, and that one is not cosmetic at all: windowed
    /// Released is the pass that puts AppKit's ~28 pt-bar cluster into Falcon's 44 pt bar, i.e. the
    /// whole v0.9.21 fix, on every normal window Falcon has ever opened.
    #[test]
    fn mac_cluster_placement_skips_only_a_cluster_that_went_home() {
        use MacClusterPosture::*;
        assert!(mac_cluster_placement(false, Released), "WINDOWED: the v0.9.21 centering must still run");
        assert!(mac_cluster_placement(true, Held), "the maximize workspace places its own lights");
        assert!(
            !mac_cluster_placement(true, Released),
            "fullscreen + gone home: AppKit's band owns the layout, and asking would only log a refusal"
        );
        // The unreachable corner, pinned so it cannot silently acquire a meaning.
        assert!(mac_cluster_placement(false, Held));
        // ── v0.9.69 TAIL (T5e): THE COMPOSITION, AGAINST LITERALS ────────────────────────────────
        // v0.9.69 wrote this as `assert_eq!(mac_cluster_placement(true, p), p.holds())`, which is
        // the fn's own definition restated — it passes for ANY implementation that consults
        // `holds()`, including every mutation the falsifiers above are meant to catch, and it would
        // have gone on passing if `mac_cluster_posture` had been broken underneath it too. A row
        // that cannot fail is not a row. What is worth pinning is the STATE→ANSWER pair, spelled
        // out, so a change to either fn has to come here and say so:
        assert!(
            mac_cluster_placement(true, mac_cluster_posture(true, false)),
            "S2, the maximize workspace: the cluster is ours, so this pass centres it in our 44 pt bar"
        );
        assert!(
            !mac_cluster_placement(true, mac_cluster_posture(true, true)),
            "S3, true immersive: the cluster went home to AppKit's band — placing it is not ours to do"
        );
        assert!(
            mac_cluster_placement(false, mac_cluster_posture(false, false)),
            "S1, windowed: the v0.9.21 centering runs, as it has on every window Falcon has opened"
        );
        assert!(
            mac_cluster_placement(false, mac_cluster_posture(false, true)),
            "S4, the Spaces gap: still a windowed pass, still centred — nothing is asserted about fullscreen yet"
        );
    }

    /// v0.9.69 TAIL, T3 (skeptic A's Y-6): A FAILED BAND RESTORE MUST NOT ALSO COST THE LIGHTS.
    ///
    /// The state this forbids is the exact pair §8b's L43 clause names: a band still `alpha 0` and
    /// still `ignoresMouseEvents YES`, holding the only window controls in the process. It was
    /// reachable because the pass logged the restore failure and then handed home anyway.
    ///
    /// THE FALSIFIERS:
    ///   * `return posture_req` (the pre-tail bytes) → the first row reddens; that is this round's
    ///     recorded red.
    ///   * drop the `os_fullscreen` term → the windowed row reddens, and the field cost is a
    ///     windowed Falcon holding its own cluster for a band that is not even on screen.
    ///   * drop `!posture_req.holds()` → nothing here reddens, because `Held` maps to `Held` either
    ///     way; the term is there so the fn stays total and readable, and this line says so rather
    ///     than leaving a reader to wonder which row covers it.
    #[test]
    fn a_failed_band_restore_keeps_the_lights_reachable() {
        use MacClusterPosture::*;
        assert_eq!(
            mac_posture_after_restore(true, Released, true),
            Held,
            "a band we could not give back is invisible AND click-through — do not hand the only window controls into it this pass"
        );
        assert_eq!(mac_posture_after_restore(true, Released, false), Released, "a clean restore hands home as designed");
        assert_eq!(mac_posture_after_restore(false, Released, true), Released, "windowed: AppKit's title bar is visible — never hold");
        assert_eq!(mac_posture_after_restore(true, Held, true), Held, "already ours: nothing to decide");
    }

    /// v0.9.69 TAIL-2, U2 (verifier O-2): THE CARRY MUST ACTUALLY REACH THE DEMOTE — a SEQUENCE,
    /// because the defect it pins lived entirely in the composition.
    ///
    /// Every cell row in this module passed on the bytes this reddens. `mac_band_state_carry`
    /// escalated correctly, `mac_band_action` counted correctly, and the two of them threaded
    /// through the applier's write-back produced `[Neutralize, Restore, Neutralize, Restore]` —
    /// 0 → 1 → 0 → 1 for ever, with the band alternately silenced and restored at 4 Hz and the
    /// §6b fallback never reached. That is what a table cannot see.
    ///
    /// THE FALSIFIERS:
    ///   * restore the `band_kept` term to `mac_adoption_carry` (the shipped tail) → this reddens
    ///     with the oscillation printed in the message. That is this micro-tail's recorded red.
    ///   * drop `posture.holds()` → the demoted pass would re-raise the carry for lights it gave
    ///     away on purpose, and the second half of this test reddens.
    ///   * make `mac_band_state_carry` escalate `Absent` → the harmless-case half reddens.
    #[test]
    fn the_adoption_carry_escalates_monotonically_to_the_demote() {
        use MacBandAction::*;
        use MacBandState::*;
        use MacClusterPosture::*;
        // ONE PASS, in the applier's own order, so the model cannot drift from the code it mirrors.
        let pass = |observed, misses: &mut u32, carry: &mut bool, adopted: bool| {
            let state = mac_band_state_carry(observed, *carry);
            let (action, next) = mac_band_action(true, Held, state, *misses);
            *misses = next;
            let posture = if action.demotes() { Released } else { Held };
            *carry = mac_adoption_carry(posture, adopted);
            (action, posture)
        };
        // THE PATHOLOGY: the band identifies and silences cleanly every pass, and `addSubview:`
        // never takes. Three consecutive holding passes must walk 0 → 1 → 2 and demote.
        let (mut misses, mut carry) = (0u32, false);
        let mut actions = Vec::new();
        for _ in 0..3 {
            actions.push(pass(Neutralized, &mut misses, &mut carry, false).0);
        }
        assert_eq!(
            actions,
            vec![Neutralize, Restore, Demote],
            "the band is silenced and a light is sealed inside it: patience, patience, then the §6b arm"
        );
        // …and the demoted pass raises NOTHING, because the lights are not ours by design there.
        assert!(!carry, "a demotion hands the cluster away — that is not an adoption failure");
        // THE HARMLESS CASES: a carry raised while no band is silenced is consumed and forgotten,
        // and cannot walk a healthy fullscreen into the fallback.
        let (mut misses, mut carry) = (0u32, true);
        for _ in 0..6 {
            let (action, _) = pass(Absent, &mut misses, &mut carry, false);
            assert_eq!(action, Restore, "absence is not failure, carried or not");
            assert_eq!(misses, 0, "…and it may never count toward a demotion");
        }
        // AND THE RECOVERY: one pass where the adoption takes clears everything. (Seeded at ZERO
        // misses deliberately — at one, the escalated pass below is the SECOND consecutive failure
        // and correctly demotes instead, which is the hysteresis doing its job and not a recovery.)
        let (mut misses, mut carry) = (0u32, true);
        let (action, _) = pass(Neutralized, &mut misses, &mut carry, true);
        assert_eq!(action, Restore, "the carry still escalates the pass it was raised for");
        assert!(!carry, "…but a pass whose adoption took hands nothing on");
        let (action, _) = pass(Neutralized, &mut misses, &mut carry, true);
        assert_eq!(action, Neutralize, "and the next clean pass is the primary arm again");
        assert_eq!(misses, 0, "promote-on-success is immediate, exactly as v0.9.68 ruled");
    }

    /// v0.9.69 TAIL, T4 (skeptic B's Y-2): AN ADOPTION THAT DID NOT TAKE IS A BAND MISS.
    ///
    /// The band is silenced before the button loop runs, so a pass can neutralize and then fail to
    /// adopt — leaving a light inside an invisible click-through window with the tri-state reporting
    /// the PRIMARY arm. This routes it into the v0.9.68 hysteresis instead of inventing a policy.
    ///
    /// THE FALSIFIERS:
    ///   * `return observed` (the pre-tail bytes) → the first row reddens; this round's recorded red.
    ///   * escalate `Absent` too → the third row reddens, and with it the v0.9.68 T2 guarantee that
    ///     a band AppKit has not built yet leaves the primary posture standing.
    ///   * escalate unconditionally → the second row reddens, and every clean fullscreen would walk
    ///     itself into the §6b fallback in half a second.
    #[test]
    fn an_adoption_that_did_not_take_counts_as_a_band_miss() {
        use MacBandState::*;
        assert_eq!(
            mac_band_state_carry(Neutralized, true),
            FoundUnneutralizable,
            "a light left inside an alpha-0 click-through band must escalate the tri-state, not be reported and ignored"
        );
        assert_eq!(mac_band_state_carry(Neutralized, false), Neutralized, "a clean pass is the primary arm");
        assert_eq!(mac_band_state_carry(Absent, true), Absent, "no band to blame: absence is still not failure");
        assert_eq!(mac_band_state_carry(FoundUnneutralizable, true), FoundUnneutralizable);
    }

    // ── v0.9.69 (OWNER RULING §8b): TWO RETIRED ROWS, AND WHY NOTHING REPLACES THEM ─────────────
    // Deleted with the feature they pinned — Falcon's fullscreen top-edge bar reveal:
    //
    //   * `mac_bar_reveal_ctx_is_the_reveals_own_decision` — sixteen combinations of the reveal's
    //     context predicate. The predicate is gone (see `mac_cluster_posture`'s doc), and the state
    //     it admitted is gone with it: in immersive there is no Falcon bar to reveal, because the
    //     STANDARD SYSTEM STRIP is what a top hover brings down now. Its replacement is the
    //     composition row above (`the_8b_band_decision_neutralize_chrome_up_stock_immersive`), which
    //     is what decides that.
    //   * `mac_bar_reveal_rides_the_shared_linger_step` — its own v0.9.67 doc conceded that it
    //     "pins the SHARED machinery only": every assertion in it was about `reveal_linger_step`,
    //     which the three v0.8.33/v0.8.92 corner surfaces still use and their rows still own. It
    //     could not fail if the top reveal were deleted outright, which is precisely what has now
    //     happened, so deleting it loses no coverage at all. The corner reveals are UNTOUCHED by
    //     this round (§8b: "the CORNER reveals stay").
    //
    // The tester-facing behaviour that replaces the reveal is the owner's ruling itself: immersive
    // gives the window controls back to macOS, so the way to reach them in immersive is the way the
    // OS teaches everywhere else. Nothing of ours needs a row for that.

    /// v0.9.68 (§7 P5(3), fix tail T2): THE SELF-DECIDING §6b ARM, one row per cell — now over the
    /// TRI-STATE, with the hysteresis as a sequence.
    ///
    /// Arguments are (os_fullscreen, posture, band state, consecutive misses so far); the return is
    /// (action, misses to remember). The whole owner hierarchy is here: primary where the band is
    /// verifiably ours to silence, primary-and-patient where it simply is not there yet, stock
    /// fallback only where it is provably there and provably not silenced — twice running.
    ///
    /// THE NAMED FALSIFIERS — the point of the fn is that a mutation cannot survive this table:
    ///   * make it return `Neutralize` unconditionally (the "assume we always find it" build, whose
    ///     field symptom is a windowed Falcon whose title bar has been made click-through) → the
    ///     windowed rows redden.
    ///   * make it return `Restore` unconditionally (the pre-v0.9.68 behaviour — no band handling at
    ///     all) → the primary row and the demotion row redden.
    ///   * make it return `Demote` unconditionally (never even try the primary — the §6b fallback
    ///     shipped as the only arm) → the primary row and the windowed rows redden.
    ///   * COLLAPSE `Absent` INTO `FoundUnneutralizable` — precisely the shipped v0.9.68 `bool`, and
    ///     the R1 defect: the absent rows redden, and with them the guarantee that a band AppKit has
    ///     not built yet leaves the primary posture standing.
    ///   * DROP THE HYSTERESIS (demote on the first failure) → the first-miss row reddens.
    ///   * make the counter STICKY (carry it through a success, an absence, or the windowed pass) →
    ///     the promote-on-success row, the absence row and the fullscreen-exit row redden, each of
    ///     which is an L43(b) latch caught by its own row.
    ///   * IGNORE the read-back, i.e. score a written-but-unverified band as `Neutralized` → nothing
    ///     here reddens (it is the applier's job, `neutralize_band`'s read-back gate); this row is
    ///     named so the next reader knows where that guarantee lives.
    ///   * drop the `.holds()` term → the released-in-fullscreen row reddens.
    #[test]
    fn mac_band_action_decides_the_6b_arm_per_pass() {
        use MacBandAction::*;
        use MacBandState::*;
        use MacClusterPosture::*;
        // WINDOWED — never write to AppKit's chrome, whatever anyone thinks they found, and the
        // miss counter is zeroed on the way past (L43(b): nothing survives leaving fullscreen).
        for p in [Released, Held] {
            for b in [Absent, Neutralized, FoundUnneutralizable] {
                for m in [0, 1, 9] {
                    assert_eq!(
                        mac_band_action(false, p, b, m),
                        (Restore, 0),
                        "windowed ({p:?}, band={b:?}, misses={m}) must give AppKit its band back"
                    );
                }
            }
        }
        // FULLSCREEN + the cluster is ours + the band read back → THE PRIMARY, and any accumulated
        // failure is forgiven immediately (promote-on-success is never hysteretic).
        for p in [Held] {
            for m in [0, 1, 7] {
                assert_eq!(
                    mac_band_action(true, p, Neutralized, m),
                    (Neutralize, 0),
                    "{p:?}: a band that reads back is the primary arm, from any miss count"
                );
            }
        }
        // FULLSCREEN + the cluster is ours + THE BAND DOES NOT EXIST YET → still the primary
        // posture. This is R1's row: it is the state every fullscreen STARTS in, and scoring it as
        // a failure made the second-best arm the entry path.
        for p in [Held] {
            for m in [0, 1, 7] {
                assert_eq!(
                    mac_band_action(true, p, Absent, m),
                    (Restore, 0),
                    "{p:?}: absence is not failure — no demotion, and the counter resets"
                );
            }
        }
        // FULLSCREEN + the cluster is ours + FOUND AND NOT SILENCED → the §6b fallback, after two.
        {
            let p = Held;
            assert_eq!(
                mac_band_action(true, p, FoundUnneutralizable, 0),
                (Restore, 1),
                "{p:?}: the first failure is patience, not a demotion"
            );
            assert_eq!(
                mac_band_action(true, p, FoundUnneutralizable, 1),
                (Demote, 2),
                "{p:?}: the second consecutive failure demotes to stock hosting"
            );
            assert_eq!(
                mac_band_action(true, p, FoundUnneutralizable, 2),
                (Demote, 3),
                "{p:?}: and it stays demoted while the failure keeps repeating"
            );
        }
        // …and the count cannot wrap into a spurious re-promotion.
        assert_eq!(
            mac_band_action(true, Held, FoundUnneutralizable, u32::MAX),
            (Demote, u32::MAX),
            "saturating: a very long failure never rolls back under the threshold"
        );
        assert_eq!(MAC_BAND_DEMOTE_AFTER, 2, "the tabled threshold IS the constant the fn uses");
        // FULLSCREEN but the cluster is not ours: AppKit's band is hosting the real lights — hands
        // off. v0.9.69 (§8b): this row was pinned-but-unreachable in v0.9.68 and is now TRUE
        // IMMERSIVE's own arm (and the §6b demotion's) — see the composition row above.
        for b in [Absent, Neutralized, FoundUnneutralizable] {
            assert_eq!(mac_band_action(true, Released, b, 1), (Restore, 0));
        }
        // The two projections the applier actually consumes, and they are disjoint: exactly one arm
        // keeps the band, exactly one demotes the posture, and neither is the other.
        assert!(Neutralize.keeps_band() && !Restore.keeps_band() && !Demote.keeps_band());
        assert!(Demote.demotes() && !Restore.demotes() && !Neutralize.demotes());
    }

    /// v0.9.68 fix tail (T2, skeptic E's O2): THE HYSTERESIS AS A SEQUENCE — a whole fullscreen,
    /// pass by pass, threading the counter exactly as `apply_posture` threads it.
    ///
    /// The table above pins the cells; this pins the PATH through them, which is the part a latch
    /// hides in. Every reset edge appears here: a success, an absence, and the windowed pass.
    ///
    /// FALSIFIERS: make the counter sticky anywhere (carry it through the success, the absence, or
    /// the fullscreen exit) and the corresponding `assert_eq!(m, 0)` reddens; demote on the first
    /// miss and the third row reddens; refuse to re-promote after a demotion (a sticky §6b arm,
    /// L43(b)'s whole point) and the promote row reddens.
    #[test]
    fn mac_band_hysteresis_never_latches_across_a_fullscreen() {
        use MacBandAction::*;
        use MacBandState::*;
        use MacClusterPosture::*;
        let mut m = 0;
        let step = |os_fs, p, b, m: &mut u32| {
            let (a, next) = mac_band_action(os_fs, p, b, *m);
            *m = next;
            a
        };
        // enter fullscreen: AppKit has not built the band yet → primary stands, nothing counted.
        assert_eq!(step(true, Held, Absent, &mut m), Restore);
        assert_eq!(m, 0);
        // the P4 poll finds it and silences it → the primary is real.
        assert_eq!(step(true, Held, Neutralized, &mut m), Neutralize);
        assert_eq!(m, 0);
        // it stops reading back once → patience, no visible flip.
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Restore);
        assert_eq!(m, 1);
        // …and recovers on the next poll: the counter is gone, and no demotion ever happened.
        assert_eq!(step(true, Held, Neutralized, &mut m), Neutralize);
        assert_eq!(m, 0);
        // now it fails twice running → the §6b fallback engages.
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Restore);
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Demote);
        assert_eq!(m, 2);
        // one good pass re-promotes immediately — the demotion is not sticky.
        assert_eq!(step(true, Held, Neutralized, &mut m), Neutralize);
        assert_eq!(m, 0);
        // fail twice again, then LEAVE fullscreen: the windowed pass zeroes the counter, so the
        // next fullscreen enter starts from patience and not from a remembered grudge.
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Restore);
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Demote);
        assert_eq!(step(false, Released, Absent, &mut m), Restore);
        assert_eq!(m, 0, "L43(b): leaving fullscreen forgets the failures entirely");
        assert_eq!(step(true, Held, FoundUnneutralizable, &mut m), Restore, "…so this is a first miss");
    }

    /// v0.9.68 (§7 P5(4)): THE PLACEMENT-PARITY ROWS — the P1 change's whole contract.
    ///
    /// `traffic_light_window_y`'s first argument stopped being `window.frame.size.height` and became
    /// the CONTENT VIEW's top edge in window base coordinates. Two things have to be true, and only
    /// the pair of them is worth anything:
    ///   * WINDOWED PARITY: while the two agree — which `fullSizeContentView` guarantees, and which
    ///     the new geometry log line reports as `δ +0.0` on every real pass — the function is fed the
    ///     identical number and returns the identical y. The windowed arm is byte-identical, and this
    ///     is the row that says so rather than a comment claiming it.
    ///   * IT FOLLOWS THE CONTENT VIEW: when they disagree by δ — the fullscreen case the tester
    ///     reported — the cluster moves by exactly δ and in the same direction. A fix that read the
    ///     content view and then quietly ignored it would pass the first row alone.
    ///
    /// FALSIFIER: revert `center`'s call to `traffic_light_window_y(win_h, …)`. The parity row still
    /// passes (that is precisely why it is not enough on its own) and the δ row is untouched at this
    /// level — so the second half of the falsifier is the geometry line's `content_top` key, which is
    /// what makes the substitution visible in the field log instead of only in a diff.
    #[test]
    fn traffic_light_window_y_follows_the_content_view() {
        let (bar_h, btn_h) = (44.0, 16.0);
        // Windowed: content_top == win_h → the same number in, the same y out, exactly.
        let win_h = 800.0;
        let content_top = win_h;
        assert_eq!(
            traffic_light_window_y(content_top, bar_h, btn_h),
            traffic_light_window_y(win_h, bar_h, btn_h),
            "content_top == win_h must be byte-identical to the v0.9.67 source"
        );
        assert!((traffic_light_window_y(content_top, bar_h, btn_h) - 770.0).abs() < 1e-9);
        // Fullscreen, δ ≠ 0: the content view's top sits BELOW the window frame's by 12 pt (AppKit
        // owns the gap) — the cluster must come down with the bar, not stay pinned to the frame.
        for delta in [-12.0_f64, -1.0, 0.5, 37.0] {
            let top = win_h + delta;
            let moved = traffic_light_window_y(top, bar_h, btn_h);
            let stuck = traffic_light_window_y(win_h, bar_h, btn_h);
            assert!(
                (moved - (stuck + delta)).abs() < 1e-9,
                "δ {delta}: the cluster must follow the content view exactly (got {moved}, want {})",
                stuck + delta
            );
            assert!(
                (moved - stuck).abs() > 1e-9,
                "δ {delta} is non-zero, so the two sources MUST disagree — a row that cannot fail proves nothing"
            );
        }
    }

}

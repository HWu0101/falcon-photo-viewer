//! Tests of `decode_stats.rs`, mounted from it as `tests`: the decode instrumentation and the fast tier's cost.
use super::*;

#[cfg(test)]
mod decode_instrumentation_tests {
    use super::*;

    /// v0.8.99 (H2a): the browse-lane statistics bucket — a bounded-cadence report, never per-decode
    /// spam (18 fast workers logging every decode would be a flood, not an instrument).
    ///
    /// FALSIFIER (L28): report on every decode (`self.n % 1 == 0`) and the cadence rows fail; drop
    /// the window reset in `take_window` and the second-window rows fail (a stale `max` would pin
    /// one pathological 48 MP frame to the rest of the session); return the MEAN from `median_ms`
    /// and the bimodal row fails.
    #[test]
    fn decode_stats_report_on_a_bounded_cadence_and_roll() {
        assert_eq!(median_ms(&[]), 0, "an empty window reports zero, honestly");
        assert_eq!(median_ms(&[7]), 7);
        assert_eq!(median_ms(&[1, 2, 3]), 2);
        // Bimodal, the real browse-lane shape: 4 cheap re-decodes and 3 cold 48 MP ones. The MEAN
        // (≈517) describes neither population; the median names the common case.
        assert_eq!(median_ms(&[5, 5, 6, 7, 1200, 1210, 1190]), 7, "the median, not the mean");

        let mut b = DecodeBucket::default();
        assert!(!b.pending(), "a fresh bucket has nothing to report");
        for i in 1..32u32 {
            assert!(!b.record(i), "decode {i} is below the cadence — no line");
        }
        assert!(b.pending(), "…but the window is non-empty, so a folder swap would flush it");
        assert!(b.record(999), "the 32nd decode closes the window");
        assert_eq!(b.n, 32);
        // v0.8.148 (E5): the tag comes from `decode_stats_tag` rather than a literal, so this row
        // exercises the key the SHIPPING path builds. A HEIC row now names its engine.
        assert_eq!(
            b.take_window("fast", decode_stats_tag("fast", SrcKind::Heic, DecodeRoute::Hardware, false)),
            "decode-stats fast HEIC/hw n=32 med=17ms max=999ms",
            "cumulative n, windowed median + max (samples 1..=31 plus the 999 outlier)"
        );
        assert!(!b.pending(), "the window reset with the report");

        // The SECOND window is independent — the 999 ms outlier does not haunt it — and `n` keeps
        // counting across both.
        for i in 0..31 {
            assert!(!b.record(4 + i % 2));
        }
        assert!(b.record(4)); // 17 × 4 ms, 15 × 5 ms
        assert_eq!(
            b.take_window("thumb", decode_stats_tag("thumb", SrcKind::Jpeg, DecodeRoute::Cpu, false)),
            "decode-stats thumb JPG n=64 med=4ms max=5ms",
            "the 999 ms outlier of the previous window does not haunt this one"
        );
    }

    /// v0.8.148 (E5): THE RECLASSIFICATION, as the posture actually sees it.
    ///
    /// The charter's question is whether the machinery "degrades gracefully to its JPEG-like posture
    /// rather than fighting". This is that question asked of the two predicates that decide it, with
    /// the lane answer supplied explicitly so the row runs identically on both trunks.
    ///
    /// The RUNWAY class ([`FastCostView::costly`]) could already be relaxed by a measurement. The CAP
    /// class ([`FastCostView::costly_by_prior`]) could not, by design — R1's load-bearing fix. So an
    /// accelerated lane has to be expressed in the PRIOR or the cap fights it for ever, and this row
    /// is what says the prior carries it: with `heic_accelerated` true, HEIC is exactly as cheap as
    /// JPEG on BOTH predicates, measurement or no measurement.
    ///
    /// FALSIFIER (L28): make `fast_cost_prior` ignore its `heic_accelerated` argument and the
    /// accelerated rows redden; make `costly_by_prior` consult the measured bits and the
    /// "a measurement cannot make it costly" row reddens.
    #[test]
    fn an_accelerated_heic_lane_is_jpeg_like_on_both_posture_predicates() {
        let heic = FastCostView::bit_of(SrcKind::Heic);
        // The software lane, unchanged: costly on both predicates before any measurement lands.
        let soft = FastCostView::for_test(0, 0, false);
        assert!(soft.costly(SrcKind::Heic), "software HEVC narrows the runway");
        assert!(soft.costly_by_prior(SrcKind::Heic), "…and caps the pool");
        // The accelerated lane: cheap on both, exactly as JPEG is.
        let hw = FastCostView::for_test(0, 0, true);
        assert!(!hw.costly(SrcKind::Heic), "a hardware lane keeps the full prefetch runway");
        assert!(!hw.costly_by_prior(SrcKind::Heic), "…and is not capped");
        assert_eq!(
            (hw.costly(SrcKind::Heic), hw.costly_by_prior(SrcKind::Heic)),
            (hw.costly(SrcKind::Jpeg), hw.costly_by_prior(SrcKind::Jpeg)),
            "JPEG-LIKE is the literal claim: the two formats answer identically"
        );
        // …and no measurement can drag it back, which is the half that would have been a fight. A
        // window of slow samples cannot tighten a Cheap prior (`fast_cost_step`'s one-way rule), so
        // the MEASURED bit is simply never set for this slot — asserted here by setting it anyway
        // and requiring both predicates to hold.
        let hw_measured_slow = FastCostView::for_test(heic, heic, true);
        assert!(
            !hw_measured_slow.costly_by_prior(SrcKind::Heic),
            "the CAP follows the lane prior alone — a measurement cannot make a hardware lane costly"
        );
        assert_eq!(
            fast_cost_step(FastCost::Cheap, FastCost::Cheap, 5_000, None),
            FastCost::Cheap,
            "…and the step function will not tighten a Cheap prior whatever the window says"
        );
    }

    /// v0.8.149 (F1) — **THE SERVICE-AWARE PRIOR, THE WHOLE STATE MACHINE, AS A TABLE.**
    ///
    /// The E6 audit's one RED: v0.8.148 set the HEIC prior from the boot CAPABILITY probe, so a
    /// folder the lane DECLINES ran WIC's cost with WIC's protections switched off — measured 4.3x
    /// worse on the fast median and 5.4-8.5x worse on the visible frame than the same binary with
    /// the lane disabled. Every row below is one of the folder shapes that produces.
    ///
    /// FALSIFIER (L28): start the machine in `Serving` and the B1 row reddens (the decline-heavy
    /// folder is the regression); drop the `served == 0 && declined >= 4` shape and the B1 row
    /// reddens at four declines; drop the last-8 fraction shape and the "folder that TURNS" row
    /// reddens; let `Declining` promote again and the no-flapping row reddens; lower
    /// `HW_SERVICE_PROMOTE` to 1 and the "one serve is not evidence" row reddens.
    #[test]
    fn the_heic_prior_asks_whether_the_lane_is_serving_this_folder() {
        use HwService::*;
        // ── EVERY FOLDER OPENS COSTLY. This is the whole fix in one assertion: capability is not
        // service, and the moment the posture exists for is the open, when nothing is known.
        assert_eq!(
            fast_cost_prior(SrcKind::Heic, false),
            FastCost::Costly,
            "an unproven folder is a costly folder — the v0.8.147 posture, fully armed"
        );

        // ── (a) THE B1 FOLDER: single-item/non-grid HEICs (Windows, Android, Adobe). The lane
        // declines every one of them, nothing is ever served, and the posture must NOT stand down.
        let mut st = Unproven;
        for d in 1..=3u32 {
            st = hw_service_step(st, 0, d, 0, d);
            assert_eq!(st, Unproven, "{d} decline(s) is not yet a verdict");
        }
        st = hw_service_step(st, 0, 4, 0, 4);
        assert_eq!(st, Declining, "four declines and nothing served IS a verdict, and it is said out loud");
        // …and it stays said. A stray serve later cannot re-promote a latched folder.
        assert_eq!(hw_service_step(st, 2, 4, 2, 6), Declining, "no flapping: the latch holds for the folder");

        // ── (b) THE PHONE FOLDER: grids, served. Two is the promotion, one is not.
        assert_eq!(hw_service_step(Unproven, 1, 0, 1, 1), Unproven, "one serve is not evidence");
        assert_eq!(hw_service_step(Unproven, 2, 0, 2, 2), Serving, "…two is, and it fires within ~2 files");
        assert_eq!(
            fast_cost_prior(SrcKind::Heic, true),
            FastCost::Cheap,
            "and a serving folder is JPEG-like, which is the E5 posture — now earned per folder"
        );

        // ── (c) THE FOLDER THAT TURNS: phone originals first, exported files after. The fraction
        // rule is what takes the posture back, and it needs a full window before it speaks.
        assert_eq!(hw_service_step(Serving, 9, 3, 1, 7), Serving, "seven attempts is not a window yet");
        assert_eq!(
            hw_service_step(Serving, 9, 4, 1, 8),
            Declining,
            "1 of the last 8 is under a quarter — the tail arrived and the protections come back"
        );
        assert_eq!(
            hw_service_step(Serving, 9, 4, 2, 8),
            Serving,
            "…but 2 of 8 is NOT under a quarter: a mixed folder that is still half-served keeps the lane"
        );

        // ── the two shapes of the predicate itself, stated separately.
        assert!(hw_service_declines_dominate(0, HW_SERVICE_DECLINE_FLOOR, 0, 4));
        assert!(!hw_service_declines_dominate(0, HW_SERVICE_DECLINE_FLOOR - 1, 0, 3));
        assert!(hw_service_declines_dominate(9, 40, 1, HW_SERVICE_RECENT), "1/8 < 1/4");
        assert!(!hw_service_declines_dominate(9, 40, 2, HW_SERVICE_RECENT), "2/8 is exactly 1/4, so no");
        assert!(
            !hw_service_declines_dominate(9, 40, 0, HW_SERVICE_RECENT - 1),
            "a short window says nothing — a folder of 7 photos must not be judged on a rule for 8"
        );

        // ── AND IT IS A ROUTE COUNT, NOT A MEASUREMENT. R1's rule is untouched: nothing here reads a
        // millisecond, and the cap still follows the prior alone.
        assert!(FastCostView::for_test(0, 0, false).costly_by_prior(SrcKind::Heic));
        assert!(!FastCostView::for_test(0, 0, true).costly_by_prior(SrcKind::Heic));
    }

    /// v0.8.149 (F1/B9) — **A PROMOTION DROPS THE MEASUREMENT IT INVALIDATES.**
    ///
    /// The audit's B9: a fast-cost window that closes BEFORE the reclassification latches the narrow
    /// runway past it. The manifest ruled that start-Costly dissolves the pre-probe half of it, and
    /// asked for that to be VERIFIED rather than asserted — so here it is, and it turns out
    /// start-Costly alone is not enough: F1 makes the prior change INSIDE a folder, which is a
    /// second way for a stale measured bit to outlive the prior it was taken under.
    ///
    /// Two independent defences, and this row fails if either is removed. The structural one is in
    /// [`FastCostView::costly`] (a Cheap prior can never read costly, whatever the bits say); the
    /// evidential one is `reset_fast_cost_heic` (the window that timed WIC is dropped when the lane
    /// starts serving, because it was timing a different engine).
    ///
    /// FALSIFIER (L28): delete the prior-first guard in `costly` and the "a stale measured bit
    /// cannot narrow a serving lane" row reddens.
    #[test]
    fn a_measurement_taken_under_the_old_prior_cannot_outlive_it() {
        let heic = FastCostView::bit_of(SrcKind::Heic);
        // The pre-promotion world: prior Costly, a window closed and measured it Costly. Correct,
        // and B9's premise — this really is what a folder's first sixteen WIC decodes produce.
        let before = FastCostView::for_test(heic, heic, false);
        assert!(before.costly(SrcKind::Heic), "narrow runway while the lane is not serving: correct");
        // The lane then starts serving. The SAME bits are still set (a reader that took them a
        // moment earlier, or a window that closed on the very decode that promoted).
        let after = FastCostView::for_test(heic, heic, true);
        assert!(
            !after.costly(SrcKind::Heic),
            "a stale measured bit cannot narrow a serving lane — the one-way rule, enforced on the \
             READ as well as at the fold"
        );
        assert!(!after.costly_by_prior(SrcKind::Heic), "…and the cap agrees, as it always did");
        // JPEG remains pinned; full-raster formats can now adapt to measured cost.
        for k in [SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp, SrcKind::Gif] {
            let bit = FastCostView::bit_of(k);
            assert_eq!(FastCostView::for_test(bit, bit, false).costly(k), adaptive_raster_cost(k), "{k:?} measured-cost policy");
        }
        // …and the software lane's runway can still be relaxed by a measurement, which is the whole
        // point of the runway being separable from the cap. This is the row that fails if the guard
        // is written as "ignore the bits entirely".
        //
        // v0.8.151 (F1) — RE-EXPRESSED, because as written this row was ALSO the bug's alibi. The
        // triple `(known=heic, measured=0, accelerated=false)` has two provenances that the READ
        // cannot tell apart: (a) a software folder whose window genuinely closed Cheap — the case
        // named here, which must widen — and (b) a HARDWARE folder's sixteen served decodes,
        // followed by a device loss that flipped `accelerated` to false underneath them. v0.8.149
        // asserted (a) as desired behaviour and thereby pinned (b), which is why nothing caught the
        // de-latch. The distinction is not made at the read and CANNOT be: it is made by dropping
        // the bits at the loss, which is `hw_lane_lost`'s job and which
        // `a_lost_hardware_lane_drops_the_window_it_was_measured_under` pins directly. So this row
        // now says exactly what it is entitled to say — a view CONSTRUCTED with these bits widens —
        // and the claim about the post-loss process state lives where the process state does.
        let relaxed = FastCostView::for_test(heic, 0, false);
        assert!(
            !relaxed.costly(SrcKind::Heic),
            "a measured-cheap SOFTWARE HEIC still widens its runway — and this is a statement about \
             a view built from these bits, NOT about what the process holds after a device loss \
             (the two triples are identical; see hw_lane_lost)"
        );
    }

    /// v0.8.151 (F1) — **A LOST HARDWARE LANE DROPS THE WINDOW IT WAS MEASURED UNDER.**
    ///
    /// The hardening wave's F1, verified live before it was fixed. The sequence, all of it real:
    /// a folder's decodes are served by the D3D11VA lane, so `note_fast_cost` computes a Cheap
    /// prior, `fast_cost_step` short-circuits Cheap→Cheap, and the publish sets `FAST_COST_KNOWN`'s
    /// HEIC bit while CLEARING its measured bit. Then the device goes away. `lane_live()` is false,
    /// so the prior is Costly again — but `known` is set and `measured` is not, and
    /// [`FastCostView::costly`] reads that pair as "measured cheap". The tick therefore kept the
    /// FULL 105+35 runway on WIC, whose seconds-per-frame decodes are the entire reason the narrow
    /// runway exists, while the de-latch's own log line said it was armed again.
    ///
    /// This row drives the PROCESS statics, not a `for_test` view, because the bug lived in the
    /// gap between them: every `for_test` row in this module passed throughout.
    ///
    /// FALSIFIER (L28): make `hw_lane_lost` return `hw_lane_lost_line(reason)` without the
    /// `reset_fast_cost_heic()` call — v0.8.149 exactly — and the `costly` row reddens with the
    /// full runway still in place.
    ///
    /// macOS-gated (2026-08-08, the round-7 sync's one runner catch): `heic_fast_accelerated()`
    /// is cfg-true on macOS — the flagged merge-gate tautology (QUEUE 3h) — so the post-loss
    /// prior cannot read COSTLY there; the classification this test pins is compile-time inert
    /// on mac by that stub's own declaration. UN-GATE when the tautology is resolved at the
    /// v1.0 merge gate — this test is that resolution's ready-made falsifier.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_lost_hardware_lane_drops_the_window_it_was_measured_under() {
        let bit = 1u32 << cost_slot(SrcKind::Heic);
        // The state sixteen hardware-served fast decodes leave behind, written to the same statics
        // `note_fast_cost` writes.
        FAST_COST_KNOWN.store(bit, Ordering::Relaxed);
        FAST_COST_MEASURED.store(0, Ordering::Relaxed);
        // The lane is not live in a test binary, so the view's prior is already the post-loss one —
        // which is the whole point: this is what the tick saw, and it read CHEAP.
        assert!(
            !fast_cost_view().costly(SrcKind::Heic),
            "premise: with the hardware window still held, the tick reads HEIC as cheap"
        );

        // The device goes away.
        let line = hw_lane_lost("the decode device was removed");

        assert!(
            fast_cost_view().costly(SrcKind::Heic),
            "after the de-latch the runway class is COSTLY again — the measurement that said \
             otherwise was timing the video engine"
        );
        assert_eq!(
            costly_prefetch_window((105, 35)),
            (COSTLY_PREFETCH_AHEAD, COSTLY_PREFETCH_BEHIND),
            "…and that class narrows the runway to (8, 3), which is the protection the line promises"
        );
        // The sentence and the invalidation come out of ONE call, which is the shape of the fix.
        assert!(
            line.starts_with("pool posture: HEIC reclassified COSTLY (hardware lane lost:"),
            "{line}"
        );
        assert!(line.contains("narrow runway"), "it promises the runway: {line}");

        // Idempotent: a second call (the latch in `hwheic::lane_lost` makes it unreachable, but the
        // support half must not depend on that) changes nothing and says the same thing.
        let again = hw_lane_lost("the decode device was removed");
        assert_eq!(again, line);
        assert!(fast_cost_view().costly(SrcKind::Heic));

        // Leave the statics as a fresh folder would — this is process-global state shared with
        // every other test in the binary, and `reset_fast_cost` is the app's own way to say so.
        reset_fast_cost();
    }

    /// v0.8.99 (H4): WHICH detail decodes starve the pool, and WHEN the fast window collapses.
    /// The two halves of the throttle predicate, spelled out as a table.
    ///
    /// FALSIFIER (L28): drop the `detail_cpu_busy` term from `collapse_fast_window` and every HEIC
    /// row fails — which is the v0.8.98 behaviour and the measured >5 s zoom. Drop `!moving` and
    /// the motion rows fail (a decode left in flight when the user takes off again belongs to a
    /// shot they are leaving; starving the fast tier for it is the G7 lesson). Make
    /// `detail_decode_is_cpu_bound` ignore `nvjpeg_ready` and the nvJPEG row fails — pure-JPEG
    /// browsing on this machine would silently change behaviour, which the round forbids. Make it
    /// ignore `raw` and the RAW row fails.
    #[test]
    fn only_a_non_accelerated_detail_decode_collapses_the_browse_window() {
        // ── which decodes are CPU-bound (`jpeg_source` = SrcKind::Jpeg, incl. a RAW-only preview).
        assert!(
            detail_decode_is_cpu_bound(false, true, false, false),
            "HEIC / PNG / TIFF: nvJPEG cannot touch them — one thread, full native frame"
        );
        assert!(
            detail_decode_is_cpu_bound(false, false, true, false),
            "a JPEG on a box with no working nvJPEG is a CPU full decode like any other"
        );
        assert!(
            !detail_decode_is_cpu_bound(false, true, true, false),
            "BYTE-PIN: an nvJPEG-served JPEG costs the CPU pool nothing — the predicate is a no-op \
             for pure-JPEG folders on this machine, exactly as v0.8.98 behaved"
        );
        assert!(
            !detail_decode_is_cpu_bound(true, false, false, false),
            "a RAW develop is out of scope for v0.8.99 — its own path, its own cost model, no HEIC"
        );
        assert!(
            !detail_decode_is_cpu_bound(true, true, true, false),
            "…RAW wins over every other input"
        );
        // ── v0.8.149 (F5): THE NO-COLLAPSE ROW. The whole point of the epic reaching this predicate.
        assert!(
            !detail_decode_is_cpu_bound(false, false, false, true),
            "an ACCELERATED-lane HEIC detail decode runs on the video engine, so it is not competing \
             for cores and collapsing an 18-worker prefetch window to protect it gives up the \
             browse's read-ahead for nothing"
        );
        assert!(
            detail_decode_is_cpu_bound(false, false, false, false),
            "…and the SAME file on a lane that is not serving it is a full software HEVC decode on \
             one worker — H4's original case, and it still collapses"
        );
        assert!(
            !collapse_fast_window(false, detail_decode_is_cpu_bound(false, false, false, true), false),
            "end to end: hardware HEIC at the detail tier leaves the fast window OPEN"
        );
        assert!(
            collapse_fast_window(false, detail_decode_is_cpu_bound(false, false, false, false), false),
            "…and software HEIC still shuts it, which is the protection a declining folder needs"
        );

        // ── and when the window collapses. Truth table, all eight rows.
        assert!(!collapse_fast_window(false, false, false), "idle: the window stays open");
        assert!(collapse_fast_window(true, false, false), "G7, unchanged: an ROI decode collapses it");
        assert!(
            collapse_fast_window(false, true, false),
            "v0.8.99: …and so does a CPU-bound DETAIL decode — the >5 s HEIC zoom, unprotected \
             until now because ROI only engages above detail_cap and a 48 MP HEIC is below it"
        );
        assert!(collapse_fast_window(true, true, false), "both at once still collapses");
        for roi in [false, true] {
            for det in [false, true] {
                assert!(
                    !collapse_fast_window(roi, det, true),
                    "MOVING (roi={roi} det={det}): the fast tier wins during any active motion — \
                     the decode in flight belongs to a shot the user is leaving"
                );
            }
        }
    }

    // ── v0.8.111: the HEIC pool posture ──────────────────────────────────────────────────────

    /// LEVER 1, part 1 — WHICH formats are costly, and the one-way measurement rule.
    ///
    /// FALSIFIER (L28): make `fast_cost_prior` classify by extension rather than by decode lane
    /// (drop the `heic_accelerated` term) and the macOS row fails — the Mac's Image I/O decode is
    /// hardware-accelerated, H4 already counts it as such, and narrowing that browse would be a
    /// regression on a trunk that never had the contention. Let `fast_cost_step` TIGHTEN a Cheap
    /// prior and the JPEG byte-pin row fails — a 48 MP JPEG can measure in the hundreds of ms under
    /// 18-way contention, so a two-way rule would quietly narrow the JPEG window this round promised
    /// not to touch. Collapse `FAST_COST_RELAX_MS` and `FAST_COST_TIGHTEN_MS` to one threshold and
    /// the deadband row fails (the window could then oscillate 8+3 ↔ 105+35 on a folder sitting at
    /// the edge).
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn fast_cost_class_keys_off_the_decode_lane_and_measurement_may_only_relax() {
        use FastCost::*;
        // The prior is about the DECODER, not the file. Same extension, opposite answers.
        assert_eq!(
            fast_cost_prior(SrcKind::Heic, false),
            Costly,
            "software HEVC (Windows Store codec): seconds per 48 MP frame"
        );
        assert_eq!(
            fast_cost_prior(SrcKind::Heic, true),
            Cheap,
            "hardware HEIC (macOS Image I/O): H4 counts it accelerated, so must this"
        );
        for k in [
            SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp,
            SrcKind::Jxl, SrcKind::Bmp, SrcKind::Gif, SrcKind::Unsupported,
        ] {
            assert_eq!(fast_cost_prior(k, false), Cheap, "{k:?} keeps the full v0.8.110 window");
        }

        // THE BYTE-PIN: nothing a measurement says can narrow a Cheap-prior format.
        for med in [0, FAST_COST_TIGHTEN_MS, 5_000, u32::MAX] {
            assert_eq!(
                fast_cost_step(Cheap, Cheap, med, Some(med)),
                Cheap,
                "a Cheap prior stays Cheap at med={med}ms — measurement may only RELAX"
            );
        }

        // A Costly prior relaxes when the QUIET frames are genuinely quick (a 12 MP HEIC master)…
        let quick = Some(FAST_COST_RELAX_MS - 1);
        assert_eq!(fast_cost_step(Costly, Costly, 4_000, quick), Cheap);
        // …and re-tightens when the window is not (a 48 MP one).
        assert_eq!(fast_cost_step(Costly, Cheap, FAST_COST_TIGHTEN_MS, quick), Costly);
        assert_eq!(fast_cost_step(Costly, Cheap, 1_800, None), Costly);
        // THE DEADBAND between the two bands holds whatever the current class is — no oscillation.
        assert!(FAST_COST_RELAX_MS < FAST_COST_TIGHTEN_MS, "the bands must not overlap");
        for med in [FAST_COST_RELAX_MS, FAST_COST_TIGHTEN_MS - 1] {
            assert_eq!(fast_cost_step(Costly, Costly, med, Some(med)), Costly, "deadband holds Costly");
            assert_eq!(fast_cost_step(Costly, Cheap, med, Some(med)), Cheap, "deadband holds Cheap");
        }

        // v0.8.112 (R1b/R1c): `relax == None` is "no relax may be CONSIDERED" — the window held too
        // few unloaded samples, or this folder already spent its one relax. It must never be read as
        // "relax": a saturated window is exactly the evidence the flood produces about itself.
        for med in [0, FAST_COST_RELAX_MS - 1, 10_000] {
            assert_eq!(
                fast_cost_step(Costly, Costly, med, None),
                Costly,
                "no unloaded evidence (med={med}ms) → the class HOLDS, whatever the loaded median says"
            );
        }
        // …and a quiet median inside the deadband is not a relax either.
        assert_eq!(fast_cost_step(Costly, Costly, 300, Some(FAST_COST_RELAX_MS)), Costly);
    }

    /// v0.8.112 (R1b/R1c) — WHAT A CLOSED WINDOW IS ALLOWED TO SAY: relax only from unloaded
    /// evidence, only once per folder, and re-judge a relaxed class fast.
    ///
    /// The owner's folder is the case: 12/24/48 MP HEICs in one directory, one per-FORMAT class. A
    /// run of small files closes a window whose samples were taken under the cap; v0.8.111 relaxed
    /// on that alone. Now the loaded samples are discarded from the relax decision, the relax is
    /// spent for the folder once taken, and the way back is 4 frames rather than 16.
    ///
    /// v0.8.114 (V3): the sample shapes below are the ones the annotation can ACTUALLY emit. Under
    /// v0.8.112's pop-time annotation a capful of four recorded 1, 2, 3, 4 — the workers pop
    /// serially under the pump mutex — so a 16-of-16-saturated window was unreachable at cap = 4 and
    /// two ordinary capfuls always met the quorum. [`costly_regime_max`] re-reads the concurrency at
    /// COMPLETION and keeps the max, so a capful that ran four-wide is filed as four-wide.
    ///
    /// FALSIFIER (L28): count saturated samples in the relax median and the mixed row relaxes on a
    /// median (250) it must not; drop the `FAST_COST_MIN_QUIET` quorum and a single quick frame in a
    /// loaded window relaxes the class; ignore `relax_spent` and the flap row fails; make
    /// `fast_cost_window_len` ignore the relaxed state and the probation row fails — a wrong relax
    /// would then hold for a full 16-frame window, which at 8+3 vs 105 forward is the difference the
    /// audit's P2 measured. Revert `costly_regime_max` to `at_pop` and the CAPFUL row below fails:
    /// half of every saturated capful would be filed as unloaded evidence.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn a_window_relaxes_only_on_unloaded_evidence_and_only_once_per_folder() {
        use FastCost::*;
        // A quiet window of genuinely quick frames (a 12 MP HEIC master, pool nearly idle).
        let quiet: Vec<(u32, u32)> = (0..16).map(|_| (200u32, 1u32)).collect();
        let (all, relax) = fast_cost_window_decision(&quiet, false);
        assert_eq!((all, relax), (200, Some(200)), "unloaded evidence speaks for itself");
        assert_eq!(fast_cost_step(Costly, Costly, all, relax), Cheap);

        // THE CAPFUL, as the annotation now records it: four jobs popped serially (regimes 1..4 at
        // pop) that all ran together, so all four complete seeing four in flight.
        let capful: Vec<u32> =
            (1..=4).map(|at_pop| costly_regime_max(at_pop, 4)).collect();
        assert_eq!(capful, vec![4, 4, 4, 4], "a capful that ran four-wide is filed four-wide");
        // …and a decode that genuinely ran alone stays quiet: nothing joined it.
        assert_eq!(costly_regime_max(1, 1), 1);

        // THE OWNER'S SHAPE: four saturated capfuls of the same 200 ms samples. The window has no
        // unloaded evidence at all → no relax may be considered.
        let loaded: Vec<(u32, u32)> =
            (0..4).flat_map(|_| capful.iter().map(|&r| (200u32, r))).collect();
        assert_eq!(loaded.len(), 16);
        let (all, relax) = fast_cost_window_decision(&loaded, false);
        assert_eq!((all, relax), (200, None), "every sample saturated → nothing to relax on");
        assert_eq!(fast_cost_step(Costly, Costly, all, relax), Costly);

        // A window with a FEW quiet samples still has to clear the quorum.
        let mut thin = loaded.clone();
        for s in thin.iter_mut().take(FAST_COST_MIN_QUIET - 1) {
            *s = (200, 1);
        }
        assert_eq!(fast_cost_window_decision(&thin, false).1, None, "below the quorum: silent");
        let mut enough = loaded.clone();
        for s in enough.iter_mut().take(FAST_COST_MIN_QUIET) {
            *s = (200, 1);
        }
        assert_eq!(fast_cost_window_decision(&enough, false).1, Some(200), "quorum met: it speaks");

        // ONE RELAX PER FOLDER — the latch silences the relax however good the evidence looks.
        assert_eq!(fast_cost_window_decision(&quiet, true).1, None, "the folder's relax is spent");
        assert_eq!(fast_cost_step(Costly, Costly, 200, None), Costly);

        // PROBATION: a relaxed class is re-judged on 4 frames, everything else on 16.
        assert_eq!(fast_cost_window_len(Costly, Cheap), FAST_COST_PROBATION_WINDOW);
        assert!(FAST_COST_PROBATION_WINDOW < FAST_COST_WINDOW, "the way back must be the fast one");
        assert_eq!(fast_cost_window_len(Costly, Costly), FAST_COST_WINDOW);
        assert_eq!(fast_cost_window_len(Cheap, Cheap), FAST_COST_WINDOW, "a JPEG window is untouched");
        // …and a probation window of 48 MP frames tightens it straight back.
        let heavy: Vec<(u32, u32)> = (0..FAST_COST_PROBATION_WINDOW).map(|_| (2_800u32, 4u32)).collect();
        let (all, relax) = fast_cost_window_decision(&heavy, true);
        assert_eq!(fast_cost_step(Costly, Cheap, all, relax), Costly, "the 48 MP region re-tightens");
    }

    /// LEVER 1, part 2 — the RUNWAY: how far a costly format is prefetched, and the two things the
    /// narrowing must never do.
    ///
    /// FALSIFIER (L28): drop the `.min(full)` clamps in `costly_prefetch_window` and the
    /// squeezed-window / collapsed-window rows fail — a byte-budget-clamped window (or a G7/H4
    /// collapse to (0,0)) would be WIDENED by the posture, which is the opposite of its purpose and
    /// would resurrect the very thrash the capacity clamp exists to prevent. Make `prefetch_admits`
    /// exclude distance 0 and the displayed-shot row fails — the collapse has always meant "c only",
    /// never "nothing".
    #[test]
    fn the_costly_runway_only_ever_takes_window_away() {
        // The owner's box: capacity 105 + 35 → the short costly runway.
        assert_eq!(costly_prefetch_window((105, 35)), (COSTLY_PREFETCH_AHEAD, COSTLY_PREFETCH_BEHIND));
        // An already-squeezed window is NOT widened (39 MB frames measured 52+17 in the field).
        assert_eq!(costly_prefetch_window((5, 2)), (5, 2), "a smaller capacity window wins");
        // A G7/H4 collapse stays a collapse.
        assert_eq!(costly_prefetch_window((0, 0)), (0, 0));

        let win = (8usize, 3usize);
        assert!(prefetch_admits(100, 100, win), "the DISPLAYED shot is always inside");
        assert!(prefetch_admits(108, 100, win), "the far edge of the forward runway");
        assert!(!prefetch_admits(109, 100, win), "…and one past it is out");
        assert!(prefetch_admits(97, 100, win), "the far edge of the backward runway");
        assert!(!prefetch_admits(96, 100, win), "…and one past it is out");
        assert!(prefetch_admits(0, 0, (0, 0)), "a collapsed window still means 'c only', not 'none'");
        assert!(!prefetch_admits(1, 0, (0, 0)));
    }

    /// v0.8.113 — THE METER'S DENOMINATOR IS A TARGET, AND A PAUSE IS NOT ONE.
    /// v0.8.114 (V4) — …and the target is counted PER SHOT, not per folder.
    ///
    /// The second argument is now [`meter_attempted`]'s per-direction count instead of the raw
    /// `pf_win`; every v0.8.113 row below is preserved because in a PURE folder the two agree (a
    /// pure-HEIC folder attempts exactly the runway, a cheap folder exactly the window). The mixed
    /// folder is the row that could not be written before.
    ///
    /// FALSIFIER (L28): revert `meter_available` to an unconditional
    /// `Some((…min…, …min…))`, i.e. delete the `!= (0,0)` gate — and the two collapse rows fail: a
    /// G7/H4 pause would again hand the meter a 0/0 reading, which is the owner's vanishing
    /// indicator. Feed it `pf_win` instead of `meter_attempted` (v0.8.112's R6) and the MIXED row
    /// fails: one HEIC anywhere in the window would collapse a JPEG folder's denominator to 8+3 and
    /// the bar would read ~100 % green with ~100 forward frames cold.
    #[test]
    fn the_cache_meter_denominator_is_the_steady_target_not_the_pause() {
        // STEADY, cheap folder: the retention window is the target (nothing narrows it).
        assert_eq!(meter_available((78, 26), (78, 26), 500, 1000), Some((78, 26)));
        // STEADY, costly posture in force: the RUNWAY is the target — the R6 rule, preserved.
        assert_eq!(
            meter_available((78, 26), costly_prefetch_window((78, 26)), 500, 1000),
            Some((COSTLY_PREFETCH_AHEAD, COSTLY_PREFETCH_BEHIND)),
            "a HEIC folder is measured against what it is trying to prefetch"
        );
        // FOLDER EDGES are real target clamps, not pauses: one side goes to 0 and the meter still
        // publishes (that is how "10 shots left, all cached" draws as one short full-green half).
        assert_eq!(meter_available((78, 26), (78, 26), 0, 1000), Some((78, 0)), "first shot");
        assert_eq!(meter_available((78, 26), (78, 26), 999, 1000), Some((0, 26)), "last shot");
        // …including a folder SHORTER than the window on both sides at once.
        assert_eq!(meter_available((78, 26), (78, 26), 0, 2), Some((1, 0)), "a two-shot folder");

        // THE PAUSES. G7/H4 collapses the window for the duration of a decode the user is waiting
        // on; the folder-open priming hold does the same. Neither is a target → HOLD.
        assert_eq!(meter_available((0, 0), (0, 0), 500, 1000), None, "the G7/H4 window collapse");
        assert_eq!(meter_available((0, 0), (0, 0), 0, 1000), None, "…at the folder's first shot too");
        // A one-sided zero that is NOT an edge is still a pause on the side that matters: at the
        // LAST shot with the behind window collapsed there is nothing left to measure at all.
        assert_eq!(meter_available((78, 0), (78, 0), 999, 1000), None);
        // …but the same collapsed-behind window mid-folder still has a forward target.
        assert_eq!(meter_available((78, 0), (78, 0), 500, 1000), Some((78, 0)));
    }

    /// v0.8.114 (V4) — THE PER-SHOT DENOMINATOR. `pf_win` is folder-grain by design
    /// (`(lo..=hi).any(is_costly)`) because it is a POSTURE statement for a log field; promoting it
    /// into a user-facing denominator made a mixed folder lie.
    ///
    /// FALSIFIER (L28): drop the `!costly(i)` arm (count only what the runway admits) and the mixed
    /// row collapses to 8+3 — v0.8.112's bar, ~100 % green over ~100 cold frames. Drop the
    /// `prefetch_admits` arm (count everything) and the pure-HEIC row reports 78 forward frames the
    /// app is not trying to decode — the permanently-red bar R6 was written to remove.
    #[test]
    fn the_meter_counts_what_is_actually_being_attempted_per_shot() {
        let win = costly_prefetch_window((78, 26));
        let all_cheap = |_: usize| false;
        let all_costly = |_: usize| true;

        // A JPEG folder: every frame in the retention window is being attempted.
        assert_eq!(meter_attempted((78, 26), win, 500, 1000, all_cheap), (78, 26));
        // A pure HEIC folder: only the runway is.
        assert_eq!(
            meter_attempted((78, 26), win, 500, 1000, all_costly),
            (COSTLY_PREFETCH_AHEAD, COSTLY_PREFETCH_BEHIND)
        );
        // THE MIXED FOLDER — the ordinary iPhone-import shape: JPEG exports beside HEIC originals.
        // Every JPEG in the window is being prefetched; only the nearest 8/3 HEICs are.
        let odd_is_costly = |i: usize| i % 2 == 1;
        let (ahead, behind) = meter_attempted((78, 26), win, 500, 1000, odd_is_costly);
        assert_eq!(ahead, 39 + 4, "39 cheap frames ahead + the 4 costly ones inside the 8-runway");
        assert_eq!(behind, 13 + 2, "13 cheap frames behind + the 2 costly ones inside the 3-runway");
        assert!(
            meter_available((78, 26), (ahead, behind), 500, 1000).unwrap().0 > 8,
            "the bar is measured against ~43 forward frames, not the 8 v0.8.112 reported"
        );

        // The folder's own edges clamp the count, so the meter never counts frames that do not exist.
        assert_eq!(meter_attempted((78, 26), win, 0, 5, all_cheap), (4, 0), "first shot of 5");
        assert_eq!(meter_attempted((78, 26), win, 4, 5, all_cheap), (0, 4), "last shot of 5");
        // A collapsed window attempts nothing, which is what makes the meter HOLD.
        assert_eq!(meter_attempted((0, 0), (0, 0), 500, 1000, all_costly), (0, 0));
    }

    /// LEVER 2 — the costly share of the pool.
    ///
    /// FALSIFIER (L28): make `costly_prefetch_cap` return the whole pool and the 18-worker row
    /// fails — that IS v0.8.110, where 18 workers took 18 multi-second HEVC decodes and the
    /// displayed shot's own decode waited 9966 ms behind them. Drop the floor of 2 and the tiny-box
    /// row fails (a 4-worker machine would serialise its browse behind one decode).
    #[test]
    fn costly_prefetch_holds_only_a_bounded_share_of_the_pool() {
        assert_eq!(costly_prefetch_cap(18), 4, "the owner's box: 4 of 18 — 14 stay free");
        assert_eq!(costly_prefetch_cap(10), 2, "a 12-core box");
        assert_eq!(costly_prefetch_cap(6), 2, "an 8-core box floors at 2, never 1");
        assert_eq!(costly_prefetch_cap(4), 2, "the pool floor still browses in parallel");
        assert_eq!(costly_prefetch_cap(64), 6, "and a huge box cannot re-create the flood");
        for w in [4usize, 6, 8, 10, 12, 16, 18, 24, 64] {
            assert!(costly_prefetch_cap(w) < w, "the cap always leaves workers free (w={w})");
        }
        // v0.8.114 — THE CEILING the instrument actually reports: the cap plus the ONE exempt
        // admission (the displayed shot's own frame). `costly=5/4` on the owner's box is this
        // number, not a broken cap. The boot line and the `costly=` doc quote it from here.
        assert_eq!(costly_prefetch_ceiling(costly_prefetch_cap(18)), 5);
        for w in [4usize, 6, 18, 64] {
            let cap = costly_prefetch_cap(w);
            assert_eq!(costly_prefetch_ceiling(cap), cap + 1);
            assert!(costly_prefetch_ceiling(cap) <= w, "the ceiling still fits the pool (w={w})");
        }
    }

    /// v0.8.157 (§1/§4/§5) — THE THREE NEW LEVERS PARSE THE WAY THEIR DEFAULTS REQUIRE, and the two
    /// defaults are OPPOSITE.
    ///
    /// `FALCON_FRAME_PROF` is default-OFF and arms on exactly `"1"` (the `FALCON_CLASSIC_POSTURE`
    /// precedent). `FALCON_SETTINGS_THROTTLE` is default-ON because the owner's ruling makes the
    /// throttle the PRODUCT behaviour, so it must disarm on exactly `"0"` and on nothing else — the
    /// `FALCON_HW_HEIC` precedent. Getting either default backwards is a silent shipped behaviour
    /// change, which is why the parses are pure functions with rows rather than inline `==`s.
    ///
    /// `FALCON_HEIC_LANE_CAP` takes a NUMBER, and every non-number must mean "unarmed": a typo that
    /// silently armed a cap of some default nobody chose would be a posture change from a shell.
    ///
    /// FALSIFIER (L28): make `settings_throttle_from_env` mirror the others (`v == Some("1")`) and
    /// the DEFAULT-ON row reddens — the ruled product behaviour would ship off unless every launch
    /// exported the variable. Drop the `> 0` filter on the cap and the `=0` row reddens: zero would
    /// arm a cap of zero, i.e. stop speculative HEIC prefetch entirely, which is the "stop" the
    /// owner's ruling explicitly refused.
    #[test]
    fn the_three_new_levers_parse_the_way_their_defaults_require() {
        // §1 — default OFF.
        assert!(frame_prof_from_env(Some("1")));
        assert!(!frame_prof_from_env(None), "unset is off");
        assert!(!frame_prof_from_env(Some("0")));
        assert!(!frame_prof_from_env(Some("")), "empty is not an arm");
        // §4 — default ON; only an explicit zero disarms. (v0.8.160, Y11: the line above this one
        // asserted `settings_throttle_enabled_default_is_on()`, a helper whose entire body was
        // `settings_throttle_from_env(None)` — the same expression as the next assert, twice.)
        assert!(settings_throttle_from_env(None), "UNSET means the ruled behaviour is in force");
        assert!(settings_throttle_from_env(Some("1")));
        assert!(settings_throttle_from_env(Some("")), "an exported-but-empty variable is not a veto");
        assert!(!settings_throttle_from_env(Some("0")), "the dev revert, and only this");
        // §5 — a number, or nothing.
        assert_eq!(heic_lane_cap_from_env(Some("4")), Some(4));
        assert_eq!(heic_lane_cap_from_env(Some(" 4 ")), Some(4), "a shell's whitespace is not a typo");
        assert_eq!(heic_lane_cap_from_env(None), None, "UNSET = today's behaviour, the default");
        assert_eq!(heic_lane_cap_from_env(Some("0")), None, "0 = off, never 'cap at zero'");
        assert_eq!(heic_lane_cap_from_env(Some("-1")), None);
        assert_eq!(heic_lane_cap_from_env(Some("yes")), None, "a typo must not arm a posture");
        assert_eq!(heic_lane_cap_from_env(Some("")), None);
    }

    /// v0.8.157 (§5) — THE LANE CAP LEVER MAY ONLY TIGHTEN.
    ///
    /// v0.8.112 (R1) made it structurally impossible for a MEASUREMENT to lift the concurrency cap,
    /// because a run of small files closing a fast window would otherwise hand eighteen workers back
    /// to software HEVC. A lever read from the environment is the same hazard with a shorter path:
    /// `FALCON_HEIC_LANE_CAP=99` must not be a way to ask for the flood. `min` is the whole
    /// enforcement, and it is stated as a function so a test can say so.
    ///
    /// FALSIFIER (L28): return `lane.unwrap_or(costly)` and the "cannot loosen" row reddens.
    #[test]
    fn the_lane_cap_lever_may_only_tighten() {
        let costly = costly_prefetch_cap(18); // 4 on the owner's box
        assert_eq!(admission_cap(costly, None), costly, "unset changes nothing at all");
        assert_eq!(admission_cap(costly, Some(2)), 2, "a tighter lever binds");
        assert_eq!(
            admission_cap(costly, Some(99)),
            costly,
            "a looser lever does NOT: no environment variable may hand the pool back to the flood"
        );
        assert_eq!(
            admission_cap(costly, Some(4)),
            4,
            "the suggested measurement value (MAX_SESSIONS + 1) equals the costly cap on this box, \
             so the A/B moves WHO spends the budget, not how big it is"
        );
        // Under `FALCON_CLASSIC_POSTURE=1` the costly cap is `usize::MAX` and the tick passes
        // `None` regardless, so the classic revert stays byte-for-byte whatever else is exported.
        assert_eq!(admission_cap(usize::MAX, None), usize::MAX);
    }

    /// v0.8.169 (item 7, OWNER RULING) — THE LANE CAP NOW HAS TWO SOURCES, AND ONE PRECEDENCE RULE.
    ///
    /// The env lever is no longer the only way to move this number: Settings → Developer sets it
    /// too. `heic_lane_cap` resolves env-over-setting, and the whole point of the rule is that a
    /// measurement arm started from a shell is reproducible no matter what the settings file says.
    ///
    /// The two halves are tested differently ON PURPOSE. The CLAMP and the setting round-trip are
    /// exercised against the real static (this process exports no `FALCON_HEIC_LANE_CAP`, and the
    /// row says so rather than assuming it). The PRECEDENCE is exercised through `lane_cap_note`,
    /// which takes the env value as a PARAMETER — because the env arm of `heic_lane_cap` is a
    /// `OnceLock` over the real environment and cannot be moved from inside a test without
    /// `std::env::set_var`, which is unsound under a parallel test runner.
    ///
    /// FALSIFIER (L28): drop the `.min(LANE_CAP_UI_MAX)` from `set_heic_lane_cap` and the ceiling
    /// row reddens. Make `heic_lane_cap` read the setting BEFORE the env and the note's three
    /// sentences stop being distinguishable in the one case that matters (env set, setting also
    /// set) — asserted below as a string difference. Make the uncapped arm return `Some(0)` and the
    /// zero row reddens.
    #[test]
    fn the_lane_cap_setting_clamps_and_the_env_lever_still_wins() {
        // ── the setting's own contract, against the live static.
        assert_eq!(set_heic_lane_cap(0), 0, "0 stays 0 — it MEANS uncapped, it is not a cap");
        if heic_lane_cap_env().is_none() {
            assert_eq!(heic_lane_cap(), None, "…and uncapped reads as None, the pre-v0.8.169 default");
            assert_eq!(set_heic_lane_cap(4), 4);
            assert_eq!(heic_lane_cap(), Some(4), "the setting governs when the env lever is unset");
        }
        assert_eq!(
            set_heic_lane_cap(9999),
            LANE_CAP_UI_MAX,
            "a hand-edited settings.json cannot ask for a cap wider than the decode pool"
        );
        set_heic_lane_cap(0); // leave the process as we found it

        // ── the three worlds must not read alike (the U15 discipline the `heic hw:` line follows).
        let env_wins = lane_cap_note(Some(4), 12);
        let setting = lane_cap_note(None, 4);
        let uncapped = lane_cap_note(None, 0);
        assert!(
            env_wins.contains("FALCON_HEIC_LANE_CAP=4") && env_wins.contains("overrides"),
            "the env arm must name the variable AND say it wins: {env_wins:?}"
        );
        assert!(
            !env_wins.contains("12"),
            "…and must NOT quote the setting's number, which is inert this run: {env_wins:?}"
        );
        assert!(
            setting.contains('4') && setting.contains('5'),
            "the setting arm states the cap and the +1 displayed-shot ceiling: {setting:?}"
        );
        assert!(
            uncapped.contains("UNCAPPED") && uncapped.contains("default"),
            "the uncapped arm says which behaviour that is: {uncapped:?}"
        );
        assert_ne!(env_wins, setting);
        assert_ne!(setting, uncapped);
    }

    /// v0.8.157 (§4, owner ruling 1) — THE SETTINGS-OPEN THROTTLE IS THE COSTLY CAP, APPLIED TO
    /// EVERY FORMAT. It is not a new mechanism, and this row is the proof: the same
    /// `admit_costly_prefetch` that rations a HEIC folder rations a JPEG one when every candidate
    /// reads capped.
    ///
    /// The ruling was THROTTLE, not stop: speculation still flows at the costly ceiling (cap + the
    /// displayed shot), so the prefetch keeps banking frames the whole time the sheet is open. And
    /// the displayed shot is never rationed — that exemption is `admit_costly_prefetch`'s own `i ==
    /// c` arm, which this row exercises rather than re-implements.
    ///
    /// FALSIFIER (L28): make the throttle term in `step_prefetch_fast`'s `is_capped` widen
    /// `is_costly` (the RUNWAY) as well as the cap, and the "still banking" claim below stops being
    /// what ships — the runway would collapse to 8+3 for a JPEG folder while a sheet is open, which
    /// is the STOP the owner refused. Make the throttle exempt nothing and the `c` row reddens.
    #[test]
    fn the_settings_throttle_is_the_costly_cap_applied_to_every_format() {
        let cands = vec![50usize, 51, 52, 53, 54, 55, 56];
        let c = 50;
        let all_capped = |_: usize| true; // what `settings_throttle` makes `is_capped` answer
        let none_narrowed = |_: usize| false; // the RUNWAY is deliberately NOT widened
        let cap = costly_prefetch_cap(18);
        let budget = costly_prefetch_budget(cap, 0, false);
        let out =
            admit_costly_prefetch(&cands, c, |_| false, all_capped, none_narrowed, ration((8, 3), budget));
        assert_eq!(out.first(), Some(&c), "the displayed shot goes first and unrationed");
        assert_eq!(
            out.len(),
            cap + 1,
            "…and exactly a capful of speculation behind it — throttled, not stopped"
        );
        // With the sheet CLOSED the same window on the same JPEG folder is unrationed.
        let none_capped = |_: usize| false;
        let open =
            admit_costly_prefetch(&cands, c, |_| false, none_capped, none_narrowed, ration((8, 3), budget));
        assert_eq!(open.len(), cands.len(), "closing the sheet restores instantly — nothing latched");
    }

    /// v0.8.123 (I4) + v0.8.124 (R4) — §43's SUSTAINED-RATE EWMA: THE LANE IT COULD NOT SEE, AND
    /// THE ONE IT COULD NOT LEAVE.
    ///
    /// I4 widened the acceptance window from a JPEG-lane 0.5 s to 3.0 s so a 48 MP HEIC lane
    /// (~1.1 shots/s) could be measured at all. R4 then found what the widening switched on: the
    /// sample WAS the inter-landing gap, and the cap this EWMA feeds throttles the landing rate, so
    /// every "sample" was the estimator's own output. The sample is the PRODUCTION interval now,
    /// taken at the §43 advance, and it carries whether the advance actually WAITED for the frame.
    ///
    /// FALSIFIER (L28): drop the `!held` guard and the ECHO row fails; make the `BankAhead` arm
    /// return `None` and the two RECOVERY rows fail; set [`crate::navigation::DETAIL_FPS_MAX_GAP_S`] back
    /// to 0.5 and the HEIC rows fail; remove the upper guard and the non-browse rows fail; drop the
    /// `> 0.0` floor and the same-instant row fails; change the 0.25/0.75 weights and the smoothing
    /// row fails.
    #[test]
    fn the_sustained_rate_ewma_can_learn_a_costly_lane() {
        use DetailPaceSample::{BankAhead, Produced};
        // The two shapes, named: a window the browse WAITED through (lane truth) and one it did not.
        let held = |secs: f32| Produced { secs, held: true };
        let free = |secs: f32| Produced { secs, held: false };

        // THE LANE THE OWNER WAS ON. 0.9 s to produce the frame, with the advance blocked on it —
        // pre-v0.8.123 this returned None and the EWMA stayed at whatever the fallback was.
        let first = detail_fps_fold(0.0, held(0.9)).expect("a 0.9 s HEIC landing IS this lane's rate");
        assert!((first - 1.111).abs() < 0.01, "seeded straight from the instant rate: {first}");
        // …and its slow tail (~2.4 s measured beside the prefetch) still counts.
        assert!(detail_fps_fold(first, held(2.4)).is_some(), "the lane's slow tail is still the lane");
        // THE GUARD THE WINDOW EXISTS FOR, still guarding — a folder open (9966 ms measured), an
        // idle dwell mid-hold, two landings at one instant. None of those is two frames of a browse.
        assert_eq!(detail_fps_fold(10.0, held(9.966)), None, "a folder open is not a browse rate");
        assert_eq!(detail_fps_fold(10.0, held(30.0)), None, "an idle dwell is not a browse rate");
        assert_eq!(detail_fps_fold(10.0, held(0.0)), None, "two landings at one instant are not a rate");
        // THE JPEG LANE IS UNTOUCHED — the same 0.08 s window folds to the same number it always did.
        let j = detail_fps_fold(12.0, held(0.08)).expect("a fast lane lands inside any sane window");
        assert!((j - (0.25 * 12.5 + 0.75 * 12.0)).abs() < 1e-4, "the 0.25/0.75 smoothing is v0.7.5's");
        // …and the 120 fps clamp still bounds an absurdly small window.
        assert_eq!(detail_fps_fold(0.0, held(0.000_1)), Some(DETAIL_FPS_CEIL));
        // THE WINDOW'S OWN EDGE, both sides.
        assert!(detail_fps_fold(0.0, held(crate::navigation::DETAIL_FPS_MAX_GAP_S)).is_some());
        assert_eq!(detail_fps_fold(0.0, held(crate::navigation::DETAIL_FPS_MAX_GAP_S + 0.001)), None);

        // ── v0.8.124 (R4): THE ECHO. The user browses at the shipped "5" stop, so the pacer hands
        // every landing a 200 ms window it never had to wait through. On a 50 fps lane that window
        // says nothing about the lane, and folding it would ratchet the cap down to the user's own
        // browse speed — the defect in both directions at once.
        assert_eq!(detail_fps_fold(50.0, free(0.2)), None, "a pacer echo can never lower the cap");
        // …the SAME window with the advance actually blocked IS lane truth, and does lower it.
        let down = detail_fps_fold(50.0, held(0.2)).expect("a blocked advance is a measurement");
        assert!(down < 50.0 && down > 5.0, "smoothed toward the lane, not snapped to it: {down}");
        // …and a not-held window FASTER than the estimate is a real upward measurement: the frame
        // beat the pacer, so the lane is quicker than we thought.
        let up = detail_fps_fold(1.1, free(0.08)).expect("a frame that beat the pacer is evidence");
        assert!(up > 1.1, "the estimate climbs toward what was actually observed: {up}");

        // ── v0.8.124 (R4): THE RECOVERY. `BankAhead` is the frame that was ready before the step's
        // window even opened — the lane is faster than anything measurable here, so the cap probes.
        let probe = detail_fps_fold(1.1, BankAhead).expect("a cap the lane keeps beating climbs");
        assert!((probe - 1.1 * DETAIL_FPS_PROBE_UP).abs() < 1e-4, "one probe step: {probe}");
        assert_eq!(detail_fps_fold(0.0, BankAhead), None, "…but a probe is not a seed");
        // …and the whole failure R4 exists to kill: a cap learned on a HEIC stretch must not throttle
        // the JPEGs that follow it in the same folder for the rest of the session.
        let mut e = 1.1f32;
        for _ in 0..10 {
            e = detail_fps_fold(e, BankAhead).expect("a measured cap always has a way up");
        }
        assert!(e > 10.0, "ten fast steps take a HEIC-learned cap back over a JPEG lane: {e}");

        // T4 / v0.8.127 (F2): THE SEED IS A MEASUREMENT TOO. `free` windows may not lower an
        // established cap (the ECHO rows above) — and they may not CREATE one either, which is the
        // same argument applied to the one sample that carries full weight. A 2 s window nobody
        // blocked on is a dwell (or a thumb-tier wait the §43 probe cannot see), and seeding 0.5 fps
        // from it hands the folder a 2 s step interval.
        // FALSIFIER: delete the `ema <= 0.0 && !held` arm from `detail_fps_fold` and these redden.
        assert_eq!(detail_fps_fold(0.0, free(2.0)), None, "an unblocked window may not SEED the cap");
        assert_eq!(detail_fps_fold(0.0, free(0.08)), None, "…nor may a fast one — held is the test");
        // …and the seed the owner's lane actually produces still lands, unchanged.
        assert!(detail_fps_fold(0.0, held(0.9)).is_some(), "a blocked landing still seeds");
    }

    /// v0.8.124 (R4) — THE §43 PACE PROBE: which step is evidence of what.
    ///
    /// [`DetailPace`] is the whole reason the fold can tell a lane from a pacer. It answers three
    /// questions from two writers: was there a previous step to measure against, is the frame we are
    /// stepping onto the one that just landed, and did the advance block waiting for it.
    ///
    /// FALSIFIER (L28): drop the `t > prev` term and row 4 fails (a frame banked before the window
    /// opened would be reported as produced inside it); drop the `i == next` term and row 3 fails;
    /// stop clearing `held` in `on_step` and row 5 fails (one hold would mark every later step as
    /// lane-bound); make `on_step` return a sample on the first call and row 1 fails.
    #[test]
    fn the_pace_probe_reports_only_what_it_measured() {
        let t0 = Instant::now();
        let mut p = DetailPace::default();

        // Row 1: the FIRST step after a swap only arms the clock — there is no window yet.
        assert_eq!(p.on_step(4, t0), None, "nothing to measure against");

        // Row 2: the shot we step onto is the one that just landed, inside this window → PRODUCED.
        p.note_landing(5, t0 + Duration::from_millis(900));
        match p.on_step(5, t0 + Duration::from_millis(950)) {
            Some(DetailPaceSample::Produced { secs, held }) => {
                assert!((secs - 0.9).abs() < 1e-3, "the production interval, not the landing gap: {secs}");
                assert!(!held, "the advance never blocked on this one");
            }
            other => panic!("expected a produced sample, got {other:?}"),
        }

        // Row 3: stepping onto a DIFFERENT shot than the last landing ⇒ its frame was banked earlier.
        assert_eq!(p.on_step(6, t0 + Duration::from_millis(1_000)), Some(DetailPaceSample::BankAhead));

        // Row 4: a landing that happened BEFORE this window opened is also bank-ahead, even though it
        // is the most recent one — the pipeline was not asked for it inside this step.
        p.note_landing(7, t0 + Duration::from_millis(500));
        assert_eq!(p.on_step(7, t0 + Duration::from_millis(1_100)), Some(DetailPaceSample::BankAhead));

        // Row 5: a BLOCKED advance marks the next step as lane-bound — once, and only once.
        p.note_hold();
        p.note_landing(8, t0 + Duration::from_millis(2_000));
        assert_eq!(
            p.on_step(8, t0 + Duration::from_millis(2_010)),
            Some(DetailPaceSample::Produced { secs: 0.9, held: true })
        );
        p.note_landing(9, t0 + Duration::from_millis(2_910));
        assert_eq!(
            p.on_step(9, t0 + Duration::from_millis(2_920)),
            Some(DetailPaceSample::Produced { secs: 0.9, held: false }),
            "the hold belongs to the step that waited, not to every step after it"
        );

        // Row 6: a folder swap makes "no previous step" representable again — the v0.8.123 seed
        // (`Instant::now()` at construction) is what made a new folder's first landing measure the
        // folder OPEN and hand that to the EWMA at full weight.
        p.on_folder_swap();
        assert_eq!(p.on_step(0, t0 + Duration::from_secs(60)), None, "the swap re-arms, it does not sample");
    }

    /// 2026-10-28 (the cloud-only round, owner answer 3) — **EACH KIND OF WORK IS JUDGED BY THE FILE IT
    /// READS.** Thumbnails and browse previews read the finished file of a pair (so a pair whose RAW
    /// alone is in the cloud shows its picture), else the RAW; the full-resolution tier develops the
    /// RAW in RAW mode; a passenger is not the picture; an undecodable sole source reads nothing.
    #[test]
    fn read_file_follows_the_decoders_choice() {
        use std::path::{Path, PathBuf};
        let mk = |raw: Option<&str>, jpg: Option<&str>, has_jpg: bool, kind: SrcKind| Shot {
            id: 0,
            name: "s".into(),
            has_raw: raw.is_some(),
            has_jpg,
            raw: raw.map(PathBuf::from),
            jpg: jpg.map(PathBuf::from),
            kind,
            cloud_placeholder: false,
            sniffed: None,
        };
        let pair = mk(Some("a.CR3"), Some("a.JPG"), true, SrcKind::Jpeg);
        let raw_only = mk(Some("b.CR3"), None, false, SrcKind::Jpeg);
        let png = mk(None, Some("c.png"), true, SrcKind::Png);
        let passenger = mk(Some("d.CR3"), Some("d.avif"), false, SrcKind::Jpeg);
        let undecodable = mk(None, Some("e.avif"), false, SrcKind::Unsupported);
        let fin = |p: &'static str| Some((CloudFile::Finished, Path::new(p)));
        let raw = |p: &'static str| Some((CloudFile::Raw, Path::new(p)));
        for tier in [ReadTier::Thumb, ReadTier::Fast, ReadTier::Detail { raw_mode: false }] {
            assert_eq!(read_file(&pair, tier), fin("a.JPG"), "{tier:?}: a pair's picture is its JPEG");
            assert_eq!(read_file(&raw_only, tier), raw("b.CR3"), "{tier:?}: RAW-only reads the RAW");
            assert_eq!(read_file(&png, tier), fin("c.png"), "{tier:?}");
            assert_eq!(read_file(&passenger, tier), raw("d.CR3"), "{tier:?}: a passenger is not the picture");
            assert_eq!(read_file(&undecodable, tier), None, "{tier:?}: nothing is read");
        }
        let dev = ReadTier::Detail { raw_mode: true };
        assert_eq!(read_file(&pair, dev), raw("a.CR3"), "RAW mode develops the RAW");
        assert_eq!(read_file(&raw_only, dev), raw("b.CR3"));
        assert_eq!(read_file(&png, dev), fin("c.png"), "no RAW: RAW mode reads the finished file");
        assert_eq!(read_file(&passenger, dev), raw("d.CR3"));
        assert_eq!(read_file(&undecodable, dev), None);
    }

    /// Fix round 2 (`CS-27`): the copy confirm's download count is FILES — the ones the copy reads under
    /// the "what to copy" choice, online-only now, not already in ./Picks — and only cloud-tagged
    /// photos are asked about.
    #[test]
    fn the_copy_download_count_is_the_files_the_copy_will_read() {
        use std::path::{Path, PathBuf};
        let pair = |n: &str| Shot {
            id: 0, name: n.into(), has_raw: true, has_jpg: true,
            raw: Some(PathBuf::from(format!("/f/{n}.CR3"))), jpg: Some(PathBuf::from(format!("/f/{n}.JPG"))),
            kind: SrcKind::Jpeg, cloud_placeholder: true, sniffed: None,
        };
        // a: both files online-only · b: only the RAW (its JPEG was downloaded by viewing) ·
        // c: online-only but already copied to ./Picks · d: untagged (never asked about).
        let shots = vec![pair("a"), pair("b"), pair("c"), pair("d")];
        let cloud = |p: &Path| {
            let s = p.to_string_lossy();
            s.contains("/a.") || s.ends_with("b.CR3") || s.contains("/c.") || s.contains("/d.")
        };
        let exists = |p: &Path| p == Path::new("/f/Picks/c.JPG") || p == Path::new("/f/Picks/c.CR3");
        let tagged = |i: usize| i != 3;
        let count = |order: &[usize], c: CopyContent| copy_cloud_files(order, &shots, c, tagged, cloud, exists);
        assert_eq!(count(&[0], CopyContent::Both), 2, "a pair with both files online-only downloads 2 files");
        assert_eq!(count(&[0], CopyContent::JpgOnly), 1);
        assert_eq!(count(&[0], CopyContent::RawOnly), 1);
        assert_eq!(count(&[1], CopyContent::JpgOnly), 0, "its JPEG is on this device: nothing downloads");
        assert_eq!(count(&[1], CopyContent::Both), 1);
        assert_eq!(count(&[2], CopyContent::Both), 0, "already in ./Picks: the copy skips it and reads nothing");
        assert_eq!(count(&[3], CopyContent::Both), 0, "untagged: not asked");
        let asked = std::cell::Cell::new(0);
        let _ = copy_cloud_files(&[3], &shots, CopyContent::Both, tagged, |_: &Path| { asked.set(asked.get() + 1); true }, exists);
        assert_eq!(asked.get(), 0, "an untagged photo makes no metadata call");
        assert_eq!(count(&[0, 1, 2, 3], CopyContent::Both), 3);

        // The same table through the count as the tick takes it (`copy_download_count`), over a
        // made-up listing that says the same things: every row gives the same number.
        use std::ffi::OsString;
        let reads = std::cell::Cell::new(0);
        let listing = |_: &Path, wanted: &HashSet<OsString>| {
            reads.set(reads.get() + 1);
            let says = |names: &[&str]| -> HashSet<OsString> {
                names.iter().map(OsString::from).filter(|n| wanted.contains(n)).collect()
            };
            CopyCountListing {
                online: Some(says(&["a.JPG", "a.CR3", "b.CR3", "c.JPG", "c.CR3", "d.JPG", "d.CR3"])),
                in_picks: says(&["c.JPG", "c.CR3"]),
            }
        };
        let via = |order: &[usize], c: CopyContent| copy_download_count(order, &shots, c, tagged, &listing);
        for (order, c, want) in [
            (&[0usize][..], CopyContent::Both, 2), (&[0], CopyContent::JpgOnly, 1), (&[0], CopyContent::RawOnly, 1),
            (&[1], CopyContent::JpgOnly, 0), (&[1], CopyContent::Both, 1), (&[2], CopyContent::Both, 0),
            (&[3], CopyContent::Both, 0), (&[0, 1, 2, 3], CopyContent::Both, 3),
        ] {
            assert_eq!(via(order, c), want, "{order:?}: the listing gives the table's number");
            assert_eq!(via(order, c), count(order, c), "{order:?}: …the same as the per-file count");
        }
        reads.set(0);
        let _ = via(&[3], CopyContent::Both);
        assert_eq!(reads.get(), 0, "no tagged target: nothing is listed");
    }

    /// Fix round 2 (`CS-27`): the count's cost with the product's code (`copy_download_count` over
    /// `CopyCountListing::read`) on real temporary files: a folder of 1,000 RAW+JPEG pairs, all of them
    /// cloud-tagged targets. Printed, not bounded (the main session's ceiling was about 30 ms). The
    /// 16,000-photo folder is the ignored measurement below (it makes 32,000 files).
    #[test]
    fn the_copy_download_count_cost_is_printed() {
        let ms = copy_count_measure(1000, 1000);
        println!("copy download count (listing), folder of 1,000 pairs, 1,000 tagged targets: {ms:.2} ms");
    }

    /// Fix round 2 (`CS-27`): the listing grows with the folder, so: a folder of 16,000 RAW+JPEG pairs
    /// (32,000 files), 1,000 of them cloud-tagged targets. A measurement, run by hand (`--ignored`):
    /// it writes 32,000 temporary files. The main session's ceiling was about 20 ms.
    #[test]
    #[ignore = "measurement: writes 32,000 temporary files; run with --ignored"]
    fn the_copy_download_count_cost_in_a_16000_photo_folder_is_printed() {
        let ms = copy_count_measure(16_000, 1000);
        println!("copy download count (listing), folder of 16,000 pairs, 1,000 tagged targets: {ms:.2} ms");
    }

    /// Writes a folder of `pairs` RAW+JPEG pairs (none online-only: local temporary files) and returns
    /// the best of five timed counts over the first `targets`, all tagged.
    fn copy_count_measure(pairs: usize, targets: usize) -> f64 {
        let dir = std::env::temp_dir().join(format!("falcon_copy_count_{}_{pairs}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(PICKS_SUBFOLDER)).unwrap();
        let shots: Vec<Shot> = (0..pairs)
            .map(|i| {
                let (raw, jpg) = (dir.join(format!("IMG_{i:05}.CR3")), dir.join(format!("IMG_{i:05}.JPG")));
                std::fs::write(&raw, b"r").unwrap();
                std::fs::write(&jpg, b"j").unwrap();
                Shot { id: i, name: format!("IMG_{i:05}"), has_raw: true, has_jpg: true, raw: Some(raw), jpg: Some(jpg),
                    kind: SrcKind::Jpeg, cloud_placeholder: true, sniffed: None }
            })
            .collect();
        let order: Vec<usize> = (0..targets).collect();
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let n = copy_download_count(&order, &shots, CopyContent::Both, |_| true, &CopyCountListing::read);
            best = best.min(t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(n, 0, "local temporary files are not online-only");
        }
        let _ = std::fs::remove_dir_all(&dir);
        best
    }

    /// Fix round 2 (`CS-13`): the white-balance reading opens a RAW only when the view reads it (RAW
    /// mode, or no finished picture) or when it is on this device; the probe is not even asked in RAW
    /// mode.
    #[test]
    fn the_white_balance_reading_skips_only_a_cloud_raw_the_view_does_not_read() {
        let raw = std::path::Path::new("a.CR3");
        let cloud = |_: &std::path::Path| true;
        let local = |_: &std::path::Path| false;
        assert!(wb_read_refused(false, raw, cloud), "Preview, RAW only in the cloud: not opened");
        assert!(!wb_read_refused(true, raw, cloud), "RAW mode (or a RAW-only photo): the view reads it");
        assert!(!wb_read_refused(false, raw, local), "a RAW on this device is read as before");
        let asked = std::cell::Cell::new(false);
        let _ = wb_read_refused(true, raw, |_: &std::path::Path| {
            asked.set(true);
            true
        });
        assert!(!asked.get(), "no metadata call when the view reads the RAW anyway");
    }

    /// 2026-10-28 (the cloud-only round, design 4) — **THE ONE REFUSAL RULE THE PREVIEW AND
    /// FULL-RESOLUTION WORKERS SHARE, AND THE NOTE IT LEAVES.** Only a read nobody is looking at, of
    /// a file that is online-only, is refused; the photo on screen never is. The note is per file and
    /// per folder, and only the folder still open takes one.
    ///
    /// FALSIFIER (L28): drop either exemption in `speculative_read_refused` and its row reddens; drop
    /// the generation test in `note_cloud` and the old-folder row reddens.
    #[test]
    fn the_refusal_rule_spares_what_is_on_screen() {
        use std::path::PathBuf;
        let pair = Shot {
            id: 0, name: "a".into(), has_raw: true, has_jpg: true,
            raw: Some(PathBuf::from("a.CR3")), jpg: Some(PathBuf::from("a.JPG")),
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        };
        let raw_cloud = |p: &std::path::Path| p.extension().is_some_and(|e| e == "CR3");
        let jpg_mode = ReadTier::Detail { raw_mode: false };
        let raw_mode = ReadTier::Detail { raw_mode: true };
        assert_eq!(speculative_read_refused(true, false, &pair, raw_mode, raw_cloud), Some(CloudFile::Raw), "ahead, RAW mode, RAW in the cloud");
        assert_eq!(speculative_read_refused(true, false, &pair, jpg_mode, raw_cloud), None, "JPEG mode reads the local JPEG");
        assert_eq!(speculative_read_refused(true, false, &pair, ReadTier::Fast, raw_cloud), None, "so does a preview");
        assert_eq!(speculative_read_refused(false, false, &pair, raw_mode, raw_cloud), None, "on screen: may download");
        assert_eq!(speculative_read_refused(true, true, &pair, raw_mode, raw_cloud), None, "became the current photo");
        assert_eq!(speculative_read_refused(true, false, &pair, raw_mode, |_: &std::path::Path| false), None, "local");

        let notes: CloudNotes = Mutex::new(HashSet::new());
        let generation = AtomicU64::new(4);
        assert!(note_cloud(&notes, &generation, 4, 7, CloudFile::Raw), "the folder's first note");
        assert!(!note_cloud(&notes, &generation, 4, 8, CloudFile::Finished), "…a second is not the first");
        assert!(!note_cloud(&notes, &generation, 3, 9, CloudFile::Finished), "an old folder's find");
        let n = notes.lock().unwrap();
        assert!(!n.contains(&(3, 9, CloudFile::Finished)), "…never lands");
        assert!(cloud_noted(&n, 4, 7, &pair, raw_mode), "RAW mode: the RAW's note holds it");
        assert!(!cloud_noted(&n, 4, 7, &pair, ReadTier::Thumb), "a thumbnail reads the JPEG");
        assert!(!cloud_noted(&n, 5, 7, &pair, raw_mode), "another generation");
        drop(n);
        let shots = vec![pair.clone(); 10];
        assert_eq!(cloud_noted_in(&notes, 4, &shots, ReadTier::Thumb, 0..10), HashSet::from([8]));
    }

    /// R1 (Codex's review, 29 October 2026) — **A RAW-MODE TOGGLE IN THE MIDDLE OF A FULL-RESOLUTION
    /// JOB NEVER CHANGES THE FILE IT READS.** A pair ahead has its JPEG here and its RAW only in the
    /// cloud. The probe stands in for the toggle landing between the check and the read: it switches
    /// the live mode to RAW while it is asked. The job keeps the mode it checked, so it reads the local
    /// JPEG it checked (the RAW-mode epoch discards that frame later; nothing downloads); the next job
    /// sees RAW mode and is refused.
    ///
    /// FALSIFIER (L28): read the switch again for the `Ok` in `detail_job_mode` and the first row
    /// reddens: the job would open the RAW it never checked.
    #[test]
    fn a_raw_mode_toggle_mid_job_never_changes_the_file_read() {
        use std::path::{Path, PathBuf};
        let pair = Shot {
            id: 0, name: "a".into(), has_raw: true, has_jpg: true,
            raw: Some(PathBuf::from("a.CR3")), jpg: Some(PathBuf::from("a.JPG")),
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        };
        let raw_cloud = |p: &Path| p.extension().is_some_and(|e| e == "CR3");
        let mode = AtomicBool::new(false);
        let toggled_mid_check = |p: &Path| {
            mode.store(true, Ordering::Relaxed);
            raw_cloud(p)
        };
        let job = detail_job_mode(&mode, true, false, &pair, toggled_mid_check);
        assert!(mode.load(Ordering::Relaxed), "precondition: the switch flipped during the check");
        assert_eq!(job, Ok(false), "the job keeps the mode it checked");
        let read = read_file(&pair, ReadTier::Detail { raw_mode: job.unwrap() }).map(|(_, p)| p);
        assert_eq!(read, Some(Path::new("a.JPG")), "…so it reads the local JPEG it checked");
        assert_eq!(detail_job_mode(&mode, true, false, &pair, raw_cloud), Err(CloudFile::Raw), "the next job: RAW mode, refused");
        assert_eq!(detail_job_mode(&mode, false, false, &pair, raw_cloud), Ok(true), "on screen: never refused");
        assert_eq!(detail_job_mode(&mode, true, true, &pair, raw_cloud), Ok(true), "the current photo: never refused");
    }

    /// v0.8.123 (I1d) — THE SELECTION PANEL'S MODE ARM, now shared by the tile feed and the digit
    /// chips' honesty histogram. The whole point of the extraction is that these five arms are stated
    /// once; this table is what a future edit to them has to survive.
    ///
    /// FALSIFIER (L28), corrected in v0.8.124 (N27): change any arm and a row here fails. This table
    /// is the ONLY falsifier — no test drives `review_selection::step_selection`, and the dchip rig rows hand-write
    /// `dchip-counts`, so the chip/grid agreement is by CONSTRUCTION (one shared function), not by a
    /// second test. The v0.8.123 wording claimed an independent rig guard that does not exist.
    #[test]
    fn the_selection_mode_arm_is_one_expression() {
        const F: u8 = MARK_FLAG;
        const R: u8 = MARK_REJECT;
        // mode 0 REVIEWED = touched at all (rated OR flagged OR rejected); untouched is never shown.
        assert!(sel_mode_ok(0, 3, 0, false, false) && sel_mode_ok(0, 0, F, false, false) && sel_mode_ok(0, 0, R, false, false));
        assert!(!sel_mode_ok(0, 0, 0, false, false), "an untouched shot is not a selection");
        assert!(!sel_mode_ok(0, 0, 0, true, false), "…and a ROTATION alone is not Reviewed (F18's dead end)");
        // v0.8.129: …and SELECTION alone is not Reviewed either. Selecting a photo must not drag it
        // into the cull panel's default view — the two concepts are disjoint (the round's premise).
        assert!(!sel_mode_ok(0, 0, 0, false, true), "selection alone is not Reviewed");
        // 1 PICKS / 2 REJECTS — the mark bits, independent of rating.
        assert!(sel_mode_ok(1, 0, F, false, false) && !sel_mode_ok(1, 5, 0, false, false));
        assert!(sel_mode_ok(2, 0, R, false, false) && !sel_mode_ok(2, 5, F, false, false));
        // 3 RATED = r >= 1. This is the arm the "Rated 2 = two shots with r>=1" semantics rests on.
        assert!(sel_mode_ok(3, 1, 0, false, false) && !sel_mode_ok(3, 0, F, false, false));
        // 4 ROTATED = the manual delta alone.
        assert!(sel_mode_ok(4, 0, 0, true, false) && !sel_mode_ok(4, 5, F, false, false));
        // v0.8.129 (W1-4) — 5 SELECTED = the working set alone, and NOTHING else about the shot. An
        // untouched, unrated, unrotated photo IS in this view when it is selected; a five-star
        // flagged one is NOT when it is not. Before this arm existed mode 5 fell through to the
        // catch-all and rendered as Reviewed, silently.
        assert!(sel_mode_ok(5, 0, 0, false, true), "an untouched SELECTED shot is in the Selected view");
        assert!(!sel_mode_ok(5, 5, F, true, false), "…and an unselected one is not, however marked");
        // An unknown mode falls back to REVIEWED rather than to "nothing" — an empty grid is the one
        // answer this panel must never give by accident. (v0.8.129: still the catch-all — mode 5 has
        // its own arm above, so this row keeps testing exactly what it always tested.)
        assert!(sel_mode_ok(99, 4, 0, false, false));
        assert!(!sel_mode_ok(99, 0, 0, false, true), "the catch-all is Reviewed, never Selected");
    }

    // ---------------- v0.8.129: the SELECTION round, wave 1 ----------------

    /// v0.8.131 (F-P11) — THE RECONCILIATION, INCLUDING THE BRANCH REAL IO CANNOT REACH.
    ///
    /// `trash::delete_all` drives `IFileOperation`, which deletes SEQUENTIALLY: a lock part-way
    /// through leaves the earlier files already in the bin while the call returns one `Err`, and
    /// v0.8.130 reported that as (0, N) — no Recover for the files that DID go, and a magnitude the
    /// user could see was false. The Ok arm is no better: `FOF_NO_UI` with no progress sink can
    /// return success having skipped items.
    ///
    /// The probe is CONSERVATIVE and that is the whole design: only a definite `NotFound` counts as
    /// recycled. A probe that ERRORS reads present — which real IO cannot be made to do on demand,
    /// so the reconciliation is extracted over an injected probe and the branch is a table row.
    ///
    /// FALSIFIER (L28): make the probe's error arm count as ABSENT (i.e. `present` returning false
    /// on error) and the third row reddens — a permission fault would then mint a DeleteRecord
    /// naming files that are still in the folder.
    #[test]
    fn a_partial_recycle_is_reconciled_against_the_folder() {
        let f = |n: &str| PathBuf::from(format!("C:/f/{n}"));
        let batch = vec![f("A.CR3"), f("B.CR3"), f("C.CR3")];
        // (1) the clean case is byte-identical in behaviour: everything gone, nothing failed.
        let (gone, fail) = reconcile_recycled(&batch, |_| false);
        assert_eq!((gone.len(), fail), (3, 0));
        // (2) THE PARTIAL: the middle file is still there (a lock), the other two went.
        let (gone, fail) = reconcile_recycled(&batch, |p| p.ends_with("B.CR3"));
        assert_eq!((gone.len(), fail), (2, 1), "the honest (ok, fail) — not (0, 3)");
        assert_eq!(gone, vec![&batch[0], &batch[2]], "…and the subset names WHICH two");
        // (3) A PROBE THAT ERRORS counts as PRESENT — never recycled. Being wrong this way costs a
        // Recover offer; being wrong the other way records a recovery that cannot happen.
        let (gone, fail) = reconcile_recycled(&batch, |_| true);
        assert!(gone.is_empty() && fail == 3, "an unreadable folder recycled nothing, as far as we know");
        // (4) an empty batch is not a partial.
        let (gone, fail) = reconcile_recycled(&[], |_| false);
        assert!(gone.is_empty() && fail == 0);
    }

    /// The partial's SENTENCE, minted beside `recycle_toast_text` in the platform table. It is an
    /// OBSERVATION — two counts — and claims no cause: an `IFileOperationProgressSink` is the only
    /// route to per-item WHY and it is a future item.
    ///
    /// FALSIFIER (L28): report `total - ok` instead of the reconciled `failed` and the row reddens
    /// the moment those differ (a file that was already gone before the op).
    #[test]
    fn the_partial_recycle_sentence_states_what_was_counted() {
        let m = crate::platform::partial_recycle_toast_text(2, 3, 1);
        assert!(m.starts_with("Sent 2 of 3 files"), "got: {m}");
        assert!(m.ends_with("1 did not go"), "got: {m}");
        assert!(!m.contains("locked") && !m.contains("because"), "no cause is claimed: {m}");
        assert!(crate::platform::partial_recycle_toast_text(0, 1, 1).contains("of 1 file "), "singular file");
    }

    /// v0.8.129 (W1-0) -- ONE BULK EDIT IS ONE CAP SLOT, and an empty one is no slot at all.
    ///
    /// FALSIFIER (L28): push the edits as N `Cull` entries instead and the 300-into-1 row reddens
    /// (and the 500 cap would evict real history); drop the `edits.is_empty()` guard and the
    /// no-op row reddens -- a bulk key that changed nothing would silently destroy the redo branch.
    #[test]
    fn a_grouped_bulk_edit_takes_exactly_one_undo_slot() {
        let us = RefCell::new(UndoRedo::default());
        // 300 photos of one list, each edit for its photo's id.
        let ids = crate::identity::test_ids(300);
        let id = |at: usize| ids.id_at(at).expect("an id for every photo of the list");
        let edits: Vec<(crate::identity::ShotId, i32, u8)> = (0..300).map(|i| (id(i), 0, 0u8)).collect();
        push_undo_bulk(&us, 1, edits, "Flag");
        assert_eq!(us.borrow().undo.len(), 1, "300 photos, ONE entry -- one Ctrl+Z reverts them all");
        match us.borrow().undo.first().map(|a| &a.entry) {
            Some(UndoEntry::Bulk { edits, verb }) => {
                assert_eq!(edits.len(), 300);
                assert_eq!(*verb, "Flag");
            }
            _ => panic!("the entry must be a Bulk"),
        }
        // A fresh push invalidates redo, exactly like the single-shot pushes.
        us.borrow_mut().redo.push(Act { seq: 2, entry: UndoEntry::Cull { id: id(7), rating: 1, mark: 0 } });
        push_undo_bulk(&us, 3, vec![(id(1), 0, 0)], "Reject");
        assert!(us.borrow().redo.is_empty(), "a fresh edit invalidates the redo branch");
        assert_eq!(us.borrow().undo.len(), 2);
        // A bulk op that changed NOTHING pushes nothing and destroys no redo branch.
        us.borrow_mut().redo.push(Act { seq: 4, entry: UndoEntry::Cull { id: id(7), rating: 1, mark: 0 } });
        push_undo_bulk(&us, 5, Vec::new(), "Rating");
        assert_eq!(us.borrow().undo.len(), 2, "an empty bulk takes no slot");
        assert_eq!(us.borrow().redo.len(), 1, "...and leaves the redo branch alone");
        // The 500 cap still holds, and it is the ENTRY count that is capped, not the shot count.
        for _ in 0..600 {
            push_undo_bulk(&us, 9, vec![(id(0), 0, 0)], "Flag");
        }
        assert_eq!(us.borrow().undo.len(), 500);
    }

    /// v0.8.129 (W1-0) -- THE GROUPED SENTENCE IS HONEST ABOUT WHAT IT COULD NOT DO.
    ///
    /// FALSIFIER (L28): print `total` instead of `applied` in the partial arm and row 3 reddens (the
    /// sentence would claim photos it did not touch); drop the singular/plural arm and row 1 reddens.
    #[test]
    fn the_bulk_revert_sentence_counts_what_actually_happened() {
        assert_eq!(bulk_edit_sentence("Flag", "reverted", 1, 1), "Flag reverted on 1 photo");
        assert_eq!(bulk_edit_sentence("Flag", "reverted", 12, 12), "Flag reverted on 12 photos");
        assert_eq!(
            bulk_edit_sentence("Rating", "re-applied", 11, 12),
            "Rating re-applied on 11 of 12 photos (1 no longer in this folder)"
        );
    }

    /// v0.8.123 (I3, owner-ruled 2026-07-28) — THE §43 CAPTION SAYS WHAT IT COULD NOT BEFORE.
    ///
    /// Both Always-sharp captions quote a rate built from a JPEG-lane benchmark; neither said that a
    /// slow format cannot reach it. The sentence is a CONSTANT with one producer precisely so the two
    /// caption arms cannot carry different versions of it.
    ///
    /// FALSIFIER (L28): re-word the sentence and row 1 reddens; make it quote a number and row 2
    /// reddens (the honest number is per-file and per-lane, which is why it names none).
    #[test]
    fn the_always_sharp_caption_names_the_slow_lane() {
        // v0.8.149 (F4): BOTH strings are driven from the pure form, so neither arm is invisible on
        // the trunk this test happens to be compiled for. The live wrapper is checked against the
        // ZOOM lane's predicate below.
        let s = zoom_sharp_slow_note_for(false);
        assert_eq!(
            s,
            "HEIC files step at their decode rate here — each zoomed step waits for the full frame."
        );
        assert!(s.contains("HEIC"), "it names the lane the owner was actually on");
        assert!(
            !s.chars().any(|c| c.is_ascii_digit()),
            "no figure: a 12 MP and a 48 MP HEIC are a decade apart, so any number here would be the \
             same wrong-lane claim in smaller print"
        );
        // v0.8.124 (R8): SELF-CONTAINED — no pointer that has to resolve against whichever rate
        // line is rendered above it, across a paragraph break and a colour change.
        assert!(
            !s.contains("this figure") && !s.contains("not this one") && !s.contains("the rate above"),
            "the sentence must not point at a neighbouring paragraph: {s}"
        );
        // v0.8.124 (R8): the ACCELERATED lane says nothing rather than saying something vague. A
        // tautological "slow formats pace at their own rate" would still be a claim about this
        // machine.
        assert_eq!(zoom_sharp_slow_note_for(true), "", "a hardware ZOOM lane has no slow lane to name");
        assert_eq!(zoom_sharp_slow_note(), zoom_sharp_slow_note_for(heic_zoom_accelerated()));
        // The BENCHED arm still says only what it always said — the caveat is its own line, rendered
        // under both arms, so neither can carry a stale copy of the other's.
        let benched = zoom_sharp_note(14, true);
        assert!(benched.contains("14"), "the benched arm still quotes the benched figure");
        assert!(!benched.contains("HEIC"), "…and does NOT inline the shared caveat");
    }

    /// v0.8.149 (F4) — **THE CAPTION ASKS THE ZOOM LANE, NOT THE BROWSE LANE.**
    ///
    /// The sentence is about ZOOMED STEPPING ("each zoomed step waits for the full frame") and until
    /// now it was gated on [`heic_fast_accelerated`], which answers for the fast/detail BROWSE
    /// tiers. Before E5 those were the same fact. After E5 they are not: the round routed the browse
    /// tiers and left `decode_full_rgb` → `decode_source_rgb`'s HEIC arm alone (its own DEVIATIONS
    /// paragraph says so), so on a box with the lane live v0.8.148 DELETED a warning that was still
    /// completely true — the zoom really does still pay a full WIC decode per step.
    ///
    /// This row pins the separation itself, so the two predicates cannot silently re-merge: the
    /// caption tracks [`heic_zoom_accelerated`], and on Windows that is false REGARDLESS of what the
    /// browse lane is doing.
    ///
    /// FALSIFIER (L28): point `zoom_sharp_slow_note` back at `heic_fast_accelerated` and the Windows
    /// row reddens the moment the browse lane is serving; make `heic_zoom_accelerated` return true
    /// on Windows before the ROI path is routed and the "the zoom path is unrouted" row reddens.
    #[test]
    fn the_always_sharp_caption_names_the_zoom_lane_not_the_browse_lane() {
        // The ZOOM lane's answer is a platform fact today, with no boot probe and no folder state in
        // it — which is also why the property needs no re-publish after the probe lands.
        assert_eq!(heic_zoom_accelerated(), cfg!(target_os = "macos"));
        #[cfg(windows)]
        {
            assert!(
                !heic_zoom_accelerated(),
                "the ROI/zoom full-decode path reaches `decode_source_rgb`'s HEIC arm, NOT \
                 `decode_heic_lane` — there is no call site that can put a zoom on the hardware lane"
            );
            assert_eq!(
                zoom_sharp_slow_note(),
                zoom_sharp_slow_note_for(false),
                "so the caveat is SHOWN on Windows whatever the browse lane is doing"
            );
            assert!(!zoom_sharp_slow_note().is_empty());
        }
        // The two predicates are allowed to agree (macOS accelerates every tier); what they may not
        // do is be the SAME function, which is what this row exists to prevent.
        #[cfg(target_os = "macos")]
        {
            assert!(heic_zoom_accelerated() && heic_fast_accelerated());
            assert!(zoom_sharp_slow_note().is_empty());
        }
    }

    /// v0.8.114 (V2 + V13) — THE DETAIL TIER'S c-DISPATCH PREDICATE, the one both the tier and the
    /// interactive duck read. `Now` is the tier's own gate, verbatim; `AtSettle` is the browse-aware
    /// arm that the duck also honours; `No` is the only state in which the budget is free.
    ///
    /// FALSIFIER (L28): collapse `AtSettle` into `No` and the RAPID row fails — that is v0.8.112,
    /// where a fresh capful of multi-second HEVC decodes went out on the ~16 ms tick between one
    /// full-res landing and the next request, producing the owner's 810–910 ms / 2500–3200 ms
    /// alternation. Collapse `AtSettle` into `Now` and the tier starts decoding a 48 MP frame per
    /// shot passed mid-hold — the v0.3.33 tick meltdown. Drop the `zoom_sharp` term and §43's paced
    /// browse loses the duck in the one mode the detail tier IS the display path. Drop the `absent`
    /// term's upload-hop exclusions and the budget is held at zero through every landing's ~0.2 s
    /// publish, when the tier will not ask at all.
    ///
    /// v0.8.123 (I2): every row below carries the new `costly_c` term explicitly, and it is FALSE in
    /// all of them — that is the cheap-lane byte-identity statement in test form. The costly-lane
    /// rows are the block at the end. FALSIFIER (I2): drop `!costly_c` from `detail_tier_gated` and
    /// the costly key-hold row fails (it would answer `No` again, i.e. the pre-v0.8.123 pathology).
    ///
    /// FALSIFIER (I2, corrected in v0.8.124 — N28 named a row that does not bite): widening
    /// `detail_tier_gated` to ignore `scrubbing` entirely does NOT redden the CHEAP key-hold row,
    /// which stays `No` because the gate stays true. The rows that redden are the TAP-FROM-STILLNESS
    /// row and the two PACED-BROWSE rows: with `scrubbing` gone an ordinary browse would read as
    /// gated and answer `No` where it must answer `Now`/`AtSettle`.
    #[test]
    fn the_duck_and_the_detail_tier_read_one_predicate() {
        use DetailCDispatch::*;
        let settled = SETTLE_MS + 10;
        // A TAP FROM STILLNESS fires immediately — the v0.3.34 rule — even at elapsed ≈ 0, which is
        // exactly the case v0.8.112's `elapsed >= SETTLE_MS` mirror got backwards.
        assert_eq!(detail_c_dispatch(false, false, false, false, false, false, 0, true), Now);
        // AN ACTIVE BROWSE: the tier defers to the settle, and says so.
        assert_eq!(detail_c_dispatch(false, false, false, false, false, true, 0, true), AtSettle);
        assert_eq!(detail_c_dispatch(false, false, false, false, false, true, settled, true), Now);
        // §43 ZOOMED ALWAYS-SHARP bypasses BOTH the scrub gate and the settle gate.
        assert_eq!(detail_c_dispatch(true, true, false, false, false, true, 0, true), Now);
        // THE HARD GATES. A key-hold scrub, a filmstrip drag, or the single worker already busy:
        // the tier will not ask, so the budget is free.
        assert_eq!(detail_c_dispatch(true, false, false, false, false, false, settled, true), No);
        assert_eq!(detail_c_dispatch(false, false, true, false, false, false, settled, true), No);
        assert_eq!(detail_c_dispatch(false, false, false, false, true, false, settled, true), No);
        // NOTHING TO ASK FOR — cached, failed, on the upload hop, or already in `det_sent` (V13).
        assert_eq!(detail_c_dispatch(false, false, false, false, false, false, settled, false), No);
        assert_eq!(detail_c_dispatch(false, false, false, false, false, true, 0, false), No);
        // v0.8.123 (I2) — THE COSTLY KEY-HOLD JOINS THE WHEEL. Same hold, same rapid browse, same
        // instant: on a COSTLY lane the key-hold stops being a hard gate and becomes the wheel's
        // `AtSettle` — nothing is dispatched DURING the hold, the duck holds the budget at zero
        // through it, and the settle shot gets the machine.
        assert_eq!(detail_c_dispatch(true, false, false, true, false, true, 0, true), AtSettle);
        assert_eq!(detail_c_dispatch(false, false, false, true, false, true, 0, true), AtSettle);
        // …and at the stop, both dispatch.
        assert_eq!(detail_c_dispatch(true, false, false, true, false, true, settled, true), Now);
        // v0.8.124 (R7) — THE SLOW HOLD, pinned as INTENDED rather than discovered as a bug. At the
        // shipped "5" browse-speed stop a held key lands every 200 ms, so the latched `rapid_nav` is
        // FALSE and this answers `Now` on every landing DURING the hold. That is the invariant
        // `detail_tier_gated`'s ripple paragraph now states in gap terms — landings closer than
        // SETTLE_MS never dispatch — and it is bounded by the single-flight `det_busy` row above,
        // not by the settle clock. FALSIFIER: defer this arm (make `!rapid_nav` answer `AtSettle`)
        // and the TAP-FROM-STILLNESS row at the top fails — 150 ms back on every arrow tap, the
        // v0.3.34 regression. The two are the same expression and cannot be split.
        assert_eq!(detail_c_dispatch(true, false, false, true, false, false, 0, true), Now);
        // A FILMSTRIP DRAG is untouched by the lane — it gates on any lane, as it always did.
        assert_eq!(detail_c_dispatch(false, false, true, true, false, true, 0, true), No);

        // …and what the two callers do with it: the tier pushes `c` on `Now` only, the duck ducks on
        // anything but `No`. This is the pair that could not drift once the predicate is one fn.
        for (d, tier_pushes, duck) in
            [(Now, true, true), (AtSettle, false, true), (No, false, false)]
        {
            assert_eq!(d == Now, tier_pushes, "{d:?}");
            assert_eq!(d != No, duck, "{d:?}");
        }
    }

    /// LEVERS 1+2 TOGETHER, as the tick applies them — the owner's scenario in miniature, plus the
    /// two invariants the round must not break.
    ///
    /// FALSIFIER (L28): drop the `i != c` exemption and the displayed-shot row fails — the frame the
    /// user is looking at would queue behind the speculative window, which is the bug. Apply the
    /// runway/budget to cheap candidates too and the JPEG and mixed-folder rows fail — a pure-JPEG
    /// folder would silently get an 8+3 window. Let the budget count the displayed shot and the
    /// exemption stops being one. Preserve nothing of the input order and the priority row fails:
    /// `wanted` arrives sorted fresh-missing-first then in the cache bar's shares, and that ordering IS the
    /// pool's priority (the queue is rebuilt from it every tick).
    /// v0.8.115: [`admit_costly_prefetch`] with `derive_c = false` — the v0.8.114 admission,
    /// unchanged. Every row that uses it is therefore a BYTE-PIN of the pre-derive behaviour: the
    /// new parameter may not move a single one of them. The derive arm has its own row
    /// (`the_displayed_shots_decode_is_not_dispatched_when_it_will_be_derived`).
    /// The ration, spelled once for the rows: [`CostlyRation`] with `derive_c = false`.
    fn ration(win: (usize, usize), budget: usize) -> CostlyRation {
        CostlyRation { win, budget, derive_c: false }
    }
    /// …and with it on.
    fn derive(win: (usize, usize), budget: usize) -> CostlyRation {
        CostlyRation { win, budget, derive_c: true }
    }
    fn admit_pre_derive(
        candidates: &[usize],
        c: usize,
        capped: impl Fn(usize) -> bool,
        narrowed: impl Fn(usize) -> bool,
        win: (usize, usize),
        budget: usize,
    ) -> Vec<usize> {
        admit_costly_prefetch(candidates, c, |_| false, capped, narrowed, ration(win, budget))
    }

    #[test]
    fn the_enqueue_filter_rations_costly_shots_and_leaves_cheap_ones_alone() {
        let all_cheap = |_: usize| false;
        let all_costly = |_: usize| true;
        let full = (105usize, 35usize);
        let costly_win = costly_prefetch_window(full);

        // THE BYTE-PIN: a folder with no costly format is passed through untouched, whatever the
        // budget says — this is every JPEG session, byte for byte as v0.8.110.
        let jpeg: Vec<usize> = (90..=140).collect();
        assert_eq!(
            admit_pre_derive(&jpeg, 100, all_cheap, all_cheap, costly_win, 0),
            jpeg,
            "cheap candidates ignore BOTH the runway and the exhausted budget"
        );

        // THE OWNER'S SCENARIO: 140 costly candidates, nearest-first, a 4-of-18 budget.
        let mut heic: Vec<usize> = vec![100]; // the displayed shot leads (fresh-missing, distance 0)
        heic.extend((1..=105).map(|d| 100 + d));
        heic.extend((1..=35).map(|d| 100 - d));
        let got =
            admit_pre_derive(&heic, 100, all_costly, all_costly, costly_win, costly_prefetch_cap(18));
        assert_eq!(
            got,
            vec![100, 101, 102, 103, 104],
            "the displayed shot ALWAYS, then exactly the 4-decode costly budget — not 140 jobs"
        );
        assert!(got.len() < heic.len() / 20, "the flood is gone, not merely trimmed");

        // The budget is what bounds it, and it is spent nearest-first inside the runway.
        assert_eq!(admit_pre_derive(&heic, 100, all_costly, all_costly, costly_win, 0), vec![100],
            "budget spent (4 already decoding): only the displayed shot goes through");
        // A budget wider than the runway is still bounded BY the runway (lever 1 ∧ lever 2).
        let wide = admit_pre_derive(&heic, 100, all_costly, all_costly, costly_win, 999);
        assert_eq!(wide.len(), 1 + COSTLY_PREFETCH_AHEAD + COSTLY_PREFETCH_BEHIND);
        assert!(wide.iter().all(|&i| prefetch_admits(i, 100, costly_win)));

        // MIXED FOLDER, judged per shot: the HEICs are rationed, every JPEG still flows.
        let mixed: Vec<usize> = (95..=140).collect();
        let odd_is_costly = |i: usize| i % 2 == 1;
        let got = admit_pre_derive(&mixed, 100, odd_is_costly, odd_is_costly, costly_win, 2);
        assert!(
            mixed.iter().filter(|i| !odd_is_costly(**i)).all(|i| got.contains(i)),
            "every cheap shot in the window survives the filter"
        );
        assert_eq!(
            got.iter().filter(|i| odd_is_costly(**i)).count(),
            2,
            "…and exactly the costly budget's worth of costly ones"
        );
        // Input order (the pool's priority) is preserved verbatim.
        let mut sorted = got.clone();
        sorted.sort_by_key(|i| mixed.iter().position(|m| m == i).unwrap());
        assert_eq!(got, sorted, "the caller's nearest-first priority order survives the filter");
    }

    /// v0.8.112 (R1) — THE SEPARATION: a RELAXED costly format keeps the cap and loses only the
    /// runway. This is the whole fix for the owner's `inflight=16` flood: his mixed 12/24/48 MP
    /// folder relaxed HEIC on a run of small files, and v0.8.111 dropped the runway AND the cap with
    /// one predicate, so the jump into the 48 MP region ran uncapped.
    ///
    /// FALSIFIER (L28): pass the LIVE class as `capped` (i.e. re-join the two predicates, which is
    /// v0.8.111) and the relaxed row admits the whole 105-deep window instead of 4 — the flood, in
    /// one assertion. Pass the PRIOR as `narrowed` and the relax stops meaning anything at all, so
    /// the runway row fails.
    #[test]
    fn a_relaxed_class_widens_the_runway_and_never_lifts_the_cap() {
        let full = (105usize, 35usize);
        let costly_win = costly_prefetch_window(full);
        let cap = costly_prefetch_cap(18);
        let mut heic: Vec<usize> = vec![100];
        heic.extend((1..=105).map(|d| 100 + d));

        // COSTLY class (nothing measured): rationed by the budget AND confined to the runway.
        let tight = admit_pre_derive(&heic, 100, |_| true, |_| true, costly_win, cap);
        assert_eq!(tight, vec![100, 101, 102, 103, 104]);

        // RELAXED class (a measurement said these frames are quick): the runway predicate is now
        // false — the candidate list is no longer confined to 8+3 — but `capped` is the LANE PRIOR
        // and still true, so the concurrency is identical.
        let relaxed = admit_pre_derive(&heic, 100, |_| true, |_| false, costly_win, cap);
        assert_eq!(
            relaxed,
            vec![100, 101, 102, 103, 104],
            "a relaxed class may queue from anywhere in the window, but never more than the cap"
        );
        // …and the difference IS visible where it should be: with the budget already spent, a
        // relaxed class still yields exactly the displayed shot.
        assert_eq!(admit_pre_derive(&heic, 100, |_| true, |_| false, costly_win, 0), vec![100]);
        // The relaxed runway really is wider — a candidate 50 ahead is now eligible (it was not
        // above), it is simply rationed. Prove it by handing it the only budget there is.
        let far = vec![150usize, 151];
        assert_eq!(
            admit_pre_derive(&far, 100, |_| true, |_| true, costly_win, cap),
            Vec::<usize>::new(),
            "COSTLY: 50 ahead is outside the 8-deep runway, budget or no budget"
        );
        assert_eq!(
            admit_pre_derive(&far, 100, |_| true, |_| false, costly_win, 1),
            vec![150],
            "RELAXED: eligible at 50 ahead — and still spends the cap, one job at a time"
        );

        // THE VIEW'S OWN SPLIT, which is what the tick passes into those two slots.
        let heic_bit = FastCostView::bit_of(SrcKind::Heic);
        let relaxed_view = FastCostView::for_test(heic_bit, 0, false);
        assert!(!relaxed_view.costly(SrcKind::Heic), "the RUNWAY class relaxed");
        assert!(
            relaxed_view.costly_by_prior(SrcKind::Heic),
            "…and the CAP class did not — no measurement can lift the cap"
        );
        assert!(!relaxed_view.costly_by_prior(SrcKind::Jpeg), "a cheap prior is never capped");
        assert!(
            !FastCostView::inert().costly_by_prior(SrcKind::Heic),
            "the classic revert leaves the cap inert too — a byte-for-byte v0.8.110 restore"
        );
        // The Mac lane: hardware Image I/O is uncapped, always.
        assert!(!FastCostView::for_test(0, 0, true).costly_by_prior(SrcKind::Heic));
    }

    /// v0.8.112 (R2 — ANOMALY-1, the interactive duck): while the user is waiting on a detail or ROI
    /// decode, NO new speculative costly work starts.
    ///
    /// FALSIFIER (L28): drop the `interactive_busy` arm and the duck rows fail — which is v0.8.111,
    /// where a detail decode issued mid-browse ran alongside 4 capped HEVC decodes and measured
    /// 2400–3100 ms against the 610–790 ms the same class costs with the queue drained. Add H4's
    /// `!moving` term to it and the duck stops firing during the scrub that is the common case.
    #[test]
    fn the_costly_budget_ducks_for_an_interactive_decode() {
        let cap = costly_prefetch_cap(18);
        assert_eq!(costly_prefetch_budget(cap, 0, false), 4, "idle pool: the whole costly share");
        assert_eq!(costly_prefetch_budget(cap, 3, false), 1, "three already decoding: one slot left");
        assert_eq!(costly_prefetch_budget(cap, 4, false), 0, "at the cap: nothing new");
        assert_eq!(costly_prefetch_budget(cap, 9, false), 0, "over the cap never underflows");
        for inflight in [0usize, 1, 4, 18] {
            assert_eq!(
                costly_prefetch_budget(cap, inflight, true),
                0,
                "interactive decode in flight (inflight={inflight}): the box belongs to it"
            );
        }
        // The duck rations SPECULATION only — `admit_costly_prefetch` still passes the displayed
        // shot at budget 0, so a scrub keeps its own frames throughout (which is why this lever
        // needs no `!moving` term).
        let cands: Vec<usize> = (100..=110).collect();
        assert_eq!(
            admit_pre_derive(&cands, 100, |_| true, |_| true, (8, 3), costly_prefetch_budget(cap, 0, true)),
            vec![100]
        );
    }

    /// v0.8.115 (DERIVE-DON'T-DECODE) — THE RULING, as a table.
    ///
    /// The displayed shot's fast decode is suppressed only when all three hold: the shot's LANE
    /// PRIOR is costly, the detail tier is not gated off (no key-hold scrub, no filmstrip drag), and
    /// the detail tier has not already failed on it. Everything else keeps v0.8.114 exactly.
    ///
    /// v0.8.116 (R1) adds the fourth term: the tier must actually be going to produce a master.
    ///
    /// FALSIFIER (L28): drop the `capped` term and the JPEG row fails — a cheap lane would lose its
    /// displayed-shot decode for a derive that costs MORE than the decode it replaced, on the one
    /// class of folder this round promised not to touch. Drop `tier_gated` and the scrub/drag rows
    /// fail — the detail tier does not run during a key-hold scrub, so the frame would never be
    /// derived and the scrub would show a thumb stand-in for every shot it passed. Drop
    /// `det_failed_c` and the failed row fails: a shot whose full-res decode is latched broken would
    /// lose BOTH tiers and could never show anything again. Drop `det_frame_coming` (pass `true`) and
    /// the CACHED-MASTER row fails — the v0.8.116 R1 bug: a shot the tier is finished with keeps its
    /// fast decode suppressed for ever, with nothing left to derive from. Fold the rapid-nav term
    /// into `detail_tier_gated` instead of `fast_tier_is_display` and `detail_c_dispatch`'s own
    /// AtSettle row (above) goes red — which is why the retired arm still lives in its own function
    /// rather than in the shared gate.
    ///
    /// v0.8.118 (THE R-2 FLIP): set `R2_RAPID_HOLD_IS_DISPLAY` back to `true` and the independence
    /// table below fails at every elapsed under SETTLE_MS with the latched bit set — that is the
    /// posture whose measured cost retired it (costly peak 17-18 against a cap of 4, inflight 18, a
    /// 5.5-6.8 s settle shot against the paced 0.9 s). Delete the `!settled` term instead and nothing
    /// below moves, because the arm is gated off — which is exactly why the settle machinery is pinned
    /// by its OWN row against `detail_c_dispatch`, so a re-flip lands on a boundary still proven to
    /// agree with the detail tier's.
    #[test]
    fn the_derive_replaces_the_displayed_shots_decode_only_where_it_can() {
        // The whole point: a capped lane, mid-browse (not scrubbing, not dragging), detail healthy,
        // and a master on its way.
        assert!(derive_c_fast_frame(true, false, false, true), "capped lane + browsing ⇒ derive, not decode");
        // A cheap lane is untouched — this is every JPEG session.
        assert!(!derive_c_fast_frame(false, false, false, true), "a cheap lane still decodes its own frame");
        // The tier is gated off (key-hold scrub or filmstrip drag): the FAST frame is the display,
        // and nothing will land to derive from.
        assert!(!derive_c_fast_frame(true, true, false, true), "a gated detail tier ⇒ the fast ask continues");
        // The detail tier has latched a failure for this shot: no master is ever coming.
        assert!(!derive_c_fast_frame(true, false, true, true), "a failed detail ⇒ the fast tier must still try");
        // v0.8.116 (R1): the master is ALREADY cached and nothing is in flight — the tier is finished
        // with this shot, so a suppression here is one nothing would ever lift.
        assert!(
            !derive_c_fast_frame(true, false, false, false),
            "a master the tier is finished with ⇒ the fast tier decodes its own frame"
        );

        // v0.8.116 (R1): the fourth term's own table. The three phases of a request — queued/decoding,
        // staging on the upload thread, then cached — must each keep the answer TRUE, so the
        // suppression holds across a whole browse step and flips exactly once.
        assert!(det_frame_coming(false, false, false), "no master yet ⇒ the tier will decode one");
        assert!(det_frame_coming(false, true, false), "requested / decoding ⇒ still coming");
        assert!(det_frame_coming(true, true, false), "landed but not yet drained ⇒ still coming");
        assert!(det_frame_coming(true, false, true), "staging on the upload thread ⇒ still coming");
        assert!(!det_frame_coming(true, false, false), "cached and idle ⇒ nothing more is coming");

        // v0.8.116 (R2): the wheel-hold — RETIRED by the v0.8.118 R-2 flip. `scrubbing` is false for a
        // wheel browse, so the rapid-nav arm was the only thing that could ever make the fast tier the
        // display path there; with the arm gated off a wheel hold reads as the ordinary browse it is,
        // which is v0.8.115's posture (thumbnails serve the hold, the settle shot gets the machine).
        assert!(
            !fast_tier_is_display(false, false, false, false, true, 30),
            "v0.8.118: a wheel hold no longer claims the display path, so the derive stays on and \
             nothing is dispatched for a shot the user is passing"
        );
        assert!(
            !fast_tier_is_display(false, false, false, false, false, 30),
            "an ordinary paced browse is not a hold"
        );
        assert!(
            !fast_tier_is_display(false, true, false, false, true, 30),
            "§43 zoom-sharp: the DETAIL tier is the display path, rapid nav or not"
        );
        // v0.8.123 (I2): the key-hold's two lanes, side by side — the same gesture, and the answer
        // turns on the LANE alone. Cheap: the fast tier really is the display (byte-identical to
        // v0.8.122). Costly: it is not, so the derive suppression stays ON and the hold serves
        // thumbnails, exactly as the wheel hold above does.
        assert!(
            fast_tier_is_display(true, false, false, false, true, 30),
            "a CHEAP key-hold: the fast frame is the display path, unchanged"
        );
        assert!(
            !fast_tier_is_display(true, false, false, true, true, 30),
            "v0.8.123 (I2): a COSTLY key-hold takes the wheel's posture — derive, don't decode"
        );
        // THE FLIP AS A TABLE: the answer is INDEPENDENT of the latched bit AND of the nav clock now —
        // at every elapsed either side of the settle boundary, with the bit set or clear, the question
        // is exactly the shared gate. (v0.8.117's two rows at 30 ms and SETTLE_MS − 1 are the ones this
        // inverts; the stale-read row it added is subsumed here at 900 ms.)
        for ms in [0u64, 1, SETTLE_MS - 1, SETTLE_MS, 900, 5_000] {
            for rapid in [false, true] {
                for costly in [false, true] {
                    for (scr, zs, drag) in [
                        (true, false, false),
                        (false, false, true),
                        (true, true, false),
                        (false, false, false),
                    ] {
                        assert_eq!(
                            fast_tier_is_display(scr, zs, drag, costly, rapid, ms),
                            detail_tier_gated(scr, zs, drag, costly),
                            "the fast tier is the display path for the two STANDING modes and nothing \
                             else (scrub={scr}, zoom_sharp={zs}, drag={drag}, costly={costly}, \
                             rapid={rapid}, elapsed {ms} ms)"
                        );
                    }
                }
            }
        }
        // …and THE SETTLE MACHINERY THE FLIP KEEPS is still the detail tier's own, unchanged: the
        // dispatch predicate holds `c` for the settle exactly while a rapid browse is inside SETTLE_MS.
        // That boundary is what a re-flip would ride on, so it is measured here rather than assumed —
        // and it is the half V3 leaves standing (the expression and the constant are shared; only the
        // call sites' epochs differ, one tick apart and on the safe side of `det_frame_coming`).
        for ms in [0u64, 1, SETTLE_MS - 1, SETTLE_MS, 900, 5_000] {
            assert_eq!(
                detail_c_dispatch(false, false, false, false, false, true, ms, true)
                    == DetailCDispatch::AtSettle,
                ms < SETTLE_MS,
                "the detail tier holds a rapid nav for the settle exactly under SETTLE_MS ({ms} ms)"
            );
            // v0.8.123 (I2): a COSTLY key-hold now rides that SAME boundary rather than being
            // gated out of it — which is what "joins the wheel's classification" means in one row.
            assert_eq!(
                detail_c_dispatch(true, false, false, true, false, true, ms, true)
                    == DetailCDispatch::AtSettle,
                ms < SETTLE_MS,
                "a costly key-hold rides the tier's settle boundary too ({ms} ms)"
            );
        }

        // …and the gate itself, which `detail_c_dispatch` shares so the two cannot drift.
        assert!(detail_tier_gated(true, false, false, false), "a CHEAP key-hold gates the tier");
        assert!(
            !detail_tier_gated(true, false, false, true),
            "v0.8.123 (I2): a COSTLY key-hold does not — it is the wheel hold's posture now"
        );
        assert!(!detail_tier_gated(true, true, false, false), "§43 zoom-sharp: the tier IS the display path");
        assert!(detail_tier_gated(false, false, true, false), "a filmstrip drag gates the tier");
        assert!(detail_tier_gated(false, false, true, true), "…on any lane — the drag arm is lane-blind");
        assert!(!detail_tier_gated(false, false, false, false), "an ordinary browse does not");
        assert!(!detail_tier_gated(false, false, false, true), "…nor a costly one");
        // The SHARING is the point, not the values: every gated combination must make the dispatch
        // predicate answer No, whatever the timing arguments say.
        for (scr, zs, drag, costly) in [
            (true, false, false, false),
            (true, false, false, true),
            (false, false, true, false),
            (false, false, true, true),
            (true, false, true, true),
            (true, true, false, false),
            (false, false, false, true),
        ] {
            let gated = detail_tier_gated(scr, zs, drag, costly);
            let d = detail_c_dispatch(scr, zs, drag, costly, false, false, 10_000, true);
            assert_eq!(
                gated,
                d == DetailCDispatch::No,
                "the gate and the dispatch predicate disagree for (scrub={scr}, zoom_sharp={zs}, \
                 drag={drag}, costly={costly}) — they are supposed to be the same two clauses"
            );
        }

        // CLASSIC REVERT: the posture switch makes every format cheap by prior, so the whole round
        // is inert — no measurement, no flag of its own, no second code path.
        assert!(
            !derive_c_fast_frame(FastCostView::inert().costly_by_prior(SrcKind::Heic), false, false, true),
            "FALCON_CLASSIC_POSTURE=1 reverts the derive with the rest of the posture"
        );
    }

    /// v0.8.116 (R5) — THE ASK, which is not the suppression.
    ///
    /// The derive costs the detail worker a ~52 ms copy of the master BEFORE it can send the sharp
    /// frame — i.e. on the critical path of the frame the user is waiting on. When `c`'s scrub frame is
    /// already banked and serving, that copy buys nothing at all, so the request goes out with the
    /// derive flag clear and the detail decode proceeds exactly as it did before this epic.
    ///
    /// FALSIFIER (L28): drop the `c_fast_serves` term and the "already banked" row fails — every
    /// landing on a shot whose scrub frame is in hand (a step BACK across a warm cache is the common
    /// one) pays the copy again, and the frame it produces replaces an identical one. Invert it and the
    /// derive only ever fires where it is useless.
    #[test]
    fn the_derive_is_asked_for_only_when_the_scrub_frame_is_missing() {
        assert!(derive_ask(true, false), "suppressed decode + no banked frame ⇒ ask for the derive");
        assert!(!derive_ask(true, true), "the scrub frame already serves ⇒ no copy, no derive");
        assert!(!derive_ask(false, false), "no suppression ⇒ no derive (the cheap-lane path)");
        assert!(!derive_ask(false, true), "neither term alone can ask");
        // The "serves" input is the PREFETCH's own classifier, not a second opinion: a satisfied bucket
        // reads as served, a stale one does not (that entry is still wanted, so its derive still helps).
        // v0.8.117 (F13): the classifier takes the ENTRY and the LIVE TURNS, so the baked-turns half is
        // inside it too — v0.8.116 tested turns with a hand-written `.filter()` at each of the two call
        // sites, which is the divergence the v0.8.114 hand-mirror lesson is about.
        fn fe(dim: u32, turns: u8) -> crate::tick::FastEntry {
            crate::tick::FastEntry {
                rendition: Default::default(),
                img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
                w: 1,
                h: 1,
                blur: std::sync::Arc::from(&[0u8; 4][..]),
                bw: 1,
                bh: 1,
                dim,
                turns,
            }
        }
        assert!(crate::render_prefetch::fast_want_class(Some(&fe(2176, 0)), 2176, 0).is_none(), "an exact bucket serves");
        assert!(crate::render_prefetch::fast_want_class(Some(&fe(4096, 0)), 2176, 0).is_none(), "a larger bucket serves");
        assert!(crate::render_prefetch::fast_want_class(Some(&fe(1088, 0)), 2176, 0).is_some(), "a stale bucket is still wanted");
        assert!(crate::render_prefetch::fast_want_class(None, 2176, 0).is_some(), "nothing cached is still wanted");
        // …and the turns row: a frame baked for a rotation the shot no longer carries reads as ABSENT
        // (fresh-missing priority — the v0.8.0 rule), so it never counts as serving.
        assert_eq!(
            crate::render_prefetch::fast_want_class(Some(&fe(2176, 1)), 2176, 0),
            Some(false),
            "a satisfied bucket baked for the WRONG turns is not served — it is fresh-missing"
        );
    }

    /// v0.8.116 (R4) — THE DERIVED FRAME'S STAMPS, held to the contract that makes the whole path
    /// legal: a derived frame must be indistinguishable from a decoded one everywhere downstream.
    ///
    /// Until this round the stamping lived inside a closure in `main` and nothing could reach it — the
    /// L28 gap the v0.8.115 close recorded against itself ("the current row cannot bite the shipping
    /// stamp"). `support::derive_frame` is that body, so the five fields the contract names can each be
    /// asserted on the value the worker actually sends: the WANT bucket (`dim`) and sampling mode
    /// (`sup`) the tier asked for, the SOURCE gamut (these pixels are pre-transform), the EXIF base
    /// orientation the detail worker read, and `derived` — the one honest difference.
    ///
    /// The pixels are synthetic (no codec, no files), which is the point: this row is about the
    /// bookkeeping, and `falcon-decode`'s own suite plus the real-file HEIC rows own the fidelity.
    ///
    /// v0.8.168 (F6): …and this row drives the UNMANAGED job, which is why its gamut assert can say
    /// "source gamut" flatly. The other stamp — a master the GPU-colour door already baked into the
    /// OUTPUT gamut — is chosen by [`derived_frame_gamut`] and gated by
    /// `a_gpu_coloured_master_derives_and_is_stamped_already_managed`; what rides HERE is only that
    /// `derive_frame` copies the job's answer through without opinion. `managed: false` below is
    /// therefore load-bearing, not boilerplate.
    ///
    /// FALSIFIER (L28): stamp the frame with `falcon_decode::PREVIEW_CACHE_DIM` instead of `job.dim`
    /// (the S1 quarantine value) and the dim row fails — `dim_satisfies` refuses that value against
    /// every want, so the frame would be banked and never serve. Set `derived: false` and the last row
    /// fails: the drain would then clear pump marks this id never owned, un-counting a real costly
    /// decode of the same shot and leaving it in no guard at all. Copy the LIVE atomics inside
    /// `derive_frame` instead of using the job's captured `dim`/`sup` and the tier-flip drop at the
    /// drain stops working (the frame would always look current).
    #[test]
    fn a_derived_frame_is_stamped_exactly_as_a_decoded_one() {
        // A 128×96 source: big enough that the reduction really runs, small enough to be instant.
        let (sw, sh) = (128u32, 96u32);
        let mut rgba = vec![0u8; (sw * sh * 4) as usize];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = (i / 7 % 241) as u8;
            px[2] = (i / 13 % 239) as u8;
            px[3] = 255;
        }
        let job = DeriveJob {
            ticket: Default::default(), id: 42,
            shot: crate::identity::live_id(42),
            gen: 9,
            rgba,
            w: sw,
            h: sh,
            dim: 64,
            sup: true, // → a 64 px ask, half the master's long side: a real reduction
            gamut: Gamut::DisplayP3, // a NON-sRGB source, so a stray transform would show
            managed: false, // v0.8.168: the ORDINARY derive — pre-transform pixels (see the doc)
            base: 3,
            // v0.8.172 (G4): the v0.8.115 producer — the DETAIL tier's master. It owns no pump mark
            // and banks nothing, which is what the `derived` / `l2` assertions below are about.
            src: DeriveSource::DetailMaster,
        };
        let frost: crate::tick::FrostMap = Arc::new(Mutex::new(HashMap::new()));
        let misses = AtomicUsize::new(0);
        let (d, _ms) = derive_frame(job, &frost, false, &misses, true);

        assert_eq!(d.id, 42, "the shot id rides through");
        assert_eq!(d.gen, 9, "the folder generation rides through (the drain's staleness guard)");
        assert_eq!(d.dim, 64, "filed under the tier's WANT bucket, never the pixel long side");
        assert!(
            crate::l2::dim_satisfies(d.dim, 64),
            "a derived frame must SERVE its own bucket — the S1 quarantine dim would make it \
             permanently un-serving"
        );
        assert!(d.sup, "the sampling mode the tier asked for, so a mid-flight flip drops it");
        assert_eq!(
            d.gamut,
            Gamut::DisplayP3,
            "SOURCE gamut — for THIS job, which is the unmanaged one: the CPU holds no transformed \
             pixels unless the GPU-colour door produced the master (`derived_frame_gamut`)"
        );
        assert!(!d.managed, "…and the bake identity says so, which is what the upload asks");
        assert_eq!(d.base, 3, "the EXIF base orientation the detail worker read");
        assert!(d.derived, "the one bookkeeping difference — the drain must not clear pump marks");
        assert!(
            matches!(d.l2, L2Deposit::Frame),
            "v0.8.172 (G1): the DETAIL tier's derive banks NOTHING — its master is that tier's own,              and a resident flagged `master` would be published to the full-res tier as its frame"
        );
        assert_eq!((d.w, d.h), (64, 48), "reduced to the ask, aspect kept");
        assert_eq!(d.rgba.len(), (d.w * d.h * 4) as usize, "a complete RGBA8 frame");
        assert!(!d.blur.is_empty() && d.bw > 0 && d.bh > 0, "the frosted mip ships with the frame");
    }

    /// v0.8.168 (F5) — **A MANAGED DERIVE DOES NOT SPEND A `fmiss=`.**
    ///
    /// `frost_mip_hit` requires the parked thumb mip and the frame to agree about their colour
    /// space, and a managed derive is stamped in the OUTPUT gamut while every thumb mip is stamped
    /// in the file's own. So the reuse probe could only ever MISS on such a frame — and each miss
    /// bumps `frost_misses`, the counter whose documented meaning (tick.rs, `frost_mip_hit`) is a
    /// divergent-colour-space class "measured EMPTY on the testkit". One phone folder on a
    /// gpu-colour box would have printed `fmiss=` in the hundreds and pointed the next reader at a
    /// divergence that does not exist.
    ///
    /// Both arms are asserted, because the claim is that the counter still MEANS something: the
    /// unmanaged frame with a genuinely divergent mip still counts its miss.
    ///
    /// FALSIFIER (L28): drop the `&& !job.managed` term in `derive_frame` and the managed row
    /// reddens at `fmiss == 1`. Make the bypass unconditional (`false` for every job) and the
    /// unmanaged row reddens — the real divergence would stop being reported.
    #[test]
    fn a_managed_derive_bypasses_the_frost_probe_without_counting_a_miss() {
        let (sw, sh) = (64u32, 48u32);
        let src_px = vec![128u8; (sw * sh * 4) as usize];
        // A parked mip in the FILE's space — what the thumb tier produces for this shot.
        let frost: crate::tick::FrostMap = Arc::new(Mutex::new(HashMap::new()));
        frost.lock().unwrap().insert_at(7, (Arc::from(vec![9u8; 4 * 4 * 4]), 4, 4, Gamut::DisplayP3));
        let job = |managed: bool, gamut: Gamut| DeriveJob {
            ticket: Default::default(), id: 7,
            shot: crate::identity::live_id(7),
            gen: 1,
            rgba: src_px.clone(),
            w: sw,
            h: sh,
            dim: 32,
            sup: false,
            gamut,
            managed,
            base: 0,
            src: DeriveSource::DetailMaster,
        };

        // (a) THE MANAGED DERIVE: stamped in the output gamut, so the parked mip can never match.
        //     The probe is skipped, the mip is built from the derived frame, no miss is counted.
        let m = AtomicUsize::new(0);
        let (d, _) = derive_frame(job(true, Gamut::Custom), &frost, true, &m, true);
        assert_eq!(
            m.load(Ordering::Relaxed),
            0,
            "a managed derive misses BY DESIGN — counting it would make `fmiss=` mean two things"
        );
        assert!(!d.blur.is_empty(), "…and it still ships a mip, downscaled from its own pixels");

        // (b) THE UNMANAGED CONTROL, same map, same shot: a genuine colour-space divergence, and
        //     it is still reported. (sRGB frame vs a Display-P3 mip — the W5 embedded-preview case
        //     the counter exists for.)
        let m = AtomicUsize::new(0);
        let (_, _) = derive_frame(job(false, Gamut::Srgb), &frost, true, &m, true);
        assert_eq!(
            m.load(Ordering::Relaxed),
            1,
            "the divergent class the counter was built for must still count"
        );
    }

    /// v0.8.115 — THE ADMISSION, both ways. The displayed shot is the ONLY index the derive flag
    /// touches, and it touches nothing else about the queue.
    ///
    /// FALSIFIER (L28): push `c` anyway under `derive_c` (i.e. revert the `continue`) and the first
    /// row fails — the ~2.4 s HEVC decode this round exists to remove would be back on the pool.
    /// Apply the flag to any index other than `c` (say, to every capped candidate) and the
    /// neighbours row fails: the rationed speculation would silently stop being dispatched with
    /// nothing deriving it, and the browse would run with an empty scrub cache both sides.
    #[test]
    fn the_displayed_shots_decode_is_not_dispatched_when_it_will_be_derived() {
        let costly_win = costly_prefetch_window((105, 35));
        let cap = costly_prefetch_cap(18);
        let mut heic: Vec<usize> = vec![100];
        heic.extend((1..=105).map(|d| 100 + d));
        heic.extend((1..=35).map(|d| 100 - d));

        // v0.8.114: the displayed shot leads the queue.
        let before = admit_costly_prefetch(&heic, 100, |_| false, |_| true, |_| true, ration(costly_win, cap));
        assert_eq!(before, vec![100, 101, 102, 103, 104]);

        // v0.8.115: it is not queued at all — and the rationed neighbours are UNCHANGED, so the
        // cap's own arithmetic is untouched by the suppression.
        let after =
            admit_costly_prefetch(&heic, 100, |_| false, |_| true, |_| true, derive(costly_win, cap));
        assert_eq!(after, vec![101, 102, 103, 104], "c is derived, not decoded — everything else stands");
        assert_eq!(&before[1..], &after[..], "the suppression touches ONLY the displayed shot");

        // With the budget spent the queue is now EMPTY rather than "the displayed shot alone" —
        // which is the whole measured difference: during a browse the budget is 0 throughout, so
        // this is the state the pool actually sits in, and at v0.8.114 it still meant one fresh
        // multi-second decode per shot passed.
        assert_eq!(
            admit_costly_prefetch(&heic, 100, |_| false, |_| true, |_| true, derive(costly_win, 0)),
            Vec::<usize>::new(),
            "budget 0 + derive: the pool is handed NOTHING for this shot"
        );
        assert_eq!(
            admit_costly_prefetch(&heic, 100, |_| false, |_| true, |_| true, ration(costly_win, 0)),
            vec![100],
            "…where v0.8.114 still dispatched the exempt admission"
        );

        // A MIXED folder: the flag is about the displayed shot, so the cheap neighbours flow either
        // way and a cheap DISPLAYED shot is never suppressed (the tick never sets the flag for one,
        // but the function must not depend on that).
        let mixed: Vec<usize> = (95..=140).collect();
        let odd_is_costly = |i: usize| i % 2 == 1;
        let with =
            admit_costly_prefetch(&mixed, 100, |_| false, odd_is_costly, odd_is_costly, derive(costly_win, 2));
        let without =
            admit_costly_prefetch(&mixed, 100, |_| false, odd_is_costly, odd_is_costly, ration(costly_win, 2));
        assert_eq!(
            without.iter().filter(|&&i| i != 100).copied().collect::<Vec<_>>(),
            with.iter().filter(|&&i| i != 100).copied().collect::<Vec<_>>(),
            "every non-displayed shot, cheap or costly, is admitted identically"
        );
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X1 / F1) — **A COMPARE HALF IS NOT SPECULATION.**
    ///
    /// The compare half that is NOT `c` is on the screen, and until this round this one site of
    /// the fast tier rationed it as speculation — refused on the runway forever (a distance test,
    /// not a budget) and refused for the whole life of every interactive decode. The three legs are
    /// the budget, the runway and the derive.
    ///
    /// RED-FIRST (run against the seven-argument admission, which had no way to be told):
    /// `a compare half is on the screen: it is never rationed as speculation, got [100]`.
    ///
    /// FALSIFIER (L28), BOTH RUN, one per mutation: drop `admit_costly_prefetch`'s `explicit(i)`
    /// arm and the first assert reddens with that same line; move the `derive_c` suppression into
    /// the explicit arm as well (`if explicit(i) { if derive_c { continue } … }`) and the LAST
    /// assert reddens — half B has no detail decode of its own to be derived from.
    #[test]
    fn the_compare_half_is_not_rationed_as_speculation() {
        let c = 100usize;
        let half = 140usize; // the OTHER compare half — 40 ahead, far outside the costly runway
        let win = (8usize, 3usize); // `costly_prefetch_window`'s own shape
        let cands = vec![c, half, 141];
        // the caller's own `support::displayed_shot` closure: `c` and both on-screen halves
        let displayed = |i: usize| displayed_shot(i, c, true, c, half, 400);

        // THE BUDGET LEG. Everything costly, the budget spent by an interactive decode
        // (`costly_prefetch_budget` returns 0 while `interactive_busy`).
        let got = admit_costly_prefetch(&cands, c, displayed, |_| true, |_| true, ration(win, 0));
        assert!(
            got.contains(&half),
            "a compare half is on the screen: it is never rationed as speculation, got {got:?}"
        );
        assert!(!got.contains(&141), "…and the speculative neighbour beside it still is");

        // THE RUNWAY LEG. Budget wide open, but the half sits outside the costly runway.
        let wide = admit_costly_prefetch(&cands, c, displayed, |_| true, |_| true, ration(win, 8));
        assert!(
            wide.contains(&half),
            "the runway is a distance test and the half is far BY DEFINITION, got {wide:?}"
        );
        assert!(!wide.contains(&141), "…and a far speculative candidate is still refused");

        // THE DERIVE LEG. `derive_c` suppresses the DISPLAYED shot's decode alone — half B has its
        // own detail frame and needs its own fast frame.
        let der = admit_costly_prefetch(&cands, c, displayed, |_| true, |_| true, derive(win, 0));
        assert!(!der.contains(&c), "the displayed shot is derived, not decoded");
        assert!(der.contains(&half), "…and the half is not derived from anything");
    }

    /// LEVER 3 — the folder-open priming hold: it protects the drag-in decode and then gets out of
    /// the way.
    ///
    /// FALSIFIER (L28): release on "the request went out" instead of on the LANDING and the
    /// in-flight row fails — which is the measured 2913 ms drag-in, because H4's `!moving` term
    /// declines to collapse anything for SETTLE_MS after boot and the hold was handing the window
    /// back inside exactly that gap. Drop the `detail_busy` term and the slow-decode row fails: a
    /// 2 s HEVC decode would be cut loose at 500 ms and finish contended after all. Drop the elapsed
    /// bound and the never-engaged row fails — a folder whose displayed shot never reaches the
    /// detail tier (compare mode, a scan landing mid-scrub) would have its prefetch suppressed for
    /// the whole session. v0.8.112: drop the `navigated` term and the arrowed-away row fails — the
    /// hold would follow the TIER rather than the shot it was armed for, leaving a user who starts
    /// browsing 200 ms after a folder land with a (0,0) window for the whole of a decode belonging
    /// to a photo they have already left (the audit's P4).
    #[test]
    fn open_priming_protects_the_first_detail_decode_then_releases() {
        assert!(open_prime_holds(true, false, false, false, 0), "armed, nothing landed: the flood waits");
        assert!(
            open_prime_holds(true, false, false, true, 10 * OPEN_PRIME_MAX_MS),
            "a decode IN FLIGHT is followed however long it takes — the bound is for a tier that \
             never engaged, not for a slow frame"
        );
        assert!(
            !open_prime_holds(true, false, true, true, 0),
            "HAND-OFF: the full-res is on the stage, so the browse gets its window back at once"
        );
        assert!(
            !open_prime_holds(true, false, false, false, OPEN_PRIME_MAX_MS),
            "the bound releases a folder whose displayed shot never reaches the detail tier"
        );
        assert!(!open_prime_holds(false, false, false, true, 0), "never armed = never holds");
        // v0.8.112 (R4): NAVIGATED AWAY — the premise is gone, so the browse gets its runway back
        // immediately, however long the decode it was protecting still has to run.
        assert!(
            !open_prime_holds(true, true, false, true, 0),
            "the user arrowed off the primed shot: the hold protected THAT photo, and it is gone"
        );
        assert!(!open_prime_holds(true, true, false, true, 10 * OPEN_PRIME_MAX_MS));
    }

    /// Nearby photos (2 November): the let-through reads the owner's 2 only with an opening hold on,
    /// nothing harder holding, and the current photo's own frame on stage. `mac` runs both ways here on
    /// both platforms.
    ///
    /// FALSIFIERS (L28, run as NP-1 to NP-5): drop `shown == Some(c)` and the landing and just-stepped
    /// rows read 2; drop `photo_ready` and the stand-in row reads 2; drop `!harder_hold` and the gesture
    /// row reads 2; drop `!mac` and the Mac row reads 2; drop `opening_hold` and the no-hold row reads 2.
    #[test]
    fn the_open_let_through_needs_the_photo_on_stage_and_only_loosens_the_opening_holds() {
        let c = 40;
        assert_eq!(OPEN_LET_THROUGH, 2, "the owner's choice, each side");
        assert_eq!(open_let_through(false, true, false, true, Some(c), c), 2, "held, nothing harder, on stage");
        assert_eq!(open_let_through(true, true, false, true, Some(c), c), 0, "the Mac has no let-through");
        assert_eq!(open_let_through(false, false, false, true, Some(c), c), 0, "no opening hold: nothing to loosen");
        assert_eq!(open_let_through(false, true, true, true, Some(c), c), 0, "a gesture, memory or background hold stays absolute");
        assert_eq!(open_let_through(false, true, false, false, Some(c), c), 0, "a thumbnail stand-in is not the photo's own frame");
        assert_eq!(open_let_through(false, true, false, true, None, c), 0, "a landing tick: `photo_ready` is still last tick's");
        assert_eq!(open_let_through(false, true, false, true, Some(c - 1), c), 0, "just stepped: the old photo is on stage");
    }

    /// Nearby photos (2 November): "slow formats" is HEIC and a RAW develop, on Windows; the Mac keeps
    /// the window shut for every format.
    ///
    /// FALSIFIERS (L28, run as NP-6 to NP-8): replace `kind == SrcKind::Heic` with `false` and the HEIC
    /// row reddens; drop `raw_develop` and the develop row reddens; drop `mac` and the Mac rows redden.
    #[test]
    fn only_heic_a_raw_develop_or_the_mac_keeps_priming_shut() {
        let others = [SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp, SrcKind::Jxl, SrcKind::Bmp, SrcKind::Gif];
        for kind in others {
            assert!(!priming_shuts_window(false, kind, false), "{kind:?} is not a slow format");
        }
        assert!(priming_shuts_window(false, SrcKind::Heic, false), "HEIC keeps the window shut");
        assert!(priming_shuts_window(false, SrcKind::Jpeg, true), "the same JPEG shot with its RAW being developed");
        for kind in others.into_iter().chain([SrcKind::Heic]) {
            assert!(priming_shuts_window(true, kind, false), "the Mac is unchanged for {kind:?}");
        }
    }

    /// The view's OWN rule: a measurement wins where one has landed, the prior everywhere else —
    /// which is what protects the very first folder open, before a single frame has been decoded.
    ///
    /// FALSIFIER (L28): make `costly` fall back to Cheap instead of the prior and the
    /// no-measurement row fails — the flood happens at folder open, exactly when there is nothing
    /// measured, so a Cheap fallback would ship a posture that never engages when it matters.
    #[test]
    fn the_cost_view_falls_back_to_the_prior_before_anything_is_measured() {
        let heic_bit = FastCostView::bit_of(SrcKind::Heic);
        let unmeasured = FastCostView::for_test(0, 0, false);
        assert!(
            unmeasured.costly(SrcKind::Heic),
            "no measurement yet → the PRIOR, which is the whole point at folder open"
        );
        assert!(!unmeasured.costly(SrcKind::Jpeg));

        // A landed measurement overrides the prior in BOTH directions — for the RUNWAY class.
        let relaxed = FastCostView::for_test(heic_bit, 0, false);
        assert!(!relaxed.costly(SrcKind::Heic), "a 12 MP HEIC folder measured cheap → full window");
        let confirmed = FastCostView::for_test(heic_bit, heic_bit, false);
        assert!(confirmed.costly(SrcKind::Heic));
        assert!(!confirmed.costly(SrcKind::Jpeg), "one format's measurement never speaks for another");
        // …and never for the CAP class, whichever way the measurement went (v0.8.112, R1).
        assert!(relaxed.costly_by_prior(SrcKind::Heic) && confirmed.costly_by_prior(SrcKind::Heic));

        // Every SrcKind gets its own slot — a collision would merge two formats' classifications.
        let kinds = [
            SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp, SrcKind::Heic,
            SrcKind::Jxl, SrcKind::Bmp, SrcKind::Gif, SrcKind::Unsupported,
        ];
        let mut slots: Vec<u32> = kinds.iter().map(|&k| cost_slot(k)).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), kinds.len(), "two SrcKinds share a cost slot");
        assert!(slots.iter().all(|&s| s < 32), "every slot fits the u32 mask");
    }

    #[test]
    fn png_can_tighten_from_measurement_without_changing_jpeg_or_heic_lane_policy() {
        use FastCost::*;
        assert_eq!(raster_cost_step(SrcKind::Png,Cheap,Cheap,1000,None),Costly);
        assert_eq!(raster_cost_step(SrcKind::Png,Cheap,Cheap,80,None),Cheap);
        assert_eq!(raster_cost_step(SrcKind::Jpeg,Cheap,Cheap,1000,None),Cheap);
        assert_eq!(raster_cost_step(SrcKind::Heic,Cheap,Cheap,1000,None),Cheap);
        let png = 1 << cost_slot(SrcKind::Png);
        let view = FastCostView { known: png, measured: png, heic_accelerated: true, classic: false };
        assert!(view.costly(SrcKind::Png));
        assert!(!view.costly(SrcKind::Jpeg));
        assert!(!view.costly_by_prior(SrcKind::Png),"measurement does not change decoder selection");
    }
}

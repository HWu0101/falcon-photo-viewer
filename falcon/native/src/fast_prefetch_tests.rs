//! Tests of `fast_prefetch.rs`, mounted from it as `tests`: the compare drag, the convergence wave, the posture and the
//! fast panic latch.
use super::*;

/// v0.8.182 (2026-08-13 owner report) — the two numbers the compare-drag churn was made of, pinned
/// where they are computed. The BEHAVIOURAL twins live in `render_prefetch.rs` (`step_prefetch_detail`'s own
/// rig) and in `tipgeom_tests` (the gesture wire); these are the pure ones.
#[cfg(test)]
mod cmp_drag_churn_tests {
    use super::*;

    /// **COMPARE NEVER DEEPENS THE DETAIL WINDOW** — the arm, as a table.
    ///
    /// RED-FIRST — RUN. Against the shipped v0.8.181 expression (`!zoomed && !scrubbing &&
    /// !film_dragging && still`) the first compare row reads
    /// `compare never deepens (zoomed false scrub false drag false still true)`, because `zoomed` is
    /// itself `!compare && zoom > 1.001` and so is FALSE in compare no matter how far the user has
    /// zoomed in. That is the inversion the owner's log was filming.
    #[test]
    fn compare_never_deepens_the_detail_window() {
        // THE DEEPEN CASE, unchanged: single view, unzoomed, no gesture, still for long enough.
        assert!(
            idle_deepen_allowed(false, false, false, false, true, false, false),
            "E3's own arm still fires — a quiet single-view stop banks its deep neighbourhood"
        );
        // COMPARE REFUSES IT WHATEVER THE OTHER FOUR SAY. Exhaustive, because the defect was not a
        // rare combination: it was every state compare can be in.
        for zoomed in [false, true] {
            for scrubbing in [false, true] {
                for dragging in [false, true] {
                    for still in [false, true] {
                        assert!(
                            !idle_deepen_allowed(zoomed, true, scrubbing, dragging, still, false, false),
                            "compare never deepens (zoomed {zoomed} scrub {scrubbing} \
                             drag {dragging} still {still})"
                        );
                    }
                }
            }
        }
        // …AND THE OTHER FOUR TERMS ARE THE SHIPPED ONES. Each alone refuses.
        assert!(!idle_deepen_allowed(true, false, false, false, true, false, false), "zoomed has its own window");
        assert!(!idle_deepen_allowed(false, false, true, false, true, false, false), "a key-hold scrub is motion");
        assert!(!idle_deepen_allowed(false, false, false, true, true, false, false), "a strip drag is motion");
        assert!(!idle_deepen_allowed(false, false, false, false, false, false, false), "…and it must be STILL");
    }

    /// v0.8.195 (EFFICIENCY MODE, consumer 1) — **THE POSTURE WITHHOLDS THE WIDENED WINDOW, AND
    /// NOTHING ELSE.**
    ///
    /// Two directions, because a cut that cannot be undone is the L43 class: engaged refuses every
    /// state the arm would otherwise deepen, and the identical five inputs with the posture released
    /// answer exactly as they did before this round. The (3, 1) window this leaves standing is the
    /// call site's `else` branch and is untouched by construction — this predicate only ever chooses
    /// between "widen" and "do not widen".
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `!efficiency` term and the first assert reads
    /// "the posture withholds the deepened window"; make the term the whole predicate (drop the
    /// other five) and the released half of the loop reddens on the compare row.
    #[test]
    fn the_efficiency_posture_withholds_the_idle_deepened_window() {
        assert!(
            !idle_deepen_allowed(false, false, false, false, true, true, false),
            "the posture withholds the deepened window — the state E3 would otherwise widen in"
        );
        // ENGAGED refuses every combination; RELEASED answers exactly as the pre-v0.8.195 arm did.
        for zoomed in [false, true] {
            for compare in [false, true] {
                for scrubbing in [false, true] {
                    for dragging in [false, true] {
                        for still in [false, true] {
                            assert!(
                                !idle_deepen_allowed(zoomed, compare, scrubbing, dragging, still, true, false),
                                "engaged never deepens (zoomed {zoomed} cmp {compare} \
                                 scrub {scrubbing} drag {dragging} still {still})"
                            );
                            assert_eq!(
                                idle_deepen_allowed(zoomed, compare, scrubbing, dragging, still, false, false),
                                !compare && !zoomed && !scrubbing && !dragging && still,
                                "released is byte-for-byte the shipped five-term arm"
                            );
                        }
                    }
                }
            }
        }
    }

    /// 2026-10-25: the background release withholds the widened window in every state, and lets
    /// the shipped arm decide alone once it ends.
    #[test]
    fn the_background_release_withholds_the_idle_deepened_window() {
        assert!(!idle_deepen_allowed(false, false, false, false, true, false, true),
            "a still, unzoomed single view in the background must not widen");
        for zoomed in [false, true] {
            for compare in [false, true] {
                for still in [false, true] {
                    assert!(!idle_deepen_allowed(zoomed, compare, false, false, still, false, true));
                    assert_eq!(idle_deepen_allowed(zoomed, compare, false, false, still, false, false),
                        !compare && !zoomed && still);
                }
            }
        }
    }

    /// **THE WANT CAP IS THE NUMBER OF FRAMES THAT CAN BE RETIRED** — including at this session's
    /// numbers, where it must come out INERT.
    #[test]
    fn the_want_cap_is_what_the_cache_can_actually_hold() {
        // The owner's session: 3908 MB of detail budget, a 3:2 frame at the 8192 decode cap
        // (≈179 MB) → ~22 frames of budget, −1 for est drift = 21, held under the 19-frame count
        // cap → 19. The single-view zoomed want list is exactly 19 entries (c + 16 ahead + 2
        // behind), so the cap does not move it by one id. That inertness is the claim.
        let budget = 3908u64 * 1024 * 1024;
        let est_frame = 8192u64 * (8192 * 2 / 3) * 4;
        assert_eq!(budget / est_frame, 22, "the budget's honest frame count");
        assert_eq!(detail_wanted_cap(budget, est_frame, 19, false), 19);

        // COMPARE ON THE SAME BOX, post-S1: the window is (3, 1), so wanted = c + a + b + (b+1) +
        // 3 + 1 = 8 entries — far inside the same 19. The cap is inert there too; what fixed the
        // churn is the window, and this is the belt.
        assert_eq!(detail_wanted_cap(budget, est_frame, 19, true), 19);

        // A FLOOR-BUDGET / POST-OOM BOX, which is where it binds even without idle-deepen: 8 frames
        // of budget cap the list at 7, so a compare want list of 8 sheds its least-valuable entry
        // instead of decoding it straight into an eviction that re-asks it next tick.
        assert_eq!(detail_wanted_cap(8 * est_frame, est_frame, 19, true), 7);

        // THE COUNT CAP STILL BINDS FROM THE OTHER SIDE — a huge budget cannot ask for more frames
        // than the cache will keep.
        assert_eq!(detail_wanted_cap(64 * est_frame, est_frame, 19, false), 19);

        // THE ON-SCREEN FLOOR. A budget that holds one frame (or none, or an est_frame of 0 — the
        // pre-cache state divides by `max(1)`) still names the screen: one id in single view, three
        // in compare, because holding back a half is a blank panel the user is looking at.
        assert_eq!(detail_wanted_cap(est_frame, est_frame, 19, false), 1);
        assert_eq!(detail_wanted_cap(est_frame, est_frame, 19, true), 3);
        assert_eq!(detail_wanted_cap(0, 0, 19, true), 3, "a zero budget cannot blank the screen");
    }
}

/// v0.8.183 — the convergence wave's pure rows. Each one is a closed loop's missing term, asserted
/// at the numbers the audit's finders and skeptics actually derived.
#[cfg(test)]
mod convergence_wave_tests {
    use super::*;

    /// **W1 — THE FAST WINDOW NEVER ASKS FOR MORE FRAMES THAN THE CACHE HOLDS.**
    ///
    /// RED-FIRST — RUN. Against the shipped `saturating_sub(8).max(12)` the iGPU row reads
    /// `an integrated GPU at 4K wants 13 frames from a cache that holds 5`.
    #[test]
    #[expect(clippy::int_plus_one, reason = "the bound is written as the test means it; integer comparisons are not rewritten in this step")]
    fn the_fast_window_is_capacity_honest() {
        // THE ROW THE SKEPTICS SHARPENED: `budgets_for_vram` floors an integrated GPU at
        // fast ≈ 266 MB (a flat ≥1 GB reserve against a ~1–2 GB report), and a 4K panel's
        // supersampled 3:2 frame is 4096×2731×4 ≈ 44.7 MB. Five frames of cache, at boot, with no
        // error state anywhere.
        let frame = 4096u64 * 2731 * 4;
        let byte_cap = (266_000_000u64 / frame) as usize;
        assert_eq!(byte_cap, 5, "the iGPU's honest frame count");
        let (pa, pb) = fast_window_split(byte_cap, 150, 0.75, 22);
        assert!(
            pa + pb + 1 <= byte_cap,
            "an integrated GPU at 4K wants {} frames from a cache that holds {byte_cap}",
            pa + pb + 1
        );

        // THE POST-OOM ROW: one automatic halving on a 6 GB card (976 → 488 MB) is 10 frames, and
        // the shipped window asked for 13 — the self-amplifying arm, since the churn IS the texture
        // firehose that feeds the next OOM.
        let halved = (488_000_000u64 / frame) as usize;
        let (pa, pb) = fast_window_split(halved, 150, 0.75, 22);
        assert!(pa + pb + 1 <= halved, "a halved budget is still a budget");

        // NO PANIC ANYWHERE ALONG THE LADDER, and the window is never empty: the displayed shot is
        // always in it. (`Ord::clamp` panics when lo > hi, which is every `cap < 6`.)
        for byte_cap in 0..=200usize {
            let (pa, pb) = fast_window_split(byte_cap, 150, 0.75, 22);
            assert!(
                pa + pb + 1 <= byte_cap.max(1),
                "byte_cap {byte_cap} → window {}",
                pa + pb + 1
            );
        }
        // …at every split the momentum governor can hand it, including the degenerate ends.
        for split in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            for byte_cap in 0..=40usize {
                let (pa, pb) = fast_window_split(byte_cap, 150, split, 22);
                assert!(pa + pb + 1 <= byte_cap.max(1), "split {split} byte_cap {byte_cap}");
            }
        }

        // INERT WHERE THE APP WAS HEALTHY — the owner's own box: 976 MB / 44.7 MB = 21 frames, so
        // the eight-frame slack binds and the capacity floor never does. These are the SHIPPED
        // numbers, byte for byte.
        let owner = (976_000_000u64 / frame) as usize;
        assert_eq!(owner, 21);
        assert_eq!(fast_window_split(owner, 150, 0.75, 22), (10, 3), "13 = 21 − 8, split 3:1");
        // …and a big card is still bounded by FAST_CACHE_MAX − 8, not by the new floor.
        assert_eq!(fast_window_split(1_000, 150, 0.75, 200), (107, 35));
    }

    /// **W2 — A PACED LANDING IS NOT A MEASUREMENT OF THE LANE.**
    ///
    /// RED-FIRST — RUN. Against the shipped `!from_ram` rule the paced row reads
    /// `a landing the publish gate withheld measures the GATE, not the decoder`.
    #[test]
    fn a_paced_landing_is_not_production_evidence() {
        assert!(
            landing_is_production_evidence(false, false),
            "a decoded frame that beat the pacer is exactly what the estimator is for"
        );
        assert!(
            !landing_is_production_evidence(false, true),
            "a landing the publish gate withheld measures the GATE, not the decoder"
        );
        assert!(!landing_is_production_evidence(true, false), "v0.8.172 G11: a RAM serve paid no decode");
        assert!(!landing_is_production_evidence(true, true), "…and neither reason is weakened by the other");

        // AND THE CONSEQUENCE, END TO END. A 145 ms lane (≈6.9 fps) browsing under `Pace`: the
        // publish is stretched to the pacer's 250 ms and the blocked advance marks the sample
        // `held`, which is the ONE class allowed to LOWER the cap — and v0.8.127's seed guard
        // cannot see it, because a pace-delayed window is `held` by construction. Folding it seeds
        // the whole folder at the pacer's own period.
        let paced = DetailPaceSample::Produced { secs: 0.29, held: true };
        let seeded = detail_fps_fold(0.0, paced).expect("the shipped fold takes it at full weight");
        assert!(seeded < 4.0, "…which is what the folder's cap would have become: {seeded:.2} fps");
        // With the landing excluded, `last_land` keeps the previous decoded landing (G11/H12's own
        // semantics), the next step reads `BankAhead`, and the cap probes UP instead.
        let banked = detail_fps_fold(6.9, DetailPaceSample::BankAhead).expect("a bank probes up");
        assert!(banked > 6.9, "the true reading of a browse the bank is ahead of");
    }

    /// **W3a — EVERY OOM LAP LOWERS A NUMBER THAT BOUNDS A SINGLE FRAME.**
    ///
    /// RED-FIRST — RUN. Against the shipped gate (which ends `&& app.get_roi_hi_res()`) the
    /// Hi-Res-OFF row reads `the lap that OOM'd must lower the bound that OOM'd`.
    #[test]
    fn an_oom_lap_always_has_a_size_rung() {
        let base = 4096u32; // roi_base = screen_long().clamp(2560, 4096)

        // ADAPTIVE HI-RES ON — the shipped ladder, unchanged. First OOM on a high-tier card spends
        // super-sampling; the second drops the 8K base.
        assert_eq!(oom_frame_cap_rung(true, true, 8192, 8192, base), None, "super-sampling was this lap's rung");
        assert_eq!(oom_frame_cap_rung(true, false, 8192, 8192, base), Some(base), "…and the next lap drops the cap");
        assert_eq!(oom_frame_cap_rung(true, false, base, base, base), None, "already at the base — no rung left");

        // ADAPTIVE HI-RES OFF — the arm that was missing. `detail_dim_atomic` is then the user's
        // manual Resolution limit, default 16384: a 715 MB frame (1.43 GB with the CM pass's second
        // texture) that no cache budget can make fit.
        assert_eq!(
            oom_frame_cap_rung(false, false, base, 16384, base),
            Some(base),
            "the lap that OOM'd must lower the bound that OOM'd"
        );
        assert_eq!(
            oom_frame_cap_rung(false, false, base, base, base),
            None,
            "…and it stops at the base like the other arm, rather than ratcheting forever"
        );
    }

    /// **W3b — A RESTORE THAT RE-OOMs IS NOT RE-ATTEMPTED ON THE NEXT LAP.**
    ///
    /// RED-FIRST — RUN. Against the shipped controller (one target, no memory) the second lap reads
    /// `the level that just OOM'd must not be re-probed on the same 60 s band`.
    #[test]
    fn the_vram_restore_remembers_the_level_that_oomd() {
        const BASE: u64 = 60; // VRAM_RECOVERY_COOLDOWN_S
        let mut m = VramRestoreMemory::default();
        assert_eq!(m.band_secs(BASE), BASE, "a session that has never restored waits the shipped band");

        // An OOM with no restore behind it blames nothing — this is the ordinary first OOM, and the
        // controller must stay byte-identical for it.
        m.note_oom(None, BASE);
        assert_eq!(m.strikes(), 0);
        assert_eq!(m.band_secs(BASE), BASE);

        // A restore, then an OOM inside its own band: the restore is what put the card back over the
        // line, so the next probe of that same level waits longer.
        m.note_oom(Some(Duration::from_secs(12)), BASE);
        assert_eq!(m.strikes(), 1);
        assert!(
            m.band_secs(BASE) > BASE,
            "the level that just OOM'd must not be re-probed on the same 60 s band"
        );
        // …and it keeps lengthening while the card keeps refusing, up to a cap (a delay, not a ban).
        let mut prev = m.band_secs(BASE);
        for _ in 0..8 {
            m.note_oom(Some(Duration::from_secs(1)), BASE);
            let now = m.band_secs(BASE);
            assert!(now >= prev, "the band never shortens under repeated failure");
            prev = now;
        }
        assert!(prev <= BASE * 16, "…and it is capped: {prev} s");

        // AN OOM WELL OUTSIDE THE BAND IS ORDINARY PRESSURE, NOT A FAILED RESTORE.
        let mut fresh = VramRestoreMemory::default();
        fresh.note_oom(Some(Duration::from_secs(BASE * 5)), BASE);
        assert_eq!(fresh.strikes(), 0, "a restore that held for five bands is not to blame");
    }

    /// **W6 — A SHORT PAYLOAD DECLINES, AND A PANICKED UPLOAD LATCHES.**
    ///
    /// RED-FIRST — RUN. Against the heavy tiers' shipped shape (no check at all, and a `Failed` arm
    /// that inserts into no failure set) both rows redden.
    #[test]
    fn a_panicked_upload_is_asked_once_not_forever() {
        // The thumb drain's check, now spelled once for all three tiers.
        assert!(payload_fits_dims(8 * 4, 4, 2), "an exact payload uploads");
        assert!(!payload_fits_dims(8 * 4 - 1, 4, 2), "a short payload would slice-panic on the upload thread");
        assert!(!payload_fits_dims(0, 0, 2), "…and a zero-dim marker is not a frame");
        assert!(!payload_fits_dims(0, 4, 0));

        // The recovery on the other side: a panic is a property of the FRAME, so it latches.
        assert_eq!(
            upload_failed_latches(true, None, Some(9)),
            (None, Some(9)),
            "a panicking full-res frame is asked once — the v0.8.157 §2 storm, one hop downstream"
        );
        assert_eq!(upload_failed_latches(true, Some(4), None), (Some(4), None));
        // …and the two ordinary declines stay re-requestable: each carries its own memo and steers
        // the retry onto the RGBA path, which is a different frame, not the same one again.
        assert_eq!(upload_failed_latches(false, Some(4), Some(9)), (None, None));
    }

    /// **W9 — THE THUMB CAP GOVERNS THE POPULATION IT CAN ACTUALLY EVICT.**
    ///
    /// RED-FIRST — RUN. Against the shipped arithmetic the 5K row reads
    /// `every unpinned tile is evicted on any tick a thumb landed`.
    #[test]
    fn thumb_pins_are_accounted_against_the_cap() {
        const CAP: usize = 400; // THUMB_CACHE_MAX

        // THE ≥5K ROW (skeptic B's algebra, not a table of display sizes): the grid dock at its
        // ⅓-width cap is 13 columns × ~37 live rows ≈ 481 pins, so `keep = 400 − |pinned ∩ cached|`
        // saturates to zero and the strip's own tiles go on every landing — while `thumb_gen`, bumped
        // by that same landing, re-lists them immediately.
        assert!(
            thumb_keep_unpinned(485, 455, CAP) > 0,
            "every unpinned tile is evicted on any tick a thumb landed"
        );
        // The cap still binds on the population it governs.
        assert_eq!(thumb_keep_unpinned(1_000, 455, CAP), CAP, "the unpinned set is held at the cap");
        assert_eq!(thumb_keep_unpinned(485, 455, CAP), 30, "…and under it, nothing is evicted at all");

        // THE 4K ROW, which skeptic B's algebra REFUTES as a trigger (243 pins ⇒ keep = 157, healthy)
        // — and which this rule deliberately changes anyway: the ceiling becomes cap + |pinned|,
        // because a pinned tile the user is not looking at must not evict an unpinned one they are.
        assert_eq!(thumb_keep_unpinned(543, 243, CAP), 300, "the whole unpinned population survives");

        // NO PINS AT ALL is the pre-v0.8.42 path and must be untouched: evict down to the cap.
        assert_eq!(thumb_keep_unpinned(500, 0, CAP), CAP);
    }

    /// **W8 — THE TWO TIERS DO NOT OVERWRITE EACH OTHER'S BASE ORIENTATION.**
    ///
    /// The ordinary RAW+JPG shooter's folder: the exported JPG carries orientation 1 (the exporter
    /// already rotated the pixels) beside a RAW whose metadata says a quarter turn. Both statements
    /// are true — of DIFFERENT FILES — and the app decodes both.
    ///
    /// RED-FIRST — RUN. Against the shipped single map (`note_base` = plain insert, last writer
    /// wins) the first row reads `the fast tier's own frame must not read stale because the full-res
    /// tier landed`, because the detail drain's RAW base overwrote the fast drain's JPG base and the
    /// fast tier measures its frames against that same map.
    #[test]
    fn the_two_tiers_do_not_overwrite_each_others_base() {
        let r = RotState::new(true); // auto-orient ON (the default), no manual deltas
        r.set_raw_mode(true);
        r.note_base_from(7, 0, false); // thumb + fast drains: ALWAYS the finished image
        r.note_base_from(7, 1, true); // the detail drain, in RAW mode: the RAW's own tag

        // (i) NO CROSS-TIER RE-DECODE PING-PONG. The fast tier's landing guard, its want filter and
        // the stage's stale-entry filter all ask this — and the answer must still be the base its
        // own payload was baked from, or every cached fast frame for the shot re-decodes.
        assert_eq!(
            r.effective_from(7, false),
            0,
            "the fast tier's own frame must not read stale because the full-res tier landed"
        );
        // (ii) …AND THE STAGE SHOWS THE MODE'S OWN SOURCE. In RAW mode the full-res frame IS the
        // RAW, so the display base is the RAW's — which is also what makes the H3 note true again:
        // nothing else writes this slot, so a cached full-res entry stays live-turns.
        assert_eq!(r.effective(7), 1, "RAW mode shows the RAW's orientation");
        assert_eq!(r.effective_from(7, true), 1, "…and the detail tier measures against its own");

        // JPG MODE: both tiers decode the finished image, so both slots agree and the stage shows it.
        r.set_raw_mode(false);
        assert_eq!(r.effective(7), 0, "JPG mode shows the finished image's orientation");
        assert_eq!(r.effective_from(7, false), 0);

        // A RAW-ONLY SHOT has one source: the fast tier lifts the embedded preview, which inherits
        // the RAW's tag, so the fallback must answer rather than reading 0 and dropping the frame.
        r.set_raw_mode(true);
        r.note_base_from(11, 3, false);
        assert_eq!(r.effective(11), 3, "one source, one answer, whatever the mode");
        assert_eq!(r.effective_from(11, true), 3);

        // AND THE MANUAL DELTA STILL COMPOSES ON TOP OF WHICHEVER BASE IS IN FORCE — `compose` is
        // untouched by this round; only which base it is handed changed.
        r.set_delta("seven.cr3", 7, 1);
        assert_eq!(r.effective(7), 2, "RAW base 1 + manual 1");
        assert_eq!(r.effective_from(7, false), 1, "…and the finished base composes the same delta");
    }

    /// **W4 — AN UNWIND THROUGH THE BENCH STAGE LEAVES NO INJECTOR RUNNING.**
    ///
    /// The shipped stop is `stop.store(true)` + `injector.join()` written as plain statements AFTER
    /// `std::thread::scope(…)` — and `thread::scope` re-panics after joining, so an unwind skips both
    /// and a thread that stages ~179 MB onto the PRODUCTION upload queue every 100 ms runs for the
    /// life of the process. The reachable unwind is the stage's own un-guarded `fast_frame_rgba` over
    /// the user's open folder.
    ///
    /// RED-FIRST — RUN. Without the `Drop` impl (i.e. with the explicit stop the shipped code has)
    /// the row reads `an unwind must stop the injector, not orphan it onto the production queue`.
    #[test]
    fn a_panicking_bench_stage_leaves_no_injector() {
        let ticks = Arc::new(AtomicUsize::new(0));
        let before = bench_injectors_live();
        let t = ticks.clone();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _lease = BenchInjector::spawn(move |stop| {
                while !stop.load(Ordering::Relaxed) {
                    t.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            std::thread::sleep(Duration::from_millis(5)); // the stage runs…
            panic!("a third-party codec panicked on the user's own folder");
        }));
        assert!(unwound.is_err(), "the outer catch_unwind sees it, and the app carries on");
        assert_eq!(
            bench_injectors_live(),
            before,
            "an unwind must stop the injector, not orphan it onto the production queue"
        );
        // …and STOPPED means joined, not merely flagged: the count is decremented after the join,
        // so a thread still ticking here would have kept the lease alive above.
        let seen = ticks.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(25));
        assert_eq!(ticks.load(Ordering::Relaxed), seen, "the injector thread is joined and gone");
    }
}

#[cfg(test)]
mod posture_tests {
    use super::*;

    /// THE INEQUALITY THE WHOLE AUDIT RESTS ON. If the hysteresis ever drops below the longest
    /// tick-counted cadence, an event-triggered settings/selection write can be handed to the idle
    /// clock and stretch by the rate ratio — silently, with nothing user-visible to notice it by.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn hysteresis_outlasts_every_tick_counted_cadence() {
        assert!(
            TICK_HYSTERESIS_MS > TICK_LONGEST_COUNTED_CADENCE_MS,
            "hysteresis {TICK_HYSTERESIS_MS} ms must outlast the 60-tick settings cadence \
             ({TICK_LONGEST_COUNTED_CADENCE_MS} ms at full rate)"
        );
        // …and past the longest elapsed-time gate hung off `last_motion` (IDLE_DEEPEN_MS).
        assert!(TICK_HYSTERESIS_MS > crate::IDLE_DEEPEN_MS);
    }

    /// The from-above bound on the idle period: strictly under the app's smallest settle window, so
    /// no gate-class window can be stepped over entirely.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn idle_period_fits_under_the_smallest_settle_window() {
        assert!(TICK_IDLE_MS < crate::SETTLE_MS, "an idle period must sample every SETTLE window");
        assert!(TICK_IDLE_MS > TICK_FULL_MS, "…and be a real saving over the full rate");
        assert_eq!(1000 % TICK_IDLE_MS, 0, "8 idle ticks = 1 s (the housekeeping cadence)");
    }

    #[test]
    fn posture_rule() {
        assert!(tick_wants_full(true, 60_000), "anything live ⇒ FULL, however long since input");
        assert!(tick_wants_full(false, 0), "a fresh event ⇒ FULL even with nothing live");
        assert!(tick_wants_full(false, TICK_HYSTERESIS_MS - 1), "…for the whole hysteresis window");
        assert!(!tick_wants_full(false, TICK_HYSTERESIS_MS), "quiet AND past the window ⇒ IDLE");
    }

    #[test]
    fn glide_detection_is_movement_not_distance() {
        assert!(film_glided(3.0, 3.4), "the step moved the strip ⇒ animating");
        assert!(film_glided(9.4, 9.0), "…in either direction");
        assert!(!film_glided(3.5, 3.5), "parked ⇒ still");
        // THE REGRESSION THIS SHAPE EXISTS FOR: on shot #0 the step CLAMPS the strip to ~3.5 cells
        // (half a viewport in from the end), so it rests a long way from `c` and never moves again.
        // A distance-to-`c` test answers "animating" forever and the tick can never idle; a
        // movement test answers "still", which is what the pixels are doing.
        assert!(!film_glided(3.5, 3.5), "clamped far from c=0 but not moving ⇒ still");
        assert!(!film_glided(3.5, 3.5004), "sub-epsilon float noise ⇒ still");
    }

    #[test]
    fn only_redraw_requested_is_not_activity() {
        assert!(!winit_event_is_activity(true), "a redraw is the platform, not the user");
        assert!(winit_event_is_activity(false));
    }

    /// v0.9.66 (the round-7 sync) — THE DECISION IS THE SAME ON BOTH LINES, AND THAT IS THE CLAIM.
    ///
    /// The governor landed on the trunk at v0.8.142 and its whole reason for existing was macOS:
    /// "on the Mac it is the whole 20× folder-open anomaly, because there every wake is also a
    /// redraw". It has never run there, for a reason with no mechanism in it — the mac branch's
    /// merge base is v0.8.141, ONE commit earlier, so v0.9.65 simply did not contain it. The M4 Pro
    /// tester's logs carry zero `tick:` lines because there is no governor in that binary to log
    /// one, not because a term is gated off or an input is missing.
    ///
    /// So the row that matters is a NEGATIVE one: neither pure fn reads `cfg!(target_os)`, and the
    /// literals below are asserted UNCONDITIONALLY rather than per-arm — the opposite of the
    /// v0.9.65 platform-string discipline, and deliberately so. Those six tests pinned a table that
    /// is SUPPOSED to differ per platform; this pins two functions that must not. If a future round
    /// gives either of them a mac arm, this test reddens on the runner that arm was written for.
    #[test]
    fn the_posture_decision_has_no_platform_arm() {
        // The rate constants are one set, not two.
        assert_eq!(TICK_FULL_MS, 16);
        assert_eq!(TICK_IDLE_MS, 125);
        assert_eq!(TICK_HYSTERESIS_MS, 2000);
        // The decision, at the four corners, stated as literals rather than by re-deriving the rule.
        assert!(tick_wants_full(true, 60_000));
        assert!(tick_wants_full(false, 1_999));
        assert!(!tick_wants_full(false, 2_000));
        assert!(!tick_wants_full(false, u64::MAX));
        // …and the deny-list, which is where a mac arm would be most tempting and most fatal: on
        // macOS a redraw accompanies essentially every event-loop wake, so admitting one there
        // would pin the tick at FULL forever on the ONE platform this round exists for.
        assert!(!winit_event_is_activity(true));
        assert!(winit_event_is_activity(false));
    }

    /// v0.9.66 — THE IDLE PERIOD MUST STILL SAMPLE EVERY macOS-ONLY POLL WINDOW.
    ///
    /// [`idle_period_fits_under_the_smallest_settle_window`] proves the from-above bound against
    /// the SHARED windows the trunk measured. This branch adds windows the trunk has never had, and
    /// they are the ones the merge puts on the idle clock for the first time: the NSWindow
    /// fullscreen poll ([`FS_POLL_MS`], 250 ms — the 4 Hz sampler that notices a green-button
    /// fullscreen the app did not initiate) and the elastic pool governor's 1 s sample
    /// (`MacPoolGov::step`). Both are WALL-CLOCK gated, so the idle rate delays them by at most one
    /// idle period rather than stretching them by the rate ratio — but that argument only holds
    /// while the idle period stays strictly under the shorter of the two.
    ///
    /// FALSIFIER: raise `TICK_IDLE_MS` to 250 (the value the trunk's own derivation rejected for a
    /// different reason) and the fullscreen row reddens — an idle tick could then step over a whole
    /// poll window and the mac's fullscreen posture would notice a green-button transition a beat
    /// late. Neither cadence is tick-counted, which is what makes "delayed" the right word and is
    /// checked by inspection at both call sites (`fs_poll_due(since_ms, …)`, `now.duration_since`).
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn the_idle_period_fits_under_the_mac_only_poll_windows() {
        assert!(
            TICK_IDLE_MS < FS_POLL_MS,
            "an idle tick must land inside every {FS_POLL_MS} ms fullscreen poll window"
        );
        assert!(TICK_IDLE_MS < 1000, "…and inside the elastic pool governor's 1 s sample");
    }
}

#[cfg(test)]
mod fast_panic_latch_tests {
    use super::latch_fast_panic;
    use std::collections::HashSet;

    #[test]
    fn a_panic_latches_once_per_shot_and_never_across_a_folder_swap() {
        let mut failed: HashSet<(u64, usize)> = HashSet::new();
        // (1) A live-folder panic latches and reports.
        assert!(latch_fast_panic(&mut failed, 7, 7, 42), "the first panic on #42 latches");
        assert!(failed.contains(&(7, 42)));
        // (2) …and the SAME shot panicking again is recovered-but-quiet: one line, not 487.
        assert!(!latch_fast_panic(&mut failed, 7, 7, 42), "a repeat must not re-announce");
        assert_eq!(failed.len(), 1, "…and must not grow the set either");
        // (3) THE GEN GUARD: a straggler from the folder we have left touches nothing. Its index
        //     may well be live in the NEW folder and belongs to a different photograph entirely.
        assert!(!latch_fast_panic(&mut failed, 8, 7, 99), "a dead folder's panic latches nothing");
        assert!(!failed.contains(&(7, 99)) && !failed.contains(&(8, 99)), "…and writes nothing: {failed:?}");
        // (4) The same index in the LIVE generation still latches — the guard is about provenance,
        //     not about the index.
        assert!(latch_fast_panic(&mut failed, 8, 8, 99));
    }
}

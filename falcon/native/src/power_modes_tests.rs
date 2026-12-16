//! Tests of `power_modes.rs`, mounted from it as `tests`: the efficiency limits and the modes.
use super::*;

#[cfg(test)]
mod efficiency_wave2_tests {
    use super::*;

    /// The dev box's own pool width, so the numbers in these rows are the numbers the boot-verify
    /// prints. `efficiency_worker_share(18)` = 8.
    const W: usize = 18;

    /// The two rows below both write the process-wide `FAST_LATENCY` store; `cargo test` runs them
    /// on different threads, so they take this in turn (the `log_append_capped` LOCK_ pattern).
    fn latency_rows_lock() -> std::sync::MutexGuard<'static, ()> {
        static LATENCY_ROWS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LATENCY_ROWS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Round 2a: these rows were Efficiency mode's and are Power saver's now, which keeps all of
    /// Efficiency's arithmetic with a 12/s limit in place of its 20.
    fn lim(median_ms: Option<f32>, user_fps: f32) -> EfficiencyLimits {
        mode_limits(MODE_POWER_SAVER, CustomLimits::BALANCED_COPY, median_ms, W, user_fps, None, None, None)
    }

    /// Power saver with every other input spelled out (the seed, the dev lever).
    fn ps(median_ms: Option<f32>, seed: Option<EfficiencySeed>, sim: Option<f32>) -> EfficiencyLimits {
        mode_limits(MODE_POWER_SAVER, CustomLimits::BALANCED_COPY, median_ms, W, 30.0, seed, sim, None)
    }

    /// §A — **LITTLE'S LAW, AND THE FIXED 4 IS GONE IN BOTH DIRECTIONS.**
    ///
    /// The field defect was a CONSTANT: 4 speculative decodes in flight against a 20 fps clock on a
    /// box paying ~500 ms a frame, i.e. `dec=3–7/s` under a clock promising 20. The fix is that the
    /// concurrency is `ceil(R·L)` — which goes DOWN on a fast box (2, below the shipped 4: a real
    /// cut) and UP on a slow one (7), from one expression.
    ///
    /// RED-FIRST — RUN. With `efficiency_worker_share` returning `workers - 1` (§1A's literal
    /// wording) the slow row reads `the laptop's own latency must lift the cap off its fixed 4:
    /// left: 10 / right: 7` and the ceiling row below reads `left: 20.0 / right: 12.8` — the ceiling
    /// term stops binding at all on the machine the wave exists for.
    ///
    /// FALSIFIER (L28): drop the `[2, n_max]` clamp and the fast-box row reddens with a concurrency
    /// of 1, which cannot overlap with the displayed shot's own decode at all.
    #[test]
    fn the_little_law_concurrency_follows_the_measured_latency() {
        assert_eq!(efficiency_worker_share(18), 8, "half the pool once the exempt slot is off it");
        assert_eq!(efficiency_worker_share(4), 2, "a small pool floors at the minimum");
        assert_eq!(efficiency_worker_share(1), 2, "…and cannot underflow");
        assert_eq!(efficiency_worker_share(64), 31, "a huge box scales");

        // THE OWNER'S LAPTOP: ~500 ms a frame, the browse setting at 30 (Power saver's 12/s limit
        // binds: N = ceil(12 × 0.5)).
        let slow = lim(Some(500.0), 30.0);
        assert_eq!(
            slow.concurrency, 6,
            "the laptop's own latency must lift the cap off its fixed 4: {slow:?}"
        );
        assert!(
            slow.concurrency > costly_prefetch_cap(W),
            "…which is the whole field fix — production has to be able to feed the clock"
        );
        // A FAST BOX: the same expression, the other direction.
        let fast = lim(Some(10.0), 30.0);
        assert_eq!(fast.concurrency, EFFICIENCY_CONCURRENCY_MIN, "N is tiny here: {fast:?}");
        assert!(
            fast.concurrency < costly_prefetch_cap(W),
            "on a fast box the posture spends LESS than the shipped cap, which is a real cut"
        );
        // The clamp holds at both ends whatever the latency is.
        for ms in [1.0, 40.0, 250.0, 900.0, 5_000.0, 60_000.0] {
            let l = lim(Some(ms), 30.0);
            assert!(
                (EFFICIENCY_CONCURRENCY_MIN..=efficiency_worker_share(W)).contains(&l.concurrency),
                "{ms} ms → {l:?}"
            );
        }
        // PERFORMANCE is inert by construction — not "engaged with big numbers".
        let off = mode_limits(MODE_PERFORMANCE, CustomLimits::BALANCED_COPY, Some(500.0), W, 30.0, None, None, None);
        assert!(!off.engaged);
        assert_eq!(off, EfficiencyLimits::RELEASED);
    }

    /// §A — **THE CLOCK MAY NEVER OUTRUN PRODUCTION**, and it may never speed a user up either.
    ///
    /// RED-FIRST — RUN. With `.max(EFFICIENCY_CEILING_FLOOR_FPS)` deleted the 3 s row reads
    /// `a browse nobody can use is not the answer: left: 2.1333333 / right: 5.0`; with the
    /// `user_fps` term deleted from the `min` the slow-user row reads `left: 12.8 / right: 5.0`.
    #[test]
    fn the_efficiency_ceiling_never_lets_the_clock_outrun_production() {
        // A slow box: 640 ms a frame over 8 slots at 0.8 headroom = 10 fps, under Power saver's 12.
        let slow = lim(Some(640.0), 30.0);
        assert!((slow.ceiling_fps - 10.0).abs() < 1e-4, "{slow:?}");
        assert!(!slow.floored);
        assert_eq!(slow.bound, LimitBound::Measured, "production, not the mode, set it: {slow:?}");
        assert!(
            slow.ceiling_fps < POWER_SAVER_FPS_MAX,
            "the 12 fps limit is not the binding term on this machine — production is"
        );
        // A fast box is held by the mode's own limit.
        let quick = lim(Some(10.0), 30.0);
        assert!((quick.ceiling_fps - POWER_SAVER_FPS_MAX).abs() < 1e-4);
        assert_eq!(quick.bound, LimitBound::ModeMax);
        // A USER BELOW THE CEILING IS UNTOUCHED — the posture only ever takes rate away.
        let user_slow = lim(Some(10.0), 5.0);
        assert!((user_slow.ceiling_fps - 5.0).abs() < 1e-4, "{user_slow:?}");
        assert_eq!(efficiency_scrub_cap(5.0, user_slow), 5.0);
        // THE FLOOR: a 3 s decode would ask for 2.1 fps. Below 5 the arm stops taking rate away and
        // the value says so, so the log can name it.
        let crawl = lim(Some(3_000.0), 30.0);
        assert!((crawl.ceiling_fps - EFFICIENCY_CEILING_FLOOR_FPS).abs() < 1e-4, "{crawl:?}");
        assert!(crawl.floored, "…and the value carries WHY, or the log cannot say it");
        assert!(!lim(Some(500.0), 30.0).floored);
        // Whatever the inputs, this can only take rate away.
        for ms in [1.0, 10.0, 120.0, 500.0, 3_000.0] {
            for fps in [1.0f32, 4.0, 12.0, 20.0, 30.0, 120.0] {
                let l = lim(Some(ms), fps);
                assert!(l.ceiling_fps <= fps + 1e-4, "{ms} ms @ {fps} fps → {l:?}");
                assert!(l.ceiling_fps <= POWER_SAVER_FPS_MAX + 1e-4, "{l:?}");
                assert!(l.ceiling_fps >= 1.0, "{l:?}");
            }
        }
    }

    /// §A — **THE RUNWAY IS SECONDS OF BROWSING, NOT A FRAME COUNT** — and it is clamped by the
    /// shipped window at the top and by a floor at the bottom.
    ///
    /// FALSIFIER (L28): clamp `ahead` to `COSTLY_PREFETCH_AHEAD` instead of `crate::PREFETCH_AHEAD`
    /// and the fast-box row reddens — the depth would be capped at the v0.8.195 constant the wave
    /// exists to replace.
    #[test]
    fn the_efficiency_depth_is_seconds_of_browsing_not_a_frame_count() {
        let slow = lim(Some(640.0), 30.0); // ceiling 10
        assert_eq!(slow.ahead, 10, "1 s of browsing at 10 fps: {slow:?}");
        assert_eq!(slow.behind, 3, "…and 0.25 s the other way: {slow:?}");
        let fast = lim(Some(10.0), 30.0); // ceiling 12, Power saver's limit
        assert_eq!(fast.ahead, EFFICIENCY_AHEAD_MAX, "clamped by the mode's own cap: {fast:?}");
        assert_eq!(fast.behind, 3, "{fast:?}");
        let crawl = lim(Some(3_000.0), 30.0); // ceiling 5 (floored)
        assert_eq!(crawl.ahead, 5, "{crawl:?}");
        assert_eq!(crawl.behind, 2, "{crawl:?}");
        for ms in [1.0, 500.0, 3_000.0, 60_000.0] {
            let l = lim(Some(ms), 1.0);
            assert!(l.ahead >= EFFICIENCY_AHEAD_MIN && l.ahead <= EFFICIENCY_AHEAD_MAX, "{l:?}");
            assert!(l.behind >= EFFICIENCY_BEHIND_MIN && l.behind <= EFFICIENCY_BEHIND_MAX, "{l:?}");
        }
        // v0.8.196 fix tail (skeptic A, O1 — RULED): **ENGAGED DEPTH IS ALWAYS LESS THAN MAINS.**
        // The round clamped at the shipped minimum window (22 + 8), so on any box whose ceiling
        // reached 20 the posture banked 30 speculative frames where v0.8.195 banked 11 and the depth
        // cut was very nearly gone. There is now no input at which it is not a cut.
        for ms in [1.0, 10.0, 120.0, 500.0, 3_000.0, 60_000.0] {
            for fps in [1.0f32, 5.0, 12.0, 20.0, 30.0, 120.0] {
                let l = lim(Some(ms), fps);
                assert!(
                    l.ahead < crate::PREFETCH_AHEAD && l.behind < crate::PREFETCH_BEHIND,
                    "{ms} ms @ {fps} fps must speculate LESS than the mains window: {l:?}"
                );
            }
        }
        let bare = ps(None, None, None);
        assert!(bare.ahead < crate::PREFETCH_AHEAD, "…the Default arm too: {bare:?}");
    }

    /// §A — **THE RUNWAY IN FORCE, AND THE ONE THING IT MAY NEVER DO.**
    #[test]
    fn the_efficiency_runway_follows_the_rate_but_never_widens_a_costly_folder() {
        let full = (78, 26);
        let l = lim(Some(500.0), 30.0); // ahead 12, behind 3
        assert_eq!(
            efficiency_runway_window(l, full, 0.67, false),
            (12, 3),
            "a CHEAP window takes the posture's rate-derived depth"
        );
        // Browsing backward the lead is down, as in the kept window (round 2b review R2).
        assert_eq!(efficiency_runway_window(l, (26, 78), 0.3, false), (3, 12), "the lead follows the browse");
        assert_eq!(
            efficiency_runway_window(l, full, 0.67, true),
            costly_prefetch_window(full),
            "a window that genuinely carries a costly format keeps the runway it always had — the \
             posture may never widen a folder of 48 MP HEVC frames"
        );
        assert_eq!(
            efficiency_runway_window(EfficiencyLimits::RELEASED, full, 0.67, false),
            costly_prefetch_window(full),
            "released is byte-identical to v0.8.194"
        );
        // …and it can never exceed the live capacity clamp either (the one-way rule).
        let tight = (4, 1);
        assert_eq!(efficiency_runway_window(l, tight, 0.67, false), (4, 1), "never WIDER than the window");
    }

    /// §A — **THE EWMA SEEDS ON ITS FIRST SAMPLE AND SMOOTHS AFTER.**
    #[test]
    fn the_latency_ewma_seeds_on_its_first_sample_and_smooths_after() {
        assert_eq!(latency_ewma_update(None, 480.0), 480.0, "no ramp from zero on the first sample");
        // One outlier moves the estimate by its own quarter, not by half.
        let after = latency_ewma_update(Some(480.0), 2_468.0);
        assert!((after - (0.25 * 2_468.0 + 0.75 * 480.0)).abs() < 1e-3, "{after}");
        assert!(after < 1_000.0, "a single pathological frame may not halve the browse ceiling");
        // Eight samples of a new steady rate get ~90 % of the way there.
        let mut v = latency_ewma_update(None, 30.0);
        for _ in 0..8 {
            v = latency_ewma_update(Some(v), 500.0);
        }
        assert!(v > 440.0 && v < 500.0, "converged within eight decodes: {v}");
        assert_eq!(latency_ewma_update(None, -5.0), 0.0, "a negative sample cannot exist, and clamps");
    }

    /// §B — **LIVE BEATS SEED BEATS DEFAULT, AND THE SENTENCE SAYS WHICH.**
    ///
    /// RED-FIRST — RUN. Reorder the match so the seed arm precedes the live one and this reads
    /// `the folder's own decodes outrank a bench taken on mains: left: Seed / right: Live`.
    #[test]
    fn the_benchmark_seed_never_out_ranks_a_live_median() {
        let seed = efficiency_seed(true, 40, 25, false, W).expect("a benched box has a seed");
        assert!((seed.latency_ms - 450.0).abs() < 1e-3, "18 workers at 40 fps ⇒ 450 ms: {seed:?}");
        assert!(!seed.quality_super, "…at the tier the quality setting selects");
        assert!(
            (efficiency_seed(true, 40, 25, true, W).unwrap().latency_ms - 720.0).abs() < 1e-3,
            "the SUPERSAMPLE tier is a different, slower number"
        );
        assert!(efficiency_seed(false, 40, 25, false, W).is_none(), "un-benched ⇒ no seed at all");
        assert!(efficiency_seed(true, 0, 0, false, W).is_none(), "…and neither is a zeroed record");

        // PRECEDENCE.
        let live = ps(Some(100.0), Some(seed), None);
        assert_eq!(
            live.source,
            LimitSource::Live,
            "the folder's own decodes outrank a bench taken on mains"
        );
        assert!((live.latency_ms.unwrap() - 100.0).abs() < 1e-3);
        let seeded = ps(None, Some(seed), None);
        assert_eq!(seeded.source, LimitSource::Seed);
        assert!((seeded.latency_ms.unwrap() - 450.0).abs() < 1e-3);
        let bare = ps(None, None, None);
        assert_eq!(bare.source, LimitSource::Default);
        assert_eq!(bare.latency_ms, None);
        assert!((bare.ceiling_fps - POWER_SAVER_FPS_MAX).abs() < 1e-4, "{bare:?}");
        assert_eq!(bare.concurrency, efficiency_worker_share(W), "Default N is the share: {bare:?}");
        assert_eq!((bare.ahead, bare.behind), (12, 3), "…and its depth follows its own ceiling");
        // v0.8.196 fix tail (skeptic A, O6 — RULED): **A SEED MAY LOWER THE CEILING AND MAY NEVER
        // RAISE IT ABOVE `Default`.** A bench taken on MAINS at 34+ fps on an 18-worker box implies
        // `L < 533 ms`, which puts `sustainable` over 12 and the ceiling at the full 20 — promised on
        // a battery the bench never saw. L31, quoted on `efficiency_seed` itself.
        let mains = efficiency_seed(true, 60, 60, false, W).unwrap();
        let from_mains = ps(None, Some(mains), None);
        assert!(
            from_mains.ceiling_fps <= POWER_SAVER_FPS_MAX + 1e-4,
            "a mains benchmark may never lift the battery ceiling above the Default: {from_mains:?}"
        );
        assert_eq!(from_mains.source, LimitSource::Seed);
        // …while LIVE data still may reach a mode's own limit: Balanced's is 20.
        let live_balanced = mode_limits(MODE_BALANCED, CustomLimits::BALANCED_COPY, Some(10.0), W, 30.0, None, None, None);
        assert!((live_balanced.ceiling_fps - BALANCED_FPS_MAX).abs() < 1e-4, "{live_balanced:?}");
        // A slow bench still lowers it, which is the half the rule keeps.
        let slow_bench = efficiency_seed(true, 12, 12, false, W).unwrap();
        assert!(
            ps(None, Some(slow_bench), None).ceiling_fps < POWER_SAVER_FPS_MAX,
            "a seed may still be MORE conservative than the default"
        );
        // THE SIM LEVER OUT-RANKS EVERYTHING, and is never called a measurement.
        let simmed = ps(Some(100.0), Some(seed), Some(500.0));
        assert_eq!(simmed.source, LimitSource::Sim);
        assert!((simmed.latency_ms.unwrap() - 500.0).abs() < 1e-3);
        assert_eq!(simmed.concurrency, lim(Some(500.0), 30.0).concurrency, "…and it really is used");
    }

    /// §A — **THE SUBSAMPLE BIAS, AND THE HAND-BACK.**
    #[test]
    fn the_posture_biases_the_fast_tier_to_subsample_and_hands_it_back_on_release() {
        assert!(!efficiency_quality_super(true, true), "engaged, a Supersample user gets Subsample");
        assert!(efficiency_quality_super(true, false), "released, his own setting comes straight back");
        assert!(!efficiency_quality_super(false, true), "a Subsample user sees no change at all");
        assert!(!efficiency_quality_super(false, false));
    }

    /// §C — **THE LEAF'S SENTENCE QUOTES THE LIVE CEILING AND ITS PROVENANCE.**
    #[test]
    fn the_leaf_tip_quotes_the_live_ceiling_and_its_provenance() {
        let tip = efficiency_leaf_tip;
        assert_eq!(tip(EfficiencyLimits::RELEASED, 30.0), "", "Turbo ⇒ no leaf, no tip");
        let balanced = mode_limits(MODE_BALANCED, CustomLimits::BALANCED_COPY, Some(640.0), W, 30.0, None, None, None);
        assert_eq!(tip(balanced, 30.0), "", "Balanced ⇒ no leaf either: the leaf is Eco's");
        let t = tip(lim(Some(640.0), 30.0), 30.0);
        assert!(t.contains("Eco"), "{t}");
        assert!(t.contains("10 fps"), "the LIVE ceiling: {t}");
        assert!(t.contains("keeping up with"), "…and why it is what it is: {t}");
        let simmed = tip(ps(None, None, Some(640.0)), 30.0);
        assert!(simmed.contains("SIMULATED"), "a dev lever is visible where it acts: {simmed}");
        let bare = tip(ps(None, None, None), 30.0);
        assert!(bare.contains("limits browsing to 12 fps"), "the mode's own limit, named: {bare}");
        // v0.8.196 fix tail (skeptic B, R5): ENGAGED but NOT BINDING — the badge explains itself and
        // claims no throttle, because the number the user is browsing at is his own.
        let his = tip(lim(Some(10.0), 5.0), 5.0);
        assert!(!his.is_empty(), "the badge is mounted, so it must say something: {his}");
        assert!(!his.contains("limiting"), "…but not that it is limiting anything: {his}");
        assert!(his.contains("unchanged"), "{his}");
    }

    /// §A — **NOTHING LATCHES (L43): ENGAGE AND RELEASE ARE ONE TICK APART AND ONE VALUE APART.**
    ///
    /// The process-wide EWMA is the only state this wave adds, and this row drives it through the
    /// same three doors the app does — the pool worker's fold, the tick's read, and the folder-swap
    /// reset — asserting that the derived answer follows the input with no memory of its own.
    #[test]
    fn the_efficiency_limits_release_in_one_tick_with_nothing_latched() {
        // v0.8.196 tail 2 (verifier 3d-i): the round's save/restore of the old `FAST_LATENCY_MS`
        // atomic went with the rewrite and its COMMENT stayed — describing lines that were no longer
        // there. `FAST_LATENCY` is process-wide and two rows now write it under different
        // generations, so the honest guard is the one `log_append_capped` in process_life.rs uses for a
        // process-wide resource (its `LOG_LOCK`): serialise the two, and neither can drop the
        // other's samples. It can only ever have produced a false RED, but a flaky gate row is not
        // free.
        let _serial = latency_rows_lock();
        const G: u64 = 77;
        reset_fast_latency(G);
        assert_eq!(fast_latency_ewma(None), None, "a fresh folder has measured nothing");
        let at = |mode: u8| mode_limits(mode, CustomLimits::BALANCED_COPY, fast_latency_ewma(Some(SrcKind::Jpeg)), W, 30.0, None, None, None);
        assert_eq!(at(MODE_POWER_SAVER).source, LimitSource::Default);
        note_fast_latency(SrcKind::Jpeg, 500, G);
        assert_eq!(fast_latency_ewma(Some(SrcKind::Jpeg)), Some(500.0));
        let engaged = at(MODE_POWER_SAVER);
        assert_eq!(engaged.source, LimitSource::Live);
        assert_eq!(engaged.concurrency, 6);
        // PERFORMANCE — the same inputs, the mode changed, and every term is the released one in the
        // SAME evaluation. There is no second state to unwind.
        let released = at(MODE_PERFORMANCE);
        assert_eq!(released, EfficiencyLimits::RELEASED);
        assert_eq!(efficiency_scrub_cap(30.0, released), 30.0, "…and the clock is the user's again");
        // …and going back on the very next evaluation gives the identical value back.
        assert_eq!(at(MODE_POWER_SAVER), engaged);
        // The folder swap forgets, which is the other half: a folder is judged by its own frames.
        reset_fast_latency(G + 1);
        assert_eq!(fast_latency_ewma(None), None);
    }

    /// v0.8.196 FIX TAIL (skeptic A, O4 + O5 — both CONFIRMED) — **THE ESTIMATOR IS PER FORMAT AND
    /// IS NEVER SEEDED BY A STRAGGLER.**
    ///
    /// RED-FIRST — RUN. Fold every format into one slot and the mixed-folder block reads
    /// `a JPEG folder's ceiling may not be set by one HEIC: left: Some(515.0) / right: Some(20.0)`;
    /// drop the generation comparison and the straggler block reads
    /// `the folder just left may not set this folder's clock: left: Some(2500.0) / right: None`.
    #[test]
    fn the_latency_estimator_is_per_format_and_never_seeded_by_a_straggler() {
        let _serial = latency_rows_lock(); // see the sibling row: ONE writer of `FAST_LATENCY` at a time
        const G: u64 = 900;
        reset_fast_latency(G);
        // ONE HEIC among twenty JPEGs must not describe the JPEGs. A single blended EWMA took
        // `0.25 · 2000 + 0.75 · 20 = 515 ms` — the ceiling from 20 fps to 12.4 and ~14 samples to
        // walk back, every time one passed through the window.
        note_fast_latency(SrcKind::Jpeg, 20, G);
        note_fast_latency(SrcKind::Heic, 2_000, G);
        assert_eq!(
            fast_latency_ewma(Some(SrcKind::Jpeg)),
            Some(20.0),
            "a JPEG folder's ceiling may not be set by one HEIC"
        );
        assert_eq!(
            fast_latency_ewma(Some(SrcKind::Heic)),
            Some(2_000.0),
            "…and the HEIC's own slot keeps the HEIC's own cost"
        );
        // THE FALLBACK is the format this folder is actually paying for, by decode volume.
        for _ in 0..5 {
            note_fast_latency(SrcKind::Jpeg, 20, G);
        }
        assert_eq!(
            fast_latency_ewma(Some(SrcKind::Png)),
            Some(20.0),
            "a format with no sample yet falls back to the most-decoded one, not to a blend"
        );
        // THE STRAGGLER. A swap bumps the generation; the previous folder's uncancellable in-flight
        // decodes land after it and must not seed anything — `latency_ewma_update(None, s) = s`
        // seeds OUTRIGHT, so one 2.5 s arrival used to become the new folder's `L` in full.
        reset_fast_latency(G + 1);
        note_fast_latency(SrcKind::Heic, 2_500, G); // the old folder's generation
        assert_eq!(
            fast_latency_ewma(None),
            None,
            "the folder just left may not set this folder's clock"
        );
        note_fast_latency(SrcKind::Jpeg, 30, G + 1);
        assert_eq!(fast_latency_ewma(Some(SrcKind::Jpeg)), Some(30.0), "…and this folder's does");
        reset_fast_latency(0);
    }

    /// v0.8.196 FIX TAIL (skeptic B, R6 — the debounce half) — **THE SAMPLING BIAS WAITS.**
    ///
    /// RED-FIRST — RUN. Return `engaged` unconditionally and the flap block reads
    /// `a 300 ms bounce may not move the decoded tier: left: true / right: false`.
    #[test]
    fn the_sampling_bias_waits_two_seconds_before_it_follows_a_flapping_posture() {
        // A bounce shorter than the window changes nothing.
        assert!(
            !efficiency_bias_step(300, true, false),
            "a 300 ms bounce may not move the decoded tier"
        );
        assert!(
            efficiency_bias_step(300, false, true),
            "…in either direction"
        );
        // Held long enough, the tier follows — both ways, which is what makes it smoothing and not a
        // latch (L43): there is no state that can survive the input.
        assert!(efficiency_bias_step(EFFICIENCY_BIAS_DEBOUNCE_MS, true, false));
        assert!(!efficiency_bias_step(EFFICIENCY_BIAS_DEBOUNCE_MS, false, true));
        assert!(efficiency_bias_step(60_000, true, true), "already applied and still true: stable");
        assert!(!efficiency_bias_step(60_000, false, false));
        // Windows' own Battery-saver threshold toggles every couple of seconds under load; walk it.
        let mut applied = false;
        for held in [0u64, 400, 900, 1_500] {
            applied = efficiency_bias_step(held, true, applied);
        }
        assert!(!applied, "four bounces inside one window cost the user nothing");
        assert!(efficiency_bias_step(2_100, true, applied), "…and a real engage still lands");
    }

    /// v0.8.196 FIX TAIL (skeptic B, R2 + R3 + R5 — all CONFIRMED) — **EVERY SENTENCE ASKS THE
    /// BINDING QUESTION, AND ONLY THE LIVE ARM CLAIMS A MEASUREMENT.**
    ///
    /// The round grew six user-facing sentences and asked the binding question in one of them. This
    /// row drives the three composed surfaces through the states that caught it.
    ///
    /// RED-FIRST — RUN. Drop the `user_fps >` term from `efficiency_binding` and the "his own stop"
    /// block reads `the posture may not claim credit for the user's own 12 fps: Efficiency mode is
    /// limiting browsing to 12 fps right now. …`.
    #[test]
    fn every_efficiency_sentence_asks_the_binding_question_once() {
        let dc = PowerSnapshot { source: PowerSource::Dc, saver: false };
        let on_battery = ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Battery };
        let card = |l: EfficiencyLimits, fps: f32, sup: bool| {
            mode_note(MODE_BALANCED, true, on_battery, dc, None, false, false, l, fps, sup)
        };
        let fast_box = lim(Some(10.0), 5.0); // ceiling = the USER's 5, not a measurement
        assert!(!efficiency_binding(fast_box, 5.0), "premise: his own stop is what binds");
        // ALL THREE SURFACES SILENT ABOUT A THROTTLE.
        assert_eq!(scrub_fps_mode_note(fast_box, 5.0), "", "the popup was always right and stays right");
        let c0 = card(fast_box, 5.0, false);
        assert!(!c0.contains("limit"), "the mode may not claim credit for the user's own 5 fps: {c0}");
        let leaf = efficiency_leaf_tip(fast_box, 5.0);
        assert!(!leaf.is_empty(), "the badge is mounted, so it explains itself");
        assert!(!leaf.contains("limiting"), "…without claiming a throttle: {leaf}");
        // AND WHEN IT REALLY IS BINDING, all three say the same number and the same reason.
        let binding = lim(Some(640.0), 30.0); // ceiling 10, measured
        let p = scrub_fps_mode_note(binding, 30.0);
        let c = card(binding, 30.0, true);
        let l = efficiency_leaf_tip(binding, 30.0);
        for t in [&p, &c, &l] {
            assert!(t.contains("10 fps"), "one number, everywhere: {t}");
            assert!(t.contains("keeping up with"), "one reason, everywhere: {t}");
        }
        assert!(c.contains("Faster preview"), "…and the card names the tier in its own word: {c}");
        // The mode's own limit and its benchmark share are named as what they are, never as a
        // machine "keeping up with" anything.
        let own = scrub_fps_mode_note(lim(Some(10.0), 30.0), 30.0);
        assert!(own.contains("limits browsing to 12 fps") && !own.contains("keeping up"), "{own}");
        let benched = mode_limits(MODE_BALANCED, CustomLimits::BALANCED_COPY, Some(10.0), W, 30.0, None, None, Some(24.0));
        let b = scrub_fps_mode_note(benched, 30.0);
        assert!(b.contains("16 fps") && b.contains("two-thirds of this machine's benchmark"), "{b}");

        // v0.8.196 tail 2 (verifier 8-i): THE `Seed` AND `Default` REASONS ARE DIFFERENT SENTENCES.
        // Both contain the word "benchmark", so the round's only assert on the Default arm would
        // have stayed green through a swap — and the Seed wording is what the boot-verify's own `dc`
        // arm actually produces (a 10.3 fps seed against a 30 fps stop, i.e. binding).
        let seed = efficiency_seed(true, 20, 20, false, W).expect("a benched box seeds");
        let from_seed = ps(None, Some(seed), None);
        let seeded = scrub_fps_mode_note(from_seed, 30.0);
        let bare = scrub_fps_mode_note(ps(None, None, None), 30.0);
        assert_eq!(from_seed.bound, LimitBound::Seed, "{from_seed:?}");
        assert!(seeded.contains("follows the live rate"), "the Seed arm's own words: {seeded}");
        assert!(!seeded.contains("limits browsing to 12"), "…and not the mode limit's: {seeded}");
        assert!(bare.contains("limits browsing to 12 fps"), "the mode limit's own words: {bare}");
        assert!(!bare.contains("follows the live rate"), "…and not the Seed's: {bare}");
    }
}

#[cfg(test)]
mod efficiency_tail_tests {
    use super::*;

    fn snap(src: PowerSource, saver: bool) -> PowerSnapshot {
        PowerSnapshot { source: src, saver }
    }

    /// B-R1c — **THE POPUP SPEAKS ONLY WHEN THE MODE IS ACTUALLY TAKING RATE AWAY.**
    #[test]
    fn the_browse_popup_speaks_only_when_the_posture_is_binding() {
        // BINDING: a limited mode, and the user has asked for more than the ceiling.
        let at12 = EfficiencyLimits::test_ceiling(12.0);
        let at8 = EfficiencyLimits::test_ceiling(8.0);
        let n = scrub_fps_mode_note(at12, 30.0);
        assert!(n.contains("12 fps"), "the note names the ceiling the browse is actually held to: {n}");
        assert!(n.contains("Eco"), "…and names what is doing it: {n}");
        assert_eq!(scrub_fps_mode_note(at12, 120.0), n, "every stop above the ceiling, one line");
        // NOT BINDING — three ways, and each must render nothing at all (the mount is the emptiness).
        assert_eq!(scrub_fps_mode_note(EfficiencyLimits::RELEASED, 30.0), "", "Turbo → nothing to say");
        assert_eq!(scrub_fps_mode_note(at12, 12.0), "", "exactly AT the ceiling is not being limited");
        assert_eq!(scrub_fps_mode_note(at12, 5.0), "", "a slower setting is untouched");
        // The sentence follows the DERIVED ceiling, not a constant.
        let live = scrub_fps_mode_note(at8, 30.0);
        assert!(live.contains("8 fps"), "the LIVE ceiling: {live}");
        assert!(live.contains("keeping up with"), "…and says why, honestly: {live}");
        assert!(!live.contains("battery"), "the reason is the measurement, never a battery it guesses at: {live}");
        // …and at the FLOOR the number is by construction what the machine does NOT sustain (R3).
        let floored = scrub_fps_mode_note(
            mode_limits(MODE_POWER_SAVER, CustomLimits::BALANCED_COPY, Some(3_000.0), 18, 30.0, None, None, None),
            30.0,
        );
        assert!(floored.contains("slowest step"), "the floor says what it is: {floored}");
        assert!(!floored.contains("keeping up with"), "…and never presents itself as a measurement: {floored}");
        // …and the sentence agrees with the arithmetic that produces the behaviour it describes.
        assert_eq!(efficiency_scrub_cap(30.0, at12), 12.0);
        assert_eq!(efficiency_scrub_cap(30.0, at8), 8.0);
    }

    /// Round 2a (B-R2 + B-O1's successor) — **THE STATUS LINE ANSWERS EVERY STATE THE ROW CAN BE IN**,
    /// and the states that must not read alike are different sentences.
    #[test]
    fn the_mode_note_answers_every_state_the_row_can_be_in() {
        let ac = snap(PowerSource::Ac, false);
        let dc = snap(PowerSource::Dc, false);
        let saver = snap(PowerSource::Ac, true);
        let desktop = PowerSnapshot::UNKNOWN;
        let lim = EfficiencyLimits::test_ceiling(12.0);
        // (saved, switch, snapshot, env, held) → the decision, then the sentence it gets.
        let note = |saved: u8, switch: bool, s: PowerSnapshot, env: bool, held: bool| {
            let eff = mode_in_effect(saved, switch, s, env, held);
            let l = mode_limits(eff.mode, CustomLimits::BALANCED_COPY, Some(10.0), 18, 30.0, None, None, None);
            mode_note(saved, switch, eff, s, None, env, held, if eff.mode == MODE_POWER_SAVER { lim } else { l }, 30.0, true)
        };
        let on_battery = note(MODE_BALANCED, true, dc, false, false);
        let on_saver = note(MODE_BALANCED, true, saver, false, false);
        let on_mains = note(MODE_BALANCED, true, ac, false, false);
        let on_desktop = note(MODE_BALANCED, true, desktop, false, false);
        let held = note(MODE_BALANCED, true, dc, false, true);
        let switched_off = note(MODE_BALANCED, false, dc, false, false);
        let vetoed = note(MODE_BALANCED, true, dc, true, false);
        let chosen_ps = note(MODE_POWER_SAVER, true, ac, false, false);
        let performance = note(MODE_PERFORMANCE, true, ac, false, false);

        assert!(on_battery.starts_with("On battery: Eco."), "{on_battery}");
        assert!(on_saver.starts_with("Battery saver is on: Eco."), "{on_saver}");
        assert!(!on_saver.contains("On battery"), "a laptop on mains is not on battery: {on_saver}");
        assert!(on_mains.starts_with("In effect: Balanced."), "{on_mains}");
        // L15: the desktop must read honestly rather than look broken.
        assert!(on_desktop.contains("No battery detected"), "{on_desktop}");
        assert!(!on_mains.contains("No battery"), "…and only there: {on_mains}");
        assert!(held.starts_with("Until the power source changes: Balanced."), "{held}");
        assert!(switched_off.starts_with("In effect: Balanced."), "the switch off: the saved mode, on battery too: {switched_off}");
        assert!(vetoed.contains("FALCON_EFFICIENCY=0"), "the session switch says so: {vetoed}");
        assert!(chosen_ps.starts_with("In effect: Eco."), "{chosen_ps}");
        assert!(!chosen_ps.contains("No battery"), "a chosen Eco needs no battery note: {chosen_ps}");
        assert!(performance.starts_with("In effect: Turbo."), "{performance}");
        assert!(!performance.contains("fps"), "Turbo has no limit to name: {performance}");
        // Power saver in effect names its live ceiling and Faster preview, whatever the reason.
        for a in [&on_battery, &on_saver, &chosen_ps] {
            assert!(a.contains("12 fps"), "{a}");
            assert!(a.contains("Faster preview"), "{a}");
        }
        // The states that used to collapse are pairwise different.
        let distinct = [&on_battery, &on_saver, &on_mains, &on_desktop, &held, &vetoed];
        for (i, a) in distinct.iter().enumerate() {
            for (j, b) in distinct.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b, "these two states must not read alike: {a:?} vs {b:?}");
                }
            }
        }
        // A simulated run says so on the SHEET too (the B-O3 principle, one surface over).
        let eff = mode_in_effect(MODE_BALANCED, true, dc, false, false);
        assert!(mode_note(MODE_BALANCED, true, eff, dc, Some(PowerSim::Dc), false, false, lim, 30.0, true)
            .contains("simulated"));
        assert!(!on_battery.contains("simulated"), "…and invisible where it does not act");
    }

    /// Round 2a (A-O4's successor) — **THE EDGE: ADOPT THE BOOT BASELINE, TOAST ONLY A POWER CHANGE.**
    #[test]
    fn the_mode_edge_adopts_a_boot_baseline_and_toasts_only_a_power_change() {
        use ModeEdge as E;
        let ac = snap(PowerSource::Ac, false);
        let dc = snap(PowerSource::Dc, false);
        let balanced = ModeInEffect { mode: MODE_BALANCED, reason: ModeReason::Chosen };
        let forced = ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Battery };
        let chosen_ps = ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Chosen };
        // A session that OPENS in either state adopts silently: no line, no toast.
        assert_eq!(mode_edge(None, balanced, ac), E::Adopt);
        assert_eq!(mode_edge(None, forced, dc), E::Adopt);
        // Steady state says nothing.
        assert_eq!(mode_edge(Some((balanced, ac)), balanced, ac), E::Nothing);
        assert_eq!(mode_edge(Some((forced, dc)), forced, dc), E::Nothing);
        // THE EDGES THE USER DID NOT PERFORM: the power source moved Power saver in or out.
        assert_eq!(mode_edge(Some((balanced, ac)), forced, dc), E::LogAndToast, "unplugged");
        assert_eq!(mode_edge(Some((forced, dc)), balanced, ac), E::LogAndToast, "plugged back in");
        // …the user's own clicks are a log line and nothing else: the switch turned on while on
        // battery (no power change), the override pill, choosing a mode.
        assert_eq!(mode_edge(Some((balanced, dc)), forced, dc), E::Log, "the switch, clicked on battery");
        assert_eq!(mode_edge(Some((forced, dc)), balanced, dc), E::Log, "the override pill");
        assert_eq!(mode_edge(Some((balanced, ac)), chosen_ps, ac), E::Log, "Eco chosen");
        // A power change that moves nothing forced stays quiet (a chosen Power saver, unplugged).
        assert_eq!(mode_edge(Some((chosen_ps, ac)), chosen_ps, dc), E::Nothing);
        // The toast's words follow the reason, both ways.
        assert_eq!(mode_power_toast(balanced, forced, MODE_BALANCED), "On battery — Eco");
        assert_eq!(mode_power_toast(forced, balanced, MODE_BALANCED), "Back on mains — Balanced");
        let saver_on = ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::BatterySaver };
        assert_eq!(mode_power_toast(balanced, saver_on, MODE_BALANCED), "Battery saver is on — Eco");
        assert_eq!(mode_power_toast(saver_on, balanced, MODE_BALANCED), "Battery saver is off — Balanced");
        let perf = ModeInEffect { mode: MODE_PERFORMANCE, reason: ModeReason::Chosen };
        assert_eq!(mode_power_toast(forced, perf, MODE_PERFORMANCE), "Back on mains — Turbo");
        let custom = ModeInEffect { mode: MODE_CUSTOM, reason: ModeReason::Chosen };
        assert_eq!(mode_power_toast(forced, custom, MODE_CUSTOM), "Back on mains — Custom", "round 2b");
    }

}

#[cfg(test)]
mod efficiency_tests {
    use super::*;

    fn snap(src: PowerSource, saver: bool) -> PowerSnapshot {
        PowerSnapshot { source: src, saver }
    }

    /// A1 — **THE BYTES, EVERY ROW.** `ACLineStatus` and the saver bit, decoded numerically.
    ///
    /// FALSIFIER (L28): map any value other than 0/1 to anything but `Unknown` and the 255 / 2 / 7
    /// rows redden together.
    #[test]
    fn the_power_bytes_decode_numerically_and_255_is_unknown() {
        assert_eq!(power_snapshot_from_raw(1, 0), snap(PowerSource::Ac, false));
        assert_eq!(power_snapshot_from_raw(0, 0), snap(PowerSource::Dc, false));
        assert_eq!(power_snapshot_from_raw(255, 0), snap(PowerSource::Unknown, false));
        // Values Windows has never documented for this field are Unknown, not a guess.
        assert_eq!(power_snapshot_from_raw(2, 0), snap(PowerSource::Unknown, false));
        assert_eq!(power_snapshot_from_raw(7, 0), snap(PowerSource::Unknown, false));
        // The saver bit is bit 0 of SystemStatusFlag and nothing else in that byte.
        assert!(power_snapshot_from_raw(1, 1).saver, "bit 0 set ⇒ Battery saver ON");
        assert!(!power_snapshot_from_raw(1, 0b1111_1110).saver, "every OTHER bit is not the saver");
        assert!(power_snapshot_from_raw(0, 0b0000_0011).saver);
    }

    /// Round 2a (A2's successor) — **THE MODE IN EFFECT, EVERY ROW.** The saved mode, the battery
    /// switch across every power state, the session switch and the override.
    ///
    /// FALSIFIER (L28): let `Unknown` force Power saver and the desktop rows redden; drop the `saver`
    /// term and the Battery-saver-on-mains row reddens; consult the switch before a saved Power
    /// saver and the switch-off row reddens.
    #[test]
    fn the_mode_in_effect_truth_table() {
        let ac = snap(PowerSource::Ac, false);
        let dc = snap(PowerSource::Dc, false);
        let ac_saver = snap(PowerSource::Ac, true);
        let unk = PowerSnapshot::UNKNOWN;
        let m = |saved, switch, s, env, held| mode_in_effect(saved, switch, s, env, held);
        for saved in [MODE_PERFORMANCE, MODE_BALANCED, MODE_CUSTOM] {
            // THE SWITCH ON: battery or Windows' Battery saver puts Power saver in effect…
            assert_eq!(m(saved, true, dc, false, false), ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Battery });
            assert_eq!(
                m(saved, true, ac_saver, false, false),
                ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::BatterySaver },
                "Windows' own Battery saver is the user asking for less power, on mains or not"
            );
            assert_eq!(m(saved, true, snap(PowerSource::Unknown, true), false, false).reason, ModeReason::BatterySaver);
            // …mains and a desktop's Unknown keep the saved mode.
            assert_eq!(m(saved, true, ac, false, false), ModeInEffect { mode: saved, reason: ModeReason::Chosen });
            assert_eq!(m(saved, true, unk, false, false), ModeInEffect { mode: saved, reason: ModeReason::Chosen });
            // THE SWITCH OFF, the SESSION SWITCH and the OVERRIDE each keep the saved mode on battery.
            for (switch, env, held) in [(false, false, false), (true, true, false), (true, false, true)] {
                for s in [ac, dc, ac_saver, unk] {
                    assert_eq!(m(saved, switch, s, env, held), ModeInEffect { mode: saved, reason: ModeReason::Chosen });
                }
            }
        }
        // A SAVED POWER SAVER is Power saver on every row, chosen.
        for switch in [false, true] {
            for s in [ac, dc, ac_saver, unk] {
                for env in [false, true] {
                    assert_eq!(
                        m(MODE_POWER_SAVER, switch, s, env, false),
                        ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Chosen }
                    );
                }
            }
        }
        // An out-of-range stored mode is Balanced, exactly as the file reads it.
        assert_eq!(mode_from_settings(9), MODE_BALANCED);
        assert_eq!(mode_from_settings(-1), MODE_BALANCED);
        assert_eq!(mode_from_settings(0), MODE_PERFORMANCE);
        assert_eq!(mode_from_settings(1), MODE_BALANCED);
        assert_eq!(mode_from_settings(2), MODE_POWER_SAVER);
        assert_eq!(mode_from_settings(3), MODE_CUSTOM, "round 2b");
        assert_eq!(mode_from_settings(4), MODE_BALANCED);
        // …and the retired Efficiency values still read as they did, for the migration.
        assert_eq!(efficiency_mode_from_settings(9), EFFICIENCY_AUTO);
        assert_eq!(efficiency_mode_from_settings(1), EFFICIENCY_ON);
        assert_eq!(efficiency_mode_from_settings(2), EFFICIENCY_OFF);
    }

    /// A3 — **THE DESKTOP ROW, ON ITS OWN**: `ACLineStatus == 255` is what the dev box and every VM
    /// answer; if that forced Power saver, every desktop in the world would browse at Power saver
    /// with nothing on screen saying so, and the first-run state (no settings key ⇒ Balanced with the
    /// switch on) is exactly where it would land.
    ///
    /// FALSIFIER (L28, RED-FIRST): map `_ => PowerSource::Dc` in `power_snapshot_from_raw`, or
    /// match `Unknown` in `mode_in_effect`'s battery arm, and this reddens on its first assert.
    #[test]
    fn a_desktops_unknown_power_source_never_engages_auto() {
        let desktop = power_snapshot_from_raw(255, 0);
        assert_eq!(desktop.source, PowerSource::Unknown);
        let eff = mode_in_effect(MODE_BALANCED, true, desktop, false, false);
        assert_eq!(eff.mode, MODE_BALANCED, "a desktop reports 255 — the switch must be a NO-OP there");
        // The boot line has to READ honestly there too.
        assert_eq!(
            mode_boot_line(MODE_BALANCED, true, eff, desktop, None, false),
            "mode: Balanced saved, Eco on battery on (no battery reported) — in effect: Balanced"
        );
    }

    /// v1.0 MERGE TAIL [B-R2, L15] — **THE SAME ROW, FOR THE PLATFORM THE MERGE CREATED.**
    ///
    /// `IOPSCopyPowerSourcesList` is empty on a desktop Mac, and [`mac_power_from_sources`] is where
    /// that becomes `Unknown`. It runs on ANY host — the FFI itself only ever runs on the mac CI.
    ///
    /// FALSIFIER (L28, RED-FIRST): drop the `count == 0` arm from `mac_power_from_sources` and the
    /// first two asserts red.
    #[test]
    fn a_battery_less_mac_reads_unknown_and_never_engages_auto() {
        let desktop = mac_power_from_sources(0, "AC Power");
        assert_eq!(desktop, PowerSnapshot::UNKNOWN, "no power source is not the same as mains");
        let eff = mode_in_effect(MODE_BALANCED, true, desktop, false, false);
        assert_eq!(eff.mode, MODE_BALANCED, "a desktop Mac must be a NO-OP, exactly as a desktop PC is");
        assert!(mode_boot_line(MODE_BALANCED, true, eff, desktop, None, false).contains("(no battery reported)"));
        // A laptop, both ways round. "UPS Power" is mains with a battery behind it, not battery.
        assert_eq!(mac_power_from_sources(1, "Battery Power").source, PowerSource::Dc);
        assert_eq!(mac_power_from_sources(1, "AC Power").source, PowerSource::Ac);
        assert_eq!(mac_power_from_sources(2, "UPS Power").source, PowerSource::Ac);
        // An unreadable type string with a source present is mains — the unthrottled degrade.
        assert_eq!(mac_power_from_sources(1, "").source, PowerSource::Ac);
        // `saver` is out of scope on this platform, in EVERY arm, and says so.
        for (c, k) in [(0usize, "AC Power"), (1, "Battery Power"), (1, "AC Power"), (3, "")] {
            assert!(!mac_power_from_sources(c, k).saver, "macOS Low Power Mode is not read");
        }
    }

    /// A4 — the two parse fns, exact-match arms and junk → the default.
    ///
    /// FALSIFIER (L28): make `power_sim_from_env` case-insensitive or prefix-matching and the "DC"
    /// row reddens; mirror `efficiency_enabled_from_env` on the default-OFF convention
    /// (`v == Some("1")`) and the UNSET row reddens — the battery switch would ship disabled.
    #[test]
    fn the_efficiency_levers_parse_exactly() {
        assert_eq!(power_sim_from_env(None), None, "unset means no simulation");
        assert_eq!(power_sim_from_env(Some("ac")), Some(PowerSim::Ac));
        assert_eq!(power_sim_from_env(Some("dc")), Some(PowerSim::Dc));
        assert_eq!(power_sim_from_env(Some("saver")), Some(PowerSim::Saver));
        for junk in ["DC", "Dc", "", "1", "battery", "dc ", " dc", "acdc"] {
            assert_eq!(power_sim_from_env(Some(junk)), None, "{junk:?} is not one of the three");
        }
        assert_eq!(power_sim_from_env(Some("dc")).unwrap().snapshot().source, PowerSource::Dc);
        assert!(power_sim_from_env(Some("saver")).unwrap().snapshot().saver);
        assert_eq!(power_sim_from_env(Some("saver")).unwrap().snapshot().source, PowerSource::Ac);
        assert_eq!(power_sim_from_env(Some("ac")).unwrap().token(), "ac");
        // The DEFAULT-ON lever: disabled by an explicit zero and by nothing else.
        assert!(efficiency_enabled_from_env(None), "UNSET means the ruled behaviour is in force");
        assert!(efficiency_enabled_from_env(Some("1")));
        assert!(efficiency_enabled_from_env(Some("")), "an exported-but-empty variable is not a veto");
        assert!(!efficiency_enabled_from_env(Some("0")), "the dev revert, and only this");
    }

    /// A6 — **THE BROWSE CEILING ONLY EVER TAKES RATE AWAY.**
    ///
    /// FALSIFIER (L28): return the ceiling unconditionally when engaged and the 5 fps row reddens —
    /// a user who has chosen a slow browse would be SPED UP. Drop the `engaged` guard and the
    /// Performance rows redden.
    #[test]
    fn the_efficiency_browse_ceiling_only_ever_takes_rate_away() {
        let at12 = EfficiencyLimits::test_ceiling(POWER_SAVER_FPS_MAX);
        assert_eq!(efficiency_scrub_cap(30.0, at12), POWER_SAVER_FPS_MAX);
        assert_eq!(efficiency_scrub_cap(120.0, at12), POWER_SAVER_FPS_MAX);
        assert_eq!(efficiency_scrub_cap(12.0, at12), 12.0, "exactly at the ceiling is untouched");
        assert_eq!(efficiency_scrub_cap(5.0, at12), 5.0, "a user below the ceiling is untouched");
        for fps in [5.0f32, 12.0, 20.0, 30.0, 120.0] {
            assert_eq!(efficiency_scrub_cap(fps, EfficiencyLimits::RELEASED), fps, "Turbo is byte-identical");
            assert!(efficiency_scrub_cap(fps, at12) <= fps, "a mode can only take rate away");
        }
    }

    /// Round 2a (A7's successor) — **THE SAVED MODE AND THE SWITCH ARE READ FRESH, NEVER MEMOISED**
    /// (L43), against the live statics.
    #[test]
    fn the_saved_mode_is_live_and_returns_what_went_live() {
        let (before, switch) = (saved_mode(), battery_power_saver());
        assert_eq!(set_saved_mode(0), MODE_PERFORMANCE);
        assert_eq!(saved_mode(), MODE_PERFORMANCE, "asking again is the whole mechanism");
        assert_eq!(set_saved_mode(2), MODE_POWER_SAVER);
        assert_eq!(saved_mode(), MODE_POWER_SAVER);
        assert_eq!(set_saved_mode(77), MODE_BALANCED, "a hand-edited file cannot mount a 4th state");
        assert_eq!(saved_mode(), MODE_BALANCED);
        set_battery_power_saver(false);
        assert!(!battery_power_saver());
        SAVED_MODE.store(before, Ordering::Relaxed); // leave the process as we found it
        set_battery_power_saver(switch);
    }
}

/// 2026-10-26 (round 2a): the mode control's own rows — the plan's unit tests 1–11, each named in
/// `memory_archive/rounds/2026-10-26_mode_control/PLAN.md` with the edit that makes it fail.
#[cfg(test)]
mod mode_tests {
    use super::*;

    const W: usize = 18;

    fn at(mode: u8, median_ms: Option<f32>, user_fps: f32, bench: Option<f32>) -> EfficiencyLimits {
        mode_limits(mode, CustomLimits::BALANCED_COPY, median_ms, W, user_fps, None, None, bench)
    }

    /// Plan test 1. FALSIFIER: drop the share term in `mode_ceiling` and the benchmarked rows redden;
    /// give Performance a limit and its first row reddens.
    #[test]
    fn each_mode_maps_to_its_limits() {
        // PERFORMANCE: today's behaviour, every term inert.
        assert_eq!(at(MODE_PERFORMANCE, Some(40.0), 30.0, Some(24.0)), EfficiencyLimits::RELEASED);
        assert_eq!(mode_ceiling(MODE_PERFORMANCE, Some(24.0)).0, f32::INFINITY, "Max included");
        // BALANCED: 20/s without a benchmark, two-thirds of its best with one; 40 + 10 kept ready.
        let b = at(MODE_BALANCED, None, 30.0, None);
        assert!(b.engaged && !b.quiet, "{b:?}");
        assert_eq!((b.limit_fps, b.ceiling_fps), (BALANCED_FPS_MAX, BALANCED_FPS_MAX));
        assert_eq!(b.keep, (40, 10), "about 2 s of browsing at 20/s");
        assert_eq!((b.ahead, b.behind), (40, 10), "decodes ahead over the same time");
        assert_eq!(b.concurrency, W - 1, "no measurement: up to all workers but the displayed slot");
        assert_eq!(b.detail_bytes_max, BALANCED_DETAIL_BYTES_MAX);
        assert_eq!(b.detail_zoom_max, (usize::MAX, usize::MAX));
        let bb = at(MODE_BALANCED, None, 30.0, Some(24.0));
        assert!((bb.limit_fps - 16.0).abs() < 1e-4, "two-thirds of a 24/s benchmark: {bb:?}");
        assert_eq!(bb.bound, LimitBound::Benchmark);
        assert_eq!(bb.keep, (32, 8), "the kept window follows the limit");
        assert_eq!(at(MODE_BALANCED, None, 30.0, Some(60.0)).limit_fps, BALANCED_FPS_MAX, "never above 20/s");
        // A slow benchmark keeps Balanced at least Power saver's window, never less.
        assert_eq!(at(MODE_BALANCED, None, 30.0, Some(12.0)).keep, POWER_SAVER_KEEP);
        // POWER SAVER: 12/s, 40% of the best; 24 + 6 kept, decodes 12 + 4 at most; Efficiency's cuts.
        let p = at(MODE_POWER_SAVER, None, 30.0, None);
        assert!(p.engaged && p.quiet, "{p:?}");
        assert_eq!((p.limit_fps, p.ceiling_fps), (POWER_SAVER_FPS_MAX, POWER_SAVER_FPS_MAX));
        assert_eq!(p.keep, (24, 6));
        assert!(p.ahead <= EFFICIENCY_AHEAD_MAX && p.behind <= EFFICIENCY_BEHIND_MAX, "{p:?}");
        assert_eq!(p.concurrency, efficiency_worker_share(W), "at most half the workers");
        assert_eq!(p.detail_bytes_max, POWER_SAVER_DETAIL_BYTES_MAX);
        assert_eq!(p.detail_zoom_max, (3, 1));
        let pb = at(MODE_POWER_SAVER, None, 30.0, Some(20.0));
        assert!((pb.limit_fps - 8.0).abs() < 1e-4, "40% of a 20/s benchmark: {pb:?}");
        assert_eq!(pb.bound, LimitBound::Benchmark);
        assert_eq!(at(MODE_POWER_SAVER, None, 30.0, Some(6.0)).limit_fps, EFFICIENCY_CEILING_FLOOR_FPS, "the 5/s floor");
        // The benchmark's best only reaches a mode through `mode_bench_fps`'s gate.
        assert_eq!(mode_bench_fps(true, 24, 18, false), Some(24.0));
        assert_eq!(mode_bench_fps(true, 24, 18, true), Some(18.0), "the tier the mode browses at");
        assert_eq!(mode_bench_fps(false, 24, 18, false), None, "no benchmark result");
        assert_eq!(mode_bench_fps(true, 0, 0, false), None);
        // The keep count is the kept window plus the never-evicted photos.
        assert_eq!(b.keep_count(), Some(40 + 10 + 5));
        assert_eq!(EfficiencyLimits::RELEASED.keep_count(), None);
    }

    /// Plan test 2. FALSIFIER: return `limit` instead of `user.min(limit)` and the 5/s rows redden.
    #[test]
    fn a_mode_limit_only_takes_speed_away() {
        for mode in [MODE_PERFORMANCE, MODE_BALANCED, MODE_POWER_SAVER] {
            for median in [None, Some(10.0), Some(400.0)] {
                for bench in [None, Some(24.0)] {
                    let l = at(mode, median, 5.0, bench);
                    assert_eq!(efficiency_scrub_cap(5.0, l), 5.0, "a user's 5/s stays 5/s: {l:?}");
                    // The ceiling the decodes at once and the decode reach are sized from is the
                    // user's speed too, never the mode's limit in its place.
                    assert!(!l.engaged || l.ceiling_fps <= 5.0, "{l:?}");
                    for fps in [12.0f32, 20.0, 30.0, 120.0] {
                        let l = at(mode, median, fps, bench);
                        assert!(efficiency_scrub_cap(fps, l) <= fps, "{l:?}");
                        assert!(!l.engaged || l.ceiling_fps <= fps, "{l:?}");
                    }
                }
            }
        }
        assert_eq!(efficiency_scrub_cap(120.0, at(MODE_PERFORMANCE, Some(10.0), 120.0, None)), 120.0, "Max stays Max");
    }

    /// Plan test 3. FALSIFIER: let Performance derive limits and its row reddens; skip the live term
    /// in Balanced and its row reddens.
    #[test]
    fn the_live_folder_measurement_lowers_balanced_and_power_saver_only() {
        // 1500 ms a frame: Balanced's 17 slots sustain 0.8 × 17 / 1.5 ≈ 9.1/s; Power saver's 8, 4.3 → 5.
        let b = at(MODE_BALANCED, Some(1_500.0), 30.0, None);
        assert!((b.ceiling_fps - 0.8 * 17.0 / 1.5).abs() < 1e-3, "{b:?}");
        assert_eq!(b.bound, LimitBound::Measured);
        assert!(b.ceiling_fps < b.limit_fps, "the folder lowered a limit it cannot keep up with");
        let p = at(MODE_POWER_SAVER, Some(1_500.0), 30.0, None);
        assert_eq!(p.ceiling_fps, EFFICIENCY_CEILING_FLOOR_FPS, "{p:?}");
        assert!(p.floored);
        // PERFORMANCE: no live cap at all, however slow the folder.
        let perf = at(MODE_PERFORMANCE, Some(1_500.0), 30.0, None);
        assert_eq!(efficiency_scrub_cap(30.0, perf), 30.0);
        // A fast folder never raises a mode above its own limit.
        assert_eq!(at(MODE_BALANCED, Some(5.0), 30.0, None).ceiling_fps, BALANCED_FPS_MAX);
    }

    /// Plan test 4 (L31). FALSIFIER: drop `.min(limit)` from the ceiling and the fast-seed rows redden.
    #[test]
    fn a_seed_never_raises_a_mode_ceiling() {
        let fast_bench = efficiency_seed(true, 200, 200, false, W).expect("seeds");
        for mode in [MODE_BALANCED, MODE_POWER_SAVER] {
            let seeded = mode_limits(mode, CustomLimits::BALANCED_COPY, None, W, 30.0, Some(fast_bench), None, None);
            let bare = mode_limits(mode, CustomLimits::BALANCED_COPY, None, W, 30.0, None, None, None);
            assert!(seeded.ceiling_fps <= bare.ceiling_fps + 1e-4, "{seeded:?} vs {bare:?}");
        }
        let ps = mode_limits(MODE_POWER_SAVER, CustomLimits::BALANCED_COPY, None, W, 30.0, Some(fast_bench), None, None);
        assert!(ps.ceiling_fps <= POWER_SAVER_FPS_MAX + 1e-4, "a fast benchmark never lifts Eco above 12");
        // …and a slow seed may still lower it.
        let slow = efficiency_seed(true, 10, 10, false, W).unwrap();
        assert!(mode_limits(MODE_BALANCED, CustomLimits::BALANCED_COPY, None, W, 30.0, Some(slow), None, None).ceiling_fps < BALANCED_FPS_MAX);
    }

    /// Plan test 6 (L44). The decision imposes Power saver on battery and gives the saved mode back on
    /// mains. That the tick never saves the mode in effect is the rule
    /// `the_saved_mode_is_written_only_by_the_person_s_actions` (source_rules_tests). FALSIFIER: let
    /// `mode_in_effect` keep Power saver on mains and the mains row reddens.
    #[test]
    fn battery_power_saver_never_overwrites_the_saved_mode() {
        let dc = PowerSnapshot { source: PowerSource::Dc, saver: false };
        let ac = PowerSnapshot { source: PowerSource::Ac, saver: false };
        let saved = MODE_BALANCED;
        let on_battery = mode_in_effect(saved, true, dc, false, false);
        assert_eq!(on_battery.mode, MODE_POWER_SAVER);
        assert!(on_battery.forced(), "imposed, not chosen");
        // Back on mains the saved mode returns, from the same saved value — nothing was written.
        assert_eq!(mode_in_effect(saved, true, ac, false, false).mode, MODE_BALANCED);
    }

    /// Plan test 7 (L43). FALSIFIER: keep `at` when it differs and the round trip reddens.
    #[test]
    fn use_balanced_until_the_power_source_changes_clears_on_any_change() {
        let dc = PowerSnapshot { source: PowerSource::Dc, saver: false };
        let ac = PowerSnapshot { source: PowerSource::Ac, saver: false };
        let dc_saver = PowerSnapshot { source: PowerSource::Dc, saver: true };
        // Chosen on battery: it holds while on battery…
        let mut hold = Some(dc);
        for _ in 0..3 {
            hold = mode_override_step(hold, dc);
            assert_eq!(hold, Some(dc));
            assert_eq!(mode_in_effect(MODE_BALANCED, true, dc, false, hold.is_some()).mode, MODE_BALANCED);
        }
        // …mains clears it, and back on battery it is Power saver again (it never returns by itself).
        for now in [ac, dc] {
            hold = mode_override_step(hold, now);
        }
        assert_eq!(hold, None, "mains → battery → mains: the override is gone");
        assert_eq!(mode_in_effect(MODE_BALANCED, true, dc, false, hold.is_some()).mode, MODE_POWER_SAVER);
        // A Battery saver change is a power change too.
        assert_eq!(mode_override_step(Some(dc), dc_saver), None);
    }

    /// Plan test 9. FALSIFIER: size the zoomed window from the mode's bytes alone (ignoring the
    /// ladder's halved budget) and the halved row reddens.
    #[test]
    fn zoomed_caps_take_the_smaller_of_mode_and_ladder() {
        let frame: u64 = 179_000_000;
        let wide = |budget: u64, l: EfficiencyLimits| {
            mode_detail_window(crate::render_prefetch::zoomed_detail_ahead(budget.min(l.detail_bytes_max), frame), 2, l)
        };
        let perf = EfficiencyLimits::RELEASED;
        let bal = at(MODE_BALANCED, None, 30.0, None);
        let ps = at(MODE_POWER_SAVER, None, 30.0, None);
        let big: u64 = 6_000_000_000;
        assert_eq!(wide(big, perf).0, 16, "Turbo: today's 16 ahead within the budget");
        assert_eq!(wide(big, bal).0, (2_147_483_648 / frame) as usize - 3, "Balanced: about 2 GB");
        assert_eq!(wide(big, ps), (2, 1), "Eco: about 1 GB, and never past 3 + 1");
        // The out-of-memory ladder halved the budget below the mode's bytes: the ladder wins.
        let halved: u64 = 1_200_000_000;
        assert_eq!(wide(halved, bal).0, (halved / frame) as usize - 3, "the smaller of the two");
        assert_eq!(wide(halved, perf).0, wide(halved, bal).0);
    }

    /// Plan test 10. FALSIFIER: keep the boot policy instead of `Policy::for_mode` and the mode rows
    /// redden; let a mode change rewrite a running release's end and the mid-release row reddens.
    #[test]
    fn the_background_policy_follows_the_mode_in_effect() {
        use background_memory::{Background, Observation, Policy, Target};
        let perf = Policy::for_mode(MODE_PERFORMANCE, &CustomLimits::BALANCED_COPY, None, 20);
        assert_eq!(perf.target, Target::CardShare(background_memory::PERFORMANCE_CARD_SHARE));
        assert_eq!(Policy::for_mode(MODE_BALANCED, &CustomLimits::BALANCED_COPY, None, 20).target, Target::RequestedOnly);
        assert_eq!(Policy::for_mode(MODE_POWER_SAVER, &CustomLimits::BALANCED_COPY, None, 20).target, Target::RequestedOnly);
        assert_eq!(Policy::for_mode(MODE_POWER_SAVER, &CustomLimits::BALANCED_COPY, None, 45).wait, Duration::from_secs(45), "the user's wait");
        // FALCON_BACKGROUND_TIER wins over the mode.
        assert_eq!(Policy::for_mode(MODE_BALANCED, &CustomLimits::BALANCED_COPY, Some(perf.target), 20).target, perf.target);
        // A release in progress keeps the start and end it began with when the mode changes.
        let t0 = Instant::now();
        let away = Observation { active: Some(false), minimised: false };
        let mut bg = Background::new();
        let _ = bg.step(t0, away, &perf, 8_000, 4_000);
        let _ = bg.step(t0 + Duration::from_secs(21), away, &perf, 8_000, 4_000);
        let balanced = Policy::for_mode(MODE_BALANCED, &CustomLimits::BALANCED_COPY, None, 20);
        // The next tick is on battery: Balanced's policy, and its end would be 0 — not this release's.
        let _ = bg.step(t0 + Duration::from_secs(22), away, &balanced, 8_000, 0);
        assert_eq!(bg.final_bytes(), 4_000, "the end this release began with");
        assert_eq!(bg.allowed_bytes(t0 + Duration::from_secs(60)), Some(4_000));
        // …and the release time it began with (review E1): Custom over 30 s, then Eco (10 s) comes
        // into effect 5 s in; at 15 s the release is half-way, not finished.
        let slow = Policy::for_mode(MODE_CUSTOM, &CustomLimits { bg_release_s: 30, ..CustomLimits::BALANCED_COPY }, None, 20);
        let eco = Policy::for_mode(MODE_POWER_SAVER, &CustomLimits::BALANCED_COPY, None, 20);
        let mut bg = Background::new();
        let _ = bg.step(t0, away, &slow, 8_000, 0);
        let _ = bg.step(t0 + Duration::from_secs(20), away, &slow, 8_000, 0);
        let _ = bg.step(t0 + Duration::from_secs(25), away, &eco, 8_000, 0);
        assert_eq!(bg.allowed_bytes(t0 + Duration::from_secs(35)), Some(4_000), "the time this release began with");
    }

    /// Plan test 14's decision half. FALSIFIER: see `mode_ask`.
    #[test]
    fn the_speed_panel_asks_for_the_lightest_mode_that_allows_the_pick() {
        use ModeAsk::*;
        let (b, p, ps) = (MODE_BALANCED, MODE_PERFORMANCE, MODE_POWER_SAVER);
        // Within the limit, or no limit: commit.
        assert_eq!(mode_ask(20.0, 20.0, b, false, b, 20.0), None, "exactly at the limit commits");
        assert_eq!(mode_ask(12.0, 20.0, b, false, b, 20.0), None);
        assert_eq!(mode_ask(120.0, -1.0, p, false, p, 20.0), None, "Turbo has no limit: Max commits");
        // Above Balanced's: Performance.
        assert_eq!(mode_ask(30.0, 20.0, b, false, b, 20.0), Some(Switch { target: p }));
        assert_eq!(mode_ask(120.0, 20.0, b, false, b, 20.0), Some(Switch { target: p }));
        // Above a chosen Power saver's: Balanced when it allows the pick, else Performance.
        assert_eq!(mode_ask(20.0, 12.0, ps, false, ps, 20.0), Some(Switch { target: b }));
        assert_eq!(mode_ask(20.0, 12.0, ps, false, ps, 16.0), Some(Switch { target: p }), "a benchmark-limited Balanced");
        assert_eq!(mode_ask(30.0, 12.0, ps, false, ps, 20.0), Some(Switch { target: p }));
        // Power saver imposed by the battery: the saved mode, until the power source changes.
        assert_eq!(mode_ask(20.0, 12.0, ps, true, b, 20.0), Some(Hold { saved: b }));
        assert_eq!(mode_ask(30.0, 12.0, ps, true, p, 20.0), Some(Hold { saved: p }));
    }

    // ── 2026-10-27 (round 2b): CUSTOM ─────────────────────────────────────────────────────────────

    fn custom(fps: i32) -> CustomLimits {
        CustomLimits {
            fps,
            previews: (50, 7),
            sharp: (6, 3),
            zoomed: (20, 5),
            thumbs: ThumbScope::VisibleOnly,
            thumbs_mb: 1000,
            bg_keep: 25,
            bg_release_s: 30,
        }
    }

    fn cust(c: CustomLimits, median_ms: Option<f32>, user_fps: f32, bench: Option<f32>) -> EfficiencyLimits {
        mode_limits(MODE_CUSTOM, c, median_ms, W, user_fps, None, None, bench)
    }

    /// Round 2b plan test 1: **EACH OF CUSTOM'S NUMBERS REACHES THE LIMITS**, ahead and behind the
    /// right way round, and its speed follows owner answer 2 — a typed limit never above the machine's
    /// best, Unlimited Performance's (Turbo's) rule, and Balanced's own limit until the user picks.
    ///
    /// FALSIFIER (L28): read `c.previews` as (behind, ahead) and the keep row reddens; drop the
    /// benchmark term in `custom_ceiling` and the benchmarked row reddens with 90; let Unlimited take
    /// the measured arm and its row reddens with a finite ceiling.
    #[test]
    fn custom_maps_its_numbers_to_the_limits() {
        let l = cust(custom(30), None, 60.0, None);
        assert!(l.engaged && !l.quiet && l.mode == MODE_CUSTOM, "{l:?}");
        assert_eq!(l.keep, (50, 7), "previews kept ready, ahead then behind");
        assert_eq!(l.keep_count(), Some(50 + 7 + 5));
        assert_eq!(l.detail_keep, (6, 3), "sharp photos kept ready");
        assert_eq!(l.detail_zoom_max, (20, 5), "sharp photos while zoomed");
        assert_eq!(l.detail_bytes_max, u64::MAX, "Custom's counts are fitted to the ladder's budget alone");
        assert_eq!((l.thumbs, l.thumbs_max), (ThumbScope::VisibleOnly, crate::THUMB_CACHE_MAX));
        assert!(!l.settled_fill(), "Custom's kept-ready numbers are the most it prepares");
        assert!(at(MODE_BALANCED, None, 30.0, None).settled_fill() && EfficiencyLimits::RELEASED.settled_fill());
        assert!(!at(MODE_POWER_SAVER, None, 30.0, None).settled_fill());
        // A typed speed is the limit (Balanced's method at the user's speed)…
        assert_eq!((l.limit_fps, l.ceiling_fps, l.bound), (30.0, 30.0, LimitBound::ModeMax));
        // …never above this machine's measured best, never below the floor…
        assert_eq!(cust(custom(90), None, 120.0, Some(40.0)).limit_fps, 40.0, "the benchmark's best binds");
        assert_eq!(cust(custom(90), None, 120.0, None).limit_fps, 90.0, "without one, up to the panel's 120");
        assert_eq!(cust(custom(2), None, 30.0, None).limit_fps, EFFICIENCY_CEILING_FLOOR_FPS);
        // …and the live measurement lowers it, as in Balanced.
        let slow = cust(custom(30), Some(2_000.0), 60.0, None);
        assert!(slow.ceiling_fps < 30.0 && slow.bound == LimitBound::Measured, "{slow:?}");
        // UNLIMITED: no limit from the mode, all its workers, the whole kept window — inside Custom's
        // own windows, whatever the folder measures.
        let u = cust(custom(CUSTOM_FPS_UNLIMITED), Some(2_000.0), 60.0, Some(40.0));
        assert!(u.limit_fps.is_infinite() && u.ceiling_fps.is_infinite(), "{u:?}");
        assert_eq!(u.concurrency, W - 1, "every worker but the displayed photo's slot");
        assert_eq!((u.ahead, u.behind), u.keep, "decodes reach the whole kept window");
        assert_eq!(efficiency_scrub_cap(60.0, u), 60.0, "no speed taken away");
        assert!(!efficiency_binding(u, 120.0) && efficiency_rate_sentence(u, 120.0).is_empty());
        // Before the user picks a speed, Custom's is Balanced's own.
        for bench in [None, Some(24.0), Some(90.0)] {
            assert_eq!(
                cust(CustomLimits::BALANCED_COPY, None, 30.0, bench).limit_fps,
                at(MODE_BALANCED, None, 30.0, bench).limit_fps,
                "{bench:?}"
            );
        }
        // Only Custom reads the card: every other mode is the same whatever it says.
        for m in [MODE_PERFORMANCE, MODE_BALANCED, MODE_POWER_SAVER] {
            assert_eq!(
                mode_limits(m, custom(7), Some(80.0), W, 30.0, None, None, Some(50.0)),
                mode_limits(m, CustomLimits::BALANCED_COPY, Some(80.0), W, 30.0, None, None, Some(50.0)),
            );
        }
        // The log states Custom's numbers.
        let c = efficiency_limits_clause(u);
        for part in ["Custom", "keep=50+7", "sharp=6+3", "zoomed=20+5", "thumbs=visible only", "ceiling=none"] {
            assert!(c.contains(part), "{part}: {c}");
        }
        assert_eq!(mode_name(MODE_CUSTOM), "Custom");
        assert_eq!(mode_log_name(MODE_CUSTOM), "Custom");
    }

    /// Round 2b plan test 2 (L29): **TYPED NUMBERS LAND IN THEIR RANGES, AND THE WINDOWS NEVER ASK
    /// FOR MORE THAN THE CACHES HOLD.**
    ///
    /// FALSIFIER (L28): drop `clamped()` from `custom_typed` and the out-of-range rows redden with 900
    /// previews ahead; return `want` from `custom_detail_window` and the small-card row reddens with
    /// 32 + 8; drop the `.max(...)` over the zoomed window in `custom_detail_cache_cap` and the
    /// count-limit rows redden.
    #[test]
    fn custom_numbers_are_clamped_and_capacity_bound() {
        let wild = CustomLimits {
            fps: 500,
            previews: (900, 1),
            sharp: (40, 99),
            zoomed: (0, 50),
            thumbs: ThumbScope::Nearby,
            thumbs_mb: 5_000,
            bg_keep: 33,
            bg_release_s: 7,
        }
        .clamped();
        assert_eq!(wild.fps, CUSTOM_FPS_PANEL_MAX as i32);
        assert_eq!((wild.previews, wild.sharp, wild.zoomed), ((200, 2), (16, 8), (1, 8)));
        assert_eq!((wild.bg_keep, wild.bg_release_s), (0, 10), "not a stop: Balanced's");
        assert_eq!(wild.thumbs_mb, 2_000, "the whole folder's cap tops out at the hidden 2 GB");
        assert_eq!(CustomLimits { thumbs_mb: 3, ..wild }.clamped().thumbs_mb, 100, "…and starts at 100 MB");
        assert_eq!(CustomLimits { fps: -9, ..wild }.clamped().fps, CUSTOM_FPS_AS_BALANCED);
        // Typing: each row into its range, the speed to this machine's best; junk changes nothing.
        let c = CustomLimits::BALANCED_COPY;
        assert_eq!(custom_typed(c, 1, "900", None).map(|c| c.previews.0), Some(200));
        assert_eq!(custom_typed(c, 2, "1", None).map(|c| c.previews.1), Some(2));
        assert_eq!(custom_typed(c, 3, "0", None).map(|c| c.sharp.0), Some(0), "none ahead is a choice");
        assert_eq!(custom_typed(c, 6, " 8.6 ", None).map(|c| c.zoomed.1), Some(8));
        assert_eq!(custom_typed(c, 0, "90", Some(40.0)).map(|c| c.fps), Some(40), "held to this machine's best");
        assert_eq!(custom_typed(c, 7, "750", None).map(|c| c.thumbs_mb), Some(750), "a typed cap between the stops");
        assert_eq!(custom_typed(c, 7, "9000", None).map(|c| c.thumbs_mb), Some(2_000));
        assert_eq!(custom_typed(c, 7, "20", None).map(|c| c.thumbs_mb), Some(100));
        assert_eq!(custom_typed(c, 8, "20", None), None, "a row the card does not have");
        assert_eq!(custom_typed(c, 0, "3", None).map(|c| c.fps), Some(5), "the floor");
        assert_eq!(custom_typed(c, 0, "1e12", None).map(|c| c.fps), Some(120), "a huge number never wraps");
        assert_eq!(custom_typed(c, 1, "abc", None), None);
        assert_eq!(custom_typed(c, 1, "NaN", None), None);
        assert_eq!(custom_typed(c, 9, "5", None), None, "no such row");
        // The sharp windows fit the budget: at most frames − 1 with the photo on screen, ahead first.
        assert_eq!(custom_detail_window((32, 8), 160), (32, 8), "a big budget: the user's numbers");
        assert_eq!(custom_detail_window((32, 8), 6), (4, 0), "a budget of 6: 4 ahead, the photo, one slack");
        assert_eq!(custom_detail_window((0, 2), 12), (0, 2), "none ahead stays none");
        assert_eq!(custom_detail_window((8, 2), 1), (1, 0), "a window that asks ahead keeps one");
        // Every photo a window asks for lies inside the jump-away radius, so none is dropped as
        // "jumped away" and asked for again (review A1): behind wider than ahead included.
        for want in [(1, 2), (1, 4), (3, 4), (0, 2), (0, 0), (8, 1), (32, 8)] {
            let (a, b) = custom_detail_window(want, 160);
            let r = detail_jump_radius(a, b);
            assert!(a <= r && b <= r, "{want:?}: the window {a} + {b} within the radius {r}");
        }
        assert_eq!(detail_jump_radius(3, 1), 3, "ahead the wider: as before");
        // The cache's count limit holds both windows, and the want list's ceiling (what the tier may
        // ask for) is never below the window it asks for: retention and admission agree (2a's R2).
        let l = cust(CustomLimits { sharp: (16, 8), zoomed: (32, 8), ..c }, None, 30.0, None);
        let est: u64 = 50_000_000;
        for frames in [3usize, 6, 12, 40, 160] {
            let cap = custom_detail_cache_cap(l, frames);
            assert!(cap >= crate::DETAIL_CACHE_MAX);
            for want in [l.detail_keep, l.detail_zoom_max] {
                let (a, b) = custom_detail_window(want, frames);
                assert!(a + b + 2 <= cap, "{frames} frames: {a} + {b} within the count limit {cap}");
                let wanted = detail_wanted_cap(frames as u64 * est, est, cap, false);
                assert!(1 + a + b <= wanted, "{frames} frames: the want list ({wanted}) holds 1 + {a} + {b}");
            }
        }
        // Previews: a high count on a small card stays the card's window (a mode only narrows).
        let big = cust(CustomLimits { previews: (200, 64), ..c }, None, 30.0, None);
        assert_eq!(mode_window((20, 8), 0.75, big), (20, 8), "never wider than the card's own window");
        assert_eq!(mode_window((300, 100), 0.75, big), (200, 64));
        assert_eq!(mode_window((300, 100), 0.25, big), (64, 100), "browsing backwards, the lead flips");
    }

    /// Round 2b plan test 3 (L44): **A NEW INSTALL'S CUSTOM IS A COPY OF BALANCED, AND A SAVED CUSTOM
    /// COMES BACK AS SAVED.**
    ///
    /// FALSIFIER (L28): change a field of the Default without `BALANCED_COPY` and the first row
    /// reddens; drop the load-time clamp and the hand-edited row reddens.
    #[test]
    fn custom_starts_as_balanced_and_keeps_its_own_numbers() {
        assert_eq!(Settings::default().custom_limits(), CustomLimits::BALANCED_COPY);
        let old: Settings = serde_json::from_str(r#"{"modes_migrated_v1": true, "mode": 1}"#).unwrap();
        assert_eq!(normalize_loaded_settings(old).custom_limits(), CustomLimits::BALANCED_COPY, "a file from before round 2b");
        // The copy matches Balanced wherever the two are the same thing.
        let (cb, b) = (at(MODE_CUSTOM, None, 30.0, None), at(MODE_BALANCED, None, 30.0, None));
        assert_eq!(
            (cb.limit_fps, cb.ceiling_fps, cb.keep, cb.detail_keep, cb.thumbs, cb.thumbs_max),
            (b.limit_fps, b.ceiling_fps, b.keep, b.detail_keep, b.thumbs, b.thumbs_max)
        );
        assert_eq!((cb.concurrency, cb.ahead, cb.behind), (b.concurrency, b.ahead, b.behind));
        // A saved Custom round-trips, out-of-the-ordinary numbers and all.
        let mine = CustomLimits {
            fps: CUSTOM_FPS_UNLIMITED,
            previews: (80, 20),
            sharp: (0, 4),
            zoomed: (32, 8),
            thumbs: ThumbScope::VisibleOnly,
            thumbs_mb: 750,
            bg_keep: 50,
            bg_release_s: 0,
        };
        let mut s = Settings { mode: MODE_CUSTOM, ..Settings::default() };
        s.set_custom_limits(mine);
        let back = normalize_loaded_settings(serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap());
        assert_eq!((back.mode, back.custom_limits()), (MODE_CUSTOM, mine));
        // Hand-edited numbers land in range.
        let edited: Settings = serde_json::from_str(
            r#"{"modes_migrated_v1": true, "custom_previews_ahead": 900, "custom_bg_keep": 33, "custom_thumbs": 7, "custom_thumbs_mb": 9000}"#,
        )
        .unwrap();
        let edited = normalize_loaded_settings(edited);
        assert_eq!((edited.custom_previews_ahead, edited.custom_bg_keep, edited.custom_thumbs), (200, 0, 1));
        assert_eq!(edited.custom_thumbs_mb, 2_000);
        // A file from before the cap had a control starts it at 500 MB.
        let older = normalize_loaded_settings(serde_json::from_str(r#"{"modes_migrated_v1": true, "custom_thumbs": 2}"#).unwrap());
        assert_eq!(older.custom_thumbs_mb, 500);
        // On battery Eco is in effect over Custom; back on mains Custom returns.
        let dc = PowerSnapshot { source: PowerSource::Dc, saver: false };
        let ac = PowerSnapshot { source: PowerSource::Ac, saver: false };
        assert_eq!(
            mode_in_effect(MODE_CUSTOM, true, dc, false, false),
            ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Battery }
        );
        assert_eq!(mode_in_effect(MODE_CUSTOM, true, ac, false, false).mode, MODE_CUSTOM);
    }

    /// Round 2b plan test 5: **CUSTOM KEEPS THE SHARE ITS CARD SAYS AND RELEASES OVER ITS OWN TIME;
    /// "AT ONCE" RELEASES ON THE TICK THE RELEASE STARTS.**
    ///
    /// FALSIFIER (L28): keep `RAMP` for Custom and the at-once row reddens; map "Only the photos in
    /// use" to a card share and its row reddens.
    #[test]
    fn custom_background_keeps_its_share_and_releases_at_its_speed() {
        use background_memory::{Background, Observation, Policy, Target, RAMP};
        let c = CustomLimits::BALANCED_COPY;
        for (keep, target) in [
            (0, Target::RequestedOnly),
            (10, Target::CardShare(10)),
            (25, Target::CardShare(25)),
            (50, Target::CardShare(50)),
        ] {
            assert_eq!(Policy::for_mode(MODE_CUSTOM, &CustomLimits { bg_keep: keep, ..c }, None, 20).target, target);
        }
        for s in [0u32, 10, 30] {
            let p = Policy::for_mode(MODE_CUSTOM, &CustomLimits { bg_release_s: s, ..c }, None, 20);
            assert_eq!((p.ramp, p.wait), (Duration::from_secs(u64::from(s)), Duration::from_secs(20)), "the wait is the shared one");
        }
        // Another mode ignores Custom's card; FALCON_BACKGROUND_TIER still wins.
        let odd = CustomLimits { bg_keep: 50, bg_release_s: 0, ..c };
        assert_eq!(Policy::for_mode(MODE_BALANCED, &odd, None, 20), Policy::for_mode(MODE_BALANCED, &c, None, 20));
        assert_eq!(Policy::for_mode(MODE_PERFORMANCE, &odd, None, 20).ramp, RAMP);
        assert_eq!(Policy::for_mode(MODE_CUSTOM, &odd, Some(Target::RequestedOnly), 20).target, Target::RequestedOnly);
        // At once: the release is at its target on the tick it starts.
        let t0 = Instant::now();
        let away = Observation { active: Some(false), minimised: false };
        let at_once = Policy::for_mode(MODE_CUSTOM, &CustomLimits { bg_release_s: 0, ..c }, None, 20);
        let mut bg = Background::new();
        let _ = bg.step(t0, away, &at_once, 8_000, 1_000);
        let _ = bg.step(t0 + Duration::from_secs(21), away, &at_once, 8_000, 1_000);
        assert_eq!(bg.allowed_bytes(t0 + Duration::from_secs(21)), Some(1_000), "nothing to ramp");
        // Over 30 s it is half-way at 15 s.
        let slow = Policy::for_mode(MODE_CUSTOM, &CustomLimits { bg_release_s: 30, ..c }, None, 20);
        let mut bg = Background::new();
        let _ = bg.step(t0, away, &slow, 8_000, 0);
        let _ = bg.step(t0 + Duration::from_secs(20), away, &slow, 8_000, 0);
        assert_eq!(bg.allowed_bytes(t0 + Duration::from_secs(35)), Some(4_000));
    }

    /// Round 2b (owner answer 5 and its confirmation): **WHICH THUMBNAILS EACH MODE PREPARES.**
    ///
    /// FALSIFIER (L28): give Balanced `Nearby` and its row reddens; give Eco the whole folder and its
    /// row reddens (on battery, whole-folder preparation must stop); leave Turbo uncapped, or give
    /// Custom Balanced's fixed cap, and their cap rows redden (owner, 27 October).
    #[test]
    fn each_mode_prepares_its_thumbnails() {
        let r = EfficiencyLimits::RELEASED;
        assert_eq!((r.thumbs, r.thumbs_max), (ThumbScope::WholeFolder, WHOLE_FOLDER_THUMBS_MAX), "Turbo: within the hidden 2 GB");
        assert!(WHOLE_FOLDER_THUMBS_MAX as u64 * THUMB_BYTES_EST <= 2_000_000_000 && WHOLE_FOLDER_THUMBS_MAX > 11_000);
        const { assert!(WHOLE_FOLDER_THUMBS_MAX > 9_999, "above a camera's numbering") };
        let b = at(MODE_BALANCED, None, 30.0, None);
        assert_eq!((b.thumbs, b.thumbs_max), (ThumbScope::WholeFolder, WHOLE_FOLDER_THUMBS), "Balanced: about 500 MB");
        assert!(WHOLE_FOLDER_THUMBS as u64 * THUMB_BYTES_EST <= 500_000_000 && WHOLE_FOLDER_THUMBS > 2_800);
        let e = at(MODE_POWER_SAVER, None, 30.0, None);
        assert_eq!((e.thumbs, e.thumbs_max), (ThumbScope::Nearby, crate::THUMB_CACHE_MAX), "Eco: visible and nearby");
        for (scope, cap) in [
            (ThumbScope::VisibleOnly, crate::THUMB_CACHE_MAX),
            (ThumbScope::Nearby, crate::THUMB_CACHE_MAX),
            (ThumbScope::WholeFolder, WHOLE_FOLDER_THUMBS),
        ] {
            let l = cust(CustomLimits { thumbs: scope, ..CustomLimits::BALANCED_COPY }, None, 30.0, None);
            assert_eq!((l.thumbs, l.thumbs_max), (scope, cap), "Custom: its choice");
            assert_eq!(ThumbScope::from_index(scope.index()), scope);
        }
        // Custom's whole folder keeps its own cap: 500 MB to start, its top Turbo's hidden 2 GB.
        for (mb, cap) in [(250, 1_427), (500, WHOLE_FOLDER_THUMBS), (750, 4_283), (2_000, WHOLE_FOLDER_THUMBS_MAX)] {
            let l = cust(CustomLimits { thumbs_mb: mb, ..CustomLimits::BALANCED_COPY }, None, 30.0, None);
            assert_eq!(l.thumbs_max, cap, "Custom up to {mb} MB");
        }
        let nearby = cust(CustomLimits { thumbs: ThumbScope::Nearby, thumbs_mb: 2_000, ..CustomLimits::BALANCED_COPY }, None, 30.0, None);
        assert_eq!(nearby.thumbs_max, crate::THUMB_CACHE_MAX, "the cap is the whole folder's only");
        assert_eq!(whole_folder_thumbs_in(9_000), WHOLE_FOLDER_THUMBS_MAX, "nothing above the hidden cap");
        assert_eq!(ThumbScope::from_index(9), ThumbScope::Nearby);
    }

    /// v0.9.60 (W2-4): the adapter preference. The Windows row is the PIN — `on_battery` is a
    /// compile-time false there, so this asserts the exact behaviour every prior build had.
    /// FALSIFIER: drop the `on_battery` arm → `assert_eq!(power_pref_choice(false, true),
    /// PowerPrefChoice::LowPower)` reddens; make the battery arm unconditional → the
    /// `(false, false)` HighPerformance row (the Windows pin) reddens.
    ///
    /// v0.9.61 (J7): THE `env_set = true` ROWS ARE UNREACHABLE IN PRODUCTION, and are kept only
    /// with that said out loud. The sole caller is `main::default_power_pref`, which is the
    /// `unwrap_or_else` arm of wgpu's own `PowerPreference::from_env()` — so it runs only when the
    /// env said nothing, and passes a literal `false`. The `EnvOverride` variant therefore describes
    /// a precedence that is enforced one level up, by wgpu, not by this fn. The rows below pin the
    /// variant's shape against the day the call site stops hardcoding that `false`; they are NOT
    /// evidence that the override works today, and reading them as coverage of the env path would
    /// be reading them wrong.
    #[test]
    fn power_preference_follows_the_power_source_but_never_overrides_the_user() {
        assert_eq!(power_pref_choice(false, false), PowerPrefChoice::HighPerformance);
        assert_eq!(power_pref_choice(false, true), PowerPrefChoice::LowPower);
        // UNREACHABLE TODAY (see the note above): the call site passes `env_set: false` always.
        assert_eq!(power_pref_choice(true, false), PowerPrefChoice::EnvOverride);
        assert_eq!(power_pref_choice(true, true), PowerPrefChoice::EnvOverride);
    }
}

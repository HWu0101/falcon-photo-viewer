//! Tests of `gpu_bench.rs`, mounted from it as `tests`: the backend memo, the benchmark's honesty and its math.
use super::*;

#[cfg(test)]
mod backend_memo_tests {
    use super::*;

    #[test]
    fn parse_env_normalises() {
        assert_eq!(parse_backend_env(None), BackendEnv::Unset);
        assert_eq!(parse_backend_env(Some("")), BackendEnv::Unset);
        assert_eq!(parse_backend_env(Some("   ")), BackendEnv::Unset);
        assert_eq!(parse_backend_env(Some("auto")), BackendEnv::Auto);
        assert_eq!(parse_backend_env(Some("AUTO")), BackendEnv::Auto);
        assert_eq!(parse_backend_env(Some("  Auto ")), BackendEnv::Auto);
        assert_eq!(parse_backend_env(Some("vulkan")), BackendEnv::Forced("vulkan".into()));
        assert_eq!(parse_backend_env(Some("dx12")), BackendEnv::Forced("dx12".into()));
    }

    #[test]
    fn precedence_env_beats_override_and_memo() {
        // v0.8.43: a concrete env override wins over BOTH the UI override and the memo, and never touches
        // either (EnvForced). Precedence is env > override > memo > organic.
        assert_eq!(
            plan_backend(&BackendEnv::Forced("vulkan".into()), "dx12", "gl"),
            BackendPlan::EnvForced("vulkan".into())
        );
    }

    #[test]
    fn precedence_auto_clears_and_detects() {
        // auto is the reset path: organic + clear, regardless of the override OR the memo (auto clears both;
        // main + the UI callback drop the override/memo up front on the auto reset).
        assert_eq!(plan_backend(&BackendEnv::Auto, "", "vulkan"), BackendPlan::Organic { clear_memo: true });
        assert_eq!(plan_backend(&BackendEnv::Auto, "dx12", "vulkan"), BackendPlan::Organic { clear_memo: true });
        assert_eq!(plan_backend(&BackendEnv::Auto, "", ""), BackendPlan::Organic { clear_memo: true });
    }

    #[test]
    fn precedence_override_beats_memo() {
        // v0.8.43: a UI override (env unset) outranks the memo → Pinned, memo untouched
        assert_eq!(plan_backend(&BackendEnv::Unset, "vulkan", "dx12"), BackendPlan::Pinned("vulkan".into()));
        assert_eq!(plan_backend(&BackendEnv::Unset, "  dx12 ", "vulkan"), BackendPlan::Pinned("dx12".into()));
        // an empty/whitespace override falls through to the memo
        assert_eq!(plan_backend(&BackendEnv::Unset, "   ", "vulkan"), BackendPlan::Memoized("vulkan".into()));
    }

    #[test]
    fn precedence_memo_then_organic() {
        // a memo is used when no env AND no override is set
        assert_eq!(plan_backend(&BackendEnv::Unset, "", "vulkan"), BackendPlan::Memoized("vulkan".into()));
        assert_eq!(plan_backend(&BackendEnv::Unset, "", "  dx12 "), BackendPlan::Memoized("dx12".into()));
        // no env + no override + no memo (empty or whitespace) → organic, no clear
        assert_eq!(plan_backend(&BackendEnv::Unset, "", ""), BackendPlan::Organic { clear_memo: false });
        assert_eq!(plan_backend(&BackendEnv::Unset, "  ", "   "), BackendPlan::Organic { clear_memo: false });
    }

    #[test]
    fn outcome_memo_fallback_and_refresh() {
        // memoized backend fails to init → retry organic + write a fresh memo (never bricks)
        assert_eq!(
            select_outcome(&BackendPlan::Memoized("vulkan".into()), false),
            SelectOutcome { retry_organic: true, memo_write: MemoWrite::Full }
        );
        // memoized backend works → keep it, only refresh the adapter name
        assert_eq!(
            select_outcome(&BackendPlan::Memoized("vulkan".into()), true),
            SelectOutcome { retry_organic: false, memo_write: MemoWrite::RefreshAdapter }
        );
        // organic success → write the memo; env-forced → never touch it
        assert_eq!(
            select_outcome(&BackendPlan::Organic { clear_memo: false }, true),
            SelectOutcome { retry_organic: false, memo_write: MemoWrite::Full }
        );
        assert_eq!(
            select_outcome(&BackendPlan::EnvForced("dx12".into()), true),
            SelectOutcome { retry_organic: false, memo_write: MemoWrite::Skip }
        );
        // v0.8.43: a working UI pin leaves the memo alone (Skip); a dead pin re-tunes (never bricks) and the
        // re-tune records its own winner (Full).
        assert_eq!(
            select_outcome(&BackendPlan::Pinned("vulkan".into()), true),
            SelectOutcome { retry_organic: false, memo_write: MemoWrite::Skip }
        );
        assert_eq!(
            select_outcome(&BackendPlan::Pinned("vulkan".into()), false),
            SelectOutcome { retry_organic: true, memo_write: MemoWrite::Full }
        );
    }

    #[test]
    fn pick_fastest_min_skip_and_ties() {
        use super::{pick_fastest_backend, BackendProbe};
        let p = |t: &str, m: Option<u128>| BackendProbe { token: t.into(), millis: m };
        // the minimum wins; a None candidate is skipped
        assert_eq!(
            pick_fastest_backend(&[p("vulkan", Some(172)), p("dx12", Some(2580))]),
            Some("vulkan".into())
        );
        assert_eq!(
            pick_fastest_backend(&[p("vulkan", Some(3000)), p("dx12", Some(2580))]),
            Some("dx12".into())
        );
        // a no-adapter (None) candidate never wins even if it is "faster" (it did nothing)
        assert_eq!(
            pick_fastest_backend(&[p("vulkan", None), p("dx12", Some(2580))]),
            Some("dx12".into())
        );
        // a single surviving candidate is the pick
        assert_eq!(pick_fastest_backend(&[p("vulkan", Some(400))]), Some("vulkan".into()));
        // ALL failed → None (the caller falls back to all-backends organic)
        assert_eq!(pick_fastest_backend(&[p("vulkan", None), p("dx12", None)]), None);
        assert_eq!(pick_fastest_backend(&[]), None);
        // a tie resolves to the FIRST candidate in list order (Vulkan before DX12 — the organic default)
        assert_eq!(
            pick_fastest_backend(&[p("vulkan", Some(300)), p("dx12", Some(300))]),
            Some("vulkan".into())
        );
    }

    #[test]
    fn timing_table_formats_hits_and_skips() {
        use super::{format_backend_timings, BackendProbe};
        let p = |t: &str, m: Option<u128>| BackendProbe { token: t.into(), millis: m };
        assert_eq!(
            format_backend_timings(&[p("vulkan", Some(172)), p("dx12", Some(2580))]),
            "vulkan=172ms dx12=2580ms"
        );
        assert_eq!(
            format_backend_timings(&[p("vulkan", Some(172)), p("dx12", None)]),
            "vulkan=172ms (dx12: no adapter)"
        );
        assert_eq!(format_backend_timings(&[]), "");
    }

    #[test]
    fn override_sel_roundtrips_both_ways() {
        use super::{override_to_sel, sel_to_override};
        assert_eq!(override_to_sel(&None), 0);
        assert_eq!(override_to_sel(&Some("vulkan".into())), 1);
        assert_eq!(override_to_sel(&Some(" dx12 ".into())), 2);
        assert_eq!(override_to_sel(&Some("nonsense".into())), 0); // corrupt pin reads as Auto
        assert_eq!(sel_to_override(0), None);
        assert_eq!(sel_to_override(1), Some("vulkan".into()));
        assert_eq!(sel_to_override(2), Some("dx12".into()));
        assert_eq!(sel_to_override(99), None); // out-of-range → Auto
        // the inverse holds for the three live values
        for sel in [0, 1, 2] {
            assert_eq!(override_to_sel(&sel_to_override(sel)), sel);
        }
    }

    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn override_and_timings_default_and_roundtrip() {
        // absent keys (pre-v0.8.43 settings.json) → None / "" via the container serde(default)
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.gpu_backend_override, None);
        assert_eq!(s.gpu_backend_timings, "");
        // a saved override + timings round-trip through the settings JSON
        let mut s2 = Settings::default();
        s2.gpu_backend_override = Some("dx12".into());
        s2.gpu_backend_timings = "vulkan=172ms dx12=2580ms".into();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back.gpu_backend_override, Some("dx12".into()));
        assert_eq!(back.gpu_backend_timings, "vulkan=172ms dx12=2580ms");
    }

    #[test]
    fn timings_ride_the_choke_point() {
        // v0.8.43: the timing table is boot-scoped like the memo — a Settings built WITHOUT it must still
        // serialise WITH it when a live memo carries one (the same guarantee as backend/adapter).
        let memo_less = Settings::default();
        assert_eq!(memo_less.gpu_backend_timings, "", "the input is genuinely timings-less");
        let live = GpuMemo {
            backend: "vulkan".into(),
            adapter: "Intel(R) Arc(TM) 140V GPU".into(),
            timings: "vulkan=172ms dx12=2580ms".into(),
        };
        let bytes = settings_payload(&memo_less, &live).expect("serialise");
        let back: Settings = serde_json::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(back.gpu_backend_timings, "vulkan=172ms dx12=2580ms");
        assert_eq!(back.gpu_backend, "vulkan");
    }

    #[test]
    fn token_maps_to_backends_and_round_trips() {
        // unknown / empty tokens are None so a corrupt memo can't constrain the instance
        assert_eq!(backends_for_token(""), None);
        assert_eq!(backends_for_token("nonsense"), None);
        // known tokens map to the single-backend set
        assert_eq!(backends_for_token("vulkan"), Some(wgpu::Backends::VULKAN));
        assert_eq!(backends_for_token("dx12"), Some(wgpu::Backends::DX12));
        assert_eq!(backends_for_token("d3d12"), Some(wgpu::Backends::DX12)); // wgpu alias
        assert_eq!(backends_for_token("gl"), Some(wgpu::Backends::GL));
        assert_eq!(backends_for_token("metal"), Some(wgpu::Backends::METAL));
        // the write side persists `Backend::to_str()`; the read side must accept exactly that vocabulary
        for be in [wgpu::Backend::Vulkan, wgpu::Backend::Dx12, wgpu::Backend::Gl, wgpu::Backend::Metal] {
            assert_eq!(
                backends_for_token(be.to_str()),
                Some(wgpu::Backends::from(be)),
                "memo write→read round-trip for {be:?}"
            );
        }
    }

    /// v0.9.21 (item 5): the Windows-era-memo migration predicate. Only a macOS boot ever discards;
    /// it discards on a vulkan/dx12 memoized BACKEND or a timing table that mentions them; a clean
    /// Metal memo (or an empty first-boot one) always survives.
    #[test]
    fn stale_foreign_memo_predicate() {
        // Windows: never discards, whatever is persisted.
        assert!(!stale_foreign_backend_memo("vulkan", "vulkan=172ms dx12=2580ms", false));
        // macOS: a Windows-era backend token or timing table trips it…
        assert!(stale_foreign_backend_memo("vulkan", "", true));
        assert!(stale_foreign_backend_memo("dx12", "", true));
        assert!(stale_foreign_backend_memo("", "vulkan=172ms dx12=2580ms", true));
        assert!(stale_foreign_backend_memo("", "(vulkan: no adapter) (dx12: no adapter)", true));
        // …but a clean Metal memo / an empty first boot survives.
        assert!(!stale_foreign_backend_memo("metal", "metal=41ms", true));
        assert!(!stale_foreign_backend_memo("", "", true));
    }

    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn memo_setting_defaults_and_roundtrips() {
        // absent keys (pre-v0.8.39 settings.json) → the container serde(default) fills empty strings
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.gpu_backend, "");
        assert_eq!(s.gpu_adapter, "");
        // a saved memo round-trips through the settings JSON
        let mut s2 = Settings::default();
        s2.gpu_backend = "vulkan".into();
        s2.gpu_adapter = "Intel(R) Arc(TM) 140V GPU".into();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back.gpu_backend, "vulkan");
        assert_eq!(back.gpu_adapter, "Intel(R) Arc(TM) 140V GPU");
    }

    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn no_save_path_drops_a_live_memo() {
        // The structural guarantee: for ANY settings value a caller might hand the choke point — a default,
        // a hand-built one already carrying a STALE/foreign memo, one with an unrelated toggle flipped —
        // stamping with a live memo yields memo-present JSON. Memo-less output is impossible while a memo
        // is live, no matter how the Settings was built.
        let live = GpuMemo { backend: "dx12".into(), adapter: "NVIDIA GeForce RTX 5080".into(), ..Default::default() };
        let mut stale = Settings::default();
        stale.gpu_backend = "gl".into(); // a stale memo the caller wrongly carried
        stale.gpu_adapter = "stale-adapter".into();
        let mut toggled = Settings::default();
        toggled.dev_hud = !toggled.dev_hud; // an unrelated setting changed (the "regular save" trigger)
        for candidate in [Settings::default(), stale, toggled] {
            let bytes = settings_payload(&candidate, &live).expect("serialise");
            let back: Settings = serde_json::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
            assert_eq!(back.gpu_backend, "dx12", "the live memo always wins at the choke point");
            assert_eq!(back.gpu_adapter, "NVIDIA GeForce RTX 5080");
        }
    }

}

#[cfg(test)]
mod bench_honesty_tests {
    use super::*;

    /// v0.9.60 (W2-5c): the source-format label. One format when it dominates, an honest mixture
    /// when it does not, "RAW" for the shots whose finished image is an embedded preview.
    /// FALSIFIER: drop the 80% test (always return the top label) and the mixed row reddens;
    /// remove the `None → RAW` mapping and the RAW row reddens.
    #[test]
    fn bench_format_label_names_the_lane_or_says_it_is_mixed() {
        let jpg = |n| vec![Some("JPG".to_string()); n];
        assert_eq!(bench_format_label(&jpg(10)), "JPG");
        assert_eq!(bench_format_label(&[]), "", "nothing sampled → claim nothing");
        assert_eq!(bench_format_label(&[None, None, None]), "RAW");
        // 9 JPG + 1 HEIC = 90% → named for the lane it really is.
        let mut mostly = jpg(9);
        mostly.push(Some("heic".to_string()));
        assert_eq!(bench_format_label(&mostly), "JPG", "case-folded and dominant");
        // 6 + 4 = 60% → the label must not pick a side.
        let mut mixed = jpg(6);
        mixed.extend(vec![Some("HEIC".to_string()); 4]);
        assert_eq!(bench_format_label(&mixed), "mixed (JPG + HEIC)");
    }

    // ── v1.0 MERGE [A-4] / owner default L3: A ROW RETIRED WITH ITS SUBJECT. ────────────────
    // `the_battery_leaf_needs_more_than_one_gpu_to_have_anything_to_say` pinned
    // `battery_leaf_earns_its_place`, the v0.9.62 suppression predicate for the branch's
    // boot-latched battery-saver leaf. The leaf retired (the trunk's LIVE efficiency posture is the
    // one mechanism, and the owner ruled ONE leaf), so the predicate retired with it and there is
    // nothing left for this row to falsify. What A-4 leaves UNCHANGED is the mac low-power ADAPTER
    // pick: boot-only, and on a single-adapter machine — every Apple-silicon Mac — asking for the
    // low-power adapter selects nothing at all, which is why nothing in the UI reports it.

    /// v0.9.60 (W2-5c): the provenance tail. THE WINDOWS PIN — empty on every input, so the result
    /// row's bytes there are exactly what they were before this wave.
    ///
    /// v0.9.61 (J4): parameterised for the same reason as the row above — a Mac CI run used to skip
    /// the byte-identity pin entirely, which is the one assert that exists to protect the other
    /// trunk. FALSIFIERS (assert granularity): drop the `!is_mac` early return →
    /// `assert_eq!(bench_provenance_tail_for(false, "JPG", true, 10), "")` reddens; drop the
    /// `pool_w > 0` guard → the `"HEIC source, warm cache; full-res on CPU"` row reddens with a
    /// "measured at pool width 0" clause; drop the `src_fmt.is_empty() && pool_w == 0` early return
    /// → the empty-record row reddens with a bare "full-res on CPU".
    #[test]
    fn the_provenance_tail_is_macos_only_and_omits_what_it_does_not_know() {
        // macOS: it says what it measured.
        assert_eq!(
            bench_provenance_tail_for(true, "JPG", true, 10, false, 0),
            " · JPG source, warm cache; full-res on Image I/O; measured at pool width 10"
        );
        // A record from before this wave states only what it has.
        assert_eq!(bench_provenance_tail_for(true, "", false, 0, false, 0), "");
        assert_eq!(
            bench_provenance_tail_for(true, "HEIC", false, 0, false, 0),
            " · HEIC source, warm cache; full-res on CPU"
        );
        // v0.9.62 (B2.4 / D-Y2): a SYNTHETIC run names what it really decoded. The FORMAT stays in
        // the sentence — the JPEG fact is precisely why the run cannot speak for a HEIC lane.
        assert_eq!(
            bench_provenance_tail_for(true, "JPG", true, 10, true, 45),
            " · generated 45 MP JPG test images, warm cache; full-res on Image I/O; measured at pool width 10",
            "a generated run may not be described as a JPG SOURCE"
        );
        // …and a synthetic record with no MP recorded claims no MP.
        assert_eq!(
            bench_provenance_tail_for(true, "JPG", false, 0, true, 0),
            " · generated JPG test images, warm cache; full-res on CPU"
        );
        // Windows: empty on every input — the result row's bytes are what they always were.
        assert_eq!(bench_provenance_tail_for(false, "JPG", true, 10, false, 0), "", "Windows row is byte-identical");
        assert_eq!(bench_provenance_tail_for(false, "", true, 8, false, 0), "");
        assert_eq!(bench_provenance_tail_for(false, "HEIC", false, 3, false, 0), "");
        assert_eq!(bench_provenance_tail_for(false, "JPG", true, 10, true, 45), "", "…synthetic included");
        // …and the shipping wrapper hands it the host's own platform.
        assert_eq!(
            bench_provenance_tail("JPG", true, 10, false, 0),
            bench_provenance_tail_for(cfg!(target_os = "macos"), "JPG", true, 10, false, 0)
        );
    }
}

#[cfg(test)]
mod bench_math_tests {
    use super::*;
    #[test]
    fn mp_to_long_side_matches_known_bodies() {
        assert_eq!(mp_to_long_side(45), 8216); // R5 II: 8192×5464 ≈ 45 MP
        assert_eq!(mp_to_long_side(24), 6000); // 6000×4000 is exactly 24 MP
        assert_eq!(mp_to_long_side(0), 1225); // degenerate input floors at 1 MP
    }
    #[test]
    fn tiers_bracket_the_screen() {
        assert_eq!(bench_tiers(8192, 3840), (2048, 4096)); // 4K screen: super one stop above it
        assert_eq!(bench_tiers(8192, 5120), (4096, 8192)); // the SAME image supers at native on 5K
        assert_eq!(bench_tiers(8192, 1920), (1024, 2048)); // FHD: two stops down
        assert_eq!(bench_tiers(6000, 3840), (3000, 6000)); // 24 MP on 4K: native brackets already
        assert_eq!(bench_tiers(4000, 5120), (2000, 4000)); // image below the screen → native super
    }
    #[test]
    fn sustained_selection() {
        // Isolated = min(decode, upload); a 0 (unavailable) upload probe is non-binding.
        assert_eq!(iso_sustained(56, 258), 56); // decode binds
        assert_eq!(iso_sustained(56, 40), 40); // upload binds
        assert_eq!(iso_sustained(56, 0), 56); // probe unavailable → decode stands
        // Browse = the mixed number, clamped to the isolated ceiling; 0 mixed → the ceiling.
        assert_eq!(browse_sustained(41, 56, 258), 41); // mixed below the ceiling → mixed
        assert_eq!(browse_sustained(60, 56, 258), 56); // noise above the ceiling → clamped down
        assert_eq!(browse_sustained(0, 56, 258), 56); // mixed unavailable → isolated ceiling
        assert_eq!(browse_sustained(30, 56, 0), 30); // upload probe gone, mixed still binds
        assert_eq!(browse_sustained(50, 56, 40), 40); // upload is the ceiling; mixed clamps to it
    }
    #[test]
    fn recommendation_picks_tier_and_stop() {
        // v0.8.67 (D): the welcome card. Super sustains 20+ → Supersample + the largest stop ≤ it.
        assert_eq!(bench_recommendation(104, 69, 8216, 3840), (30, true, 4108)); // the dev box: super 69 → 30-stop
        assert_eq!(bench_recommendation(104, 120, 8216, 3840), (120, true, 4108)); // true 120 → Max
        assert_eq!(bench_recommendation(104, 121, 8216, 3840), (120, true, 4108));
        // Super below the 20-mid-stop → fall back to Subsample (its res + its rate pick the stop).
        assert_eq!(bench_recommendation(50, 12, 8216, 3840), (30, false, 2054));
        assert_eq!(bench_recommendation(4, 3, 8216, 3840), (5, false, 2054)); // floor at the 5 stop
        assert_eq!(bench_recommendation(20, 19, 8216, 3840), (20, false, 2054)); // boundary: 19 < 20 → sub
        assert_eq!(bench_recommendation(19, 20, 8216, 3840), (20, true, 4108)); // boundary: 20 → super
        // Text composition (slint strings can't interpolate — Rust owns the line).
        assert_eq!(bench_rec_text(104, 69, 8216, 3840).as_str(), "Browse at 30 photos/s, sharper preview 4108 px");
        assert_eq!(bench_rec_text(50, 12, 8216, 3840).as_str(), "Browse at 30 photos/s, faster preview 2054 px");
        assert_eq!(bench_rec_text(200, 150, 8216, 3840).as_str(), "Browse at maximum speed, sharper preview 4108 px");
    }

    /// v0.8.174 (F1): THE ABORT. The signal is process-global by design (the readers are the bench
    /// worker, the upload thread and eighteen pool threads, and the route between them is a `fn`
    /// with no shared handle), so the whole rig lives in ONE test function — two functions racing
    /// on the same latch would be a flake, and no other row in the suite touches it.
    ///
    /// FALSIFIER: delete the `bench_oom_fired()` check inside `bench_probe_ms` and the first
    /// assertion reddens — the loop runs all 8 iterations against a device that has said no, which
    /// is precisely the 08-07 failure (13 `Texture … is invalid` errors in 3 ms, with ≥14
    /// iterations still to come).
    #[test]
    fn the_oom_latch_aborts_a_probe_and_answers_non_binding() {
        bench_oom_arm();
        assert!(!bench_oom_fired(), "arming clears it — the only thing that does (L43)");

        // The clean run: every iteration executes and the answer is a real, binding number.
        let mut ran = 0usize;
        let ms = bench_probe_ms(6, || {
            ran += 1;
            std::thread::sleep(std::time::Duration::from_millis(1)); // a measurable window
        });
        assert_eq!(ran, 6, "no signal → the whole loop runs");
        assert!(ms > 0.0, "…and answers its elapsed ms (got {ms})");
        assert!(bench_upload_fps(6, ms) > 0, "a positive ms is a BINDING upload number");

        // The aborted run: the latch is raised mid-loop (as the uncaptured handler would) and the
        // very next iteration is not entered.
        let mut ran = 0usize;
        let ms = bench_probe_ms(8, || {
            ran += 1;
            if ran == 3 {
                bench_oom_signal(); // ← the handler's call, from the device's own thread
            }
        });
        assert_eq!(ran, 3, "the loop breaks at the first iteration after the signal");
        assert_eq!(ms, 0.0, "an aborted probe answers 0.0");
        // …and 0.0 is the EXISTING non-binding shape, end to end: 0 fps → the tier reports its
        // decode rate rather than a number measured through an OOM.
        assert_eq!(bench_upload_fps(8, ms), 0, "0.0 ms → a non-binding 0 fps");
        assert_eq!(iso_sustained(11, 0), 11, "…so the Full tier falls back to its decode rate");
        assert_eq!(browse_sustained(0, 47, 0), 47, "…and so do sub/super");

        // The ONE line: the first observer logs and names its stage; every later one is silent.
        assert!(bench_oom_report("the 8216 px upload probe"), "the first observation reports");
        assert!(!bench_oom_report("the 4108 px mixed browse-load stage"), "later ones are silent");

        // A probe that starts AFTER the abort never runs at all.
        let mut ran = 0usize;
        let ms = bench_probe_ms(5, || ran += 1);
        assert_eq!((ran, ms), (0, 0.0), "a later tier is refused before its first iteration");

        bench_oom_arm();
        assert!(!bench_oom_fired(), "the next run starts clean…");
        assert!(!bench_oom_report("the 2054 px upload probe"), "…including the report latch");
    }

    /// v0.8.174 (F2): the two clamps and the sentence that keeps the Full number honest.
    ///
    /// FALSIFIERS: answer `w` from `bench_probe_long` and the laptop row reddens (a 180 MB ask on a
    /// box whose largest real upload is 17.5 MB); put the bare `800.0` back in `bench_probe_count`
    /// and the budget-bound row reddens; return the note unconditionally and the unclamped row
    /// reddens (a caption on a machine that clamped nothing).
    #[test]
    fn the_probe_asks_are_clamped_to_this_box() {
        // (a) the FULL probe's frame. The failing laptop: detail_cap == roi_base == 2560.
        assert_eq!(bench_probe_long(8216, 2560), 2560, "8216 → the box's ceiling (180 MB → 17.5 MB)");
        assert_eq!(bench_probe_long(8216, 8192), 8192, "a capable card still clamps at ITS ceiling");
        assert_eq!(bench_probe_long(6000, 8192), 6000, "cap above the image → nothing to clamp");
        assert_eq!(bench_probe_long(8216, 0), 1, "the ≥1 guard, mirroring the mixed stage's");

        // (b) the CUMULATIVE staging target = min(800 MB, this card's detail budget).
        assert_eq!(bench_probe_count(180.0, 4_000_000_000), 4, "800/180 = 4.4 → the floor of 4");
        assert_eq!(bench_probe_count(17.5, 4_000_000_000), 40, "800/17.5 = 45.7 → the ceiling of 40");
        assert_eq!(bench_probe_count(17.5, 400_000_000), 23, "the BUDGET binds: 400/17.5 ≈ 23");
        assert_eq!(bench_probe_count(50.0, 400_000_000), 8, "…and it binds at every frame size");
        assert_eq!(bench_probe_count(0.4, 180_000_000), 40, "a tiny tier still stops at 40");

        // (c) HONESTY: a clamped Full tier says so; an unclamped one says nothing.
        let note = bench_clamp_note(8216, 2560);
        assert!(note.contains("8216") && note.contains("2560"), "both sizes are named: {note}");
        assert_eq!(bench_clamp_note(8216, 8216).as_str(), "", "nothing clamped → nothing said");
        assert_eq!(bench_clamp_note(6000, 8192).as_str(), "", "a probe at/above the image is silent");
        assert_eq!(bench_clamp_note(8216, 0).as_str(), "", "a pre-v0.8.174 record records no probe size");
    }
}

//! Tests of `publish_gate.rs`, mounted from it as `tests`: the publish gate and its holds.
use super::*;

#[cfg(test)]
mod v0_8_167_fix_wave_tests {
    use super::*;

    /// **THE LATCH FIX (audit ruling 2a), as a differential.**
    ///
    /// v0.8.166 answered `YuvConvert::convert`'s per-frame `Err` by storing `false` into
    /// `yuv_enabled` — the SESSION's arm for the fused YUV path — so one over-limit panorama took
    /// the fused publish away from every ordinary JPEG that followed it, for the life of the
    /// process, with nothing to un-set it (L43). The refusal is now remembered against the FILE.
    ///
    /// The rows that matter are the two that separate the fix from the defect: the NEIGHBOUR must
    /// still be offered the fused path, and a FOLDER SWAP must forget.
    ///
    /// FALSIFIER (L28, and this is the RED-FIRST one — it was RUN): make `yuv_refused` answer
    /// `!set.is_empty()` (i.e. any refusal refuses everything — the session latch expressed in this
    /// memo's own terms) and the neighbour row reddens; drop the generation from the key and the
    /// swap row reddens.
    #[test]
    fn a_refused_frame_does_not_disarm_the_fused_path_for_its_neighbours() {
        // A generation nothing else in this suite uses, so the process-wide memo cannot be read
        // out from under this row by a sibling.
        let g = 0x5167_0001u64;
        assert!(!yuv_refused(g, 4, YuvRequest::Detail(3)), "a fresh folder has refused nothing");
        note_yuv_refused(g, 4, YuvRequest::Detail(3));
        assert!(!yuv_refused(g, 4, YuvRequest::Zoom));
        assert!(!yuv_refused(g, 4, YuvRequest::Detail(4)));
        assert!(yuv_refused(g, 4, YuvRequest::Detail(3)), "…and the refused shot is remembered, so its retry goes RGBA");
        assert!(
            !yuv_refused(g, 5, YuvRequest::Detail(3)),
            "THE FIX: the NEXT shot still gets the fused path — a per-frame refusal is not a \
             session-wide degradation"
        );
        assert!(
            !yuv_refused(g + 1, 4, YuvRequest::Detail(3)),
            "…and a folder swap forgets: the same index in a new folder is a different photograph"
        );
    }

    /// **THE DERIVE RESTORE (audit ruling 2b), as a differential.**
    ///
    /// Two claims, one row each, because they fail in opposite directions.
    ///
    /// (1) A GPU-COLOURED MASTER IS DERIVABLE. v0.8.165's fifth guard refused, which on a HEIC
    /// folder — the only folder that HAS a gpu-colour arm — meant every shot the user stopped on
    /// banked no scrub frame at all, because the tick had already suppressed that shot's fast
    /// decode expecting the derive.
    ///
    /// (2) …AND IT IS STAMPED ALREADY-MANAGED. That is what makes (1) safe: the upload converts
    /// when `d.gamut != dst`, so stamping the file's source gamut on pixels the assembly device
    /// already converted would run the transform TWICE — a visible colour defect on exactly the
    /// owner's configuration (a Display-P3 iPhone HEIC on his Custom profile).
    ///
    /// FALSIFIER (L28), and v0.8.168 (F3) CORRECTS WHAT IT CLAIMS, because the v0.8.167 wording
    /// named a falsifier that cannot be run and a row that could not have caught the regression it
    /// was written for.
    ///
    ///   * ROW (1) IS A TRUTH TABLE over `derive_admits`' three real parameters — all eight
    ///     combinations, so the function's shape is pinned rather than sampled. (v0.8.167 asserted
    ///     the SAME call twice with the same three arguments and called the second one "the
    ///     GPU-coloured master", which asserted nothing: colour is not a parameter of this
    ///     function, which is the whole point. Its stated falsifier — "put the `heic_gpu_color`
    ///     term back into `derive_admits`" — is a COMPILE ERROR (arity), not a red run.)
    ///     A RUNNABLE falsifier: make the body `derive && !raw` (drop the YUV term) or `!raw &&
    ///     !yuv_payload` (drop the suppression term) and the corresponding rows redden.
    ///   * WHAT THIS TIER CANNOT SEE, said plainly: the realistic regression is not in this
    ///     function at all — it is `&& !heic_gpu_color` reappearing at the CALL SITE
    ///     (`window_render.rs`, the detail worker's derive hand-off), where the fifth guard lived. That
    ///     expression sits inside a ~400-line closure on the detail worker's thread, reading a
    ///     dozen captured locals; there is no cheap seam a unit row can hold it by, and this row
    ///     would stay GREEN through it. The standing evidence for that half is the boot A/B on
    ///     `testkit\heic` — `fast #0 derived from the full-res frame: WxH in N ms` appears on a
    ///     gpu-colour folder, and disappears the moment the term comes back. Every release build
    ///     of this app runs that check (the boot-verify), which is why it is named here rather
    ///     than left implicit.
    ///   * ROW (2)'s falsifier is runnable and was RUN: make `derived_frame_gamut` answer `src`
    ///     for the managed case and the "no CM pass" assert reddens at `DisplayP3 != Custom`.
    #[test]
    fn a_gpu_coloured_master_derives_and_is_stamped_already_managed() {
        // (1) THE TRUTH TABLE. `derive` is the only term that admits; `raw` and `yuv_payload` each
        // veto alone and together. Eight rows for three booleans — the function is small enough
        // that the exhaustive form is also the shortest honest one.
        for (derive, raw, yuv, want) in [
            (false, false, false, false), // no suppression: the pool is decoding it itself
            (false, false, true, false),
            (false, true, false, false),
            (false, true, true, false),
            (true, false, false, true), // THE ADMISSION — and colour is not among the terms
            (true, false, true, false), // an nvJPEG YUV master leaves `rgba` empty
            (true, true, false, false), // RAW mode: the two tiers are different pictures
            (true, true, true, false),  // both vetoes, still refused
        ] {
            assert_eq!(
                derive_admits(derive, raw, yuv),
                want,
                "derive_admits(derive={derive}, raw={raw}, yuv_payload={yuv}) must be {want}"
            );
        }

        // (2) The stamp. `src` is the owner's real case: a Display-P3 iPhone HEIC on his Custom
        // output profile, which is precisely where a double conversion would be visible.
        let (src, dst) = (Gamut::DisplayP3, Gamut::Custom);
        assert_eq!(
            derived_frame_gamut(false, src, dst),
            src,
            "an ordinary derive carries SOURCE-gamut pixels — unchanged"
        );
        assert_eq!(
            derived_frame_gamut(true, src, dst),
            dst,
            "a managed master's derived frame is in the OUTPUT gamut"
        );
        // The upload thread's own fork, written out as the predicate it is — `if d.gamut == dst`
        // takes the no-CM arm — and asked of BOTH stamps, because the claim is a DIFFERENCE. (The
        // v0.8.168 fix: v0.8.167 restated `managed == dst` two lines after `assert_eq!(managed,
        // dst)`, which is a tautology and could never redden.)
        let takes_cm_pass = |frame: Gamut| frame != dst;
        assert!(
            !takes_cm_pass(derived_frame_gamut(true, src, dst)),
            "the managed stamp must land on the upload's src==dst arm, or the CM pass converts an \
             already-converted picture a second time"
        );
        assert!(
            takes_cm_pass(derived_frame_gamut(false, src, dst)),
            "…while an unmanaged frame must still take the CM pass (the differential)"
        );
    }

    /// v0.8.168 (F1) — **A MANAGED DERIVE THAT OUTLIVED ITS OUTPUT GAMUT IS DROPPED, AND ONLY
    /// THAT.**
    ///
    /// The race the fix closes: the detail worker bakes a HEIC master into the output gamut, the
    /// derive worker reduces it and honestly stamps the frame `dst`, the user changes his output
    /// gamut (which empties the fast cache and L2), and only then does the frame reach the tick.
    /// Every downstream guard passes it — they all ask about the UPLOAD, whose `dst` is the NEW
    /// gamut — so the upload converts already-baked pixels a second time and the drain deposits
    /// the result into L2, where it answers for that shot for the rest of the folder.
    ///
    /// The symmetric row is the one that makes this a decision rather than a blanket refusal: an
    /// UNMANAGED frame whose gamut differs from the output is the commonest frame the app has (a
    /// Display-P3 photograph on the owner's Custom profile) and MUST upload and convert.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): invert the drop condition (`managed && frame == dst`, or
    /// simply `frame == dst`) and the unmanaged row reddens — the ordinary photograph stops being
    /// uploaded at all. Delete the `managed` term (`frame == dst` alone) and the same row reddens.
    /// Return `true` unconditionally and the stale-bake row reddens.
    #[test]
    fn a_managed_frame_is_admitted_only_while_its_baked_gamut_is_live() {
        let (p3, custom, srgb) = (Gamut::DisplayP3, Gamut::Custom, Gamut::Srgb);

        // MANAGED: the bake is the picture. Admitted only while the output it was baked into is
        // still the live one.
        assert!(
            fast_upload_admits(true, custom, custom),
            "a managed frame whose bake IS the live output uploads untouched (src==dst arm)"
        );
        assert!(
            !fast_upload_admits(true, custom, srgb),
            "THE FIX: the output moved under a managed frame — converting it would chain a second \
             transform over already-clipped pixels and bake the result into L2"
        );
        assert!(
            !fast_upload_admits(true, p3, custom),
            "…whatever the two gamuts are: it is the INEQUALITY that is unrecoverable"
        );

        // UNMANAGED: source-gamut pixels, the CM pass is exactly right. Always admitted.
        assert!(
            fast_upload_admits(false, p3, custom),
            "the owner's ordinary case — a Display-P3 photograph on his Custom output — must still \
             upload and convert"
        );
        assert!(fast_upload_admits(false, srgb, srgb), "…and the no-op case is untouched");
        assert!(
            fast_upload_admits(false, custom, srgb),
            "an unmanaged frame is never dropped by this predicate, whatever its stamp says"
        );
    }

    /// v0.8.171 (OWNER RULING) — **THE CAP DEFAULT FLIPS TO 4, AND AN EXPLICIT CHOICE SURVIVES IT.**
    ///
    /// The ruling has two halves and they pull against each other, which is why the setting stopped
    /// being an `i32`: the DEFAULT becomes 4, and an install that has said something — including one
    /// that deliberately said **Uncapped** — keeps what it said. Under the old schema a missing key
    /// and a stored `0` were the same number, so honouring one meant silently overriding the other.
    ///
    /// v0.8.172 (G10) — AND THE THIRD CASE: a stored `0` WITH NO WITNESS. v0.8.169's `build_settings`
    /// wrote `heic_lane_cap` on every ~1 s periodic save, from a Slint property whose declared default
    /// was `0` — so every install that ran that build for a second has an explicit `0` on disk that
    /// means "the property's default", not "the owner chose Uncapped". Read as a choice, the owner's
    /// ruling would have reached nobody who had ever run v0.8.169. The witness
    /// (`Settings::heic_lane_cap_set`, written only by the control) is what separates the two.
    ///
    /// WHOSE INSTALLS CHANGE, exactly: (a) no `heic_lane_cap` key at all — the dev box; (b) a stored
    /// `0` with no witness — every v0.8.169/v0.8.170 install. NOT changed: any stored n > 0 (the
    /// owner's laptop stores an explicit 4), and a `0` written by the control under this build. And
    /// the change is one-shot: `build_settings` writes `Some(..)` on the next periodic save, after
    /// which that install has an explicit number and the default never speaks for it again.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): answer `stored.unwrap_or(0)` and the absent-key row reddens
    /// (the ruling's first half never happens); answer `HEIC_LANE_CAP_DEFAULT` for `Some(0)`
    /// unconditionally and the explicit-Uncapped row reddens (an owner's deliberate choice overridden
    /// by an upgrade, which is the second half); ignore `marked` and the v0.8.169-artefact row reddens
    /// (the ruling reaches nobody who ever ran that build).
    #[test]
    fn an_absent_lane_cap_becomes_four_and_an_explicit_one_is_kept() {
        // THE MIGRATION: never touched the control ⇒ the new default.
        assert_eq!(
            heic_lane_cap_from_settings(None, false),
            HEIC_LANE_CAP_DEFAULT,
            "an install that has never said takes the ruled default"
        );
        assert_eq!(HEIC_LANE_CAP_DEFAULT, 4, "…and the ruled default is 4 (MAX_SESSIONS + 1)");

        // v0.8.172 (G10) — THE v0.8.169 ARTEFACT: a stored 0 that nobody chose.
        assert_eq!(
            heic_lane_cap_from_settings(Some(0), false),
            HEIC_LANE_CAP_DEFAULT,
            "THE G10 FIX: a `0` with no witness is v0.8.169's unconditional save of a Slint property \
             default, not a choice — without this the ruling reaches no install that ever ran it"
        );
        assert!(heic_lane_cap_migrates(None, false), "…and both migrating shapes say so, for the log");
        assert!(heic_lane_cap_migrates(Some(0), false));
        assert!(!heic_lane_cap_migrates(Some(0), true), "a witnessed Uncapped is not a migration");
        assert!(!heic_lane_cap_migrates(Some(4), false), "…nor is any explicit number");
        let line = lane_cap_migration_line(Some(0), 4);
        assert!(line.starts_with("heic lane cap: MIGRATED to 4"), "{line}");
        assert!(line.contains("heic_lane_cap_set"), "the line names the witness that was absent");
        assert!(
            lane_cap_migration_line(None, 4).contains("no `heic_lane_cap` key at all"),
            "…and the two causes are two different installs, so they read differently"
        );

        // THE OTHER HALF: an explicit, WITNESSED choice is a choice, whatever it is.
        assert_eq!(
            heic_lane_cap_from_settings(Some(0), true),
            0,
            "THE FIX: an owner who moved the control to Uncapped keeps Uncapped — it reads exactly \
             like the old absent key on disk, which is why the schema had to change"
        );
        assert_eq!(heic_lane_cap_from_settings(Some(4), false), 4);
        assert_eq!(heic_lane_cap_from_settings(Some(4), true), 4, "…witness or not, n > 0 is a number");
        assert_eq!(
            heic_lane_cap_from_settings(Some(1), false), 1,
            "…including a cap tighter than the default"
        );
        assert_eq!(heic_lane_cap_from_settings(Some(18), false), 18);
        // A hand-edited negative is nonsense, and nonsense is not a cap. (The load-time clamp bounds
        // the top end; this is the floor, held here so the resolver is total on its own.)
        assert_eq!(
            heic_lane_cap_from_settings(Some(-3), false), 0,
            "nonsense means unarmed, never 'cap at -3'"
        );

        // …and the Developer card's UNCAPPED sentence no longer calls uncapped the shipped default,
        // because it is not one any more. A card that says otherwise is a card that lies about the
        // build it is running in.
        let uncapped = lane_cap_note(None, 0);
        assert!(uncapped.contains("The shipped default is 4"), "{uncapped}");
        assert!(!uncapped.contains("UNCAPPED — the shipped"), "{uncapped}");
        // The env arm and the capped arm are untouched — this wave moved a default, not a rule.
        assert!(lane_cap_note(Some(4), 0).contains("overrides this control"));
        assert!(lane_cap_note(None, 4).contains("At most 4 speculative HEIC decodes"));
    }

    /// v0.8.171 (OWNER RULING) — **HEIC SPEED PRIORITY IS OFF UNTIL SOMEBODY TURNS IT ON, AND
    /// NOTHING LATCHES.**
    ///
    /// The owner's ruling was explicitly about the DEFAULT — *"better fit for a toggleable option …
    /// rather than universal default"* — so the two facts worth pinning are that the arm rests off
    /// and that it is a plain live value with no posture to stand down (L43).
    ///
    /// v0.8.172 (B-Y13) — AND IT IS HERMETIC NOW. The first line of v0.8.171's version asserted the
    /// PROCESS DEFAULT with the comment "(Ordered first, before anything in this binary has set it.)",
    /// which is an assumption about `cargo test`'s scheduling rather than a property of the row: the
    /// harness runs these in parallel on many threads and `SPEED_PRIORITY` is one process-wide atomic
    /// shared by every one of them. Nothing in this binary writes it today, so the row passed — and
    /// the day something does, it would have failed intermittently and pointed at the wrong code.
    /// The default is asserted from its DECLARED initial value instead, and the row saves and
    /// restores the live atomic around its own flips.
    ///
    /// FALSIFIER (L28): initialise `SPEED_PRIORITY` to `true` and the default assertion reddens; make
    /// `heic_speed_priority` memoise its first read (a `OnceLock`, the shape three other levers in
    /// this file legitimately use) and the flip-back assertion reddens.
    /// v1.0.0-rc TAIL (OWNER RULING, CMYK) — **the CMYK route rests off, round-trips through
    /// `settings.json`, and never latches.**
    ///
    /// The same three facts its neighbour below pins, for the same reasons: the owner ruled a
    /// TOGGLE and not a default (Falcon's portable conversion is what ships), and the lever is read
    /// PER DECODE so a flip applies to the next photograph with nothing to stand down. The
    /// round-trip half is the one this row adds — the value lives in `falcon-decode` (where the
    /// decode that reads it lives) but is PERSISTED by this crate, so the two have to agree.
    ///
    /// FALSIFIER (L28): default it to `true` and the first assertion reddens; memoise
    /// `falcon_decode::cmyk_os_route` (a `OnceLock`) and the flip-back reddens; drop
    /// `cmyk_os_route` from `settings_from_app` and the serde round-trip reddens.
    #[test]
    fn cmyk_os_route_rests_off_round_trips_and_never_latches() {
        assert!(
            !Settings::default().cmyk_os_route,
            "the arm rests OFF — Falcon's own conversion is portable, deterministic and the default"
        );
        // It survives a write/read of the settings file's own format, which is what "persisted"
        // means for every other row in this struct.
        let want = Settings { cmyk_os_route: true, ..Default::default() };
        let json = serde_json::to_string(&want).expect("serialize");
        let back: Settings = serde_json::from_str(&json).expect("deserialize");
        assert!(back.cmyk_os_route, "the setting must survive settings.json");
        // …and an OLD settings.json that predates the field still loads, at the ruled default.
        let legacy: Settings = serde_json::from_str("{}").expect("a pre-tail settings.json");
        assert!(!legacy.cmyk_os_route, "no install needs migrating — the serde default IS the ruling");

        let restore = falcon_decode::cmyk_os_route();
        falcon_decode::set_cmyk_os_route(true);
        assert!(falcon_decode::cmyk_os_route(), "…on when asked");
        falcon_decode::set_cmyk_os_route(false);
        assert!(
            !falcon_decode::cmyk_os_route(),
            "…and OFF again immediately: read per decode, no memo, no posture, no latch (L43)"
        );
        falcon_decode::set_cmyk_os_route(restore);
    }

    #[test]
    fn heic_speed_priority_rests_off_and_never_latches() {
        // THE DEFAULT, asserted where it is DECLARED rather than by observing a shared atomic and
        // hoping nobody else has touched it. `Settings::default()` is what a fresh install boots at.
        assert!(
            !Settings::default().heic_speed_priority,
            "the arm rests OFF — the owner ruled a toggle, not a default"
        );

        let restore = heic_speed_priority(); // …and put the process back exactly as it was
        set_heic_speed_priority(true);
        assert!(heic_speed_priority(), "…on when asked");
        set_heic_speed_priority(false);
        assert!(
            !heic_speed_priority(),
            "…and OFF again, immediately: there is no latch, no memo and no posture to un-set — the \
             router re-reads it per decode, which is the whole L43 story here"
        );
        set_heic_speed_priority(restore);

        // The abort's line: one per abort, and it must not read like a decline or a failure — the
        // three outcomes are different things and the log is where a reader tells them apart.
        let l = heic_abort_line(16, 190);
        assert!(l.starts_with("heic hw: superseded after 16 of 190 tiles — aborted (speed priority)"), "{l}");
        assert!(l.contains("NOT a decline and NOT a failure"), "{l}");
        assert!(!l.contains("decoded through WIC instead"), "an abort must not claim WIC ran: {l}");
    }

    /// v0.8.170 (ONE DECODE PER SHOT) — **THE ROUTING DECISION, AND THE FIDELITY CLAUSE INSIDE IT.**
    ///
    /// The whole of the lane door's size question lives in `hw_one_decode_want`, and the one thing a
    /// wrong answer could break silently is the reduction that follows it: `derive_fast_rgba` is
    /// documented to require a source at least as large as the ask, and handed a smaller one it
    /// would file an UNDERSIZED frame under the scrub tier's own bucket — a soft picture served as
    /// the sharp one, with nothing anywhere to say so. This row proves the gate can never do that,
    /// across the whole `(scrub, detail, sampling tier)` space the app can produce.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): weaken the gate's `detail > scrub` to `detail >= scrub` and
    /// the strict-growth assertion reddens; answer `Some(scrub.min(detail))` and the never-upscale
    /// loop reddens on every subsample row; drop the `detail <= adapt_max` term and the
    /// capable-card row reddens (the arm would route an 8192 full-decode target into an 18-worker
    /// prefetch pool); drop the `lane` term and the declining-folder row reddens; drop the v0.8.173
    /// `!raw` term and the RAW row reddens.
    #[test]
    fn the_one_decode_master_is_never_smaller_than_the_scrub_ask() {
        use falcon_decode::fast_decode_target;

        // THE LAPTOP THIS ROUND IS AIMED AT, from its own boot line: `detail_cap 2560`, scrub
        // `2176 px (supersample)`, `adapt_max` 2880 (a 2560-long screen clamped up to SCRUB_DIM_MAX).
        assert_eq!(
            hw_one_decode_want(true, false, 2176, 2560, 2880),
            Some(2560),
            "the laptop's own numbers: one decode at the full-res target, 2560 ≥ 2176"
        );

        // THE DECLINING FOLDER — Windows / Android / Adobe single-item HEICs, the E6 regression
        // class. The lane never promotes, so the routing never engages and WIC is asked for exactly
        // what it was asked for in v0.8.169.
        assert_eq!(
            hw_one_decode_want(false, false, 2176, 2560, 2880),
            None,
            "a folder the lane is not serving is never routed — the E6 audit's whole finding"
        );

        // v0.8.173 (H3) — RAW MODE, AND THE ASYMMETRY THAT WAS THE DEFECT. The fast tier is always
        // the finished image; the full-res tier develops the RAW. The CONSUMER has refused a RAM
        // serve here since v0.8.172 (`!raw` at the consult), so every master this produced was an
        // enlarged engine decode and a ~19.7 MB resident that nothing could ever serve.
        assert_eq!(
            hw_one_decode_want(true, true, 2176, 2560, 2880),
            None,
            "THE FIX: in RAW mode the producer stops too — the tiers are looking at two different \
             pictures and the consumer already knew it"
        );

        // THE CAPABLE CARD — `detail_cap` is DETAIL_CAP_FULL (8192), i.e. a NATIVE decode of a
        // 6048×8064 master: a 195 MB frame, ten times the laptop's 19.7 MB, on eighteen workers and
        // in an L2 sized for scrub frames. Outside the fast tier's own ceiling ⇒ inert.
        assert_eq!(
            hw_one_decode_want(true, false, 2176, 8192, 2880),
            None,
            "a full-res target past the fast tier's own ceiling is not a scrub frame with a bigger \
             number on it — it is a native decode, and the arm stays out of it"
        );
        assert_eq!(
            hw_one_decode_want(true, false, 3840, 8192, 4096),
            None,
            "…on a 4K screen too: adapt_max tops out at 4096 and 8192 is still past it"
        );

        // THE NO-SECOND-DECODE CASE — a weak card whose full-res target is at or below the scrub
        // want. The ordinary fast decode already produces bytes that satisfy both tiers, and the
        // detail side's RAM consult serves them with no routing change at all.
        assert_eq!(
            hw_one_decode_want(true, false, 2880, 2560, 2880), None,
            "detail < scrub ⇒ nothing to remove"
        );
        assert_eq!(
            hw_one_decode_want(true, false, 2560, 2560, 2880), None,
            "…and equal is the same case"
        );

        // THE FIDELITY CLAUSE, over the whole space: whenever the gate says `Some`, the master's ask
        // STRICTLY exceeds the scrub want, and therefore exceeds `fast_decode_target` at BOTH
        // sampling tiers — so the reduction is always a downsample and never an upscale. (And RAW
        // answers `None` over the whole of it, which is the H3 term swept rather than sampled.)
        for &adapt_max in &[2880u32, 3072, 4096] {
            for scrub in (2048u32..=4096).step_by(64) {
                for detail in (1024u32..=9216).step_by(64) {
                    assert_eq!(
                        hw_one_decode_want(true, true, scrub, detail, adapt_max),
                        None,
                        "RAW mode is inert everywhere, not just at the sampled point"
                    );
                    let Some(t) = hw_one_decode_want(true, false, scrub, detail, adapt_max) else {
                        continue;
                    };
                    assert!(t > scrub, "the master's ask must strictly exceed the scrub want");
                    assert!(t <= adapt_max, "…and must stay inside the fast tier's own ceiling");
                    for &sup in &[true, false] {
                        assert!(
                            fast_decode_target(scrub, sup) <= t,
                            "NEVER AN UPSCALE: derive_fast_rgba reduces to \
                             fast_decode_target({scrub}, {sup}) and its source is {t}"
                        );
                    }
                }
            }
        }
    }

    /// v0.8.170 — **A SUBSAMPLED SCRUB FRAME IS NEVER SERVED AS THE SHARP ONE**, which is the one
    /// way a second tier reading the fast tier's dim bucket could go wrong.
    ///
    /// `dim` is the WANT the bytes were decoded FOR, not their pixel long side — a convention that
    /// is exactly right inside the fast tier (both sampling tiers share one bucket and `Decoded::sup`
    /// discriminates them) and unsafe the moment the FULL-RES tier reads the same field. On the
    /// subsample tier an ordinary fast frame is filed under want 2880 with ~1440 px of picture in it.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `pixel_long >= want` term from `full_res_serves`
    /// and the subsample row reddens.
    #[test]
    fn a_subsampled_scrub_frame_is_never_served_as_the_sharp_one() {
        use crate::l2::full_res_serves;
        // A one-decode MASTER at the live epoch, so this row is about the SIZE terms alone; the
        // master/epoch terms have their own row next door.
        let serves = |dim, px, want| full_res_serves(true, 7, dim, px, want, 7);

        // The one-decode master: decoded FOR 2560, and 2560 px of picture. Serves.
        assert!(serves(2560, 2560, 2560), "the master the arm banks is exactly the ask");
        assert!(serves(2880, 2880, 2560), "a bigger resident downsamples for free");

        // THE TRAP: a subsample-tier scrub frame. Its bucket says 2880; its pixels say 1440.
        assert!(
            !serves(2880, 1440, 2560),
            "THE FIX: the bucket alone would have served a 1440 px picture as the sharp frame"
        );

        // The bucket term still does its own job — a resident decoded for a SMALLER want is refused
        // even when its pixels happen to reach (it may have come off a DCT stop above its ask).
        assert!(!serves(2176, 2560, 2560), "a smaller-bucket resident is not the full-res frame");
        // …and the preview quarantine holds here too, through `dim_satisfies`.
        assert!(
            !serves(falcon_decode::PREVIEW_CACHE_DIM, 9999, 0),
            "a preview-sourced frame can never be served to any tier, this one included"
        );
    }

    /// v0.8.172 (G1) — **A RESIDENT THAT IS NOT THE ONE-DECODE MASTER IS NEVER THE SHARP FRAME**, and
    /// neither is one parked under a develop config the app has since left.
    ///
    /// This is the round's first R-severity defect, as a row. v0.8.170 gated the whole RAM consult on
    /// `ram_l2 && heic_one_decode()` and then asked the resident nothing but its size — so ANY entry
    /// whose bucket and pixels reached the full-res target was published as the sharp frame. The size
    /// test cannot separate the four shapes below from a master, because on the configurations where
    /// they arise they are literally the same size.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `master` term from `l2::full_res_serves` and the
    /// RAW+JPG row and the plain-scrub row redden; drop the `epoch == det_epoch_now` term and the
    /// res-limit row reddens.
    #[test]
    fn a_non_master_resident_is_never_served_as_the_sharp_frame() {
        use crate::l2::full_res_serves;
        const EP: u64 = 11; // the live develop-config token

        // THE BASELINE: the one-decode master, at the live epoch. Serves — the arm must still work.
        assert!(full_res_serves(true, EP, 2560, 2560, 2560, EP), "the master itself still serves");

        // (1) THE RAW+JPG PAIR IN RAW MODE. The fast tier is ALWAYS the finished JPG; the full-res
        //     tier develops the RAW. Same shot, same index, same L2 slot — and, on a maximized
        //     window, the same size. v0.8.170 published the JPG as the RAW's sharp frame.
        assert!(
            !full_res_serves(false, EP, 2560, 2560, 2560, EP),
            "THE FIX: an ordinary resident is refused however well its size fits — the JPG of a \
             RAW+JPG pair is not the picture this tier is developing"
        );

        // (2) THE MAXIMIZED LAPTOP WINDOW, in exactly the band the boot line calls INERT. With
        //     `scrub want == ddim == 2560` the routing gate answers None (`detail > scrub` fails), so
        //     no master is ever banked — and the ordinary fast frame beside it fits the size test
        //     perfectly. (3) A WIC decode-at-scale HEIC on a DECLINING folder is the same shape.
        for px in [2560u32, 2880] {
            assert!(
                !full_res_serves(false, EP, 2560, px, 2560, EP),
                "a plain scrub frame is not the full-res tier's frame at any pixel count"
            );
        }

        // (4) A RESIDENT PARKED UNDER ANOTHER DEVELOP CONFIG. `res_limit`, adaptive hi-res, Simulate
        //     VRAM and the RAW toggle all bump `det_epoch`; v0.8.170 read that token LIVE at enqueue
        //     and stamped it onto the job, so the drain's guard compared the live value with itself
        //     and a stale resident sailed through. The entry carries its OWN answer now.
        assert!(
            !full_res_serves(true, EP - 1, 2560, 2560, 2560, EP),
            "THE FIX: a master parked under a different res-limit / hi-res / RAW config is refused"
        );
        // …and the invalidation is per-SERVE, not a wipe: the entry is still perfectly good to the
        // scrub tier, which none of those toggles concerns. `dim_satisfies` is what that tier asks.
        assert!(
            crate::l2::dim_satisfies(2560, 2176),
            "…while the SCRUB tier keeps being served by the very same resident"
        );
    }

    /// v0.8.170 — **THE BYTES THE FULL-RES TIER IS SERVED ARE THE BYTES THE DECODE DEPOSITED**, and
    /// they are deposited under the bucket the serve will ask for.
    ///
    /// Three claims in one row, because they are one mechanism: the deposit picks the MASTER (not
    /// the scrub frame beside it), it files it under the master's own want bucket, and what
    /// `L2Store::get` hands back is byte-for-byte what went in. The second claim is the one that
    /// fails silently — a master filed under the scrub bucket would never satisfy the full-res tier,
    /// so every shot would keep paying its second engine decode while the log said the arm was on.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): corrupt the deposit (mutate one byte of the master before
    /// `insert`) and the byte-identity assertion reddens; swap `l2_resident`'s arms (deposit `rgba`
    /// where it deposits the master) and the identity AND the dims reddens; make
    /// `l2_resident_bucket` answer `frame_dim` unconditionally and the serve stops being admitted.
    #[test]
    fn the_l2_served_full_res_is_the_bytes_the_one_decode_deposited() {
        use crate::l2::{full_res_serves, L2Entry, L2Store};

        const SCRUB: u32 = 2176;
        const FULL: u32 = 2560;
        // Distinguishable payloads: the master is what must survive, the scrub frame is what must
        // NOT be mistaken for it.
        let master_bytes: Arc<[u8]> = (0..4096u32).map(|i| (i % 251) as u8).collect::<Vec<_>>().into();
        let scrub_bytes: Arc<[u8]> = vec![0xEEu8; 4096].into();
        let blur: Arc<[u8]> = vec![7u8; 64].into();

        const EP: u64 = 5;
        let master =
            MasterFrame { rgba: master_bytes.clone(), w: FULL, h: 1920, dim: FULL, epoch: EP };

        // (1) the gate's bucket and (2) the moved bytes, through the two production functions.
        let dep = L2Deposit::Master(master);
        let bucket = l2_resident_bucket(&dep, SCRUB);
        assert_eq!(bucket, FULL, "the deposit is judged by the MASTER's bucket, not the scrub frame's");
        // v0.8.172 (G1): …and the drain stamps it as the FULL-RES tier's own frame, from the same
        // value. The predicate refuses everything that cannot say this, so a deposit that forgot to
        // say it would look like it was working and never serve a single frame.
        assert!(l2_deposit_is_master(&dep), "a one-decode deposit IS the full-res tier's frame");
        assert!(!l2_deposit_is_master(&L2Deposit::Frame), "…and an ordinary fast frame is not");
        assert!(
            l2_deposit_is_master(&L2Deposit::FrameIsMaster { epoch: EP }),
            "…and so is the G7(ii) near-stop frame, which IS the master with no second buffer"
        );
        // v0.8.173 (H5): …and the epoch the entry is stamped with is the DECODE's, carried by the
        // deposit, not the drain's live read. The falsifier is a bump landing mid-flight.
        assert_eq!(
            l2_deposit_epoch(&dep, EP + 1), EP,
            "THE FIX: a master decoded under epoch 5 that lands after a bump is stamped 5, so \
             `full_res_serves` refuses it instead of serving it as current"
        );
        assert_eq!(
            l2_deposit_epoch(&L2Deposit::FrameIsMaster { epoch: EP }, EP + 1), EP,
            "…on the near-stop arm too, which has no second buffer to carry it"
        );
        assert_eq!(
            l2_deposit_epoch(&L2Deposit::Frame, EP + 1), EP + 1,
            "…while an ordinary fast frame keeps the drain's read: nothing ever consults it"
        );
        let (rgba, w, h, dim) = l2_resident(dep, scrub_bytes.clone(), SCRUB, 1632, SCRUB);
        assert_eq!(dim, bucket, "the question and the move must never disagree about which frame won");
        assert_eq!((w, h), (FULL, 1920), "…and the dims are the master's");

        // A store above the boot floor (a nominal under 1 GiB is permanently off — see L2_BOOT_FLOOR).
        let mut store = L2Store::new(2 * 1024 * 1024 * 1024, 32 * 1024 * 1024 * 1024);
        assert!(store.deposit_wanted(3, bucket), "an empty slot takes the deposit");
        store.insert(
            3,
            L2Entry {
                rendition: Default::default(),
                rgba, w, h, blur, bw: 4, bh: 4, dim, gamut: Gamut::DisplayP3,
                master: true, epoch: EP,
            },
            3,
            &|_| false,
        );

        // (3) the full-res tier's own consult, exactly as `step_prefetch_detail` runs it.
        let e = store.get(3, FULL).expect("the master's bucket satisfies the full-res ask");
        assert!(
            full_res_serves(e.master, e.epoch, e.dim, e.w.max(e.h), FULL, EP),
            "…and its pixels reach it, it is flagged as the full-res tier's own, and its deposit \
             epoch is still live"
        );
        assert_eq!(
            &*e.rgba, &*master_bytes,
            "THE CLAIM: what the full-res tier is served is byte-for-byte what the decode deposited"
        );
        assert_ne!(&*e.rgba, &*scrub_bytes, "…and never the reduced scrub frame standing beside it");

        // The scrub tier is served from the same resident and is no worse off — the master's bucket
        // covers its want too, which is why one slot can serve both tiers.
        assert!(store.get(3, SCRUB).is_some(), "the scrub tier still hits, on the same entry");
        // …and the scrub frame's own later deposit is refused by the rule that was already there.
        assert!(
            !store.deposit_wanted(3, SCRUB),
            "a smaller-bucket arrival never displaces the master — no new rule needed"
        );
    }

    /// v0.8.172 (G2) — **THE MANAGED DOOR ANSWERS AN ABORT AS AN ABORT**, which is the round's second
    /// R-severity defect as one assertion.
    ///
    /// v0.8.171 mapped `Declined | Superseded => None` at that door, on the argument that the
    /// caller's fall-through would meet the same supersession signal again through the hook. What the
    /// fall-through actually is: a SECOND `route()` walk, whose checkout can block `HW_WAIT_MS`
    /// (5000 ms) on the very saturation the setting relieves; whose busy-decline pays WIC's software
    /// HEVC decode (6-9.8 s on the 08-06 laptop) for a photograph the app has already abandoned; and
    /// whose outcome `note_hw_heic_route` books as a DECLINE, which can step a serving folder to
    /// Declining, re-arm the E6 flood protections and disarm this round's Wave-1 arm entirely.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): map `Superseded` to `ManagedAnswer::Declined` — which is
    /// v0.8.171's line, character for character — and the abort row reddens.
    #[test]
    fn the_managed_door_answers_an_abort_as_an_abort() {
        use falcon_decode::HwHeicAnswer;

        assert!(
            matches!(managed_answer(HwHeicAnswer::Superseded), ManagedAnswer::Superseded),
            "THE FIX: the third answer comes up as itself. Folded into `Declined` it buys a second \
             route walk, a 5 s checkout, a software HEVC decode and a poisoned folder posture."
        );
        assert!(
            matches!(managed_answer(HwHeicAnswer::Declined), ManagedAnswer::Declined),
            "…and a real decline still falls through to the chain, unchanged"
        );
        match managed_answer(HwHeicAnswer::Served { rgb: vec![1, 2, 3, 4], w: 1, h: 1 }) {
            ManagedAnswer::Served { rgba, w, h } => {
                assert_eq!((rgba, w, h), (vec![1, 2, 3, 4], 1, 1), "the frame rides through untouched");
            }
            _ => panic!("a served frame must stay served"),
        }
    }

    /// v0.8.172 (G12) — **AN ABORT MOVES NO LEDGER, NO MEMO AND NO LATCH.** The row that would have
    /// caught G2, written now so the next one is caught by a test rather than by an audit.
    ///
    /// The served/declined ledger is what PROMOTES a folder onto the hardware lane and what DEMOTES
    /// it off, and a demotion re-arms the E6 flood protections and disarms the one-decode arm. An
    /// abort served nothing and declined nothing — the app stopped a decode of its own accord and the
    /// session went back clean — so it must enter neither column. The other three obligations are
    /// structural and are named where they are kept: the router's abort arm calls no `decline()` (so
    /// no once-per-key note is burned on a false "it decoded through WIC instead"), no
    /// `memoise_decline()` (a post-work refusal is a statement about the FILE, and this file is
    /// fine), and no `lane_lost()`; and the worker's skip marker clears `det_sent` without touching
    /// `det_failed`, so the shot is immediately re-requestable.
    ///
    /// v0.8.173 (H11) — **AND ITS REACH NOW MATCHES ITS NAME.** v0.8.172's version asserted the
    /// LEDGER and named the other two, which is the shape of claim this ledger exists to stop
    /// being made. Both are asserted now: the LATCH here, through `detail_marks_failure` (the
    /// tick's own rule, lifted out of a `continue` so a row can ask it), and the MEMO inside
    /// `hwheic`'s `a_post_work_decline_is_remembered_for_the_folder_and_forgotten_on_a_swap`, where
    /// that state lives — INSIDE that row rather than beside it, because `DECLINE_MEMO` and
    /// `FOLDER_GEN` are process-wide statics and a second row calling `note_folder_swap` in
    /// parallel would wipe its generation mid-assertion.
    ///
    /// v0.8.173 (H2) also pins the BELT's abort as the same answer class — it is the abort that
    /// happens BEFORE the container read, and it logs its own line so the count-based measurement
    /// in TESTING.md §8g sees both kinds.
    ///
    /// FALSIFIER (L28): drop the `!superseded` term from `detail_feeds_ledger` and the abort row
    /// reddens the moment a future edit gives the abort arm a placeholder frame; drop
    /// `detail_marks_failure`'s `!skipped` and the latch rows redden.
    #[test]
    fn an_abort_moves_no_ledger_no_memo_and_no_latch() {
        // THE ABORT: no frame, and explicitly superseded. Nothing may be booked.
        assert!(
            !detail_feeds_ledger(SrcKind::Heic, false, true),
            "an abort is neither a serve nor a decline"
        );
        assert!(
            !detail_feeds_ledger(SrcKind::Heic, true, true),
            "…and it stays neither even if a later edit hands the arm a frame to carry"
        );
        // …while the two REAL outcomes are untouched: a served HEIC still promotes its folder.
        assert!(detail_feeds_ledger(SrcKind::Heic, true, false), "a real decode still books its route");
        assert!(
            !detail_feeds_ledger(SrcKind::Heic, false, false),
            "a FAILED decode routed nowhere and never has been booked (v0.8.149 F1)"
        );
        // …and no other format was ever offered the lane, so none of them may enter this ledger.
        for k in [SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp] {
            assert!(!detail_feeds_ledger(k, true, false), "{k:?} is not a hardware-lane format");
        }

        // ── v0.8.173 (H11): THE LATCH HALF, which this row named and could not reach ────────────
        //
        // `det_failed` stops a shot being asked for again in this folder. The abort's marker is
        // `w == 0` WITH the skip flag, and the drain used to tell it from a real failure by the
        // ORDER of two `continue`s — a rule no test could ask about, on the one arm where getting it
        // wrong exiles a perfectly good photograph from the sharp tier for the whole folder.
        assert!(!detail_marks_failure(0, 0, true), "an abort must never latch `det_failed`");
        assert!(
            detail_marks_failure(0, 0, false),
            "…while a genuinely empty, unskipped result still does"
        );
        assert!(detail_marks_failure(0, 1920, false), "…including a zero on one axis alone");
        assert!(!detail_marks_failure(2560, 1920, true), "a skip carrying dims is still a skip");
        assert!(!detail_marks_failure(2560, 1920, false), "…and a real frame is not a failure");

        // ── v0.8.173 (H2): THE BELT'S ABORT IS THE SAME CLASS, AND IT SAYS SO ───────────────────
        //
        // The belt answers before the container is read, so it is the abort that costs nothing at
        // all — and until now it also SAID nothing, which cost the setting its own instrument (the
        // measurement is the COUNT of aborts). One grep, `heic hw: superseded`, must find both.
        let belt = heic_belt_abort_line();
        let mid = heic_abort_line(16, 190);
        assert!(belt.starts_with("heic hw: superseded before checkout — aborted (speed priority)"), "{belt}");
        assert!(mid.starts_with("heic hw: superseded after 16 of 190 tiles"), "{mid}");
        for l in [&belt, &mid] {
            assert!(l.starts_with("heic hw: superseded"), "one grep counts both: {l}");
            assert!(l.contains("NOT a decline and NOT a failure"), "{l}");
            assert!(!l.contains("decoded through WIC"), "an abort must not claim WIC ran: {l}");
        }
        assert!(
            !belt.contains("tiles"),
            "…and the belt must not report tiles it never submitted: {belt}"
        );
        // The answer class both doors return for it, which is what keeps it out of the ledger above.
        assert!(matches!(
            managed_answer(falcon_decode::HwHeicAnswer::Superseded),
            ManagedAnswer::Superseded
        ));
    }

    /// v0.8.172 (G7 ii) — **IN THE NEAR-STOP WINDOW THE MASTER IS THE SCRUB FRAME, WITH NO COPY.**
    ///
    /// `derive_fast_rgba`'s first act is `near_stop_skip_resize`, and when it answers yes the
    /// "reduction" is `rgba.to_vec()` — a verbatim ~19.7 MB copy of the master, followed by the
    /// upload thread's own `Vec`→`Arc` copy of the result, for a frame pixel-identical to the one it
    /// came from. With a one-decode target of 2560 that window is a scrub want of 2276–2559 on the
    /// supersample tier, which is an ordinary maximized window rather than a corner.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): make `master_serves_scrub` answer `false` unconditionally
    /// and the near-stop row reddens (the two copies come back); make it answer `true`
    /// unconditionally and the reduction row reddens — a 2176 want would be handed the 2560 master
    /// under a 2560 bucket, i.e. the fast tier silently upgraded past the user's own setting.
    #[test]
    fn the_near_stop_master_is_the_scrub_frame_itself() {
        const T: u32 = 2560; // the one-decode target = the master's long side

        // THE WINDOW, at its two edges. 2560 <= want + want/8 ⇔ want >= 2275.56 ⇒ 2276.
        assert!(!master_serves_scrub(T, 2275, true), "one below the window: the reduction is real");
        assert!(master_serves_scrub(T, 2276, true), "…and at 2276 it would be a verbatim copy");
        assert!(master_serves_scrub(T, 2559, true), "…all the way to one under the target");
        // The laptop this round is aimed at sits one step below the window and reduces, as it must:
        // a 2560 master serving a 2176 ask would be 38% more pixels in the fast VRAM cache than the
        // tier asked for.
        assert!(!master_serves_scrub(T, 2176, true), "the laptop's own want still reduces");

        // THE SUBSAMPLE TIER can never reach the window from a one-decode master, because its true
        // ask is HALF the want and the gate already guarantees the master exceeds the want. Asserted
        // rather than assumed: this is what makes the near-stop arm a supersample-only shape.
        for want in [2176u32, 2276, 2559, 2880] {
            assert!(
                !master_serves_scrub(T, want, false),
                "subsample want {want} asks for {} — a 2560 master must reduce",
                falcon_decode::fast_decode_target(want, false)
            );
        }

        // ── v0.8.173 (H7): AND IT IS THE DERIVE'S OWN QUESTION — ASKED OF THE DERIVE ───────────
        //
        // v0.8.172's loop compared `master_serves_scrub(T, want, sup)` against
        // `near_stop_skip_resize(T, fast_decode_target(want, sup))`, which is that function's body
        // spelled out: it could not fail, and it would have gone on passing if `derive_fast_rgba`
        // changed its own near-stop rule underneath it — which is the ONE divergence the shortcut
        // has to be safe against, because it decides whether a frame is stamped at the master's
        // bucket or the scrub tier's. So the sweep runs the REDUCTION and reads what came back.
        //
        // The master is 256 px rather than 2560 because the window is a RATIO (`long <= target +
        // target/8`), so the arithmetic is scale-free — and a sweep of sixteen real 19.7 MB Lanczos
        // passes is not a unit test.
        const M: (u32, u32) = (256, 192);
        let src = vec![9u8; (M.0 * M.1 * 4) as usize];
        for want in [64u32, 128, 192, 224, 228, 240, 255, 256, 384] {
            for sup in [true, false] {
                let (out, ow, oh) = falcon_decode::derive_fast_rgba(&src, M.0, M.1, want, sup);
                let copied = (ow, oh) == M;
                assert_eq!(
                    master_serves_scrub(M.0, want, sup),
                    copied,
                    "want {want} sup {sup}: the shortcut must fire exactly where the reduction the \
                     derive ACTUALLY runs would have handed back the source unchanged"
                );
                if copied {
                    assert_eq!(out.len(), src.len(), "…and 'unchanged' means a verbatim copy");
                } else {
                    assert_eq!(
                        ow.max(oh),
                        falcon_decode::fast_decode_target(want, sup),
                        "…and where it does not fire, the derive lands on the tier's true ask"
                    );
                }
            }
        }
    }

    /// v0.8.173 (H7) — **BOTH ONE-DECODE ARMS, THROUGH THE PRODUCTION DERIVE**, which nothing had
    /// ever constructed in a test.
    ///
    /// `DeriveSource::OneDecode` is where the fast pool's master becomes two tiers' worth of facts:
    /// the scrub frame's size and bucket, the pump-bookkeeping flag the drain reads, and the L2
    /// deposit that carries the master, its bucket and (v0.8.173, H5) the epoch it was decoded
    /// under. Every one of those is silent when wrong — a master filed at the scrub bucket serves
    /// nobody while the log says the arm is on; a `derived: true` on a pumped id leaves that id in
    /// no guard at all — and until now the only rows near them drove `DetailMaster`, which takes
    /// none of these branches.
    ///
    /// FALSIFIER (L28): stamp the near-stop frame at `dim` instead of the master's bucket and the
    /// second arm reddens (the fast tier would file a 256-px frame under a 240 want, and the
    /// full-res tier would never be served); answer `derived: true` for a one-decode frame and the
    /// pump-mark assertion reddens; deposit `L2Deposit::Frame` on either arm and the master is lost.
    #[test]
    fn the_one_decode_derive_banks_the_master_on_both_of_its_arms() {
        const MDIM: u32 = 256; // the full-res target this master was routed to
        const EP: u64 = 42; // the develop config the DECODE was admitted under
        let (sw, sh) = (256u32, 192u32);
        let src: Vec<u8> = (0..(sw * sh * 4)).map(|i| (i % 251) as u8).collect();
        let frost: crate::tick::FrostMap = Arc::new(Mutex::new(HashMap::new()));
        let misses = AtomicUsize::new(0);
        let job = |dim: u32, sup: bool| DeriveJob {
            ticket: Default::default(), id: 3, shot: crate::identity::live_id(3), gen: 9, rgba: src.clone(), w: sw, h: sh, dim, sup,
            gamut: Gamut::DisplayP3, managed: false, base: 0,
            src: DeriveSource::OneDecode { dim: MDIM, epoch: EP },
        };

        // ── ARM 1: THE ORDINARY REDUCTION. A 128 want is well below the window, so a real Lanczos
        // pass runs and the master rides beside the frame it produced.
        assert!(!master_serves_scrub(MDIM, 128, true), "the arm's premise: 128 is a real reduction");
        let (f, ms) = derive_frame(job(128, true), &frost, false, &misses, true);
        assert!(ms.is_some(), "a reduction ran, so the log has a duration to print");
        assert_eq!((f.w, f.h), (128, 96), "the scrub frame is the tier's own ask (G5)");
        assert_eq!(f.dim, 128, "…filed under the SCRUB want, which is the size it really is");
        assert!(!f.derived, "this id WAS popped off the pump — the drain must settle its marks");
        match &f.l2 {
            L2Deposit::Master(m) => {
                assert_eq!((m.w, m.h), (sw, sh), "the MASTER's own dims travel to the deposit");
                assert_eq!(m.dim, MDIM, "…under the full-res bucket, the one that satisfies BOTH tiers");
                assert_eq!(m.epoch, EP, "…stamped with the epoch the decode was ADMITTED under (H5)");
                assert_eq!(&*m.rgba, &src[..], "…and they are the master's bytes, not the reduction's");
            }
            _ => panic!("an ordinary one-decode derive banks a separate master"),
        }
        assert!(l2_deposit_is_master(&f.l2), "…and the drain flags it as the full-res tier's own");
        assert_eq!(l2_resident_bucket(&f.l2, f.dim), MDIM, "the deposit is judged by the master's bucket");
        assert_eq!(l2_master_dims(&f.l2), Some((sw, sh)), "…and the log can print both sizes");
        assert_eq!(l2_deposit_epoch(&f.l2, EP + 1), EP, "…and a mid-flight bump does not launder it");

        // ── ARM 2: THE NEAR-STOP WINDOW (G7 ii). A 240 want sits inside 8/9 of the master, so the
        // reduction would be a verbatim copy: one buffer serves both tiers.
        assert!(master_serves_scrub(MDIM, 240, true), "the arm's premise: 240 is inside the window");
        let (f, ms) = derive_frame(job(240, true), &frost, false, &misses, true);
        assert!(ms.is_none(), "no reduction ran, so there is none to time — and the log says so");
        assert_eq!((f.w, f.h), (sw, sh), "the scrub frame IS the master, unreduced");
        assert_eq!(
            f.dim, MDIM,
            "…and is stamped at the MASTER's bucket, which is honestly the want these bytes were \
             decoded for — and is what lets ONE deposit satisfy both tiers"
        );
        assert!(!f.derived, "still a pumped id: the marks are the drain's to settle");
        assert!(
            matches!(f.l2, L2Deposit::FrameIsMaster { epoch: EP }),
            "one buffer, one deposit, both tiers — carrying the decode's own epoch"
        );
        assert_eq!(l2_resident_bucket(&f.l2, f.dim), MDIM, "…which here IS the frame's own dim");
        assert_eq!(l2_master_dims(&f.l2), None, "…so there is no second size for the log to invent");
        assert_eq!(&*f.rgba, &src[..], "…and nothing was copied: these are the decoded bytes");

        // ── AND THE DETAIL TIER'S DERIVE IS UNTOUCHED BESIDE THEM: no master, no flag, and
        // `derived` set, because that id was never popped off the pump.
        let (f, ms) = derive_frame(
            DeriveJob { src: DeriveSource::DetailMaster, ..job(128, true) },
            &frost, false, &misses, true,
        );
        assert!(ms.is_some() && f.derived, "the v0.8.115 producer is unchanged by all of this");
        assert!(matches!(f.l2, L2Deposit::Frame), "…and banks nothing: that master is its own tier's");
        assert!(!l2_deposit_is_master(&f.l2), "…so the full-res tier can never be served from it");
    }

    /// v0.8.172 (G5) — **THE DERIVE PRODUCES THE TIER'S TRUE ASK, NOT ITS WANT**, pinned because the
    /// difference is 4× the bytes on the subsample tier and nothing else in the round asserts it.
    ///
    /// PREMISE CORRECTION, stated rather than quietly fixed: the ruling reads as though v0.8.170
    /// derived at `dim`. It does not — `derive_fast_rgba` calls `fast_decode_target(max_dim,
    /// supersample)` itself, on its first line, and both producers pass the WANT into it exactly as
    /// the pool passes the want into `browse_frame_rgba`. So the code was already right and what was
    /// missing was a row saying so, plus the honest documentation of what the arm DOES cost a
    /// subsample user (TESTING.md §8g: the L2 resident goes from ~3.5 MB to ~19.7 MB, and the readback
    /// off the GPU grows with it, because the master is decoded at the FULL-RES target while that
    /// user's scrub frame is half their want).
    ///
    /// FALSIFIER (L28): pass `st.dim` straight to `downscale_rgba` inside `derive_fast_rgba` (i.e.
    /// drop the `fast_decode_target` call) and the subsample rows here redden at 4× the pixels.
    #[test]
    fn the_derive_produces_the_subsample_tier_s_true_ask() {
        // A 256×192 master standing in for the 2560 one — the arithmetic is scale-free.
        let (sw, sh) = (256u32, 192u32);
        let src = vec![64u8; (sw * sh * 4) as usize];
        let frost: crate::tick::FrostMap = Arc::new(Mutex::new(HashMap::new()));
        let misses = AtomicUsize::new(0);
        let job = |dim: u32, sup: bool| DeriveJob {
            ticket: Default::default(), id: 1, shot: crate::identity::live_id(1), gen: 1, rgba: src.clone(), w: sw, h: sh, dim, sup,
            gamut: Gamut::Srgb, managed: false, base: 0, src: DeriveSource::DetailMaster,
        };

        // SUPERSAMPLE: the ask IS the want.
        let (sup_frame, _) = derive_frame(job(128, true), &frost, false, &misses, true);
        assert_eq!((sup_frame.w, sup_frame.h), (128, 96), "the supersample tier asks for its want");

        // SUBSAMPLE: the ask is HALF the want — the user's explicit speed choice, and 4× fewer bytes
        // uploaded per frame than deriving at the want would produce.
        let (sub_frame, _) = derive_frame(job(128, false), &frost, false, &misses, true);
        assert_eq!(
            (sub_frame.w, sub_frame.h),
            (64, 48),
            "THE CLAIM: the subsample tier is served its TRUE ask, not the want it is clamped into"
        );
        assert_eq!(
            sub_frame.rgba.len() * 4,
            sup_frame.rgba.len(),
            "…which is exactly a quarter of the bytes — the size of the mistake this row exists for"
        );
        // …and BOTH are filed under the WANT bucket, which is the fast tier's own convention: the
        // two sampling tiers share one bucket and `sup` is what discriminates them.
        assert_eq!((sub_frame.dim, sub_frame.sup), (128, false));
        assert_eq!((sup_frame.dim, sup_frame.sup), (128, true));
    }

    /// v0.8.172 (G9) — **THE SETTINGS SHEET'S PUBLISH PACE IS ONE PREDICATE**, asked by both full-res
    /// publish sites.
    ///
    /// v0.8.170 added a second publish path (`DetailFromRam`, enqueued from `step_prefetch_detail`)
    /// that never met the v0.8.157 §4 gate at all, so a browse with the sheet open could stage ~19.7 MB
    /// onto Slint's own queue every tick — the queue the sheet's scroll is trying to present from.
    /// A RAM serve skips the DECODE, not the staging.
    ///
    /// FALSIFIER (L28): drop the `!c_outstanding` term and the displayed-shot row reddens (the frame
    /// the user is actually waiting on would be paced); drop the elapsed term and everything paces
    /// forever, including the first publish of a session.
    #[test]
    fn the_full_res_publish_pace_is_one_predicate_for_both_publish_sites() {
        let ms = |n: u64| Some(Duration::from_millis(n));

        // OFF: the sheet is closed. Nothing is ever paced, whatever the clock says.
        assert!(!full_res_publish_paced(false, false, ms(0)));

        // ON, speculative, and inside the window ⇒ HELD.
        assert!(full_res_publish_paced(true, false, ms(0)));
        assert!(full_res_publish_paced(true, false, ms(SETTINGS_PUBLISH_PACE_MS - 1)));
        // …and out the other side of it ⇒ published.
        assert!(!full_res_publish_paced(true, false, ms(SETTINGS_PUBLISH_PACE_MS)));

        // THE DISPLAYED SHOT IS NEVER PACED: while something is outstanding for `c` the user is
        // waiting on their own frame and everything drained in that window is theirs by construction.
        assert!(!full_res_publish_paced(true, true, ms(0)));

        // NO CLOCK YET (nothing has ever published) ⇒ the first publish goes straight out.
        assert!(!full_res_publish_paced(true, false, None));
    }

    /// v0.8.176 (W2), REWRITTEN TO THE GATE SHAPE v0.8.178 (W4) — **THE PACE ENGAGES WHILE THE
    /// USER'S HAND IS ON THE APP**, not only while the Settings sheet is open. Manifest #5(a)'s
    /// second clause, and now the whole five-row ladder that replaced its single window.
    ///
    /// EVERY v0.8.176 ROW IS STILL HERE, each carrying WHY its expectation is what it is under the
    /// new shape — no row was silently weakened. The two that MOVED are marked `CHANGED`, and both
    /// moved because of a W3 measurement rather than a convenience:
    /// - the 200 ms window is the MOTION clock's now, so the v0.8.176 rows that meant "an input
    ///   200 ms ago" are re-stated on the input clock, where they answer `Park` instead of `Pace`;
    /// - "a hand that stopped five seconds ago is not an interaction" still holds at 5 s, but 700 ms
    ///   does NOT — that is the burst falsifier's row, and it is the whole point of the tail.
    ///
    /// FALSIFIER (L28): drop the `interact_arm` hoist and the lever rows redden; drop row 4 and the
    /// tail rows redden; drop row 1 and every settings row reddens.
    #[test]
    fn the_publish_pace_engages_while_the_users_hand_is_on_the_app() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let quiet = ms(60_000); // a clock that has aged out of every window
        let gate = |s, m, i, a| speculative_publish_arm(s, m, i, a).gate();

        // ── THE v0.8.176 RED-FIRST ROW ── the hand is on the app, the sheet is closed. Through
        // v0.8.175: unpaced. v0.8.176: paced. v0.8.178: PARKED — same subject, stronger answer, and
        // the reason is W3's #2 (even held, the 250 ms pace admits ~716 MB/s of stagings onto the
        // renderer's own queue, which janks ~4 frames a second at gesture time).
        assert_eq!(
            gate(false, quiet, ms(100), true),
            PublishGate::Park,
            "an input 100 ms ago holds the burst with the sheet CLOSED — the v0.8.175 gap, closed"
        );

        // THE MOTION WINDOW'S TWO EDGES (v0.8.176's rows, re-stated on the clock that now owns the
        // 200 ms constant). Inside ⇒ Pace; at and past it ⇒ the ladder falls through, with no
        // hysteresis and no latch either way.
        assert_eq!(gate(false, ms(0), quiet, true), PublishGate::Pace);
        assert_eq!(gate(false, ms(MOTION_PACE_WINDOW_MS - 1), quiet, true), PublishGate::Pace);
        assert_eq!(
            gate(false, ms(MOTION_PACE_WINDOW_MS), quiet, true),
            PublishGate::Full,
            "a browse that stopped, with nothing else touched, releases exactly as it did"
        );
        assert_eq!(
            gate(false, quiet, quiet, true),
            PublishGate::Full,
            "a hand that stopped a minute ago is not an interaction — v0.8.176's row, unchanged"
        );

        // NEVER INTERACTED YET (a session that has only ever been looked at) ⇒ nothing to hold for.
        assert_eq!(gate(false, None, None, true), PublishGate::Full);

        // THE LEVER DISABLES THIS ARM AND ONLY THIS ARM — v0.8.176's rows verbatim in meaning.
        assert_eq!(
            gate(false, ms(0), ms(0), false),
            PublishGate::Full,
            "FALCON_INTERACT_PACE=0 takes the interaction arm out"
        );
        assert_eq!(
            gate(true, ms(0), ms(0), false),
            PublishGate::Pace,
            "…and leaves the settings-open arm exactly where v0.8.157 put it"
        );

        // THE SETTINGS ARM IS UNCHANGED IN BOTH DIRECTIONS: open throttles whatever the hand is
        // doing — and throttles it to PACE, never to PARK, because "not stopped, but throttled" is
        // the sheet's own ruling and row 1 is deliberately ahead of the park row to protect it.
        assert_eq!(gate(true, None, None, true), PublishGate::Pace);
        assert_eq!(gate(true, quiet, quiet, true), PublishGate::Pace);
        assert_eq!(
            gate(true, quiet, ms(0), true),
            PublishGate::Pace,
            "an open sheet does not become a park because the user also touched the app"
        );
        assert_eq!(gate(false, quiet, quiet, false), PublishGate::Full);
    }

    /// v0.8.178 (W4) — **THE GATE TABLE**: every row of the ladder, both edges of all three windows.
    ///
    /// The ladder is first-match-wins, so the rows that matter most are the ones where two could
    /// match at once; those have their own tests below (the R2 guard for 2-vs-3, the settings rows
    /// above for 1-vs-everything). This one pins the plain readings and the boundaries.
    #[test]
    fn the_speculative_publish_gate_answers_every_row_of_its_ladder() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let quiet = ms(60_000);
        let gate = |s, m, i, a| speculative_publish_arm(s, m, i, a).gate();

        // ROW 1 — the settings arm, whatever else is true.
        assert_eq!(gate(true, quiet, quiet, true), PublishGate::Pace);
        assert_eq!(gate(true, quiet, quiet, false), PublishGate::Pace);

        // ROW 2 — the browse window, and its far edge.
        assert_eq!(gate(false, ms(0), quiet, true), PublishGate::Pace);
        assert_eq!(gate(false, ms(MOTION_PACE_WINDOW_MS - 1), quiet, true), PublishGate::Pace);
        assert_eq!(gate(false, ms(MOTION_PACE_WINDOW_MS), quiet, true), PublishGate::Full);

        // ROW 3 — the park window, both edges. (`since_motion` held quiet so row 2 cannot answer.)
        assert_eq!(gate(false, quiet, ms(0), true), PublishGate::Park);
        assert_eq!(gate(false, quiet, ms(INTERACT_PARK_WINDOW_MS - 1), true), PublishGate::Park);
        assert_eq!(
            gate(false, quiet, ms(INTERACT_PARK_WINDOW_MS), true),
            PublishGate::Pace,
            "the park's far edge is the TAIL's near edge — there is no full-rate gap between them"
        );

        // ROW 4 — the tail, to its own far edge.
        assert_eq!(gate(false, quiet, ms(1_500), true), PublishGate::Pace);
        assert_eq!(gate(false, quiet, ms(INTERACT_PACE_TAIL_MS - 1), true), PublishGate::Pace);

        // ROW 5 — quiet. The runway fills at full rate, as it always has: W3 showed quiet bursts
        // cost nothing that matters, because nobody is gesturing at the frames being dropped.
        assert_eq!(gate(false, quiet, ms(INTERACT_PACE_TAIL_MS), true), PublishGate::Full);
        assert_eq!(gate(false, quiet, quiet, true), PublishGate::Full);
        // v0.8.178 (W4 TAIL): …and the five-second row spelled LITERALLY, because v0.8.176's doc
        // claimed "a hand that stopped five seconds ago is not an interaction" and no row asserted
        // that number — the nearest one used a 60 s `quiet`, which cannot tell a 3 s tail from a
        // 30 s one.
        assert_eq!(
            gate(false, quiet, ms(5_000), true),
            PublishGate::Full,
            "five seconds after the last input the burst has the queue back, unconditionally"
        );

        // THE NO-CLOCK ROWS — a session in which that surface has never been touched. `None` is not
        // "just now": a folder opened and left alone must reach full rate.
        assert_eq!(gate(false, None, None, true), PublishGate::Full);
        // CHANGED v0.8.178 tail (recency rule): a never-stamped motion clock is not "older" than
        // the input clock — the comparison is strict and `None` loses it — so this row answers the
        // TAIL's Pace rather than Park. Unreachable in the shipped app (both clocks are seeded at
        // boot, so `since_motion` is always `Some`), and the direction is the safe one: Pace holds
        // less than Park, so the recency rule can never over-park a session it knows nothing about.
        assert_eq!(
            gate(false, None, ms(100), true),
            PublishGate::Pace,
            "no browse EVER — so nothing proves the drag is the newer of the two"
        );
        assert_eq!(gate(false, ms(100), None, true), PublishGate::Pace, "a browse, and nothing else");

        // THE LEVER-OFF ROW — rows 2-4 all carry `interact_arm`, so with it off only the sheet can
        // hold anything. This is the A/B revert, and it must be total.
        for since_m in [ms(0), ms(300), quiet, None] {
            for since_i in [ms(0), ms(300), quiet, None] {
                assert_eq!(
                    gate(false, since_m, since_i, false),
                    PublishGate::Full,
                    "the lever off is the whole arm off"
                );
            }
        }
    }

    /// v0.8.178 (W4) — **THE FLAP FALSIFIER.** W3's reason #1, and the row that reddened first.
    ///
    /// RED-FIRST — RUN. Expressed against v0.8.177's `publish_pacing_engaged(false, Some(gap), true)`
    /// it failed on its first sample:
    /// `RED-FIRST: 300 ms into a MID-GESTURE event gap the burst must still be held`.
    /// That is not a hypothetical gap: the owner's `falcon.log` shows the 200 ms arm cycling
    /// ENGAGED/released every 200-800 ms in the MIDDLE of a gesture, and each release handed the
    /// queue back at full rate to a burst of ~180 MB stagings while his hand was still on the app.
    ///
    /// The fix is a WINDOW, not hysteresis: `INTERACT_PARK_WINDOW_MS` spans the observed gaps, and
    /// because it is only a window there is still no latch (L43) — the same clock that opens it
    /// closes it.
    ///
    /// FALSIFIER (L28): set `INTERACT_PARK_WINDOW_MS` back to 200 and every sample here reddens.
    ///
    /// v0.8.178 (W4 TAIL): the sample list now reaches the TOP of the owner's measured distribution.
    /// W3's own sentence is "every 200-800 ms mid-gesture" and W4 answered it with a 600 ms window,
    /// which leaves the 600-800 ms band re-opening dispatch and the drain in the middle of the very
    /// gestures the round exists to protect. 700 and 800 are RED against 600 and green at 900.
    #[test]
    fn the_publish_gate_holds_through_a_real_gestures_event_gaps() {
        let quiet = Some(Duration::from_millis(60_000));
        for gap in [300u64, 400, 500, 700, 800] {
            assert_eq!(
                speculative_publish_arm(false, quiet, Some(Duration::from_millis(gap)), true)
                    .gate(),
                PublishGate::Park,
                "{gap} ms into a MID-GESTURE event gap the burst is still held"
            );
        }
    }

    /// v0.8.178 (W4) — **THE BURST FALSIFIER.** A park that releases to full rate has not fixed the
    /// burst; it has moved it one park-window later, into a hand that is very often still working.
    ///
    /// RED-FIRST — RUN. Against v0.8.177's predicate this row read:
    /// `RED-FIRST: 700 ms after the last input the backlog must drain PACED, never at full rate`
    /// and failed — 700 ms was outside the one 200 ms window, so the answer was "nothing is paced".
    ///
    /// CHANGED v0.8.178 tail: the first sample was the literal 700 ms, which stopped meaning "just
    /// after the release" the moment the park window widened to 900 — it reddened as `Park`, which
    /// is the CORRECT answer for 700 ms now. The row is stated relative to the constant instead, so
    /// it keeps asserting the thing it was written to assert (a release drains paced) at whatever
    /// the window is.
    ///
    /// FALSIFIER (L28): delete row 4 and this reddens at every sample in the tail.
    #[test]
    fn a_park_release_never_hands_the_queue_back_at_full_rate() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let quiet = ms(60_000);
        assert_eq!(
            speculative_publish_arm(false, quiet, ms(INTERACT_PARK_WINDOW_MS + 100), true).gate(),
            PublishGate::Pace,
            "100 ms after the park released, the backlog drains PACED"
        );
        // …and it keeps draining paced for the whole tail, then goes full-rate at its far edge — by
        // which time the hand has been off the app for three seconds.
        assert_eq!(speculative_publish_arm(false, quiet, ms(2_999), true).gate(), PublishGate::Pace);
        assert_eq!(speculative_publish_arm(false, quiet, ms(3_000), true).gate(), PublishGate::Full);
    }

    /// v0.8.195 (EFFICIENCY MODE, consumer 2) — **A QUIET BURST IS PACED; A GESTURE'S PARK IS NOT
    /// TOUCHED.**
    ///
    /// The promotion is applied to the ladder's ANSWER and only to its `Full` arms, so the whole
    /// theorem is two-sided: on battery, the row that used to hand the queue back at full rate now
    /// paces; and every row that already held something holds exactly as much as it did on mains.
    /// A posture that made a battery browse hold LESS than a mains one would be worse than no
    /// posture, and applying the promotion in front of the ladder would have done precisely that.
    ///
    /// The last block is the L43 half: with the posture released the arm is the ladder's own answer
    /// for every one of the six rows, byte for byte.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): return `arm` unconditionally from
    /// `efficiency_publish_arm` and the `Quiet` row reads "a quiet burst on battery is PACED, not
    /// handed back at full rate"; drop the `PublishGate::Full` guard so every row is promoted and
    /// the `Gesture` row reads "a gesture's park survives the posture"; map `GateArm::Efficiency`
    /// to `PublishGate::Full` in `gate()` and the first row reddens.
    #[test]
    fn the_efficiency_posture_paces_a_quiet_burst_and_never_unparks_a_gesture() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let quiet = ms(60_000);
        let eff = |a: GateArm| efficiency_publish_arm(a, true);

        // THE WIN: the one row that answers Full on a live lever is the one the burst lives in.
        let q = speculative_publish_arm(false, quiet, quiet, true);
        assert_eq!(q, GateArm::Quiet, "precondition — the ladder's row 5");
        assert_eq!(eff(q), GateArm::Efficiency);
        assert_eq!(
            eff(q).gate(),
            PublishGate::Pace,
            "a quiet burst on battery is PACED, not handed back at full rate"
        );
        // …and the disarmed lever's Full is promoted too: FALCON_INTERACT_PACE=0 is a different
        // lever with a different subject, and it does not speak for this one.
        let d = speculative_publish_arm(false, quiet, quiet, false);
        assert_eq!(d, GateArm::Disarmed, "precondition — the lever's own row");
        assert_eq!(eff(d).gate(), PublishGate::Pace);

        // THE GUARD: nothing that already holds is loosened.
        let g = speculative_publish_arm(false, quiet, ms(100), true);
        assert_eq!(g, GateArm::Gesture, "precondition — the ladder's row 3");
        assert_eq!(eff(g), GateArm::Gesture, "a gesture's park survives the posture");
        assert_eq!(eff(g).gate(), PublishGate::Park);
        for (a, name) in [
            (speculative_publish_arm(true, quiet, quiet, true), "the sheet"),
            (speculative_publish_arm(false, ms(50), quiet, true), "a live browse"),
            (speculative_publish_arm(false, quiet, ms(1_500), true), "a gesture's tail"),
        ] {
            assert_eq!(eff(a), a, "{name} already paces — the posture may not rename its row");
        }

        // THE FAST TIER IS NOT HELD by this row (see `fast_hold_engaged`'s own note).
        assert!(!fast_hold_engaged(GateArm::Efficiency, quiet, quiet));

        // L43: released, the arm is the ladder's answer for every row, byte for byte.
        for arm in [
            GateArm::Sheet,
            GateArm::Browse,
            GateArm::Gesture,
            GateArm::Tail,
            GateArm::Quiet,
            GateArm::Disarmed,
        ] {
            assert_eq!(efficiency_publish_arm(arm, false), arm, "released changes nothing");
        }

        // …and the row has a sentence of its own, which no other row may claim (the U15 discipline
        // the whole posture log follows).
        let line = publish_gate_posture_line(GateArm::Efficiency, false);
        assert!(line.contains("EFFICIENCY MODE"), "{line}");
        assert!(!line.contains("PARKED"), "a paced row may not claim the park's holds: {line}");
        assert!(
            !publish_gate_posture_line(GateArm::Quiet, false).contains("EFFICIENCY"),
            "…and the quiet row may not claim this one"
        );
    }

    /// v0.8.178 (W4) — **THE R2 GUARD.** v0.8.175 ruled the zoomed wheel "in most cases truly always
    /// sharp", and it earns that by consuming full-res arrivals DURING a spin. A browse must
    /// therefore never park.
    ///
    /// RED-FIRST — RUN. This one is not expressible against v0.8.177 (there was no `Park` state to
    /// falsify), so it was run against the NAIVE ladder instead: with rows 2 and 3 in the other
    /// order — park-before-motion, which is what you write if you think of the two clocks as one
    /// "did the user touch the app" question — the COMBO row below failed:
    /// `MOTION PRECEDENCE: a browse whose own side effects stamp the input clock is still a browse,
    /// and its arrivals are paced rather than parked — left: Park right: Pace`.
    /// That ordering is reachable in the real app, not just in a test: the folder-grid dock's
    /// follow-recenter writes `grid-vp-y` on a current-shot CHANGE, and the tick reads that mirror as
    /// a panel scroll — so a wheel browse over an open grid dock stamps the input clock as a side
    /// effect of browsing, and the naive ladder would park that browse's own runway.
    ///
    /// FALSIFIER (L28): swap rows 2 and 3 in `speculative_publish_arm` and both rows here redden.
    #[test]
    fn a_live_wheel_spin_is_paced_never_parked() {
        let ms = |n: u64| Some(Duration::from_millis(n));

        // A spin 50 ms ago, with an input clock TEN SECONDS stale — the plain reading.
        assert_eq!(
            speculative_publish_arm(false, ms(50), ms(10_000), true).gate(),
            PublishGate::Pace,
            "a live spin keeps its paced arrivals"
        );

        // …AND THE COMBO ROW, which is the one that actually bites: both clocks fresh. Motion wins.
        assert_eq!(
            speculative_publish_arm(false, ms(50), ms(50), true).gate(),
            PublishGate::Pace,
            "MOTION PRECEDENCE: a browse whose own side effects stamp the input clock is still a \
             browse, and its arrivals are paced rather than parked"
        );
        assert_eq!(
            speculative_publish_arm(false, ms(MOTION_PACE_WINDOW_MS - 1), ms(0), true).gate(),
            PublishGate::Pace,
            "…right up to the last millisecond of the browse window"
        );
    }

    /// v0.8.178 (W4) — **THE GATE IS THE ONE PREDICATE BOTH PUBLISH SITES ASK**, and its `Pace` arm
    /// IS v0.8.157's rule rather than a copy of it.
    ///
    /// The `Park` arm is that same rule with an infinite constant. What must NOT differ between the
    /// three states is the displayed-shot exemption: pacing may never delay what the user is LOOKING
    /// AT, on any arm, in any state. That is the last row of each block.
    ///
    /// FALSIFIER (L28): map `Park` to `false` and the park block reddens; drop `!c_outstanding` from
    /// the `Park` arm and its displayed row reddens; call `full_res_publish_paced(false, ..)` from
    /// the `Pace` arm and the whole pace block reddens.
    #[test]
    fn the_publish_gate_is_the_one_predicate_both_publish_sites_ask() {
        let ms = |n: u64| Some(Duration::from_millis(n));

        // FULL — nothing is ever held, whatever the clocks say.
        assert!(!full_res_publish_held(PublishGate::Full, false, ms(0)));
        assert!(!full_res_publish_held(PublishGate::Full, true, ms(0)));

        // PACE — v0.8.157's rows, reached through the gate: inside the window held, at and past it
        // published, no clock at all published, displayed shot never held.
        assert!(full_res_publish_held(PublishGate::Pace, false, ms(0)));
        assert!(full_res_publish_held(PublishGate::Pace, false, ms(SETTINGS_PUBLISH_PACE_MS - 1)));
        assert!(!full_res_publish_held(PublishGate::Pace, false, ms(SETTINGS_PUBLISH_PACE_MS)));
        assert!(!full_res_publish_held(PublishGate::Pace, false, None));
        assert!(!full_res_publish_held(PublishGate::Pace, true, ms(0)));

        // PARK — held regardless of how long ago the last publish went out, which is exactly what
        // "paced with an infinite constant" means. There is no clock that lets a park through.
        assert!(full_res_publish_held(PublishGate::Park, false, ms(0)));
        assert!(full_res_publish_held(PublishGate::Park, false, ms(10_000)));
        assert!(full_res_publish_held(PublishGate::Park, false, None));
        assert!(
            !full_res_publish_held(PublishGate::Park, true, ms(0)),
            "THE INVARIANT: the frame the user is waiting on is not speculation and is never held"
        );
    }

    /// v0.8.178 (W4) — **A PARKED GATE SENDS NO NEW SPECULATIVE DETAIL ASK**, and holds nothing else.
    ///
    /// W3's reason #3: the publish pace never touched the 48 MP decodes the runway keeps handing to
    /// nvJPEG on the RENDER GPU, and the owner's "first 1-5 s" of a zoom-drag IS that refill —
    /// smoothness returns exactly when `dec` reaches 0.
    ///
    /// The step-level row that proves the ask site actually asks this lives beside the tier
    /// (`a_parked_gate_dispatches_no_new_speculative_detail_ask`); these are the predicate's own.
    #[test]
    fn only_a_park_holds_a_speculative_dispatch() {
        // The hold, and its one exemption.
        assert!(speculative_dispatch_held(PublishGate::Park, false));
        assert!(
            !speculative_dispatch_held(PublishGate::Park, true),
            "THE INVARIANT: the displayed shot's own ask always leaves"
        );

        // PACE DOES NOT HOLD DISPATCH. This is the browse row in disguise: a spin answers `Pace`,
        // and a spin that could not refill its runway would starve the very frames v0.8.175's
        // always-sharp wheel is waiting on.
        assert!(!speculative_dispatch_held(PublishGate::Pace, false));
        assert!(!speculative_dispatch_held(PublishGate::Pace, true));
        // …and the settings sheet reaches this predicate ONLY as `Pace`, so an open sheet still
        // banks sharp frames while it is open — the ruling's "not stopped, but throttled".
        assert!(!speculative_dispatch_held(PublishGate::Full, false));
        assert!(!speculative_dispatch_held(PublishGate::Full, true));
    }

    /// v0.8.179 (W4 wave 2) — **THE BROWSE GUARD: NO POSTURE A LIVE BROWSE PRODUCES MAY EVER HOLD A
    /// FAST FRAME.** This is the row that makes the fast tier's semantics different from the detail
    /// tier's, so it is deliberately driven through the REAL ladder rather than asserted against a
    /// hand-picked value — the claim is about what the app is actually in while the owner spins the
    /// wheel, not about a value some code path might pass.
    ///
    /// Fast frames are the browse currency, and a PACED posture over this tier is not a throttle:
    /// one publish per 250 ms against an 80-frame `win=53+26` window is ~20 s to refill. So Browse
    /// AND a tail the browse owns must both leave the tier completely free.
    ///
    /// **THE TAIL ROW CHANGED IN THE WAVE-2 TAIL, and the change is a NARROWING, not a weakening.**
    /// It used to assert that every `Tail` frees the tier. That is now false for HALF of `Tail` and
    /// deliberately so (see `the_fast_hold_survives_an_inspection_pause`): what the browse guard
    /// actually needs is that a tail **the BROWSE owns** — motion newer than the input residue — is
    /// free. **The sample moved to say that** (v0.8.179 wave-2 tail 2, verifier Y-6 — the tail's own
    /// note claimed the sample was unchanged, which was false): wave 2 asserted on `(motion 2500,
    /// input 1500)`, which is the input-newer case and is now correctly HELD; this row asserts on
    /// `(motion 250, input 1500)`, the browse-newer case. The old sample was never the browse guard's
    /// subject — it just happened to pass while every tail was free.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `input_is_newer` term from `fast_hold_engaged` and
    /// the tail block below reddens — every tail would hold, and the browse between two slow wheel
    /// notches is a tail.
    #[test]
    fn a_live_browse_never_holds_a_fast_frame() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let arm_of = |motion: Option<Duration>, input: Option<Duration>| {
            speculative_publish_arm(false, motion, input, true)
        };
        let held = |motion: Option<Duration>, input: Option<Duration>| {
            fast_speculation_held(fast_hold_engaged(arm_of(motion, input), motion, input), false)
        };

        // A LIVE SPIN — motion 50 ms ago, no input for 10 s. v0.8.175's always-sharp wheel is
        // consuming these frames in real time.
        assert_eq!(arm_of(ms(50), ms(10_000)), GateArm::Browse, "the ladder's row 2 — precondition");
        assert!(
            !held(ms(50), ms(10_000)),
            "THE GUARD: a live browse's own window refill is never held, not even for a frame \
             nobody is looking at yet — those frames ARE what the spin is about to show"
        );

        // …AND THE BROWSE BETWEEN TWO SLOW WHEEL NOTCHES, which lands in `Tail`: the motion window
        // has expired (250 > 200 ms) but a gesture's input residue from 1.5 s ago is still inside
        // the 3 s tail. The MOTION is the newer of the two, so the last thing the user did was
        // browse, and this window refill is what they are consuming right now.
        assert_eq!(arm_of(ms(250), ms(1_500)), GateArm::Tail, "the ladder's row 4 — precondition");
        assert!(
            !held(ms(250), ms(1_500)),
            "THE GUARD, second half: a tail the BROWSE owns is free — ~4 frames/s over an 80-frame \
             window is an outage, and this is the browse's own window"
        );

        // THE OPEN SETTINGS SHEET frees this tier too, and its fast-tier lever is a different
        // mechanism entirely (the costly concurrency budget in `step_prefetch_fast`).
        let sheet = speculative_publish_arm(true, ms(50), ms(10_000), true);
        assert_eq!(sheet, GateArm::Sheet);
        assert!(!fast_speculation_held(fast_hold_engaged(sheet, ms(50), ms(10_000)), false));

        // QUIET and DISARMED hold nothing either, as before this wave.
        assert!(!held(ms(9_000), ms(9_000)));
        let off = speculative_publish_arm(false, ms(0), ms(0), false);
        assert_eq!(off, GateArm::Disarmed);
        assert!(!fast_speculation_held(fast_hold_engaged(off, ms(0), ms(0)), false));

        // AND THE ONE POSTURE THAT DOES HOLD: a stage/panel gesture that is the newest thing the
        // user did. This is the whole wave.
        assert_eq!(arm_of(ms(400), ms(30)), GateArm::Gesture, "the ladder's row 3 — precondition");
        assert!(
            held(ms(400), ms(30)),
            "THE WAVE: during a live drag or panel scroll the speculative fast refill yields"
        );
    }

    /// v0.8.179 (W4 wave-2 tail) — **THE HOLD SURVIVES AN INSPECTION PAUSE** (skeptic A, O-1).
    ///
    /// Hold the mouse still for 900 ms with the button down — a zoom inspection pause, which is what
    /// a person DOES with a photograph — and wave 2's `Park`-keyed hold fell off while the hand was
    /// still on the mouse. At that instant the entire held `drain_buf` drained unpaced AND
    /// `step_prefetch_fast` re-dispatched the full `win=53+26` want set to 18 workers: ~1.2–1.8 s of
    /// staging contention delivered into the middle of the gesture. That is v0.8.176's flap moved one
    /// tier over, with an UNPACED release — the detail tier survives the same transition only because
    /// its tail release is paced at 4/s, which this tier has no equivalent of.
    ///
    /// The rule: hold through the tail while the INPUT clock is still the newer of the two. The row
    /// below walks the three intervals the hand actually passes through.
    ///
    /// RED-FIRST — RUN. Against the shipped wave-2 predicate the pause row failed:
    /// `THE FIX: a hand paused mid-gesture is still a hand on the app — the release would be an
    /// unpaced ~80-frame burst`.
    ///
    /// FALSIFIER (L28): return `false` for `GateArm::Tail` in `fast_hold_engaged` and the pause row
    /// reddens; return `true` for it unconditionally and `a_live_browse_never_holds_a_fast_frame`'s
    /// tail row reddens.
    #[test]
    fn the_fast_hold_survives_an_inspection_pause() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let held = |motion: Option<Duration>, input: Option<Duration>| {
            let arm = speculative_publish_arm(false, motion, input, true);
            fast_speculation_held(fast_hold_engaged(arm, motion, input), false)
        };
        // The hand has not browsed in minutes; only the drag/zoom clock is moving.
        let idle_browse = ms(600_000);

        // (1) THE GESTURE ITSELF — inside the park window. Held, as wave 2 shipped it.
        assert!(held(idle_browse, ms(30)));

        // (2) THE PAUSE — 950 ms since the last drag event, past the 900 ms park window, so the arm
        //     has already fallen to `Tail`. The hand has not moved and has not let go.
        assert_eq!(
            speculative_publish_arm(false, idle_browse, ms(950), true),
            GateArm::Tail,
            "the precondition: the arm HAS dropped out of the park — that is not in dispute"
        );
        assert!(
            held(idle_browse, ms(950)),
            "THE FIX: a hand paused mid-gesture is still a hand on the app — the release would be \
             an unpaced ~80-frame burst"
        );
        assert!(held(idle_browse, ms(2_999)), "…and it holds to the very end of the tail");

        // (3) THE HAND COMES OFF — past the 3 s tail, the arm is `Quiet` and the burst is released
        //     at full rate, which is v0.8.178's ruling: nobody is watching the frames being dropped.
        assert_eq!(
            speculative_publish_arm(false, idle_browse, ms(3_001), true),
            GateArm::Quiet,
            "the precondition of the release"
        );
        assert!(!held(idle_browse, ms(3_001)), "THE EXIT: three seconds of an idle hand releases it");

        // …AND A BROWSE RELEASES IT ON THE NEXT TICK, without waiting for the tail. This is the
        // guarantee the tail hold must not cost: the user pauses mid-zoom, then spins the wheel.
        assert!(!held(ms(10), ms(950)), "a browse takes the posture back immediately");
    }

    /// v0.8.179 (W4 wave-2 tail) — **A FILM-STRIP GESTURE IS A GESTURE** (skeptic A, O-2).
    ///
    /// The strip's direct-manipulation gestures changed `current` only incidentally, so they stamped
    /// NEITHER clock and got zero park protection: the full speculative burst ran against a hand
    /// that was dragging pixels under the cursor. They stamp `last_input` now, exactly as the stage
    /// pan does. There are **THREE** of them (v0.8.179 wave-2 tail 2, verifier O-3 — the wave-2 tail
    /// enumerated two and missed one): `on_film_scroll` (wheel over the strip), `on_film_drag_move`
    /// (1:1 drag) and `on_film_seek` (the mini scrollbar's press-drag, `moved => pressed`). The
    /// WIRING is verified by inspection — a Slint callback body is not reachable from a test — and
    /// what this row pins is the CONSEQUENCE, which is the part a later round could break without
    /// touching those three lines: the clocks a strip gesture produces must reach the park, and must
    /// yield it to a browse.
    ///
    /// **PARKING COSTS THE STRIP NOTHING.** It draws THUMBS, and the thumb pipeline is exempt from
    /// every hold in this round by design; what parks is the full-res and scrub speculation the
    /// strip does not read.
    ///
    /// **WHAT RELEASES IT AFTERWARDS (corrected, v0.8.179 wave-2 tail 2, verifier Y-1).** The wave-2
    /// tail's last block claimed the drag's "follow machinery" could move `current` and hand the
    /// posture to a browse. THAT PATH DOES NOT EXIST: `on_film_drag_move` sets `film_follow = false`
    /// and never touches `current` — scrolling the strip is deliberately not a navigation. The
    /// release comes from the next deliberate nav (a click on a strip thumb, an arrow key, a stage
    /// wheel), each of which stamps the MOTION clock, or from the 3 s tail if the user just stops.
    /// The assertion below is unchanged and still true; only the sentence explaining it was wrong.
    #[test]
    fn a_film_strip_gesture_parks_speculation_like_any_other() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let arm = |m, i| speculative_publish_arm(false, m, i, true);
        let idle_browse = ms(600_000); // the strip is being dragged; `current` has not moved

        // A LIVE STRIP DRAG — `last_input` stamped on every move event, nothing else recent.
        assert_eq!(arm(idle_browse, ms(16)), GateArm::Gesture, "the strip drag reaches the park");
        assert!(fast_hold_engaged(arm(idle_browse, ms(16)), idle_browse, ms(16)));
        // …and a pause between two drag pushes keeps it, by the same rule as a stage drag.
        assert!(fast_hold_engaged(arm(idle_browse, ms(1_200)), idle_browse, ms(1_200)));

        // AND THE NAV THAT FOLLOWS TAKES IT BACK. A click on a strip thumb (or an arrow key, or a
        // stage wheel) stamps the MOTION clock, which wins the recency rule on the next tick — the
        // frames the browse is about to show are the browse's, and it gets its window at full rate.
        assert_eq!(arm(ms(10), ms(16)), GateArm::Browse, "motion takes precedence, as row 2 says");
        assert!(!fast_hold_engaged(arm(ms(10), ms(16)), ms(10), ms(16)));
    }

    /// v0.8.179 (W4 wave-2 tail 2) — **A STRIP SCROLL AGAINST THE END IS NOT A GESTURE**
    /// (verifier Y-1).
    ///
    /// The tail's new strip stamps re-introduced the class the zoom fix had removed one tail
    /// earlier: a wheel notch over a strip already hard against either end moves nothing — the tick
    /// clamps `film_target` on its next pass — yet the handler stamped `last_input` on the way past
    /// and armed the whole posture for a gesture the app was about to discard.
    ///
    /// The bounds are the ones `filmstrip::step_filmstrip` publishes from its own `clamp_pos`, so the handler
    /// is not carrying a second copy of the strip geometry. The WIRING (two handlers consult it, the
    /// step publishes it) is inspection-verified; this row pins the decision.
    #[test]
    fn a_strip_scroll_against_the_end_is_not_a_gesture() {
        let bounds = (3.0f32, 37.0f32); // a 40-shot folder wider than the strip

        // AT THE ENDS, in the direction that cannot move: nothing, so no stamp and no write.
        assert_eq!(film_scroll_target(37.0, 39.0, bounds), None, "already at the far end");
        assert_eq!(film_scroll_target(3.0, 1.0, bounds), None, "already at the near end");

        // …AND THE OTHER DIRECTION FROM THE SAME PLACE still works — an end-stop is not a dead strip.
        assert_eq!(film_scroll_target(37.0, 35.0, bounds), Some(35.0));
        assert_eq!(film_scroll_target(3.0, 5.0, bounds), Some(5.0));

        // AN ORDINARY NOTCH mid-strip, and one that RUNS INTO the end: the second still moves, and
        // it lands exactly where the tick would have clamped it — the strip does not overshoot and
        // then snap back.
        assert_eq!(film_scroll_target(20.0, 22.0, bounds), Some(22.0));
        assert_eq!(film_scroll_target(36.0, 38.0, bounds), Some(37.0), "clamped, but it MOVED");

        // A FOLDER THAT FITS THE STRIP WHOLE has one legal position, published as `(f, f)`, so every
        // scroll over it is a no-op — which is what the strip does on screen.
        assert_eq!(film_scroll_target(4.5, 6.5, (4.5, 4.5)), None);

        // THE SEED, before the first strip tick has published anything: wide open, so an early event
        // stamps. A stamp too many costs a park; a stamp too few costs the gesture its protection.
        assert_eq!(film_scroll_target(20.0, 22.0, (0.0, f32::MAX)), Some(22.0));

        // …and the threshold is `filmstrip::step_filmstrip`'s own arrival epsilon, not `f32` equality.
        assert_eq!(film_scroll_target(20.0, 20.0 + FILM_TARGET_EPS / 2.0, bounds), None);
    }

    /// v0.8.179 (W4 wave-2 tail) — **OUTSIDE THE TAIL THE HOLD IS A FUNCTION OF THE ARM ALONE.**
    ///
    /// This is what lets `publish_gate_posture_line` fork on `fast_hold` for the tail sentence only:
    /// for the other five arms the bool carries no information, so those five sentences cannot be
    /// wrong about it whatever the clocks say. Asserted rather than assumed, because the whole
    /// wave-1 tail was about a log sentence describing a state the app was not in.
    #[test]
    fn the_fast_hold_is_a_function_of_the_arm_alone_outside_the_tail() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        // Every ordering of the two clocks, including the `None` rows, against every non-tail arm.
        let clocks = [
            (ms(0), ms(0)), (ms(0), ms(5_000)), (ms(5_000), ms(0)), (None, ms(0)), (ms(0), None),
            (None, None),
        ];
        for (m, i) in clocks {
            assert!(fast_hold_engaged(GateArm::Gesture, m, i), "a live gesture always holds");
            for arm in [GateArm::Sheet, GateArm::Browse, GateArm::Quiet, GateArm::Disarmed] {
                assert!(!fast_hold_engaged(arm, m, i), "{arm:?} never holds this tier");
            }
        }
        // …and `Tail` is the ONE arm that reads the clocks, which is why the log keys on the pair.
        assert!(fast_hold_engaged(GateArm::Tail, ms(5_000), ms(1_000)));
        assert!(!fast_hold_engaged(GateArm::Tail, ms(1_000), ms(5_000)));
        assert!(!fast_hold_engaged(GateArm::Tail, ms(1_000), ms(1_000)), "EQUAL is not newer");
        assert!(!fast_hold_engaged(GateArm::Tail, None, ms(1_000)), "a never-stamped browse is not older");
    }

    /// v0.8.179 (W4 wave-2 tail) — **A NO-OP ZOOM NOTCH IS NOT A GESTURE** (skeptic A, Y-2).
    ///
    /// `on_zoom_at` stamped the input clock ABOVE its own clamp early-return, so a wheel notch at
    /// `zoom == 1.0` (zooming out) or at `MAX_ZOOM` (zooming in) — which changes nothing the user can
    /// see — armed the entire interaction posture for the window's length: the fast tier held, the
    /// detail tier parked, the drain took one frame a tick. A user at the ends of the zoom range
    /// spins the wheel exactly like a user in the middle of it.
    ///
    /// The stamp now sits below this predicate at main.rs's `on_zoom_at`. That WIRING is verified by
    /// inspection (a `return` inside a Slint callback is not reachable from a test); what this row
    /// pins is the decision the wiring consumes.
    #[test]
    fn a_no_op_zoom_notch_is_not_a_gesture() {
        const MAXZ: f32 = 8.0;
        // THE TWO CLAMPED ENDS — nothing moves, so nothing may be stamped.
        assert_eq!(zoom_notch_target(1.0, -1.0, MAXZ), None, "already fit to the stage");
        assert_eq!(zoom_notch_target(MAXZ, 1.0, MAXZ), None, "already at maximum zoom");

        // A REAL NOTCH still stamps, at both ends of the range and in the middle.
        assert!(zoom_notch_target(1.0, 1.0, MAXZ).is_some_and(|z| z > 1.0), "zoom in from the fit");
        assert!(zoom_notch_target(MAXZ, -1.0, MAXZ).is_some_and(|z| z < MAXZ), "zoom out from max");
        assert_eq!(zoom_notch_target(2.0, 1.0, MAXZ), Some(2.2), "the shipped 1.1 step, unchanged");

        // …and the clamp is the shipped one: a notch cannot leave the range in either direction.
        assert_eq!(zoom_notch_target(1.05, -1.0, MAXZ), Some(1.0), "clamped to the fit, not below");
        assert!(zoom_notch_target(MAXZ - 0.1, 1.0, MAXZ).is_some_and(|z| z <= MAXZ));
    }

    /// v0.8.179 (W4 wave 2) — **AND THE PICTURE ON THE SCREEN IS NEVER HELD**, whatever the hold
    /// says. Same invariant as every other site: it yields the speculative burst and only the
    /// speculative burst.
    ///
    /// FALSIFIER (L28): drop the `!displayed` term from `fast_speculation_held` and every row here
    /// reddens — the user's own photograph would stop being decoded and stop reaching the screen the
    /// moment they touched the app.
    #[test]
    fn the_displayed_shots_fast_frame_is_never_held() {
        assert!(!fast_speculation_held(true, true));
        assert!(fast_speculation_held(true, false));
        // …and `displayed` is `displayed_shot`, which in compare names BOTH halves. Spelled here
        // through the same function the sites call, so the exemption cannot mean one thing in the
        // predicate's test and another at the tier.
        let half_b = displayed_shot(12, 7, true, 7, 12, 40);
        assert!(!fast_speculation_held(true, half_b), "an on-screen half publishes");
    }

    /// v1.0.0-rc (FIX 2026-09-07 (b)) — **AND NEITHER IS THE HOVER PREVIEW'S OWN FRAME**, which is
    /// the second kind of explicit work this tier does.
    ///
    /// [`displayed_shot`] answers "is this frame on the screen". A hovered Review tile is far from
    /// `c` BY DEFINITION — a tile inside the prefetch window already has its frame and would not be
    /// asking — so it is never `displayed`, and before this fix its frame waited in
    /// `render_upload::step_upload_fast`'s `drain_buf` for the whole 3 000 ms input tail that the panel
    /// scroll which REACHED the tile had itself just stamped.
    ///
    /// The last leg spells the `displayed` term through [`displayed_shot`] itself, exactly as the
    /// row above does, so the exemption cannot mean one thing in this table and another at the two
    /// drain sites.
    ///
    /// FALSIFIER (L28), RUN: drop the `hover_ask == id as i64` term from [`fast_frame_exempt`] and
    /// this row reddens at `the hover's own ask is explicit work`; drop the `displayed` term and it
    /// reddens one leg earlier, at `the displayed shot, with no hover anywhere`.
    #[test]
    fn the_hover_previews_frame_is_explicit_work() {
        // NO ASK (-1) — the ordinary speculative frame, and the displayed shot, both unchanged.
        assert!(!fast_frame_exempt(23, false, -1), "no ask and not on screen — speculation");
        assert!(fast_frame_exempt(23, true, -1), "the displayed shot, with no hover anywhere");
        // THE ASK, AND ONLY THE ASK.
        assert!(fast_frame_exempt(23, false, 23), "the hover's own ask is explicit work");
        assert!(!fast_frame_exempt(24, false, 23), "…and its neighbour is not");
        // …and `displayed` is `displayed_shot`, which in compare names BOTH halves.
        let half_b = displayed_shot(12, 7, true, 7, 12, 40);
        assert!(fast_frame_exempt(12, half_b, -1), "an on-screen compare half is explicit too");
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **AND THE FRAME A BLOCKED BROWSE IS WAITING FOR
    /// IS EXPLICIT WORK TOO**, which is the THIRD kind and the one no distance test can see.
    ///
    /// R2. [`displayed_shot`] answers "is it on the screen"; the frame §43's advance gate is blocked
    /// on is on nobody's screen — that is precisely why the browse is stopped — and it is not `c`,
    /// so before this round every hold in the detail tier called it speculation. The last leg spells
    /// the `displayed` term through [`displayed_shot`] itself, exactly as the two rows above do, so
    /// the exemption cannot mean one thing in this table and another at the four sites.
    ///
    /// FALSIFIER (L28), RUN: drop the `awaited == id as i64` term from [`detail_frame_explicit`] and
    /// this row reddens at `the frame the browse is blocked on is explicit work`; drop the
    /// `displayed` term and it reddens one leg earlier, at `the displayed shot, with no browse
    /// blocked anywhere`.
    #[test]
    fn the_awaited_full_res_frame_is_explicit_work() {
        // NO BLOCK (-1) — the ordinary speculative neighbour, and the displayed shot, unchanged.
        assert!(!detail_frame_explicit(8, false, -1), "nothing awaited and not on screen");
        assert!(detail_frame_explicit(7, true, -1), "the displayed shot, with no browse blocked anywhere");
        // THE BLOCK, AND ONLY THE BLOCK.
        assert!(detail_frame_explicit(8, false, 8), "the frame the browse is blocked on is explicit work");
        assert!(!detail_frame_explicit(9, false, 8), "…and the next one along is not");
        // …and `displayed` is `displayed_shot`, which in compare names BOTH halves.
        let half_b = displayed_shot(12, 7, true, 7, 12, 40);
        assert!(detail_frame_explicit(12, half_b, -1), "an on-screen compare half is explicit too");
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **THE AWAITED MIRROR IS WRITTEN EVERY TICK, WHICH
    /// IS WHAT STOPS IT BEING A LATCH.**
    ///
    /// Ledger L43: a favourable posture that can only ever be SET is a one-way trap. `main.rs` calls
    /// this once per tick with both browse steps' answers and stores the result whatever it is, so
    /// the tick on which a key is released or a wheel goes stale withdraws the exemption by
    /// construction rather than by a second rule somebody has to remember to write.
    ///
    /// FALSIFIER (L28), RUN: make the no-block answer `0` instead of `-1` and the first leg reddens
    /// at `no block, no ask — the mirror is cleared, not held`; swap the two arguments and the tie
    /// leg reads `left: 9 right: 8`.
    #[test]
    fn the_awaited_mirror_is_written_every_tick() {
        assert_eq!(
            detail_awaited_mirror(None, None),
            -1,
            "no block, no ask — the mirror is cleared, not held"
        );
        assert_eq!(detail_awaited_mirror(Some(8), None), 8, "the held arrow's own blocked index");
        assert_eq!(detail_awaited_mirror(None, Some(9)), 9, "…and the wheel's, when it is the one");
        assert_eq!(
            detail_awaited_mirror(Some(8), Some(9)),
            8,
            "the held key owns navigation, so it owns the answer (HELD_KEY_OWNS_NAV)"
        );
        assert_eq!(detail_awaited_mirror(Some(0), None), 0, "index 0 is a real index, not a sentinel");
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **AND THE EXPLICIT SET BOTH EVICTIONS ASK HOLDS
    /// IT.**
    ///
    /// The RAM resident at `awaited` is what `step_prefetch_detail`'s RAM serve publishes into
    /// `detail.cache`, i.e. into the exact map the advance gate is blocked on. `L2Store`'s eviction
    /// takes the FARTHEST entry from `c` first and the awaited frame is `c ± 1`, so it is not the
    /// first victim by distance — but it is one over-budget deposit away from being taken on a
    /// store whose contents are all near `c`, and the cost of taking it is a whole decode of the
    /// frame the browse is stopped for.
    ///
    /// FALSIFIER (L28), RUN: drop the `|| self.awaited == id as i64` term from [`ExplicitSet::holds`]
    /// and the third leg reddens at `the frame the browse is blocked on may not be evicted`.
    #[test]
    fn the_explicit_set_holds_the_frame_the_browse_is_blocked_on() {
        // No block: the set is exactly what round X1 left it.
        let plain = ExplicitSet::new(7, false, 0, 0, 40, None, -1);
        assert!(plain.holds(7), "the displayed shot");
        assert!(!plain.holds(8), "…and its neighbour is ordinary speculation");
        // The block.
        let blocked = ExplicitSet::new(7, false, 0, 0, 40, None, 8);
        assert!(blocked.holds(8), "the frame the browse is blocked on may not be evicted");
        assert!(blocked.holds(7), "…and the displayed shot is still in the set");
        assert!(!blocked.holds(9), "…and nothing else joined it");
        // The older terms are untouched by the addition.
        let hovered = ExplicitSet::new(7, true, 7, 12, 40, Some(400), -1);
        assert!(hovered.holds(12) && hovered.holds(400) && !hovered.holds(13));
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F4) — **A SPECULATIVE FULL-RES DECODE YIELDS TO AN
    /// EXPLICIT ONE**, where the lane can hear the signal at all.
    ///
    /// The detail worker is single-flight, so audit finder B's R3 is a head-of-line wait: a rotate,
    /// a develop flip or the frame a blocked browse is waiting for sits behind whatever speculative
    /// decode the sole worker is in. Only the HEIC hardware lane can abandon mid-decode, and this is
    /// the predicate it asks; the CPU and nvJPEG lanes keep the 60–180 ms bound, which the doc states.
    ///
    /// FALSIFIER (L28), RUN: drop the `awaited` term from [`detail_decode_superseded`] and this row
    /// reddens at `a speculative neighbour is abandoned while an explicit frame waits`; drop the
    /// `idx == cur` guard and it reddens at `the displayed shot's own decode is never abandoned`;
    /// drop `epoch_moved` and the develop leg reddens.
    #[test]
    fn a_speculative_detail_decode_yields_to_an_explicit_one() {
        // THE v0.8.171 RULE, UNCHANGED: a decode outside the live radius is abandoned; one inside
        // it, with nothing explicit waiting, runs to completion.
        assert!(detail_decode_superseded(80, 7, 3, false, -1, false), "far — the old rule");
        assert!(!detail_decode_superseded(9, 7, 3, false, -1, false), "near, nothing waiting");
        assert!(!detail_decode_superseded(80, 7, 3, true, -1, false), "never in compare");

        // THE NEW TERM: something explicit is blocked behind this speculative neighbour.
        assert!(
            detail_decode_superseded(9, 7, 3, false, 8, false),
            "a speculative neighbour is abandoned while an explicit frame waits"
        );
        assert!(
            !detail_decode_superseded(8, 7, 3, false, 8, false),
            "…but never the awaited frame itself, which is what stops an abandon-loop"
        );
        assert!(
            !detail_decode_superseded(7, 7, 3, false, 8, false),
            "the displayed shot's own decode is never abandoned"
        );
        assert!(
            !detail_decode_superseded(9, 7, 3, true, 8, false),
            "…and in compare the halves keep their exemption from every distance rule"
        );

        // THE DEVELOP TERM, which is NOT suspended in compare: the drain discards a stale-config
        // frame at landing whatever half it belongs to, so finishing it buys nothing.
        assert!(detail_decode_superseded(7, 7, 3, false, -1, true), "the config moved under it");
        assert!(detail_decode_superseded(9, 7, 3, true, -1, true), "…in compare too");
    }

    /// v0.8.178 (W4) — **THE DRAIN BOUND**, and the two things it must never do.
    ///
    /// W3's reason #4: `step_upload_drain` was the worst step of the tick in 19 of 25 `perf:` lines
    /// (8-32 ms), because it wraps + cache-inserts + evicts + pays a ~45 MB L2 deposit per frame,
    /// several frames per tick. Under `Park` it takes one non-displayed frame and carries the rest.
    ///
    /// FALSIFIER (L28): drop the `displayed ||` term and the second block reddens; drop the
    /// `heavy_drained == 0` term and the first block's second row reddens (the bound would admit
    /// everything, which is v0.8.177).
    #[test]
    fn the_drain_bound_never_holds_the_users_own_frame() {
        // PARKED: the first non-displayed frame goes through, the next does not.
        assert!(drain_admits_heavy(PublishGate::Park, false, 0));
        assert!(!drain_admits_heavy(PublishGate::Park, false, 1));
        assert!(!drain_admits_heavy(PublishGate::Park, false, 7));

        // …AND THE DISPLAYED SHOT IS ADMITTED AT ANY COUNT. It does not merely jump the queue: it is
        // not subject to the bound at all, on any tick, at any backlog depth.
        assert!(drain_admits_heavy(PublishGate::Park, true, 0));
        assert!(drain_admits_heavy(PublishGate::Park, true, 1));
        assert!(drain_admits_heavy(PublishGate::Park, true, 99));

        // NOT PARKED ⇒ UNBOUNDED, which is v0.8.177's drain exactly. The bound is the park's, and
        // only the park's — an open Settings sheet (`Pace`) does not slow the drain down.
        for done in [0usize, 1, 99] {
            assert!(drain_admits_heavy(PublishGate::Pace, false, done));
            assert!(drain_admits_heavy(PublishGate::Full, false, done));
        }
    }

    /// v0.8.178 (W4 TAIL) — **ONE EXEMPTION SPELLING FOR ALL FOUR HOLDING SITES**, and the compare
    /// halves are in it.
    ///
    /// W4 hand-spelled the list at the dispatch hold and the drain bound and left the two PUBLISH
    /// gates asking only about `c` — so a compare pan (which stamps the input clock, so the gate
    /// answers `Park`) held half B's landed 48 MP frame in `parked_full` for the whole gesture,
    /// while the identical half was exempt from the dispatch hold two hundred lines away. Both
    /// halves are on the screen; the invariant is that pacing never delays what the user is LOOKING
    /// AT, and it does not say "the left one".
    ///
    /// FALSIFIER (L28): drop the `compare` term and the half rows redden; drop the clamp and the
    /// shortened-folder row reddens.
    #[test]
    fn the_exemption_survives_a_folder_that_got_shorter() {
        // SINGLE VIEW — `c` and nothing else, whatever the stale half cells happen to hold.
        assert!(displayed_shot(7, 7, false, 3, 9, 40));
        assert!(!displayed_shot(8, 7, false, 3, 9, 40));
        assert!(!displayed_shot(9, 7, false, 3, 9, 40), "a half index is not on screen out of compare");

        // COMPARE — `c`, and BOTH halves, and nothing else.
        assert!(displayed_shot(7, 7, true, 7, 12, 40));
        assert!(displayed_shot(12, 7, true, 7, 12, 40), "THE FIX: half B is on the screen too");
        assert!(!displayed_shot(13, 7, true, 7, 12, 40), "…and its lookahead neighbour is not");

        // THE CLAMP — a same-folder rescan dropped the folder to 10 shots while compare stayed on
        // with a half index of 30. The tier's want-list build asks for `30.min(len - 1)` = 9, so 9
        // is the frame actually in flight for an ON-SCREEN half; an exemption test against the raw
        // 30 would hold the picture the user is looking at.
        assert!(displayed_shot(9, 2, true, 4, 30, 10), "the clamped half index is the live one");
        assert!(!displayed_shot(30, 2, true, 4, 30, 10), "…and the stale raw index names no frame");

        // AN EMPTY FOLDER HAS NOTHING TO EXEMPT but cannot panic on `len - 1` either.
        assert!(displayed_shot(0, 0, true, 0, 0, 0));
        assert!(!displayed_shot(1, 0, true, 1, 1, 0));
    }

    /// v0.8.178 (W4 TAIL) — **THE GRID DOCK'S FOLLOW-RECENTER IS NOT A USER PANEL SCROLL.**
    ///
    /// A docked panel's scroll reaches Rust ONLY as a change in its viewport mirror, so the tick
    /// stamps the input clock off that change — and `step_folder_grid` writes the grid mirror itself
    /// to keep the current shot's row on screen during a browse. The app read its own write as a
    /// gesture one tick later, so a wheel browse with the dock open parked its own runway.
    ///
    /// The load-bearing row is the third: a REAL scroll landing in the same tick as a recenter must
    /// still stamp. That is what an expected-value memo buys over a "skip the next comparison" flag,
    /// and browse-plus-scroll is not a rare pairing — it is what the dock is for.
    ///
    /// The step-level half of this (that the recenter actually records what it wrote) is at the
    /// wiring, in `grid_dock_reopen_recenters_on_current_shot`.
    #[test]
    fn a_grid_follow_recenter_does_not_stamp_the_input_clock() {
        // NO MOVEMENT — nothing to stamp, memo or no memo.
        assert!(!panel_scroll_stamped(-100.0, -100.0, None));
        assert!(!panel_scroll_stamped(-100.0, -100.0, Some(-100.0)));

        // THE BOOT SEED — `NaN` until a tick has seen the panel at all; the first sight is not a
        // scroll.
        assert!(!panel_scroll_stamped(f32::NAN, -600.0, None));

        // OUR OWN WRITE — the mirror came to rest exactly where the recenter put it.
        assert!(
            !panel_scroll_stamped(-100.0, -601.0, Some(-601.0)),
            "THE FIX: the browse's own recenter is not a gesture"
        );

        // …AND THE USER'S, IN THE SAME TICK. The memo was owed, but the mirror is somewhere else.
        assert!(
            panel_scroll_stamped(-100.0, -450.0, Some(-601.0)),
            "a real scroll landing on the same tick as a recenter still stamps"
        );

        // NOTHING PROGRAMMATIC OWED ⇒ every movement is the user's, which is v0.8.176 exactly.
        assert!(panel_scroll_stamped(-100.0, -450.0, None));
        // …and the epsilon is a threshold, not an equality — sub-pixel float noise is not a scroll.
        assert!(!panel_scroll_stamped(-100.0, -100.005, None));

        // ── v0.8.178 (W4 TAIL 2): THE REVIEW PANEL IS THE SAME RULE, NOT A SPECIAL CASE ──────────
        // The first tail passed `None` for the sel mirror on the written-down belief that the panel
        // has no programmatic writer. It has one — `review_selection::step_selection`'s open-edge recenter, which
        // fires on a folder GENERATION change too, so opening a folder with the panel already open
        // parked the new folder's opening burst. One predicate, two panels, same rows.
        assert!(
            !panel_scroll_stamped(0.0, -418.0, Some(-418.0)),
            "the Review panel's open-recenter is not a user scroll either"
        );
        assert!(
            panel_scroll_stamped(0.0, -260.0, Some(-418.0)),
            "…and a real Review-panel scroll on the same tick still stamps"
        );
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X1 / F5) — **THE RECENTER MEMO WAITS FOR ITS MIRROR.**
    ///
    /// RED-FIRST (run against the unconditional `take()` — there was no lifecycle function to
    /// drive, so the row drove [`panel_scroll_stamped`] in the exact sequence `main.rs` drove it,
    /// with the `None` that `take()` leaves written out at the site):
    /// `the panel's own recenter must not stamp the input clock when its mirror lands late`.
    #[test]
    fn the_recenter_memo_waits_for_its_mirror() {
        let wrote = -2539.667f32; // `review_selection::step_selection`'s own recentre target for shot 30 of 40
        let seen = 0.0f32; // the mirror, still where it was

        // TICK N — the step wrote `sel-scroll-y` and memoised it; the mirror has not moved.
        let (stamp1, memo1) = panel_scroll_memo_step(seen, seen, Some(PanelMemo::new(wrote)));
        assert!(!stamp1, "an unmoved mirror is not a scroll");
        assert!(
            memo1.is_some(),
            "THE FIX: an unmoved mirror does not consume the memo — the `.slint` handler has not run yet"
        );

        // TICK N+1 — the mirror lands on the recenter's own target.
        let (stamp2, memo2) = panel_scroll_memo_step(seen, wrote, memo1);
        assert!(
            !stamp2,
            "the panel's own recenter must not stamp the input clock when its mirror lands late"
        );
        assert!(memo2.is_none(), "…and the ARRIVAL is what consumes it, not the clock");

        // …AND A REAL SCROLL IN THE SAME TICK AS A RECENTER STILL STAMPS — the expected-value memo,
        // not a skip flag.
        let (stamp3, memo3) = panel_scroll_memo_step(seen, wrote + 120.0, Some(PanelMemo::new(wrote)));
        assert!(stamp3, "a real scroll landing on the same tick as a recenter still stamps");
        assert!(memo3.is_none(), "…and an overtaken memo is dropped, never carried");

        // THE BOUND. A recenter whose mirror NEVER lands must not sit there swallowing a later real
        // scroll to the same offset, so the memo expires after `PANEL_MEMO_MAX_TICKS` unmoved ticks.
        let (_, b1) = panel_scroll_memo_step(seen, seen, Some(PanelMemo::new(wrote)));
        let (_, b2) = panel_scroll_memo_step(seen, seen, b1);
        assert!(b2.is_none(), "bounded at PANEL_MEMO_MAX_TICKS = {PANEL_MEMO_MAX_TICKS}");

        // THE FOLDER GRID'S CASE IS UNCHANGED: it writes `grid-vp-y` itself, so its mirror has
        // already moved when the detector next runs — one tick, matched, consumed.
        let (gs, gm) = panel_scroll_memo_step(-100.0, -601.0, Some(PanelMemo::new(-601.0)));
        assert!(!gs && gm.is_none(), "the dock's own follow-recenter still matches on the next tick");

        // NO MEMO OWED → every movement is the user's, which is v0.8.176 exactly.
        let (us, um) = panel_scroll_memo_step(-100.0, -450.0, None);
        assert!(us && um.is_none());
    }

    /// v0.8.178 (W4 TAIL) — **THE RECENCY RULE: THE LAST THING THE USER DID DECIDES THE POSTURE.**
    ///
    /// W4 shipped row 3 as "any input inside the park window ⇒ Park", which reads the input clock as
    /// a fact about NOW when it is only ever a fact about the PAST. The skeptics found three
    /// sequences where the residue of a finished gesture parks a browse that is happening right now:
    /// a Ctrl-wheel zoom (which stamps the input clock) followed by an ordinary wheel browse; a pan
    /// that ends and hands over to a browse; and the 400 ms hole between the motion window expiring
    /// (200 ms) and the park window doing the same, in which a wheel notch's own browse is parked by
    /// input residue that is OLDER than it.
    ///
    /// The rule: Park requires the input clock to be STRICTLY NEWER than the motion clock. "The last
    /// thing the user did was browse ⇒ browse posture; the last thing was a stage or panel gesture ⇒
    /// park." A real drag or panel scroll restamps the input clock on every event, so it is
    /// continuously the newer of the two and parks exactly as W4 intends.
    ///
    /// RED-FIRST — RUN, in two passes, because the tail moves two things.
    /// - Against the SHIPPED v0.8.178 ladder (600 ms window, no recency term) row (3) failed:
    ///   `EQUAL is not NEWER — the boot seeds fall through to the tail — left: Park right: Pace`.
    /// - Against the widened window ALONE (900 ms, still no recency term) row (1) failed:
    ///   `the last thing the user did was BROWSE — its runway is paced, not parked — left: Park
    ///   right: Pace`. That is the pass that matters: widening the window without the recency rule
    ///   would have made the browse-residue case WORSE than what shipped.
    ///
    /// FALSIFIER (L28): drop the `since_input < since_motion` term and rows (1) and (3) redden.
    #[test]
    fn the_park_row_yields_to_a_browse_newer_than_the_input_residue() {
        let ms = |n: u64| Some(Duration::from_millis(n));
        let gate = |s, m, i, a| speculative_publish_arm(s, m, i, a).gate();

        // (1) BROWSE RESIDUE NEWER THAN INPUT RESIDUE ⇒ Pace, never Park. This is the zoom-then-
        //     browse and pan-then-browse overhang: the input happened 700 ms ago, the browse 300 ms
        //     ago, so the last thing the hand did was browse.
        //     RED at the 900 ms park window without this term (700 < 900 ⇒ Park).
        assert_eq!(
            gate(false, ms(300), ms(700), true),
            PublishGate::Pace,
            "the last thing the user did was BROWSE — its runway is paced, not parked"
        );

        // (2) …and the other way round is still a park: the input is the fresher of the two, which
        //     is what a live drag or panel scroll looks like on every single event.
        assert_eq!(
            gate(false, ms(300), ms(100), true),
            PublishGate::Park,
            "a gesture in hand parks speculation exactly as W4 intends"
        );

        // (3) EQUAL CLOCKS ARE NOT A PARK (strict inequality). Boot seeds both clocks to the same
        //     instant, and a near-equal pair must fall through to the Pace tail rather than park a
        //     session that has had no gesture at all.
        //     RED against the shipped ladder, which answers Park.
        assert_eq!(
            gate(false, ms(250), ms(250), true),
            PublishGate::Pace,
            "EQUAL is not NEWER — the boot seeds fall through to the tail"
        );

        // (4) THE TRANSITION ROW: the browse window's far edge (200 ms — row 2 can no longer match)
        //     with an input landing this very tick. A genuine gesture whose motion floor has just
        //     expired still parks.
        assert_eq!(
            gate(false, ms(MOTION_PACE_WINDOW_MS), ms(0), true),
            PublishGate::Park,
            "an expired motion floor does not rescue a gesture that is still happening"
        );
    }

    /// v0.8.176 (W2): the new lever's parse. Exactly `"0"` disarms the interaction arm; unset, empty
    /// and `"1"` all leave it ON — the `settings_throttle_from_env` asymmetry, for its stated reason.
    /// Tested through the pure parse, never the `OnceLock`.
    #[test]
    fn the_interaction_pace_lever_is_disabled_only_by_an_explicit_zero() {
        assert!(interact_pace_from_env(None), "UNSET means the shipped behaviour is in force");
        assert!(interact_pace_from_env(Some("1")));
        assert!(interact_pace_from_env(Some("")), "an exported-but-empty variable is not a veto");
        assert!(!interact_pace_from_env(Some("0")), "the dev revert, and only this");
    }

    /// v0.8.170 — the revert lever's parse. Exactly `"0"` disarms; everything else is the shipped
    /// default, which is ON. (Tested through the pure parse, never the `OnceLock` — setting the
    /// variable would poison every later test in this binary, the `classic_heic` discipline.)
    ///
    /// FALSIFIER (L28): make it `v == Some("1")` and the unset row reddens — the arm would ship OFF
    /// while the boot line said ON.
    #[test]
    fn the_one_decode_lever_takes_exactly_zero_and_defaults_on() {
        assert!(heic_one_decode_from_env(None), "unset is the shipped default: ON");
        assert!(!heic_one_decode_from_env(Some("0")), "…and exactly \"0\" reverts");
        assert!(heic_one_decode_from_env(Some("1")), "an explicit 1 is ON");
        assert!(heic_one_decode_from_env(Some("")), "empty is not a revert");
        assert!(heic_one_decode_from_env(Some("false")), "…nor is a word the parser never promised");
        // The boot line has to SAY which one ran (U15) — both arms name the lever.
        assert!(heic_one_decode_line(true, 2560, 2880).starts_with("heic one-decode: ON"));
        assert!(heic_one_decode_line(false, 2560, 2880).starts_with("heic one-decode: OFF"));
        assert!(heic_one_decode_line(true, 2560, 2880).contains("FALCON_HEIC_ONE_DECODE=0"));
        assert!(heic_one_decode_line(false, 8192, 2880).contains("FALCON_HEIC_ONE_DECODE=0"));
        // …and the ON line states THIS box's own size arithmetic, both ways round, so a log can
        // never say "ON" about an arm that is structurally inert on the machine that printed it.
        assert!(
            heic_one_decode_line(true, 8192, 2880).contains("CURRENTLY INERT"),
            "a capable card's 8192 full-res target must be named as the reason"
        );
        assert!(heic_one_decode_line(true, 2560, 2880).contains("size gate ADMITS"));
        // …and the full-res tier's RAM line carries no `in N ms (ENGINE)` clause, which is how a
        // measurement pass counts engine decodes per shot.
        let l = full_res_from_l2_line(12, 2560, 1920);
        assert!(l.starts_with("full-res #12: 2560×1920 from the RAM L2"), "{l}");
        assert!(!l.contains(" ms ("), "a RAM serve must not look like a decode to the campaign grep");
    }

    /// v0.8.173 (H1) — **A DEAD DERIVE THREAD STANDS THE ARM DOWN, ONCE AND LOUDLY**, instead of
    /// becoming a silent decode storm.
    ///
    /// The worst consequence in the whole fix tail, and it is entirely about ONE `Err`. The pool
    /// worker's one-decode arm produces no `Decoded` of its own: it hands the master to the derive
    /// worker and answers SENT on the strength of a frame that thread has promised to produce.
    /// v0.8.172 mapped a refused hand-off to `Ok(false)` — which clears the pump marks, returns the
    /// id to `wanted`, and lets the tick re-queue it, so eighteen workers re-decode it AT THE
    /// ENLARGED TARGET, forever, with nothing in the log. The send fails for exactly one reason (the
    /// receiver is gone), which is not a per-file fault and will not heal, so the honest answer is a
    /// session latch and a sentence.
    ///
    /// THE RIG IS THE FALSIFIER: a `sync_channel(0)` whose receiver has been DROPPED is a derive
    /// thread that has died, seen from the pool worker's side exactly as it would see it.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): make `hand_off_master` answer `DeriveGone(None)` without
    /// the `swap` (v0.8.172's `send(job).is_ok()` in every observable respect) and this row reddens
    /// twice — on the missing line and on the arm that never disables.
    #[test]
    fn a_dead_derive_thread_stands_the_one_decode_arm_down_once_and_loudly() {
        // A LIVING worker takes the master and nothing latches. (Its receiver is held for the
        // duration of the send, which is what a rendezvous channel requires.)
        let latch = AtomicBool::new(false);
        let (tx, rx) = std::sync::mpsc::sync_channel::<u32>(1);
        assert!(
            matches!(hand_off_master(&tx, 7, 7, &latch), MasterHandOff::Sent),
            "a live derive worker takes the master and the arm stays armed"
        );
        assert_eq!(rx.recv().ok(), Some(7), "…and what it took is the master it was handed");
        assert!(!latch.load(Ordering::Relaxed), "nothing latches on the ordinary path");

        // THE DEAD THREAD. Drop the receiver — the send can now only fail.
        drop(rx);
        let first = match hand_off_master(&tx, 9, 91, &latch) {
            MasterHandOff::DeriveGone(line) => line,
            MasterHandOff::Sent => panic!("a send into a dropped receiver cannot succeed"),
        };
        let line = first.expect("THE FIX: the first refusal LATCHES and says so");
        assert!(line.starts_with("heic one-decode: STOOD DOWN for this session"), "{line}");
        assert!(line.contains("#91"), "the line names the master that found it: {line}");
        assert!(line.contains("TWO-DECODE"), "…and the shape it falls back to: {line}");
        assert!(
            line.contains("nothing but a restart"),
            "L43: the line states what un-sets it, because nothing does: {line}"
        );
        assert!(latch.load(Ordering::Relaxed), "THE FIX: the arm is off for the session");

        // …and ONCE. Eighteen workers meeting the same dead thread in the same tick produce one
        // line between them, which is the difference between a diagnosis and a flood.
        for id in 0..18 {
            match hand_off_master(&tx, 1, id, &latch) {
                MasterHandOff::DeriveGone(None) => {}
                MasterHandOff::DeriveGone(Some(l)) => panic!("a second line for #{id}: {l}"),
                MasterHandOff::Sent => panic!("still dead — nothing can be sent"),
            }
        }

        // THE LATCH IS WHAT THE PRODUCER READS. `heic_one_decode_live` composes the lever with this
        // flag, so a stood-down arm cannot route another enlarged ask. Asserted through the pure
        // composition rather than the process static, which every other row in this binary shares.
        assert!(
            !one_decode_live(true, latch.load(Ordering::Relaxed)),
            "THE POINT OF THE LATCH: with it set, the producer's live answer is OFF however the \
             lever is set"
        );
        assert!(one_decode_live(true, false), "…and an unlatched default build still routes");
        assert!(!one_decode_live(false, false), "…while the lever alone still disarms it");
    }


}

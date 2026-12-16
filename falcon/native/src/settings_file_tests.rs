//! Tests of `settings_file.rs`, mounted from it as `tests`: the settings file, its migrations and floors, key bindings,
//! the update prompt and onboarding.
use super::*;

#[cfg(test)]
mod accel_avail_tests {
    use super::accel_avail_for;
    #[test]
    fn truth_table() {
        // Windows trunk: accel availability == nvJPEG present, byte-for-byte the pre-v0.9.9 gate.
        assert!(!accel_avail_for(false, false), "Windows, no CUDA/nvJPEG → CPU only");
        assert!(accel_avail_for(true, false), "Windows, nvJPEG present → accel available");
        // macOS: Image I/O is built into the OS, so the accel slot is available WITH OR WITHOUT nvJPEG.
        // This is the v0.9.9 RED's regression pin — the ImageIODecoder detail/ROI path was structurally
        // unreachable because availability had been gated on `nvjpeg_avail`, which is always false on Mac.
        assert!(accel_avail_for(false, true), "macOS → accel available even with no nvJPEG (the RED pin)");
        assert!(accel_avail_for(true, true), "macOS with (hypothetical) nvJPEG → still available");
    }
}

#[cfg(test)]
mod accel_choice_tests {
    use super::accel_boot_state;

    /// FALSIFIER (L28): return `choice && available` as the FIRST field (the pre-1.0.15 single
    /// value) and the unavailable-launch row reddens: the saved choice would become Off.
    #[test]
    fn an_unavailable_launch_keeps_the_saved_choice() {
        // Windows, saved On, runtime missing this launch: runs on the CPU, but the choice stays On.
        assert_eq!(accel_boot_state(true, false, false, false), (true, false, false));
        // …so the next launch with the runtime present runs accelerated again.
        assert_eq!(accel_boot_state(true, false, false, true), (true, true, false));
        // A deliberate Off stays Off, available or not.
        assert_eq!(accel_boot_state(false, false, false, true), (false, false, false));
        assert_eq!(accel_boot_state(false, false, false, false), (false, false, false));
        // The one-shot Mac migration is unchanged (forces On once, then honours the choice).
        assert_eq!(accel_boot_state(false, false, true, true), (true, true, true));
        assert_eq!(accel_boot_state(false, true, true, true), (false, false, true));
    }
}

#[cfg(test)]
mod accel_migration_tests {
    use super::resolve_accel_migration;
    #[test]
    fn migrates_stale_false_once_on_macos() {
        // Old macOS settings (no `accel_migrated` key → false) with the stale structural `use_nvjpeg=false`:
        // force ON and stamp migrated.
        assert_eq!(resolve_accel_migration(false, false, true), (true, true));
        // Same, but the old file happened to carry use_nvjpeg=true: still ON, still stamped.
        assert_eq!(resolve_accel_migration(true, false, true), (true, true));
    }
    #[test]
    fn after_migration_the_user_choice_round_trips_on_macos() {
        // Already migrated → the persisted value wins: OFF stays off …
        assert_eq!(resolve_accel_migration(false, true, true), (false, true));
        // … and ON stays on.
        assert_eq!(resolve_accel_migration(true, true, true), (true, true));
    }
    #[test]
    fn windows_never_migrates() {
        // is_macos=false: the flag is never set and the persisted toggle passes through unchanged, so the
        // Windows restore is bit-identical to v0.9.9 regardless of the (inert) flag's value.
        assert_eq!(resolve_accel_migration(false, false, false), (false, false));
        assert_eq!(resolve_accel_migration(true, false, false), (true, false));
        assert_eq!(resolve_accel_migration(false, true, false), (false, true));
    }
}

#[cfg(test)]
mod update_prompt_tests {
    use super::*;
    use std::cmp::Ordering::{Equal, Greater, Less};

    /// Falsifier: compare whole strings or split the pre-release on '.', rank a pre-release above its
    /// release, or compare numeric pre-release parts as text.
    #[test]
    fn versions_order_by_semver_precedence() {
        let ascending = ["1.0.15", "1.1.0-alpha", "1.1.0-alpha.1", "1.1.0-alpha.beta", "1.1.0-rc.1", "1.1.0-rc.2",
            "1.1.0-rc.10", "1.1.0", "1.1.1", "1.2.0", "1.10.0", "2.0.0"];
        for (i, a) in ascending.iter().enumerate() {
            for (j, b) in ascending.iter().enumerate() {
                assert_eq!(version_cmp(a, b), Some(i.cmp(&j)), "{a} vs {b}");
            }
        }
        assert_eq!(version_cmp("1.1.0+build.5", "1.1.0"), Some(Equal), "build metadata is ignored");
        assert_eq!(version_cmp(" 1.1.0 ", "1.1.0"), Some(Equal));
        for bad in ["", "1.1", "1.1.0.0", "1.x.0", "1.1.0-", "1.1.0-rc..1", "rc"] {
            assert_eq!(version_cmp(bad, "1.1.0"), None, "{bad:?} is unreadable");
            assert_eq!(version_cmp("1.1.0", bad), None);
        }
        assert_eq!(version_cmp("1.1.0-rc.1", "1.0.99"), Some(Greater));
        assert_eq!(version_cmp("1.1.0-rc.1", "1.1.0"), Some(Less));
    }

    /// Falsifier: compare the wrong way round, or let an unreadable name or no record block the prompt.
    #[test]
    fn only_a_newer_version_that_has_run_blocks_the_prompt() {
        assert!(!older_than_a_version_run([], "1.1.0-rc.1"), "nothing has run yet");
        assert!(!older_than_a_version_run(["garbage", "1.0.15"], "1.1.0"));
        assert!(!older_than_a_version_run(["1.1.0-rc.1"], "1.1.0"), "a newer build");
        assert!(!older_than_a_version_run(["1.1.0"], "1.1.0"), "the same build asks again");
        assert!(older_than_a_version_run(["1.1.0", "1.1.1"], "1.1.0"), "an older build: no prompt");
        assert!(older_than_a_version_run(["1.1.0"], "1.1.0-rc.1"));
    }

    /// Review R1 (28 October): two windows of different 1.1.x versions, the older one still open
    /// and saving after the newer one started; then each launches again, in both orders. Falsifier:
    /// skip the record, or overwrite or delete other versions' records.
    #[test]
    fn an_older_window_still_open_never_lowers_the_newest_version() {
        let base = std::env::temp_dir().join(format!("falcon-versions-run-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let dir = base.join(VERSIONS_RUN_DIR);
        std::fs::create_dir_all(&base).unwrap(); // the config folder; `versions-run` is left to boot
        assert!(!newest_version_boot(&dir, "1.1.0-rc.1"), "A starts first: nothing newer has run");
        assert!(!newest_version_boot(&dir, "1.1.0-rc.2"), "B starts while A is open");
        // A, still open, saves a genuine settings edit through the real payload and atomic writer.
        // The record is not part of settings, so nothing A saves can reach it.
        let mut a = Settings::default();
        a.wheel_nav = !a.wheel_nav;
        let memo = GpuMemo { backend: String::new(), adapter: String::new(), timings: String::new() };
        write_atomic(&base.join("settings.json"), &settings_payload(&a, &memo).unwrap()).unwrap();
        assert!(newest_version_boot(&dir, "1.1.0-rc.1"), "A's next launch: older, no prompt");
        assert!(!newest_version_boot(&dir, "1.1.0-rc.2"), "B's next launch can still ask");
        assert!(newest_version_boot(&dir, "1.1.0-rc.1"), "A again: its own record never lowers it");
        assert!(!newest_version_boot(&dir, "1.1.0"), "a newer release raises it");
        assert!(newest_version_boot(&dir, "1.1.0-rc.2"));
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["1.1.0", "1.1.0-rc.1", "1.1.0-rc.2"], "one record per version, none lost");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Falsifier: offer the update when photos aren't set to open in Falcon, already open here, or
    /// this build is older; or offer Update from inside the zip.
    #[test]
    fn the_update_prompt_follows_the_owners_diagram() {
        for registered in [false, true] { for here in [false, true] { for older in [false, true] { for temp in [false, true] {
            let expected = if !registered || here || older { UpdatePrompt::Nothing }
                else if temp { UpdatePrompt::ExtractFirst } else { UpdatePrompt::Offer };
            assert_eq!(update_prompt(registered, here, older, temp), expected, "{registered} {here} {older} {temp}");
        }}}}
        assert_eq!(update_prompt(true, false, false, false), UpdatePrompt::Offer);
        assert_eq!(update_prompt(true, false, false, true), UpdatePrompt::ExtractFirst);
    }

    /// Falsifier: compare raw path text (prefix of a sibling folder, another spelling) or treat an
    /// unresolvable path as inside.
    #[test]
    fn exe_under_resolves_both_paths_and_compares_components() {
        let base = std::env::temp_dir().join(format!("falcon-exe-under-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let (inside, sibling) = (base.join("Temp1_falcon.zip"), base.join("Temp1_falcon.zip-copy"));
        std::fs::create_dir_all(inside.join("Falcon Photo Viewer")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let exe = inside.join("Falcon Photo Viewer").join("Falcon.exe");
        std::fs::write(&exe, []).unwrap();
        let other = sibling.join("Falcon.exe");
        std::fs::write(&other, []).unwrap();
        assert!(exe_under(Some(&base), &exe));
        assert!(exe_under(Some(&inside), &exe));
        assert!(exe_under(Some(&sibling.join("..").join("Temp1_falcon.zip")), &exe), "another spelling of the folder");
        assert!(!exe_under(Some(&inside), &other), "a sibling whose name starts the same is not inside");
        assert!(!exe_under(Some(&sibling), &exe));
        assert!(!exe_under(None, &exe));
        assert!(!exe_under(Some(&base.join("missing")), &exe));
        assert!(!exe_under(Some(&base), &base.join("missing.exe")));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod keybind_tests {
    use super::*;

    #[test]
    fn bindable_char_rejects_pua_and_space() {
        // printable keys bind
        assert!(is_bindable_char('a'));
        assert!(is_bindable_char('7'));
        assert!(is_bindable_char('-'));
        // Slint Private-Use special-key sentinels are NOT bindable (Up=U+F700, Down=U+F701, …)
        assert!(!is_bindable_char('\u{F700}'), "UpArrow sentinel");
        assert!(!is_bindable_char('\u{F72C}'), "another PUA special key");
        assert!(is_pua_char('\u{E000}') && is_pua_char('\u{F8FF}'), "PUA band endpoints");
        assert!(!is_pua_char('a'));
        // space arrives as the "Space" TOKEN, never raw — the raw-space guard still rejects it
        assert!(!is_bindable_char(' '));
        // a control char (e.g. Enter/Tab payloads) is rejected as before
        assert!(!is_bindable_char('\n'));
    }

    #[test]
    fn pretty_key_shift_lower_and_passthrough() {
        // The Shift chip routes the platform table (v0.9.3 §66): "Shift+R" on Windows, "⇧R" on
        // mac. Pinned per-arm as LITERALS, not via PLATFORM — that would test the code against
        // itself. The mac literal is the mac runner's own output (CI red run, 2026-08-07).
        #[cfg(windows)]
        const SHIFT_R: &str = "Shift+R";
        #[cfg(not(windows))]
        const SHIFT_R: &str = "⇧R";
        assert_eq!(pretty_key(""), "—"); // unbound / cleared
        assert_eq!(pretty_key("r"), "R"); // lowercase → uppercased (as before)
        assert_eq!(pretty_key("R"), SHIFT_R); // Shift-produced uppercase → explicit, distinct from "r"
        assert_eq!(pretty_key("x"), "X");
        assert_eq!(pretty_key("1"), "1"); // digit unchanged
        assert_eq!(pretty_key("0"), "0");
        assert_eq!(pretty_key("-"), "-"); // symbol unchanged
    }

    #[test]
    fn menu_shortcut_maps_bindings_and_hides_when_unbound() {
        // Per-arm literal — see pretty_key_shift_lower_and_passthrough.
        #[cfg(windows)]
        const SHIFT_R: &str = "Shift+R";
        #[cfg(not(windows))]
        const SHIFT_R: &str = "⇧R";
        let mut m: HashMap<String, String> = HashMap::new();
        m.insert("rotcw".into(), "r".into());
        m.insert("rotccw".into(), "R".into());
        m.insert("zoom".into(), "z".into());
        m.insert("info".into(), String::new()); // cleared by a de-dup collision → no chip
        assert_eq!(menu_shortcut(&m, "rotcw"), "R"); // lowercase → uppercased (matches the settings list)
        assert_eq!(menu_shortcut(&m, "rotccw"), SHIFT_R); // Shift-produced uppercase → explicit
        assert_eq!(menu_shortcut(&m, "zoom"), "Z");
        assert_eq!(menu_shortcut(&m, "info"), ""); // bound to "" → NO chip (not "—")
        assert_eq!(menu_shortcut(&m, "full"), ""); // absent entirely → NO chip
    }

    // ── v0.8.65 (C3/H4+J5-3): basic-shortcut tokens + the capture-collision rule ──

    #[test]
    fn pretty_key_basic_tokens_display() {
        assert_eq!(pretty_key("Left"), "←"); // arrows get glyph keycaps
        assert_eq!(pretty_key("Right"), "→");
        assert_eq!(pretty_key("Home"), "Home"); // word tokens pass through as keycaps
        assert_eq!(pretty_key("End"), "End");
        assert_eq!(pretty_key("Tab"), "Tab");
        assert_eq!(pretty_key("Space"), "Space");
        assert_eq!(pretty_key("Del"), "Del");
    }

    #[test]
    fn capture_conflict_reports_holder_and_allows_free_keys() {
        let mut m: HashMap<String, String> = HashMap::new();
        m.insert("flag".into(), "p".into());
        m.insert("cmppin".into(), "Space".into());
        // a printable held by a CONTROLS action + a token held by a BASIC action both collide
        assert_eq!(capture_conflict(&m, "next", "p"), Some("Flag / pick photo".into()));
        assert_eq!(capture_conflict(&m, "next", "Space"), Some("Compare: pin active half".into()));
        // re-capturing an action's OWN key is not a collision (idempotent rebind)
        assert_eq!(capture_conflict(&m, "flag", "p"), None);
        // a free key binds
        assert_eq!(capture_conflict(&m, "next", "q"), None);
    }

    /// v0.8.156 (C3, ruling Q8+Q32): the CONTROLS pill restores all 17 cull keys, leaves BASIC
    /// alone, and — where restoring one recreates a duplicate a BASIC binding now holds — says so
    /// instead of shipping a key two actions answer to.
    ///
    /// The colliding map here is REACHABLE, not hand-built nonsense: every capture in it would have
    /// been accepted by `capture_conflict` at the moment it was made (reject moves to "q", which
    /// frees "x", and only then does "x" bind to the BASIC delete row). That sequence is what makes
    /// this a reset edge rather than a capture bug.
    ///
    /// FALSIFIER (L28): make `reset_cull_binds` return `None` unconditionally and the `warn` asserts
    /// redden; let its insert loop chain `BASIC_ACTIONS` and the `delete`-untouched assert reddens;
    /// drop any id from the loop and the per-id restore assert names it.
    #[test]
    fn reset_cull_binds_restores_the_table_and_reports_a_basic_duplicate() {
        let shipped = || -> HashMap<String, String> {
            ACTIONS
                .iter()
                .chain(BASIC_ACTIONS)
                .map(|(id, _, d)| (id.to_string(), d.to_string()))
                .collect()
        };
        // (1) a session of legal rebinds, one of which parked a BASIC action on a freed CONTROLS key
        let mut m = shipped();
        m.insert("reject".into(), "q".into()); // "x" is now free…
        m.insert("delete".into(), "x".into()); // …and the BASIC delete row takes it (a legal capture)
        m.insert("rate1".into(), "!".into());
        m.insert("full".into(), "F".into());
        let warn = reset_cull_binds(&mut m);
        for (id, _, d) in ACTIONS {
            assert_eq!(
                m.get(*id).map(String::as_str),
                Some(*d),
                "“{id}” must be back on its shipped default — the pill's verb is all 17 keys"
            );
        }
        assert_eq!(
            m.get("delete").map(String::as_str),
            Some("x"),
            "a BASIC binding is NEVER rewritten by the CONTROLS pill (its verb names this section)"
        );
        let (action, msg) = warn.expect("restoring reject onto “x” duplicates the BASIC delete key");
        assert_eq!(action, "reject", "the warn hangs on the CONTROLS row that was just restored");
        assert!(
            msg.contains("Delete photo") && msg.contains("BASIC SHORTCUTS"),
            "the message names the holder AND the recovery that exists; got {msg:?}"
        );
        assert!(msg.starts_with("X "), "the key reads as its keycap (pretty_key); got {msg:?}");
        // (2) the ordinary case: rebinds that free keys but collide with nothing → silent
        let mut clean = shipped();
        clean.insert("zoom".into(), "w".into());
        clean.insert("delete".into(), "End".into());
        assert_eq!(
            reset_cull_binds(&mut clean),
            None,
            "no duplicate exists after this reset, so there is nothing to warn about"
        );
        assert_eq!(clean.get("zoom").map(String::as_str), Some("z"), "…and it still reset");
        assert_eq!(
            clean.get("delete").map(String::as_str),
            Some("End"),
            "…while the BASIC rebind survives"
        );
        // (3) the shipped map is a fixed point: reset changes nothing and warns about nothing
        let mut fresh = shipped();
        assert_eq!(reset_cull_binds(&mut fresh), None);
        assert_eq!(fresh, shipped(), "reset on a default map is a no-op");
    }

    #[test]
    fn basic_rows_default_tokens_and_inline_warn() {
        // seeded exactly like boot: ACTIONS + BASIC_ACTIONS defaults (absent-from-settings)
        let m: HashMap<String, String> = ACTIONS
            .iter()
            .chain(BASIC_ACTIONS)
            .map(|(id, _, d)| (id.to_string(), d.to_string()))
            .collect();
        let rows = basic_rows(&m, &None, &None);
        assert_eq!(rows.len(), 7, "the seven rebindable basics");
        let key_of = |a: &str| {
            rows.iter().find(|r| r.action == a).map(|r| r.key.to_string()).unwrap()
        };
        assert_eq!(key_of("prev"), "←");
        assert_eq!(key_of("next"), "→");
        assert_eq!(key_of("first"), "Home");
        assert_eq!(key_of("last"), "End");
        assert_eq!(key_of("cmpswap"), "Tab");
        assert_eq!(key_of("cmppin"), "Space");
        assert_eq!(key_of("delete"), "Del");
        assert!(rows.iter().all(|r| r.warn.is_empty()), "no warning at rest");
        // the J5-3 inline warning lands on EXACTLY the captured row
        let conflict = Some(("next".to_string(), "P is taken by “Flag / pick photo”".to_string()));
        let rows = basic_rows(&m, &None, &conflict);
        assert_eq!(
            rows.iter().find(|r| r.action == "next").unwrap().warn.as_str(),
            "P is taken by “Flag / pick photo”"
        );
        assert!(rows.iter().filter(|r| r.action != "next").all(|r| r.warn.is_empty()));
        // the CONTROLS rows carry the same warn channel (either-section rule)
        let c = Some(("flag".to_string(), "X is taken by “Reject photo”".to_string()));
        let krows = keybind_rows(&m, &None, &c);
        assert_eq!(
            krows.iter().find(|r| r.action == "flag").unwrap().warn.as_str(),
            "X is taken by “Reject photo”"
        );
    }

    #[test]
    fn basic_and_controls_default_keys_never_collide() {
        // the structural premise of reset-to-defaults needing no conflict pass
        let mut seen: HashMap<&str, &str> = HashMap::new();
        for (id, _, d) in ACTIONS.iter().chain(BASIC_ACTIONS) {
            if let Some(prev) = seen.insert(*d, *id) {
                panic!("default key {d:?} held by both {prev} and {id}");
            }
        }
    }

    #[test]
    fn dedup_clears_default_when_saved_rebind_collides() {
        // A pre-v0.8.0 user moved Reject onto "r"; the seeded rotcw default also holds "r".
        let mut km: HashMap<String, String> = HashMap::new();
        km.insert("reject".into(), "r".into()); // overlaid from the saved file
        km.insert("rotcw".into(), "r".into()); // seeded default (absent from saved) → collides
        km.insert("rotccw".into(), "R".into()); // seeded default, no collision
        km.insert("flag".into(), "p".into());
        let mut saved: BTreeMap<String, String> = BTreeMap::new();
        saved.insert("reject".into(), "r".into()); // only the user's rebind is "saved"

        let cleared = dedup_keymap(&mut km, &saved);

        assert_eq!(km.get("reject").map(String::as_str), Some("r"), "the saved bind wins");
        assert_eq!(km.get("rotcw").map(String::as_str), Some(""), "the colliding default is cleared");
        assert_eq!(km.get("rotccw").map(String::as_str), Some("R"), "a non-colliding default is untouched");
        assert_eq!(cleared, vec![("rotcw".to_string(), "r".to_string(), "reject".to_string())]);
    }

    #[test]
    fn dedup_leaves_two_saved_sharing_a_key() {
        // Both holders are "saved" (a hand-edited file) → impossible via capture; leave as-is.
        let mut km: HashMap<String, String> = HashMap::new();
        km.insert("reject".into(), "r".into());
        km.insert("flag".into(), "r".into());
        let mut saved: BTreeMap<String, String> = BTreeMap::new();
        saved.insert("reject".into(), "r".into());
        saved.insert("flag".into(), "r".into());

        let cleared = dedup_keymap(&mut km, &saved);

        assert!(cleared.is_empty());
        assert_eq!(km.get("reject").map(String::as_str), Some("r"));
        assert_eq!(km.get("flag").map(String::as_str), Some("r"));
    }

    #[test]
    fn dedup_noop_when_defaults_do_not_collide() {
        // Fresh install (nothing saved): the distinct "r"/"R" defaults must both survive.
        let mut km: HashMap<String, String> = HashMap::new();
        km.insert("rotcw".into(), "r".into());
        km.insert("rotccw".into(), "R".into());
        km.insert("reject".into(), "x".into());
        let saved: BTreeMap<String, String> = BTreeMap::new();

        let cleared = dedup_keymap(&mut km, &saved);

        assert!(cleared.is_empty());
        assert_eq!(km.get("rotcw").map(String::as_str), Some("r"));
        assert_eq!(km.get("rotccw").map(String::as_str), Some("R"));
    }

    /// v0.8.121 (F7) / v0.8.122 (M3). FALSIFIER (L28): reorder `ORDER` and row 1's byte-identity
    /// assert reddens; delete the "append what I have not heard of" loop and row 3 reddens; put
    /// back any hardcoded family fold (the `ARROWS` → "the arrow keys" append M3 removed) and rows
    /// 1 AND 5 redden — that fold named Up/Down, which `BASIC_TOKENS` does not contain.
    #[test]
    fn the_reserved_key_refusal_names_every_token_and_no_impossible_recovery() {
        // Row 1: the SHIPPED list ITSELF, not a hand copy — the const the caller passes
        // (`main.rs`'s `on_capture_key` → `reserved_token_refusal(BASIC_TOKENS)`), so a token added
        // to or removed from the app cannot leave this owner-facing sentence behind.
        let shipped = crate::BASIC_TOKENS;
        assert_eq!(
            reserved_token_refusal(shipped),
            "Space, Tab, Del, Home, End, Left and Right are reserved for BASIC SHORTCUTS — use a letter or a digit here."
        );
        // Row 2: it must NOT send the user anywhere — the old copy's defect.
        assert!(
            !reserved_token_refusal(shipped).contains("rebind"),
            "the sentence must not name a recovery that cannot succeed"
        );
        // Row 3: a token the display order has never heard of is still named.
        assert!(
            reserved_token_refusal(&["Space", "PageUp"]).starts_with("Space and PageUp are"),
            "an unknown token must be appended, never silently dropped"
        );
        // Row 4: singular reads as singular.
        assert_eq!(
            reserved_token_refusal(&["Tab"]),
            "Tab is reserved for BASIC SHORTCUTS — use a letter or a digit here."
        );
        // Row 5 (v0.8.122/M3): STRICTLY the passed list. Nothing the caller did not pass may
        // appear, and nothing it did pass may be folded away into a family name.
        for t in ["Up", "Down", "arrow"] {
            assert!(
                !reserved_token_refusal(shipped).contains(t),
                "{t:?} is not in BASIC_TOKENS, so the refusal must not claim it is reserved here"
            );
        }
        assert_eq!(
            reserved_token_refusal(&["Left"]),
            "Left is reserved for BASIC SHORTCUTS — use a letter or a digit here.",
            "one arrow token names that one key, not a family"
        );
    }
}

#[cfg(test)]
mod onboarding_tests {
    use super::*;

    /// Pins the persist-at-show contract (v0.8.76): first launch opens AND latches; a shown
    /// install neither opens nor latches. (The regression this guards: latch-on-close only —
    /// open_panel true with latch_now false — resurrects the welcome after an exit-with-panel-open.)
    #[test]
    fn onboarding_boot_latches_at_show() {
        assert_eq!(onboarding_boot(false), (true, true), "first launch: open + latch now");
        assert_eq!(onboarding_boot(true), (false, false), "already shown: closed, no latch");
    }

    /// Pins the assoc popup's persist-at-show contract (v0.9.20) across all four (onboarding_shown,
    /// assoc_shown) input combinations. The regression this guards: latching only at close let a
    /// quit-before-actually-shown (welcome/any panel still up, or a hard kill right after boot)
    /// resurrect the popup on a later launch.
    #[test]
    fn assoc_boot_latches_at_arm_or_open() {
        // not yet shown, welcome not yet shown either → ARM (welcome goes first), and latch now
        // (this session WILL show it once the welcome — and anything it closes into — clears).
        assert_eq!(assoc_boot(false, false), (true, false, true), "arm + latch: welcome first");
        // not yet shown, welcome already shown in a prior launch → OPEN directly at boot, and
        // latch now (this session shows it immediately).
        assert_eq!(assoc_boot(true, false), (false, true, true), "open + latch: welcome already shown");
        // already shown → no-op regardless of the welcome's state.
        assert_eq!(assoc_boot(false, true), (false, false, false), "already shown: no-op (welcome not shown)");
        assert_eq!(assoc_boot(true, true), (false, false, false), "already shown: no-op (welcome shown)");
    }

    /// Plan test 11 (L12). FALSIFIER: compare whole version strings and the patch row reddens.
    #[test]
    fn the_guide_returns_once_per_feature_update() {
        assert_eq!(guide_boot(false, "", "1.1.0"), (true, false), "a first run: the first-run wording");
        assert_eq!(guide_boot(true, "", "1.1.0"), (true, true), "1.0 → 1.1 returns once, updating wording");
        assert_eq!(guide_boot(true, "1.0", "1.1.2"), (true, true));
        assert_eq!(guide_boot(true, "", "1.0.16"), (false, false), "1.0.15 → 1.0.16 does not");
        assert_eq!(guide_boot(true, "1.1", "1.1.5"), (false, false), "…nor a patch after the return");
        assert_eq!(guide_boot(true, "1.1", "1.0.20"), (false, false), "nor an older build");
        assert_eq!(guide_boot(true, "1.1", "2.0.0"), (true, true));
        assert_eq!(feature_version("1.1.0"), (1, 1));
        assert_eq!(feature_version("garbage"), (1, 0));
        assert_eq!(feature_version_text("1.0.15"), "1.0");
    }
}

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    #[test]
    fn ultrafast_settings_round_trip_separately_from_preview_detail() {
        for quality_super in [false, true] {
            for ultrafast in [None, Some(false), Some(true)] {
                let mut stored = serde_json::json!({ "quality_super": quality_super });
                if let Some(enabled) = ultrafast {
                    stored["ultrafast"] = enabled.into();
                }

                let settings: Settings = serde_json::from_value(stored).unwrap();
                let saved = serde_json::to_value(settings).unwrap();
                assert_eq!(saved["quality_super"].as_bool(), Some(quality_super));
                assert_eq!(
                    saved["ultrafast"].as_bool().unwrap_or(false),
                    ultrafast.unwrap_or(false),
                    "the ultrafast value must survive saving independently of preview detail"
                );
            }
        }
    }

    #[test]
    fn ultrafast_settings_restore_and_save_the_live_toggle() {
        let app = crate::test_rig::bare();
        let snapshot = || {
            let settings = build_settings(
                &app, true, true, &HashMap::new(), "", "", &[], &[], "name.asc", &[], &[],
                &BTreeMap::new(), false, INFO_VIEW_STANDARD,
            );
            serde_json::from_value::<Settings>(serde_json::to_value(settings).unwrap()).unwrap()
        };
        assert!(!app.get_ultrafast());

        for quality_super in [false, true] {
            let old: Settings = serde_json::from_value(serde_json::json!({ "quality_super": quality_super })).unwrap();
            apply_preview_settings(&app, &old);
            assert!(!app.get_ultrafast());

            app.set_ultrafast(true);
            let enabled = snapshot();
            assert!(enabled.ultrafast);
            assert_eq!(enabled.quality_super, quality_super);
            app.set_ultrafast(false);
            apply_preview_settings(&app, &enabled);
            assert!(app.get_ultrafast());

            app.set_ultrafast(false);
            let disabled = snapshot();
            assert!(!disabled.ultrafast);
            assert_eq!(disabled.quality_super, quality_super);
            app.set_ultrafast(true);
            apply_preview_settings(&app, &disabled);
            assert!(!app.get_ultrafast());
            assert_eq!(app.get_quality_super() != 0, quality_super);
        }
    }

    #[test]
    fn diagnostic_logging_defaults_off_and_round_trips() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.diagnostic_logging);
        let enabled = Settings { diagnostic_logging: true, ..old };
        let saved = serde_json::to_string(&enabled).unwrap();
        let loaded: Settings = serde_json::from_str(&saved).unwrap();
        assert!(loaded.diagnostic_logging);
    }

    /// FALSIFIER: drop either field's `skip_serializing_if`, and an untouched file gains a key.
    #[test]
    fn language_and_fit_text_stay_out_of_old_files_until_chosen() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.language, "", "an old file follows the system language");
        assert!(!old.fit_text_widths);
        let untouched = serde_json::to_string(&old).unwrap();
        assert!(!untouched.contains("\"language\"") && !untouched.contains("fit_text_widths"), "{untouched}");
        let chosen = Settings { language: "zh-CN".into(), fit_text_widths: true, ..old };
        let loaded: Settings = serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
        assert_eq!(loaded.language, "zh-CN");
        assert!(loaded.fit_text_widths);
    }
}

// ── v1.0.0-rc (queue item 33) — the settings-floor / dev-folds round's pure surfaces ───────
#[cfg(test)]
mod settings_floor_and_dev_folds_tests {
    use super::*;

    /// v1.0.0-rc (item 33, §2 R4 — sheet 2.4b) — **THE FOLD COUNTS READ THE DEFAULTS THEY ARE
    /// GIVEN.**
    ///
    /// The badge is only honest if "changed" means "differs from what a fresh install holds", so
    /// the shipped defaults are PINNED here first (a silent change to one of them would otherwise
    /// move the badge with nothing failing), then the table walks one flip at a time and asserts
    /// each lands on the RIGHT SIDE of the pair — which is the fold membership, in Rust.
    ///
    /// The last block is the falsifier RUN as a row rather than merely named: handed a `Settings`
    /// whose `pool18` default is FALSE, the all-default levers count 1 in Legacy and the
    /// pool18-flipped levers count 0. A function carrying its own literal cannot do that.
    ///
    /// FALSIFIER (L28), RUN: replace `defaults.pool18` with the literal `true` inside
    /// `dev_fold_counts` and the last block's FIRST assertion fails with `left: 0 right: 1`
    /// ("against a defaults record whose pool18 is OFF, an ON pool18 is the change").
    #[test]
    fn dev_fold_counts_reads_the_defaults_it_is_given() {
        let d = Settings::default();
        // THE SHIPPED DEFAULTS, pinned. Every one of these is read from `impl Default for
        // Settings` — this asserts what those values ARE, so the badge's meaning cannot drift
        // under it without a red.
        assert_eq!(
            (d.async_blur, d.ram_l2, d.detail_sched, d.frost_thumb, d.pool18),
            (true, true, true, true, true),
            "the five engine levers ship ON"
        );
        assert!(!d.direct_bulk_rating, "the ask is the default (v0.8.130 W2-2)");
        assert_eq!(d.film_drag_cone_deg, 20, "the shipped drag-up cone (v0.8.27)");
        assert_eq!(d.gpu_backend_override, None, "Auto — no user pin (v0.8.43)");

        let base = DevLevers {
            async_blur: d.async_blur,
            ram_l2: d.ram_l2,
            detail_sched: d.detail_sched,
            frost_thumb: d.frost_thumb,
            pool18: d.pool18,
            direct_bulk_rating: d.direct_bulk_rating,
            film_drag_cone_deg: d.film_drag_cone_deg,
            gpu_backend_override_set: d.gpu_backend_override.is_some(),
        };
        assert_eq!(
            dev_fold_counts(&base, &d),
            (0, 0),
            "a fresh install has nothing to announce in either fold"
        );

        // ONE FLIP AT A TIME, and which side of the pair it lands on IS the fold membership.
        // The lint's own remedy for the table's type (clippy::type_complexity): one alias, so
        // the eight rows below stay a table rather than becoming eight hand-written cases.
        type Flip = (&'static str, fn(&mut DevLevers), (i32, i32));
        let flips: [Flip; 8] = [
            ("direct bulk rating", |l| l.direct_bulk_rating = true, (1, 0)),
            ("filmstrip drag-up cone", |l| l.film_drag_cone_deg = 30, (1, 0)),
            ("GPU backend pin", |l| l.gpu_backend_override_set = true, (1, 0)),
            ("async frosted blur", |l| l.async_blur = false, (0, 1)),
            ("RAM frame cache (L2)", |l| l.ram_l2 = false, (0, 1)),
            ("browse-priority detail scheduling", |l| l.detail_sched = false, (0, 1)),
            ("frost from thumbnails", |l| l.frost_thumb = false, (0, 1)),
            ("decode pool: 18 workers", |l| l.pool18 = false, (0, 1)),
        ];
        for (name, flip, want) in flips {
            let mut l = base;
            flip(&mut l);
            assert_eq!(
                dev_fold_counts(&l, &d),
                want,
                "{name}: one non-default lever counts once, in ITS OWN fold"
            );
        }

        // …and they add up rather than latch: the owner's own laptop state (bulk rating on, a
        // 30° cone) reads two in Advanced and none in Legacy.
        let mut two = base;
        two.direct_bulk_rating = true;
        two.film_drag_cone_deg = 30;
        assert_eq!(dev_fold_counts(&two, &d), (2, 0), "two Advanced levers, counted twice");

        // ── THE FALSIFIER, RUN. Hand it a DIFFERENT set of defaults and every arm follows.
        let alt = Settings { pool18: false, ..Settings::default() };
        assert_eq!(
            dev_fold_counts(&base, &alt).1,
            1,
            "against a defaults record whose pool18 is OFF, an ON pool18 is the change"
        );
        let mut off = base;
        off.pool18 = false;
        assert_eq!(
            dev_fold_counts(&off, &alt).1,
            0,
            "…and an OFF pool18 is not — the function reads the defaults it is GIVEN, never a \
             literal of its own"
        );
    }

    /// v1.0.0-rc (item 33, §2 R1/R3 — sheet 2.4a) — **THE THREE VIEWS, AS THE SEG'S CELLS.**
    ///
    /// `InfoView` must number itself from the `INFO_VIEW_*` constants (the persisted values), and
    /// its parse must REFUSE what `info_view_or_standard` DEGRADES — the two functions answer
    /// different questions and the round leans on the difference: a seg index that is not a cell
    /// writes nothing at all, while a hand-edited settings.json still has to yield a panel that
    /// mounts.
    ///
    /// FALSIFIER (L28): give any `index()` arm a literal instead of its constant and the pair
    /// assertion fails on that view; make `from_index` fall back to `Standard` and the
    /// out-of-range block fails with `left: Some(Standard) right: None`.
    #[test]
    fn the_info_view_cells_are_the_three_views_and_nothing_else() {
        let table = [
            (InfoView::Simple, INFO_VIEW_SIMPLE, "Simple"),
            (InfoView::Standard, INFO_VIEW_STANDARD, "Standard"),
            (InfoView::Full, INFO_VIEW_FULL, "Full"),
        ];
        for (i, (view, value, label)) in table.iter().enumerate() {
            assert_eq!(view.index(), *value, "{label} is the persisted constant, not a literal");
            assert_eq!(view.index(), i as i32, "…and cell {i} is at index {i}");
            assert_eq!(InfoView::from_index(*value), Some(*view), "{label} parses back");
            assert_eq!(view.label(), *label, "the rendered cell wording");
        }
        for bad in [-1, 3, 7, i32::MAX, i32::MIN] {
            assert_eq!(
                InfoView::from_index(bad),
                None,
                "{bad} is not a cell — the seg dispatch must write NOTHING for it"
            );
            assert_eq!(
                info_view_or_standard(bad),
                INFO_VIEW_STANDARD,
                "…while the FILE's reader degrades it, so a hand-edited value still mounts"
            );
        }
    }

    #[test]
    fn fresh_install_info_view_differs_from_existing_settings() {
        for (json, expected) in [
            (r#"{"info_view":1}"#, INFO_VIEW_STANDARD),
            (r#"{"info_view":2}"#, INFO_VIEW_FULL),
            ("{}", INFO_VIEW_STANDARD),
        ] {
            let settings = normalize_loaded_settings(serde_json::from_str(json).unwrap());
            assert_eq!(settings.info_view, expected, "{json}");
        }
        assert_eq!(Settings::default().info_view, INFO_VIEW_SIMPLE);
    }

    #[test]
    fn minimised_panels_keep_saved_standard_view() {
        let json = r#"{"panels_default_v1":true,"panels_default":1,"info_view":1}"#;
        let settings = normalize_loaded_settings(serde_json::from_str(json).unwrap());
        assert_eq!(settings.panels_default, PanelsSegCell::Minimised.index());
        assert_eq!(settings.info_view, INFO_VIEW_STANDARD);
    }

    fn old_file(efficiency: Option<u8>) -> Settings {
        let json = match efficiency {
            Some(v) => format!("{{\"efficiency_mode\": {v}}}"),
            None => "{}".to_string(),
        };
        serde_json::from_str(&json).expect("an older settings.json deserialises")
    }

    /// Plan test 5. FALSIFIER: drop the marker's early return and the second-load row reddens; swap
    /// the On and Off arms and the mapping rows redden.
    #[test]
    fn efficiency_settings_migrate_once() {
        for (stored, mode, battery) in [
            (Some(EFFICIENCY_AUTO), MODE_BALANCED, true),
            (Some(EFFICIENCY_ON), MODE_POWER_SAVER, true),
            (Some(EFFICIENCY_OFF), MODE_BALANCED, false),
            (None, MODE_BALANCED, true),
            (Some(9), MODE_BALANCED, true),
        ] {
            let s = normalize_loaded_settings(old_file(stored));
            assert_eq!((s.mode, s.battery_power_saver), (mode, battery), "Efficiency {stored:?}");
            assert!(s.modes_migrated_v1 && s.modes_migrated_boot, "the marker and the save nudge");
            // The second load (and every later one) migrates nothing, whatever the old key says.
            let mut again = s.clone();
            again.modes_migrated_boot = false;
            again.mode = MODE_PERFORMANCE;
            let again = normalize_loaded_settings(again);
            assert_eq!(again.mode, MODE_PERFORMANCE, "the user's later choice is never re-derived");
            assert!(!again.modes_migrated_boot);
        }
        // A fresh install is already on the new schema: Balanced, the switch on, nothing migrated.
        let fresh = normalize_loaded_settings(Settings::default());
        assert_eq!((fresh.mode, fresh.battery_power_saver, fresh.bg_wait_s), (MODE_BALANCED, true, 20));
        assert!(!fresh.modes_migrated_boot);
        // The retired key is never written again, and the new ones round-trip.
        let saved = serde_json::to_string(&Settings { mode: MODE_POWER_SAVER, ..Settings::default() }).unwrap();
        assert!(!saved.contains("efficiency_mode"), "{saved}");
        let back: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.mode, MODE_POWER_SAVER);
        assert!(back.modes_migrated_v1);
        // Hand-edited values land in range.
        let edited: Settings = serde_json::from_str(r#"{"modes_migrated_v1": true, "mode": 7, "bg_wait_s": 900}"#).unwrap();
        let edited = normalize_loaded_settings(edited);
        assert_eq!((edited.mode, edited.bg_wait_s), (MODE_BALANCED, BG_WAIT_MAX_S));
    }
}

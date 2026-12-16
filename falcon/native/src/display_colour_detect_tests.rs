//! Tests of `display_colour_detect.rs`, mounted from it as `tests`: advanced colour, the display pick and ICC
//! descriptions.
use super::*;

#[cfg(windows)]
mod acm_tests {
    use super::*;
    use DisplayColorMode as M;
    use Exemption as E;
    use LegacyRead as L;
    use std::path::Path;

    const EXE: &str = "Sample.exe";
    const ON: &str = "~ TRANSFORMLEGACYCOLORMANAGED";
    const OFF: &str = "DISABLETRANSFORMLEGACYCOLORMANAGED";

    #[test]
    fn whole_tokens_and_current_flags() {
        for (flags, expected) in [
            (ON, true), ("~ A transformlegacycolormanaged B", true),
            (OFF, false), ("", false), ("~ TRANSFORMLEGACYCOLORMANAGED2", false),
            ("~ TRANSFORMLEGACYCOLORMANAGED DISABLETRANSFORMLEGACYCOLORMANAGED", false),
        ] {
            assert_eq!(legacy_tick(flags), expected);
        }
        assert_eq!(enable_legacy(""), ON);
        assert_eq!(enable_legacy("~ A B"), "~ A B TRANSFORMLEGACYCOLORMANAGED");
        assert_eq!(enable_legacy("~ A  TRANSFORMLEGACYCOLORMANAGED B"), "~ A  TRANSFORMLEGACYCOLORMANAGED B");
        assert_eq!(enable_legacy(&format!("~ A {OFF} B")), "~ A B TRANSFORMLEGACYCOLORMANAGED");
        assert_eq!(enable_legacy(&format!("{ON} {OFF}")), ON);
    }

    #[test]
    fn scratch_key_matches_only_this_exe_and_verifies_the_merge() {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let scratch = format!(r"Software\FalconColourTests-{}", std::process::id());
        let key = user.create_subkey(&scratch).unwrap().0;
        let exe = std::env::temp_dir().join(EXE);
        let other = std::env::temp_dir().join("Another.exe");
        key.set_value(&other, &ON).unwrap();
        assert!(!key_has_tick(&key, &exe).unwrap());
        write_legacy_tick(&key, &exe, || Ok(())).unwrap();
        assert!(key_has_tick(&key, Path::new(&exe.to_string_lossy().to_lowercase())).unwrap());
        assert_eq!(key.get_value::<String, _>(&exe).unwrap(), ON);
        let old = format!("~ A {OFF} B");
        key.set_value(&exe, &old).unwrap();
        assert!(write_legacy_tick::<()>(&key, &exe, || Err(std::io::ErrorKind::PermissionDenied.into())).is_err());
        assert_eq!(key.get_value::<String, _>(&exe).unwrap(), old);
        write_legacy_tick(&key, &exe, || Ok(())).unwrap();
        assert_eq!(key.get_value::<String, _>(&exe).unwrap(), "~ A B TRANSFORMLEGACYCOLORMANAGED");
        assert_eq!(key.get_value::<String, _>(&other).unwrap(), ON);
        drop(key);
        user.delete_subkey_all(scratch).unwrap();
    }

    // Choosing the first value, the HDR list, or another scope would install
    // a different profile. A missing last file cannot revive the earlier one.
    #[test]
    fn association_uses_only_the_default_in_the_selected_scope() {
        use winreg::{RegValue, enums::{REG_MULTI_SZ, REG_SZ}};
        let dir = Path::new("colours");
        for (scope, user, system, expected) in [
            (Some(1), Some("one.icc\0last.icc"), Some("base.icc"), Some("last.icc")),
            (Some(0), Some("one.icc"), Some("base.icc"), Some("base.icc")),
            (None, None, Some("one.icc\0two.icm"), Some("two.icm")),
            (Some(1), Some("one.icc"), None, Some("one.icc")),
            (Some(1), None, Some("base.icc"), None),
            (Some(1), Some(""), Some("base.icc"), None),
            (Some(0), Some("one.icc"), None, None),
            (Some(1), Some("one.icc\0gone.icc"), None, None),
            (Some(1), Some("folder/other.icc"), None, None),
        ] {
            let profile = associated_profile(scope, |per_user| {
                let s = if per_user { user } else { system }?;
                let multi = s.contains('\0') || s.is_empty();
                let value = format!("{s}\0{}", if multi { "\0" } else { "" });
                Some(RegValue { vtype: if multi { REG_MULTI_SZ } else { REG_SZ },
                    bytes: value.encode_utf16().flat_map(u16::to_le_bytes).collect() })
            }, dir, |p| p != dir.join("gone.icc"));
            assert_eq!(profile, expected.map(|name| dir.join(name)));
        }
    }

    // Unconditional detection used to overwrite every saved choice.
    #[test]
    fn restart_only_detects_for_automatically_armed_srgb() {
        for (gamut, description, auto, expected) in [
            (4, "", false, FollowUp::Kept { srgb: false }),
            (4, "Windows", false, FollowUp::Kept { srgb: false }),
            (1, "", false, FollowUp::Kept { srgb: false }),
            (0, "", false, FollowUp::Kept { srgb: true }),
            (0, "", true, FollowUp::Applied),
        ] {
            let saved = DisplayColor { gamut, auto_srgb: auto, icc_description: description.into(), ..Default::default() };
            let mut installed = false;
            let result = follow_up(M::Hdr, E::Yes, &handed(), &saved, || { installed = true; true });
            assert_eq!(result, expected);
            assert_eq!(installed, auto);
        }
    }

    #[test]
    fn auto_srgb_is_a_saved_choice_until_another_pick() {
        let old: DisplayColor = serde_json::from_str(r#"{"gamut":0}"#).unwrap();
        assert!(!old.auto_srgb);
        let saved: DisplayColor = serde_json::from_str(r#"{"gamut":0,"auto_srgb":true}"#).unwrap();
        assert!(!saved.is_default());
        assert!(serde_json::to_string(&saved).unwrap().contains("auto_srgb"));
    }

    // Comparing only stems loses both a move and an in-place rewrite.
    #[test]
    fn watcher_distinguishes_file_and_bytes_even_with_the_same_stem() {
        let snapshot = |path: &str, b| DisplayColourSnapshot {
            handed: Some(WindowsProfile { path: path.into(), bytes: Some(std::sync::Arc::new(vec![b])) }),
            ..snap(M::Wcg, E::Yes)
        };
        let old = snapshot("a/name.icc", 1);
        assert_eq!(colour_watch_verdict(Some(&old), 0, &old, 0), ColourWatchVerdict::Unchanged);
        for new in [snapshot("b/name.icc", 1), snapshot("a/name.icc", 2)] {
            assert_eq!(colour_watch_verdict(Some(&old), 0, &new, 0), ColourWatchVerdict::Changed);
            assert!(colour_settings_changed_msg(&old, &new, "West", false).is_none());
        }
    }

    fn handed() -> L { L::Profile("handed.icc".into()) }
    fn snap(mode: M, exemption: E) -> DisplayColourSnapshot {
        DisplayColourSnapshot { mode, exemption, sdr_stem: Some("unrelated".into()), own_profile: false, handed: None }
    }

    fn screens() -> [LiveDisplay; 2] {
        ["West", "East"].map(|name| LiveDisplay {
            ident: DisplayIdent { key: name.to_lowercase(), name: name.into(), weak: false },
            ..Default::default()
        })
    }

    fn reading(key: &str, mode: M, exemption: E) -> ColourWatchEvent {
        ColourWatchEvent { key: key.into(), now: snap(mode, exemption), rebaseline: false, probe_us: 0 }
    }

    // Dropping an inactive reading loses the boot warning. Comparing only with the
    // same key loses the move notice. Pin the original sentence from 279d052c.
    const CHANGED: &str = "Windows colour settings changed: Auto Colour Management is now ON for East. Windows is managing colour, so Falcon's current output profile double-converts — switch to sRGB or run Auto-detect.";

    #[test]
    fn active_output_waits_for_the_window_and_warns_once() {
        let mut readings = ColourReadings::default();
        let live = screens();
        let early = readings.update(&live, None, Some(reading("east", M::Wcg, E::No)), false);
        assert!(early.notice.is_none());
        let boot = readings.update(&live, Some("east"), None, false);
        assert_eq!(boot.action_key, "east");
        let (level, msg, _) = boot.notice.unwrap();
        assert_eq!(level, NotifLevel::Warn);
        assert_eq!(msg, "Windows Auto Colour Management is ON for East. Windows is managing colour, so Falcon's current output profile double-converts — switch to sRGB or run Auto-detect.");
        assert!(readings.update(&live, Some("east"), None, false).notice.is_none());
    }

    #[test]
    fn active_output_compares_across_a_move_with_or_without_the_tick() {
        let live = screens();
        for (tick, legacy) in [(false, L::Stub), (true, L::Stub), (true, L::Failed)] {
            let mut readings = ColourReadings::default();
            let e = LegacyHistory::default().observe(tick, M::Wcg, &legacy);
            for ev in [reading("west", M::Sdr, E::No), reading("east", M::Wcg, e)] {
                assert!(readings.update(&live, Some("west"), Some(ev), false).notice.is_none());
            }
            let moved = readings.update(&live, Some("east"), None, false);
            assert_eq!(moved.action_key, "east");
            let (level, msg, _) = moved.notice.unwrap();
            assert_eq!(level, NotifLevel::Warn);
            assert_eq!(msg, CHANGED);
        }
    }

    #[test]
    fn active_output_adopts_sdr_silently_when_the_move_installs_srgb() {
        let live = screens();
        for cached in [true, false] {
            let mut readings = ColourReadings::default();
            let west = reading("west", M::Hdr, E::No);
            assert!(readings.update(&live, Some("west"), Some(west), false).notice.is_some());
            let mut east = Some(reading("east", M::Sdr, E::No));
            if cached {
                readings.update(&live, Some("west"), east.take(), false);
            }
            // The window resolve installs East's sRGB output before checking the readings.
            readings.output_installed();
            assert!(readings.update(&live, Some("east"), None, true).notice.is_none());
            if !cached {
                assert!(readings.update(&live, Some("east"), east, true).notice.is_none());
            }
            assert!(readings.update(&live, Some("east"), None, true).notice.is_none());
            let changed = reading("east", M::Wcg, E::No);
            assert_eq!(readings.update(&live, Some("east"), Some(changed), true).notice.unwrap().0, NotifLevel::Info);
        }
    }

    #[test]
    fn active_output_moves_quietly_between_hdr_displays_with_different_outputs() {
        let live = screens();
        let mut readings = ColourReadings::default();
        for key in ["west", "east"] {
            let ev = reading(key, M::Hdr, E::No);
            assert!(readings.update(&live, Some("west"), Some(ev), true).notice.is_none());
        }
        readings.output_installed();
        assert!(readings.update(&live, Some("east"), None, false).notice.is_none());
    }

    #[test]
    fn active_output_uses_the_latest_inactive_reading_on_arrival() {
        let mut readings = ColourReadings::default();
        let live = screens();
        for ev in [reading("west", M::Sdr, E::No), reading("east", M::Sdr, E::No), reading("east", M::Wcg, E::No)] {
            assert!(readings.update(&live, Some("west"), Some(ev), false).notice.is_none());
        }
        assert_eq!(readings.update(&live, Some("east"), None, false).notice.unwrap().1, CHANGED);
        assert!(readings.update(&live, Some("east"), None, false).notice.is_none());
    }

    #[test]
    fn active_output_moves_quietly_between_ordinary_or_exempt_displays() {
        let live = screens();
        for (mode, exemption) in [(M::Sdr, E::No), (M::Wcg, E::Yes)] {
            let mut readings = ColourReadings::default();
            let mut east = reading("east", mode, exemption);
            east.now.sdr_stem = Some("other".into());
            for ev in [reading("west", mode, exemption), east] {
                assert!(readings.update(&live, Some("west"), Some(ev), false).notice.is_none());
            }
            assert!(readings.update(&live, Some("east"), None, false).notice.is_none());
        }
    }

    #[test]
    fn legacy_answer_controls_detection_and_both_warnings() {
        for mode in [M::Wcg, M::Hdr, M::AdvancedUnknown, M::Sdr] {
            for (tick, read, managed) in [
                (true, handed(), E::Yes), (true, L::Stub, E::No), (true, L::Failed, E::Uncertain),
                (false, handed(), E::Uncertain), (false, L::Stub, E::No), (false, L::Failed, E::No),
            ] {
                let e = LegacyHistory::default().observe(tick, mode, &read);
                assert_eq!(e, if mode == M::Sdr { E::No } else { managed });
                let windows = match read { L::Profile(p) => Some(p), _ => None };
                let plan = autodetect_plan(mode, e, Some("other.icc".into()), windows);
                let warning = advanced_colour_boot_warn(mode, e, "Screen", false);
                let changed = colour_settings_changed_msg(&snap(M::Sdr, E::No), &snap(mode,e), "Screen", false);
                if mode == M::Sdr || e == E::Yes {
                    let expected = "other.icc";
                    assert_eq!(plan, AutodetectPlan::ArmProfile(expected.into()));
                    assert!(warning.is_none() && changed.is_none());
                    assert!(advanced_colour_boot_warn_english(mode, e, "Screen", false).is_none());
                } else {
                    assert!(matches!(plan, AutodetectPlan::ArmSrgb { .. }));
                    assert!(warning.unwrap().contains("double-converts"));
                    assert!(changed.unwrap().1.contains("double-converts"));
                }
            }
        }
        for mode in [M::Wcg, M::Hdr, M::AdvancedUnknown] {
            assert_eq!(autodetect_plan(mode, E::Yes, None, None), AutodetectPlan::Nothing);
            assert_eq!(autodetect_plan(mode, E::Yes, None, Some("handed.icc".into())),
                AutodetectPlan::ArmWindows("handed.icc".into()));
            assert_eq!(autodetect_plan(mode, E::Restart, Some("own.icc".into()), Some("handed.icc".into())),
                AutodetectPlan::Restart);
        }
    }

    #[test]
    fn a_failed_read_after_confirmation_does_not_arm_srgb() {
        let mut history = LegacyHistory::default();
        assert_eq!(history.observe(true, M::Wcg, &handed()), E::Yes);
        let exemption = history.observe(true, M::Wcg, &L::Failed);
        assert_eq!(autodetect_plan(M::Wcg, exemption, None, None), AutodetectPlan::Nothing);
        assert_eq!(follow_up(M::Wcg, exemption, &L::Failed, &DisplayColor::default(), || unreachable!()),
            FollowUp::Kept { srgb: true });
        assert_eq!(autodetect_plan(M::Wcg, exemption, Some("own.icc".into()), None),
            AutodetectPlan::ArmProfile("own.icc".into()));
    }

    #[test]
    fn managed_stub_keeps_the_warning_and_srgb_across_later_crossings() {
        let mut history = LegacyHistory::default();
        assert_eq!(history.observe(true, M::Hdr, &L::Stub), E::No);
        for (mode, read) in [(M::Hdr, L::Stub), (M::Wcg, handed()), (M::AdvancedUnknown, L::Stub)] {
            let ordinary = history.observe(true, M::Sdr, &handed());
            assert_eq!(ordinary, E::No);
            let managed = history.observe(true, mode, &read);
            assert_eq!(managed, E::No);
            let msg = colour_settings_changed_msg(&snap(M::Sdr, ordinary), &snap(mode, managed), "East", false).unwrap();
            assert_eq!(msg.0, NotifLevel::Warn);
            assert!(msg.1.contains("double-converts"));
            assert!(matches!(autodetect_plan(mode, managed, None, None), AutodetectPlan::ArmSrgb { .. }));
        }
    }

    #[test]
    fn first_managed_stub_after_an_sdr_start_can_be_the_cached_sdr_answer() {
        let mut history = LegacyHistory::default();
        assert_eq!(history.observe(true, M::Sdr, &L::Stub), E::No);
        assert_eq!(history.observe(true, M::Hdr, &L::Stub), E::Restart);
        assert_eq!(history.observe(true, M::Sdr, &L::Stub), E::Restart);
    }

    #[test]
    fn crossing_the_managed_boundary_is_sticky_for_that_display_only() {
        for (a,b) in [(M::Wcg,M::Sdr), (M::Sdr,M::Hdr), (M::AdvancedUnknown,M::Sdr)] {
            let mut history = LegacyHistory::default();
            let before = history.observe(true, a, &handed());
            let after = history.observe(true, b, &handed());
            assert_eq!(after, E::Restart);
            assert_eq!(history.observe(true, a, &handed()), E::Restart);
            assert_eq!(autodetect_plan(b, after, Some("old.icc".into()), None), AutodetectPlan::Restart);
            let msg = colour_settings_changed_msg(&snap(a,before), &snap(b,after), "Screen", false).unwrap();
            assert_eq!(msg.1, restart_colour_message("Screen"));
            assert!(msg.1.contains("Restart Falcon") && !msg.1.contains("double-converts"));
            assert_eq!(colour_watch_verdict(Some(&snap(a,before)), 1, &snap(b,after), 2), ColourWatchVerdict::Changed);
        }
        let mut h = LegacyHistory::default();
        assert_eq!(h.observe(true, M::Hdr, &handed()), E::Yes);
        assert_eq!(h.observe(true, M::Wcg, &handed()), E::Yes);
    }

    #[test]
    fn each_connected_managed_display_offers_one_process_wide_press() {
        for mode in [M::Wcg, M::Hdr, M::AdvancedUnknown, M::Sdr, M::Unknown] {
            assert_eq!(offer_acm(Some(mode), false, Path::new(EXE), false), mode.windows_manages_colour());
            assert!(!offer_acm(Some(mode), true, Path::new(EXE), false));
            assert!(!offer_acm(Some(mode), false, Path::new(EXE), true));
            assert!(!offer_acm(Some(mode), false, Path::new(r"\WINDOWSAPPS\Sample.exe"), false));
        }
        assert!(!offer_acm(None, false, Path::new(EXE), false));
        assert_eq!([M::Hdr, M::Sdr].map(|m| offer_acm(Some(m), false, Path::new(EXE), false)), [true,false]);

        let pressed = std::sync::OnceLock::new();
        let offered = || std::collections::BTreeSet::from(["a".to_owned(), "b".to_owned()]);
        assert_eq!(press_once(&pressed, "gone", offered(), || unreachable!()).unwrap(), None);
        assert!(press_once(&pressed, "a", offered(), || Err(std::io::ErrorKind::PermissionDenied.into())).is_err());
        assert!(pressed.get().is_none());
        assert_eq!(press_once(&pressed, "a", offered(), || Ok("restart")).unwrap(), Some("restart"));
        assert_eq!(pressed.get(), Some(&offered()));
        assert_eq!(press_once(&pressed, "b", offered(), || unreachable!()).unwrap(), None);
    }

    #[test]
    fn cleared_option_drops_the_request_for_either_profile_answer() {
        let path = std::env::temp_dir().join("acm-cancel-test.json");
        let target = ColourTarget { key: "east".into(), unit_id: None };
        let results = [L::Stub, handed()].map(|read| {
            remember_colour_target(&path, &target).unwrap();
            let pending = read_colour_target(&path, false);
            let result = pending.map(|_| {
                let e = LegacyHistory::default().observe(false, M::Hdr, &read);
                follow_up(M::Hdr, e, &read, &DisplayColor::default(), || unreachable!())
            });
            (result, path.exists())
        });
        assert_eq!(results, [(None, false); 2]);
    }

    #[test]
    fn durable_mark_waits_for_its_display_and_has_three_ends() {
        let path = std::env::temp_dir().join("acm-mark-test.json");
        let target = ColourTarget { key: "screen-a".into(), unit_id: None };
        for (read, applied, end) in [
            (handed(), true, FollowUp::Applied), (L::Stub, false, FollowUp::DidNotTake),
            (handed(), false, FollowUp::Failed), (L::Failed, false, FollowUp::Failed),
        ] {
            let restart = remember_colour_target(&path, &target).unwrap();
            assert_eq!(restart, "Restart Falcon to let it manage its own colour.");
            assert_eq!(read_colour_target(&path, true).as_ref(), Some(&target));
            assert!(!target.matches("screen-b", None));
            assert!(target.matches("screen-a", None));
            assert_eq!(follow_up(M::Sdr, E::No, &read, &DisplayColor::default(), || unreachable!()), FollowUp::Wait);
            consume_colour_target(&path, FollowUp::Wait).unwrap();
            assert!(path.exists());
            let e = LegacyHistory::default().observe(true, M::Wcg, &read);
            let saved = DisplayColor { auto_srgb: true, ..Default::default() };
            let result = follow_up(M::Wcg, e, &read, &saved, || applied);
            assert_eq!(result, end);
            consume_colour_target(&path, result).unwrap();
            assert!(!path.exists());
        }
    }
}

// ── v0.8.193 (E1/F3): the advanced-colour tables ─────────────────────────────────────────────────
#[cfg(test)]
mod advanced_colour_tests {
    use super::*;

    fn snap(mode: DisplayColorMode, stem: Option<&str>) -> DisplayColourSnapshot {
        DisplayColourSnapshot { mode, exemption: Exemption::No, sdr_stem: stem.map(str::to_string), own_profile: false, handed: None }
    }

    /// A1: the mode decoder, every row.
    ///
    /// The two `rc` branches are the ones that matter, and they are the ones the round's diagnosis
    /// had to establish by probing (§0.2): INFO_2 answers only on 24H2+, and where it does NOT the
    /// v1 struct can say THAT advanced colour is on but never WHICH kind.
    ///
    /// FALSIFIERS (L28): consult the v1 arm when INFO_2 succeeded and the "info2 wins" rows break —
    /// the owner's own measurement had v1's `wideColorEnforced` bit set with the mode OFF, so a
    /// decoder that reached for v1 first would report ACM on an SDR display, arm sRGB, and tell him
    /// to go and turn off a setting that is already off. Return `Sdr` instead of `Unknown` when both
    /// probes fail and the last row breaks: a failed probe would masquerade as a measurement, and
    /// C2's "a probe that stopped answering is not a change" rule would have nothing to test. Read
    /// `wideColorEnforced` (b2) as the WCG discriminator and the `AdvancedUnknown` rows break.
    #[test]
    fn display_colour_mode_decodes_info2_first_and_never_guesses_wcg_from_v1() {
        use DisplayColorMode as M;
        // INFO_2 answered ⇒ `activeColorMode` IS the answer, whatever v1 says.
        assert_eq!(display_color_mode_from_raw(0, 0b0100_0101, 0, 0, 0b0111), M::Sdr);
        assert_eq!(display_color_mode_from_raw(0, 0b1100_0111, 1, 0, 0b0111), M::Wcg);
        assert_eq!(display_color_mode_from_raw(0, 0b0011_0111, 2, 0, 0b0111), M::Hdr);
        // …including the owner's OWN two probes (§0.2), byte-for-byte as measured. Probe 2: INFO_2
        // value 0b01000101, activeColorMode 0, v1 bits 0b0101 — SDR, with `wideColorEnforced` SET.
        assert_eq!(
            display_color_mode_from_raw(0, 0b0100_0101, 0, 0, 0b0101),
            M::Sdr,
            "the measured SDR probe: v1's b2 is set here and must not make this WCG"
        );
        // A mode value Windows has not shipped yet: say only what the bits support.
        assert_eq!(display_color_mode_from_raw(0, 0b0000_0010, 7, 0, 0), M::AdvancedUnknown);
        assert_eq!(display_color_mode_from_raw(0, 0b0000_0001, 7, 0, 0), M::Sdr);
        // INFO_2 unavailable (pre-24H2) ⇒ v1, which can only say THAT advanced colour is on.
        assert_eq!(display_color_mode_from_raw(1, 0, 0, 0, 0b0111), M::AdvancedUnknown);
        assert_eq!(display_color_mode_from_raw(1, 0, 0, 0, 0b0101), M::Sdr);
        assert_eq!(display_color_mode_from_raw(-1073741819, 0, 0, 0, 0b0000), M::Sdr);
        // Nothing answered at all (pre-1703, or a target that is gone).
        assert_eq!(display_color_mode_from_raw(1, 0, 0, 1, 0), M::Unknown);
    }

    /// A2: `header.size` is validated by `DisplayConfigGetDeviceInfo`, so a hand-declared struct of
    /// the wrong length fails with `ERROR_INVALID_PARAMETER` — indistinguishable from "this Windows
    /// is too old", which would silently downgrade every 24H2 box to `AdvancedUnknown` and merge the
    /// two cases the owner ruled must stay separate.
    #[test]
    #[cfg(windows)]
    fn advanced_color_info_2_is_thirty_six_bytes() {
        assert_eq!(
            std::mem::size_of::<DisplayConfigGetAdvancedColorInfo2>(),
            36,
            "header(20) + value(4) + colorEncoding(4) + bitsPerColorChannel(4) + activeColorMode(4)"
        );
        assert_eq!(
            std::mem::size_of::<windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER>(),
            20,
            "…and the header half of that arithmetic is the windows crate's own"
        );
    }

    /// A4: the Auto-detect table.
    ///
    /// FALSIFIERS (L28): treat `Unknown` as a Windows-managed mode and the last two rows break —
    /// Auto-detect would refuse to arm a perfectly good profile on every Windows older than 1703
    /// and tell the user his colour management is on when nothing measured it. Drop the
    /// `would_use` payload and `ArmSrgb`'s row breaks: the note would say "use a display profile"
    /// on a machine where Falcon knows the profile's name.
    #[test]
    fn autodetect_without_an_exemption_arms_srgb_only_in_managed_modes() {
        use DisplayColorMode as M;
        let p = || Some(std::path::PathBuf::from(r"C:\prof\Dell_S2725QS_Native_v2.icm"));
        assert_eq!(autodetect_plan(M::Sdr, Exemption::No, p(), None), AutodetectPlan::ArmProfile(p().unwrap()));
        assert_eq!(autodetect_plan(M::Unknown, Exemption::No, p(), None), AutodetectPlan::ArmProfile(p().unwrap()));
        assert_eq!(autodetect_plan(M::Sdr, Exemption::No, None, None), AutodetectPlan::Nothing);
        assert_eq!(autodetect_plan(M::Unknown, Exemption::No, None, None), AutodetectPlan::Nothing);
        for m in [M::Wcg, M::Hdr, M::AdvancedUnknown] {
            assert_eq!(
                autodetect_plan(m, Exemption::No, p(), None),
                AutodetectPlan::ArmSrgb { mode: m, would_use: p() },
                "{m:?} must arm sRGB and still carry the profile it would otherwise have used"
            );
            assert_eq!(autodetect_plan(m, Exemption::No, None, None), AutodetectPlan::ArmSrgb { mode: m, would_use: None });
        }
    }

    /// A5: the Auto-detect note, spelled out.
    ///
    /// FALSIFIERS (L28): SWAP the Wcg and Hdr wordings and rows 1 and 2 fail BY NAME — which is the
    /// owner's own ruling made testable ("HDR and auto color management are different cases … so
    /// treat them separately"). Give `AdvancedUnknown` either specific wording and row 3 fails.
    /// Drop the `would_use` arm and row 4 fails. SWAP the two `active` clauses and row 5 fails: a
    /// non-active section would claim an output that is not happening (nothing is installed for a
    /// screen the window is not on), and the ACTIVE one would hedge about a switch it just made.
    #[test]
    fn advanced_colour_autodetect_note_never_merges_hdr_with_auto_colour_management() {
        use DisplayColorMode as M;
        assert_eq!(
            advanced_colour_autodetect_msg(M::Wcg, "DELL S2725QS", Some("Dell_S2725QS_Native_v2"), true),
            "Windows Auto Colour Management is ON for DELL S2725QS — Windows manages colour itself, \
             so Falcon now outputs sRGB. Turn it off (Settings → System → Display → Colour \
             management) to use the display's own profile: Dell_S2725QS_Native_v2."
        );
        assert_eq!(
            advanced_colour_autodetect_msg(M::Hdr, "DELL S2725QS", Some("Dell_S2725QS_Native_v2"), true),
            "HDR is ON for DELL S2725QS — Windows manages colour itself, so Falcon now outputs \
             sRGB. Turn HDR off to use the display's own profile: Dell_S2725QS_Native_v2."
        );
        assert_eq!(
            advanced_colour_autodetect_msg(M::AdvancedUnknown, "DELL S2725QS", None, true),
            "HDR or Auto Colour Management is ON for DELL S2725QS — Windows manages colour itself, \
             so Falcon now outputs sRGB. Turn it off (Settings → System → Display) to use a display \
             profile."
        );
        // No profile assigned ⇒ never promise one by name.
        let none = advanced_colour_autodetect_msg(M::Wcg, "DELL S2725QS", None, true);
        assert!(none.ends_with("to use a display profile."), "{none}");
        // No display name ⇒ a preposition still reads ("… is ON for this display").
        assert!(advanced_colour_autodetect_msg(M::Hdr, "  ", None, true).contains("is ON for this display"));
        // 5) a NON-active section: the config is written, the output is not switched — and the
        //    sentence says exactly that, with everything either side byte-identical to row 1.
        assert_eq!(
            advanced_colour_autodetect_msg(M::Wcg, "LG UltraFine", Some("LG_UF_2024"), false),
            "Windows Auto Colour Management is ON for LG UltraFine — Windows manages colour itself, \
             so Falcon will output sRGB on it. Turn it off (Settings → System → Display → Colour \
             management) to use the display's own profile: LG_UF_2024."
        );
        let (act, non) = (
            advanced_colour_autodetect_msg(M::Hdr, "X", None, true),
            advanced_colour_autodetect_msg(M::Hdr, "X", None, false),
        );
        assert!(act.contains("so Falcon now outputs sRGB."), "{act}");
        assert!(non.contains("so Falcon will output sRGB on it."), "{non}");
        assert_eq!(
            act.replace("Falcon now outputs sRGB", ""),
            non.replace("Falcon will output sRGB on it", ""),
            "ONE clause differs and nothing else"
        );
    }

    /// A5/C2/C3: the change notice and the boot warning, every arm.
    ///
    /// FALSIFIERS (L28): swap the Wcg/Hdr wording and rows 1 and 2 fail by name. Return WARN when
    /// Falcon already outputs sRGB and row 3 fails — that is a red alarm about a session that is
    /// already correct. Announce the OFF transition from `Unknown` and row 6 fails: Falcon would
    /// state that something was switched off which it never saw switched on. Let the profile-changed
    /// arm fire under Wcg/Hdr and row 7 fails — "Run Auto-detect to pick it up" is an instruction
    /// that cannot work in a mode where Auto-detect arms sRGB by design. Emit anything at all for
    /// `now.mode == Unknown` and row 8 fails: a probe that stopped answering is not a change.
    #[test]
    fn colour_settings_change_notice_says_which_setting_and_what_it_costs() {
        use DisplayColorMode as M;
        let d = "DELL S2725QS";
        // 1) SDR → ACM while Falcon is in a Custom profile: the WARN that matters.
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Wcg, Some("A")), d, false),
            Some((
                NotifLevel::Warn,
                "Windows colour settings changed: Auto Colour Management is now ON for DELL \
                 S2725QS. Windows is managing colour, so Falcon's current output profile \
                 double-converts — switch to sRGB or run Auto-detect."
                    .to_string()
            ))
        );
        // 2) …and HDR is a DIFFERENT sentence (the owner's ruling).
        let (lvl, hdr) =
            colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Hdr, Some("A")), d, false)
                .expect("an HDR switch-on is a change");
        assert_eq!(lvl, NotifLevel::Warn);
        assert!(hdr.starts_with("Windows colour settings changed: HDR is now ON for DELL S2725QS."), "{hdr}");
        assert!(!hdr.contains("Auto Colour Management"), "HDR's sentence never names ACM: {hdr}");
        // 3) Same transition while Falcon already outputs sRGB: INFO, and nothing to do.
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Wcg, Some("A")), d, true),
            Some((
                NotifLevel::Info,
                "Windows colour settings changed: Auto Colour Management is now ON for DELL \
                 S2725QS. Falcon already outputs sRGB — nothing to change."
                    .to_string()
            ))
        );
        // 4) ACM → SDR: the profile is usable again, and it is NAMED.
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Wcg, Some("A")), &snap(M::Sdr, Some("Dell_v2")), d, true),
            Some((
                NotifLevel::Info,
                "Windows colour settings changed: Auto Colour Management is now OFF for DELL \
                 S2725QS. Auto-detect can use the display's profile again: Dell_v2."
                    .to_string()
            ))
        );
        // 5) …with no profile assigned, the sentence simply stops.
        let (_, off_none) =
            colour_settings_changed_msg(&snap(M::Hdr, None), &snap(M::Sdr, None), d, true).unwrap();
        assert!(off_none.ends_with("Auto-detect can use the display's profile again."), "{off_none}");
        assert!(off_none.contains("HDR is now OFF"), "the OFF sentence names the PREVIOUS mode: {off_none}");
        // 6) Unknown → SDR is NOT an "is now OFF" claim (nothing was ever observed on).
        assert_eq!(colour_settings_changed_msg(&snap(M::Unknown, Some("A")), &snap(M::Sdr, Some("A")), d, true), None);
        // 7) Same mode, a newly assigned profile — but ONLY where Auto-detect could act on it.
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Sdr, Some("B")), d, true),
            Some((NotifLevel::Info, "Windows now assigns B to DELL S2725QS. Run Auto-detect to pick it up.".to_string()))
        );
        // …and a display that had NONE and now has one is the same actionable fact, so it is the
        // same sentence (architect review of v0.8.193).
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Sdr, None), &snap(M::Sdr, Some("B")), d, true),
            Some((NotifLevel::Info, "Windows now assigns B to DELL S2725QS. Run Auto-detect to pick it up.".to_string()))
        );
        // …while a profile going AWAY has nothing to run Auto-detect for; the one thing worth
        // saying is that Falcon has not quietly dropped what it is already using.
        assert_eq!(
            colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Sdr, None), d, false),
            Some((
                NotifLevel::Info,
                "Windows no longer assigns a colour profile to DELL S2725QS — Falcon keeps its \
                 current output profile."
                    .to_string()
            ))
        );
        for (was, now_) in [(Some("A"), Some("B")), (None, Some("B")), (Some("A"), None)] {
            assert_eq!(
                colour_settings_changed_msg(&snap(M::Wcg, was), &snap(M::Wcg, now_), d, true),
                None,
                "under ACM, Auto-detect arms sRGB — telling him to run it would be a dead instruction"
            );
        }
        // 8) Nothing measurable, and plain no-change.
        assert_eq!(colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Unknown, None), d, false), None);
        assert_eq!(colour_settings_changed_msg(&snap(M::Sdr, Some("A")), &snap(M::Sdr, Some("A")), d, false), None);
        assert_eq!(colour_settings_changed_msg(&snap(M::Sdr, None), &snap(M::Sdr, None), d, false), None);
        // C3: the BOOT arm — the same body clause, an honest lead-in (nothing "changed" at launch).
        assert_eq!(
            advanced_colour_boot_warn(M::Wcg, Exemption::No, d, false),
            Some(
                "Windows Auto Colour Management is ON for DELL S2725QS. Windows is managing colour, \
                 so Falcon's current output profile double-converts — switch to sRGB or run \
                 Auto-detect."
                    .to_string()
            )
        );
        assert!(
            !advanced_colour_boot_warn(M::Wcg, Exemption::No, d, false).unwrap().contains("changed"),
            "the boot line must never claim a change that did not happen"
        );
        assert_eq!(advanced_colour_boot_warn(M::Wcg, Exemption::No, d, true), None, "already sRGB ⇒ nothing to warn about");
        assert_eq!(advanced_colour_boot_warn(M::Sdr, Exemption::No, d, false), None);
        assert_eq!(advanced_colour_boot_warn(M::Unknown, Exemption::No, d, false), None);
    }

    /// C4/C5 (E4 iii): the watcher's baseline + debounce rule.
    ///
    /// FALSIFIER (L28): ignore the epoch (i.e. drop B2's re-baseline at the gamut chokepoint and at
    /// Auto-detect) and row 3 returns `Changed` — the user clicks Auto-detect, Falcon arms sRGB and
    /// says so, and two seconds later the watcher tells him Windows changed something. Return
    /// `Changed` for the first snapshot and row 1 fails: there is no previous reading for this
    /// display. Drop the equality test and row 2 fails: every poll
    /// would notify, forever.
    #[test]
    fn colour_watch_baselines_the_first_read_and_never_reports_falcons_own_change() {
        use DisplayColorMode as M;
        let a = snap(M::Sdr, Some("A"));
        let b = snap(M::Wcg, Some("A"));
        // 1) nothing to compare against.
        assert_eq!(colour_watch_verdict(None, 0, &a, 0), ColourWatchVerdict::First);
        assert_eq!(colour_watch_verdict(None, 3, &a, 9), ColourWatchVerdict::First, "…even across a bump");
        // 2) identical ⇒ silence (C5).
        assert_eq!(colour_watch_verdict(Some(&a), 4, &a.clone(), 4), ColourWatchVerdict::Unchanged);
        // 3) a difference that spans a FALCON-side change is adopted, not announced.
        assert_eq!(colour_watch_verdict(Some(&a), 4, &b, 5), ColourWatchVerdict::Rebaseline);
        // 4) a real Windows-side difference.
        assert_eq!(colour_watch_verdict(Some(&a), 4, &b, 4), ColourWatchVerdict::Changed);
        // …and the epoch is a plain inequality, so a wrap or a skip still re-baselines.
        assert_eq!(colour_watch_verdict(Some(&a), u64::MAX, &b, 0), ColourWatchVerdict::Rebaseline);
    }

    /// C1 (verifier RED, L42): a kick that is ALREADY pending must skip the wait outright and must
    /// be CONSUMED.
    ///
    /// This is the property the first cut did not have. It wrote the flag, cleared the flag, and
    /// never read it — so a `WM_DISPLAYCHANGE` that arrived while the watcher was inside its own
    /// ~1.2 ms snapshot had no waiter to notify and was lost, and the "wakes the watcher early"
    /// promise quietly became "waits up to 2 s like everything else".
    ///
    /// Testable without a thread and without a 2 s wait because the wait is its own function with
    /// the period as a parameter: a TEN SECOND period is passed, so if the flag is ignored the call
    /// blocks for ten seconds and the elapsed assertion fails, while the fixed code returns in
    /// microseconds. No timing tolerance is being relied on — the gap is six orders of magnitude.
    ///
    /// Safe to run in parallel with the rest of the suite: `COLOUR_KICK` is process-wide, but no
    /// other test touches it and `start_display_colour_watch` is never called under `cargo test`,
    /// so this test is the only actor on that static.
    ///
    /// FALSIFIER (L28), verified: restore the old wait shape (`lock` → unconditional `wait_timeout`
    /// → clear) and this row fails by name on the elapsed assertion.
    #[test]
    fn a_pending_colour_kick_skips_the_wait_and_is_consumed() {
        kick_colour_watch();
        assert!(
            *COLOUR_KICK.lock().unwrap(),
            "the kick must actually arm the predicate — a write nothing reads is the defect"
        );
        let t = std::time::Instant::now();
        colour_watch_await_due_for(std::time::Duration::from_secs(10));
        let waited = t.elapsed();
        assert!(
            waited < std::time::Duration::from_secs(1),
            "a pending kick must skip the wait entirely, not sit out the period (waited {waited:?})"
        );
        assert!(
            !*COLOUR_KICK.lock().unwrap(),
            "…and it must be CONSUMED, so one kick buys one immediate pass and not an unbounded spin"
        );
    }

    /// A3 (E4 i, as REVISED by this round's own measurement): the modern arm reads the display's
    /// **SDR** association, not its HDR one.
    ///
    /// The spec's planned red-first — "put `CPST_NONE` back and this machine's Auto-detect goes
    /// silent" — was measured and DOES NOT redden here: probed on the owner's own display on 08-17,
    /// in SDR mode, `CPST_NONE` succeeds and returns exactly what `CPST_STANDARD` returns. The
    /// 08-16 diagnosis' `0x80070002` was taken while the display was in Auto Colour Management,
    /// which is the state the field log came from. So the constant is pinned by the difference that
    /// EXISTS in every state instead: `CPST_EXTENDED_DISPLAY_COLOR_MODE` names a DIFFERENT FILE
    /// (`Dell_S2725QS_HDR.icm` against `Dell_S2725QS_Native_v2.icm`), and arming the HDR profile for
    /// an SDR window is a real colour error, not a spelling one.
    ///
    /// FALSIFIER (L28), verified: change the production subtype to `CPST_EXTENDED_DISPLAY_COLOR_MODE`
    /// and this row fails BY NAME. Skips, loudly, on a machine whose two subtypes agree (no HDR
    /// association) or that has no modern API at all (§1F) — a skip is not a pass, so it says which.
    #[test]
    #[cfg(windows)]
    fn the_modern_arm_reads_the_displays_sdr_association_not_its_hdr_one() {
        use windows::core::PWSTR;
        use windows::Win32::UI::ColorSystem::{
            COLORPROFILESUBTYPE, CPST_EXTENDED_DISPLAY_COLOR_MODE, CPST_STANDARD_DISPLAY_COLOR_MODE,
            CPT_ICC, WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE,
        };
        let hint = DisplayHint::default();
        let paths = active_display_paths();
        let devices: Vec<Option<String>> = paths.iter().map(|p| p.device.clone()).collect();
        let positions: Vec<(i32, i32)> = paths.iter().map(|p| p.position).collect();
        let ModernSource::At(i) = pick_modern_source(&devices, &positions, &hint) else {
            eprintln!("skipped: no active display source (headless session)");
            return;
        };
        let Some(api) = modern_icc_api() else {
            eprintln!("skipped: no modern per-display colour API on this Windows (§1F — build < 20348)");
            return;
        };
        let (luid, sid) = paths[i].source;
        // Ask the SAME way production does, so the comparison is of the SUBTYPE and nothing else.
        let ask = |st: COLORPROFILESUBTYPE| unsafe {
            let mut scope = WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE;
            if (api.get_display_user_scope)(luid, sid, &mut scope).is_err() {
                scope = WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE;
            }
            let mut pw = PWSTR::null();
            if (api.get_display_default)(scope, luid, sid, CPT_ICC, st, &mut pw).is_err() {
                return None;
            }
            let s = pw.to_string().unwrap_or_default();
            (!s.is_empty()).then_some(s)
        };
        let (Some(sdr), Some(hdr)) =
            (ask(CPST_STANDARD_DISPLAY_COLOR_MODE), ask(CPST_EXTENDED_DISPLAY_COLOR_MODE))
        else {
            eprintln!("skipped: this display does not answer for both subtypes");
            return;
        };
        if sdr.eq_ignore_ascii_case(&hdr) {
            eprintln!("skipped: this display's SDR and HDR associations are the same file ({sdr})");
            return;
        }
        let got = detect_monitor_sdr_and_mode(&hint)
            .0
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .expect("both subtypes answered, so the arm must resolve one of them");
        assert!(
            got.eq_ignore_ascii_case(&sdr),
            "the modern arm must read the SDR association ({sdr}), not the HDR one ({hdr}) — got {got}"
        );
    }

    /// §1F (F1/F3): the runtime binder.
    ///
    /// The whole Windows 10 fix rests on this returning `None` rather than panicking or binding
    /// something wrong, so it is exercised against a symbol that cannot exist and a DLL that cannot
    /// exist. The POSITIVE half is conditional by nature — on Windows 10 the real export is absent,
    /// which is the case the round exists for — so it asserts the pair only when the box HAS it and
    /// prints why when it does not.
    ///
    /// FALSIFIER (L28): make the binder `unwrap` either symbol and the bogus-symbol row panics
    /// instead of failing gracefully — which on a Windows 10 box would be a crash at the first
    /// Auto-detect rather than the honest legacy fallback.
    #[test]
    #[cfg(windows)]
    fn modern_icc_binder_declines_a_symbol_that_does_not_exist() {
        assert!(
            bind_modern_icc("mscms.dll", b"ColorProfileGetDisplayDefault\0", b"Falcon_NoSuchExport_v0_8_193\0").is_none(),
            "a missing SECOND symbol must decline the whole binding, not half of it"
        );
        assert!(
            bind_modern_icc("mscms.dll", b"Falcon_NoSuchExport_v0_8_193\0", b"ColorProfileGetDisplayUserScope\0").is_none(),
            "…and so must a missing FIRST one"
        );
        assert!(
            bind_modern_icc("falcon_no_such_library_v0_8_193.dll", b"a\0", b"b\0").is_none(),
            "a DLL that cannot be loaded is a decline, never a panic"
        );
        match bind_modern_icc(
            "mscms.dll",
            b"ColorProfileGetDisplayDefault\0",
            b"ColorProfileGetDisplayUserScope\0",
        ) {
            Some(_) => {}
            None => eprintln!(
                "skipped the positive row: this Windows has no ColorProfileGetDisplay* export \
                 (build < 20348) — which is exactly the state §1F exists for"
            ),
        }
    }
}

#[cfg(test)]
mod display_pick_tests {
    use super::{gdi_fallback_target, pick_display_source, DisplayHint, GdiFallback};

    /// v0.8.104 (Round-A C6/C11 — the RED): the LEGACY fallback's decision. A3 threaded the hint into
    /// the modern arm only, and `.or_else` then ran a hint-BLIND `GetDC(NULL)` — the PRIMARY display's
    /// association — on every `None` the modern arm produced, including its two ordinary exits ("this
    /// display has no profile assigned yet", "the named file isn't in the colour directory"). On the
    /// exact rig A3 was written for (laptop primary with a vendor profile + a freshly-calibrated
    /// external), clicking "Auto-detect this monitor" with the window on the external therefore armed
    /// the LAPTOP's profile as the destination of every photo transform and of the UI chrome, with a
    /// lit "Custom: <laptop profile>" chip, no toast, and a log line claiming the external was read.
    ///
    /// FALSIFIERS (L28): make the `Refuse` arm fall through to `PrimaryNoHint` — i.e. restore the old
    /// "any failure ⇒ read the primary" behaviour — and row 3 fails; ignore `hint.device` and row 1
    /// fails (the fallback goes back to being unaimable); treat an EMPTY hint as `Refuse` and row 4
    /// fails, which would break auto-detect on a pre-show boot where the old code worked.
    #[test]
    fn the_legacy_fallback_aims_at_the_window_or_refuses() {
        // 1) the ordinary success shape: winit resolved the window's monitor, device name and all.
        let external = DisplayHint {
            origin: Some((1920, 0)),
            device: Some(r"\\.\DISPLAY2".into()),
            native_id: None,
        };
        assert_eq!(
            gdi_fallback_target(&external),
            GdiFallback::Device(r"\\.\DISPLAY2".into()),
            "the fallback must read the WINDOW's panel — the button says 'this monitor'"
        );
        // 2) …and it is the DEVICE that decides, not the origin: a window on the primary still gets
        //    an aimed read rather than the whole-screen DC.
        let primary_panel =
            DisplayHint { origin: Some((0, 0)), device: Some(r"\\.\DISPLAY1".into()), native_id: None };
        assert_eq!(gdi_fallback_target(&primary_panel), GdiFallback::Device(r"\\.\DISPLAY1".into()));
        // 3) THE RED: a display was resolved but cannot be aimed at. Refusing is the whole fix —
        //    the caller then shows "Couldn't detect a monitor colour profile — use Load profile
        //    instead" instead of arming a different panel's ICC and calling it success.
        let unaimable = DisplayHint { origin: Some((1920, 0)), device: None, native_id: None };
        assert_eq!(
            gdi_fallback_target(&unaimable),
            GdiFallback::Refuse,
            "a resolved-but-unreadable display must NEVER answer with the primary's profile"
        );
        let blank_device =
            DisplayHint { origin: Some((1920, 0)), device: Some(String::new()), native_id: None };
        assert_eq!(gdi_fallback_target(&blank_device), GdiFallback::Refuse, "…empty name too");
        // 4) the ONE case where the primary is correct: nothing was resolved, so there is no window
        //    to be "on". This is the pre-v0.8.100 behaviour, deliberately preserved.
        assert_eq!(gdi_fallback_target(&DisplayHint::default()), GdiFallback::PrimaryNoHint);
        assert!(DisplayHint::default().is_empty());
        assert!(!external.is_empty(), "a hint with any field set is not the empty hint");
        // The Mac arm's id alone is a resolved display with no GDI device — Windows must refuse it
        // rather than read the primary (the branch a cross-platform hint could otherwise slip into).
        let mac_shaped = DisplayHint { origin: None, device: None, native_id: Some(7) };
        assert_eq!(gdi_fallback_target(&mac_shaped), GdiFallback::Refuse);
    }

    /// v0.8.100 (A3 / design-sweep O30): "Auto-detect this monitor" must read the display the WINDOW
    /// occupies. This is the decision, isolated from Win32: given the active source modes' desktop
    /// positions and the window's monitor origin, which source do we ask for a profile?
    ///
    /// The owner's own setup is row 1: a laptop at (0,0) that is the OS primary, plus a calibrated
    /// Dell to its right. Pre-v0.8.100 the answer was always index 0 (the laptop) — a plausible-
    /// looking success that put every photo through the wrong profile.
    ///
    /// FALSIFIERS (L28): revert to "always (0,0)" and rows 1 and 2 fail; drop the (0,0) fallback and
    /// row 3 (no hint) picks arbitrarily; drop the final `Some(0)` and row 4 (a desktop that does not
    /// start at the origin — a left-hand secondary makes the primary's x negative) returns None and
    /// auto-detect dies on a machine where the old code still worked.
    #[test]
    fn pick_display_source_prefers_the_window_then_the_primary() {
        // 1) laptop primary at (0,0), external to its right; the window is on the external.
        let two = [(0, 0), (1920, 0)];
        assert_eq!(pick_display_source(&two, Some((1920, 0))), Some(1), "the window's display wins");
        // 2) …and the same rig with the window back on the laptop.
        assert_eq!(pick_display_source(&two, Some((0, 0))), Some(0));
        // 3) no hint (pre-show boot / unresolvable monitor) → the OS primary, the old behaviour.
        assert_eq!(pick_display_source(&two, None), Some(0), "no hint ⇒ primary, never index order");
        // …and a hint that matches nothing (monitor unplugged mid-click) degrades the same way.
        assert_eq!(pick_display_source(&two, Some((5000, 5000))), Some(0));
        // 4) desktop that does not contain (0,0) as a source origin at all: still answer.
        let odd = [(-1920, 120), (0, 40)];
        assert_eq!(pick_display_source(&odd, None), Some(0), "no (0,0) source ⇒ the first source");
        assert_eq!(pick_display_source(&odd, Some((0, 40))), Some(1), "…but an exact hint still wins");
        // 5) vertical stacks and negative origins are ordinary matches, not special cases.
        let stack = [(0, 0), (0, -1080), (0, 1080)];
        assert_eq!(pick_display_source(&stack, Some((0, -1080))), Some(1));
        assert_eq!(pick_display_source(&stack, Some((0, 1080))), Some(2));
        // 6) no displays at all → no answer (the caller then falls through to the GDI path).
        assert_eq!(pick_display_source(&[], Some((0, 0))), None);
        assert_eq!(pick_display_source(&[], None), None);
    }

    /// v0.8.105 (W11): the MODERN arm's choice. v0.8.104 shipped the absolute contract ("a hint that
    /// cannot be honoured returns None") in two doc sites while this arm still walked POSITIONS and
    /// degraded — an origin matching no active source fell to the desktop origin, so the PRIMARY's
    /// profile came back as an unqualified success: chip lit "Custom: <the other panel's profile>",
    /// gamut switched, chrome re-transformed, no toast. The RED's harm class, narrowed to a
    /// coordinate mismatch or a plug/unplug race and left in.
    ///
    /// The fix is also the removal of a coordinate-space assumption: the GDI DEVICE NAME the window
    /// hint now carries is the exact key `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName`
    /// answers with, so no DPI or virtual-desktop geometry enters the decision at all.
    ///
    /// FALSIFIERS (L28): restore the positional degrade (fall back to `pick_display_source(.., want)`
    /// for a named hint) and row 3 fails, returning the primary for a panel that is not there; drop
    /// the device match and row 1 fails (it would pick by position, i.e. by luck of coordinate
    /// space); treat the EMPTY hint as `Refuse` and row 5 fails, which would break auto-detect on a
    /// pre-show boot; make the name match case-SENSITIVE and row 2 fails.
    #[test]
    fn the_modern_arm_matches_the_device_or_refuses() {
        use super::{pick_modern_source, ModernSource};
        let names = |v: &[&str]| -> Vec<Option<String>> { v.iter().map(|s| Some(s.to_string())).collect() };
        let two = [(0, 0), (1920, 0)];
        let devs = names(&[r"\\.\DISPLAY1", r"\\.\DISPLAY2"]);
        let hint = |d: Option<&str>, o: Option<(i32, i32)>| DisplayHint {
            origin: o,
            device: d.map(|s| s.to_string()),
            native_id: None,
        };
        // 1) the window's own panel, BY NAME — even when its origin would have matched another
        //    source (a coordinate space the two APIs need not agree about).
        assert_eq!(
            pick_modern_source(&devs, &two, &hint(Some(r"\\.\DISPLAY2"), Some((0, 0)))),
            ModernSource::At(1),
            "the device name decides; the origin is not consulted when a name is present"
        );
        // 2) Windows' own casing of the same name.
        assert_eq!(
            pick_modern_source(&devs, &two, &hint(Some(r"\\.\display2"), None)),
            ModernSource::At(1)
        );
        // 3) THE FIX: a resolved display that matches NO active source. Refuse — never the primary.
        assert_eq!(
            pick_modern_source(&devs, &two, &hint(Some(r"\\.\DISPLAY7"), Some((1920, 0)))),
            ModernSource::Refuse,
            "an unmatchable named hint must not degrade to another panel's profile"
        );
        // 4) …and the same for an origin-only hint (GetMonitorInfoW failed, W10's graceful None)
        //    whose position matches nothing.
        assert_eq!(
            pick_modern_source(&devs, &two, &hint(None, Some((5000, 5000)))),
            ModernSource::Refuse
        );
        assert_eq!(
            pick_modern_source(&devs, &two, &hint(None, Some((1920, 0)))),
            ModernSource::At(1),
            "…but an origin-only hint that DOES match is still honoured"
        );
        // 5) the EMPTY hint keeps the pre-v0.8.100 behaviour: the primary at the desktop origin.
        assert_eq!(pick_modern_source(&devs, &two, &DisplayHint::default()), ModernSource::At(0));
        // 6) sources whose name could not be read never match a named hint, and no sources at all
        //    is its own answer (the caller falls through to the legacy arm).
        let unnamed: Vec<Option<String>> = vec![None, None];
        assert_eq!(
            pick_modern_source(&unnamed, &two, &hint(Some(r"\\.\DISPLAY2"), Some((1920, 0)))),
            ModernSource::Refuse
        );
        assert_eq!(pick_modern_source(&[], &[], &DisplayHint::default()), ModernSource::NoSources);
    }

    /// v0.8.105 (W14): `GetICMProfileW` hands back the SYSTEM DEFAULT for a device with no
    /// association of its own — so the legacy arm's "success" on a freshly-calibrated panel with no
    /// profile assigned yet would be "Custom: sRGB Color Space Profile", presented as a successful
    /// auto-detect of that panel. Near-harmless in colour, dishonest in fact, and it would have been
    /// the OWNER's own outcome on the rig C6 was written for.
    ///
    /// FALSIFIER (L28): drop the check in `detect_monitor_icc_gdi` and the app arms the default
    /// profile as a per-display association; make the comparison case-SENSITIVE and row 2 fails.
    #[test]
    fn the_system_default_profile_is_not_a_per_display_association() {
        use super::is_system_default_srgb_profile;
        // Per-platform dir: backslashes are not separators off Windows, so the Windows spool dir
        // would defeat `file_name()` there — each arm exercises NATIVE separator stripping.
        #[cfg(windows)]
        let dir = r"C:\Windows\System32\spool\drivers\color\";
        #[cfg(not(windows))]
        let dir = "/Library/ColorSync/Profiles/";
        assert!(is_system_default_srgb_profile(&format!("{dir}sRGB Color Space Profile.icm")));
        assert!(is_system_default_srgb_profile(&format!("{dir}SRGB COLOR SPACE PROFILE.ICM")), "casing varies");
        assert!(is_system_default_srgb_profile("sRGB Color Space Profile.icm"), "bare filename form");
        // A real per-display profile — the owner's own — must still be accepted.
        assert!(!is_system_default_srgb_profile(&format!("{dir}Dell_S2725QS_Native_v2.icm")));
        assert!(!is_system_default_srgb_profile(&format!("{dir}sRGB Color Space Profile v2.icm")));
        assert!(!is_system_default_srgb_profile(""));
    }
}

#[cfg(test)]
mod icc_description_tests {
    use super::icc_description;

    // A minimal ICC v2 blob whose single tag is a `desc` textDescriptionType carrying `name`.
    fn build_v2_desc(name: &str) -> Vec<u8> {
        let mut v = vec![0u8; 128]; // header (contents irrelevant to icc_description)
        v.extend_from_slice(&1u32.to_be_bytes()); // tag count → now len 132
        let data_off = 132 + 12; // one 12-byte tag entry precedes the data → 144
        let mut data = Vec::new();
        data.extend_from_slice(b"desc");
        data.extend_from_slice(&[0, 0, 0, 0]); // reserved
        let count = name.len() + 1; // ASCII count INCLUDES the NUL terminator
        data.extend_from_slice(&(count as u32).to_be_bytes());
        data.extend_from_slice(name.as_bytes());
        data.push(0); // NUL
        v.extend_from_slice(b"desc"); // tag-table entry: sig
        v.extend_from_slice(&(data_off as u32).to_be_bytes()); // offset
        v.extend_from_slice(&(data.len() as u32).to_be_bytes()); // size → now len 144
        v.extend_from_slice(&data);
        v
    }

    // A minimal ICC v4 blob whose single tag is an `mluc` with one en-US UTF-16BE record.
    fn build_v4_mluc(name: &str) -> Vec<u8> {
        let mut v = vec![0u8; 128];
        v.extend_from_slice(&1u32.to_be_bytes()); // tag count
        let data_off = 132 + 12; // 144
        let utf16: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        let str_off_in_tag = 16 + 12; // mluc header (16) + one record (12) = 28
        let mut data = Vec::new();
        data.extend_from_slice(b"mluc");
        data.extend_from_slice(&[0, 0, 0, 0]); // reserved
        data.extend_from_slice(&1u32.to_be_bytes()); // record count
        data.extend_from_slice(&12u32.to_be_bytes()); // record size
        data.extend_from_slice(b"enUS"); // lang "en" + country "US"
        data.extend_from_slice(&(utf16.len() as u32).to_be_bytes()); // length (bytes)
        data.extend_from_slice(&(str_off_in_tag as u32).to_be_bytes()); // offset from tag start
        data.extend_from_slice(&utf16);
        v.extend_from_slice(b"mluc");
        v.extend_from_slice(&(data_off as u32).to_be_bytes());
        v.extend_from_slice(&(data.len() as u32).to_be_bytes());
        v.extend_from_slice(&data);
        v
    }

    #[test]
    fn parses_v2_desc() {
        assert_eq!(icc_description(&build_v2_desc("Color LCD")).as_deref(), Some("Color LCD"));
    }

    #[test]
    fn parses_v4_mluc() {
        assert_eq!(icc_description(&build_v4_mluc("Display P3")).as_deref(), Some("Display P3"));
    }

    #[test]
    fn caps_at_64_chars() {
        let long = "X".repeat(200);
        let out = icc_description(&build_v2_desc(&long)).unwrap();
        assert_eq!(out.chars().count(), 64);
    }

    #[test]
    fn rejects_malformed() {
        assert_eq!(icc_description(&[]), None); // empty
        assert_eq!(icc_description(&[0u8; 100]), None); // shorter than the 132-byte header+count
        // A header claiming 5 tags but no room for the table → the bound check rejects it.
        let mut trunc = vec![0u8; 132];
        trunc[128..132].copy_from_slice(&5u32.to_be_bytes());
        assert_eq!(icc_description(&trunc), None);
        // Well-formed header, one tag, but an absurd desc ASCII count (past EOF) → None, no panic.
        let mut absurd = build_v2_desc("ok");
        let n = absurd.len();
        absurd[144 + 8..144 + 12].copy_from_slice(&u32::MAX.to_be_bytes()); // desc count = 4 GiB
        assert_eq!(icc_description(&absurd), None);
        assert_eq!(n, absurd.len()); // (sanity: we only mutated in place)
        // A valid header whose only tag is neither desc nor mluc → None.
        let mut other = vec![0u8; 128];
        other.extend_from_slice(&1u32.to_be_bytes());
        other.extend_from_slice(b"wtpt");
        other.extend_from_slice(&144u32.to_be_bytes());
        other.extend_from_slice(&20u32.to_be_bytes());
        other.extend_from_slice(&[0u8; 20]);
        assert_eq!(icc_description(&other), None);
    }
}

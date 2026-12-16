use super::*;

    /// v0.8.59: the association family list itself — the v0.8.55 formats batch's GIF/BMP/JXL are
    /// associable, APNG rides the PNG family (v0.8.56), and the deliberately-unsupported AVIF/TGA
    /// are NOT in any family (unsupported formats must never be associable). Platform-neutral:
    /// registration/read-back/removal are all driven off this one list, so pinning its contents
    /// pins every path's coverage (the Windows round-trip below exercises the registry itself).
    #[test]
    fn assoc_families_cover_supported_formats_only() {
        let all: Vec<&str> =
            crate::support::ASSOC_FAMILIES.iter().flat_map(|(_, e)| e.iter().copied()).collect();
        assert_eq!(crate::support::ASSOC_FAMILIES.len(), 9, "9 families: 8 finished + RAW");
        for ext in ["gif", "bmp", "jxl", "apng"] {
            assert!(all.contains(&ext), "v0.8.55-batch format `{ext}` must be associable");
        }
        for ext in ["avif", "tga"] {
            assert!(!all.contains(&ext), "unsupported `{ext}` must NOT be associable");
        }
        // The exts[0] stability rule: exts[0] stays the family's long-standing primary ext, for row
        // and label stability. Since 1.1.0-rc.1 (issue #11) assoc_family_states reads a family as on
        // when ANY of its extensions is claimed, so a registered family reads back unchanged either way.
        let firsts: Vec<&str> = crate::support::ASSOC_FAMILIES.iter().map(|(_, e)| e[0]).collect();
        assert_eq!(
            firsts,
            ["jpg", "png", "tif", "heic", "webp", "gif", "bmp", "jxl", "cr3"],
            "family probe exts (exts[0]) must stay stable"
        );
        // RAW stays LAST — the const order is the Settings-card row order (finished, then opt-in RAW)
        // and the main.rs index mapping (refresh-assoc / assoc-apply) is written against it.
        assert_eq!(crate::support::ASSOC_FAMILIES.last().unwrap().1, crate::support::RAW_EXTS);
        // v0.8.71 (Round B assoc): HEIC_FAMILY_IDX points at the HEIC family — the WIC-probe gate's
        // target. A list reorder that moves HEIC must move this const with it or the gate would
        // silently disable the wrong family.
        assert_eq!(
            crate::support::ASSOC_FAMILIES[crate::support::HEIC_FAMILY_IDX].1,
            ["heic", "heif"],
            "HEIC_FAMILY_IDX must point at the HEIC family"
        );
    }

    /// 1.1.0-rc.1 (issue #11, the plan's A5). Falsifier: treat an unknown codec answer (a failed or
    /// incomplete check) as "not installed".
    #[test]
    fn only_a_definite_heic_absence_disables_the_row() {
        use crate::support::heic_assoc_available;
        assert!(heic_assoc_available(Some(true)));
        assert!(heic_assoc_available(None), "a failed check is not absence");
        assert!(!heic_assoc_available(Some(false)));
    }

    /// v0.8.71 (Round B assoc): the pure HEIC apply-gate — codec absent forces ONLY the HEIC slot
    /// off (a machine without the HEVC/HEIF Image Extensions must never register an Open-With claim
    /// it can't honour); codec present passes every family through untouched.
    #[test]
    fn gate_heic_masks_only_the_heic_family() {
        use crate::support::{gate_heic, HEIC_FAMILY_IDX};
        // codec present → identity.
        let mut on = [true; 9];
        gate_heic(&mut on, true);
        assert_eq!(on, [true; 9], "available codec must not touch the mask");
        // codec absent → exactly the HEIC slot drops.
        let mut on = [true; 9];
        gate_heic(&mut on, false);
        let mut expect = [true; 9];
        expect[HEIC_FAMILY_IDX] = false;
        assert_eq!(on, expect, "absent codec must clear ONLY the HEIC slot");
        // already-off HEIC stays off; other families' states survive verbatim.
        let mut mixed = [true, false, true, false, true, false, true, false, true];
        let before = mixed;
        gate_heic(&mut mixed, false);
        assert_eq!(mixed, before, "an already-off HEIC slot is a no-op");
    }

    /// v0.8.71 (Round B assoc): the real WIC probe is READ-ONLY and session-cached — calling it
    /// twice must return the same answer without panicking (whether or not this machine has the
    /// codec; the value itself is machine-dependent, so only determinism is asserted).
    #[cfg(windows)]
    #[test]
    fn wic_heif_probe_is_deterministic() {
        let first = falcon_decode::wic_heif_codec_present();
        let second = falcon_decode::wic_heif_codec_present();
        assert_eq!(first, second, "session cache must make the probe deterministic");
        eprintln!("wic_heif_codec_present() = {first} on this machine");
    }

    /// v0.9.16 (Round B assoc, Mac): the plist ↔ family alignment pin. v0.9.17 (FIX 4): now
    /// BIDIRECTIONAL set equality — the UTIs parsed OUT of scripts/mac-bundle.sh's
    /// CFBundleDocumentTypes must EXACTLY equal the flattened MAC_FAMILY_UTIS, so drift on EITHER side
    /// (a UTI added to the table but not the plist, OR to the plist but not the table) fails here, on
    /// every host. Also pins: MAC_FAMILY_UTIS index-aligned with ASSOC_FAMILIES; every
    /// UTImportedTypeDeclarations identifier is itself a declared family UTI (no dead imports) + the
    /// three imported extensions; the Alternate/Viewer posture (declaring never claims the OS default);
    /// FALCON_BUNDLE_ID == the bundle's CFBundleIdentifier; avif/tga stay absent.
    #[test]
    fn mac_plist_covers_assoc_families() {
        use crate::support::{ASSOC_FAMILIES, FALCON_BUNDLE_ID, MAC_FAMILY_UTIS};
        use std::collections::BTreeSet;
        let script_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/mac-bundle.sh");
        let script = std::fs::read_to_string(&script_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", script_path.display()));
        assert_eq!(
            MAC_FAMILY_UTIS.len(),
            ASSOC_FAMILIES.len(),
            "MAC_FAMILY_UTIS must stay index-aligned with ASSOC_FAMILIES"
        );
        for ((label, _), utis) in ASSOC_FAMILIES.iter().zip(MAC_FAMILY_UTIS) {
            assert!(!utis.is_empty(), "family {label} must declare at least one UTI");
        }
        // ── plist parse helpers (heredoc is well-formed by construction; keep it dependency-free) ──
        // The substring of `s` between `start` and `end` (end-exclusive; to string end if `end` absent).
        let between = |s: &str, start: &str, end: &str| -> String {
            let a = s.find(start).map(|i| i + start.len()).expect("plist marker present");
            let rest = &s[a..];
            rest.find(end).map(|b| &rest[..b]).unwrap_or(rest).to_string()
        };
        // Every <string>X</string> in `s` whose X looks like a UTI (contains a '.'). Inside
        // CFBundleDocumentTypes the only dotted <string>s are the LSItemContentTypes UTIs (the type
        // name/role/rank literals — "Image", "Viewer", "Alternate" — carry no dot), and comment prose
        // is never inside <string> tags, so this yields exactly the doc-type UTI set.
        let dotted_strings = |s: &str| -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            let mut rest = s;
            while let Some(i) = rest.find("<string>") {
                let after = &rest[i + "<string>".len()..];
                let Some(j) = after.find("</string>") else { break };
                let val = &after[..j];
                if val.contains('.') {
                    out.insert(val.to_string());
                }
                rest = &after[j + "</string>".len()..];
            }
            out
        };
        // The <string> value that immediately follows each "<key>{key}</key>".
        let key_values = |s: &str, key: &str| -> BTreeSet<String> {
            let marker = format!("<key>{key}</key>");
            let mut out = BTreeSet::new();
            let mut rest = s;
            while let Some(i) = rest.find(&marker) {
                let after = &rest[i + marker.len()..];
                let Some(sa) = after.find("<string>") else { break };
                let vs = &after[sa + "<string>".len()..];
                let Some(se) = vs.find("</string>") else { break };
                out.insert(vs[..se].to_string());
                rest = &vs[se..];
            }
            out
        };
        let doc_section = between(&script, "<key>CFBundleDocumentTypes</key>", "<key>UTImportedTypeDeclarations</key>");
        let import_section = between(&script, "<key>UTImportedTypeDeclarations</key>", "</plist>");
        let plist_doctypes = dotted_strings(&doc_section);
        let table: BTreeSet<String> =
            MAC_FAMILY_UTIS.iter().flat_map(|u| u.iter()).map(|s| s.to_string()).collect();
        // THE bidirectional pin: doc-type UTIs == the family table, both directions.
        assert_eq!(
            plist_doctypes, table,
            "CFBundleDocumentTypes UTIs must EXACTLY equal flattened MAC_FAMILY_UTIS (drift on either side fails)"
        );
        // Every imported-type identifier must itself be a declared family UTI (no dead imports), and
        // the three known imports are present.
        let import_ids = key_values(&import_section, "UTTypeIdentifier");
        for id in &import_ids {
            assert!(table.contains(id), "imported UTI {id} is not a declared association-family UTI");
        }
        for want in ["public.jpeg-xl", "com.hwu0101.falcon.apng", "com.hwu0101.falcon.x3f"] {
            assert!(import_ids.contains(want), "imported-type identifier {want} missing");
        }
        // The three import-declared extensions (no reliable system UTI at LSMinimumSystemVersion).
        for ext in ["jxl", "apng", "x3f"] {
            assert!(
                script.contains(&format!("<string>{ext}</string>")),
                "imported-type extension {ext} missing from UTImportedTypeDeclarations"
            );
        }
        assert!(
            script.contains("<string>Alternate</string>") && script.contains("<string>Viewer</string>"),
            "doc types must stay LSHandlerRank Alternate / role Viewer (declare, never claim)"
        );
        assert!(
            script.contains(&format!("<string>{FALCON_BUNDLE_ID}</string>")),
            "FALCON_BUNDLE_ID must equal the bundle's CFBundleIdentifier"
        );
        // avif/tga stay non-associable on macOS too — no doc-type may name them.
        for banned in ["avif", "tga"] {
            assert!(
                !script.contains(&format!("<string>{banned}</string>")),
                "unsupported `{banned}` must not appear in the plist"
            );
        }
    }

    /// v0.9.16 (Round B assoc, Mac): the Reset-target ladder — captured incumbent if it still
    /// exists, else Preview if it claims the type, else None (button disables). Falcon itself is
    /// never a target. Pure, so the Mac semantics are pinned on the Windows dev box. v0.9.17 (FIX 2):
    /// this ladder now runs PER UTI — each call takes ONE UTI's captured incumbent + that UTI's own
    /// claimant list, so two UTIs of the same family resolve independently (case 6).
    #[test]
    fn assoc_reset_target_ladder() {
        use crate::support::{assoc_reset_target, decode_prev_map, FALCON_BUNDLE_ID, PREVIEW_BUNDLE_ID};
        let handlers = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // 1) captured incumbent still installed → it wins (over Preview being present too).
        assert_eq!(
            assoc_reset_target(
                Some("com.adobe.bridge"),
                &handlers(&["com.adobe.bridge", PREVIEW_BUNDLE_ID])
            ),
            Some("com.adobe.bridge".to_string())
        );
        // 2) captured incumbent GONE (uninstalled) → Preview, if it claims the type.
        assert_eq!(
            assoc_reset_target(Some("com.gone.app"), &handlers(&[PREVIEW_BUNDLE_ID, "com.x.y"])),
            Some(PREVIEW_BUNDLE_ID.to_string())
        );
        // 3) nothing captured → Preview when present…
        assert_eq!(
            assoc_reset_target(None, &handlers(&[PREVIEW_BUNDLE_ID])),
            Some(PREVIEW_BUNDLE_ID.to_string())
        );
        // …and None when Preview doesn't claim the type (e.g. an exotic RAW) → button disables.
        assert_eq!(assoc_reset_target(None, &handlers(&["com.x.y"])), None);
        assert_eq!(assoc_reset_target(None, &[]), None);
        // 4) Falcon can never be the reset target, even if (wrongly) captured.
        assert_eq!(
            assoc_reset_target(Some(FALCON_BUNDLE_ID), &handlers(&[FALCON_BUNDLE_ID])),
            None
        );
        // 5) bundle-id matching is case-insensitive (LS semantics).
        assert_eq!(
            assoc_reset_target(Some("COM.APPLE.preview"), &handlers(&[PREVIEW_BUNDLE_ID])),
            Some("COM.APPLE.preview".to_string())
        );
        // 6) PER-UTI independence (FIX 2): one RAW family, two vendors captured on two UTIs; each
        // resolves to its OWN incumbent from its OWN claimant list (the pre-fix single-target smear
        // is impossible now). The map is exactly what decode_prev_map yields from the persisted key.
        let map = decode_prev_map(
            Some("com.canon.cr3-raw-image=com.canon.dpp|com.nikon.raw-image=com.nikon.nx"),
            "com.canon.cr3-raw-image",
        );
        assert_eq!(
            assoc_reset_target(
                map.get("com.canon.cr3-raw-image").map(String::as_str),
                &handlers(&["com.canon.dpp", PREVIEW_BUNDLE_ID])
            ),
            Some("com.canon.dpp".to_string()),
            "cr3 restores to Canon DPP"
        );
        assert_eq!(
            assoc_reset_target(
                map.get("com.nikon.raw-image").map(String::as_str),
                &handlers(&["com.nikon.nx", PREVIEW_BUNDLE_ID])
            ),
            Some("com.nikon.nx".to_string()),
            "nef restores to Nikon NX — independently of cr3"
        );
        // A family UTI never captured falls straight to the Preview/None ladder.
        assert_eq!(
            assoc_reset_target(map.get("com.sony.arw-raw-image").map(String::as_str), &handlers(&[PREVIEW_BUNDLE_ID])),
            Some(PREVIEW_BUNDLE_ID.to_string()),
            "an uncaptured UTI falls through to Preview"
        );
    }

    /// Falsifier (1.1.0-rc.1, issue #11 batch M2): reset a type whose current default is another app
    /// (Photoshop → Preview), or a type with no recorded default, or match Falcon's id by case.
    #[test]
    fn assoc_reset_skips_utis_falcon_does_not_own() {
        use crate::support::{assoc_reset_plan, FALCON_BUNDLE_ID, PREVIEW_BUNDLE_ID};
        let handlers = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ps = "com.adobe.Photoshop";
        assert_eq!(assoc_reset_plan(Some(ps), None, &handlers(&[PREVIEW_BUNDLE_ID, ps])), None, "the user's choice stands");
        assert_eq!(assoc_reset_plan(None, Some(ps), &handlers(&[ps, PREVIEW_BUNDLE_ID])), None, "no default recorded");
        assert_eq!(assoc_reset_plan(Some(FALCON_BUNDLE_ID), Some(ps), &handlers(&[ps, PREVIEW_BUNDLE_ID])), Some(ps.to_string()));
        assert_eq!(assoc_reset_plan(Some(&FALCON_BUNDLE_ID.to_uppercase()), Some(ps), &handlers(&[ps, PREVIEW_BUNDLE_ID])),
            Some(ps.to_string()), "LaunchServices ids match case-insensitively");
        assert_eq!(assoc_reset_plan(Some(FALCON_BUNDLE_ID), None, &handlers(&[PREVIEW_BUNDLE_ID])), Some(PREVIEW_BUNDLE_ID.to_string()));
    }

    /// Falsifier (1.1.0-rc.1, issue #11 batch M3): keep the captured incumbent after a successful
    /// Reset (a later Reset restores an app the user has since replaced), drop it after a failed one,
    /// or call the setter for a type Falcon doesn't own.
    #[test]
    fn assoc_reset_consumes_capture() {
        use crate::support::{assoc_reset_step, prev_capture_into, FALCON_BUNDLE_ID};
        use std::cell::Cell;
        let handlers = vec!["com.adobe.Photoshop".to_string(), "com.apple.Preview".to_string()];
        let fresh = || BTreeMap::from([("public.jpeg".to_string(), "com.adobe.Photoshop".to_string())]);
        let mut map = fresh();
        assert_eq!(assoc_reset_step(&mut map, "public.jpeg", Some(FALCON_BUNDLE_ID), &handlers, |_| 0),
            Some(("com.adobe.Photoshop".into(), 0)));
        assert!(map.is_empty(), "a successful Reset consumes the capture");
        assert!(prev_capture_into(&mut map, "public.jpeg", "com.pixelmatorteam.pixelmator.x"), "the next Make default captures afresh");
        let mut map = fresh();
        assert_eq!(assoc_reset_step(&mut map, "public.jpeg", Some(FALCON_BUNDLE_ID), &handlers, |_| -1),
            Some(("com.adobe.Photoshop".into(), -1)));
        assert_eq!(map, fresh(), "a failed Reset keeps it");
        let mut map = fresh();
        let calls = Cell::new(0);
        assert_eq!(assoc_reset_step(&mut map, "public.jpeg", Some("com.adobe.Photoshop"), &handlers, |_| { calls.set(calls.get() + 1); 0 }), None);
        assert_eq!(calls.get(), 0, "never set a type Falcon doesn't own");
        assert_eq!(map, fresh());
    }

    /// Falsifier (1.1.0-rc.1, issue #11 batch M4): a test build arms or opens the first-launch popup.
    #[test]
    fn assoc_popup_allowed_table() {
        use crate::support::assoc_popup_allowed;
        assert_eq!(assoc_popup_allowed(true, false, true), (true, false));
        assert_eq!(assoc_popup_allowed(false, true, true), (false, true));
        assert_eq!(assoc_popup_allowed(false, false, true), (false, false));
        assert_eq!(assoc_popup_allowed(true, false, false), (false, false), "a test build never arms");
        assert_eq!(assoc_popup_allowed(false, true, false), (false, false), "a test build never opens");
    }

    /// v0.9.16 (Round B assoc, Mac): the first-launch popup's choice sets — 1 = the photographer
    /// core (JPEG + HEIC + RAW, by LABEL, so a family reorder can't silently change the set),
    /// 2 = every family, anything else = none (declare-only).
    #[test]
    fn assoc_prompt_families_map() {
        use crate::support::{assoc_prompt_families, ASSOC_FAMILIES};
        let labels = |c: i32| {
            assoc_prompt_families(c)
                .iter()
                .map(|&i| ASSOC_FAMILIES[i].0.split(' ').next().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(1), ["JPEG", "HEIC", "RAW"], "choice 1 = RAW + JPG/HEIC");
        assert_eq!(assoc_prompt_families(2).len(), ASSOC_FAMILIES.len(), "choice 2 = all");
        assert_eq!(
            assoc_prompt_families(2),
            (0..ASSOC_FAMILIES.len()).collect::<Vec<_>>().as_slice(),
            "choice 2 covers every family exactly once, in order"
        );
        assert!(assoc_prompt_families(0).is_empty(), "choice 0 = none");
        assert!(assoc_prompt_families(-3).is_empty(), "junk choices = none");
    }

    /// v0.9.17 (B-audit FIX 2): the PER-UTI captured-incumbent map. `prev_capture_into` is
    /// FIRST-capture-wins per UTI and never stores Falcon; `encode_prev_map`/`decode_prev_map`
    /// round-trip the "uti=id|uti=id" form; and a pre-v0.9.17 bare-id value migrates onto the
    /// representative (legacy) UTI while the other UTIs stay uncaptured (fall through the ladder).
    /// Pure — the Mac semantics are pinned on the Windows dev box.
    #[test]
    fn assoc_prev_capture_first_wins() {
        use crate::support::{decode_prev_map, encode_prev_map, prev_capture_into, FALCON_BUNDLE_ID};
        use std::collections::BTreeMap;
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        // FIRST capture wins PER UTI; a second capture for the SAME uti is refused.
        assert!(prev_capture_into(&mut map, "com.canon.cr3-raw-image", "com.canon.dpp"), "empty uti stores");
        assert!(!prev_capture_into(&mut map, "com.canon.cr3-raw-image", "com.other.app"), "occupied uti must NOT overwrite");
        // a DIFFERENT uti in the same family captures independently (the multi-vendor RAW case).
        assert!(prev_capture_into(&mut map, "com.nikon.raw-image", "com.nikon.nx"), "second uti stores independently");
        // Falcon's own id is never captured (case-insensitive), even for an empty uti.
        assert!(!prev_capture_into(&mut map, "public.jpeg", FALCON_BUNDLE_ID), "Falcon must never be captured");
        assert!(!prev_capture_into(&mut map, "public.jpeg", &FALCON_BUNDLE_ID.to_uppercase()), "Falcon capture is case-insensitive");
        assert_eq!(map.len(), 2, "only the two real incumbents are stored");
        // encode → decode round-trips (BTreeMap order = deterministic "uti=id|uti=id").
        let enc = encode_prev_map(&map).expect("non-empty map encodes to Some");
        assert_eq!(enc, "com.canon.cr3-raw-image=com.canon.dpp|com.nikon.raw-image=com.nikon.nx");
        assert_eq!(decode_prev_map(Some(&enc), "com.canon.cr3-raw-image"), map, "encode∘decode is identity");
        // empty map encodes to None (skip-when-absent); None/empty decode to an empty map.
        assert_eq!(encode_prev_map(&BTreeMap::new()), None);
        assert!(decode_prev_map(None, "public.jpeg").is_empty());
        assert!(decode_prev_map(Some("  "), "public.jpeg").is_empty());
        // MIGRATION: a legacy bare id (no '=') maps onto the representative UTI; others stay uncaptured.
        let migrated = decode_prev_map(Some("com.adobe.bridge"), "com.canon.cr3-raw-image");
        assert_eq!(migrated.get("com.canon.cr3-raw-image").map(String::as_str), Some("com.adobe.bridge"));
        assert_eq!(migrated.len(), 1, "legacy value binds ONLY the representative UTI; the rest fall through the ladder");
        // malformed tokens (empty key/value, stray '|') are skipped defensively.
        let robust = decode_prev_map(Some("=x|public.png=|public.tiff=com.a.b|"), "public.jpeg");
        assert_eq!(robust.len(), 1);
        assert_eq!(robust.get("public.tiff").map(String::as_str), Some("com.a.b"));
    }

    /// v0.9.16 (Round B assoc, Mac): settings round-trip — the popup latch + the nine captured
    /// incumbents serialise ONLY when set (skip-when-false/absent: a pre-v0.9.16 settings.json —
    /// and every Windows install — stays byte-identical), and set values survive the round-trip.
    /// v0.9.17 (FIX 2): the captured value is now the ENCODED per-UTI map "uti=id|uti=id"; the key is
    /// still one Option<String> per family, so the schema and skip-when-absent are unchanged.
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn assoc_settings_keys_skip_when_absent() {
        let s = Settings::default();
        let j = serde_json::to_string(&s).expect("serialise");
        assert!(!j.contains("assoc_prompt_shown"), "unshown popup must write no key");
        assert!(!j.contains("assoc_prev_default"), "uncaptured incumbents must write no keys");
        let mut s = Settings::default();
        s.assoc_prompt_shown = true;
        // A per-UTI encoded map (the new v0.9.17 form) round-trips through the same Option<String> key.
        s.assoc_prev_default_raw =
            Some("com.canon.cr3-raw-image=com.canon.dpp|com.nikon.raw-image=com.nikon.nx".into());
        let j = serde_json::to_string(&s).expect("serialise");
        assert!(j.contains("assoc_prompt_shown") && j.contains("assoc_prev_default_raw"));
        let back: Settings = serde_json::from_str(&j).expect("deserialise");
        assert!(back.assoc_prompt_shown);
        assert_eq!(
            back.assoc_prev_defaults()[8].as_deref(),
            Some("com.canon.cr3-raw-image=com.canon.dpp|com.nikon.raw-image=com.nikon.nx")
        );
        // A pre-v0.9.17 file with a BARE id in the key still loads (migration happens at decode time).
        let legacy: Settings =
            serde_json::from_str(r#"{"assoc_prev_default_raw":"com.apple.Preview"}"#).expect("legacy loads");
        assert_eq!(legacy.assoc_prev_defaults()[8].as_deref(), Some("com.apple.Preview"));
        // an OLD file (no keys) → defaults: popup not shown, nothing captured.
        let old: Settings = serde_json::from_str("{}").expect("empty object deserialises");
        assert!(!old.assoc_prompt_shown);
        assert_eq!(old.assoc_prev_defaults(), <[Option<String>; 9]>::default());
    }

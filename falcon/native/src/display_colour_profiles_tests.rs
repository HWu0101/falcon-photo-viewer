//! Tests of `display_colour_profiles.rs`, mounted from it as `tests`: the per-display colour entries.
use super::*;

#[cfg(test)]
mod per_display_color_tests {
    use super::*;

    fn facts(
        stable: Option<&str>,
        friendly: Option<&str>,
        size: Option<(u32, u32)>,
        origin: Option<(i32, i32)>,
    ) -> DisplayFacts {
        DisplayFacts {
            stable: stable.map(str::to_string),
            friendly: friendly.map(str::to_string),
            size,
            origin,
        }
    }

    /// THE identity rule (design spec §2), table-driven and pure.
    ///
    /// FALSIFIERS (L28): prefer the weak hash over a present device path and row 1's `weak` assert
    /// fails (and, worse, every entry would re-key on a desktop rearrangement); accept a
    /// whitespace/empty `stable` as a key and row 3 fails on the weak-prefix assert; drop the
    /// friendly-name fallback and row 4's title assert fails; return `Some` for a factless display
    /// and row 5 fails — which is the one that matters, because an invented key persists a
    /// configuration under an identity nothing can ever match again.
    #[test]
    fn display_identity_prefers_the_stable_key_then_a_flagged_weak_hash() {
        // 1) the ordinary Windows shape: a device path wins outright, and is NOT weak.
        let dell = derive_display_ident(&facts(
            Some(r"\\?\DISPLAY#DELA1D5#5&1234#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"),
            Some("DELL S2725QS"),
            Some((3840, 2160)),
            Some((0, 0)),
        ))
        .expect("a device path is always identifiable");
        assert_eq!(dell.name, "DELL S2725QS", "the friendly name is the section title");
        assert!(!dell.weak, "a platform device path is the strong key");
        assert!(dell.key.contains("DELA1D5"), "…and it IS the key: {}", dell.key);
        // The key must NOT move when the desktop is rearranged or the mode changes — the whole
        // reason `\\.\DISPLAYn` and the origin were rejected as keys.
        let moved = derive_display_ident(&facts(
            Some(r"\\?\DISPLAY#DELA1D5#5&1234#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"),
            Some("DELL S2725QS"),
            Some((2560, 1440)),
            Some((-1920, 120)),
        ))
        .unwrap();
        assert_eq!(dell.key, moved.key, "a re-arranged, re-moded panel is the SAME display");

        // 2) macOS shape. v0.8.108 (audit): this row used to document a bare
        //    `CGDisplayCreateUUIDFromDisplayID` string — a key the merged mac arm never produces.
        //    The shipped `macos-prototype` arm composes `cg:{vendor:08x}-{model:08x}-{serial:08x}`
        //    (plus `-b` for the built-in panel), so THAT is what the shared rule is pinned against.
        let mac = derive_display_ident(&facts(
            Some("cg:0000610e-0000a02d-00000000-b"),
            Some("Built-in Retina Display"),
            Some((3024, 1964)),
            Some((0, 0)),
        ))
        .unwrap();
        assert_eq!(mac.key, "cg:0000610e-0000a02d-00000000-b");
        assert!(!mac.weak);

        // 3) no stable id → the weak (resolution, position) hash, FLAGGED, and distinct per display.
        let a = derive_display_ident(&facts(None, Some("Generic PnP Monitor"), Some((1920, 1080)), Some((0, 0)))).unwrap();
        let b = derive_display_ident(&facts(None, Some("Generic PnP Monitor"), Some((1920, 1080)), Some((1920, 0)))).unwrap();
        let c = derive_display_ident(&facts(None, Some("Generic PnP Monitor"), Some((2560, 1440)), Some((0, 0)))).unwrap();
        assert!(a.weak && b.weak && c.weak, "a geometry key is never presented as strong");
        assert!(a.key.starts_with("weak:"), "…and says so in the key itself: {}", a.key);
        assert_ne!(a.key, b.key, "two panels side by side must not share a key");
        assert_ne!(a.key, c.key, "…nor two resolutions at the same origin");
        assert_eq!(a.key, weak_display_key((1920, 1080), (0, 0)), "the hash is reproducible");
        // Blank/whitespace stable ids are NOT keys.
        let blank = derive_display_ident(&facts(Some("   "), None, Some((1920, 1080)), Some((0, 0)))).unwrap();
        assert!(blank.weak, "a blank device path is an absent one");

        // 4) no friendly name → an honest generated title, never an empty header.
        let unnamed = derive_display_ident(&facts(Some("KEY"), Some("  "), Some((2560, 1440)), Some((0, 0)))).unwrap();
        assert_eq!(unnamed.name, "Display 2560×1440");
        let sizeless = derive_display_ident(&facts(Some("KEY"), None, None, None)).unwrap();
        assert_eq!(sizeless.name, "Display");

        // 5) nothing to go on at all ⇒ NO identity. Never a synthesized key.
        assert!(derive_display_ident(&facts(None, Some("Monitor"), None, None)).is_none());
        assert!(derive_display_ident(&facts(None, None, Some((0, 0)), Some((0, 0)))).is_none());
        assert!(derive_display_ident(&facts(None, None, Some((1920, 1080)), None)).is_none());
    }

    /// The persisted map's rules: what counts as configured, what a lookup answers, and the
    /// "unconfigured display runs sRGB" default (design sub-decision c).
    ///
    /// FALSIFIERS (L28): make `is_default` also test `name` and the rename row fails (a friendly-name
    /// refresh would start persisting entries for untouched displays); make `resolve_active_entry`
    /// return the first entry / the legacy scalars on a miss and the unconfigured rows fail — that
    /// bug is "a new monitor inherits the calibrated Dell's profile", silently.
    #[test]
    fn unconfigured_displays_resolve_to_srgb_and_are_never_persisted() {
        let mut map: BTreeMap<String, DisplayColor> = BTreeMap::new();
        map.insert(
            "DELL".into(),
            DisplayColor {
                gamut: 4,
                icc_path: "D:/profiles/Dell.icc".into(),
                name: "DELL S2725QS".into(),
                weak: false,
                auto_srgb: false,
                icc_description: String::new(),
                unit_id: None,
            },
        );
        map.insert(
            "P3".into(),
            DisplayColor { gamut: 1, icc_path: String::new(), name: "LG".into(), weak: false, auto_srgb: false, icc_description: String::new(), unit_id: None },
        );

        assert_eq!(resolve_active_entry(&map, Some("DELL")).gamut, 4);
        assert_eq!(resolve_active_entry(&map, Some("DELL")).icc_path, "D:/profiles/Dell.icc");
        assert_eq!(resolve_active_entry(&map, Some("P3")).gamut, 1);
        // An unknown key, and NO key at all, both mean sRGB-with-no-profile.
        assert_eq!(resolve_active_entry(&map, Some("PROJECTOR")), DisplayColor::default());
        assert_eq!(resolve_active_entry(&map, None), DisplayColor::default());
        assert_eq!(resolve_active_entry(&map, Some("PROJECTOR")).gamut, 0);

        // "Only non-default entries persist": sRGB + no path is the removable state…
        assert!(DisplayColor::default().is_default());
        assert!(DisplayColor { name: "DELL S2725QS".into(), ..Default::default() }.is_default(),
            "a remembered NAME is not a configuration — else every display ever seen would persist");
        // …and any real choice is not.
        assert!(!map["DELL"].is_default());
        assert!(!map["P3"].is_default());
        assert!(!DisplayColor { icc_path: "x.icc".into(), ..Default::default() }.is_default(),
            "a remembered profile survives a session on a named gamut (the v0.6.0 review rule)");
    }

    /// THE MIGRATION (design sub-decision d), both orders, through the production decision fn.
    ///
    /// v0.8.108 (audit A1 — the RED): row 2's second half USED TO ASSERT THE BUG. It required
    /// `migrate_legacy_scalars` to fire for a display the map had never seen ("the second monitor's
    /// first boot"), which is exactly how a laptop panel ended up permanently judged through the
    /// Dell's calibrated profile after one undocked launch. It is inverted here, and the persisted
    /// one-shot marker gets its own row.
    ///
    /// FALSIFIERS (L28): let the migration run when the map already holds ANY entry and row 2 fails
    /// — that bug hands the last-active display's gamut + ICC to the next never-seen screen, on
    /// disk, on every launch; migrate the plain sRGB default and row 3 fails (a fresh install would
    /// grow an entry per display it ever touched); read the LIVE gamut instead of
    /// `persisted_output_gamut` and row 4 fails, which is the boot-failure case: the entry would be
    /// created as sRGB while the file says Custom; make `display_migration_due` ignore the marker
    /// (map-emptiness only) and row 5 fails — a user who Removes every display would re-migrate.
    #[test]
    fn the_legacy_scalars_migrate_once_and_never_overwrite_the_map() {
        let ident = DisplayIdent {
            key: "DELL".into(),
            name: "DELL S2725QS".into(),
            weak: false,
        };
        // 1) scalars-only (the upgrade boot): the entry materialises, named + flagged from the ident.
        let empty: BTreeMap<String, DisplayColor> = BTreeMap::new();
        let made = migrate_legacy_scalars(&empty, &ident, 4, "D:/profiles/Dell.icc", None)
            .expect("a configured legacy install must migrate");
        assert_eq!(made.gamut, 4);
        assert_eq!(migrate_legacy_scalars(&empty, &ident, 6, "", None).unwrap().gamut, 6);
        assert_eq!(made.icc_path, "D:/profiles/Dell.icc");
        assert_eq!(made.name, "DELL S2725QS", "the section title comes from the ident");
        assert!(!made.weak);

        // 2) map-present (every boot after): the MAP wins, always.
        let mut with_map: BTreeMap<String, DisplayColor> = BTreeMap::new();
        with_map.insert(
            "DELL".into(),
            DisplayColor {
                gamut: 2, icc_path: String::new(), name: "DELL S2725QS".into(),
                weak: false, auto_srgb: false, icc_description: String::new(), unit_id: None,
            },
        );
        assert_eq!(
            migrate_legacy_scalars(&with_map, &ident, 4, "D:/profiles/Dell.icc", None),
            None,
            "a map entry is authoritative — re-migrating would overwrite a real per-display choice"
        );
        // …and ESPECIALLY when the map's entry is for a DIFFERENT display. This is the A1 RED: the
        // scalars mirror whichever screen was active at the last quit, so migrating them onto the
        // first never-seen display of THIS launch writes the Dell's calibrated profile onto the
        // laptop panel — permanently, on disk — while the identical move made mid-session correctly
        // resolves to sRGB.
        let other = DisplayIdent { key: "LG".into(), name: "LG UltraFine".into(), weak: true };
        assert_eq!(
            migrate_legacy_scalars(&with_map, &other, 1, "", None),
            None,
            "an adopted map is never re-migrated onto a display it does not know"
        );

        // 3) an untouched install migrates NOTHING.
        assert_eq!(migrate_legacy_scalars(&empty, &ident, 0, "", None), None);

        // 4) the boot-failure shape: the FILE says Custom (the hold), the session renders sRGB. The
        //    migration must read the persisted number, or it creates the entry as sRGB and the
        //    photographer's calibrated profile is quietly demoted on the very boot that adopts him.
        assert_eq!(persisted_output_gamut(4, 0), 4, "the hold is what the file records");
        assert_eq!(persisted_output_gamut(-1, 3), 3, "no hold ⇒ the live index");
        assert_eq!(persisted_output_gamut(9, 3), 3, "an out-of-range hold is not a hold");
        let held = migrate_legacy_scalars(&empty, &ident, persisted_output_gamut(4, 0), "D:/p.icc", None)
            .unwrap();
        assert_eq!(held.gamut, 4, "the migrated entry keeps the Custom SELECTION, not the fallback");

        // 5) THE ONE-SHOT GATE (v0.8.108, audit A1) — the whole regression, as the two boots the
        //    app actually performs. `display_migration_due` is the marker half; the map test is its
        //    second belt.
        assert!(display_migration_due(false, &empty), "a pre-v0.8.107 file: no marker, no map");
        assert!(!display_migration_due(true, &empty),
            "…and once the marker is written, an EMPTY map must not re-arm it — a user who pressed \
             Remove on every display would otherwise be handed the last screen's profile at launch");
        assert!(!display_migration_due(false, &with_map), "an adopted map is already the answer");
        assert!(!display_migration_due(true, &with_map));
    }

    /// THE A1 REGRESSION, as the two-boot sequence the app really runs — pure, so it holds on any
    /// host without simulating a monitor. Boot 1 is the upgrade (scalars, no map, no marker); boot 2
    /// is the same install relaunched with the window on a DIFFERENT, unconfigured display.
    ///
    /// FALSIFIERS (L28): restore the `map.contains_key(&ident.key)` gate (or drop the marker from
    /// `display_migration_due`) and boot 2's `is_none` + `LAPTOP`-absent asserts fail together —
    /// which IS the shipped v0.8.107 defect: the laptop panel silently acquires the Dell's gamut and
    /// its ICC path, persisted, and is judged through a profile for another monitor from then on.
    #[test]
    fn a_second_launch_on_an_unconfigured_display_never_re_migrates() {
        let dell = DisplayIdent { key: "DELL".into(), name: "DELL S2725QS".into(), weak: false };
        let laptop = DisplayIdent { key: "LAPTOP".into(), name: "Built-in".into(), weak: false };

        // BOOT 1 — the upgrade. Marker false, map empty, scalars = a calibrated Dell profile.
        let mut map: BTreeMap<String, DisplayColor> = BTreeMap::new();
        let mut migrated = false;
        assert!(display_migration_due(migrated, &map));
        if let Some(e) = migrate_legacy_scalars(&map, &dell, 4, "D:/profiles/Dell.icc", None) {
            map.insert(dell.key.clone(), e);
        }
        migrated = true; // written at the first post-show resolve, regardless of outcome
        assert_eq!(map[&dell.key].gamut, 4, "the calibrated setup is adopted, once");
        assert_eq!(map.len(), 1);

        // BOOT 2 — undocked, launched on the laptop panel. The scalars still mirror the Dell.
        assert!(!display_migration_due(migrated, &map), "the marker is the one-shot");
        assert_eq!(
            migrate_legacy_scalars(&map, &laptop, 4, "D:/profiles/Dell.icc", None),
            None,
            "…and the map belt agrees: nothing is written for a display nobody configured"
        );
        assert!(!map.contains_key(&laptop.key), "no entry is minted for the laptop panel");
        assert_eq!(
            resolve_active_entry(&map, Some(&laptop.key)),
            DisplayColor::default(),
            "an unconfigured display runs plain sRGB — the same answer a mid-session drag gives"
        );
        assert!(migrated, "the marker survives the launch that changed nothing");
        // The Dell keeps everything, so re-docking is lossless.
        assert_eq!(map[&dell.key].icc_path, "D:/profiles/Dell.icc");
    }

    /// v0.8.108 (audit A3/A5 — the Mac RED): two identical panels must not share one key, and the
    /// second one must never be dropped from the enumeration.
    ///
    /// FALSIFIERS (L28): make `disambiguate_display_keys` a no-op and row 1's `assert_ne` fails —
    /// that is the shipped collision, where one entry serves two monitors and `live_displays`
    /// `continue`s past the second; disambiguate keys that DON'T collide and row 2 fails (every
    /// entry in the tree would re-key the moment a monitor was moved in the arrangement); forget the
    /// `weak` flag and row 1's honesty assert fails.
    ///
    /// v0.8.109 FALSIFIERS (V15 — the RED / the owner's TWINS ruling): drop the `twin:` PREFIX and
    /// row 1's session-only assert fails, which is the whole defect — the bare `@x,y` form is a
    /// PERSISTABLE key made of an ARRANGEMENT, so dragging one identical panel past the other
    /// exchanges their origins exactly, exchanges their keys exactly, and each monitor silently
    /// installs and then re-saves the other one's calibration (adoption cannot rescue it either:
    /// both keys are already in the map, so both are skipped as "already has its own entry").
    #[test]
    fn identical_panels_get_distinct_keys_instead_of_one_being_dropped() {
        let f = |x: i32| DisplayFacts {
            stable: Some("cg:0000610e-0000a02d-00000000".into()),
            friendly: Some("DELL U2723QE".into()),
            size: Some((3840, 2160)),
            origin: Some((x, 0)),
        };
        // 1) two units of the same model, EDID serial 0 on both → one derived key, disambiguated.
        let facts = [f(0), f(3840)];
        let mut idents: Vec<DisplayIdent> =
            facts.iter().map(|x| derive_display_ident(x).unwrap()).collect();
        assert_eq!(idents[0].key, idents[1].key, "precondition: the triple really does collide");
        disambiguate_display_keys(&mut idents, &facts);
        assert_ne!(idents[0].key, idents[1].key, "two panels, two keys — neither is dropped");
        assert_eq!(idents[0].key, "twin:cg:0000610e-0000a02d-00000000@0,0", "{}", idents[0].key);
        assert_eq!(idents[1].key, "twin:cg:0000610e-0000a02d-00000000@3840,0");
        assert!(
            idents[0].weak && idents[1].weak,
            "a key that embeds the arrangement is not a stable identity, and must say so"
        );
        // v0.8.109 (the TWINS ruling): …and "not stable" now has TEETH. A positional key for two
        // interchangeable panels must never reach disk, or a rearrangement swaps two monitors'
        // saved calibrations — so it is SESSION-ONLY, and it is invisible to adoption in both
        // directions (no hardware half at all, hence no unit half).
        assert!(is_session_only_key(&idents[0].key) && is_session_only_key(&idents[1].key));
        assert!(display_hardware_id(&idents[0].key).is_none(), "a twin key names no hardware");
        assert!(display_unit_id(&idents[0].key).is_none(), "…and no unit either");
        assert!(!is_session_only_key("cg:0000610e-0000a02d-0000dead"), "an ordinary key persists");

        // 2) ordinary distinct displays are left EXACTLY alone.
        let dell = DisplayFacts {
            stable: Some(r"\\?\DISPLAY#DELA1D5#5&1&UID4353#{guid}".into()),
            friendly: Some("DELL S2725QS".into()),
            size: Some((3840, 2160)),
            origin: Some((0, 0)),
        };
        let lg = DisplayFacts {
            stable: Some(r"\\?\DISPLAY#GSM5B09#5&1&UID4354#{guid}".into()),
            friendly: Some("LG UltraFine".into()),
            size: Some((3840, 2160)),
            origin: Some((3840, 0)),
        };
        let pair = [dell.clone(), lg.clone()];
        let mut ok: Vec<DisplayIdent> =
            pair.iter().map(|x| derive_display_ident(x).unwrap()).collect();
        let before = ok.clone();
        disambiguate_display_keys(&mut ok, &pair);
        assert_eq!(ok, before, "no collision ⇒ no re-keying, ever");

        // 3) a colliding pair with NO geometry cannot be told apart — flagged weak, not invented.
        let blind = DisplayFacts { stable: Some("cg:1-1-0".into()), friendly: None, size: None, origin: None };
        let mut two = vec![
            derive_display_ident(&blind).unwrap(),
            derive_display_ident(&blind).unwrap(),
        ];
        disambiguate_display_keys(&mut two, &[blind.clone(), blind]);
        assert_eq!(two[0].key, two[1].key, "nothing available distinguishes them");
        assert!(two[0].weak, "…so the key must not claim to be strong");
    }

    /// v0.8.108 (audit A6 / owner ruling): one row per SOURCE, named for the whole clone set.
    ///
    /// FALSIFIER (L28): return the first name only and the mirrored row fails — the second monitor
    /// would vanish from Settings entirely, which is the cost of collapsing the group.
    #[test]
    fn a_clone_group_is_one_row_that_names_every_panel() {
        assert_eq!(clone_group_name(&["DELL S2725QS".into()]), "DELL S2725QS");
        assert_eq!(
            clone_group_name(&["DELL S2725QS".into(), "BenQ PD2700U".into()]),
            "DELL S2725QS + BenQ PD2700U (mirrored)"
        );
        assert_eq!(
            clone_group_name(&["DELL S2725QS".into(), "  ".into(), "DELL S2725QS".into()]),
            "DELL S2725QS",
            "a repeated name is one screen's worth of words, and blanks are not names"
        );
        assert_eq!(clone_group_name(&[]), "", "…and no name at all falls through to the size title");
    }

    /// v0.8.108 (owner ruling 18): the PORT-SWAP adoption decision.
    ///
    /// A photographer's external display comes back on a different connector, so its
    /// `monitorDevicePath` — which embeds the connector's device-instance UID — is a brand-new key.
    /// Its calibrated entry must follow the hardware, but ONLY when the answer is unambiguous.
    ///
    /// FALSIFIERS (L28): adopt on a hardware match with TWO candidates and row 3 fails — that bug
    /// carries one monitor's calibration onto its identical twin; treat a CONNECTED entry as an
    /// orphan and row 4 fails (a plugged-in display's configuration would be stolen by its sibling);
    /// adopt on a `weak:` geometry key and row 5 fails, since that key has no hardware half at all;
    /// compare whole keys instead of the EDID half and row 2 fails — which is just the shipped
    /// stale-orphan behaviour with extra steps.
    ///
    /// v0.8.109 (V1 — the RED / the owner's TWINS ruling). v0.8.108's whole safety argument was the
    /// exactly-one-orphan guard, and that guard counts orphan ENTRIES, not physical panels — so the
    /// reachable, undefended case was the SYMMETRIC one: two identical monitors, only ONE configured.
    /// The unconfigured twin matched the model id, found exactly one orphan, and adopted the other
    /// panel's gamut + ICC; and because the re-key is a MOVE, the calibrated monitor's own entry was
    /// destroyed doing it. The identity is per-UNIT on both sides now, and a MODEL-ONLY id never
    /// adopts and is never adopted.
    ///
    /// v0.8.109 FALSIFIERS: match on `display_hardware_id` again and row 7 fails — that IS the RED;
    /// let a model-only live key adopt a per-unit orphan (or the reverse) and row 7's refusal
    /// assertions fail; stop REPORTING refusals and row 7's `refused` assert fails, so the field log
    /// would never be able to answer "why did my second Dell not pick up its profile?"; let a `twin:`
    /// key adopt and row 8 fails.
    #[test]
    fn a_re_ported_display_adopts_its_own_entry_but_never_guesses() {
        let path = |edid: &str, uid: u32| {
            format!(r"\\?\DISPLAY#{edid}#5&1a2b3c4d&0&UID{uid}#{{e6f07b5f-guid}}")
        };
        let live1 = |key: &str, name: &str| LiveDisplay {
            ident: DisplayIdent { key: key.into(), name: name.into(), weak: false },
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: vec![key.to_string()],
        };
        // THE UNIT RESOLVER, injected. Production reads the real EDID (a registry lookup on Windows,
        // the `cg:` serial field on macOS); the RULE under test is which id may move a configuration,
        // so the table states the ids directly and the platform read stays at the edge.
        let unit = |serials: Vec<(String, &'static str)>| {
            move |k: &str| -> Option<String> {
                let m = display_hardware_id(k)?;
                serials
                    .iter()
                    .find(|(key, _)| key == k)
                    .map(|(_, sn)| format!("{m}#sn:{sn}"))
            }
        };
        let no_serial = |k: &str| -> Option<String> {
            display_hardware_id(k)?;
            None
        };

        // 1) the MODEL half is the EDID id, and the connector UID is not part of it. It is also all
        //    two units of the same monitor ever produce — which is exactly why it cannot authorise
        //    an adoption on its own (v0.8.108 labelled this pair "the same monitor on another port",
        //    when the identical assertion holds for two DIFFERENT monitors of the same model).
        assert_eq!(display_hardware_id(&path("DELA1D5", 4353)).unwrap(), "edid:DELA1D5");
        assert_eq!(
            display_hardware_id(&path("DELA1D5", 4353)),
            display_hardware_id(&path("DELA1D5", 8199)),
            "same MODEL ⇒ same id: one monitor moved to another port, or two different monitors — \
             this string cannot tell those apart, and v0.8.109 stops asking it to"
        );
        assert_ne!(display_hardware_id(&path("DELA1D5", 4353)), display_hardware_id(&path("GSM5B09", 4353)));
        assert_eq!(display_hardware_id("cg:0000610e-0000a02d-0000dead-b").unwrap(), "cg:0000610e-0000a02d");
        assert_eq!(
            display_hardware_id("cg:0000610e-0000a02d-00000000@3840,0").unwrap(),
            "cg:0000610e-0000a02d",
            "the v0.8.108 connection discriminator is not hardware either"
        );
        assert!(display_hardware_id("weak:0123456789abcdef").is_none());
        // …and the PER-UNIT half, where the platform can supply one. macOS carries it in the key.
        assert_eq!(
            display_unit_id("cg:0000610e-0000a02d-0000dead-b").unwrap(),
            "cg:0000610e-0000a02d#sn:0000dead"
        );
        assert!(
            display_unit_id("cg:0000610e-0000a02d-00000000").is_none(),
            "an all-zero CGDisplaySerialNumber is not a serial — it is the twins case itself"
        );

        // 2) EXACTLY ONE orphan, SAME PHYSICAL PANEL ⇒ adopt.
        let old = path("DELA1D5", 4353);
        let new = path("DELA1D5", 8199);
        let mut colors: BTreeMap<String, DisplayColor> = BTreeMap::new();
        colors.insert(
            old.clone(),
            DisplayColor {
                gamut: 4, icc_path: "D:/p.icc".into(), name: "DELL S2725QS".into(),
                weak: false, auto_srgb: false, icc_description: String::new(), unit_id: None,
            },
        );
        let live = vec![live1(&new, "DELL S2725QS")];
        let same_panel = unit(vec![(old.clone(), "SN-A"), (new.clone(), "SN-A")]);
        assert_eq!(
            plan_display_adoptions(&live, &colors, &same_panel).moves,
            vec![(old.clone(), new.clone())],
            "the display takes its own configuration back across a port change"
        );

        // 3) TWO same-model candidates (two identical monitors, one re-ported) ⇒ refuse. Note this
        //    row passed in v0.8.108 too — the ASYMMETRIC case was never the reachable harm.
        let mut two = colors.clone();
        two.insert(
            path("DELA1D5", 9999),
            DisplayColor {
                gamut: 2, icc_path: String::new(), name: "DELL S2725QS #2".into(),
                weak: false, auto_srgb: false, icc_description: String::new(), unit_id: None,
            },
        );
        let plan3 = plan_display_adoptions(&live, &two, unit(vec![
            (old.clone(), "SN-A"),
            (path("DELA1D5", 9999), "SN-B"),
            (new.clone(), "SN-C"),
        ]));
        assert!(plan3.moves.is_empty(), "ambiguity is never guessed");
        assert_eq!(
            plan3.refused,
            vec![(new.clone(), AdoptRefusal::DifferentUnit)],
            "…and the refusal is reported, not swallowed — with the REASON (v0.8.110): every \
             remembered panel here carries a serial and none of them is this one's"
        );

        // 4) a CONNECTED entry is not an orphan — it belongs to the display that is plugged in.
        let both = vec![live1(&new, "DELL S2725QS"), live1(&old, "DELL S2725QS")];
        assert!(plan_display_adoptions(&both, &colors, &same_panel).moves.is_empty());

        // 5) no hardware half ⇒ nothing to match on, either side.
        let weak_live = vec![live1("weak:00000000deadbeef", "Display 1920×1080")];
        assert!(plan_display_adoptions(&weak_live, &colors, &same_panel).moves.is_empty());
        let mut weak_map: BTreeMap<String, DisplayColor> = BTreeMap::new();
        weak_map.insert(
            "weak:00000000deadbeef".into(),
            DisplayColor { gamut: 1, icc_path: String::new(), name: "Old".into(), weak: true, auto_srgb: false, icc_description: String::new(), unit_id: None },
        );
        assert!(plan_display_adoptions(&live, &weak_map, &same_panel).moves.is_empty());

        // 6) a display that already HAS its own entry is never re-keyed.
        let mut owned: BTreeMap<String, DisplayColor> = colors.clone();
        owned.insert(
            new.clone(),
            DisplayColor {
                gamut: 1, icc_path: String::new(), name: "DELL S2725QS".into(),
                weak: false, auto_srgb: false, icc_description: String::new(), unit_id: None,
            },
        );
        assert!(plan_display_adoptions(&live, &owned, &same_panel).moves.is_empty());

        // 7) THE TWINS ROW — the v0.8.108 RED, and the ruling that closes it. Two identical monitors,
        //    ONE configured, the other freshly plugged in: v0.8.108 saw one same-model orphan, called
        //    that unambiguous, and MOVED the calibrated entry onto the wrong physical panel.
        //    A model-only identity refuses, in BOTH directions.
        let twin_live = vec![live1(&new, "DELL S2725QS")];
        let refused = plan_display_adoptions(&twin_live, &colors, no_serial);
        assert!(
            refused.moves.is_empty(),
            "a MODEL-ONLY id never adopts: the orphan may belong to a different physical panel, and \
             the re-key is a MOVE — it would destroy the calibrated monitor's entry to do it"
        );
        assert_eq!(
            refused.refused,
            vec![(new.clone(), AdoptRefusal::ModelOnlyLive)],
            "…and says so once, for the field log"
        );
        // …and one-sided knowledge is still not knowledge.
        let half = plan_display_adoptions(&twin_live, &colors, unit(vec![(new.clone(), "SN-A")]));
        assert!(half.moves.is_empty(), "the ORPHAN has no unit id, so it cannot be proven to match");
        assert_eq!(
            half.refused,
            vec![(new.clone(), AdoptRefusal::ModelOnlyOrphan)],
            "v0.8.110: WHICH side is model-only is the difference between two true sentences"
        );
        let half2 = plan_display_adoptions(&twin_live, &colors, unit(vec![(old.clone(), "SN-A")]));
        assert!(half2.moves.is_empty(), "…nor the other way round");
        assert_eq!(half2.refused, vec![(new.clone(), AdoptRefusal::ModelOnlyLive)]);
        // Different SERIALS, same model = two monitors. Never adopted, however unambiguous the
        // ENTRY count looks — this is the case the entry-counting guard could not see at all.
        let others = plan_display_adoptions(
            &twin_live,
            &colors,
            unit(vec![(old.clone(), "SN-A"), (new.clone(), "SN-B")]),
        );
        assert!(others.moves.is_empty(), "a different serial is a different monitor");
        assert_eq!(others.refused, vec![(new.clone(), AdoptRefusal::DifferentUnit)]);
        // v0.8.110: the fourth arm of the exactly-one-candidate test — TWO remembered entries whose
        // serial IS this panel's (the same monitor configured under two earlier ports, both PnP
        // nodes still cached). The panel is not in doubt; which of its stale settings to take back
        // is, and that is a colour choice.
        let twice = plan_display_adoptions(
            &twin_live,
            &two,
            unit(vec![
                (old.clone(), "SN-A"),
                (path("DELA1D5", 9999), "SN-A"),
                (new.clone(), "SN-A"),
            ]),
        );
        assert!(twice.moves.is_empty(), "two stale entries for one panel is still ambiguity");
        assert_eq!(twice.refused, vec![(new.clone(), AdoptRefusal::SameUnitTwice)]);
        // A refusal is only reported when there really IS a same-model orphan waiting — an unknown
        // display is not an event.
        let unknown = vec![live1(&path("GSM5B09", 1), "LG UltraFine")];
        let quiet = plan_display_adoptions(&unknown, &colors, no_serial);
        assert!(quiet.moves.is_empty() && quiet.refused.is_empty(), "{quiet:?}");

        // 8) a SESSION-ONLY (`twin:`) key is outside adoption entirely, both directions.
        let tw = format!("{TWIN_PREFIX}{}@0,0", path("DELA1D5", 4353));
        let tw_live = vec![live1(&tw, "DELL S2725QS")];
        assert!(plan_display_adoptions(&tw_live, &colors, &same_panel).moves.is_empty());
        let mut tw_map: BTreeMap<String, DisplayColor> = BTreeMap::new();
        tw_map.insert(tw.clone(), DisplayColor { gamut: 2, ..Default::default() });
        assert!(plan_display_adoptions(&live, &tw_map, &same_panel).moves.is_empty());

        // …and the toasts name the setting, the screen, and where to change it — one sentence for a
        // display that was really INSTALLED to, another for one that merely got its config back
        // (v0.8.109 / V2: Falcon holds ONE installed transform, and it belongs to the active display).
        assert_eq!(
            display_adopt_toast("DELL S2725QS", "Custom: Dell_Native_v2"),
            "Custom: Dell_Native_v2 applied to DELL S2725QS — adjust in Settings if needed."
        );
        assert_eq!(
            display_adopt_set_toast("DELL S2725QS", "Adobe RGB"),
            "DELL S2725QS is set to Adobe RGB — adjust in Settings if needed.",
            "a non-active display had nothing installed for it, and the sentence must not claim it did"
        );
        // …and the refusal LOG says which of the four things happened. v0.8.109 hardcoded "neither
        // side carries a per-unit serial" for all of them, which is FALSE for the different-serials
        // case — the one refusal that is a conclusion rather than an absence of information.
        //
        // FALSIFIER (L28): collapse these back to one sentence and the `assert_ne!` pair below fails,
        // and with it the only thing that makes "why did my second Dell not pick up its profile?"
        // answerable from a field log.
        let lines: Vec<String> = [
            AdoptRefusal::ModelOnlyLive,
            AdoptRefusal::ModelOnlyOrphan,
            AdoptRefusal::DifferentUnit,
            AdoptRefusal::SameUnitTwice,
        ]
        .iter()
        .map(|w| display_adopt_refusal_log(&new, *w))
        .collect();
        for (i, l) in lines.iter().enumerate() {
            assert!(l.contains(&new), "every line names the display: {l}");
            for (j, m) in lines.iter().enumerate() {
                if i != j {
                    assert_ne!(l, m, "each reason gets its OWN sentence");
                }
            }
        }
        assert!(
            lines[0].contains("THIS display carries no per-unit serial"),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].contains("REMEMBERED display carries no per-unit serial"),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].contains("their serials differ, so they are two different monitors"),
            "the ONE refusal that is a positive finding must not be reported as ignorance: {}",
            lines[2]
        );
        assert!(
            !lines[2].contains("no per-unit serial"),
            "…and must not claim the absence it is the opposite of: {}",
            lines[2]
        );
        assert!(lines[3].contains("more than one remembered entry"), "{}", lines[3]);
    }

    /// v0.8.109 (V5): the DEGRADED-resolve rule — an enumeration that answered nothing.
    ///
    /// FALSIFIERS (L28): put the re-arm back inside the once-per-episode latch and row 2 fails —
    /// that is the shipped defect, where the stale display list stands until the user happens to
    /// move the window; re-arm unconditionally and row 1 fails, which is a `QueryDisplayConfig` loop
    /// at 60 Hz forever on a host that can never answer; log every time and row 3 fails; rebuild the
    /// card with an empty last-good list and row 4 fails — that renders every plugged-in monitor as
    /// "(not connected)" beside a synthesized "This display" row, at boot, by construction.
    #[test]
    fn a_degraded_enumeration_rearms_once_per_episode_and_never_lies_about_the_card() {
        // 1) inside a live retry window: nothing is re-armed.
        assert!(!degraded_resolve_plan(true, 42, false).rearm);
        // 2) the window is SPENT and we are still degraded — a new episode gets its own window.
        assert!(degraded_resolve_plan(true, 0, false).rearm);
        assert!(degraded_resolve_plan(false, 0, false).rearm, "…and so does the first one");
        // 3) the log is once per episode, not per resolve.
        assert!(degraded_resolve_plan(false, 0, false).log);
        assert!(!degraded_resolve_plan(true, 0, false).log);
        // 4) with no last-good list there is nothing honest to render, so the card is left alone.
        assert!(!degraded_resolve_plan(false, 0, true).rebuild, "the boot-empty card (V5b)");
        assert!(degraded_resolve_plan(false, 0, false).rebuild);
    }

    /// v0.8.109 (V8): the Auto-detect pill's label is bounded in RUST, because Slint cannot measure
    /// text and the pill has neither elide nor a max width.
    ///
    /// FALSIFIER (L28): return `"Auto-detect " + name` unbounded and the clone-group row fails —
    /// that label is ~310 px of an 280 px budget, inside a Flickable whose viewport width is pinned
    /// to its own, so the surplus is CLIPPED rather than scrollable.
    #[test]
    fn the_auto_detect_label_is_bounded_before_it_reaches_the_card() {
        assert_eq!(
            auto_detect_label("DELL S2725QS", true, false),
            "Auto-detect this monitor",
            "the ACTIVE/single section keeps the v0.8.106 string VERBATIM — it is the pinned copy"
        );
        assert_eq!(auto_detect_label("DELL S2725QS", false, false), "Auto-detect DELL S2725QS");
        assert_eq!(
            auto_detect_label("DELL S2725QS + BenQ PD2700U (mirrored)", false, false),
            "Auto-detect this display",
            "a clone-group name (minted by this very feature) must not push the row off the card"
        );
        assert_eq!(auto_detect_label("   ", false, false), "Auto-detect this display");
        assert_eq!(
            auto_detect_label("LG UltraFine 5K Display", false, false),
            "Auto-detect this display",
            "past the budget the label is generic — never 'this monitor', which is the ACTIVE row's"
        );
    }

    /// Language packs, round 2 (PLAN §4): the two English-tuned label cut-offs Rust owns apply with
    /// Settings → Developer → Widen controls to fit text OFF, counted on the label as shown, and are
    /// skipped with it ON, under the pseudo-language `xx-TEST`.
    ///
    /// FALSIFIERS: ignore `fit_text` in `auto_detect_label` (always spend `AUTO_DETECT_LABEL_MAX`)
    /// and the "on" pill row fails; ignore it in `custom_gamut_label_is_long` (always count) and the
    /// "on" chip row fails.
    #[cfg(falcon_pseudo_language)]
    #[test]
    fn the_label_cut_offs_apply_off_and_are_skipped_on_under_the_pseudo_language() {
        crate::i18n::use_pseudo_language();
        // "⟦Auto-detect DELL S2725QS⟧" is 26 characters: past the 24 budget the English string fits.
        assert_eq!(auto_detect_label("DELL S2725QS", false, false), "⟦Auto-detect this display⟧");
        assert_eq!(auto_detect_label("DELL S2725QS", false, true), "⟦Auto-detect DELL S2725QS⟧", "on: the whole name");
        assert_eq!(auto_detect_label("   ", false, true), "⟦Auto-detect this display⟧", "a nameless display still has no name to show");
        assert_eq!(auto_detect_label("DELL S2725QS", true, true), "⟦Auto-detect this monitor⟧");
        // The Custom chip: off, a label short enough shares the Rec. 2020 row exactly as today (a
        // pack's six-character "Eigen…"), and the pseudo-language's own bare label is counted as
        // shown; on, the chip always takes its own row, so any translation shows whole.
        let bare = entry_custom_label("");
        assert_eq!(bare, "⟦Custom…⟧");
        assert!(custom_gamut_label_is_long(&bare, false), "9 characters as shown");
        assert!(!custom_gamut_label_is_long("Eigen…", false));
        assert!(custom_gamut_label_is_long("Eigen…", true), "on: its own row");
        assert!(custom_gamut_label_is_long(&entry_custom_label("x.icc"), true));
        crate::i18n::use_english();
    }

    /// v0.8.109 (V16): a Win+P Duplicate group OWNS every member's device path.
    ///
    /// FALSIFIERS (L28): drop `LiveDisplay::owns`' group half and the "not connected" row fails —
    /// a plugged-in, mirroring monitor renders faded, marked disconnected, offering Remove; skip
    /// `prefer_configured_group_keys` and the established-config row fails, so switching to
    /// Duplicate silently applies whichever panel `QueryDisplayConfig` listed first; re-key a group
    /// with TWO configured members and the ambiguity row fails.
    #[test]
    fn a_clone_group_owns_its_members_keys_and_keeps_the_configured_one() {
        let group = |key: &str, members: &[&str]| LiveDisplay {
            ident: DisplayIdent { key: key.into(), name: "A + B (mirrored)".into(), weak: false },
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: members.iter().map(|s| s.to_string()).collect(),
        };
        let g = group("PATH-A", &["PATH-A", "PATH-B"]);
        assert!(g.owns("PATH-A") && g.owns("PATH-B"), "both panels belong to the one surface");
        assert!(!g.owns("PATH-C"));

        // The other member's configured entry is NOT a disconnected display, and NOT an orphan.
        let mut colors: BTreeMap<String, DisplayColor> = BTreeMap::new();
        colors.insert("PATH-B".into(), DisplayColor { gamut: 2, ..Default::default() });
        let live = vec![g.clone()];
        assert!(live_owns(&live, "PATH-B"), "the card must not call a mirroring monitor unplugged");
        assert_eq!(
            display_section_count(&live, &colors, Some("PATH-A")),
            1,
            "one mirrored surface is ONE row, not a row plus a phantom"
        );

        // …and the group keys on the member the user already configured, so his setup keeps applying.
        let mut l = vec![g.clone()];
        prefer_configured_group_keys(&mut l, &colors);
        assert_eq!(l[0].ident.key, "PATH-B", "an established configuration survives Win+P → Duplicate");
        // Its OWN key already configured ⇒ nothing moves.
        let mut own: BTreeMap<String, DisplayColor> = colors.clone();
        own.insert("PATH-A".into(), DisplayColor { gamut: 1, ..Default::default() });
        let mut l2 = vec![g.clone()];
        prefer_configured_group_keys(&mut l2, &own);
        assert_eq!(l2[0].ident.key, "PATH-A");
        // TWO configured members ⇒ ambiguous ⇒ the walk's own order stands.
        let mut both: BTreeMap<String, DisplayColor> = BTreeMap::new();
        both.insert("PATH-A2".into(), DisplayColor { gamut: 1, ..Default::default() });
        both.insert("PATH-B".into(), DisplayColor { gamut: 2, ..Default::default() });
        let mut l3 = vec![group("PATH-A", &["PATH-A2", "PATH-B"])];
        prefer_configured_group_keys(&mut l3, &both);
        assert_eq!(l3[0].ident.key, "PATH-A", "ambiguity is never guessed, here either");

        // v0.8.110: …and the WHOLE CHAIN, in the tick's order. `prefer_configured_group_keys` runs
        // BEFORE the resolve consumes the enumeration, so the identity the window resolves to IS the
        // configured member's — which is what makes his setup install. v0.8.109 mutated a shadowed
        // copy AFTER the resolve had already read the untouched list, so the preferred key never
        // became the active identity at all: the group ran the arbitrary first target's entry (i.e.
        // none), and the composer's exact-key active lookup could not find the active display among
        // the live rows, minting a phantom section beside the real one on every tick.
        let mut chain = vec![g.clone()];
        prefer_configured_group_keys(&mut chain, &colors);
        let hint = DisplayHint {
            origin: Some((0, 0)),
            device: Some(r"\\.\DISPLAY1".into()),
            native_id: None,
        };
        let i = chain
            .iter()
            .position(|l| l.device.as_deref() == hint.device.as_deref())
            .expect("the window is on the mirrored surface");
        assert_eq!(chain[i].ident.key, "PATH-B", "the resolve sees the PREFERRED key, not the walk's");
        assert_eq!(
            resolve_active_entry(&colors, Some(&chain[i].ident.key)).gamut,
            2,
            "…so the configured member's Adobe RGB is what installs, which is the whole point"
        );
        // …and the counter agrees, whichever member key the active identity happens to hold.
        assert_eq!(display_section_count(&chain, &colors, Some("PATH-B")), 1);
        assert_eq!(
            display_section_count(&chain, &colors, Some("PATH-A")),
            1,
            "a clone member can never orphan the active row — that is the phantom (v0.8.110)"
        );
    }

    /// v0.8.110 (the owner's TWINS ruling, SECOND HALF): the stored-vs-live PER-UNIT check, pure.
    ///
    /// v0.8.109 put `display_unit_id` in front of ADOPTION and stopped there. But a Windows display
    /// key is PORT-scoped — the PnP device instance in `monitorDevicePath` names the adapter output —
    /// so swapping two identical monitors' CABLES hands each panel the other's key, and therefore the
    /// other's saved calibration, with adoption never consulted at all (both keys are present in both
    /// the map and the enumeration, so `plan_display_adoptions` skips both).
    ///
    /// FALSIFIERS (L28): return true for a stored `None` and row 2 fails — every pre-v0.8.110 install
    /// would lose its calibration on the first launch of this build; return true for a live `None`
    /// and row 3 fails, doing the same to every monitor whose EDID carries no serial (and "not proven
    /// the same" is not "proven different", which is the twins ruling's whole shape); compare on
    /// `display_hardware_id` instead and row 1 fails, because two units of one model share it.
    #[test]
    fn a_stored_setting_that_names_another_panel_is_refused() {
        // 1) both sides known and DIFFERENT — two units of one model on one connector, over time.
        assert!(display_entry_unit_conflict(
            Some("edid:DELA1D5#sn:CN0AAA"),
            Some("edid:DELA1D5#sn:CN0BBB")
        ));
        // 2) a pre-v0.8.110 entry installs and is backfilled — never refused.
        assert!(!display_entry_unit_conflict(None, Some("edid:DELA1D5#sn:CN0BBB")));
        assert!(!display_entry_unit_conflict(None, None));
        // 3) an unreadable live id knows LESS, it does not know differently.
        assert!(!display_entry_unit_conflict(Some("edid:DELA1D5#sn:CN0AAA"), None));
        // 4) the same panel is never a contradiction.
        assert!(!display_entry_unit_conflict(
            Some("edid:DELA1D5#sn:CN0AAA"),
            Some("edid:DELA1D5#sn:CN0AAA")
        ));
        // …and the id it compares really does separate two units of ONE model, which is exactly what
        // `display_hardware_id` cannot do — the v0.8.109 RED, arriving through the key instead of
        // through adoption.
        let a = "cg:0000610e-0000a02d-0000aaaa";
        let b = "cg:0000610e-0000a02d-0000bbbb";
        assert_eq!(display_hardware_id(a), display_hardware_id(b), "same MODEL");
        assert_ne!(display_unit_id(a), display_unit_id(b), "…different UNITS");
        assert!(display_entry_unit_conflict(
            display_unit_id(a).as_deref(),
            display_unit_id(b).as_deref()
        ));
        // The log line names both panels and the connector, or the field log cannot explain the swap.
        let l = display_unit_mismatch_log("PORT-2", "sn:AAA", "sn:BBB");
        assert!(l.contains("PORT-2") && l.contains("sn:AAA") && l.contains("sn:BBB"), "{l}");
    }

    /// v0.8.109 (V9 / V7): the three refusal sentences, each about ONE fact.
    ///
    /// FALSIFIER (L28): fold "isn't connected" back over the unaimable case and the second row's
    /// distinctness assert fails — that sentence tells a photographer the screen he is looking at is
    /// unplugged.
    #[test]
    fn the_display_refusals_each_state_one_fact() {
        assert_eq!(
            display_not_connected_warn("Studio EIZO"),
            "Studio EIZO isn't connected — plug it in to read its profile"
        );
        assert_eq!(
            display_not_readable_warn("Studio EIZO"),
            "Falcon couldn't read Studio EIZO's connection — try Load profile… instead"
        );
        assert_ne!(
            display_not_connected_warn("Studio EIZO"),
            display_not_readable_warn("Studio EIZO"),
            "'absent' and 'present but unaimable' are different facts"
        );
        assert_eq!(
            display_forget_refusal_warn("Studio EIZO"),
            "Studio EIZO is connected again — set it back to sRGB to clear its saved colour setting"
        );
        // Every one of them survives a nameless display without producing a sentence about nothing.
        for s in [
            display_not_connected_warn(""),
            display_not_readable_warn("  "),
            display_forget_refusal_warn(""),
        ] {
            assert!(s.starts_with("That display") || s.contains("That display"), "{s}");
        }
    }

    /// v0.8.108: the card's row COUNT, decided before the model is built — the input to the copy
    /// rules that ask "is this a multi-display card?".
    ///
    /// FALSIFIER (L28): count `live` alone and the disconnected row fails; forget the synthesized
    /// fallback and the unresolved row fails — the failure sentence would then drop the display name
    /// on a card that really does show two screens.
    #[test]
    fn the_section_count_matches_what_the_card_will_render() {
        let d = |k: &str| LiveDisplay {
            ident: DisplayIdent { key: k.into(), name: k.into(), weak: false },
            device: None,
            origin: None,
            native_id: None,
            group_paths: vec![k.to_string()],
        };
        let mut colors: BTreeMap<String, DisplayColor> = BTreeMap::new();
        colors.insert("EIZO".into(), DisplayColor { gamut: 2, ..Default::default() });
        let live = vec![d("DELL"), d("LG")];
        assert_eq!(display_section_count(&live, &colors, Some("DELL")), 3);
        assert_eq!(display_section_count(&live, &BTreeMap::new(), Some("DELL")), 2);
        assert_eq!(
            display_section_count(&live[..1], &BTreeMap::new(), Some("DELL")),
            1,
            "a one-screen machine is a ONE-row card — the single-display copy rules key off this"
        );
        assert_eq!(
            display_section_count(&live, &colors, None),
            4,
            "an unresolved active identity adds the synthesized row the composer inserts"
        );
    }

    /// The per-entry boot-failure latch + the two label composers the card reads.
    ///
    /// FALSIFIERS (L28): hard-code the latch to -1 and the failed-Custom row fails (settings.json
    /// would record the sRGB fallback and lose the profile on the next save — verbatim the v0.8.100
    /// data loss, per display); arm it for a SUCCESSFUL install and the healthy row fails (the file
    /// would freeze at Custom and no later pick could move it); spell a chip label differently from
    /// the Settings grid and the chip rows fail.
    #[test]
    fn the_hold_latch_is_per_entry_and_the_labels_match_the_chip_grid() {
        // The latch: only a Custom entry whose profile FAILED to install holds the selection.
        assert_eq!(entry_hold_gamut(4, false), 4, "a failed Custom entry must still persist Custom");
        assert_eq!(entry_hold_gamut(4, true), -1, "a healthy Custom entry needs no hold");
        assert_eq!(entry_hold_gamut(0, false), -1, "sRGB has nothing to hold");
        assert_eq!(entry_hold_gamut(1, false), -1);
        assert_eq!(entry_hold_gamut(5, true), -1);
        assert_eq!(entry_hold_gamut(6, true), -1);

        // The state chip keeps its compact spelling for Rec.2020.
        assert_eq!(gamut_chip_label(0, "Custom…"), "sRGB");
        assert_eq!(gamut_chip_label(1, "Custom…"), "Display P3");
        assert_eq!(gamut_chip_label(2, "Custom…"), "Adobe RGB");
        assert_eq!(gamut_chip_label(3, "Custom…"), "Rec.2020");
        assert_eq!(gamut_chip_label(5, "Custom…"), "DCI-P3");
        assert_eq!(gamut_chip_label(6, "Custom…"), "P3 gamma 2.2");
        assert_eq!(gamut_chip_label(4, "Custom: Dell_S2725QS"), "Custom: Dell_S2725QS",
            "gamut 4 shows the profile by name — the whole point of the chip");
        assert_eq!(gamut_chip_label(99, "Custom…"), "sRGB", "an unknown index degrades to sRGB");

        // The Custom chip label for a NON-installed entry comes from its path's stem.
        // Windows separators only strip under Windows path semantics; the POSIX row below is the
        // every-platform twin.
        #[cfg(windows)]
        assert_eq!(entry_custom_label(r"D:\profiles\Dell_S2725QS_Native_v2.icm"), "Custom: Dell_S2725QS_Native_v2");
        assert_eq!(entry_custom_label("/Users/ab/p.icc"), "Custom: p");
        assert_eq!(entry_custom_label(""), "Custom…", "no profile ⇒ the bare form");
        // …and it feeds the SAME long-label gate the live label does (v0.8.76).
        assert!(custom_gamut_label_is_long(&entry_custom_label("x.icc"), false));
        assert!(!custom_gamut_label_is_long(&entry_custom_label(""), false));
    }

    /// v0.8.108: the section header LINE — one grammar for every row, and the disconnect marker out
    /// of the elidable string.
    ///
    /// FALSIFIERS (L28): keep the setting off the collapsed ACTIVE row and row 2 fails — that row
    /// would be the only one in the card that hides what it is set to, on the machine (single
    /// display) where it is the only row there is; put "(not connected)" back into this string and
    /// row 4 fails, which is the A10/A14 elision: on the 260 px header the words that state the
    /// disconnection are the FIRST thing truncated for exactly the configured display D2 exists for.
    #[test]
    fn the_section_head_carries_the_setting_unless_the_section_is_open() {
        // 1) the ACTIVE display, open: its whole body is right below it.
        assert_eq!(display_section_head("DELL S2725QS", "Rec.2020", true, true), "DELL S2725QS");
        // 2) …and COLLAPSED it says what it is set to, exactly like its siblings.
        assert_eq!(
            display_section_head("DELL S2725QS", "Custom: Dell_Native_v2", true, false),
            "DELL S2725QS — Custom: Dell_Native_v2"
        );
        // 3) every other row, either way.
        assert_eq!(display_section_head("LG UltraFine", "Display P3", false, false), "LG UltraFine — Display P3");
        assert_eq!(display_section_head("LG UltraFine", "Display P3", false, true), "LG UltraFine — Display P3");
        // 4) the DISCONNECT marker is the card's own non-eliding sibling now, not this string's tail.
        let head = display_section_head("Studio EIZO", "Adobe RGB", false, false);
        assert_eq!(head, "Studio EIZO — Adobe RGB");
        assert!(!head.contains("not connected"), "the state word must survive elision on its own");
        // 5) a nameless display still gets a header, never an empty one.
        assert_eq!(display_section_head("   ", "sRGB", false, false), "Display — sRGB");

        // The refusal copy for Auto-detect inside a disconnected section states the REAL reason.
        assert_eq!(
            display_not_connected_warn("Studio EIZO"),
            "Studio EIZO isn't connected — plug it in to read its profile"
        );
        assert!(display_not_connected_warn("  ").starts_with("That display"));
    }

    /// The per-display auto-detect artifact (design §5): one file per display, and a PREFIX
    /// predicate that still recognises the pre-v0.8.107 single-display name.
    ///
    /// FALSIFIERS (L28): keep one fixed filename and the collision row fails — that bug is "two
    /// displays' captures overwrite each other and each entry names the other's profile"; keep the
    /// EXACT-literal check and the per-display rows fail, so every auto-detected profile from this
    /// round on would be quoted at the photographer by a filename he has never seen; match on the
    /// prefix alone (no extension test) and the last row fails.
    #[test]
    fn the_auto_detect_artifact_is_per_display_and_still_recognised() {
        let a = auto_detect_icc_name("DELL-DEVICE-PATH");
        let b = auto_detect_icc_name("LG-DEVICE-PATH");
        assert_ne!(a, b, "two displays' captures must not collide on one filename");
        assert_eq!(a, auto_detect_icc_name("DELL-DEVICE-PATH"), "the name is reproducible");
        assert!(a.starts_with("monitor_detected_") && a.ends_with(".icc"), "{a}");

        // Both the new per-display names AND the legacy one are Falcon's own artifacts.
        assert!(is_auto_detect_icc_file(&a));
        assert!(is_auto_detect_icc_file(&b));
        assert!(is_auto_detect_icc_file(AUTO_DETECT_ICC_NAME), "the pre-v0.8.107 file is still ours");
        // A photographer's own profile is not.
        assert!(!is_auto_detect_icc_file("Dell_S2725QS_Native_v2.icm"));
        assert!(!is_auto_detect_icc_file("sRGB Color Space Profile.icm"));
        assert!(!is_auto_detect_icc_file("monitor_detected_notes.txt"), "the extension is part of it");
        assert!(!is_auto_detect_icc_file(""));
    }

    /// The whole persisted shape, through serde: a pre-v0.8.107 file loads, a v0.8.107 file
    /// round-trips, and BOTH the map and the legacy scalars are always present (the mirror rule is
    /// what makes a downgrade safe — an older build reads the scalars and behaves as it does today).
    ///
    /// FALSIFIERS (L28): drop the `#[serde(default)]` reachability for `display_colors` and the
    /// old-file row panics on a missing key; REPLACE the scalars with the map (the obvious
    /// "cleanup") and the mirror row fails, which is the downgrade path gone; make an entry's
    /// unknown keys an error and the forward-compat row fails; mark `display_colors_migrated`
    /// `serde(skip)` (as the two TRANSIENT boot signals are) and the marker row fails — the
    /// migration would then re-arm on every launch, which is the A1 RED restored.
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn the_display_map_coexists_with_the_legacy_scalars_on_disk() {
        // A pre-v0.8.107 settings.json — no `display_colors` key at all.
        let old = r#"{"output_gamut":4,"custom_icc_path":"D:/profiles/Dell.icc"}"#;
        let s: Settings = serde_json::from_str(old).expect("an old file must still load");
        assert_eq!(s.output_gamut, 4);
        assert!(s.display_colors.is_empty(), "…with an empty map, which is what triggers the migration");
        assert!(!s.display_colors_migrated, "…and no marker, which is the other half of the gate");

        // A v0.8.107 file: the map AND the mirrored scalars.
        let mut s2 = Settings::default();
        s2.output_gamut = 4;
        s2.custom_icc_path = "D:/profiles/Dell.icc".into();
        s2.display_colors.insert(
            r"\\?\DISPLAY#DELA1D5".into(),
            DisplayColor {
                gamut: 4,
                icc_path: "D:/profiles/Dell.icc".into(),
                name: "DELL S2725QS".into(),
                weak: false,
                auto_srgb: false,
                icc_description: String::new(),
                unit_id: Some("edid:DELA1D5#sn:CN0ABC".into()),
            },
        );
        s2.display_colors_migrated = true;
        let j = serde_json::to_string(&s2).expect("Settings serializes");
        assert!(j.contains("display_colors"), "the map is on disk");
        assert!(j.contains("\"output_gamut\":4"), "…and so is the scalar mirror (the downgrade path)");
        assert!(
            j.contains("\"display_colors_migrated\":true"),
            "the one-shot marker is PERSISTED — a transient signal would re-arm the migration"
        );
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.display_colors, s2.display_colors);
        assert!(back.display_colors_migrated);
        assert_eq!(back.output_gamut, 4);
        assert_eq!(back.custom_icc_path, "D:/profiles/Dell.icc");

        // Forward compat: an entry written by a LATER build (extra keys) still loads.
        let future = r#"{"display_colors":{"K":{"gamut":1,"icc_path":"","name":"LG","weak":false,"future":7}}}"#;
        let f: Settings = serde_json::from_str(future).expect("unknown entry keys are tolerated");
        assert_eq!(f.display_colors["K"].gamut, 1);
    }

    /// Pins the full-row threshold: the guide’s bare "Custom…" form shares the P3 gamma 2.2 row; every real
    /// "Custom: <name>" label (even a 1-char name) takes the full-width row.
    #[test]
    fn custom_gamut_row_threshold_separates_bare_from_loaded() {
        assert!(!custom_gamut_label_is_long("Custom…", false), "bare form (7 chars) stays shared");
        assert!(custom_gamut_label_is_long("Custom: x", false), "shortest real label (9 chars) goes full-row");
        assert!(custom_gamut_label_is_long("Custom: Dell_S2725QS_Native_v2", false), "the owner's profile");
        // degenerate guard: an empty profile name ("Custom: " = 8 chars) stays shared — exactly ON
        // the threshold, proving the char of slack on each side.
        assert!(!custom_gamut_label_is_long("Custom: ", false));
    }
}

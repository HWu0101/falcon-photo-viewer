// The tipgeom rig's rows for one surface. Settings' Display section and colour management: display profiles, custom
// ICC, moving between displays. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more
// than one surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the
// parent's `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

// A test-only empty mode map used to hide the button even for a managed display.
// Feed the section composer the same watcher readings and eligibility rule as the app.
#[cfg(windows)]
#[test]
fn colour_section_uses_the_watcher_mode_until_a_press() {
    use crate::support::{ColourReadings, ColourWatchEvent, DisplayColorMode, DisplayColourSnapshot, Exemption, LiveDisplay};
    use slint::Model;
    let app = boot();
    let live = ["West", "East"].map(|key| LiveDisplay { ident: ident(key, key), ..Default::default() });
    let mut readings = ColourReadings::default();
    let offered = std::collections::BTreeSet::from(["East".to_string()]);
    let rebuild = |readings: &ColourReadings, pressed: bool| {
        crate::display_colour::compose_display_sections(
            &app, &live, &Default::default(), Some(&live[0].ident), &Default::default(),
            &Default::default(), readings, |key, mode| {
                crate::support::colour_action_for(
                    key, mode, false, std::path::Path::new("Sample.exe"), pressed.then_some(&offered),
                )
            },
        );
        app.get_display_sections().iter().map(|r| (r.offer_acm, r.restart_acm)).collect::<Vec<_>>()
    };
    let hidden = (false, false);
    assert_eq!(rebuild(&readings, false), [hidden, hidden]);
    for (key, mode) in [("West", DisplayColorMode::Sdr), ("East", DisplayColorMode::Wcg)] {
        let event = ColourWatchEvent {
            key: key.into(), rebaseline: false, probe_us: 0,
            now: DisplayColourSnapshot { mode, exemption: Exemption::No, sdr_stem: None, own_profile: false, handed: None },
        };
        let update = readings.update(&live, Some("West"), Some(event), false);
        assert!(update.refresh, "the first reading must refresh the sections");
    }
    assert_eq!(rebuild(&readings, false), [hidden, (true, false)]);
    assert_eq!(rebuild(&readings, true), [hidden, (false, true)]);
}

#[cfg(windows)]
#[test]
fn windows_profile_is_offered_only_with_both_profiles() {
    use crate::support::{ColourReadings, ColourWatchEvent, DisplayColorMode as M, DisplayColourSnapshot,
        Exemption as E, LiveDisplay, WindowsProfile};
    use slint::Model;
    let app = boot();
    let live = ["West", "East"].map(|key| LiveDisplay { ident: ident(key, key), ..Default::default() });
    let mut readings = ColourReadings::default();
    let mut previous = false;
    for (key, mode, exemption, own, handed, expected) in [
        ("East", M::Hdr, E::Yes, true, true, [false, true]),
        ("East", M::Hdr, E::Yes, false, true, [false, false]),
        ("East", M::Wcg, E::Yes, true, false, [false, false]),
        ("East", M::Wcg, E::No, true, true, [false, false]),
        ("East", M::Wcg, E::Restart, true, true, [false, false]),
        ("East", M::Sdr, E::Yes, true, true, [false, false]),
        ("West", M::Wcg, E::Yes, true, true, [true, false]),
    ] {
        let event = ColourWatchEvent {
            key: key.into(), rebaseline: false, probe_us: 0,
            now: DisplayColourSnapshot { mode, exemption, sdr_stem: None, own_profile: own,
                handed: handed.then(|| WindowsProfile { path: "generated.icc".into(), bytes: None }) },
        };
        let update = readings.update(&live, Some("West"), Some(event), false);
        if previous != expected[1] { assert!(update.refresh); }
        previous = expected[1];
        crate::display_colour::compose_display_sections(&app, &live, &Default::default(), Some(&live[0].ident),
            &Default::default(), &Default::default(), &readings, |_,_| (false,false));
        assert_eq!(app.get_display_sections().iter().map(|r| r.offer_windows_profile).collect::<Vec<_>>(), expected);
    }
}

#[cfg(windows)]
#[test]
fn handed_name_survives_restart_missing_bytes_and_inactive_rows() {
    use slint::Model;
    let app = boot();
    let rig = DisplayRig::new();
    let _seen = stub_gamut_chokepoint(&app);
    let path = std::env::temp_dir().join("synthetic-missing.icc");
    let bytes = falcon_color::srgb_icc_for_export();
    let description = falcon_color::icc_description(&bytes).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let live = crate::display_colour::ConnectedDisplays::default();
    let apply = |handed| crate::display_colour::apply_profile(&app, "a", &path, handed,
        &rig.colors, &rig.active, &live, &rig.open, &rig.failed, &rig.notif);
    assert!(apply(true));
    let mut saved = rig.colors.borrow()["a"].clone();
    assert_eq!(saved.icc_description, description);
    assert_eq!(app.get_output_gamut(), 0, "inactive section must only save");
    assert!(apply(false));
    assert!(rig.colors.borrow()["a"].icc_description.is_empty());
    assert_eq!(rig.colors.borrow()["a"].custom_label(), "Custom: synthetic-missing");
    saved.icc_description = "Emulated Color Profile".into();
    assert_eq!(crate::install_custom_icc(&path, &saved.icc_description, &live).unwrap(), "Emulated Color Profile");
    std::fs::remove_file(&path).unwrap();
    let restored: crate::support::DisplayColor = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    assert_eq!(restored.custom_label(), "Custom: Emulated Color Profile");
    assert_eq!(entry(4, &saved.icc_path, "Screen").custom_label(), "Custom: synthetic-missing");
    rig.colors.borrow_mut().insert("a".into(), restored);
    rig.apply(&app, &ident("a", "Screen"));
    assert_eq!(app.get_custom_gamut_label(), "Custom: Emulated Color Profile");
    assert!(app.get_custom_icc_warn().contains("Emulated Color Profile"));
    assert!(!app.get_custom_icc_warn().contains("synthetic-missing"));
    // Using only the artifact filename for recovery would send this person to Load profile.
    assert!(app.get_custom_icc_auto(), "Or run Auto-detect again above.");
    assert!(!crate::custom_icc_failure_state(4, &saved.icc_path, "Screen").2, "Or load it again below.");
    rig.apply(&app, &ident("b", "Other"));
    crate::rebuild_display_sections(&app, &[], &rig.colors.borrow(), rig.active.borrow().as_ref(),
        &rig.open.borrow(), &rig.failed.borrow());
    let inactive = app.get_display_sections().iter().find(|r| r.key == "a").unwrap();
    assert!(inactive.head.contains("Emulated Color Profile"));
    assert!(inactive.custom_warn.contains("Emulated Color Profile"));
    assert!(inactive.custom_auto);
    let before = rig.colors.borrow().clone();
    assert!(!apply(true));
    assert_eq!(*rig.colors.borrow(), before);
    assert_eq!(app.get_output_gamut(), 0);
    assert!(rig.notif.borrow().last().unwrap().kind >= 2);
}

// Dropping the mark as a default loses the restart decision. Retaining
// it through the mirror would replace even a subsequent manual sRGB pick.
#[cfg(windows)]
#[test]
fn the_srgb_arm_survives_save_and_manual_choices_clear_it() {
    let app = boot();
    let rig = DisplayRig::new();
    let west = ident("west", "West");
    *rig.active.borrow_mut() = Some(west.clone());
    for pick in [0, 1, 4] {
        app.set_output_gamut(0);
        crate::sync_active_display_entry(&app, &rig.colors, &rig.active);
        crate::display_colour::mark_auto_srgb(&mut rig.colors.borrow_mut(), &west);
        let data = serde_json::to_string(&*rig.colors.borrow()).unwrap();
        let restored: crate::DisplayColorMap = serde_json::from_str(&data).unwrap();
        assert!(restored["west"].auto_srgb);
        app.set_output_gamut(pick);
        crate::sync_active_display_entry(&app, &rig.colors, &rig.active);
        assert!(!rig.colors.borrow().get("west").is_some_and(|entry| entry.auto_srgb));
    }
}

// The bytes under the old filename can change before the watcher wakes.
// Comparing two reads of that filename misses the change. Following an
// inactive display through the global installer changes the other screen.
#[cfg(windows)]
#[test]
fn only_handed_profiles_follow_windows_silently() {
    use crate::display_colour::{State, follow_windows_profile, output_gamut_cell};
    use crate::support::{DisplayColorMode as M, DisplayColourSnapshot, Exemption as E, WindowsProfile};
    let app = boot();
    let calls = stub_gamut_chokepoint(&app);
    let state = State::new(output_gamut_cell());
    let rig = DisplayRig::new();
    let dir = std::env::temp_dir();
    let first = dir.join("follow-first.icc");
    let second = dir.join("follow-next.icc");
    let bytes = falcon_color::srgb_icc_for_export();
    let description = falcon_color::icc_description(&bytes).unwrap();
    std::fs::write(&first, &bytes).unwrap();
    std::fs::write(&second, &bytes).unwrap();
    let mut saved = entry(4, first.to_str().unwrap(), "West");
    saved.icc_description = description.clone();
    state.display_colors.borrow_mut().insert("west".into(), saved.clone());
    *state.display_active.borrow_mut() = Some(ident("west", "West"));
    let snapshot = |p: &std::path::Path| DisplayColourSnapshot {
        mode: M::Hdr, exemption: E::Yes, own_profile: false, sdr_stem: None,
        handed: Some(WindowsProfile::read(p.into(), true)),
    };
    let follow = |s: &DisplayColourSnapshot| follow_windows_profile(&app, &state, "west", s, true);
    // Pre-show mirror was restored with the same bytes.
    crate::install_custom_icc(&first, &description, &state.display_live).unwrap();
    app.set_custom_icc_path(first.to_str().unwrap().into());
    app.set_custom_icc_description(description.clone().into());
    app.set_output_gamut(4);
    assert!(!follow(&snapshot(&first)));
    assert!(calls.borrow().is_empty());
    assert!(follow(&snapshot(&second)));
    assert_eq!(state.display_colors.borrow()["west"].icc_path, second.to_str().unwrap());
    assert_eq!(app.get_custom_icc_path(), second.to_str().unwrap());
    assert!(!follow(&snapshot(&second)));
    let mut changed = bytes.to_vec();
    changed[80] ^= 1; // ICC header's creator field, same colours and label
    std::fs::write(&second, changed).unwrap();
    assert!(follow(&snapshot(&second)));
    assert!(!follow(&snapshot(&second)));
    assert_eq!(&*calls.borrow(), &[4, 4]);

    // Remembered file gone, including the deferred pre-show failure.
    std::fs::remove_file(&second).unwrap();
    app.set_output_gamut(0);
    app.set_custom_icc_hold_gamut(4);
    assert!(!follow(&snapshot(&second)));
    assert!(!follow(&DisplayColourSnapshot { handed: None, ..snapshot(&first) }));
    assert!(follow(&snapshot(&first)));
    assert!(!app.get_custom_icc_failed());
    assert_eq!(app.get_custom_icc_hold_gamut(), -1);
    assert_eq!(app.get_custom_icc_path(), first.to_str().unwrap());
    let current = snapshot(&first);
    let mut east = saved.clone();
    east.icc_path = second.to_string_lossy().into_owned();
    state.display_colors.borrow_mut().insert("east".into(), east);
    assert!(follow_windows_profile(&app, &state, "east", &current, false));
    assert_eq!(state.display_colors.borrow()["east"].icc_path, first.to_str().unwrap());
    assert!(!follow_windows_profile(&app, &state, "east", &current, false));
    let mut inactive_bytes = bytes.to_vec();
    inactive_bytes[80] ^= 1;
    std::fs::write(&first, inactive_bytes).unwrap();
    assert!(follow_windows_profile(&app, &state, "east", &snapshot(&first), false));
    assert_eq!(&*calls.borrow(), &[4, 4, 4]);
    std::fs::write(&second, &bytes).unwrap();
    for (mode, exemption) in [(M::Sdr, E::Yes), (M::Hdr, E::No), (M::Wcg, E::Restart)] {
        assert!(!follow(&DisplayColourSnapshot { mode, exemption, ..snapshot(&second) }));
    }
    // A named gamut with a remembered Windows chip stays selected. Both
    // Load profile and ordinary detection use the unmarked apply path.
    state.display_colors.borrow_mut().get_mut("west").unwrap().gamut = 1;
    assert!(!follow(&snapshot(&second)));
    for file in [&first, &second] {
        crate::display_colour::apply_profile(&app, "east", file, false, &state.display_colors,
            &state.display_active, &state.display_live, &state.display_open, &state.display_failed, &rig.notif);
        assert!(!follow_windows_profile(&app, &state, "east", &current, false));
        assert_eq!(state.display_colors.borrow()["east"].icc_path, file.to_str().unwrap());
    }
    assert_eq!(&*calls.borrow(), &[4, 4, 4]);
    assert!(rig.toasts().is_empty());
    for p in [first, second] { std::fs::remove_file(p).unwrap(); }
}

// ───────── v0.8.107: per-display colour management — the round's rig rows ─────────

/// Shorthand for the collaborators `crate::apply_active_display` needs.
#[cfg(test)]
struct DisplayRig {
    colors: std::cell::RefCell<std::collections::BTreeMap<String, crate::support::DisplayColor>>,
    active: std::cell::RefCell<Option<crate::support::DisplayIdent>>,
    open: std::cell::RefCell<std::collections::BTreeSet<String>>,
    switching: std::cell::Cell<bool>,
    notif: std::rc::Rc<std::cell::RefCell<Vec<crate::NotifEntry>>>,
    /// v0.8.108: the PERSISTED one-shot legacy-migration marker, as the process holds it.
    migrated: std::cell::Cell<bool>,
    /// v0.8.108: display keys whose profile this session tried and could not install.
    failed: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// v0.8.108: does the card hold 2+ sections? Drives the display name in the failure sentence.
    multi: std::cell::Cell<bool>,
    /// v0.8.110: did the last `apply` raise the D4 SWITCH toast? The tick feeds this straight into
    /// `toast_adoptions`, so an adoption that coincides with a move says ONE sentence, not two.
    switch_toasted: std::cell::Cell<bool>,
}

#[cfg(test)]
impl DisplayRig {
    fn new() -> Self {
        Self {
            colors: std::cell::RefCell::new(std::collections::BTreeMap::new()),
            active: std::cell::RefCell::new(None),
            open: std::cell::RefCell::new(std::collections::BTreeSet::new()),
            switching: std::cell::Cell::new(false),
            notif: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            migrated: std::cell::Cell::new(false),
            failed: std::cell::RefCell::new(std::collections::BTreeSet::new()),
            multi: std::cell::Cell::new(true),
            switch_toasted: std::cell::Cell::new(false),
        }
    }
    fn apply(&self, a: &ui::MainWindow, ident: &crate::support::DisplayIdent) -> bool {
        self.apply_opt(a, Some(ident.clone()))
    }
    /// v0.8.109 (V4): the UNIDENTIFIABLE resolve, which `apply` could not express — it baked
    /// `Some(...)` in, so `apply_active_display(app, None, …)` was unreachable from the whole suite
    /// and the one line separating v0.8.108 from a worse-than-v0.8.107 outcome went unpinned.
    fn apply_opt(
        &self,
        a: &ui::MainWindow,
        ident: Option<crate::support::DisplayIdent>,
    ) -> bool {
        crate::apply_active_display(
            a,
            ident,
            &Default::default(),
            &self.colors,
            &self.active,
            &self.open,
            &self.switching,
            &self.notif,
            &self.migrated,
            &self.failed,
            self.multi.get(),
            &self.switch_toasted,
        )
    }
    fn toasts(&self) -> Vec<String> {
        self.notif.borrow().iter().map(|n| n.text.to_string()).collect()
    }
}

/// The `set-output-gamut` chokepoint, as a HARNESS stub. The production handler also drops every
/// developed cache, bumps `det_epoch` and re-derives the whole chrome — none of which exists under
/// the testing backend — but the property write is the half these rows depend on, so a switch that
/// forgets `invoke_set_output_gamut` (or passes the wrong index) still fails them. Returns the log
/// of invocations, so "did the switch reach the chokepoint, exactly once, with this index?" is
/// itself an assertion.
#[cfg(test)]
fn stub_gamut_chokepoint(a: &ui::MainWindow) -> std::rc::Rc<std::cell::RefCell<Vec<i32>>> {
    let seen: std::rc::Rc<std::cell::RefCell<Vec<i32>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let w = a.as_weak();
    let out = seen.clone();
    a.on_set_output_gamut(move |g| {
        out.borrow_mut().push(g);
        w.unwrap().set_output_gamut(g);
    });
    seen
}

/// v0.8.107 THE MIGRATION, on the real window through the real arm, in BOTH orders.
///
/// A pre-v0.8.107 install has a calibrated profile remembered in the two SCALARS and no map. The
/// first POST-SHOW active-display resolution must assign that configuration to the display the
/// window resolved — and the scalars must keep mirroring it, because that mirror IS the downgrade
/// path (an older build reads them and behaves exactly as it does today). Every boot after, the MAP
/// is authoritative and the scalars must never overwrite it.
///
/// v0.8.108 (audit A1): …and it is a ONE-SHOT, marked on disk. Block (4) is the regression: a later
/// launch that lands on a display nobody ever configured must not be handed the last-active
/// display's gamut and ICC path.
///
/// FALSIFIERS (L28): delete the migration call from `apply_active_display` and block (1) fails on a
/// missing entry — a whole upgrade population silently loses its calibrated profile the first time
/// it moves the window; let the migration run when the map already holds an entry (or drop the
/// marker) and block (4) fails, which is the shipped v0.8.107 defect; stop writing `display_colors`
/// in `build_settings` and block (2) fails, so the map would live for exactly one session; stop
/// writing `display_colors_migrated` and block (2)'s marker assert fails; drop the scalar mirror
/// (the "obvious cleanup") and block (2)'s two scalar asserts fail.
///
/// v0.8.109 (V4) — block (0) is THE MARKER x UNIDENTIFIABLE-RESOLVE row, which no test could
/// express before `apply_opt` existed. FALSIFIER: hoist `migrated.set(true)` above the
/// `let Some(ident) = ident else { return false }` early-out and every other display row in this
/// file still passes, while a first boot that fails to match burns the one-shot marker and strands a
/// pre-v0.8.107 install's calibrated profile in the legacy scalars FOREVER.
///
/// v0.8.109 (the TWINS ruling) — block (5): a SESSION-ONLY display neither burns the marker nor
/// reaches disk. FALSIFIER: drop the `session_only` guard in `apply_active_display` and the marker
/// is written with the scalars unconsumed (the map entry it made is filtered out at save time), i.e.
/// exactly the stranding block (0) exists to prevent, by another door; drop `build_settings`'
/// `is_session_only_key` filter and the persisted-map assert fails, which is V15's RED — a
/// rearrangement of two identical panels then swaps their saved calibrations.
///
/// v0.8.110 — block (5) grew the OTHER half of that guard, and block (6) bounds it. FALSIFIER: let
/// the `session_only && migration_owed` early-out fall through into the install (the v0.8.109 shape)
/// and block (5)'s two scalar asserts fail at sRGB with an empty path — which is the ~1 s autosave
/// erasing a pre-v0.8.107 install's gamut AND profile path, permanently, on a display the ruling had
/// just declared un-rememberable; widen that early-out to every session-only key and block (6) fails,
/// because a twin would then ignore its own live configuration forever.
#[test]
fn the_legacy_scalars_migrate_onto_the_window_s_display_and_the_mirror_survives() {
    use std::collections::HashMap;
    let a = boot();
    let km: HashMap<String, String> = HashMap::new();
    let rig = DisplayRig::new();
    let seen = stub_gamut_chokepoint(&a);
    let dell = ident(r"\\?\DISPLAY#DELA1D5", "DELL S2725QS");

    // (0) v0.8.109 (V4): THE UNIDENTIFIABLE RESOLVE — the state the one-shot marker's whole safety
    //     argument rests on. `apply_active_display(app, None, …)` must change NOTHING: not the
    //     marker (the scalars are still owed), not the active identity, not the map, not the
    //     installed transform.
    a.set_output_gamut(4);
    a.set_custom_icc_path("D:/profiles/Dell_S2725QS.icc".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(!rig.apply_opt(&a, None), "an unidentifiable resolve is a NO-OP, not a switch");
    assert!(
        !rig.migrated.get(),
        "the ONE-SHOT marker must NOT be burned by a boot that resolved nothing — the legacy \
         scalars are still owed, and nothing else in the app can ever re-arm it"
    );
    assert!(rig.active.borrow().is_none(), "…and no identity is seeded");
    assert!(rig.colors.borrow().is_empty(), "…and no entry is minted");
    assert!(seen.borrow().is_empty(), "…and the chokepoint is never reached");
    assert_eq!(a.get_output_gamut(), 4, "the installed transform stands untouched");
    assert_eq!(a.get_custom_icc_path().as_str(), "D:/profiles/Dell_S2725QS.icc");

    // (1) THE UPGRADE BOOT: a Custom selection + a remembered profile in the scalars, no map.
    //     …and the migration a failed resolve deferred still happens, on the very next one.
    assert!(rig.colors.borrow().is_empty(), "precondition: nothing per-display on disk yet");
    let changed = rig.apply(&a, &dell);
    assert!(
        !changed,
        "the migration must not RE-INSTALL what boot already installed — that would drop every \
         developed cache ~16 ms after show, on every upgrade launch"
    );
    assert!(seen.borrow().is_empty(), "…and so must not reach the chokepoint at all");
    assert!(
        rig.toasts().is_empty(),
        "owner ruling 12: the FIRST post-show resolve is silent — the boot state is not a change          the user made, and a toast on every launch/re-dock is noise: {:?}",
        rig.toasts()
    );
    assert!(rig.migrated.get(), "the one-shot marker is written at the first resolve (audit A1)");
    let e = rig.colors.borrow().get(&dell.key).cloned().expect("the scalars migrate onto this display");
    assert_eq!(e.gamut, 4, "the Custom SELECTION migrates, not the session's fallback");
    assert_eq!(e.icc_path, "D:/profiles/Dell_S2725QS.icc");
    assert_eq!(e.name, "DELL S2725QS", "the section title comes from the resolved identity");
    assert!(!e.weak, "a device-path identity is the strong key");

    // (2) …and the SCALARS still mirror it, so the record on disk carries BOTH.
    let s = crate::support::build_settings(
        &a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[], &rig.colors.borrow(),
        rig.migrated.get(),
        crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
    );
    assert_eq!(s.output_gamut, 4, "the legacy scalar mirror IS the downgrade path");
    assert!(s.display_colors_migrated, "…and the ONE-SHOT marker reaches disk with it (audit A1)");
    assert_eq!(s.custom_icc_path, "D:/profiles/Dell_S2725QS.icc");
    assert_eq!(s.display_colors[&dell.key].gamut, 4, "…and the map is persisted beside it");
    assert_eq!(s.display_colors[&dell.key].name, "DELL S2725QS");
    // Round-trips through serde as one record.
    let j = serde_json::to_string(&s).expect("Settings serializes");
    let back: crate::support::Settings = serde_json::from_str(&j).expect("…and parses back");
    assert_eq!(back.display_colors, s.display_colors);
    assert_eq!(back.output_gamut, 4);

    // (3) THE SECOND BOOT: the map is on disk and the scalars happen to say something else (the
    //     user's last session ended on another screen). The MAP wins, and it is not overwritten.
    let rig2 = DisplayRig::new();
    *rig2.colors.borrow_mut() = back.display_colors.clone();
    a.set_output_gamut(1); // Display P3 — a different, NON-sRGB scalar state
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    a.set_custom_icc_failed(false);
    assert!(rig2.apply(&a, &dell), "a map entry that differs from the scalars IS a switch");
    assert_eq!(
        rig2.colors.borrow()[&dell.key].gamut,
        4,
        "the map is authoritative from the second boot on — re-migrating would destroy the choice"
    );
    // The entry names a profile that does not exist on this machine, so the switch takes the honest
    // failure arm: session sRGB, selection held, path kept, sentence naming the SCREEN.
    assert_eq!(a.get_output_gamut(), 0, "an unavailable profile falls the SESSION back to sRGB");
    assert_eq!(a.get_custom_icc_hold_gamut(), 4, "…while the per-entry hold keeps Custom for the file");
    assert_eq!(a.get_custom_icc_path().as_str(), "D:/profiles/Dell_S2725QS.icc", "the path survives");
    assert!(a.get_custom_icc_failed());
    assert!(
        a.get_custom_icc_warn().contains("DELL S2725QS"),
        "with more than one display the sentence must say WHICH screen: {}",
        a.get_custom_icc_warn()
    );
    // …and the mirror that reaches disk still records Custom, not the fallback.
    let s2 = crate::support::build_settings(
        &a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[], &rig2.colors.borrow(),
        rig2.migrated.get(),
        crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
    );
    assert_eq!(s2.output_gamut, 4, "the hold is what the file records — per display now");

    // (4) THE A1 REGRESSION, on the real arm: undock and launch on a display nobody configured.
    //     The scalars still mirror the Dell (Custom + its profile path), the marker says the
    //     migration is done — so the laptop panel must get plain sRGB and NO entry, exactly as
    //     dragging the window there mid-session does. v0.8.107 wrote the Dell's gamut and ICC path
    //     into it instead, permanently, and logged nothing.
    let laptop = ident(r"\\?\DISPLAY#LAPTOP01", "Built-in display");
    let rig3 = DisplayRig::new();
    *rig3.colors.borrow_mut() = back.display_colors.clone();
    rig3.migrated.set(back.display_colors_migrated);
    assert!(rig3.migrated.get(), "precondition: the upgrade already happened, and disk says so");
    a.set_output_gamut(4);
    a.set_custom_icc_hold_gamut(-1);
    a.set_custom_icc_path("D:/profiles/Dell_S2725QS.icc".into());
    a.set_custom_icc_failed(false);
    assert!(rig3.apply(&a, &laptop), "an unconfigured display IS a switch away from the Dell's setup");
    assert!(
        !rig3.colors.borrow().contains_key(&laptop.key),
        "no entry may be minted for a display the user never configured: {:?}",
        rig3.colors.borrow()
    );
    assert_eq!(rig3.colors.borrow().len(), 1, "…and the Dell's own entry is untouched");
    assert_eq!(a.get_output_gamut(), 0, "an unconfigured display runs plain sRGB (design sub-decision c)");
    assert_eq!(
        a.get_custom_icc_path().as_str(),
        "",
        "…and must not inherit the other monitor's profile — the whole A1 harm"
    );
    assert!(rig3.migrated.get(), "the marker survives a launch that migrated nothing");

    // (5) v0.8.109 (the owner's TWINS ruling): a SESSION-ONLY display — one of two identical panels
    //     told apart only by where they sit in the arrangement. Its settings are live for the
    //     session and NEVER reach disk, because a positional key cannot honestly persist: swapping
    //     the two monitors in the OS arrangement would swap their saved calibrations.
    //
    //     v0.8.110: …and while the migration is STILL OWED, the resolve stops before the install.
    //     v0.8.109 skipped the migration and the marker and then installed anyway — and a twin has
    //     no entry, so the install drove the session to plain sRGB with no profile, which the ~1 s
    //     autosave then wrote over the un-migrated scalars. The migration was owed forever after,
    //     against scalars it had already erased: gamut AND ICC path gone, from a display the ruling
    //     had just declared un-rememberable. The owed scalars must simply STAND.
    let twin = ident("twin:cg:0000610e-0000a02d-00000000@3840,0", "DELL U2723QE");
    let rig4 = DisplayRig::new();
    a.set_output_gamut(2); // Adobe RGB + a remembered profile — a real pre-v0.8.107 scalar state
    a.set_custom_icc_path("D:/profiles/Dell_S2725QS.icc".into());
    a.set_custom_icc_hold_gamut(-1);
    a.set_custom_icc_failed(false);
    assert!(!rig4.apply(&a, &twin), "nothing is installed, so nothing changed");
    assert!(
        !rig4.migrated.get(),
        "a display whose entry can never be written must not burn the ONE-SHOT marker — the \
         migration is still owed, and the next resolve onto a real display performs it"
    );
    assert_eq!(
        a.get_output_gamut(),
        2,
        "…and the scalars it is still owed must SURVIVE: driving this session to sRGB lets the \
         next autosave erase the very upgrade the marker skip exists to protect"
    );
    assert_eq!(
        a.get_custom_icc_path().as_str(),
        "D:/profiles/Dell_S2725QS.icc",
        "…the remembered profile path included — that is half the calibration"
    );
    assert!(rig4.colors.borrow().is_empty(), "…and no entry is minted for it either");
    // The session's own edits DO work — through the ordinary chokepoint writer, exactly as for any
    // other active display. What is different is only where they end up.
    a.set_output_gamut(2);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    crate::sync_active_display_entry(&a, &rig4.colors, &rig4.active);
    assert_eq!(
        rig4.colors.borrow()[&twin.key].gamut,
        2,
        "…so the session is fully usable: the card edits it and the transform follows"
    );
    let s4 = crate::support::build_settings(
        &a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[], &rig4.colors.borrow(),
        rig4.migrated.get(),
        crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
    );
    assert!(
        s4.display_colors.is_empty(),
        "…and NOTHING keyed on an arrangement reaches disk (V15 — the RED: swapping two identical \
         panels in the OS arrangement would otherwise swap their saved calibrations): {:?}",
        s4.display_colors
    );
    assert_eq!(
        s4.output_gamut, 2,
        "the legacy scalar mirror still tracks it while it is active, as for any active display"
    );

    // (6) v0.8.110: the refusal in (5) is scoped to the ONE state it protects — an owed migration —
    //     not to the key shape. With nothing owed, a session-only display switches like any other,
    //     or the twins ruling would have quietly turned every twin into a display that ignores its
    //     own live settings.
    let rig5 = DisplayRig::new();
    rig5.migrated.set(true);
    rig5.colors.borrow_mut().insert(twin.key.clone(), entry(3, "", "DELL U2723QE")); // Rec.2020
    a.set_output_gamut(0);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(rig5.apply(&a, &twin), "with nothing owed, a session-only display is an ordinary switch");
    assert_eq!(a.get_output_gamut(), 3, "…and its live entry really installs");
}

/// v0.8.107 THE AUTO-SWITCH: moving the window to another display installs THAT display's
/// configuration through the unchanged `set_output_gamut` chokepoint, so every `cm_bake_key`
/// consumer self-invalidates — and moving between IDENTICALLY-configured displays costs nothing.
///
/// Written against NON-sRGB gamuts throughout (Rec.2020 / Adobe RGB): on an sRGB output the whole
/// transform is identity and a switch bug is invisible (the standing colour-test rule).
///
/// The `on_set_output_gamut` stub is HARNESS, not subject: the production chokepoint also drops
/// every developed cache, bumps `det_epoch` and re-derives the chrome, none of which exists under
/// the testing backend. What this row pins is that `apply_active_display` REACHES it, with the right
/// index, exactly when the configuration really changed.
///
/// FALSIFIERS (L28): drop the `invoke_set_output_gamut` call and every gamut assert fails (the map
/// would be a preference nothing acts on); route the switch around the chokepoint (write
/// `set_output_gamut` directly) and the invocation-count asserts fail, which is the cache-drop gone;
/// delete the "already installed" gate and the no-op row fails — that bug re-drops every developed
/// cache on every window move; hard-code the hold to -1 and the failed-Custom row fails.
///
/// v0.8.108: drop the `!first` guard on the D4 toast and block (1)'s silence assert fails (owner
/// ruling 12 — the boot resolve is not a move the user made); delete the failure arm's warning push
/// and block (4)'s toast-text assert fails. The old block (4) asserted only `!notif.is_empty()`,
/// which two earlier switch toasts already satisfied — it could not fail for any implementation.
/// Block (7) is the A11 row: a display this session PROVED unloadable keeps saying so once the
/// window is somewhere else.
#[test]
fn moving_to_another_display_switches_the_transform_and_invalidates_the_bake_keys() {
    let a = boot();
    let rig = DisplayRig::new();
    let seen = stub_gamut_chokepoint(&a);
    let dell = ident("DELL", "DELL S2725QS");
    let lg = ident("LG", "LG UltraFine");
    let proj = ident("PROJ", "Boardroom projector");
    rig.colors.borrow_mut().insert(dell.key.clone(), entry(3, "", "DELL S2725QS")); // Rec.2020
    rig.colors.borrow_mut().insert(lg.key.clone(), entry(2, "", "LG UltraFine")); // Adobe RGB
    rig.colors
        .borrow_mut()
        .insert(proj.key.clone(), entry(4, "Z:/not-mounted/proj.icc", "Boardroom projector"));

    // (1) the first post-show resolve lands on the Dell: its entry installs — SILENTLY.
    assert!(rig.apply(&a, &dell));
    assert_eq!(a.get_output_gamut(), 3, "the Dell's own entry, through the chokepoint");
    assert_eq!(seen.borrow().as_slice(), [3]);
    assert!(
        rig.toasts().is_empty(),
        "owner ruling 12: no toast at boot — that is the app finding out where it already is, not          a move: {:?}",
        rig.toasts()
    );
    let key_dell = crate::support::cm_bake_key(a.get_output_gamut());

    // (2) re-resolving the SAME display (a window nudge, a Moved settle) must do NOTHING.
    assert!(!rig.apply(&a, &dell), "an unchanged configuration is not a switch");
    assert_eq!(seen.borrow().len(), 1, "…and must not re-enter the chokepoint (D4: silent)");

    // (3) the move: the LG's entry installs and every bake key moves with it.
    assert!(rig.apply(&a, &lg));
    assert_eq!(a.get_output_gamut(), 2);
    assert_eq!(seen.borrow().as_slice(), [3, 2]);
    let key_lg = crate::support::cm_bake_key(a.get_output_gamut());
    assert_ne!(
        key_dell, key_lg,
        "a display switch must invalidate every CM-baked surface — same mechanism as a chip click"
    );
    // OWNER RULING D4: a REAL change is announced, naming the screen and the setting applied.
    let toasts = rig.toasts();
    assert_eq!(
        toasts.len(),
        1,
        "one per REAL post-boot change — none for the boot resolve, none for the no-op: {toasts:?}"
    );
    assert_eq!(toasts[0], "Colour: LG UltraFine — Adobe RGB");

    // (4) a display whose remembered profile is not available: honest fallback, per entry.
    assert!(rig.apply(&a, &proj));
    assert_eq!(a.get_output_gamut(), 0, "the SESSION falls back to sRGB");
    assert_eq!(a.get_custom_icc_hold_gamut(), 4, "the PER-ENTRY hold keeps the Custom selection");
    assert!(a.get_custom_icc_failed());
    assert!(a.get_custom_icc_warn().contains("Boardroom projector"), "the sentence names the screen");
    // …and the user is TOLD, in those words, on the surface he can't miss. (The old assert here was
    // `!notif.is_empty()`, which the two switch toasts already satisfied — L28 vacuity.)
    let toasts = rig.toasts();
    assert_eq!(toasts.len(), 2, "the failure adds exactly one notice: {toasts:?}");
    assert_eq!(
        toasts[1],
        a.get_custom_icc_warn().to_string(),
        "the toast and the card state ONE sentence, by construction"
    );
    assert!(
        rig.notif.borrow()[1].panel_button == Some(crate::operation_notices::PanelButton::OpenSettings),
        "…and it carries the route to the recovery (v0.8.104 C12)"
    );
    assert!(
        rig.failed.borrow().contains(&proj.key),
        "the session PROVED this display's profile does not load — the card must keep saying so          after the window moves away (audit A11)"
    );
    assert_eq!(seen.borrow().as_slice(), [3, 2, 0]);

    // (5) …and moving BACK to a healthy display clears the failure, the hold AND the borrowed label.
    assert!(rig.apply(&a, &dell));
    assert_eq!(a.get_output_gamut(), 3);
    assert!(!a.get_custom_icc_failed());
    assert_eq!(a.get_custom_icc_hold_gamut(), -1, "the hold belongs to the entry that armed it");
    assert_eq!(
        a.get_custom_icc_path().as_str(),
        "",
        "the Custom chip must not keep another display's profile — it would offer to select it"
    );
    assert_eq!(a.get_custom_gamut_label().as_str(), "Custom…");
    assert!(
        !rig.failed.borrow().contains(&dell.key),
        "…and a display that installs cleanly is never marked failed"
    );

    // (7) THE A11 ROW: the projector is now a NON-active section, and it must still render as the
    //     broken configuration this session proved it to be — dimmed chip, warning row, recovery.
    let live = vec![crate::support::LiveDisplay {
        ident: dell.clone(),
        device: Some(r"\\.\DISPLAY1".into()),
        origin: Some((0, 0)),
        native_id: None,
        group_paths: vec![dell.key.clone()],
    }];
    crate::rebuild_display_sections(
        &a,
        &live,
        &rig.colors.borrow(),
        Some(&dell),
        &rig.open.borrow(),
        &rig.failed.borrow(),
    );
    let proj_row = {
        use slint::Model;
        (0..a.get_display_sections().row_count())
            .filter_map(|i| a.get_display_sections().row_data(i))
            .find(|r| r.key.as_str() == proj.key)
            .expect("the projector keeps a row")
    };
    assert!(!proj_row.active && !proj_row.connected);
    assert!(
        proj_row.custom_failed,
        "a profile Falcon TRIED and could not install is a fact, not a guess about a volume"
    );
    assert!(
        proj_row.custom_warn.as_str().contains("Boardroom projector"),
        "…and the row states it in the same words: {}",
        proj_row.custom_warn
    );

    // (6) the whole row would be blind on an sRGB output: src == dst is identity there.
    assert_eq!(
        crate::support::cm_bake_key(0),
        crate::support::cm_bake_key(0),
        "sRGB is the one output where a switch bug cannot show — hence the wide-gamut rows above"
    );

    // (8) v0.8.109 (V18): RULING 16's USER-VISIBLE HALF — the BOOT-ARM RECOMPOSITION. The boot arm
    //     composes its failure sentence pre-show, when no display can be named; the first post-show
    //     resolve re-composes it WITH the name, and restates the already-queued toast so the card
    //     and the notice stay one sentence. On a ONE-SCREEN card it must do neither: the name
    //     answers a question nobody can be asking, and the v0.8.105 copy stays byte-identical.
    //
    //     Every row above runs `multi: true` (the rig pinned it at construction and no row ever
    //     moved it), so deleting the `multi &&` term left the whole suite green.
    const NAMELESS: &str = "Your monitor profile “proj.icc” isn't available — showing sRGB for now. \
                            Falcon will try it again next launch.";
    let boot_state = |a: &ui::MainWindow| {
        // …exactly what `custom_icc_boot_apply` leaves behind for an unmountable profile.
        a.set_output_gamut(0);
        a.set_custom_icc_path("Z:/not-mounted/proj.icc".into());
        a.set_custom_icc_hold_gamut(4);
        a.set_custom_icc_failed(true);
        a.set_custom_icc_warn(NAMELESS.into());
    };
    let one_screen = DisplayRig::new();
    one_screen.multi.set(false);
    one_screen
        .colors
        .borrow_mut()
        .insert(proj.key.clone(), entry(4, "Z:/not-mounted/proj.icc", "Boardroom projector"));
    one_screen
        .notif
        .borrow_mut()
        .push(crate::NotifEntry::warn(NAMELESS.to_string(), std::time::Instant::now()));
    boot_state(&a);
    assert!(!one_screen.apply(&a, &proj), "precondition: the boot arm already installed this state");
    assert_eq!(
        a.get_custom_icc_warn().as_str(),
        NAMELESS,
        "on a ONE-SCREEN card the v0.8.105 sentence is reproduced BYTE FOR BYTE — no display name"
    );
    assert_eq!(
        one_screen.toasts().as_slice(),
        [NAMELESS],
        "…and the queued toast is not rewritten behind the card's back"
    );
    // The positive control, so the row cannot pass by doing nothing at all: on a 2+ card BOTH
    // surfaces gain the name, at the same moment, by construction.
    let two_screen = DisplayRig::new();
    two_screen
        .colors
        .borrow_mut()
        .insert(proj.key.clone(), entry(4, "Z:/not-mounted/proj.icc", "Boardroom projector"));
    two_screen
        .notif
        .borrow_mut()
        .push(crate::NotifEntry::warn(NAMELESS.to_string(), std::time::Instant::now()));
    boot_state(&a);
    assert!(!two_screen.apply(&a, &proj));
    assert!(
        a.get_custom_icc_warn().as_str().contains("for Boardroom projector"),
        "with 2+ sections the sentence must say WHICH screen: {}",
        a.get_custom_icc_warn()
    );
    assert_eq!(
        two_screen.toasts().as_slice(),
        [a.get_custom_icc_warn().to_string()],
        "…and the queued notice is restated in the same words, at the same moment"
    );
}

/// v0.8.107 THE SECTION STACK, on the real card, per the owner's D1/D2 rulings: the ACTIVE display
/// comes FIRST and starts expanded IN FULL; every other display is a compact collapsed row reading
/// "<name> - <its colour setting>"; sections open and close INDEPENDENTLY (opening a second display
/// does not close the first); a configured-but-DISCONNECTED display keeps its row, says "not
/// connected", IS expandable, and is the only one that offers Remove.
///
/// v0.8.108 rulings folded in and pinned here: the active section is GENUINELY collapsible from its
/// own default state (block 5 drives the REAL callback); a collapsed active row carries its setting
/// like every other row; the "not connected" marker left the elidable head string; a ONE-ROW card
/// renders NO header at all and stays mounted open.
///
/// Mount-gating, not visibility: a hidden body would keep its space (~360 px of controls) and steal
/// every click in it - the standing `if`-never-`visible:` rule, and the reason this is counted
/// rather than eyeballed.
///
/// The window is 1200x9000 because the rig's element finder honours `ItemRc::is_visible`: a row
/// scrolled out of the Settings Flickable's viewport reports ZERO matches, indistinguishable from a
/// broken binding (v0.8.96-audit).
///
/// FALSIFIERS (L28): swap the body's `if` for `visible:` and every collapsed count fails; restore
/// the one-open accordion (collapse the others on expand) and block (3) fails - that IS the ruling;
/// put the active display anywhere but first and block (2)'s order assert fails; make the
/// disconnected section non-expandable and block (4) fails; mount Remove on a connected section and
/// block (4)'s count fails - a live display's entry must be changed by a colour decision, not
/// deleted by a bookkeeping button; drop the D3 `display-multi` write and block (7) fails, so a
/// single-display machine would read a multi-display instruction on its welcome card.
///
/// v0.8.108 FALSIFIERS: restore `is_open`'s `|| (active && open.is_empty())` clause and block (5)
/// fails at `bodies == 0` - that clause made the active section's chevron and header a permanently
/// dead control in the card's own opening state, which on a single-display machine is the only
/// interaction the header has; put the setting back on the collapsed-active head and block (5)'s
/// head assert fails; put the disconnect marker back into `display_section_head` and block (2)'s
/// head assert fails; drop the one-row header gate and block (6) fails.
///
/// v0.8.110 FALSIFIERS: ask "is this live row the ACTIVE one?" with an EXACT key match instead of
/// `LiveDisplay::owns` and block (9) fails at TWO rows — a mirrored pair rendering as a phantom
/// "This display" section beside the real one, re-minted every tick with no state that could settle
/// it, and `display_section_count` agreeing with the lie; drop the `sec.weak` line and block (10)
/// fails, so a display whose settings follow the ARRANGEMENT never says so; let it mount for a
/// `twin:` key too and block (10)'s twin assert fails (two lines about one shape); drop the
/// `sec.unit-mismatch` line — or the `display_entry_unit_conflict` call feeding it — and block (10)'s
/// contradiction assert fails, which is a screen silently judged through a different physical
/// monitor's calibration after a cable swap.
#[test]
fn the_display_sections_open_independently_with_the_active_one_first() {
    let a = boot();
    a.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    a.set_settings_open(true);
    let heads = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::dsechead").count()
    };
    let bodies = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::dsecbody").count()
    };
    let removes = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::dsecrm").count()
    };
    // v0.8.109 (V13): six of the v0.8.108 card rulings shipped with no rig coverage at all —
    // deleting the marker, the scope line, the OS paragraph or the Auto-detect label left the whole
    // suite green. Counted the way `dsecrm` already is.
    let count = |a: &ui::MainWindow, id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, id).count()
    };
    let notconn = |a: &ui::MainWindow| count(a, "MainWindow::dsecnc");
    let scopes = |a: &ui::MainWindow| count(a, "MainWindow::dsecscope");
    let oscopy = |a: &ui::MainWindow| count(a, "MainWindow::dseccopy");
    let autos = |a: &ui::MainWindow| count(a, "MainWindow::dsecauto");
    let sessn = |a: &ui::MainWindow| count(a, "MainWindow::dsecsess");
    // v0.8.110: the two NEW mount-gated honesty lines — the weak key's, and the contradicted entry's.
    let weaks = |a: &ui::MainWindow| count(a, "MainWindow::dsecweak");
    let mismatch = |a: &ui::MainWindow| count(a, "MainWindow::dsecunit");
    let row = |a: &ui::MainWindow, i: usize| {
        use slint::Model;
        a.get_display_sections().row_data(i).expect("a section row")
    };
    let no_fail: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    // (1) the DEFAULT model - an unidentifiable display still gets one working, expanded section,
    //     and (v0.8.108) a ONE-ROW card wears no section chrome at all.
    hover(&a, 600.0, 300.0);
    assert_eq!(heads(&a), 0, "a one-row card is the v0.8.106 card: no header, no chevron, no tag");
    assert_eq!(bodies(&a), 1, "...and always mounted open, since nothing could re-open it");

    // (2) two connected displays + one configured-but-unplugged, through the REAL composer.
    let dell = ident("DELL", "DELL S2725QS");
    let lg = ident("LG", "LG UltraFine");
    let live = vec![
        crate::support::LiveDisplay {
            ident: lg.clone(), // deliberately NOT first in the enumeration
            device: Some(r"\\.\DISPLAY2".into()),
            origin: Some((3840, 0)),
            native_id: None,
            group_paths: vec!["LG".into()],
        },
        crate::support::LiveDisplay {
            ident: dell.clone(),
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: vec!["DELL".into()],
        },
    ];
    let mut colors = std::collections::BTreeMap::new();
    colors.insert("LG".to_string(), entry(1, "", "LG UltraFine")); // Display P3
    colors.insert("EIZO".to_string(), entry(2, "", "Studio EIZO")); // Adobe RGB, unplugged
    let open = std::cell::RefCell::new(std::collections::BTreeSet::new());
    crate::reset_display_expansion(&open, Some(&dell));
    let rebuild = |a: &ui::MainWindow, open: &std::cell::RefCell<std::collections::BTreeSet<String>>| {
        crate::rebuild_display_sections(a, &live, &colors, Some(&dell), &open.borrow(), &no_fail);
        hover(a, 600.0, 300.0);
    };
    rebuild(&a, &open);
    assert_eq!(heads(&a), 3, "two live displays + the remembered unplugged one (D2)");
    // ORDER: the ACTIVE display FIRST, even though the enumeration listed it second.
    assert_eq!(row(&a, 0).key.as_str(), "DELL", "the screen you are on leads the card (D1)");
    assert!(row(&a, 0).active && row(&a, 0).expanded, "...in full");
    assert_eq!(row(&a, 0).head.as_str(), "DELL S2725QS", "the active row's own section says the rest");
    assert_eq!(row(&a, 1).key.as_str(), "LG");
    assert!(!row(&a, 1).expanded, "every other display starts collapsed");
    assert_eq!(
        row(&a, 1).head.as_str(),
        "LG UltraFine — Display P3",
        "a collapsed row carries its whole state on one line (the owner's example shape)"
    );
    assert_eq!(row(&a, 2).key.as_str(), "EIZO");
    assert!(!row(&a, 2).connected);
    // v0.8.108 (audit A10/A14): the state word is the card's own hugging sibling now, so the head is
    // only the elidable part. Baked into the tail, it was the first thing truncated.
    assert_eq!(row(&a, 2).head.as_str(), "Studio EIZO — Adobe RGB");
    assert_eq!(bodies(&a), 1, "only the active display's body is mounted");
    assert_eq!(removes(&a), 0, "...and nothing offers Remove while nothing disconnected is open");
    // v0.8.109 (V13): the marker really is MOUNTED, as its own header sibling. Block (2)'s head
    // assert above proves it LEFT the head string; deleting the `if !sec.connected : dsecnc` block
    // outright left both green.
    assert_eq!(notconn(&a), 1, "exactly the disconnected row carries the '(not connected)' marker");
    // v0.8.109 (V17): the counter and the real composer are ONE rule. `display_section_count`'s doc
    // claimed this pin since v0.8.108 and it did not exist — the two could drift with nothing
    // failing, and a copy decision (does the failure sentence name the display?) rides on it.
    let pin = |a: &ui::MainWindow,
               live: &[crate::support::LiveDisplay],
               colors: &std::collections::BTreeMap<String, crate::support::DisplayColor>,
               act: Option<&crate::support::DisplayIdent>| {
        use slint::Model;
        assert_eq!(
            crate::support::display_section_count(live, colors, act.map(|d| d.key.as_str())),
            a.get_display_sections().row_count(),
            "the pre-model row COUNT must equal what the composer really renders"
        );
    };
    pin(&a, &live, &colors, Some(&dell));

    // (3) THE RULING: sections are INDEPENDENT - opening a second does not close the first.
    open.borrow_mut().insert("LG".into());
    rebuild(&a, &open);
    assert_eq!(bodies(&a), 2, "this is NOT a one-open accordion (owner ruling D1)");
    assert!(row(&a, 0).expanded && row(&a, 1).expanded);

    // (4) the DISCONNECTED section IS expandable, and it is the ONLY one that offers Remove.
    open.borrow_mut().insert("EIZO".into());
    rebuild(&a, &open);
    assert_eq!(bodies(&a), 3, "a display you cannot plug in is still one you can look at (D2)");
    assert_eq!(removes(&a), 1, "...and exactly one Remove - on the disconnected section only");
    // v0.8.109 (V13): with all three bodies open, the per-section copy rules are countable.
    assert_eq!(
        scopes(&a),
        2,
        "ruling 14: every NON-active expanded section says what it applies to - and the active one \
         never does, because it is about the screen you are on"
    );
    assert_eq!(
        oscopy(&a),
        1,
        "ruling 14: the OS paragraph is present tense about the screen you are LOOKING at, so it \
         mounts in the ACTIVE section only (its Windows bytes stay pinned by windows_strings_unchanged)"
    );
    assert_eq!(autos(&a), 3, "every expanded section offers Auto-detect, aimed at its own display");
    assert_eq!(sessn(&a), 0, "none of these keys is positional, so nothing claims to be temporary");
    // …and the per-section Auto-detect label is composed in Rust and BOUNDED (V8) - including for a
    // clone-group name, which this same wave introduced and which overflows the 296 px card.
    assert_eq!(row(&a, 0).auto_label.as_str(), "Auto-detect this monitor", "the pinned active copy");
    assert_eq!(row(&a, 1).auto_label.as_str(), "Auto-detect LG UltraFine");
    {
        let mut clone_colors = colors.clone();
        clone_colors.insert(
            "MIRROR".to_string(),
            entry(1, "", "DELL S2725QS + BenQ PD2700U (mirrored)"),
        );
        crate::rebuild_display_sections(&a, &live, &clone_colors, Some(&dell), &open.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        let mirrored = {
            use slint::Model;
            (0..a.get_display_sections().row_count())
                .filter_map(|i| a.get_display_sections().row_data(i))
                .find(|r| r.key.as_str() == "MIRROR")
                .expect("the clone group keeps a row")
        };
        assert_eq!(
            mirrored.auto_label.as_str(),
            "Auto-detect this display",
            "a 37-char clone-group name falls back rather than clipping the row (V8)"
        );
        pin(&a, &live, &clone_colors, Some(&dell));
        crate::rebuild_display_sections(&a, &live, &colors, Some(&dell), &open.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
    }
    // …and a SESSION-ONLY display says so, once, and ONLY in that state (the owner's TWINS ruling).
    {
        let twin = ident("twin:cg:0000610e-0000a02d-00000000@3840,0", "DELL U2723QE");
        let mut tcolors = std::collections::BTreeMap::new();
        tcolors.insert(twin.key.clone(), entry(2, "", "DELL U2723QE"));
        let topen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&topen, Some(&dell));
        topen.borrow_mut().insert(twin.key.clone());
        crate::rebuild_display_sections(&a, &live, &tcolors, Some(&dell), &topen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert_eq!(sessn(&a), 1, "the positional key's section carries the one honest line");
        assert_eq!(notconn(&a), 1, "…and it is still an ordinary disconnected row otherwise");
    }

    // (5) THE v0.8.108 ROW - collapsing the ACTIVE section from the card's DEFAULT state, through
    //     the REAL `toggle-display-section` callback the chevron and the header row both invoke.
    //     v0.8.107 mutated a test-local set with two OTHER sections open, i.e. the one state in
    //     which the defect cannot appear, so deleting the buggy clause left that suite green.
    {
        let colors_h = colors.clone();
        let live_h = live.clone();
        let dell_h = dell.clone();
        let open_h = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeSet::new()));
        crate::reset_display_expansion(&open_h, Some(&dell_h));
        let aw = a.as_weak();
        let oh = open_h.clone();
        a.on_toggle_display_section(move |key| {
            let Some(w) = aw.upgrade() else { return };
            {
                let mut o = oh.borrow_mut();
                let k = key.to_string();
                if !o.remove(&k) {
                    o.insert(k);
                }
            }
            crate::rebuild_display_sections(
                &w,
                &live_h,
                &colors_h,
                Some(&dell_h),
                &oh.borrow(),
                &std::collections::BTreeSet::new(),
            );
        });
        crate::rebuild_display_sections(&a, &live, &colors, Some(&dell), &open_h.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert_eq!(bodies(&a), 1, "precondition: the card's normal opening state - one section open");
        a.invoke_toggle_display_section("DELL".into());
        hover(&a, 600.0, 300.0);
        assert_eq!(
            bodies(&a),
            0,
            "the active section really collapses - it was a permanently dead control in v0.8.107"
        );
        assert!(!row(&a, 0).expanded);
        assert_eq!(
            row(&a, 0).head.as_str(),
            "DELL S2725QS — sRGB",
            "...and a collapsed active row says what it is set to, like every other row (ruling 5)"
        );
        a.invoke_toggle_display_section("DELL".into());
        hover(&a, 600.0, 300.0);
        assert_eq!(bodies(&a), 1, "...and re-expands");
        assert_eq!(row(&a, 0).head.as_str(), "DELL S2725QS");
    }

    // ...and the Settings-open reset puts the card back to "the screen you are on, in full".
    crate::reset_display_expansion(&open, Some(&dell));
    rebuild(&a, &open);
    assert_eq!(bodies(&a), 1);
    assert!(row(&a, 0).expanded, "the active display starts expanded, others collapsed (D1)");

    // (6) SINGLE DISPLAY (owner ruling 8): no header row at all, and the one row is mounted open -
    //     even when the open set says otherwise, because there is no control left to re-open it.
    assert!(a.get_display_multi(), "two live displays");
    let solo: std::collections::BTreeMap<String, crate::support::DisplayColor> =
        std::collections::BTreeMap::new();
    let closed = std::cell::RefCell::new(std::collections::BTreeSet::new());
    crate::rebuild_display_sections(&a, &live[1..], &solo, Some(&dell), &closed.borrow(), &no_fail);
    hover(&a, 600.0, 300.0);
    assert_eq!(
        heads(&a),
        0,
        "a one-screen machine reads a card visually and geometrically identical to v0.8.106's - \
         same strings, same spacing, NO section chrome (v0.8.109 / V14: the render tree is not the \
         same tree, so 'byte-identical' was a claim nothing could check; THIS is the pin)"
    );
    assert_eq!(bodies(&a), 1, "...and can never end up looking at an empty card");
    assert!(row(&a, 0).expanded);
    assert_eq!(oscopy(&a), 1, "...and the single row is always the ACTIVE one, so the OS copy mounts");
    assert_eq!(autos(&a), 1);
    assert_eq!(row(&a, 0).auto_label.as_str(), "Auto-detect this monitor", "the pinned v0.8.106 label");
    pin(&a, &live[1..], &solo, Some(&dell));

    // (7) D3: the welcome card's extra line mounts only when a second display is really detected.
    crate::rebuild_display_sections(&a, &live[1..], &colors, Some(&dell), &open.borrow(), &no_fail);
    hover(&a, 600.0, 300.0);
    assert!(!a.get_display_multi(), "one display => not a word about multi-display setups");
    pin(&a, &live[1..], &colors, Some(&dell));

    // (8) the composer still answers when the enumeration answers nothing at all.
    crate::rebuild_display_sections(&a, &[], &colors, None, &open.borrow(), &no_fail);
    hover(&a, 600.0, 300.0);
    assert_eq!(heads(&a), 3, "the synthesized live row + the two remembered ones");
    assert!(row(&a, 0).active, "the live row is always first and always present");
    pin(&a, &[], &colors, None);

    // (9) v0.8.110 — THE CLONE-GROUP PHANTOM. A Win+P Duplicate group is ONE live row that OWNS
    //     every member's key; `prefer_configured_group_keys` moves the group onto whichever member
    //     the user already configured, so the ACTIVE identity can legitimately hold a key that is
    //     not the row's own `ident.key`. Asked with an EXACT key match, the composer then found no
    //     active row among the live ones and synthesized a "This display" section on top of the real
    //     mirrored row — two sections for one surface, re-minted on every single tick, and the
    //     counter agreed with it, so the copy decisions rode on it too.
    {
        let group = crate::support::LiveDisplay {
            ident: crate::support::DisplayIdent {
                key: "PATH-A".into(),
                name: "DELL S2725QS + BenQ PD2700U (mirrored)".into(),
                weak: false,
            },
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: vec!["PATH-A".into(), "PATH-B".into()],
        };
        // The window is on the mirrored surface, resolved on the CONFIGURED member's key.
        let act = crate::support::DisplayIdent {
            key: "PATH-B".into(),
            name: "DELL S2725QS + BenQ PD2700U (mirrored)".into(),
            weak: false,
        };
        let mut gcolors = std::collections::BTreeMap::new();
        gcolors.insert("PATH-B".to_string(), entry(2, "", "the configured member")); // Adobe RGB
        let gopen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&gopen, Some(&act));
        crate::rebuild_display_sections(&a, std::slice::from_ref(&group), &gcolors, Some(&act), &gopen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        use slint::Model;
        assert_eq!(
            a.get_display_sections().row_count(),
            1,
            "a mirrored pair is ONE configurable surface, so it is ONE section — never a phantom \
             'This display' row beside it that no tick can ever settle"
        );
        assert!(row(&a, 0).active, "…and that one row IS the active display");
        assert_eq!(heads(&a), 0, "…which makes it a one-row card: no section chrome (ruling 8)");
        pin(&a, &[group], &gcolors, Some(&act));
    }

    // (10) v0.8.110 — the two NEW honesty lines, mount-gated and mutually exclusive with the
    //      session-only one. A WEAK key persists (V3 restored it for exactly that reason), so it
    //      says what it is recognised BY; a CONTRADICTED entry says that the setting saved on this
    //      key belongs to a different panel of the same model.
    {
        let weakid = crate::support::DisplayIdent {
            key: "weak:00000000deadbeef".into(),
            name: "Display 1920×1080".into(),
            weak: true,
        };
        let wlive = vec![crate::support::LiveDisplay {
            ident: weakid.clone(),
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: vec![weakid.key.clone()],
        }];
        let mut wcolors = std::collections::BTreeMap::new();
        wcolors.insert(weakid.key.clone(), entry(2, "", "Display 1920×1080"));
        let wopen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&wopen, Some(&weakid));
        crate::rebuild_display_sections(&a, &wlive, &wcolors, Some(&weakid), &wopen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert!(row(&a, 0).weak, "the positional-but-persisting key is flagged for the card");
        assert_eq!(weaks(&a), 1, "…and its section carries the one honest line about what it follows");
        assert_eq!(sessn(&a), 0, "…and never the session-only one: this key DOES persist");
        assert_eq!(mismatch(&a), 0);

        // A `twin:` key is weak too — and its own line says strictly more, so exactly ONE shows.
        let twin = ident("twin:cg:0000610e-0000a02d-00000000@3840,0", "DELL U2723QE");
        let tlive = vec![crate::support::LiveDisplay {
            ident: crate::support::DisplayIdent { weak: true, ..twin.clone() },
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((3840, 0)),
            native_id: None,
            group_paths: vec![twin.key.clone()],
        }];
        let mut tcolors = std::collections::BTreeMap::new();
        tcolors.insert(twin.key.clone(), entry(2, "", "DELL U2723QE"));
        let topen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&topen, Some(&twin));
        crate::rebuild_display_sections(&a, &tlive, &tcolors, Some(&twin), &topen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert_eq!(sessn(&a), 1, "the twin's own line");
        assert_eq!(weaks(&a), 0, "…and NOT a second line about the same shape");

        // THE CONTRADICTION: a `cg:` key carries its per-unit serial, so `display_unit_id` answers
        // purely — the entry was written for panel …dead, the monitor on this key is …beef.
        let swapped = ident("cg:0000610e-0000a02d-0000beef", "DELL U2723QE");
        let slive = vec![crate::support::LiveDisplay {
            ident: swapped.clone(),
            device: Some(r"\\.\DISPLAY1".into()),
            origin: Some((0, 0)),
            native_id: None,
            group_paths: vec![swapped.key.clone()],
        }];
        let mut scolors = std::collections::BTreeMap::new();
        let mut stale = entry(4, "D:/other-panel.icc", "DELL U2723QE");
        stale.unit_id = Some("cg:0000610e-0000a02d#sn:0000dead".into());
        scolors.insert(swapped.key.clone(), stale);
        let sopen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&sopen, Some(&swapped));
        crate::rebuild_display_sections(&a, &slive, &scolors, Some(&swapped), &sopen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert!(row(&a, 0).unit_mismatch, "the card is told the entry is another panel's");
        assert_eq!(mismatch(&a), 1, "…and the section says so, once, in its own mount-gated line");
        assert_eq!(sessn(&a), 0);
        assert_eq!(weaks(&a), 0);
        // v0.8.111 (rider b): the line must also name the CONSEQUENCE of acting on it. Pinned as
        // copy, through the Text's default accessible-label.
        //
        // FALSIFIER (L28): drop the trailing clause (the shipped v0.8.110 wording) and this fails —
        // a reader is then free to assume the other panel's calibration is held in reserve behind
        // the sRGB fallback, when the first choice made here overwrites it.
        assert_eq!(
            i_slint_backend_testing::ElementHandle::find_by_accessible_label(
                &a,
                "This entry belongs to a different physical monitor of the same model — this \
                 screen is on sRGB until you set it, which replaces the setting saved here.",
            )
            .count(),
            1,
            "the contradiction line says what setting it COSTS, not just what it does now"
        );
        // …and a matching stamp says nothing at all.
        let mut ok_colors = std::collections::BTreeMap::new();
        let mut good = entry(4, "D:/this-panel.icc", "DELL U2723QE");
        good.unit_id = Some("cg:0000610e-0000a02d#sn:0000beef".into());
        ok_colors.insert(swapped.key.clone(), good);
        crate::rebuild_display_sections(&a, &slive, &ok_colors, Some(&swapped), &sopen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert_eq!(mismatch(&a), 0, "the same panel is not a contradiction");

        // ── v0.8.111 (rider c): a CONNECTED, NON-ACTIVE row with a contradicted entry. Falcon
        //    refuses that entry and runs sRGB there, so the COLLAPSED head — the whole state of the
        //    row on one line — must say sRGB, not the setting that will not apply. The stored values
        //    stay in the expanded body, beside the sentence that explains them.
        //
        //    FALSIFIER (L28): compose the head from the STORED entry (the v0.8.110 line) and the
        //    first assert reads "… — Custom: other-panel" for a screen rendering sRGB — a collapsed
        //    card advertising a calibration the app has already decided to refuse.
        let active2 = ident("PORT-1", "DELL S2725QS");
        let other = ident("cg:0000610e-0000a02d-0000beef", "DELL U2723QE");
        let rlive = vec![
            crate::support::LiveDisplay {
                ident: active2.clone(),
                device: Some(r"\\.\DISPLAY1".into()),
                origin: Some((0, 0)),
                native_id: None,
                group_paths: vec![active2.key.clone()],
            },
            crate::support::LiveDisplay {
                ident: other.clone(),
                device: Some(r"\\.\DISPLAY2".into()),
                origin: Some((3840, 0)),
                native_id: None,
                group_paths: vec![other.key.clone()],
            },
        ];
        let mut rcolors = std::collections::BTreeMap::new();
        let mut foreign = entry(4, "D:/other-panel.icc", "DELL U2723QE");
        foreign.unit_id = Some("cg:0000610e-0000a02d#sn:0000dead".into()); // a DIFFERENT panel
        rcolors.insert(other.key.clone(), foreign.clone());
        let ropen = std::cell::RefCell::new(std::collections::BTreeSet::new());
        crate::reset_display_expansion(&ropen, Some(&active2));
        crate::rebuild_display_sections(&a, &rlive, &rcolors, Some(&active2), &ropen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert!(row(&a, 1).unit_mismatch && row(&a, 1).connected && !row(&a, 1).active);
        assert_eq!(
            row(&a, 1).head.as_str(),
            "DELL U2723QE — sRGB",
            "the collapsed head names what will ACTUALLY apply, not the refused entry"
        );
        assert_eq!(
            row(&a, 1).gamut, foreign.gamut,
            "…while the expanded body still carries the stored values, where the mismatch \
             sentence sits beside them"
        );
        assert_eq!(
            row(&a, 1).custom_label.as_str(),
            crate::support::entry_custom_label(&foreign.icc_path),
            "…including the stored profile's own label"
        );
        // A matching stamp is untouched: the head still describes the entry that WILL install.
        let mut okc = std::collections::BTreeMap::new();
        let mut mine = entry(4, "D:/this-panel.icc", "DELL U2723QE");
        mine.unit_id = Some("cg:0000610e-0000a02d#sn:0000beef".into());
        okc.insert(other.key.clone(), mine);
        crate::rebuild_display_sections(&a, &rlive, &okc, Some(&active2), &ropen.borrow(), &no_fail);
        hover(&a, 600.0, 300.0);
        assert_eq!(
            row(&a, 1).head.as_str(),
            "DELL U2723QE — Custom: this-panel",
            "BYTE-PIN: no contradiction ⇒ the head is exactly the v0.8.110 line"
        );
    }
}

/// v0.8.111 (rider a): the two colour HANDLERS must answer "is this the active display's
/// section?" the same way the COMPOSER does, or a Win+P clone group edits config on the very row
/// the card labels "This display".
///
/// FALSIFIER (L28): revert `is_active_section` to `active_key == Some(key)` and the clone-group
/// row fails — which is exactly the shipped v0.8.110 handler: the composer paints the group's row
/// active (it asks with `LiveDisplay::owns`), the handler disagrees because the stale active
/// identity holds a DIFFERENT member's key, and the click writes a config entry instead of
/// installing a profile. Make it skip the exact-key short circuit and the no-enumeration row
/// fails: a single-display machine whose walk returned nothing would lose the active branch
/// entirely. Drop the empty-key case and the synthesized single-display section stops being
/// active, which is the only section that machine has.
#[test]
fn the_colour_handlers_ask_the_composer_s_ownership_question() {
    use crate::support::{is_active_section, DisplayIdent, LiveDisplay};
    let mk = |key: &str, group: &[&str]| LiveDisplay {
        ident: DisplayIdent {
            key: key.to_string(),
            name: "DELL U2723QE".into(),
            weak: false,
        },
        device: None,
        origin: None,
        native_id: None,
        group_paths: group.iter().map(|s| s.to_string()).collect(),
    };
    // A Win+P Duplicate group: ONE configurable surface, keyed on PATH-A, driving both panels.
    let live = vec![mk("PATH-A", &["PATH-A", "PATH-B"]), mk("OTHER", &["OTHER"])];

    // THE DIVERGENCE the rider closes: the section is keyed PATH-A (what the composer emitted),
    // the active identity still holds PATH-B (the member it was resolved to before the group was
    // re-keyed). Same physical surface; the window IS on it.
    assert!(
        is_active_section(&live, Some("PATH-B"), "PATH-A"),
        "one live row owns both keys ⇒ this IS the active display's section"
    );
    assert!(is_active_section(&live, Some("PATH-A"), "PATH-B"), "…and symmetrically");

    // Everything the old test said stays true.
    assert!(is_active_section(&live, Some("PATH-A"), "PATH-A"), "the exact match, unchanged");
    assert!(
        is_active_section(&[], Some("PATH-A"), "PATH-A"),
        "the exact match short-circuits: no enumeration is still an answer"
    );
    assert!(is_active_section(&live, Some("PATH-A"), ""), "the synthesized single-display section");
    assert!(is_active_section(&[], None, ""), "…even with no active identity at all");
    assert!(
        !is_active_section(&live, Some("PATH-A"), "OTHER"),
        "a genuinely different display is NOT the active section — the whole point of the test"
    );
    assert!(!is_active_section(&live, None, "PATH-A"), "no active identity ⇒ no active section");
    assert!(
        !is_active_section(&live, Some("PATH-A"), "UNPLUGGED"),
        "a disconnected key belongs to no live row, so it can never be the active one"
    );
}

/// v0.8.110 (the owner's TWINS ruling, SECOND HALF): a saved colour setting NEVER installs on a
/// different physical panel — and the v0.8.109 per-unit id, which guarded ADOPTION only, now guards
/// the KEY as well.
///
/// The door v0.8.109 left open: a Windows display key is PORT-scoped (`monitorDevicePath`'s middle
/// field is the PnP device instance, i.e. the adapter output), so unplugging two identical monitors
/// and swapping their CABLES hands each panel the other's key — and with it the other's calibrated
/// profile — with adoption never consulted at all, because both keys are present in both the map and
/// the enumeration. The exactly-one-orphan guard cannot see this; only the stored id can.
///
/// Written on `cg:` keys because macOS carries the serial IN the key, so `display_unit_id` is pure
/// here and the row runs identically on both trunks (the Windows read is a registry lookup keyed off
/// the same parse, pinned separately in display_colour_profiles_tests.rs).
///
/// FALSIFIERS (L28): drop the `display_entry_unit_conflict` gate in `apply_active_display` and block
/// (1) fails at gamut 4 with the other panel's profile path — the photographer judging colour through
/// a monitor he is not looking at, then re-saving it under this key; make the conflict rule fire on a
/// stored `None` and block (2) fails, which would drop EVERY upgrading install's calibration on the
/// first launch; make it fire on a live `None` and block (2)'s second half fails, which would do the
/// same to every monitor whose EDID carries no serial; drop the backfill and block (2)'s stamp assert
/// fails, so a cable swap would stay undetectable forever; drop the name-refresh guard and block (1)
/// fails on the entry's stored id, laundered to this panel's.
#[test]
fn a_saved_setting_never_installs_on_a_different_panel() {
    let a = boot();
    let seen = stub_gamut_chokepoint(&a);
    // The SAME key — the port. Two different panels have sat on it.
    let key = "cg:0000610e-0000a02d-0000beef";
    let here = ident(key, "DELL U2723QE");
    let unit_here = crate::support::display_unit_id(key).expect("a cg: key carries its own serial");
    assert_eq!(unit_here, "cg:0000610e-0000a02d#sn:0000beef");

    // (1) THE CONTRADICTION: the entry on this key was written for panel …dead.
    let rig = DisplayRig::new();
    rig.migrated.set(true);
    let mut stale = entry(4, "D:/profiles/other-panel.icc", "DELL U2723QE");
    stale.unit_id = Some("cg:0000610e-0000a02d#sn:0000dead".into());
    rig.colors.borrow_mut().insert(key.to_string(), stale.clone());
    a.set_output_gamut(2); // Adobe RGB — NON-sRGB, so the refusal cannot hide in an identity
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    a.set_custom_icc_failed(false);
    assert!(rig.apply(&a, &here), "falling back to sRGB IS a change from Adobe RGB");
    assert_eq!(
        a.get_output_gamut(),
        0,
        "the other panel's calibration must NOT install — an unconfigured screen is recoverable, a \
         screen judged through the wrong monitor's profile is not"
    );
    assert_eq!(a.get_custom_icc_path().as_str(), "", "…nor its profile path");
    assert_eq!(seen.borrow().as_slice(), [0], "…and it went through the chokepoint, once");
    assert_eq!(
        rig.colors.borrow()[key],
        stale,
        "…and the OTHER panel's entry is left exactly as it was — not renamed, not re-stamped, not \
         deleted: laundering the stored id would erase the only evidence of the swap"
    );

    // (2) THE PRE-v0.8.110 ENTRY: no stored id at all. It installs — refusing here would drop every
    //     upgrading install's calibration on its first launch — and the write STAMPS it.
    let rig2 = DisplayRig::new();
    rig2.migrated.set(true);
    rig2.colors.borrow_mut().insert(key.to_string(), entry(3, "", "DELL U2723QE")); // Rec.2020
    assert!(rig2.colors.borrow()[key].unit_id.is_none(), "precondition: an upgrading entry");
    a.set_output_gamut(0);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(rig2.apply(&a, &here));
    assert_eq!(a.get_output_gamut(), 3, "an un-stamped entry is not a contradiction — it installs");
    assert_eq!(
        rig2.colors.borrow()[key].unit_id.as_deref(),
        Some(unit_here.as_str()),
        "…and is BACKFILLED, so the next cable swap is detectable instead of silent"
    );
    // A live display that cannot supply an id is not a contradiction either ("not proven the same"
    // is not "proven different") — a weak key has no hardware half at all.
    let anon = ident("weak:00000000deadbeef", "Display 1920×1080");
    assert!(crate::support::display_unit_id(&anon.key).is_none());
    let rig3 = DisplayRig::new();
    rig3.migrated.set(true);
    let mut stamped = entry(2, "", "Display 1920×1080"); // Adobe RGB
    stamped.unit_id = Some("cg:0000610e-0000a02d#sn:0000dead".into());
    rig3.colors.borrow_mut().insert(anon.key.clone(), stamped);
    a.set_output_gamut(0);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(rig3.apply(&a, &anon));
    assert_eq!(a.get_output_gamut(), 2, "an unreadable live id refuses nothing — it only knows less");

    // (3) THE SAME PANEL, stamped and matching: an ordinary install, and the stamp stands.
    let rig4 = DisplayRig::new();
    rig4.migrated.set(true);
    let mut mine = entry(3, "", "DELL U2723QE"); // Rec.2020
    mine.unit_id = Some(unit_here.clone());
    rig4.colors.borrow_mut().insert(key.to_string(), mine);
    a.set_output_gamut(0);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(rig4.apply(&a, &here));
    assert_eq!(a.get_output_gamut(), 3, "this panel's own setting installs, as it always did");
    assert_eq!(rig4.colors.borrow()[key].unit_id.as_deref(), Some(unit_here.as_str()));
}

/// v0.8.110: ONE EVENT, ONE TOAST — a re-docking that is BOTH an adoption and a move.
///
/// v0.8.109 (V2) moved the adoption toast after the install verdict so it could stop claiming
/// "applied" for a display nothing installs for. It left the other half open: when the adopted
/// display IS the one the window just landed on, `apply_active_display` has already raised the D4
/// switch toast naming that screen and that setting, and `toast_adoptions` then said the same thing
/// again in different words. Two notices, one event — the exact shape the failure arm has guarded
/// against since v0.8.107 ("The failure arm already pushed its own (louder) warning, so this would be
/// the second toast about one event — skip it there").
///
/// FALSIFIERS (L28): drop the `switch_toasted` term in `toast_adoptions` and block (1) fails at two
/// toasts; make `apply_active_display` set the flag unconditionally (rather than only where it really
/// pushes) and block (2) fails — a genuine adoption onto a display that did NOT move would go
/// unannounced, which is the whole reason ruling 18 gave adoption a toast at all.
#[test]
fn an_adoption_that_coincides_with_a_move_says_one_sentence() {
    let a = boot();
    let _seen = stub_gamut_chokepoint(&a);
    let dell = ident("DELL", "DELL S2725QS");
    let lg = ident("LG", "LG UltraFine");
    let rig = DisplayRig::new();
    rig.migrated.set(true);
    rig.colors.borrow_mut().insert(dell.key.clone(), entry(3, "", "DELL S2725QS")); // Rec.2020
    rig.colors.borrow_mut().insert(lg.key.clone(), entry(2, "", "LG UltraFine")); // Adobe RGB
    a.set_output_gamut(0);
    a.set_custom_icc_path("".into());
    a.set_custom_icc_hold_gamut(-1);
    assert!(rig.apply(&a, &dell), "the boot resolve — silent (ruling 12)");
    assert!(rig.toasts().is_empty());
    assert!(!rig.switch_toasted.get(), "…so nothing was said about it");

    // (1) the MOVE: the window lands on the LG, whose entry was adopted in this very pass.
    let adopted = vec![crate::Adopted {
        key: lg.key.clone(),
        name: "LG UltraFine".into(),
        chip: "Adobe RGB".into(),
    }];
    assert!(rig.apply(&a, &lg), "a real switch");
    assert!(rig.switch_toasted.get(), "…which the D4 toast has already described");
    crate::toast_adoptions(&a, &adopted, &rig.active, &rig.notif, rig.switch_toasted.get());
    assert_eq!(
        rig.toasts().as_slice(),
        ["Colour: LG UltraFine — Adobe RGB"],
        "one event, ONE sentence — the adoption must not restate the move in different words: {:?}",
        rig.toasts()
    );

    // (2) the POSITIVE CONTROL: an adoption of a display the window did NOT move to still speaks —
    //     it is the only notice that event produces.
    rig.notif.borrow_mut().clear();
    assert!(!rig.apply(&a, &lg), "re-resolving the same display changes nothing");
    assert!(!rig.switch_toasted.get(), "…and says nothing");
    let elsewhere = vec![crate::Adopted {
        key: dell.key.clone(),
        name: "DELL S2725QS".into(),
        chip: "Rec.2020".into(),
    }];
    crate::toast_adoptions(&a, &elsewhere, &rig.active, &rig.notif, rig.switch_toasted.get());
    assert_eq!(
        rig.toasts().as_slice(),
        ["DELL S2725QS is set to Rec.2020 — adjust in Settings if needed."],
        "a non-active adoption is still announced, in the words V2 gave it: {:?}",
        rig.toasts()
    );
}

/// v0.8.109 (V13b): THE FORGET-A-DISPLAY CONFIRM, on the real card and the real modal.
///
/// v0.8.108 routed the destructive Remove through the house confirm grammar and shipped it with no
/// coverage at all: the whole file contained no reference to `display-del-confirm`, so a Remove pill
/// wired straight back to `remove-display` would still have passed `removes(&a) == 1`, and "Enter
/// never destroys" was an unverified claim about a destructive control.
///
/// The window is 1200x9000 because the rig's element finder honours `ItemRc::is_visible`: a row
/// scrolled out of the Settings Flickable's viewport reports ZERO matches (v0.8.96-audit).
///
/// FALSIFIERS (L28): wire the Remove pill straight to `remove-display` and block (1) fails - one
/// click would irreversibly forget a hand-calibrated profile path, pixel-adjacent to the benign
/// "Load profile…"; make Enter CONFIRM instead of cancel and block (3) fails, which is the house
/// "Enter never destroys" rule this popup was given to inherit; drop `display-del-confirm` from
/// `modal-open` (V6) and block (2) fails - the destructive confirm would sit on screen while F11,
/// Ctrl+Z/Y/C and every nav key went live behind it, reachable because the title-bar Settings button
/// can close the parent that supplies the guard from OUTSIDE the scrim; drop the `changed
/// settings-open` teardown and block (5) fails; drop `rebuild_display_sections`' re-assertion of the
/// mount gate and block (6) fails, so a display re-plugged while the modal is up would be forgotten
/// by a confirm the card no longer offers (V7).
#[test]
fn forgetting_a_display_takes_a_confirmation_and_enter_never_destroys() {
    let a = boot();
    a.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    a.set_settings_open(true);
    let fired: std::rc::Rc<std::cell::RefCell<Vec<String>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let f = fired.clone();
        a.on_remove_display(move |k| f.borrow_mut().push(k.to_string()));
    }
    let dell = ident("DELL", "DELL S2725QS");
    let live = vec![crate::support::LiveDisplay {
        ident: dell.clone(),
        device: Some(r"\\.\DISPLAY1".into()),
        origin: Some((0, 0)),
        native_id: None,
        group_paths: vec!["DELL".into()],
    }];
    let mut colors = std::collections::BTreeMap::new();
    colors.insert("EIZO".to_string(), entry(4, "D:/eizo.icc", "Studio EIZO"));
    let no_fail: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let open = std::cell::RefCell::new(std::collections::BTreeSet::new());
    crate::reset_display_expansion(&open, Some(&dell));
    open.borrow_mut().insert("EIZO".into()); // the disconnected section, expanded
    let rebuild = |a: &ui::MainWindow| {
        crate::rebuild_display_sections(a, &live, &colors, Some(&dell), &open.borrow(), &no_fail);
        hover(a, 600.0, 300.0);
    };
    rebuild(&a);
    let rm = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::dsecrm")
            .next()
            .expect("the disconnected section's Remove pill")
    };
    let press = |a: &ui::MainWindow, e: i_slint_backend_testing::ElementHandle| {
        let (p, s) = (e.absolute_position(), e.size());
        click(
            a,
            p.x + s.width / 2.0,
            p.y + s.height / 2.0,
            i_slint_core::items::PointerEventButton::Left,
        );
    };

    // (1) the pill RAISES the confirm - it does not remove.
    press(&a, rm(&a));
    assert!(a.get_display_del_confirm(), "Remove opens the house confirm popup, not the deletion");
    assert_eq!(a.get_display_del_key().as_str(), "EIZO", "…about the section it was clicked in");
    assert_eq!(a.get_display_del_name().as_str(), "Studio EIZO");
    assert!(fired.borrow().is_empty(), "NOTHING is forgotten until the confirm is answered");

    // (2) V6: while it is up it is a MODAL - every gated shortcut behind it stays inert.
    assert!(a.get_modal_open(), "a destructive confirm must register in `modal-open`");

    // (3) Esc cancels, Enter cancels. Both, innermost, without destroying anything.
    key(&a, slint::platform::Key::Escape);
    assert!(!a.get_display_del_confirm(), "Esc dismisses the innermost popup");
    assert!(fired.borrow().is_empty());
    press(&a, rm(&a));
    assert!(a.get_display_del_confirm());
    key(&a, slint::platform::Key::Return);
    assert!(!a.get_display_del_confirm(), "…and so does Enter: Enter NEVER destroys");
    assert!(fired.borrow().is_empty(), "a stray Enter must never forget a calibrated display");

    // (4) …and the confirm's own destructive button fires it, exactly once.
    press(&a, rm(&a));
    // The popup's second button (its row is the shared `DialogButtons`, inside the dialog's mount `ddhost`).
    let del = crate::test_rig::find(&a, "MainWindow::ddhost / DialogButtons::btn")
        .into_iter()
        .nth(1)
        .expect("the popup's Forget display button");
    assert!(
        del.query_descendants().match_predicate(|e| e.accessible_label().as_deref() == Some("Forget display")).find_first().is_some(),
        "…the one that says Forget display"
    );
    press(&a, del);
    assert_eq!(fired.borrow().as_slice(), ["EIZO"], "one confirmed click, one removal");
    assert!(!a.get_display_del_confirm(), "…and the popup closes with it");

    // (5) V6: it is panel state, torn down with the panel it was launched from - it can never
    //     outlive the Settings sheet and strand a scrim over a live app.
    press(&a, rm(&a));
    assert!(a.get_display_del_confirm());
    a.set_settings_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!a.get_display_del_confirm(), "closing Settings tears the transient confirm down");

    // (6) V7: the section can stop being disconnected WHILE the modal is up (the tick rebuilds this
    //     model on every topology change). The composer re-asserts the card's own `!connected &&
    //     !active` mount gate, so the confirm cannot outlive the row it is about.
    a.set_settings_open(true);
    rebuild(&a);
    press(&a, rm(&a));
    assert!(a.get_display_del_confirm());
    let replugged = vec![
        live[0].clone(),
        crate::support::LiveDisplay {
            ident: ident("EIZO", "Studio EIZO"),
            device: Some(r"\\.\DISPLAY2".into()),
            origin: Some((3840, 0)),
            native_id: None,
            group_paths: vec!["EIZO".into()],
        },
    ];
    crate::rebuild_display_sections(&a, &replugged, &colors, Some(&dell), &open.borrow(), &no_fail);
    hover(&a, 600.0, 300.0);
    assert!(
        !a.get_display_del_confirm(),
        "a display that is plugged in again has nothing to forget — the modal goes with its row"
    );
    assert_eq!(fired.borrow().len(), 1, "…and nothing extra was destroyed on the way");
}

/// v0.8.108 (audit): THE SCALAR MIRROR - `sync_active_display_entry` and the `switching`
/// suppression that protects it. The round's only new persistence writer shipped with zero coverage
/// on either trunk, and the rig's `switching` field was write-only.
///
/// The mirror is what every colour route writes through: a chip click, the file picker, auto-detect
/// and the boot restore all end at `set_output_gamut`, and that chokepoint copies the live scalars
/// into the ACTIVE display's entry - so no route has to know which display is live. During a display
/// SWITCH the direction reverses (the entry is the source), and the session's temporary sRGB
/// fallback must never be mirrored back over a held Custom selection.
///
/// The chokepoint body here is HARNESS: production also drops every developed cache, bumps
/// `det_epoch` and re-derives the chrome, none of which exists under the testing backend. Its
/// `if !switching` guard is restated verbatim from `main()`'s registration, and what this row proves
/// is the half that lives in production code.
///
/// FALSIFIERS (L28): delete `apply_active_display`'s `switching.set(true)` (or its `set(false)`) and
/// block (3) fails - the projector's calibrated path is rewritten to sRGB/"" and the next periodic
/// save loses it forever, which is the v0.8.100 data loss, per display; make `is_default` stop
/// removing and block (2) fails, so every screen ever set back to plain sRGB would persist an entry;
/// mirror `get_output_gamut()` instead of `persisted_output_gamut(...)` and block (4) fails.
#[test]
fn the_scalar_mirror_is_written_at_the_chokepoint_and_suppressed_during_a_switch() {
    let a = boot();
    let colors: std::rc::Rc<
        std::cell::RefCell<std::collections::BTreeMap<String, crate::support::DisplayColor>>,
    > = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::new()));
    let active: std::rc::Rc<std::cell::RefCell<Option<crate::support::DisplayIdent>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let switching = std::rc::Rc::new(std::cell::Cell::new(false));
    let open = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let failed = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let notif: std::rc::Rc<std::cell::RefCell<Vec<crate::NotifEntry>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let migrated = std::cell::Cell::new(true); // this install migrated long ago
    {
        let w = a.as_weak();
        let c = colors.clone();
        let ac = active.clone();
        let sw = switching.clone();
        a.on_set_output_gamut(move |g| {
            let Some(app) = w.upgrade() else { return };
            app.set_output_gamut(g);
            if !sw.get() {
                crate::sync_active_display_entry(&app, &c, &ac);
            }
        });
    }
    let dell = ident("DELL", "DELL S2725QS");
    let proj = ident("PROJ", "Boardroom projector");
    *active.borrow_mut() = Some(dell.clone());

    // (1) a chip click on the ACTIVE display writes that display's entry, through the chokepoint.
    a.set_custom_icc_hold_gamut(-1);
    a.set_custom_icc_path("".into());
    a.invoke_set_output_gamut(2); // Adobe RGB - NON-sRGB, so an identity bug cannot hide
    assert_eq!(colors.borrow()[&dell.key].gamut, 2, "the live scalars mirror into the active entry");
    assert_eq!(colors.borrow()[&dell.key].name, "DELL S2725QS", "...named from the live identity");

    // (2) back to plain sRGB with no profile = the entry is GONE (design D2's forget affordance).
    a.invoke_set_output_gamut(0);
    assert!(
        colors.borrow().is_empty(),
        "only non-default entries persist - else every screen ever touched would live on disk"
    );

    // (3) THE SUPPRESSION. The projector's remembered profile is not mountable, so the switch
    //     installs the sRGB FALLBACK - and must not write that fallback back over the entry.
    colors
        .borrow_mut()
        .insert(proj.key.clone(), entry(4, "Z:/not-mounted/proj.icc", "Boardroom projector"));
    let changed = crate::apply_active_display(
        &a,
        Some(proj.clone()),
        &Default::default(),
        &colors,
        &active,
        &open,
        &switching,
        &notif,
        &migrated,
        &failed,
        true,
        &std::cell::Cell::new(false),
    );
    assert!(changed, "a different display's configuration IS a switch");
    assert_eq!(a.get_output_gamut(), 0, "the SESSION renders the sRGB fallback");
    assert_eq!(
        colors.borrow()[&proj.key].gamut,
        4,
        "...while the ENTRY keeps the Custom selection the photographer made"
    );
    assert_eq!(
        colors.borrow()[&proj.key].icc_path,
        "Z:/not-mounted/proj.icc",
        "...and the path, so re-mounting the volume restores the setup"
    );
    assert!(!switching.get(), "the suppression is scoped to the install, not latched");

    // (4) after the switch, an ordinary click mirrors again - and mirrors the PERSISTED number (the
    //     hold), not the session's fallback, or the boot-failure case demotes the entry to sRGB.
    assert_eq!(a.get_custom_icc_hold_gamut(), 4, "the per-entry hold is armed by the failed install");
    a.invoke_set_output_gamut(0);
    assert_eq!(
        colors.borrow()[&proj.key].gamut,
        4,
        "the mirror records what the FILE should say, not what this session had to render"
    );
}

/// The bake key's own contract (`support::cm_bake_key_of`): never 0 for a real gamut, distinct per
/// gamut, and — for Custom ONLY — sensitive to the installed profile's generation, so re-loading a
/// re-calibrated .icc invalidates every CPU-baked surface even though the settings index never moved.
///
/// FALSIFIER: fold `prof_gen` in for every gamut and the "a profile reload does not churn the named
/// gamuts" row fails; drop the +2 and sRGB (index 0) collides with the "nothing baked" sentinel.
#[test]
fn cm_bake_key_distinguishes_gamuts_and_custom_profile_reloads() {
    use crate::support::cm_bake_key_of;
    let keys: Vec<u64> = (0..=6).map(|g| cm_bake_key_of(g, 7)).collect();
    for (i, k) in keys.iter().enumerate() {
        assert_ne!(*k, 0, "gamut {i} must never produce the 'nothing baked' sentinel");
    }
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), keys.len(), "every gamut needs its own key: {keys:?}");
    // Custom (4) tracks the profile generation…
    assert_ne!(cm_bake_key_of(4, 7), cm_bake_key_of(4, 8), "a profile reload must invalidate Custom");
    assert_ne!(cm_bake_key_of(4, 0), cm_bake_key_of(4, 1), "…including the very first install");
    // …and no other gamut does (a reload while on sRGB must not churn the preview).
    for g in [0, 1, 2, 3, 5, 6] {
        assert_eq!(cm_bake_key_of(g, 7), cm_bake_key_of(g, 99), "gamut {g} must ignore prof_gen");
    }
}

// ───── v0.8.100 / design-sweep O31 = A4: a boot-unavailable custom profile is honest, not lossy ─────

/// The whole A4 contract on the real window + the real `build_settings`: a remembered custom output
/// profile that fails to install at boot must (a) KEEP its path in the settings file, (b) keep the
/// Custom SELECTION so the next launch's retry restores the setup, (c) leave the session on the sRGB
/// fallback, and (d) leave the card able to state the truth. Pre-v0.8.100 the app cleared the path
/// property, so the next periodic save wiped the setting off disk permanently — and said nothing.
///
/// v0.8.104 (Round-A C8) MAKES THE FALSIFIERS TRUE. v0.8.100's version hand-wrote the four `set_*`
/// calls itself, so it never executed `main()`'s restore arm at all: deleting the
/// `set_custom_icc_path` line — the line that IS the data-loss fix — left the whole suite green while
/// the doc-comment claimed the opposite. The arm is now `crate::custom_icc_boot_apply`, and this test
/// CALLS it. The v0.8.100 `unchanged!` macro is gone too: it re-read 17 fields from app properties
/// the test never touched between the two saves, so it could not fail for ANY implementation — the
/// tautology class the codebase already names at platform.rs:89. A whole-record compare replaces it,
/// with the genuinely process-global fields excluded BY NAME.
///
/// FALSIFIERS (L28): delete `custom_icc_boot_apply`'s `set_custom_icc_path` and the `custom_icc_path`
/// assert fails on the empty string; delete its hold-gamut write and the `output_gamut` assert fails
/// at 0; drop `custom_icc_failed`/`custom_icc_warn` and the card rows fail; make the hold survive an
/// explicit pick and the last block fails; move ANY unrelated field's write into the failure arm and
/// the whole-record compare fails, printing both records. Widen the exclusion list until it hides a
/// real app property and the anti-vacuity probe below fails.
#[test]
fn custom_icc_boot_failure_keeps_the_path_and_the_selection() {
    use std::collections::HashMap;
    let a = boot();
    let km: HashMap<String, String> = HashMap::new();
    // v0.8.107: the per-display map rides INSIDE the compared record (it is a `build_settings`
    // argument, not a process-global), so the failure arm cannot move it unnoticed.
    let display_colors: std::collections::BTreeMap<String, crate::support::DisplayColor> =
        [(
            r"\\?\DISPLAY#DELA1D5".to_string(),
            crate::support::DisplayColor {
                gamut: 3, // Rec.2020 — NON-sRGB, so an identity bug cannot hide in the record
                icc_path: String::new(),
                name: "DELL S2725QS".to_string(),
                weak: false,
                auto_srgb: false,
                icc_description: String::new(),
                unit_id: Some("edid:DELA1D5#sn:CN0ABC".to_string()),
            },
        )]
        .into_iter()
        .collect();
    let save = |a: &ui::MainWindow| {
        crate::support::build_settings(
            a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[], &display_colors,
            true,
            crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
        )
    };
    // A whole-record view with the fields that ride PROCESS-GLOBAL live sources removed BY NAME.
    // `build_settings` reads five statics that a CONCURRENT test in this binary can move between the
    // two saves — `gpu_memo_snapshot` (3 fields), `win_geom_snapshot`, `bench_lat_snapshot` (2) and
    // `assoc_prev_snapshot` (9) — and none of them is what the A4 failure arm touches. Every REMAINING
    // field is app-property-sourced and deterministic, so it is compared, and the exclusion list is
    // exactly the set of non-app-property sources in `build_settings` rather than a convenience.
    let record = |s: &crate::support::Settings| -> serde_json::Value {
        let mut v = serde_json::to_value(s).expect("Settings serializes");
        if let Some(o) = v.as_object_mut() {
            for k in [
                "gpu_backend",
                "gpu_adapter",
                "gpu_backend_timings",
                "win_geom",
                "bench_sub_lat_ms",
                "bench_super_lat_ms",
            ] {
                o.remove(k);
            }
            let keys: Vec<String> =
                o.keys().filter(|k| k.starts_with("assoc_prev_default_")).cloned().collect();
            for k in keys {
                o.remove(&k);
            }
        }
        v
    };
    // …and the exclusion list must not be silently over-broad: whatever it removes, a record with a
    // MOVED app-property field must still fail the compare. Proven right here, once. (v0.8.105 /
    // W17: the wave claimed "a whole-record compare + an anti-vacuity probe" and shipped the probe
    // on the branch only, so main's C8 gate was the weaker of the two with no way to tell — main
    // has it now, and this is the block it was ported from.)
    {
        let probe_a = save(&a);
        a.set_out_long(a.get_out_long() + 7);
        let probe_b = save(&a);
        a.set_out_long(a.get_out_long() - 7);
        assert_ne!(record(&probe_a), record(&probe_b), "the record compare must be able to fail");
    }

    // Baseline: a healthy Custom session persists exactly what is live.
    a.set_custom_icc_path("D:/profiles/Dell_S2725QS.icc".into());
    a.set_output_gamut(4);
    let healthy = save(&a);
    assert_eq!(healthy.output_gamut, 4);
    assert_eq!(healthy.custom_icc_path, "D:/profiles/Dell_S2725QS.icc");

    // Now the boot-failure state — through THE PRODUCTION ARM, not a restatement of it. This is the
    // one call `main()` makes; every property it writes is under test from here down.
    a.set_custom_icc_path("".into()); // prove the arm RE-WRITES the path (the data-loss line)
    a.set_output_gamut(2);
    a.set_custom_icc_hold_gamut(-1);
    let (session, warn) = crate::custom_icc_boot_apply(&a, 4, "D:/profiles/Dell_S2725QS.icc", "");
    assert_eq!(session, 0, "a Custom session falls back to sRGB — for the SESSION");
    assert!(warn.contains("Dell_S2725QS.icc"), "the notice must name the file: {warn}");
    assert!(warn.contains("next launch"), "…and say the retry is the next launch: {warn}");
    assert!(!warn.contains("D:/profiles"), "…by NAME, not a wall of path: {warn}");
    assert_eq!(
        a.get_custom_icc_path().as_str(),
        "D:/profiles/Dell_S2725QS.icc",
        "the arm itself must write the path back — this is the data-loss fix, and it is now executed"
    );
    assert!(a.get_custom_icc_failed(), "the arm arms the card's failure state");
    assert_eq!(a.get_custom_icc_warn().as_str(), warn, "…with the same sentence it returned");
    assert_eq!(a.get_custom_icc_hold_gamut(), 4, "…and holds the Custom selection for the save");
    a.set_output_gamut(session); // main() does this with the returned value

    let after = save(&a);
    assert_eq!(
        after.custom_icc_path, "D:/profiles/Dell_S2725QS.icc",
        "the remembered path MUST survive a load failure — this is the data-loss arm"
    );
    assert_eq!(after.output_gamut, 4, "…and so must the Custom selection, or the retry restores nothing");
    // Field-level: nothing ELSE about the persisted record moved because of the failure.
    assert_eq!(record(&healthy), record(&after), "the failure arm moved an unrelated settings field");

    // The SESSION really is on sRGB while the file says Custom — the two are allowed to disagree
    // precisely here, and the card is what closes the gap for the user.
    assert_eq!(a.get_output_gamut(), 0, "the live session renders sRGB");
    assert!(a.get_custom_icc_failed(), "…and the card knows to say why");
    assert!(!a.get_custom_icc_warn().is_empty());

    // ── v0.8.104 (Round-A C10): clicking the ALREADY-LIT chip must not destroy the selection ──
    // In this exact state the live gamut is sRGB (0) and the hold is 4, so the sRGB chip is the LIT
    // one. Clicking it is visually inert; unconditionally clearing the hold made that inert click
    // persist output_gamut = 0 and lose the remembered Custom profile for good.
    assert!(
        !crate::gamut_pick_clears_hold(a.get_output_gamut(), 0),
        "a no-op click on the lit chip must NOT clear the hold"
    );
    assert_eq!(save(&a).output_gamut, 4, "…so the remembered Custom selection survives it");
    // Every INTENDED clear still fires: a different chip, and arm_custom_icc's success (g == 4 while
    // the live gamut is 0), are both real changes.
    assert!(crate::gamut_pick_clears_hold(0, 1), "a genuine pick supersedes the hold");
    assert!(crate::gamut_pick_clears_hold(0, 4), "…including arm_custom_icc's re-entry at Custom");
    assert!(!crate::gamut_pick_clears_hold(4, 4), "…and a profile RELOAD under Custom is not a change");

    // An EXPLICIT pick supersedes the hold: from here on the file records the real choice.
    a.set_custom_icc_hold_gamut(-1); // what on_set_output_gamut does on a real change
    a.set_output_gamut(1);
    assert_eq!(save(&a).output_gamut, 1, "a deliberate gamut choice always wins over the hold");
    assert_eq!(
        save(&a).custom_icc_path,
        "D:/profiles/Dell_S2725QS.icc",
        "…and still never costs the remembered path"
    );
}

/// The notice's own wording, per persisted gamut. Only a session that was ACTUALLY going to render
/// through the profile may claim the colour changed; a saved-but-inactive profile gets the quieter
/// sentence. Both name the file; neither is a modal, a retry button, or an error.
///
/// v0.8.104 (Round-A C12): the sentence is the FACT ONLY. It used to end "…or load it again below"
/// on all three surfaces, and "below" exists on exactly one of them — the toast (the surface every
/// affected user sees) carried no route at all, and the welcome card's only picker is ABOVE it. Each
/// surface appends its own clause now; the toast gets an "Open Settings" pill instead.
///
/// v0.8.104 (Round-A C14): a profile FALCON named gets a role phrase. On Windows the filename is the
/// profile's real name and quoting it is right; the macOS auto-detect arm always writes the same
/// app-internal artifact name, and quoting THAT at the photographer identifies nothing.
///
/// v0.8.105 (W13): the fn also returns the is-auto-detect-artifact PREDICATE, so the Settings card's
/// direction is state-derived like the rest of the C12 split instead of always saying "below".
///
/// FALSIFIERS (L28): collapse the two gamut arms into one string and the "showing sRGB" row fails for
/// gamut 2; re-add any directional clause and the no-direction rows fail; drop the artifact-name
/// special case and the auto-detect rows fail on the literal filename AND the W13 predicate rows
/// fail; hard-code the predicate to `true`/`false` and the last block fails either way.
#[test]
fn custom_icc_failure_notice_matches_the_state() {
    let (g_custom, w_custom, auto_custom) = crate::custom_icc_failure_state(4, "/Users/ab/Library/x/Dell.icc", "");
    assert_eq!(g_custom, 0);
    assert!(w_custom.contains("showing sRGB"), "the active-profile case must say what it shows now");
    assert!(w_custom.contains("Dell.icc"));

    // A saved profile while another gamut is selected: the session's colour is UNCHANGED, so the
    // line must not claim a fallback happened.
    let (g_adobe, w_adobe, _) = crate::custom_icc_failure_state(2, "/Users/ab/Library/x/Dell.icc", "");
    assert_eq!(g_adobe, 2, "a non-Custom session keeps its gamut — nothing fell back");
    assert!(!w_adobe.contains("showing sRGB"), "…so it must not say it did: {w_adobe}");
    assert!(w_adobe.contains("Dell.icc") && w_adobe.contains("next launch"));

    // A pathological path still yields a usable name rather than an empty quote.
    let (_, w_bare, auto_bare) = crate::custom_icc_failure_state(4, "monitor.icm", "");
    assert!(w_bare.contains("monitor.icm"));

    // ── C12: the shared sentence carries NO direction — each surface supplies its own ──
    for w in [&w_custom, &w_adobe, &w_bare] {
        assert!(!w.contains("below"), "the shared fact must not point at a 'below' that may not exist: {w}");
        assert!(!w.contains("Auto-detect"), "…nor at a control this surface may not have: {w}");
        assert!(!w.contains("Settings"), "…nor name a route: the toast's pill is the route: {w}");
    }

    // ── C14: the app's OWN auto-detect artifact is a role, never a filename ──
    let mac = format!("/Users/ab/Library/Application Support/Falcon/{}", crate::support::AUTO_DETECT_ICC_NAME);
    let (_, w_auto, auto_flag) = crate::custom_icc_failure_state(4, &mac, "");
    assert!(
        !w_auto.contains(crate::support::AUTO_DETECT_ICC_NAME),
        "an app-internal filename must never be quoted back at the photographer: {w_auto}"
    );
    assert!(w_auto.contains("auto-detected monitor profile"), "…it gets a role phrase: {w_auto}");
    assert!(w_auto.contains("showing sRGB") && w_auto.contains("next launch"));
    let (_, w_auto_saved, auto_flag_saved) = crate::custom_icc_failure_state(2, &mac, "");
    assert!(!w_auto_saved.contains(crate::support::AUTO_DETECT_ICC_NAME));
    assert!(w_auto_saved.contains("auto-detected monitor profile"));
    // …and a REAL profile name is still quoted, because there it is the user's own word for it.
    assert!(w_custom.contains("\u{201c}Dell.icc\u{201d}"), "a real profile is named: {w_custom}");

    // ── v0.8.105 (W13): the same derivation now also answers WHICH CONTROL to point at ──
    // The Settings card appends its direction from this flag: a file the photographer picked is
    // reloadable "below" (the Load profile… pill); Falcon's own auto-detect artifact is not — he
    // never loaded it and would not recognise it in a file dialog — so that state points at the
    // "Auto-detect this monitor" button ABOVE, on the same card.
    assert!(auto_flag, "the app's own artifact must be flagged as auto-detected");
    assert!(auto_flag_saved, "…in the saved-but-inactive arm too");
    assert!(!auto_custom, "a profile the user loaded is NOT the auto-detect artifact");
    assert!(!auto_bare, "…nor is any other bare filename");
}

// Exercise both real callbacks with only the render cache work omitted. A clamp at either
// entry point, or a stale settings index, changes the saved choice.
fn gamut_rig() -> (ui::MainWindow, crate::display_colour::State) {
    use crate::display_colour::{State, output_gamut_cell, wire_gamut_picks};
    let app = boot();
    crate::set_gamut_labels(&app);
    let state = State::new(output_gamut_cell());
    *state.display_active.borrow_mut() = Some(ident("west", "West"));
    wire_gamut_picks(&app, &state, || {}, || {});
    (app, state)
}

#[test]
fn p3_gamma_22_settings_pick_survives_the_settings_file() {
    let (app, state) = gamut_rig();
    app.invoke_set_display_gamut("east".into(), 6);
    assert_eq!(state.display_colors.borrow()["east"].gamut, 6);
    assert_eq!(app.get_output_gamut(), 0, "the other display is config only");
    app.invoke_set_display_gamut("west".into(), 6);
    assert_eq!(app.get_output_gamut(), 6);
    let saved = crate::support::build_settings(
        &app, true, true, &Default::default(), "", "", &[], &[], "name.asc", &[], &[],
        &state.display_colors.borrow(), true, crate::support::INFO_VIEW_STANDARD,
    );
    let path = std::env::temp_dir().join("p3-gamma-22-settings.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&saved).unwrap()).unwrap();
    let loaded = crate::support::normalize_loaded_settings(
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap(),
    );
    std::fs::remove_file(path).unwrap();
    assert_eq!(loaded.output_gamut, 6);
    for key in ["west", "east"] {
        assert_eq!(loaded.display_colors[key].gamut, 6);
    }
}

#[test]
fn p3_gamma_22_welcome_pick_reaches_the_live_output() {
    use slint::Model;
    let (app, state) = gamut_rig();
    app.invoke_set_output_gamut(6);
    assert_eq!(app.get_output_gamut(), 6);
    assert_eq!(state.output_gamut.load(std::sync::atomic::Ordering::Relaxed), 6);
    assert_eq!(state.display_colors.borrow()["west"].gamut, 6);
    assert_eq!(app.get_gamut_labels().row_data(6).unwrap(), "P3 gamma 2.2");
}

// Read the mounted chips by their actual text. An active OptionChip uses the accent rim
// immediately, even while its background is animating.
fn gamut_chips(app: &ui::MainWindow, id: &str, active: bool) -> std::collections::BTreeMap<String, SjRect> {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle};
    let items = crate::glass_wire_tests::items_with_id(app, id);
    let rim = items.iter().find_map(|item| {
        item.downcast::<BorderRectangle>().map(|r| r.as_pin_ref().border_color())
            .or_else(|| item.downcast::<BasicBorderRectangle>().map(|r| r.as_pin_ref().border_color()))
    }).expect("P3 gamma 2.2 chip rim");
    assert_eq!(rim.color() == app.global::<ui::Theme>().get_accent(), active, "{id}");
    E::find_by_element_type_name(app, "OptionChip").filter_map(|chip| {
        let label = chip.query_descendants().match_type_name("Text").find_all()
            .into_iter().find_map(|t| t.accessible_label())?;
        Some((label.to_string(), crate::test_rig::rect(&chip)))
    }).collect()
}

// Removing the guide's third row, sharing Custom in Settings or letting Slint distribute
// only the spare space between two different preferred widths all break these measurements.
#[test]
fn p3_gamma_22_geometry() {
    use slint::Model;
    let welcome = crate::test_rig::boot(1400., 1400.);
    welcome.set_welcome_open(true);
    let settings = crate::test_rig::boot(1200., 9000.);
    settings.set_settings_open(true);
    let preset = "P3 gamma 2.2";
    for custom in ["Custom…", "Custom: Monitor Profile"] {
        let long = crate::support::custom_gamut_label_is_long(custom, false);
        welcome.set_custom_gamut_label(custom.into());
        welcome.set_custom_gamut_long(long);
        let mut section = settings.get_display_sections().row_data(0).unwrap();
        section.custom_label = custom.into();
        for gamut in [0, 6] {
            section.gamut = gamut;
            settings.set_display_sections(slint::ModelRc::new(slint::VecModel::from(vec![section.clone()])));
            welcome.set_output_gamut(gamut);
            hover(&welcome, 700., 700.);
            hover(&settings, 600., 300.);
            let w = gamut_chips(&welcome, "MainWindow::welp3gamma", gamut == 6);
            let s = gamut_chips(&settings, "MainWindow::setp3gamma", gamut == 6);
            for name in ["sRGB", "Display P3", "DCI-P3", "Adobe RGB", "Rec. 2020", preset, custom] {
                assert!(s.contains_key(name) && w.contains_key(name), "{name} must be on both cards");
            }
            let (rec, new, last) = (s["Rec. 2020"], s[preset], s[custom]);
            assert_eq!((rec.1, rec.2), (new.1, new.2));
            assert_eq!((new.0, new.2), (rec.0 + rec.2 + 8., 144.));
            assert_eq!((last.0, last.2), (rec.0, 296.));
            assert!(last.1 > new.1);

            // The guide's first two rows stay left-packed at their original offsets,
            // using measured widths so this also holds with another platform's fonts.
            let x = w["sRGB"].0;
            assert_eq!(w["Adobe RGB"].0, x);
            for (left, right) in [("sRGB", "Display P3"), ("Display P3", "DCI-P3"), ("Adobe RGB", "Rec. 2020")] {
                let (a, b) = (w[left], w[right]);
                assert_eq!((b.0, b.1), (a.0 + a.2 + 6., a.1));
            }
            let (chip, tail) = (w[preset], w[custom]);
            assert!(w["sRGB"].1 < w["Adobe RGB"].1 && w["Adobe RGB"].1 < chip.1);
            assert_eq!(chip.0, x);
            // The same chip hugs its preferred width in the guide.
            assert!(chip.2 <= new.2);
            if long {
                assert!(tail.1 > chip.1);
                assert_eq!((tail.0, tail.2), (x, 296.));
            } else {
                assert_eq!((tail.0, tail.1), (x + chip.2 + 6., chip.1));
                let width = tail.0 + tail.2 - x;
                assert!(width <= 296.);
                eprintln!("gamut {gamut}: preferred {} / cell {}, guide row {width} / 296, x {:?}",
                    chip.2, new.2, ["sRGB", "Display P3", "DCI-P3", "Adobe RGB", "Rec. 2020"].map(|n| w[n].0));
            }
        }
    }
}

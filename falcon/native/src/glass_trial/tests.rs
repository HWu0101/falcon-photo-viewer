//! The glass trial without a window or GPU. Each test names the edit that makes it fail.

use super::*;

/// FALSIFIER: rename a row, reorder two rows or two steps, or move a starting step (for example Tint at
/// the edge back to Same, Shadow back to 55%) and this fails on that row.
#[test]
fn rows_have_the_briefs_labels_steps_and_starting_values() {
    let want: [(&str, &[&str], &str); N_ROWS] = [
        // Step 3: first, above Rim width.
        ("Panels", &["Today's", "Pills"], "Pills"),
        ("Under the pointer", &["Solid", "Calm", "Snap", "Lift"], "Snap"),
        ("Selection glow", &["Sketch", "Larger", "Largest"], "Larger"),
        ("Pill values", &["Sketch", "Tighter", "Tightest"], "Tighter"),
        ("Pill glass", &["As the panels", "Thin 8", "Thin 6", "Thin 4"], "Thin 6"),
        ("Rim width", &["8 px", "11 px", "13 px", "22 px"], "11 px"),
        ("Bend", &["Gentle", "Strong"], "Strong"),
        ("Frost", &["None", "Half", "Two-way", "Five"], "Half"),
        ("Softness", &["Normal", "Soft"], "Soft"),
        ("Frost at the edge", &["Same", "45%", "30%", "15%", "10%", "0%"], "10%"),
        ("Frost curve", &["Band, smooth", "Band, late", "Wide, smooth", "Wide, early"], "Wide, early"),
        ("Lit edge", &["Full", "Half"], "Half"),
        ("Sheen", &["On", "Off"], "Off"),
        ("Tint", &["Fixed", "Follows brightness", "Dim first", "Dim first, thin tint"], "Dim first"),
        // 13 November: the darkened glass on a row of its own; the Tint row keeps its four steps. It starts
        // at the adaptive darkened glass.
        ("Dimming", &["Tint row", "Fixed", "Adaptive"], "Adaptive"),
        ("Tint at the edge", &["Same", "60%", "30%", "0%"], "30%"),
        ("Colour fringe", &["Off", "On"], "Off"),
        ("Shadow", &["55%", "40%", "28%", "18%"], "18%"),
        ("Load (stand-in for a weaker card)", &["x1", "x16", "x56"], "x1"),
        // Brief 6: the fullscreen line's linger; since revision 4 it starts at 1 s (the owner, 13 November).
        ("Fullscreen line lingers", &["1 s", "2 s", "3 s", "5 s", "10 s"], "1 s"),
        // Lane G, G4: the big panels on the glass, starting at Glass.
        ("Big panels", &["Today's", "Glass"], "Glass"),
    ];
    for (r, (label, steps, start)) in ROWS.iter().zip(want.iter()) {
        assert_eq!(r.label, *label);
        assert_eq!(r.steps, *steps, "{label}");
        assert_eq!(r.steps[r.start], *start, "{label} starts at {start}");
    }
    let keys: std::collections::HashSet<&str> = ROWS.iter().map(|r| r.key).collect();
    assert_eq!(keys.len(), N_ROWS, "every row has its own key in the file");
    assert!(TrialValues::default().on, "GL18: a fresh install starts on Glass");
    assert!(!TrialValues::default().pin, "the pin starts off");
    assert!(TrialValues::default().pills(), "Panels starts at Pills");
    assert_eq!(TrialValues::default().hover_look(), HoverLook::Snap { tint: 0.45 }, "Under the pointer starts at Snap (the owner's)");
}

/// The starting values reach the renderer as the owner's glass. FALSIFIER: map Softness to TWO-WAY's
/// sigma 1.67, the frost curve's "Wide, early" to width 1, Lit edge "Half" to 1.0, Sheen "Off" to on,
/// Tint at the edge "30%" to 0.6, Shadow "18%" to 0.28, or Load "x1" to 16, and this fails.
#[test]
fn the_starting_values_are_the_owners_glass() {
    let p = params_for(&TrialValues::default(), 1.5, glass::GLASS_TINT);
    assert_eq!(p.scale, 1.5);
    assert_eq!(p.depth, 11.0);
    assert_eq!(p.strength, Strength::Strong);
    assert_eq!(p.frost, Frost::Half);
    assert_eq!(p.softness, Softness::Soft);
    assert_eq!(p.curve, FrostCurve { floor: 0.10, width: 2.0, shape: CurveShape::Early });
    assert_eq!(p.light, 0.5);
    assert!(!p.sheen);
    assert_eq!(p.tint, Tint::Glass, "13 November: the owner's darkened glass starts (the Dimming row)");
    assert_eq!(p.contrast, 3.0, "adaptive: white text keeps 3 to 1 on the panels and pills");
    assert_eq!(p.transmission, 0.40, "GLASS 40 on the panels and pills, the fixed step's");
    assert!(!p.prism);
    assert!(p.shadow, "the glass pass draws the panel's shadow");
    assert_eq!(p.tint_floor, 0.3);
    assert_eq!(p.shadow_a, 0.18);
    assert_eq!(p.repeat, 1);
    assert_eq!(p.tint_rgb, glass::GLASS_TINT);
}

/// Every step of every row reaches its own parameter and nothing else. FALSIFIER: swap two entries of a
/// mapping table (e.g. `FROSTS` or `CURVES`), make a row write another row's field, or make Softness stop
/// reaching TWO-WAY's sigma, and the step's assertion fails.
#[test]
fn every_row_reaches_the_renderers_parameters() {
    let base = TrialValues::default();
    let at = |row: usize, step: usize| {
        let mut v = base;
        assert!(v.pick(row, step) || base.sel[row] == step);
        params_for(&v, 1.5, glass::GLASS_TINT)
    };
    let p0 = params_for(&base, 1.5, glass::GLASS_TINT);
    for (k, d) in [8.0, 11.0, 13.0, 22.0].into_iter().enumerate() {
        assert_eq!(at(RIM, k).depth, d);
    }
    assert_eq!(at(BEND, 0).strength, Strength::Gentle);
    assert_eq!(at(BEND, 1).strength, Strength::Strong);
    for (k, f) in [Frost::None, Frost::Half, Frost::TwoWay, Frost::Five].into_iter().enumerate() {
        assert_eq!(at(FROST, k).frost, f);
    }
    assert_eq!((at(SOFTNESS, 0).softness, at(SOFTNESS, 0).twoway_sigma), (Softness::Normal, 1.0));
    assert_eq!((at(SOFTNESS, 1).softness, at(SOFTNESS, 1).twoway_sigma), (Softness::Soft, 4.0 / 3.0));
    for (k, f) in [1.0, 0.45, 0.30, 0.15, 0.10, 0.0].into_iter().enumerate() {
        assert_eq!(at(FROST_EDGE, k).curve.floor, f, "Same = floor 1.0");
    }
    let curves = [(1.0, CurveShape::Smooth), (1.0, CurveShape::Late), (2.0, CurveShape::Smooth), (2.0, CurveShape::Early)];
    for (k, (w, s)) in curves.into_iter().enumerate() {
        assert_eq!((at(FROST_CURVE, k).curve.width, at(FROST_CURVE, k).curve.shape), (w, s));
    }
    assert_eq!((at(LIT_EDGE, 0).light, at(LIT_EDGE, 1).light), (1.0, 0.5));
    assert_eq!((at(SHEEN, 0).sheen, at(SHEEN, 1).sheen), (true, false));
    // The Tint row's four steps reach the renderer while the Dimming row leaves the choice to it; on the
    // darkened glass the Tint row's step is ignored.
    let tint_at = |dimming: usize, step: usize| {
        let mut v = base;
        assert!(v.pick(DIMMING, dimming) || base.sel[DIMMING] == dimming);
        assert!(v.pick(TINT, step) || base.sel[TINT] == step);
        params_for(&v, 1.5, glass::GLASS_TINT).tint
    };
    assert_eq!(
        (tint_at(DIMMING_TINT_ROW, 0), tint_at(DIMMING_TINT_ROW, 1), tint_at(DIMMING_TINT_ROW, 2), tint_at(DIMMING_TINT_ROW, 3)),
        (Tint::Fixed, Tint::Dimmer, Tint::DimFirst, Tint::DimFirstThin),
        "step 3: the Tint row's four steps"
    );
    for step in 0..4 {
        assert_eq!(tint_at(DIMMING_FIXED, step), Tint::Glass, "the darkened glass, whatever the Tint row says");
        assert_eq!(tint_at(DIMMING_ADAPTIVE, step), Tint::Glass, "the adaptive one too");
    }
    // Only the adaptive step measures.
    for (k, c) in [0.0, 0.0, 3.0].into_iter().enumerate() {
        assert_eq!(at(DIMMING, k).contrast, c, "Dimming step {k}");
    }
    for (k, f) in [1.0, 0.6, 0.3, 0.0].into_iter().enumerate() {
        assert_eq!(at(TINT_EDGE, k).tint_floor, f, "Same = 1.0 = the tint as before");
    }
    assert_eq!((at(FRINGE, 0).prism, at(FRINGE, 1).prism), (false, true));
    for (k, a) in [0.55, 0.40, 0.28, 0.18].into_iter().enumerate() {
        assert_eq!(at(SHADOW, k).shadow_a, a, "55% = today's panel shadow");
    }
    for (k, n) in [1, 16, 56].into_iter().enumerate() {
        assert_eq!(at(LOAD, k).repeat, n);
    }
    // One row moves only its own field: the Shadow row leaves the tint alone, and the other way round.
    let s = at(SHADOW, 0);
    assert_eq!((s.tint_floor, s.depth, s.frost), (p0.tint_floor, p0.depth, p0.frost));
    let t = at(TINT_EDGE, 0);
    assert_eq!((t.shadow_a, t.curve), (p0.shadow_a, p0.curve));
    // A row or step that does not exist is refused.
    let mut v = base;
    assert!(!v.pick(N_ROWS, 0) && !v.pick(RIM, 4) && v == base);
}

/// GL18 (the owner, 14 November 2026: a fresh install starts on the new glass): with no file of its own the Look setting is on
/// the new glass; a saved legacy blur stays legacy blur (on disk, through the real load), and so does a saved new glass; a file of an
/// older build (revision 1, no rows) keeps the choice it saved.
///
/// FALSIFIER: start the switch off, or read a missing `on` as anything but the start, or let the start
/// override a saved `false`, and this fails.
#[test]
fn a_fresh_install_starts_on_glass_and_a_saved_blur_stays() {
    let dir = std::env::temp_dir().join(format!("falcon-glass-trial-gl18-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join(FILE_NAME);
    assert!(load_from(&path).on, "no trial file: Glass");
    let blur = TrialValues { on: false, ..Default::default() };
    write_values(&path, &serialize(&blur)).expect("write");
    assert!(!load_from(&path).on, "a saved Blur stays Blur");
    write_values(&path, &serialize(&TrialValues::default())).expect("write");
    assert!(load_from(&path).on, "a saved Glass stays Glass");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!parse("{\"on\": false}").on, "an older build's file with Blur saved: Blur");
    assert!(parse("{\"on\": true}").on, "…with Glass saved: Glass");
    assert!(parse("{\"rev\": 4, \"rows\": {}}").on, "a file that never saved the switch: the start, Glass");
}

/// FALSIFIER: drop a row from `serialize` or `parse`, let `parse` accept a non-object, a string "true",
/// or an unknown step, or let `load_from` fail on a missing file, and this fails.
#[test]
fn the_trials_file_round_trips_and_a_broken_file_falls_back() {
    let mut v = TrialValues { on: true, pin: true, line_pin: true, ..Default::default() };
    for (i, r) in ROWS.iter().enumerate() {
        v.sel[i] = if r.start == r.steps.len() - 1 { 0 } else { r.steps.len() - 1 }; // every row off its start
    }
    let text = serialize(&v);
    assert_eq!(parse(&text), v, "round trip");
    assert!(text.contains("\"pin\": true"), "the pin is kept: {text}");
    assert!(text.contains("\"line_pin\": true"), "brief 6: the line's pin is kept: {text}");
    assert!(!parse("{\"on\": true, \"pin\": true}").line_pin, "brief 6: the line's pin is its own value, off unless saved");
    assert!(!parse("{\"on\": true, \"pin\": \"true\"}").pin, "the pin is on only for a literal true");
    assert!(text.contains("\"Tint at the edge\"") || text.contains("\"tint_edge\""), "rows by key: {text}");
    let def = TrialValues::default();
    for broken in ["", "not json", "[1,2]", "null", "{\"on\": \"true\"}", "{\"on\": 1}", "{\"rows\": 5}"] {
        assert_eq!(parse(broken), def, "{broken:?} = the starting values (Glass)");
    }
    let unknown = parse("{\"on\": true, \"rows\": {\"rim_width\": \"99 px\", \"shadow\": \"40%\"}}");
    assert!(unknown.on);
    assert_eq!(unknown.sel[RIM], ROWS[RIM].start, "an unknown step keeps the start");
    assert_eq!(unknown.sel[SHADOW], 1);
    // On disk, in a folder only this test uses.
    let dir = std::env::temp_dir().join(format!("falcon-glass-trial-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join(FILE_NAME);
    assert_eq!(load_from(&path), def, "missing file");
    write_values(&path, &text).expect("write");
    assert_eq!(load_from(&path), v);
    std::fs::write(&path, b"{\"on\": tr").expect("write");
    assert_eq!(load_from(&path), def, "a damaged file");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(FILE_NAME, "glass-trial.json");
    assert_ne!(FILE_NAME, "settings.json");
}

/// FALSIFIER: let `parse` keep the saved step of a row named in `RESTARTS` from a file older than that
/// revision, restart such a row from a file of this revision, restart any other row, or leave the
/// revision out of `serialize`, and this fails.
#[test]
fn a_file_from_before_a_new_starting_choice_takes_that_choice_once() {
    // As the builds before revisions wrote it: no number, and the steps those builds started at.
    let old = "{\"on\": true, \"pin\": true, \"rows\": {\"panels\": \"Today's\", \"under_pointer\": \"Solid\", \
               \"tint\": \"Follows brightness\", \"shadow\": \"40%\"}}";
    let v = parse(old);
    assert!(v.on && v.pin, "the switch and the pin are kept");
    assert_eq!(ROWS[TINT].steps[v.sel[TINT]], "Dim first", "the owner's choice shows");
    assert_eq!(ROWS[UNDER].steps[v.sel[UNDER]], "Snap", "the owner's choice shows");
    assert_eq!((v.sel[LAYOUT], v.sel[SHADOW]), (0, 1), "every other row keeps its saved step");
    // Picked in this build and saved by it, those two rows keep what was picked.
    let mut w = v;
    assert!(w.pick(TINT, 1) && w.pick(UNDER, UNDER_SOLID));
    let text = serialize(&w);
    assert!(text.contains(&format!("\"rev\": {FILE_REV}")), "the revision is written: {text}");
    assert_eq!(parse(&text), w, "a step saved by this revision is kept");
    // A file of a later revision is read like this one's.
    assert_eq!(parse(&text.replace(&format!("\"rev\": {FILE_REV}"), "\"rev\": 99")), w);
    // The list names real rows, and never a revision ahead of the file's.
    for &(since, key) in RESTARTS {
        assert!(since > 1 && since <= FILE_REV && ROWS.iter().any(|r| r.key == key), "{key} at {since}");
    }
}

/// 13 November, revision 3: the Dimming row is new. A file without its key (every file before revision 3)
/// starts it at its start; a file with it keeps its step; revision 3 restarts nothing, so a revision-2 file
/// keeps its Tint step (whatever it is) and every other row. (The file is at revision 4 since; revision 4's
/// own restart has its own test below.)
/// FALSIFIER: leave `FILE_REV` at 2, add a restart for revision 3, start the Dimming row elsewhere, or let a
/// file's Dimming step be ignored, and this fails.
#[test]
fn a_file_without_the_dimming_row_starts_it_at_its_start_and_keeps_the_rest() {
    let two = "{\"rev\": 2, \"on\": true, \"rows\": {\"tint\": \"Follows brightness\", \"under_pointer\": \"Lift\", \"shadow\": \"40%\"}}";
    let v = parse(two);
    assert_eq!(v.sel[DIMMING], ROWS[DIMMING].start, "no key: the row's start");
    assert_eq!(ROWS[DIMMING].steps[v.sel[DIMMING]], "Adaptive");
    assert_eq!(ROWS[TINT].steps[v.sel[TINT]], "Follows brightness", "the Tint row keeps its saved step");
    assert_eq!(ROWS[UNDER].steps[v.sel[UNDER]], "Lift", "revision 2's own choice under the pointer is kept");
    assert_eq!(v.sel[SHADOW], 1, "every other row keeps its saved step");
    const { assert!(FILE_REV >= 3, "the revision that brought the Dimming row") };
    assert!(RESTARTS.iter().all(|&(since, _)| since != 3), "revision 3 restarts nothing");
    for (k, kept) in ROWS[DIMMING].steps.iter().enumerate() {
        let three = two.replace("\"rev\": 2", "\"rev\": 3").replace("\"shadow\"", &format!("\"dimming\": \"{kept}\", \"shadow\""));
        let v = parse(&three);
        assert_eq!(v.sel[DIMMING], k, "a file with the key keeps {kept}");
        assert_eq!(ROWS[TINT].steps[v.sel[TINT]], "Follows brightness");
        assert_eq!(parse(&serialize(&v)), v, "and writes it back");
    }
}

/// 13 November, revision 4 (the owner: "reduce the default fullscreen linger time from 3 to 1s"): every save
/// writes every row, so a file of revision 3 holds "3 s" for Fullscreen line lingers. Read, it shows "1 s" once,
/// and every other row keeps its saved step; the same file at revision 4 keeps "3 s" (a step saved by this
/// build is the owner's own); a file without the key starts at "1 s".
/// FALSIFIER: leave `FILE_REV` at 3, drop `(4, "line_linger")` from `RESTARTS`, restart it at revision 3, or
/// start the row anywhere but "1 s", and this fails.
#[test]
fn a_revision_3_file_takes_the_one_second_linger_once() {
    let three = "{\"rev\": 3, \"on\": true, \"pin\": true, \"rows\": {\"line_linger\": \"3 s\", \"tint\": \"Follows brightness\", \
                 \"under_pointer\": \"Lift\", \"dimming\": \"Fixed\", \"shadow\": \"40%\", \"big_panels\": \"Today's\"}}";
    let v = parse(three);
    const { assert!(FILE_REV >= 4, "the revision that restarted the linger") };
    assert_eq!(ROWS[LINE_LINGER].steps[v.sel[LINE_LINGER]], "1 s", "the owner's choice shows");
    assert_eq!(v.line_linger(), crate::support::reveal_linger_frames(1), "1 s = 60 ticks");
    assert!(v.on && v.pin, "the switch and the pin are kept");
    let kept = [(TINT, "Follows brightness"), (UNDER, "Lift"), (DIMMING, "Fixed"), (SHADOW, "40%"), (BIG_PANELS, "Today's")];
    for (row, step) in kept {
        assert_eq!(ROWS[row].steps[v.sel[row]], step, "{} keeps its saved step", ROWS[row].label);
    }
    let def = TrialValues::default();
    for (i, r) in ROWS.iter().enumerate() {
        if !["line_linger", "tint", "under_pointer", "dimming", "shadow", "big_panels"].contains(&r.key) {
            assert_eq!(v.sel[i], def.sel[i], "{} is untouched", r.label);
        }
    }
    // Saved by this build: "3 s" picked again is kept.
    let four = three.replace("\"rev\": 3", "\"rev\": 4");
    let w = parse(&four);
    assert_eq!(ROWS[LINE_LINGER].steps[w.sel[LINE_LINGER]], "3 s", "a step saved by revision 4 is kept");
    assert_eq!(parse(&serialize(&w)), w, "and writes it back");
    // A file without the key (and one with no revision at all).
    for bare in ["{\"rev\": 4, \"on\": true, \"rows\": {\"shadow\": \"40%\"}}", "{\"on\": true}"] {
        assert_eq!(ROWS[LINE_LINGER].steps[parse(bare).sel[LINE_LINGER]], "1 s", "{bare}: no key, the start");
    }
}

/// 13 November ("GLASS 40; GLASS 15", then "24px with no cap" and "adaptive for menus too"): the adaptive
/// darkened glass starts, at 3 to 1 on the panels and pills and 7 to 1 on the menus; on the fixed step the
/// panels and pills let 40 % of the light through and the menus 15 % (and nothing is measured); with the
/// Dimming row on "Tint row" both materials are exactly as before the row for each of the Tint row's four
/// steps (their tint, ceiling, frost and sigma, nothing measured), so the owner compares the old ways as they
/// were. The log names the Dimming step and the Tint step.
/// FALSIFIER: swap the two strengths or the two ratios, give the menus the panels' strength or ratio, let the
/// fixed step measure, change an older step's tint or ceiling, or let the log write a step with its space,
/// and this fails.
#[test]
fn the_darkened_glass_is_40_on_panels_and_15_on_menus_and_the_old_steps_are_as_before() {
    let v = TrialValues::default();
    assert_eq!(ROWS[DIMMING].steps[v.sel[DIMMING]], "Adaptive");
    let m = materials_for(&v, 1.5, glass::GLASS_TINT);
    assert_eq!((m.pills.tint, m.menu.tint), (Tint::Glass, Tint::Glass));
    assert_eq!((m.pills.contrast, m.menu.contrast), (3.0, 7.0), "adaptive: 3 to 1 on panels and pills, 7 to 1 on menus");
    assert!(m.pills.adaptive() && m.menu.adaptive());
    assert!(v.log_words().split(' ').any(|w| w == "dimming=adaptive"), "{}", v.log_words());
    let mut fixed = v;
    assert!(fixed.pick(DIMMING, DIMMING_FIXED));
    let m = materials_for(&fixed, 1.5, glass::GLASS_TINT);
    assert_eq!((m.pills.tint, m.menu.tint), (Tint::Glass, Tint::Glass));
    assert_eq!((m.pills.transmission, m.menu.transmission), (0.40, 0.15));
    assert_eq!((m.pills.contrast, m.menu.contrast), (0.0, 0.0), "the fixed glass measures nothing");
    assert_eq!((glass::PANEL_TRANSMISSION, glass::MENU_TRANSMISSION), (0.40, 0.15));
    let words = fixed.log_words();
    assert!(words.split(' ').any(|w| w == "dimming=fixed"), "{words}");
    assert!(words.split(' ').any(|w| w == "tint=dim-first"), "{words}");
    let mut older = v;
    assert!(older.pick(DIMMING, DIMMING_TINT_ROW));
    assert!(older.log_words().split(' ').any(|w| w == "dimming=tint-row"), "{}", older.log_words());
    let old = [Tint::Fixed, Tint::Dimmer, Tint::DimFirst, Tint::DimFirstThin];
    for (step, tint) in old.into_iter().enumerate() {
        let mut w = older;
        assert!(w.pick(TINT, step) || older.sel[TINT] == step);
        let m = materials_for(&w, 1.5, glass::GLASS_TINT);
        assert_eq!((m.pills.tint, m.menu.tint), (tint, tint), "step {step}");
        assert_eq!(m.pills.ceiling, glass::E_BRIGHT_3, "step {step}: the panels' 3 to 1 ceiling");
        assert_eq!(m.menu.ceiling, glass::ceiling_for(glass::MENU_RATIO), "step {step}: the menus' 7 to 1 ceiling");
        assert_eq!((m.pills.frost, m.menu.frost, m.menu.twoway_sigma), (Frost::Half, Frost::TwoWay, glass::MENU_FROST_SIGMA));
        assert!(!tint.darkens(), "step {step}: the older steps never darken as a glass");
        assert_eq!((m.pills.contrast, m.menu.contrast), (0.0, 0.0), "step {step}: nothing measured");
    }
}

fn scene(photo: Option<u32>) -> Scene<u32> {
    Scene {
        blocked: None,
        photo,
        region: None,
        photo_rect: [0.0, 66.0, 1920.0, 1280.0],
        panels: vec![
            (Panel::Info, Rect { x: 939.0, y: 415.0, w: 323.0, h: 241.0 }),
            (Panel::Raw, Rect { x: 18.0, y: 532.0, w: 163.0, h: 124.0 }),
        ],
        hover: vec![],
        light: None,
        backing: None,
        row_light: None,
        zoom_backing: None,
        zoom_radius: 8.0,
        stage_origin: [0.0, 44.0],
        scale: 1.5,
        radius: 12.0,
        outside: [10.0 / 255.0; 3],
        tint: glass::GLASS_TINT,
        scrim: [0.0; 4],
    }
}

/// THE "NOTHING AT REST" RULE. FALSIFIER: drop a field from `Key` (it then never re-draws for that
/// dependency: the change rows fail) or compare something that changes every frame (the rest row fails).
#[test]
fn nothing_is_drawn_when_nothing_it_depends_on_changed() {
    let v = TrialValues { on: true, ..Default::default() };
    let s = scene(Some(1));
    let Plan::Draw(k) = plan(&s, &v, None) else { panic!("the first frame draws") };
    assert_eq!(plan(&s, &v, Some(&k)), Plan::Keep, "the same frame again draws nothing");
    let changed: Vec<(&str, Scene<u32>, TrialValues)> = vec![
        ("photo texture", Scene { photo: Some(2), ..s.clone() }, v),
        ("photo place (pan / zoom)", Scene { photo_rect: [3.0, 66.0, 1920.0, 1280.0], ..s.clone() }, v),
        ("zoom tile", Scene { region: Some((Some(7), [1.0, 2.0, 3.0, 4.0])), ..s.clone() }, v),
        ("panel rectangle", Scene { panels: vec![(Panel::Info, Rect { x: 939.0, y: 300.0, w: 323.0, h: 356.0 })], ..s.clone() }, v),
        ("scale", Scene { scale: 1.25, ..s.clone() }, v),
        ("stage colour", Scene { outside: [0.0; 3], ..s.clone() }, v),
        ("tint colour", Scene { tint: [0.1; 3], ..s.clone() }, v),
        ("stage place", Scene { stage_origin: [392.0, 44.0], ..s.clone() }, v),
        ("the loading scrim (this frame's animated colour)", Scene { scrim: [0.04, 0.04, 0.04, 0.5], ..s.clone() }, v),
        ("a trial value", s.clone(), {
            let mut w = v;
            w.pick(SHADOW, 0);
            w
        }),
    ];
    for (what, s2, v2) in changed {
        assert!(matches!(plan(&s2, &v2, Some(&k)), Plan::Draw(_)), "{what} changed: draw again");
    }
}

/// Step 3, under the pointer: while the row is SNAP or LIFT a panel's hover amount is part of the key (it
/// redraws on every frame the amount moves, and draws nothing once it rests); while it is SOLID or CALM
/// the amount is not, so the pointer never redraws the glass. The amounts land on their own shapes.
/// FALSIFIER: leave `hover` out of `Key` (the moving rows fail), always copy the pushed amount (the SOLID
/// and CALM rows draw), or look the amount up by position instead of by panel (the order row fails).
#[test]
fn the_hover_amount_redraws_while_it_moves_and_only_for_snap_and_lift() {
    let at = |under: usize| {
        let mut v = TrialValues { on: true, ..Default::default() };
        assert!(v.pick(UNDER, under) || under == ROWS[UNDER].start);
        v
    };
    for (under, moves) in [(UNDER_SOLID, false), (UNDER_CALM, false), (UNDER_SNAP, true), (UNDER_LIFT, true)] {
        let v = at(under);
        let rest = scene(Some(1));
        let Plan::Draw(k) = plan(&rest, &v, None) else { panic!("the first frame draws") };
        let mut last = k;
        for h in [0.2f32, 0.6, 1.0] {
            let s2 = Scene { hover: vec![(Panel::Info, h)], ..rest.clone() };
            match plan(&s2, &v, Some(&last)) {
                Plan::Draw(k2) if moves => last = k2,
                Plan::Keep if !moves => {}
                other => panic!("under {under}, amount {h}: {other:?}"),
            }
        }
        let held = Scene { hover: vec![(Panel::Info, 1.0)], ..rest.clone() };
        assert_eq!(plan(&held, &v, Some(&last)), Plan::Keep, "under {under}: at rest under the pointer, nothing is drawn");
        if moves {
            assert_eq!(last.hover, vec![1.0, 0.0], "the info panel's amount, and only its own (the RAW panel stays at 0)");
        }
    }
    // Pushed in another order than the panels: still each panel's own amount.
    let v = at(UNDER_LIFT);
    let s2 = Scene { hover: vec![(Panel::Raw, 0.5), (Panel::Info, 0.25)], ..scene(Some(1)) };
    let Plan::Draw(k) = plan(&s2, &v, None) else { panic!("draws") };
    assert_eq!(k.hover, vec![0.25, 0.5]);
    // The renderer gets the look the row names.
    assert_eq!(at(UNDER_SNAP).hover_look(), HoverLook::Snap { tint: 0.45 });
    assert_eq!(at(UNDER_LIFT).hover_look(), HoverLook::Lift { stroke: 0.32, shadow: 0.55 });
    assert_eq!(at(UNDER_CALM).hover_look(), HoverLook::None);
    assert_eq!(params_for(&at(UNDER_SNAP), 1.5, glass::GLASS_TINT).hover_look, HoverLook::Snap { tint: 0.45 });
}

/// Step 3, the selection glow: the Selection glow row's three sizes are the numbers the main session
/// sent, with the owner's 9 px reach for Larger (the start); they reach the renderer's light with the
/// owner's strength, at the scale; the patch is in the redraw key only while the right pill is drawn, and
/// moving it, arming it or changing the size redraws once, and nothing at rest. The count reads
/// "12 photos" ("1 photo" for one).
/// FALSIFIER: start the row elsewhere, put 8 back for Larger's reach, scale the sigma by anything but the
/// window's scale, leave the light out of `Key`, or keep a light when the right pill is not drawn.
#[test]
fn the_selection_glow_sizes_reach_the_renderer_and_the_key() {
    let mut v = TrialValues { on: true, ..Default::default() };
    assert_eq!(v.glow_size(), (9.0, 14.0, 11.0, 4.0), "Larger, the owner's: 9 px past the marks");
    let sizes = [(5.0, 12.0, 10.0, 2.5), (9.0, 14.0, 11.0, 4.0), (11.0, 16.0, 12.0, 6.0)];
    for (k, want) in sizes.into_iter().enumerate() {
        assert!(v.pick(GLOW, k) || v.sel[GLOW] == k);
        assert_eq!(v.glow_size(), want, "step {k}");
        let l = light_for([10.0, 20.0, 300.0, 42.0], want, 1.5);
        assert_eq!((l.x, l.y, l.w, l.h), (10.0, 20.0, 300.0, 42.0));
        assert_eq!((l.radius, l.sigma, l.strength), (want.2 * 1.5, want.3 * 1.5, 0.82));
    }
    v.pick(GLOW, 1);
    let mut lit = scene(Some(1));
    lit.panels.push((Panel::RightPill, Rect { x: 1000.0, y: 622.0, w: 400.0, h: 34.0 }));
    let Plan::Draw(k0) = plan(&lit, &v, None) else { panic!("draws") };
    assert_eq!(k0.light, None, "not armed: no light");
    lit.light = Some(Rect { x: 1050.0, y: 625.0, w: 250.0, h: 28.0 });
    let Plan::Draw(k1) = plan(&lit, &v, Some(&k0)) else { panic!("arming draws once") };
    assert_eq!(k1.light, Some([1050.0 * 1.5, (44.0 + 625.0) * 1.5, 375.0, 42.0]), "the patch in window device px");
    assert_eq!(plan(&lit, &v, Some(&k1)), Plan::Keep, "and nothing at rest");
    let wider = Scene { light: Some(Rect { x: 1040.0, y: 625.0, w: 260.0, h: 28.0 }), ..lit.clone() };
    assert!(matches!(plan(&wider, &v, Some(&k1)), Plan::Draw(_)), "a wider count moves the patch: draw");
    let mut v2 = v;
    v2.pick(GLOW, 2);
    assert!(matches!(plan(&lit, &v2, Some(&k1)), Plan::Draw(_)), "another size: draw");
    // The draw's parameters: the light under the right pill's own shape (index 2 here), nowhere else.
    let p = params_for_key(&v, &k1, 1.5, glass::GLASS_TINT);
    assert_eq!(p.lights[2], light_for(k1.light.expect("lit"), (9.0, 14.0, 11.0, 4.0), 1.5));
    assert!(p.lights.iter().enumerate().all(|(i, l)| i == 2 || l.strength == 0.0), "only the right pill is lit");
    assert_eq!(params_for_key(&v, &k0, 1.5, glass::GLASS_TINT).lights[2].strength, 0.0, "not armed: unlit");
    let no_pill = Scene { panels: scene(Some(1)).panels, ..lit.clone() };
    let Plan::Draw(k2) = plan(&no_pill, &v, None) else { panic!("draws") };
    assert_eq!(k2.light, None, "no right pill drawn: no light");
    assert_eq!((count_label(12).as_str(), count_label(1).as_str()), ("12 photos", "1 photo"));
}

/// Step 3, the opened panel's row: the buttons' backings (idle) land on the info panel's shape with the
/// owner's levels and cap and the buttons' radius; the row light (armed) with the Selection glow row's
/// reach, rise and softness and a 12 px radius; both in the redraw key, nothing at rest; neither when
/// the info panel is not drawn.
/// FALSIFIER: swap the two levels, use the pill's sizes for the row, drop the backing or the row light
/// from `Key`, or put them on another shape.
#[test]
fn the_opened_panels_backings_and_row_light_reach_the_renderer() {
    let mut v = TrialValues { on: true, ..Default::default() };
    let sizes = [(5.0, 4.0, 2.5), (9.0, 6.0, 4.0), (11.0, 8.0, 6.0)];
    for (k, want) in sizes.into_iter().enumerate() {
        assert!(v.pick(GLOW, k) || v.sel[GLOW] == k);
        assert_eq!(v.row_glow_size(), want, "step {k}");
    }
    v.pick(GLOW, 1);
    let s0 = scene(Some(1)); // the info panel is shape 0
    let Plan::Draw(k0) = plan(&s0, &v, None) else { panic!("draws") };
    let flag = Rect { x: 955.0, y: 615.0, w: 70.0, h: 26.0 };
    let rej = Rect { x: 1029.0, y: 615.0, w: 86.0, h: 26.0 };
    let idle = Scene { backing: Some([flag, rej]), ..s0.clone() };
    let Plan::Draw(k1) = plan(&idle, &v, Some(&k0)) else { panic!("the backing draws") };
    assert_eq!(plan(&idle, &v, Some(&k1)), Plan::Keep, "and nothing at rest");
    let p = params_for_key(&v, &k1, 1.5, glass::GLASS_TINT);
    assert_eq!(p.backings[0].v, [0.18, 0.10]);
    assert_eq!((p.backings[0].radius, p.backings[0].cap), (9.0, 0.75));
    assert_eq!(p.backings[0].rects[0], [955.0 * 1.5, (44.0 + 615.0) * 1.5, 105.0, 39.0]);
    assert_eq!(p.backings[1].cap, 0.0, "the RAW panel has none");
    let row = Rect { x: 946.0, y: 609.0, w: 300.0, h: 38.0 };
    let armed = Scene { row_light: Some(row), ..s0.clone() };
    let Plan::Draw(k2) = plan(&armed, &v, Some(&k1)) else { panic!("the light draws") };
    let p = params_for_key(&v, &k2, 1.5, glass::GLASS_TINT);
    assert_eq!(p.backings[0].cap, 0.0, "armed: no backing");
    assert_eq!(p.lights[0], light_for([946.0 * 1.5, (44.0 + 609.0) * 1.5, 450.0, 57.0], (9.0, 6.0, 12.0, 4.0), 1.5));
    assert_eq!((p.lights[0].radius, p.lights[0].sigma), (18.0, 6.0));
    let no_info = Scene { panels: vec![(Panel::Raw, Rect { x: 18.0, y: 532.0, w: 163.0, h: 124.0 })], ..armed.clone() };
    let Plan::Draw(k3) = plan(&no_info, &v, None) else { panic!("draws") };
    assert_eq!((k3.backing, k3.row_light), (None, None));
}

/// Brief 4, T2: the Pill values row's three steps are the gaps the main session sent, Sketch being the pill
/// as built; a file without the row (an earlier build's) takes the start, Tighter.
/// FALSIFIER: swap two gaps of a step, or start the row at Sketch.
#[test]
fn the_pill_values_row_sets_the_three_gaps() {
    let mut v = TrialValues::default();
    assert_eq!(v.pill_gaps(), (12.0, 16.0, 22.0), "starts at Tighter");
    for (k, want) in [(18.0, 24.0, 30.0), (12.0, 16.0, 22.0), (9.0, 12.0, 16.0)].into_iter().enumerate() {
        assert!(v.pick(PILL_VALUES, k) || v.sel[PILL_VALUES] == k);
        assert_eq!(v.pill_gaps(), want, "step {k}");
    }
    assert_eq!(parse("{\"on\": true, \"rows\": {}}").sel[PILL_VALUES], 1, "an earlier build's file: Tighter");
}

/// Brief 4, T4: the Pill glass row gives the two pills (and only them) their own rim: THIN n = n px with
/// the panels' STRONG bend at 11 px (refraction 1.4, so 15.4 x n / 11 px at the very edge); "As the
/// panels" gives none; it starts at Thin 6 (the owner's), and an earlier build's file takes that start.
/// The panels' own rim and bend are untouched.
/// FALSIFIER: give the rim to the opened panel too, swap Thin 8 and Thin 4, start at As the panels, or
/// keep the pills' rim on "As the panels".
#[test]
fn the_pill_glass_row_thins_the_two_pills_only() {
    let mut v = TrialValues { on: true, ..Default::default() };
    assert_eq!(v.pill_rim(), glass::ShapeRim { depth: 6.0, refraction: glass::THIN_REFRACTION }, "starts at Thin 6");
    assert_eq!(parse("{\"on\": true, \"rows\": {}}").sel[PILL_GLASS], 2, "an earlier build's file: Thin 6");
    let mut s = scene(Some(1));
    s.panels.push((Panel::LeftPill, Rect { x: 18.0, y: 820.0, w: 275.0, h: 34.0 }));
    s.panels.push((Panel::RightPill, Rect { x: 900.0, y: 820.0, w: 520.0, h: 34.0 }));
    let Plan::Draw(k) = plan(&s, &v, None) else { panic!("draws") };
    let at = |p: Panel| k.shapes.iter().position(|(q, _)| *q == p).expect("drawn");
    for (step, depth) in [(0usize, 0.0f32), (1, 8.0), (2, 6.0), (3, 4.0)] {
        assert!(v.pick(PILL_GLASS, step) || v.sel[PILL_GLASS] == step);
        let p = params_for_key(&v, &k, 1.5, glass::GLASS_TINT);
        for pill in [Panel::LeftPill, Panel::RightPill] {
            assert_eq!(p.rims[at(pill)].depth, depth, "{pill:?} at step {step}");
            if depth > 0.0 {
                assert!((p.rims[at(pill)].refraction * depth - 15.4 * depth / 11.0).abs() < 1e-4, "edge shift 15.4 x n / 11");
            }
        }
        for other in [Panel::Info, Panel::Raw] {
            assert_eq!(p.rims[at(other)], glass::ShapeRim::default(), "{other:?} keeps the panels' rim");
        }
        assert_eq!((p.depth, p.strength), (11.0, Strength::Strong), "the Rim width and Bend rows are untouched");
    }
}

/// Brief 4, T6: the left pill's zoom button gets one held-back backing (level 0.30, cap 0.75, the button's
/// radius: T7, the switch's 8 px) on the left pill's shape only, while the pill is drawn; a button with no width (a solid
/// face) gets none; it is in the redraw key.
/// FALSIFIER: use the panel's levels (0.18 / 0.10), put it on another shape, or keep a zero-width one.
#[test]
fn the_zoom_buttons_backing_reaches_the_left_pill() {
    let v = TrialValues { on: true, ..Default::default() };
    let mut s = scene(Some(1));
    s.panels.push((Panel::LeftPill, Rect { x: 18.0, y: 820.0, w: 300.0, h: 34.0 }));
    let Plan::Draw(k0) = plan(&s, &v, None) else { panic!("draws") };
    let zb = Scene { zoom_backing: Some(Rect { x: 140.0, y: 824.0, w: 90.0, h: 26.0 }), ..s.clone() };
    let Plan::Draw(k1) = plan(&zb, &v, Some(&k0)) else { panic!("the backing draws") };
    let p = params_for_key(&v, &k1, 1.5, glass::GLASS_TINT);
    let i = k1.shapes.iter().position(|(q, _)| *q == Panel::LeftPill).expect("drawn");
    assert_eq!(p.backings[i].rects, [[140.0 * 1.5, (44.0 + 824.0) * 1.5, 135.0, 39.0], [0.0; 4]]);
    assert_eq!((p.backings[i].v, p.backings[i].radius, p.backings[i].cap), ([0.30, 0.30], 12.0, 0.75));
    for (j, b) in p.backings.iter().enumerate() {
        if j != i {
            assert_eq!(b.cap, 0.0, "shape {j} has none");
        }
    }
    let solid = Scene { zoom_backing: Some(Rect { x: 140.0, y: 824.0, w: 0.0, h: 26.0 }), ..s.clone() };
    let Plan::Draw(k2) = plan(&solid, &v, Some(&k1)) else { panic!("redraws") };
    assert_eq!(params_for_key(&v, &k2, 1.5, glass::GLASS_TINT).backings[i].cap, 0.0, "a solid face: none");
    let no_pill = Scene { panels: s.panels[..2].to_vec(), ..zb.clone() };
    let Plan::Draw(k3) = plan(&no_pill, &v, None) else { panic!("draws") };
    assert!(params_for_key(&v, &k3, 1.5, glass::GLASS_TINT).backings.iter().all(|b| b.cap == 0.0), "no left pill: none");
}

/// Step 3, the i key in the Pills layout: from the opened panel (Standard or Full) to the pill; from the
/// pill (minimised, or the Simple view) always to the panel, Standard when the view was Simple, the view
/// kept otherwise. FALSIFIER: keep the view at Simple when opening (the key "opens" the pill again), or
/// minimise from the Simple pill.
#[test]
fn the_i_key_toggles_the_pill_and_the_panel() {
    assert_eq!(pills_info_key(false, 1), (true, 1), "Standard panel -> pill");
    assert_eq!(pills_info_key(false, 2), (true, 2), "Full panel -> pill, Full kept for the way back");
    assert_eq!(pills_info_key(true, 1), (false, 1), "pill -> Standard panel");
    assert_eq!(pills_info_key(true, 2), (false, 2), "pill -> Full panel");
    assert_eq!(pills_info_key(false, 0), (false, 1), "Simple pill -> Standard panel");
    assert_eq!(pills_info_key(true, 0), (false, 1), "minimised Simple pill -> Standard panel");
}

/// THE FALLBACK STATES (follow-up rules): A/B Compare, the empty state, a failed or unsupported file,
/// no readable picture, and a zoom tile that is not on the GPU keep today's look; a loading photo (the
/// stand-in, or the previous photo under the scrim) does NOT, and the scrim reaches the key.
/// FALSIFIER: let `plan` draw with no picture, with a zoom tile that is not on the GPU or while the scene
/// is blocked, or drop `scrim` from the key, and the matching row fails.
#[test]
fn only_compare_empty_failed_and_unreadable_stages_keep_todays_look() {
    let v = TrialValues { on: true, ..Default::default() };
    assert!(matches!(plan(&scene(None), &v, None), Plan::Fallback(_)), "no picture the glass can read");
    for why in ["A/B Compare", "a failed or unsupported file", "no photo"] {
        assert_eq!(plan(&Scene { blocked: Some(why), ..scene(Some(1)) }, &v, None), Plan::Fallback(why));
    }
    let stale = Scene { scrim: [0.04, 0.04, 0.04, 0.75], ..scene(Some(1)) };
    let Plan::Draw(k) = plan(&stale, &v, None) else { panic!("the stale state draws") };
    assert_eq!(k.scrim, [0.04, 0.04, 0.04, 0.75], "with this frame's scrim");
    let tile_on_cpu = Scene { region: Some((None, [0.0; 4])), ..scene(Some(1)) };
    assert!(matches!(plan(&tile_on_cpu, &v, None), Plan::Fallback(_)));
    let none = Scene { panels: vec![], ..scene(Some(1)) };
    assert_eq!(plan(&none, &v, None), Plan::Idle, "no panel that takes the glass is mounted");
    let unlaid = Scene { panels: vec![(Panel::Mag, Rect { x: 18.0, y: 0.0, w: 0.0, h: 40.0 })], ..scene(Some(1)) };
    assert_eq!(plan(&unlaid, &v, None), Plan::Idle, "a panel with no size yet is skipped");
}

/// FALSIFIER: place the tile at the shape's logical position instead of the tile's device origin, leave
/// out the stage's offset, or size it in device px, and the tile no longer lands 1:1 on whole device
/// pixels in the window.
#[test]
fn a_panels_tile_lands_one_to_one_on_whole_device_pixels() {
    let r = Rect { x: 939.25, y: 415.5, w: 323.0, h: 241.0 };
    let origin = [392.0, 44.0];
    let sh = shape_of(r, origin, 1.5, 12.0);
    assert_eq!((sh.x, sh.y, sh.w, sh.h, sh.radius), ((392.0 + 939.25) * 1.5, (44.0 + 415.5) * 1.5, 484.5, 361.5, 18.0));
    let lay = glass::layout(&[sh], 1.5, [0.0, 0.0], (4096, 4096), 0).expect("fits");
    let tile = GlassTile { canvas: lay[0].canvas, stage_origin: lay[0].canvas_org };
    let s = slot_for(r, tile, origin, 1.5, 7);
    assert!(s.on && s.gen == 7);
    assert_eq!((s.fx, s.fy, s.fw, s.fh), (r.x, r.y, r.w, r.h), "drawn for the panel's own rectangle");
    // Window device px of the tile's corner: (origin + x) * scale is the tile's integer device origin.
    let dx = (origin[0] + s.x) * 1.5;
    let dy = (origin[1] + s.y) * 1.5;
    assert!((dx - tile.stage_origin[0] as f32).abs() < 1e-3 && (dx - dx.round()).abs() < 1e-3, "{dx}");
    assert!((dy - tile.stage_origin[1] as f32).abs() < 1e-3 && (dy - dy.round()).abs() < 1e-3, "{dy}");
    assert_eq!((s.w * 1.5, s.h * 1.5), (tile.canvas[2] as f32, tile.canvas[3] as f32), "1:1");
    assert_eq!((s.clip_x, s.clip_y, s.clip_w, s.clip_h), (0, 0, tile.canvas[2] as i32, tile.canvas[3] as i32));
    // The shape inside the tile keeps its exact (fractional) edge, so the glass meets the panel's edge.
    assert!(sh.x - tile.stage_origin[0] as f32 > 0.0);
}

/// The glass maps the photo where the stage draws it: `image-fit: contain` inside the `img-*` box, which
/// keeps its stand-in's shape after the real photo lands. FALSIFIER: return the box unchanged from
/// `contain` (the photo stretched over the whole box) and this fails on the 2 px left over.
#[test]
fn the_photo_is_mapped_as_the_stage_contains_it() {
    // A 3:2 photo in a box that took the shape of its 256 x 171 stand-in: 2 px left over, top and bottom.
    assert_eq!(contain([10.0, 20.0, 3000.0, 2004.0], (6000, 4000)), [10.0, 22.0, 3000.0, 2000.0]);
    // The other way round: a 2:3 photo in a box a little too wide.
    assert_eq!(contain([0.0, 0.0, 2004.0, 3000.0], (4000, 6000)), [2.0, 0.0, 2000.0, 3000.0]);
    // A box of the picture's own shape is left alone; so is a picture without pixels.
    assert_eq!(contain([5.0, 6.0, 1500.0, 1000.0], (6000, 4000)), [5.0, 6.0, 1500.0, 1000.0]);
    assert_eq!(contain([5.0, 6.0, 1500.0, 1000.0], (0, 0)), [5.0, 6.0, 1500.0, 1000.0]);
}

/// FALSIFIER: size the canvas from the current panels only, or forget the info panel's full height, and
/// a later state (Full view, the fullscreen card) no longer fits the canvas made first.
#[test]
fn the_canvas_is_made_for_the_largest_state() {
    let (sh, sc) = (674.0, 1.5);
    let small = [shape_of(Rect { x: 1222.0, y: 616.0, w: 40.0, h: 40.0 }, [0.0, 44.0], sc, 12.0)];
    let size = canvas_for(sh, sc, 12.0, &small);
    let s = |w: f32, h: f32| shape_of(Rect { x: 18.0, y: 18.0, w, h }, [0.0, 44.0], sc, 12.0);
    let full = [s(414.0, 640.0), s(163.0, 160.0), s(40.0, 40.0), s(40.0, 40.0), s(414.0, 58.0)];
    assert!(glass::layout(&full, sc, [0.0, 0.0], size, 16).is_ok(), "{size:?}");
    assert_eq!((size.0 % 64, size.1 % 64), (0, 0));
}

/// FALSIFIER: drop the values from the line, print a GPU time without timestamps, or drop the reason;
/// or make `glass_area` anything but the rounded rectangles' area.
#[test]
fn the_log_line_holds_the_values_the_times_and_how_they_were_taken() {
    let v = TrialValues { on: true, ..Default::default() };
    let line = window_line("T", 1.5, 3, 5, 1, &[0.01, 0.02, 0.03], &[1.0, 2.0], &[40.0, 50.0], &[900.0, 1100.0, 4000.0], Ok(()), 1234, (3840, 2160), 1.5, &v);
    for want in [
        "updates=3",
        "frames=5",
        "fallback_frames=1",
        "glass_gpu_ms p50/p95/max=0.0200/0.0300/0.0300",
        "frame_gpu_ms p50/p95/max=1.000/2.000/2.000",
        "gpu_times=timestamps",
        "cpu_glass_us p50/p95/max=40/50/50 cpu_frame_us p50/p95/max=1100/4000/4000 cpu_times=wall-clock",
        "surface=3840x2160 scale=1.50",
        "rim_width=11-px",
        "frost_curve=wide-early",
        "tint_edge=30%",
        "shadow=18%",
        "load=x1",
        "panels=pills",
        "under_pointer=snap",
        "selection_glow=larger",
        "pill_values=tighter",
        "pill_glass=thin-6",
    ] {
        assert!(line.contains(want), "{want:?} missing from {line}");
    }
    assert!(line.ends_with('\n') && line.lines().count() == 1);
    let none = window_line("T", 1.5, 3, 5, 0, &[], &[], &[40.0], &[], Err("why"), 0, (1, 1), 1.0, &v);
    assert!(none.contains("glass_gpu_ms=not-measured frame_gpu_ms=not-measured gpu_times=none (why)"), "{none}");
    assert!(!none.contains("gpu_ms p50/p95/max"), "no GPU numbers without timestamps");
    assert!(none.contains("cpu_frame_us p50/p95/max=- cpu_times=wall-clock"), "{none}");
    assert!(line.contains("glass_area_px=1234"));
    // The area in closed form agrees with the covered-pixel count (step 1's per-pixel reference).
    let panel = GlassShape { x: 1212.0, y: 739.0, w: 485.0, h: 365.0, radius: 18.0 };
    let pill = GlassShape { x: 27.0, y: 1103.0, w: 880.5, h: 51.0, radius: 18.0 };
    let (area, count) = (glass_area(&[panel, pill]) as f64, glass::glass_pixels(&[panel, pill]) as f64);
    assert!((area - count).abs() / count < 0.003, "area {area} vs covered pixels {count}");
}

// REVIEW-5A finding 1: the timestamp ring is read whenever a slot is not free (wgpu fires map callbacks
/// inside every `queue.submit`, so a slot is often MAPPED or FAILED by the time the frame step looks),
/// and the device is polled only while a read-back is MAPPING. FALSIFIER: the stage 5a form (nothing
/// unless a slot is RECORDING or MAPPING) fails here: a ring of MAPPED slots would never be read, and
/// after four frames no slot opens for the rest of the session.
#[test]
fn the_timestamp_ring_is_read_whenever_a_slot_is_not_free() {
    use super::{ring_work, RING_STATES};
    let [free, recording, mapping, mapped, failed] = RING_STATES;
    assert_eq!(ring_work(&[free; 4]), (false, false), "nothing to do: no poll, no lock");
    assert_eq!(ring_work(&[mapped, mapped, mapped, mapped]), (false, true), "already mapped inside a submit");
    assert_eq!(ring_work(&[failed, free, free, free]), (false, true), "a failed read-back is noticed");
    assert_eq!(ring_work(&[mapping, free, free, free]), (true, true), "a read-back on its way: poll");
    assert_eq!(ring_work(&[recording, mapped, free, free]), (false, true));
}

/// A3e (RULINGS-A3 row 9): THE SOFT EDGE'S CONDITION, TERM BY TERM. On with the new glass, the glass not stopped, the
/// real backdrop working, the frame readable, the bars on screen and no separate Mac title bar; each of legacy blur, the
/// glass stopped, no backdrop (or the edge fallen back), a frame that cannot be read, fullscreen once the fade is over and
/// the Mac's separate title bar turns it off alone. No term names a platform: a Mac whose title bar is inside the window
/// has the edge as Windows has it (MACEDGE, 7 December 2026; the real updater on such a window: mac_inline_bar_tests).
/// "With legacy blur and under the Mac's separate title bar the window is what it was" rests on this row and on the
/// window's own `stage-under` (stage_under_tests).
/// FALSIFIER (run): drop `!t.mac_host` from `edge_condition_of` (the Mac's bar keeps the edge on: fails).
#[test]
fn the_soft_edge_s_condition_has_every_term() {
    let on = EdgeTerms { glass: true, stopped: false, backdrop: true, readable: true, chrome_shown: true, mac_host: false };
    assert!(edge_condition_of(on), "every term allows it");
    let off: [(&str, EdgeTerms); 6] = [
        ("Panel material Blur", EdgeTerms { glass: false, ..on }),
        ("the glass stopped", EdgeTerms { stopped: true, ..on }),
        ("no backdrop, or the edge fallen back", EdgeTerms { backdrop: false, ..on }),
        ("a frame that cannot be read", EdgeTerms { readable: false, ..on }),
        ("fullscreen, the fade over", EdgeTerms { chrome_shown: false, ..on }),
        ("the Mac's separate title bar", EdgeTerms { mac_host: true, ..on }),
    ];
    for (what, t) in off {
        assert!(!edge_condition_of(t), "{what}: the edge is off");
    }
}

/// A pass record for the rows: `kinds` as (place in `PASS_KINDS`, count).
fn pass_info(image: bool, size: (u32, u32), clear: bool, kinds: &[(usize, u32)], verts: u32, pixels: u64) -> slint_backdrop::PassInfo {
    let mut i = slint_backdrop::PassInfo { image, width: size.0, height: size.1, clear, vertices: verts, pixels, ..Default::default() };
    for (k, n) in kinds {
        i.kinds[*k] += n;
        i.draws += n;
    }
    i
}

/// THE LAPTOP LOG, B4: the CPU's share of the wall time between two readings (above 100 % with several cores busy), and
/// the process's CPU time is read on Windows and grows. FALSIFIER: divide by the CPU time, not the wall time.
#[test]
fn the_cpu_share_is_the_processs_cpu_time_over_the_wall_time() {
    let s = |ms: u64| Duration::from_millis(ms);
    assert_eq!(cpu_share(s(100), s(400), s(1500)), Some(20.0));
    assert_eq!(cpu_share(s(0), s(3000), s(1500)), Some(200.0), "two cores busy");
    assert_eq!(cpu_share(s(0), s(10), Duration::ZERO), None);
    if cfg!(windows) {
        let a = process_cpu().expect("GetProcessTimes answers");
        let t = Instant::now();
        while t.elapsed() < s(30) {
            std::hint::black_box(t.elapsed());
        }
        assert!(process_cpu().expect("again") > a, "busy for 30 ms, the CPU time grew");
    }
}

/// THE LAPTOP LOG, B5: the present mode in force is the configured one, with wgpu's own resolution of the automatic
/// modes (FifoRelaxed if offered, else Fifo; Immediate, Mailbox, then Fifo). FALSIFIER: write the configured
/// `AutoVsync` as it is.
#[test]
fn the_present_mode_in_force_resolves_the_automatic_modes_as_wgpu_does() {
    use wgpu::PresentMode as P;
    let f = slint_backdrop::present_mode_in_force;
    assert_eq!(f(P::AutoVsync, &[P::Fifo, P::FifoRelaxed, P::Mailbox]), P::FifoRelaxed);
    assert_eq!(f(P::AutoVsync, &[P::Fifo, P::Mailbox, P::Immediate]), P::Fifo);
    assert_eq!(f(P::AutoNoVsync, &[P::Fifo, P::Mailbox]), P::Mailbox);
    assert_eq!(f(P::Fifo, &[P::Mailbox]), P::Fifo, "an explicit mode is itself");
}

#[test]
fn h27_judge_glass_share_counts_disjoint_panel_work_and_overlaps_once() {
    use crate::glass_backdrop::Part::*;
    let ms = 1_000_000;
    let timed = [
        (None, ms, 2 * ms),
        (Some(PanelEncoder), 4 * ms, 8 * ms),
        (Some(PanelCompare), 4 * ms, 5 * ms),
        (Some(PanelFrost), 5 * ms, 6 * ms),
        (Some(PanelFade), 6 * ms, 7 * ms),
        (Some(PanelBlocks), 7 * ms, 8 * ms),
    ];
    let parts = frame_parts_from(0, 20 * ms, &timed, &[(10 * ms, 16 * ms)], None, 1, 1, false);
    let mut gov = Governor::new(None);
    let at = Instant::now();
    let mut lines = Vec::new();
    for i in 0..=200 {
        let sample = parts.judge_sample(at + Duration::from_millis(i * 20), parts.span_ms, true);
        lines.extend(gov.feed(&sample).lines);
    }
    assert!(lines.iter().any(|l| l.contains("glass 25% of the GPU time")), "{lines:?}");
    assert_eq!(parts.work_ms, 11.0, "ordinary UI drawing belongs only in the total work");
}

#[test]
fn h27_judge_orders_slots_across_collections_and_retires_failed_slots() {
    // Draws took slots 2 and 0; a draw without a slot makes no entry. Slot 0 maps first.
    let mut order = VecDeque::from([2, 0]);
    let first: Vec<_> = ready_in_draw_order(&mut order, &[MAPPED, FREE, MAPPING, FREE], false).collect();
    assert!(first.is_empty(), "{first:?}");
    let second: Vec<_> = ready_in_draw_order(&mut order, &[MAPPED, FREE, MAPPED, FREE], false).collect();
    assert_eq!(second, [2, 0]);
    assert!(order.is_empty());
    // A failed ring can give its successful measurements in order, skipping unresolved and failed ones.
    order.extend([3, 2, 1, 0]);
    let last: Vec<_> = ready_in_draw_order(&mut order, &[MAPPED, FAILED, MAPPING, MAPPED], true).collect();
    assert_eq!(last, [3, 0]);
    assert!(order.is_empty());
}

#[test]
fn judge_counts_drags_until_release_or_focus_loss() {
    use i_slint_backend_winit::winit::dpi::PhysicalPosition;
    use i_slint_backend_winit::winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};
    let device_id = DeviceId::dummy();
    let moved = WindowEvent::CursorMoved { device_id, position: PhysicalPosition::new(10.0, 10.0) };
    let button = |button, state| WindowEvent::MouseInput { device_id, button, state };
    let clock = Rc::new(Cell::new(None));
    let mut input = FrameInput { clock: Some(clock.clone()), ..Default::default() };
    let start = Instant::now();
    let mut held = 0;
    let mut event = |ev: &WindowEvent, ms: u64| {
        let (next, stamp) = judge_input_event(ev, held, crate::background_memory::window_input_counts_as_use(ev));
        held = next;
        let at = start + Duration::from_millis(ms);
        if stamp {
            clock.set(Some(at));
        }
        input.begin(at, false);
        input.finish(at).1
    };
    assert!(event(&button(MouseButton::Left, ElementState::Pressed), 0));
    // Falsifier: stamp only counts_as_use. The drag becomes idle at 256 ms.
    for ms in (16..=2000).step_by(16) {
        assert!(event(&moved, ms), "drag frame at {ms} ms");
    }
    assert!(event(&button(MouseButton::Left, ElementState::Released), 2000));
    // Falsifier: stamp every CursorMoved. Bare movement keeps the judge interactive.
    for ms in (16..=2000).step_by(16) {
        assert_eq!(event(&moved, 2000 + ms), ms < frame_governor::INTERACTIVE_MS, "hover after {ms} ms");
    }
    event(&button(MouseButton::Left, ElementState::Pressed), 4000);
    event(&button(MouseButton::Right, ElementState::Pressed), 4010);
    event(&button(MouseButton::Right, ElementState::Released), 4020);
    assert!(event(&moved, 4500), "one button is still held");
    event(&WindowEvent::Focused(false), 4510);
    assert!(!event(&moved, 5000), "focus loss ends a drag even if the last release never arrives");
}

#[test]
fn h27_judge_counts_a_slow_click_frame_as_interactive() {
    let click = Instant::now();
    let start = click + Duration::from_millis(1);
    let end = start + Duration::from_millis(300);
    let clock = Rc::new(Cell::new(Some(click)));
    let mut input = FrameInput { clock: Some(clock.clone()), ..Default::default() };
    input.begin(start, false);
    let (at, interactive) = input.finish(end);
    let sample = FrameParts::default().judge_sample(at, 300.0, interactive);
    assert!(Governor::new(None).feed(&sample).judged);
    input.begin(end, false);
    assert!(!input.finish(end).1, "the click has expired by the next frame");
    clock.set(None);
    input.begin(start, false);
    assert!(!input.finish(end).1, "no input since launch");
    input.begin(start, true);
    assert!(input.finish(end).1, "an animation alone counts");
}

/// THE REAL WORK IS NEVER MORE THAN THE SPAN (18 November 2026). A frame's real work is the union of its timed parts
/// inside its span (overlapping parts counted once); a part outside the span (the clear before `BeforeRendering`) or out
/// of order is left out of it, and the UI renderer's sum keeps the clear. FALSIFIER: sum the parts instead of their
/// union (the overlap counts twice and the work passes the span); drop the `inside` test (the clear counts as work).
#[test]
fn the_real_work_is_the_union_of_the_parts_inside_the_span() {
    use crate::glass_backdrop::Part;
    let ms = 1_000_000u64;
    let timed = [
        (Some(Part::PanelFrost), 10 * ms, 14 * ms),
        (Some(Part::PanelEncoder), 10 * ms, 18 * ms),
        (None, 20 * ms, 24 * ms),
        (Some(Part::C2Overlay), 2 * ms, 3 * ms), // before the span: left out
        (Some(Part::SideCompose), 30 * ms, 29 * ms), // out of order: left out
    ];
    let ui = [(4 * ms, 9 * ms), (17 * ms, 21 * ms)];
    let f = frame_parts_from(4 * ms, 30 * ms, &timed, &ui, Some((ms, 2 * ms)), 3, 7, false);
    assert_eq!(f.span_ms, 26.0);
    // [4, 9] + [10, 24] (10-18, 17-21, 20-24 joined) = 5 + 14.
    assert_eq!(f.work_ms, 19.0, "the union");
    assert!(f.work_ms <= f.span_ms);
    assert_eq!(f.parts, vec![(Part::PanelFrost, 4.0), (Part::PanelEncoder, 8.0)], "only parts inside the span, in order");
    assert_eq!((f.ui_ms, f.ui_clear_ms, f.ui_flushes, f.ui_passes), (Some(10.0), Some(1.0), 3, 7), "the renderer's sum keeps the clear");
}

/// THE UI RENDERER'S PASSES ARE COUNTED AND TIMED PER FLUSH, AND A FULL SET IS SAID (18 November 2026). Each pass takes
/// the next two indices of its frame's set; a flush keeps its first pass's start and its last pass's end; when the set
/// is full the pass is counted, not timed, and the frame says so. FALSIFIER: let `ui_take` hand out an index past the
/// set's end (the full leg gets Some), or keep the first pass's END as the flush's start.
#[test]
fn the_ui_renderers_passes_take_two_indices_each_until_the_set_is_full() {
    let (mut n, mut full) = (0u32, false);
    let mut f = UiFlush::default();
    assert_eq!(ui_take(&mut n, 6, &mut f, &mut full), Some((0, 1)));
    assert_eq!(ui_take(&mut n, 6, &mut f, &mut full), Some((2, 3)));
    assert_eq!(f, UiFlush { first: Some(0), last: Some(3), passes: 2 });
    let mut g = UiFlush::default();
    assert_eq!(ui_take(&mut n, 6, &mut g, &mut full), Some((4, 5)));
    assert_eq!(ui_take(&mut n, 6, &mut g, &mut full), None, "the set is full");
    assert!(full && g == UiFlush { first: Some(4), last: Some(5), passes: 2 }, "counted, not timed: {g:?}");
}

/// A device with GPU timestamps, asking for what the app asks for (`TIMESTAMPS`, as far as the adapter offers it; None:
/// the row skips, as the earlier GPU rows do without an adapter).
fn timestamp_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return None;
    }
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: TIMESTAMPS & adapter.features(),
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()
}

/// THE GLASS LOG TIMES EVERY PART, ON A REAL DEVICE (18 November 2026). One frame through the log's own ring and the
/// real backdrop, driven as the renderer drives it (the hook called at the big panel's marker and at the title bar's
/// band, the side band and C2's overlay before them): a big panel (Settings, with its list fade and two blocks) and the
/// soft edge (its title bar's band with C2, its side band). Every new part has a time, the frame's real work is not
/// more than its span, and the parts' indices handed out are exactly the written ones. Then the side band: drawn again
/// with one field of its key changed, it names that field once; with nothing changed it is kept and names nothing.
/// FALSIFIERS: drop the frost's `set_stamps` in the hook (no frost time); time the fade without taking its indices
/// (the blocks overwrite them); stop giving back a composer pass that did not run (the kept side band's indices are
/// resolved unwritten: `parts_n` is past the written ones); compare the side band's key without `explain`'s names.
// Settings uses the separately timed big-panel material on Windows.
#[cfg(windows)]
#[test]
fn a_frame_with_a_big_panel_and_the_soft_edge_times_every_new_part() {
    use crate::glass_backdrop::{self as gb, Part, Surface};
    use crate::soft_edge_wire::{self as sew, Band};
    let Some((device, queue)) = timestamp_device() else {
        eprintln!("skip: no adapter with GPU timestamps");
        return;
    };
    let mut stamps = Stamps::new(&device, &queue, None);
    let (w, h, scale) = (1600u32, 1000u32, 1.0f32);
    let m = materials_for(&TrialValues::default(), scale, [16.0 / 255.0; 3]);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (dc, da) = gb::sizes_for((w as f32, h as f32), scale, rows);
    let mut b = Backdrop::new_with(GlassKit::new(&device), dc, da, &m, true).expect("the kept Windows panel");
    let panel = [500.0f32, 150.0, 560.0, 640.0];
    let surf = DSurface { surf: Surface::Settings, rect: panel, radius: 16.0, hover: 0.0, backing: None, hole: None, light: None };
    let tile = gb::plan(&[surf], scale, &m, b.canvas_size()).expect("planned")[0].clone();
    let _ = b.set_fades(&[(Surface::Settings, [panel[0] + 16.0, panel[1] + panel[3] - 72.0, panel[2] - 32.0, 56.0])], scale);
    let block = |y: f32| [panel[0] + 24.0, panel[1] + y, panel[2] - 48.0, 120.0];
    b.set_blocks(
        &[gb::BigBlocks { surf: Surface::Settings, rects: vec![block(80.0), block(220.0)], view: [panel[0] + 16.0, panel[1] + 60.0, panel[2] - 32.0, panel[3] - 140.0], radius: 8.0 }],
        scale,
    );
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("the frame"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let l = sew::layout((w, h), scale, true, Some(300.0), (false, false), 0.0);
    let side = |base: f32| sew::SideScene { photo: None, base: [base; 3], stage: [0.05; 3], stage_rect: [0.0, 0.0, w as f32, h as f32], ramps: Default::default(), scale, frame_h: h as f32 };
    // One frame as the app draws it: opened before any of its GPU work (`frame_backdrop`), then the edge before Slint
    // renders (`frame_edge`), then the markers in paint order, then `after_render`.
    let mut frame_with = |stamps: &mut Stamps, side_scene: &sew::SideScene, markers: bool| -> (usize, gb::FrameReport, bool, Vec<&'static str>) {
        let i = stamps.open_frame(&device, &queue).expect("a slot");
        b.begin_frame(
            vec![tile.clone()],
            Some((stamps.slots[i].d.clone(), 0, MAX_D_QUERIES)),
            Some((stamps.slots[i].parts.clone(), gb::FIRST_PART, MAX_PART_QUERIES)),
        );
        b.set_explain(true);
        b.edge_begin(&device, &queue, Some(l), None, None, crate::soft_edge_wire::EdgeWork::Full, Instant::now()).expect("the edge");
        let drawn = b.edge_draw_side(side_scene).expect("the side band");
        let miss = b.edge_frame().map(|f| f.side_miss).unwrap_or_default();
        if markers {
            let req = |marker: &wgpu::Texture, rect: [f32; 4], clip: [i32; 4]| -> Option<wgpu::CommandBuffer> {
                let r = i_slint_renderer_femtovg::backdrop::BackdropRequest {
                    device: &device,
                    queue: &queue,
                    target: &frame,
                    marker,
                    rect,
                    clip: [0.0, 0.0, w as f32, h as f32],
                    window_origin: [rect[0], rect[1]],
                    source_clip: clip,
                    in_layer: false,
                    alpha: 1.0,
                };
                b.drive_marker(&r)
            };
            let canvas = b.canvas_texture();
            let cb = req(&canvas, [tile.org[0] as f32, tile.org[1] as f32, tile.canvas[2] as f32, tile.canvas[3] as f32], tile.canvas.map(|v| v as i32))
                .expect("the big panel's commands");
            queue.submit([cb]);
            let top = l.rect(Band::Top).expect("the title bar's band");
            let cb = req(&b.edge_canvas().expect("the bands' canvas"), top.map(|v| v as f32), l.clip(Band::Top).expect("its clip")).expect("the band's commands");
            queue.submit([cb]);
        }
        let rep = b.end_frame(Instant::now());
        (i, rep, drawn, miss)
    };
    let (i, rep, drawn, miss) = frame_with(&mut stamps, &side(0.1), true);
    assert!(drawn, "the side band is drawn the first time");
    assert_eq!(miss, vec!["no-key"], "no key before its first draw");
    let kinds: Vec<Part> = rep.spans.iter().map(|s| s.part).collect();
    for k in [Part::PanelCompare, Part::PanelFrost, Part::PanelFade, Part::PanelBlocks, Part::PanelEncoder, Part::C2Measure, Part::C2Overlay, Part::SideCompose] {
        assert!(kinds.contains(&k), "{k:?} is timed: {kinds:?}");
    }
    // Every index handed out was written: the kept panel's comparison 2, frost 2, fade 2, blocks 2, C2's measure 2 and
    // overlay 2, the composer 2.
    assert_eq!(rep.parts_n, gb::FIRST_PART + 14, "{:?}", rep.spans);
    // As `after_render`: the side band's and the two markers' backdrop marks (6), and the parts.
    let slot = &mut stamps.slots[i];
    slot.d_n = 6;
    slot.parts_n = rep.parts_n;
    slot.spans = rep.spans.clone();
    stamps.close(&device, &queue);
    ui_frame_ended();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mut win = Window::default();
    assert!(stamps.collect(&mut win), "read back");
    for (name, v) in [
        ("d_panel_frost_ms", &win.d_panel_frost_ms),
        ("d_panel_fade_ms", &win.d_panel_fade_ms),
        ("d_panel_blocks_ms", &win.d_panel_blocks_ms),
        ("d_panel_encoder_ms", &win.d_panel_encoder_ms),
        ("d_panel_compare_ms", &win.d_panel_compare_ms),
        ("e_c2_ms", &win.e_c2_ms),
        ("e_c2_overlay_ms", &win.e_c2_overlay_ms),
        ("e_side_compose_ms", &win.e_side_compose_ms),
    ] {
        assert!(v.len() == 1 && v[0] > 0.0, "{name}: {v:?}");
    }
    let enc = win.d_panel_encoder_ms[0];
    assert!(win.d_panel_frost_ms[0] < enc && win.d_panel_blocks_ms[0] < enc, "the parts lie inside the whole encoder");
    assert_eq!(win.frame_work_ms.len(), 1);
    assert!(win.frame_work_ms[0] > 0.0 && win.frame_work_ms[0] <= win.frame_ms[0], "work {:?} within the span {:?}", win.frame_work_ms, win.frame_ms);
    assert!(win.frame_wait_ms[0] >= 0.0);
    // The side band again: kept with nothing changed (and its composer's indices given back), drawn again with the
    // picture's base changed, naming that field once.
    let (i, rep, drawn, miss) = frame_with(&mut stamps, &side(0.1), false);
    // Job 5: the big panel's flag of the first frame came back (the full path: its first frame).
    assert_eq!(rep.kept, (0, 1), "d_panel_kept: the first frame's flag, read back");
    assert!(!drawn, "kept");
    assert!(miss.is_empty(), "kept: no miss");
    assert_eq!(rep.parts_n, gb::FIRST_PART + 2, "only C2's overlay: the composer's indices were given back");
    stamps.slots[i].parts_n = rep.parts_n;
    stamps.slots[i].spans = rep.spans.clone();
    stamps.close(&device, &queue);
    ui_frame_ended();
    let (i, rep, drawn, miss) = frame_with(&mut stamps, &side(0.2), false);
    assert!(drawn, "the base changed: drawn again");
    assert_eq!(miss, vec!["base"], "the field named once");
    stamps.slots[i].parts_n = rep.parts_n;
    stamps.slots[i].spans = rep.spans.clone();
    stamps.close(&device, &queue);
    ui_frame_ended();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(stamps.collect(&mut win), "read back");
}

/// GLASS-PERF.LOG ONLY WHEN LOGGING IS ON (the owner, 3 December 2026: "only when logging is on"). With the new glass on
/// and Diagnostic logging off, a line the glass writes (here its "stopped" line) never reaches `glass-perf.log`; with
/// logging on the same line is written. The writer keeps the order it is given, so the line written with logging on is
/// the barrier that proves the earlier one was never sent.
/// FALSIFIER: `log_target` without its `detail_wanted()` test (the line written with logging off is in the file).
#[test]
fn glass_perf_log_is_written_only_while_logging_is_on() {
    let app = crate::test_rig::boot(800.0, 600.0);
    let log = std::env::temp_dir().join(format!("falcon-glass-perf-gate-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let glass = Glass::with_values(&app, TrialValues { on: true, ..Default::default() }, None, Some(log.clone()));
    set_detail_for_tests(Some(false));
    assert!(log_target(Some(&log)).is_none(), "logging off: no place for a line");
    glass.borrow_mut().stop(&app, "written with logging off".into());
    // The note in Settings says what is true (the owner, message 788): the log only while logging is on, and "see the
    // log" only when the stop's reason was written. FALSIFIER: `stop` without its `stop_logged` line (the second note
    // has no "see the log"), or `note_text` back to the old words.
    let when_on = "Logs its cost to glass-perf.log in Falcon's log folder while Diagnostic logging is on.";
    assert_eq!(
        app.get_glass_note().as_str(),
        format!("{when_on} Stopped for this session after an error."),
        "logging off"
    );
    set_detail_for_tests(Some(true));
    assert_eq!(log_target(Some(&log)), Some(log.clone()), "logging on: glass-perf.log");
    glass.borrow_mut().stop(&app, "written with logging on".into());
    assert_eq!(
        app.get_glass_note().as_str(),
        format!("{when_on} Stopped for this session after an error: see the log."),
        "logging on"
    );
    set_detail_for_tests(None);
    let start = Instant::now();
    let text = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("written with logging on") {
            break text;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "logging on never wrote its line: {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = std::fs::remove_file(&log);
    assert!(!text.contains("written with logging off"), "a line written with logging off: {text}");
}

/// WITH LOGGING OFF THE GLASS TIMES NOTHING (the owner, 3 December 2026, message 784: "yes glass does not time itself
/// when logging is off, but only if nothing rely on that timing - check if anything depends on that data first, if none
/// then switch it off"). On a device with GPU timestamps, with Diagnostic logging off: with legacy blur chosen, and with
/// the new glass on and DRAWING (the info panel over a photo), no query set is made, there is no ring, the UI renderer
/// has no timestamp source and no line is written: no timestamp is written, resolved or read back in any frame. Logging
/// switched on: the next tick makes the ring with its detail (five sets a slot and the shared one) on the main window's
/// renderer, the start line ends `log=2 detail=on frame_latency=N`, and the next window's line carries GPU times
/// (`gpu_times=timestamps`, a measured `frame_gpu_ms`). Then THE UNMEASURED FRAME: the clear's flush before a frame's
/// `BeforeRendering` takes indices of the shared set; after a `BeforeRendering` that opened no slot, no pass takes any
/// until that frame's end. Logging switched off again: the next tick drops the ring and the renderer's source, and a
/// frame drawn then makes no set. Turning the glass itself off also removes the source.
/// FALSIFIERS: make the ring whatever the logging switch says (`ring_wanted` without its `detail_wanted()`: the glass's
/// first frame with logging off makes 21 sets); drop the tick's `follow_logging` (no ring after logging is switched on);
/// omit `frame_latency` from the start line; let `UiSource::pass` hand out the shared set in an unmeasured frame (drop the
/// `unmeasured` test); skip removing the renderer's source in `Stamps::drop`.
#[test]
fn with_logging_off_the_glass_makes_no_ring_and_writes_no_timestamp() {
    let Some((device, queue)) = timestamp_device() else {
        eprintln!("skip: no adapter with GPU timestamps");
        return;
    };
    // This Slint fixture uses the software test platform. Supply a real GPU canvas for its UI passes.
    use i_slint_renderer_femtovg::femtovg;
    let mut canvas = femtovg::Canvas::new(femtovg::renderer::WGPURenderer::new(device.clone(), queue.clone())).unwrap();
    canvas.set_size(4, 4, 1.0);
    let target = canvas.pass_timestamp_target(&device).unwrap();
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glass-log-clear"), size: wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
    });
    let mut source_set = || {
        UI_LOG.with(|l| l.0.borrow_mut().pre_valid = false);
        canvas.clear_rect(0, 0, 4, 4, femtovg::Color::rgb(0, 0, 0));
        queue.submit(canvas.flush_to_output(&output));
        UI_LOG.with(|l| l.0.borrow().pre_valid)
    };
    set_detail_for_tests(Some(false));
    // The info panel over a photo, as the hardware row draws it: the glass's frames draw.
    let app = crate::test_rig::boot_moving(1200.0, 800.0);
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    let photo = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glass-log-photo"), size: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
    });
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_photo(slint::Image::try_from(photo).expect("Slint imports it"));
    app.set_photo_ready(true);
    crate::test_rig::hover(&app, 700.0, 300.0);
    crate::test_rig::hover(&app, 700.0, 310.0);
    let log = std::env::temp_dir().join(format!("falcon-glass-log-off-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let glass = Glass::with_values(&app, TrialValues { on: false, ..Default::default() }, None, Some(log.clone()));
    let made = query_sets_made();
    let frame = |g: &Rc<RefCell<Glass>>| {
        g.borrow_mut().before_render(&app, Some((device.clone(), queue.clone())));
        g.borrow_mut().after_render(&app);
    };
    let ring = |g: &Rc<RefCell<Glass>>| g.borrow().gpu.as_ref().is_some_and(|g| g.stamps.is_some());
    // Legacy blur, logging off.
    for _ in 0..3 {
        frame(&glass);
        glass.borrow_mut().on_tick(&app, Instant::now() + Duration::from_secs(5));
    }
    assert_eq!(query_sets_made(), made, "legacy blur, logging off: no query set");
    assert!(!source_set(), "no timestamp source for the UI renderer");
    // The new glass on and drawing, logging off: no ring, no set, no source.
    glass.borrow_mut().set_on(&app, true);
    let draws = frame_stats().draws;
    for step in 0..3 {
        glass.borrow_mut().pick(&app, SHADOW, step);
        frame(&glass);
        glass.borrow_mut().on_tick(&app, Instant::now() + Duration::from_secs(5));
    }
    assert_eq!(frame_stats().draws, draws + 3, "the glass drew in each of the three frames");
    assert_eq!(query_sets_made(), made, "the new glass drawing with logging off: no query set");
    assert!(!ring(&glass), "and no ring");
    assert!(!source_set(), "and no timestamp source for the UI renderer");
    std::thread::sleep(Duration::from_millis(300));
    let lines = std::fs::read_to_string(&log).map(|t| t.lines().count()).unwrap_or(0);
    assert_eq!(lines, 0, "no line written");
    // The renderer the ring times (the app's window; this fixture's software window has none).
    glass.borrow_mut().gpu.as_mut().unwrap().ui_renderer = Some(target);
    // Logging switched on: the next tick makes the ring, with its detail, on that renderer.
    set_detail_for_tests(Some(true));
    glass.borrow_mut().on_tick(&app, Instant::now());
    assert_eq!(query_sets_made(), made + 5 * STAMP_SLOTS as u32 + 1, "the ring made at the tick: five sets a slot and the shared one");
    assert!(ring(&glass), "the ring is there");
    assert!(source_set(), "the ring times the renderer's pre-frame clear");
    let frames = crate::oom_watch::frame_latency();
    assert!(glass.borrow().header(&app).contains(&format!(" log=2 detail=on frame_latency={frames} present_mode=")), "{}", glass.borrow().header(&app));
    // The next window's line carries GPU times: a drawn frame, its read-back, and the tick that writes the line.
    glass.borrow_mut().pick(&app, SHADOW, 0);
    frame(&glass);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    glass.borrow_mut().on_tick(&app, Instant::now() + Duration::from_secs(5));
    let start = Instant::now();
    let text = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("updates=") {
            break text;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "logging on never wrote a window line: {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(text.contains("gpu_times=timestamps"), "the window's line has GPU times: {text}");
    assert!(!text.contains("frame_gpu_ms p50/p95/max=- (n=0)"), "and a measured frame: {text}");
    // The unmeasured frame: the clear's flush before `BeforeRendering` is timed into the shared set; after a
    // `BeforeRendering` that opened no slot, nothing is handed out until the frame's end.
    use slint_backdrop::PassTimestamps;
    let mut src = UiSource;
    src.flush();
    assert!(src.pass().is_some(), "the clear's flush before the frame takes the shared set");
    // The laptop log (B1): the pass's record goes beside the clear's flush with its start index; a pass of a frame that
    // is not measured leaves no record.
    let info = pass_info(false, (1200, 800), false, &[(7, 1)], 6, 960_000);
    src.pass_ended(&info);
    let pre_recs = || UI_LOG.with(|l| l.0.borrow().pre_recs.clone());
    assert_eq!(pre_recs(), vec![PassRec { flush: 0, q: Some(0), info }], "the clear's pass, recorded");
    // A/B Compare: the scene model is idle, so this frame opens no slot.
    app.set_compare(true);
    glass.borrow_mut().before_render(&app, Some((device.clone(), queue.clone())));
    let opened = glass.borrow().gpu.as_ref().and_then(|g| g.stamps.as_ref()).map(|s| s.open);
    assert_eq!(opened, Some(None), "this frame opened no slot (the row's own condition)");
    src.flush();
    assert!(src.pass().is_none(), "a frame that is not measured writes no timestamp");
    src.pass_ended(&info);
    assert_eq!(UI_LOG.with(|l| l.0.borrow().recs.len()), 0, "and leaves no record");
    glass.borrow_mut().after_render(&app);
    app.set_compare(false);
    src.flush();
    assert!(src.pass().is_some(), "the next frame's clear is timed again");
    // Logging switched off again: the next tick drops the ring and its source; a frame drawn then makes no set.
    set_detail_for_tests(Some(false));
    glass.borrow_mut().on_tick(&app, Instant::now());
    assert!(!ring(&glass), "the ring is gone");
    assert!(!source_set(), "and the renderer's source with it");
    let made = query_sets_made();
    let draws = frame_stats().draws;
    glass.borrow_mut().pick(&app, SHADOW, 1);
    frame(&glass);
    assert_eq!(frame_stats().draws, draws + 1, "the glass drew");
    assert_eq!(query_sets_made(), made, "no query set while logging is off");
    // Turning the glass itself off also removes an installed source.
    set_detail_for_tests(Some(true));
    glass.borrow_mut().on_tick(&app, Instant::now());
    assert!(source_set(), "source installed again");
    glass.borrow_mut().set_on(&app, false);
    assert!(!source_set(), "and goes with it");
    set_detail_for_tests(None);
    let _ = std::fs::remove_file(&log);
}

/// FIX 2 (`BRIEF-glass-measure-review-fixes.md`): THE SCENE'S PLAN IS WORKED OUT ONCE A FRAME (it collects the panels,
/// and with panels showing clones the photo's handle and builds the whole key): one frame of the glass step on a real
/// device calls `plan` once, logging off (no timestamp ring) and on (the ring). FALSIFIER: call `plan` a second time for
/// `measured` (6c6b968's form).
#[test]
fn one_frame_works_the_plan_out_once() {
    let Some((device, queue)) = timestamp_device() else {
        eprintln!("skip: no adapter with GPU timestamps");
        return;
    };
    let app = crate::test_rig::boot(1200.0, 800.0);
    for detail in [false, true] {
        set_detail_for_tests(Some(detail));
        let glass = Glass::with_values(&app, TrialValues { on: true, ..Default::default() }, None, None);
        // The first frame turns the glass on (`warm`); the second is an ordinary frame.
        for first in [true, false] {
            let n = plans_worked();
            glass.borrow_mut().before_render(&app, Some((device.clone(), queue.clone())));
            glass.borrow_mut().after_render(&app);
            assert_eq!(plans_worked() - n, 1, "detail {detail}, first frame {first}: the plan worked out once");
        }
        glass.borrow_mut().set_on(&app, false);
    }
    set_detail_for_tests(None);
}

/// FIX 1 (`BRIEF-glass-measure-review-fixes.md`): THE RING'S WARM-UP WRITES EVERY INDEX OF EVERY SET. Vulkan's resolve
/// copies with WAIT, and wgpu resets a query only together with its own write, so an index never written since its set
/// was made would be waited on (the driver may stall or lose the device). When the ring is made, empty passes write every
/// index of every set it owns once: the pass list covers each index of each capacity at least once, with two different
/// indices in each pass (wgpu's rule); an odd capacity's last index is covered by a pass on its last two indices (the one
/// before it written twice), a set of one by a pass that writes only its start. FALSIFIER: drop the last pass of one set
/// in `warm_passes` (its last two indices are left unwritten).
#[test]
fn the_warm_up_covers_every_index_of_every_set_of_the_ring() {
    let check = |caps: &[u32]| -> usize {
        let passes = warm_passes(caps);
        let mut seen: Vec<Vec<bool>> = caps.iter().map(|c| vec![false; *c as usize]).collect();
        for &(k, a, b) in &passes {
            match b {
                Some(b) => {
                    assert_ne!(a, b, "two different indices in one pass ({caps:?})");
                    seen[k][b as usize] = true;
                }
                None => assert_eq!(caps[k], 1, "a pass with one index only for a set of one ({caps:?})"),
            }
            seen[k][a as usize] = true;
        }
        for (k, s) in seen.iter().enumerate() {
            assert!(s.iter().all(|w| *w), "set {k} (capacity {}) has an index no pass writes: {caps:?}", caps[k]);
        }
        passes.len()
    };
    // The ring's own sets (the device row checks that these are the sets `Stamps::new` makes): five a slot and the
    // shared one. The backdrop's set holds two marks for each of the 32 surfaces one draw takes (`MAX_D_QUERIES`, 64: 32
    // passes).
    assert_eq!(check(&ring_caps()), 4 * (2 + 448 + 32 + 64 + 512) + 16, "the ring's passes");
    // Odd capacities and a set of one.
    assert_eq!(check(&[4, 7, 1, 2]), 2 + 4 + 1 + 1);
    assert_eq!(warm_passes(&[7])[3], (0, 5, Some(6)), "an odd set's last index: a pass on its last two");
    assert_eq!(warm_passes(&[1]), vec![(0, 0, None)]);
}

/// FIX 1, THE ENCODER'S WAY (the second step): where the device writes timestamps from the encoder itself, the warm-up is
/// one `write_timestamp` per index, and its list writes every index of every set EXACTLY once (the ring's sets, odd
/// capacities, a set of one). FALSIFIER: drop the last index of one set in `warm_writes`.
#[test]
fn the_encoders_warm_up_writes_every_index_of_every_set_exactly_once() {
    let check = |caps: &[u32]| -> usize {
        let writes = warm_writes(caps);
        let mut seen: Vec<Vec<u32>> = caps.iter().map(|c| vec![0; *c as usize]).collect();
        for &(k, i) in &writes {
            seen[k][i as usize] += 1;
        }
        for (k, s) in seen.iter().enumerate() {
            assert!(s.iter().all(|n| *n == 1), "set {k} (capacity {}): an index written {:?} times, not once", caps[k], s.iter().find(|n| **n != 1));
        }
        writes.len()
    };
    // The backdrop's set: two marks for each of the 32 surfaces one draw takes (`MAX_D_QUERIES`, 64).
    assert_eq!(check(&ring_caps()), 4 * (4 + 896 + 64 + 128 + 1024) + 32, "the ring's writes");
    assert_eq!(check(&[4, 7, 1, 2]), 14);
}

/// A device with GPU timestamps on these backends (None: none of them gives one), asking for what the app asks for
/// (`TIMESTAMPS`, as far as the adapter offers it), or with `inside_encoders` false for `TIMESTAMP_QUERY` alone.
fn timestamp_device_on(backends: wgpu::Backends, inside_encoders: bool) -> Option<(wgpu::Device, wgpu::Queue)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return None;
    }
    let asked = if inside_encoders { TIMESTAMPS } else { wgpu::Features::TIMESTAMP_QUERY };
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: asked & adapter.features(),
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()
}

/// FIX 1, ON A REAL DEVICE: a ring just made, with NOTHING drawn, resolves every index of every set it owns, and the
/// read-back comes back (inside this row's time limit: it runs in its own process) with a time at each (none is 0, which
/// a never-written query reads as where the resolve does not wait): the warm-up wrote them all, so no resolve can wait on
/// a never-written query. The sets resolved are the ones `Stamps::new` made (with their capacities, the pure row's
/// list). Every backend this machine gives with GPU timestamps (DirectX 12 and Vulkan on Windows, Metal on a Mac), each
/// both ways: a device with the encoders' timestamps (the app's: one `write_timestamp` per index) and one without them
/// (the fall back: the empty passes); says what making the ring and its warm-up cost on the CPU.
/// GREEN ONLY: its red evidence is the pure rows' (`the_encoders_warm_up_writes_every_index_of_every_set_exactly_once`,
/// `the_warm_up_covers_every_index_of_every_set_of_the_ring`); never run it against a ring without the warm-up: on
/// Vulkan a resolve of a never-written query can hold the GPU.
#[test]
fn a_new_ring_resolves_every_index_of_every_set_without_drawing() {
    if !crate::hw_child::run_here(module_path!(), "a_new_ring_resolves_every_index_of_every_set_without_drawing") {
        return;
    }
    let mut ran = Vec::new();
    for (backend, backends) in [("dx12", wgpu::Backends::DX12), ("vulkan", wgpu::Backends::VULKAN), ("metal", wgpu::Backends::METAL)] {
        for inside in [true, false] {
            let Some((device, queue)) = timestamp_device_on(backends, inside) else {
                eprintln!("[{backend}] no adapter with GPU timestamps - skipped");
                continue;
            };
            let has = device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
            if inside && !has {
                eprintln!("[{backend}] the adapter does not offer the encoders' timestamps - that way skipped");
                continue;
            }
            assert_eq!(has, inside, "[{backend}] the device has the encoders' timestamps exactly when asked");
            let label = format!("{backend}, {}", if inside { "encoder" } else { "passes" });
            let t = Instant::now();
            let stamps = Stamps::new(&device, &queue, None);
            let made_in = t.elapsed();
            let caps: Vec<u32> = stamps.sets.iter().map(|(_, c)| *c).collect();
            assert_eq!(caps, ring_caps(), "[{label}] the ring's sets are the pure row's");
            // The warm-up alone, three times again on the same sets (what `warm` pays for it on the drawing thread).
            let warm_in: Vec<String> = (0..3)
                .map(|_| {
                    let t = Instant::now();
                    warm_up(&device, &queue, &stamps.sets);
                    format!("{:.1}", t.elapsed().as_secs_f64() * 1e3)
                })
                .collect();
            eprintln!(
                "[{label}]: {} sets, {}; the ring made in {:.1} ms, its warm-up alone {} ms",
                caps.len(),
                if inside { format!("{} writes", warm_writes(&caps).len()) } else { format!("{} passes", warm_passes(&caps).len()) },
                made_in.as_secs_f64() * 1e3,
                warm_in.join(" / ")
            );
            let size: u64 = caps.iter().map(|c| aligned(*c)).sum();
            let resolve = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("row-resolve"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("row-read"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("row-resolve-all") });
            let mut at = 0u64;
            for (set, cap) in &stamps.sets {
                enc.resolve_query_set(set, 0..*cap, &resolve, at);
                at += aligned(*cap);
            }
            enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, size);
            queue.submit([enc.finish()]);
            read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("the read-back maps"));
            device.poll(wgpu::PollType::wait_indefinitely()).expect("the read-back comes back");
            let ticks: Vec<u64> = read.slice(..).get_mapped_range().chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("8"))).collect();
            let mut at = 0usize;
            for (k, cap) in caps.iter().enumerate() {
                let zero = ticks[at..at + *cap as usize].iter().position(|t| *t == 0);
                assert_eq!(zero, None, "[{label}]: set {k} (capacity {cap}) has an index with no time");
                at += (aligned(*cap) / 8) as usize;
            }
            read.unmap();
            drop(stamps);
            ran.push(label);
        }
    }
    eprintln!("ran on: {ran:?}");
}

/// Job 3 of 18 November 2026 (the laptop's small fixes, change 0): THE SIDE BAND'S AND THE SHOW EDGE'S KEYS COMPARE A
/// PICTURE BY IDENTITY (`soft_edge_wire::Picture`), the CPU half. Two empty pictures are equal (Slint 1.17 never counts
/// them equal, so a key holding Compare's empty halves missed in every frame), an empty picture is not a picture with
/// pixels, and a CPU picture compares as Slint compares it: a clone of it is equal, the same pixels in another buffer
/// are not. (The key under the bands, `UnderKey`, keeps Slint's own `==` on purpose: see its comment.)
/// FALSIFIERS: compare `Picture` with Slint's own `==` (`#[derive(PartialEq)]`): the empty pair fails; call every
/// picture without a texture equal: the two buffers' pair fails.
#[test]
fn a_picture_key_counts_two_empty_pictures_equal_and_compares_a_cpu_picture_by_its_buffer() {
    use crate::soft_edge_wire::Picture;
    let cpu = |v: u8| {
        let mut b = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 2);
        b.make_mut_slice().fill(slint::Rgba8Pixel { r: v, g: v, b: v, a: 255 });
        slint::Image::from_rgba8(b)
    };
    assert!(Picture(slint::Image::default()) == Picture(slint::Image::default()), "two empty pictures are equal");
    let a = cpu(10);
    assert!(Picture(a.clone()) == Picture(a.clone()), "a CPU picture equals its clone");
    assert!(Picture(a.clone()) != Picture(cpu(10)), "the same pixels in another buffer are another picture");
    assert!(Picture(a) != Picture(slint::Image::default()), "a picture with pixels is not an empty one");
}

/// Change 0, THE GPU HALF, ON A REAL DEVICE (in its own process): a picture on the GPU, as the app's photos and zoom
/// tiles are, equals a clone of itself and another `slint::Image` made from the same texture, and not a picture of
/// another texture (of the same size and pixels), a CPU picture or an empty one; and the side band's key
/// (`SidePhoto`, which holds such pictures) is equal for two reads of one photo. Slint 1.17's own `==` calls the first
/// pair different (`ImageInner::eq` has no arm for a texture), which drew the side band and the show edge again in
/// every frame. FALSIFIERS: compare `Picture` with Slint's own `==`: the clones' pair fails; compare two textures
/// by their size: the other texture's pair fails.
#[test]
fn a_picture_key_compares_a_picture_on_the_gpu_by_its_texture() {
    if !crate::hw_child::run_here(module_path!(), "a_picture_key_compares_a_picture_on_the_gpu_by_its_texture") {
        return;
    }
    use crate::soft_edge_wire::{Picture, SidePhoto};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let Ok((device, _queue)) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    })) else {
        eprintln!("skip: no device");
        return;
    };
    // As the app's photos: Rgba8Unorm, sampled and drawn to (what Slint asks of a texture it wraps).
    let texture = || {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture-key-row"),
            size: wgpu::Extent3d { width: 8, height: 4, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    };
    let (t1, t2) = (texture(), texture());
    let img = slint::Image::try_from(t1.clone()).expect("a texture wraps into an image");
    assert!(img != img.clone(), "premise: Slint 1.17's own equality calls a picture on the GPU different from itself");
    assert!(Picture(img.clone()) == Picture(img.clone()), "a picture on the GPU equals its clone");
    assert!(Picture(img.clone()) == Picture(slint::Image::try_from(t1).expect("again")), "and another image of the same texture");
    assert!(Picture(img.clone()) != Picture(slint::Image::try_from(t2).expect("another")), "not a picture of another texture");
    let mut px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(8, 4);
    px.make_mut_slice().fill(slint::Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 });
    assert!(Picture(img.clone()) != Picture(slint::Image::from_rgba8(px)), "not a CPU picture");
    assert!(Picture(img.clone()) != Picture(slint::Image::default()), "not an empty picture");
    let side = |region: bool| SidePhoto {
        image: Picture(img.clone()),
        rect: [1.0, 2.0, 30.0, 20.0],
        region: region.then(|| (Picture(img.clone()), [4.0, 5.0, 6.0, 7.0])),
        clip: [0.0, 0.0, 100.0, 80.0],
    };
    assert!(side(true) == side(true), "the side band's key is equal for two reads of one photo and its tile");
    assert!(side(true) != side(false), "and differs when the tile goes");
}

/// Falsifier: omit completion ingestion, treat two acquisition attempts as two frames, or require glass on.
#[test]
fn completed_frame_counts_one_primary_and_sums_actual_surface_attempts() {
    use i_slint_renderer_femtovg::frame_trace::{Cause, Frame};
    let app = crate::test_rig::boot(1200., 800.);
    let glass = Glass::with_values(&app, TrialValues { on: false, ..Default::default() }, None, None);
    let mut glass = glass.borrow_mut();
    assert!(!glass.values.on, "ordinary glass is off");
    for cause in [Cause::Animation, Cause::Property, Cause::Windows, Cause::Tick, Cause::Glass, Cause::Roll, Cause::Falcon, Cause::Other] {
        let mut frame = Frame::default();
        frame.cause = cause; frame.coalesced = 2;
        frame.acquire_us = vec![4000., 7000.]; frame.present_us = Some(6000.); frame.presented = true;
        glass.completed_frame(&frame);
    }
    let w = &glass.window;
    assert_eq!((w.traced_frames, w.presented_frames, w.coalesced_requests), (8, 8, 16));
    assert_eq!(w.redraw_why[5..].iter().sum::<u32>(), 8, "primary classes sum to drawn frames");
    assert_eq!(&w.redraw_why[5..], &[1; 8]);
    assert_eq!(w.acquire_calls, 16);
    assert_eq!(w.surface_acquire_us, vec![11000.; 8]);
    assert_eq!(w.surface_present_us, vec![6000.; 8]);
    let words = r_words(w, false).expect("request and wait fields work with ordinary glass off");
    assert!(words.contains("surface_acquire_us p50/p95/max=11000/11000/11000 (n=8 calls=16)"), "{words}");
    assert!(words.contains("surface_present_us p50/p95/max=6000/6000/6000 (n=8)"), "{words}");
}

/// Falsifier: keep requester/wait aggregates when the enabled interval changes.
#[test]
fn diagnostic_intervals_drop_old_frames_waits_and_disabled_elapsed_time() {
    use i_slint_renderer_femtovg::frame_trace::{Cause, Frame};
    let app = crate::test_rig::boot(1200., 800.);
    let glass = Glass::with_values(&app, TrialValues { on: false, ..Default::default() }, None, None);
    let mut glass = glass.borrow_mut();
    let start = Instant::now();
    let mut old = Frame::default();
    old.cause = Cause::Tick; old.acquire_us = vec![9000.]; old.present_us = Some(8000.); old.presented = true;
    glass.completed_frame_at(&old, start, Some(1));
    assert_eq!(glass.window.traced_frames, 1);
    // No tick or flush during the disabled interval is necessary for the next sample to reset it.
    let next = start + Duration::from_secs(20);
    let mut fresh = Frame::default(); fresh.cause = Cause::Windows;
    glass.completed_frame_at(&fresh, next, Some(3));
    assert_eq!((glass.window.traced_frames, glass.window.presented_frames, glass.window.acquire_calls), (1, 0, 0));
    assert!(glass.window.surface_acquire_us.is_empty() && glass.window.surface_present_us.is_empty());
    assert_eq!(glass.window.redraw_why[9], 0, "old tick demand disappears");
    assert_eq!(glass.window.redraw_why[8], 1, "only the new Windows demand remains");
    assert_eq!(glass.window.trace_start, Some(next));
    assert_eq!(glass.window.start, Some(next), "ordinary glass off excludes disabled elapsed time");
    // The same synchronisation runs before any flush, even before a first new sample arrives.
    glass.sync_trace_interval_at(next + Duration::from_secs(1), None);
    assert_eq!(glass.window.traced_frames, 0);
    glass.sync_trace_interval_at(next + Duration::from_secs(30), Some(5));
    assert_eq!(glass.window.trace_start, Some(next + Duration::from_secs(30)));
    assert_eq!(glass.window.start, Some(next + Duration::from_secs(30)));
    // Ordinary glass continues to own its original measurements and interval.
    glass.values.on = true;
    glass.window.updates = 3;
    glass.window.start = Some(start);
    glass.window.cpu_us = vec![42.];
    glass.window.redraw_why[0] = 4;
    glass.sync_trace_interval_at(next + Duration::from_secs(40), Some(7));
    assert_eq!((glass.window.start, glass.window.updates), (Some(start), 3));
    assert_eq!(glass.window.cpu_us, vec![42.]);
    assert_eq!(glass.window.redraw_why[0], 4, "existing supplementary samples stay");
    assert_eq!(glass.window.trace_start, Some(next + Duration::from_secs(40)));
}

/// Falsifiers: accept an empty frame, a solid scene fallback, or missing/failed backdrop evidence.
#[test]
fn startup_full_glass_requires_visible_complete_glass() {
    assert!(!full_glass_encoded(false, true, false, true), "no glass is not full glass");
    assert!(!full_glass_encoded(true, false, false, true), "the scene's fallback is incomplete");
    assert!(!full_glass_encoded(false, true, true, false), "a missing or failed marker is incomplete");
    assert!(full_glass_encoded(true, true, false, true));
    assert!(full_glass_encoded(false, false, true, true));
}

/// The real before/after entry points cannot call a planned Settings panel full glass without
/// its renderer marker, even though Settings uses a solid fallback and legacy_d is false.
/// Falsifier: replace the marker proof with !legacy_d, or stop resetting evidence at frame start.
#[cfg(windows)]
#[test]
fn startup_real_frame_rejects_unencoded_solid_panel_and_stops_collecting() {
    if !crate::hw_child::run_here(module_path!(), "startup_real_frame_rejects_unencoded_solid_panel_and_stops_collecting") { return; }
    let Some((device, queue)) = startup_device_on(wgpu::Backends::VULKAN) else {
        eprintln!("skip startup real-frame row: Vulkan adapter/device unavailable"); return;
    };
    let app = crate::test_rig::boot(1200., 800.);
    app.set_settings_open(true);
    set_detail_for_tests(Some(true));
    i_slint_renderer_femtovg::frame_trace::set_enabled(true);
    let glass = Glass::with_values(&app, TrialValues::default(), None, None);
    crate::test_rig::frame(&app);
    let mut g = glass.borrow_mut();
    let _frame = i_slint_renderer_femtovg::frame_trace::begin_draw(17, None);
    g.before_render(&app, Some((device.clone(), queue.clone())));
    assert!(g.startup_surfaces.contains(&Surface::Settings));
    g.after_render(&app);
    assert!(g.full_glass_frame().is_none(), "the renderer encodes no markers in this headless frame");
    // Diagnostic and rolling-window resets cannot reset the completed startup latch.
    g.startup_presented();
    g.sync_trace_interval_at(Instant::now(), None);
    g.sync_trace_interval_at(Instant::now(), Some(99));
    g.before_render(&app, Some((device, queue)));
    assert!(!g.startup_tracing() && g.startup_surfaces.is_empty());
    g.after_render(&app);
    set_detail_for_tests(None);
    i_slint_renderer_femtovg::frame_trace::set_enabled(false);
    eprintln!("startup real-frame row: Vulkan callbacks reject the unencoded Settings marker and stop collection");
}

/// Falsifiers: omit a native PSO hook, time only cache misses as translation, or count cache hits as compilations.
/// This drives actual DX12 render pipeline creation, twice on one device, without a window.
#[cfg(windows)]
#[test]
fn startup_dx12_real_pipeline_counts_and_stage_cache_split() {
    if !crate::hw_child::run_here(module_path!(), "startup_dx12_real_pipeline_counts_and_stage_cache_split") { return; }
    let Some((device, _)) = startup_device_on(wgpu::Backends::DX12) else {
        eprintln!("skip startup pipeline row: DX12 adapter/device unavailable"); return;
    };
    let params = params_for(&TrialValues::default(), 1., glass::GLASS_TINT);
    let mut expected = 0;
    for cold in [true, false] {
        let t = Instant::now();
        let trace = wgpu::hal::dx12::startup_trace::Scope::begin();
        let kit = GlassKit::new(&device);
        kit.prepare(&params);
        let stats = trace.finish();
        let total = t.elapsed();
        let count = kit.pipeline_count() as u32;
        assert_eq!(stats.psos, count, "every actual native render PSO counts");
        assert_eq!(stats.stages + stats.cache_hits, 2 * count, "every stage translates before its cache lookup");
        assert!(stats.translate > Duration::ZERO && stats.pso > Duration::ZERO);
        assert!(stats.translate + stats.compile + stats.pso <= total, "parts are disjoint inside the scope");
        let compiler = stats.compiler.as_deref().expect("loaded compiler identity");
        assert!(compiler.starts_with("fxc:") || compiler.starts_with("dxc:"));
        assert!(!compiler.contains(['/', '\\']), "identity contains no external path");
        if cold {
            expected = count;
            assert!(stats.stages > 0 && stats.compile > Duration::ZERO);
        } else {
            assert_eq!(count, expected);
            assert_eq!((stats.stages, stats.cache_hits, stats.compile), (0, 2 * count, Duration::ZERO));
        }
        eprintln!("startup DX12 cold={cold} compiler={compiler} stages={} hits={} psos={} translate_us={} compile_us={} pso_us={} total_us={}",
            stats.stages, stats.cache_hits, stats.psos, stats.translate.as_micros(), stats.compile.as_micros(), stats.pso.as_micros(), total.as_micros());
    }
    let trace = wgpu::hal::dx12::startup_trace::Scope::begin();
    let foreign = device.clone();
    std::thread::spawn(move || { let kit = GlassKit::new(&foreign); kit.prepare(&params); }).join().unwrap();
    let other_thread = trace.finish();
    assert_eq!((other_thread.stages, other_thread.psos), (0, 0), "another thread is outside this preparation scope");
    assert!(other_thread.compiler.is_none());
}

/// Startup measurement needs no timestamp feature; availability follows the adjacent GPU rows.
#[cfg(windows)]
fn startup_device_on(backends: wgpu::Backends) -> Option<(wgpu::Device, wgpu::Queue)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    })).ok()
}

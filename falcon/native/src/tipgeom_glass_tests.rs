// The tipgeom rig's rows for one surface. The glass trial on screen: backdrop samples, the glass pills, panel glass,
// the glass step. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more than one
// surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the parent's
// `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

/// v0.8.128 (SEL-LAG P1 RIDER): THE BLUR-BACKDROP SAMPLER GATE, BOTH WAYS.
///
/// `step_blur_backdrop` is now gated on `blur-sampler-mounted`, so this property decides whether
/// the frosted backdrop is composed and uploaded AT ALL. That makes it load-bearing in two
/// opposite directions, and a test that only proved one of them would be worse than none:
///
/// * CLOSED when nothing samples it — the whole point of the rider. Seventeen `GlassPanel`s are
///   handed `backdrop: root.blur-backdrop`, but the blurred `Image` inside is `visible: glassy`
///   and `glassy == hover-glass`, so only the five `hover-glass: true` hosts ever read a pixel.
///   The Selection panel — the surface in the 07-29 lag report — is NOT one of them, which is why
///   clicking a tile used to pay for a backdrop nobody could see.
/// * OPEN the moment one of the five mounts, or the fix would have silently deleted the frosted
///   glass instead of merely deferring its cost. A boot-verify can show `bd=0/s` for a closed
///   gate; only this can show the gate opening.
///
/// FALSIFIERS (assert granularity): drop any one of the disjuncts from `blur-sampler-mounted`
/// in main_window.slint → that surface's `"…mounts the sampler"` assert reddens (including
/// v0.8.163's `compare-bar-mounted`, the seventh, and v0.8.169's `ctx-menu-mounted`, the eighth);
/// make the property a constant `true` → the `"nothing on screen samples the backdrop"` assert
/// reddens; make it a constant `false` → all the mount asserts redden at once. Drop EITHER HALF of
/// `ctx-menu-mounted`'s own `ctx-open || sel-ctx-open` and exactly that menu's row reddens while
/// the other stays green — which is the shape of the v0.8.162 defect (one sampler added, the
/// predicate left at its old term count).
#[test]
fn the_blur_backdrop_is_only_built_when_a_surface_actually_samples_it() {
    let app = boot();
    let mounted = || app.get_blur_sampler_mounted();

    // MOTION OFF, deliberately: the reveal gates read `*-reveal-eff`, which is
    // `motion-ui ? <animated property> : (<bool> ? 1.0 : 0.0)`. Under the testing backend no
    // animation is driven, so the animated arm sits at 0 for ever and the immersive card could
    // never mount — the rig would be testing the absence of a clock, not the gate. With motion off
    // the same property is the plain boolean the animation interpolates BETWEEN, which is the
    // predicate this test is about. (Same reason the mac trunk's battery-leaf row does it.)
    app.set_motion_ui(false);

    // The default cull view: stage + filmstrip, every panel closed. NOTHING samples the backdrop,
    // so `step_blur_backdrop` composes nothing and the U1 thread is asked for nothing.
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    app.set_info_min(false);
    app.set_raw_open(false);
    app.set_raw_min(false);
    app.set_info_revealed(false);
    app.set_chip_revealed(false);
    app.set_raw_revealed(false);
    assert!(!mounted(), "nothing on screen samples the backdrop — build nothing");

    // (1) THE EXIF INFO PANEL, expanded — the ordinary case a photographer sits in.
    app.set_info_open(true);
    assert!(mounted(), "the expanded EXIF panel mounts the sampler");
    // …and minimising it to the "i" stub keeps a sampler on screen (the stub is hover-glass too).
    app.set_info_min(true);
    assert!(mounted(), "the minimised EXIF stub mounts the sampler");
    app.set_info_open(false);
    app.set_info_min(false);
    assert!(!mounted(), "closing it closes the gate again");

    // (2) THE RAW DEVELOP PANEL and its magnifier stub.
    app.set_raw_open(true);
    assert!(mounted(), "the RAW develop panel mounts the sampler");
    app.set_raw_min(true);
    assert!(mounted(), "the parked magnifier stub mounts the sampler");
    app.set_raw_open(false);
    app.set_raw_min(false);
    assert!(!mounted());

    // (3) THE IMMERSIVE CULL CARD — the v0.8.120 (Y70) surface whose staleness proved the old
    //     `!immersive` gate wrong. It exists ONLY in immersive single-view, and the new predicate
    //     subsumes the Y70 term rather than sitting beside it.
    app.set_immersive(true);
    assert!(!mounted(), "immersive with no reveal up samples nothing");
    app.set_chip_revealed(true);
    assert!(mounted(), "the immersive cull card mounts the sampler");
    // …and the cull card does not exist in COMPARE (it would paint over the A/B split) — but
    // v0.8.163 put glass on the compare control bar and its two pin labels, so compare is now a
    // sampler in its OWN right. The old row asserted `!mounted()` here on the card's absence, which
    // was true then and is a false sentence now; what the pair below states is the honest version:
    // the CARD is gone (the immersive reveal no longer decides anything here) and the BAR is what
    // holds the gate open, in every compare session, with or without a reveal.
    app.set_compare(true);
    assert!(mounted(), "v0.8.163 (§7 item 5): the compare control bar's glass IS a sampler");
    app.set_chip_revealed(false);
    app.set_immersive(false);
    assert!(mounted(), "…and it is compare that holds it, not the immersive reveal");
    app.set_compare(false);
    assert!(!mounted(), "leaving compare closes the gate again — no other surface is open");

    // ── (5) v0.8.169 (item 1): THE EIGHTH SAMPLER — the two context menus, now `hover-glass: true`.
    //     Third instance of one lesson in three releases (v0.8.162 the floating panels, v0.8.163
    //     the compare bar): a surface that reads `blur-backdrop` and is missing from this OR frosts
    //     with whatever the last docked panel saw, or — in a session that opened none — with an
    //     empty Image under the 78 % tint, i.e. no frost at all. This is the row that makes the
    //     omission impossible to ship a fourth time.
    crate::photo_menu::show(&app, false);
    assert!(mounted(), "v0.8.169 (item 1): the photo context menu's glass IS a sampler");
    app.set_ctx_open(false);
    assert!(!mounted(), "…and it closes the gate on dismissal");
    crate::photo_menu::show(&app, true);
    assert!(mounted(), "v0.8.169 (item 1): so is its Selection-tile twin");
    app.set_sel_ctx_open(false);
    assert!(!mounted(), "every gate shut again");
}

/// v0.8.162 (OWNER-CAUGHT, L7) — **THE FROSTED BACKDROP LANDS ON THE STAGE, FROM EVERY HOST.**
///
/// The owner's report: in A/B compare with a floating EXIF panel over each half, the LEFT panel is
/// properly frosted and the RIGHT one is "not blurred but merely semitransparent" — the B half's
/// photo readable straight through it.
///
/// The mechanism: the backdrop canvas is composed in STAGE coordinates (`support::stage_blur`
/// renders the stage rect plus the filmstrip band), so its origin is the stage's top-left — which
/// is `(grid-dock-w, 44px)` in window space. `GlassPanel` mapped it back with a Y offset (`oy`) and
/// NO X offset, which is correct for a panel hosted INSIDE the stage container and silently wrong
/// for a window-rooted one: the canvas was drawn `grid-dock-w` px too far left, its right edge
/// stopped at window x = `stage-w`, and glass past that band sampled NOTHING and rendered as the
/// bare 78 % tint over the live photo. Every one of the five original samplers was stage-hosted;
/// the floating EXIF panel (v0.8.159) is the first sampler the user can drag anywhere.
///
/// So the claim under test is one geometric invariant, host-independent: **every mounted backdrop
/// sample, on every glass surface, occupies exactly the stage rect** (extended by the filmstrip
/// band). Measured with the grid dock OPEN, because with the dock closed `stage-x == 0` and the
/// defect is invisible — which is precisely why it shipped.
///
/// FALSIFIER (L28): restore `x: -root.x` in `GlassPanel`'s backdrop `Image` (panels.slint), or drop
/// the `ox:` from any single window-rooted call site in main_window.slint, and block 1 or 2 reddens
/// on that surface with its sample sitting `stage-x` px to the left. Restore either half of the
/// v0.8.162 filmstrip-band predicate (`content-h` without `immersive`, or `window_glass::step_blur_backdrop`'s `fh` without
/// `film-visible`) and block 3 reddens.
#[test]
fn every_glass_backdrop_sample_lands_on_the_content_rect() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 950.0));
    app.set_immersive(false);
    app.set_empty_state(false);
    app.set_film_visible(true);
    // THE DOCK. Without it stage-x is 0 and every arrangement below passes vacuously.
    app.set_grid_open(true);
    hover(&app, 700.0, 500.0);
    assert!(
        app.get_stage_x() > 100.0,
        "premise: the open grid dock really does push the stage right (stage-x {})",
        app.get_stage_x()
    );

    // The invariant, as a closure so every arrangement below is one line.
    let lands_on_the_stage = |app: &ui::MainWindow, label: &str| {
        let (sx, sw, ch) = (0.0, app.get_content_w(), app.get_content_h());
        let got: Vec<(f32, f32, f32, f32)> =
            i_slint_backend_testing::ElementHandle::find_by_element_id(app, "GlassPanel::bdrop")
                .map(|e| {
                    (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height)
                })
                .collect();
        assert!(!got.is_empty(), "{label}: no backdrop sample is mounted — nothing was measured");
        for (i, g) in got.iter().enumerate() {
            assert!(
                (g.0 - sx).abs() < 0.5
                    && (g.1 - 44.0).abs() < 0.5
                    && (g.2 - sw).abs() < 0.5
                    && (g.3 - ch).abs() < 0.5,
                "{label} sample {i} at {g:?} — the stage rect is ({sx}, 44, {sw}, {ch})"
            );
        }
    };

    // ── (1) THE OWNER'S ARRANGEMENT: compare, one floating panel over each half. The right panel
    //     starts at x = 1000 on a 1400px window — PAST `stage-w` (1400 − dock), which is exactly
    //     the band that had no backdrop pixels at all.
    app.set_compare(true);
    let panel = |name: &str, x: f32, y: f32| ui::FloatExifPanel {
        name: name.into(),
        pinned: false,
        x,
        y,
        rows: slint::ModelRc::new(slint::VecModel::from(vec![ui::ExifRow {
            k: "ISO".into(),
            v: "400".into(),
        }])),
    };
    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(vec![
        panel("LEFT.NEF", 200.0, 300.0),
        panel("RIGHT.NEF", 1000.0, 300.0),
    ])));
    hover(&app, 700.0, 500.0);
    let right =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FloatingExif")
            .map(|e| e.absolute_position().x + e.size().width)
            .fold(0.0f32, f32::max);
    assert!(
        right > app.get_stage_w(),
        "premise: the right panel reaches x {right}, past stage-w ({}) — the band the old mapping \
         left with no backdrop pixels at all",
        app.get_stage_w()
    );
    lands_on_the_stage(&app, "compare + two floating EXIF panels");

    // …AND IT IS ALSO WORTH REBUILDING FOR. The floating panels are the SIXTH sampler; the gate
    // Rust reads to decide whether to compose a backdrop at all must know that, or these panels
    // frost with whatever the last docked surface left behind (v0.8.159 shipped it at five terms).
    app.set_info_open(false);
    hover(&app, 700.0, 500.0);
    assert!(
        app.get_blur_sampler_mounted(),
        "with the docked panel closed, the floating panels alone still ARE a sampler"
    );
    app.set_info_open(true);

    // ── (2) EVERY OTHER GLASS SURFACE, one at a time. The floating panels stay up for the popup
    //     rows (they are not modal) and are unmounted by the modal rows, which is the v0.8.160
    //     arbiter doing its job — either way the invariant is measured on what IS mounted.
    // Nine surfaces.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    let surfaces: [(&str, fn(&ui::MainWindow, bool)); 9] = [
        ("stage context menu (Q23, over a compare half)", |a, v| crate::photo_menu::set_open(a, false, v)),
        ("selection-tile context menu", |a, v| crate::photo_menu::set_open(a, true, v)),
        ("sort menu", |a, v| a.set_sort_open(v)),
        ("events / notification dropdown", |a, v| a.set_notif_open(v)),
        ("selection panel", |a, v| a.set_sel_open(v)),
        ("export progress card", |a, v| a.set_export_running(v)),
        ("settings sheet", |a, v| a.set_settings_open(v)),
        ("loading sheet", |a, v| a.set_loading_open(v)),
        ("export sheet", |a, v| a.set_export_open(v)),
    ];
    for (label, set) in surfaces {
        set(&app, true);
        hover(&app, 700.0, 500.0);
        lands_on_the_stage(&app, label);
        set(&app, false);
    }
    // the font picker lives inside the export sheet
    app.set_export_open(true);
    app.set_wm_font_open(true);
    hover(&app, 700.0, 500.0);
    lands_on_the_stage(&app, "export sheet + font picker");
    app.set_wm_font_open(false);
    app.set_export_open(false);

    // ── (3) THE OTHER AXIS. The canvas's height and the box it is mapped into are now ONE
    //     expression: `film-band` (Slint) is what `content-h` adds AND what
    //     `window_glass::step_blur_backdrop` reads as `fh`. Drive its terms and check the pair moves as one.
    app.set_compare(false);
    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(Vec::<ui::FloatExifPanel>::new())));
    for (label, immersive, film, want) in [
        ("filmstrip up", false, true, 102.0f32),
        ("filmstrip collapsed", false, false, 0.0),
        ("immersive", true, true, 0.0),
    ] {
        app.set_immersive(immersive);
        app.set_film_visible(film);
        hover(&app, 700.0, 500.0);
        assert!(
            (app.get_film_band() - want).abs() < 0.5,
            "{label}: the band Rust composes is {} px, expected {want}",
            app.get_film_band()
        );
        assert!(
            (app.get_content_h() - (app.get_stage_h() + want)).abs() < 0.5,
            "{label}: the box the glass maps it into is {} px, expected stage-h {} + {want}",
            app.get_content_h(),
            app.get_stage_h()
        );
    }
    app.set_immersive(false);
    app.set_film_visible(true);

    // ── (4) v0.8.163 (§7 item 5): THE COMPARE BAR AND ITS PIN LABELS ARE THE SEVENTH SAMPLER. ────
    //     The ruling made the bar's base and both pin-label bases `GlassPanel`s with
    //     `hover-glass: true`, so they READ the backdrop — which puts them under the invariant
    //     above (they are stage-hosted, `ox`/`oy` = 0, and `cmp` is a full-bleed child of `stage`)
    //     AND inside the "is anything sampling?" gate Rust reads before it composes anything at
    //     all. The second half is the one that would fail silently: compare minimises the EXIF
    //     panel (Q19) and hides the develop panel (Q16), so THIS is the reachable state where the
    //     bar is the only sampler on screen.
    //
    //     FALSIFIER (L28): drop `|| root.compare-bar-mounted` from `blur-sampler-mounted` and the
    //     gate assert reddens (Rust would clear the key every tick and the bar would frost with
    //     nothing); pass `ox: root.stage-x` at either new call site instead of `0px` and the
    //     invariant closure reddens on three samples at once.
    app.set_compare(true);
    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(Vec::<ui::FloatExifPanel>::new())));
    app.set_info_open(false); // every OTHER sampler off: no docked panel, no stub, no float, no card
    app.set_raw_open(false);
    hover(&app, 700.0, 500.0);
    assert!(
        app.get_blur_sampler_mounted(),
        "in compare the control bar + pin labels are glass, so something IS sampling — without \
         this term Rust composes no backdrop and they render as bare tint over the photographs"
    );
    let bar_samples =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "GlassPanel::bdrop").count();
    assert_eq!(
        bar_samples, 3,
        "the compare bar and BOTH pin labels sample the backdrop (3 mounted samples with every \
         other glass surface closed) — found {bar_samples}"
    );
    lands_on_the_stage(&app, "v0.8.163: the compare control bar + its two pin labels");
    app.set_info_open(true);
    app.set_raw_open(true);
    app.set_compare(false);
    app.set_grid_open(false);
}

#[test]
fn backdrop_snapshot_tracks_scrolled_model_ids_arrival_and_finished_orientation() {
    use std::{
        cell::RefCell,
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400., 950.));
    app.set_empty_state(false);
    app.set_immersive(false);
    app.set_grid_open(true);
    app.set_film_visible(true);
    app.set_grid_cols(2);
    app.set_grid_dock_w(264.);
    app.set_grid_virtual_h(2000.);
    hover(&app, 700., 500.);
    let row = |id, valid| ui::FilmItem {
        idx: id,
        badge: "PNG".into(),
        valid,
        ..Default::default()
    };
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(vec![
        row(100, true),
        row(101, true),
        row(102, false),
        row(103, true),
    ])));
    app.set_grid_win_y(88.);
    app.set_grid_vp_y(-110.);
    app.set_film(slint::ModelRc::new(slint::VecModel::from(vec![
        row(500, true),
        row(501, true),
    ])));
    app.set_film_offset_px(-64.);
    let cache: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let gamut = RefCell::new(crate::meta::ShotGamuts::new());
    let rot = crate::support::RotState::new(true);
    rot.raw_mode.set(true);
    rot.base_raw.borrow_mut().insert(100, 3);
    rot.base.borrow_mut().insert(100, 1);
    let frost: crate::tick::FrostMap = Arc::new(Mutex::new(HashMap::new()));
    for id in [100, 101, 102, 103, 500, 501] {
        frost.lock().unwrap().insert_at(
            id,
            (
                Arc::from([255u8, 0, 0, 255]),
                1,
                1,
                falcon_color::Gamut::Srgb,
            ),
        );
    }
    let snapshot = || {
        crate::window_glass::backdrop_layers(&app, 0, false, 0, 0, &cache, &gamut, &rot, &frost, true, &crate::window_glass::Behind::default())
            .unwrap()
    };
    let layers = snapshot();
    let grid = layers.iter().find(|l| l.id == 100).unwrap();
    assert_eq!((grid.rect.x, grid.rect.y), (8., -22.));
    assert_eq!(
        grid.turns, 1,
        "thumbnail uses finished-image base even in RAW mode"
    );
    assert!(
        layers.iter().find(|l| l.id == 102).unwrap().mip.is_none(),
        "worker mip alone must not precede displayed thumbnail"
    );
    let film = layers.iter().find(|l| l.id == 500).unwrap();
    assert_eq!(film.rect.x, -64.);
    assert_eq!(film.rect.y, app.get_stage_h() + 11.);
    assert_eq!(film.clip.y, app.get_stage_h());
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(vec![
        row(100, true),
        row(101, true),
        row(102, true),
        row(103, true),
    ])));
    assert!(snapshot()
        .iter()
        .find(|l| l.id == 102)
        .unwrap()
        .mip
        .is_some());
    frost.lock().unwrap().insert_at(
        0,
        (
            Arc::from([0u8, 0, 255, 255]),
            1,
            1,
            falcon_color::Gamut::DisplayP3,
        ),
    );
    assert_eq!(
        snapshot()[0].mip.as_ref().unwrap().3,
        falcon_color::Gamut::DisplayP3,
        "stage fallback uses the thumb mip's own gamut"
    );
    assert!(
        crate::window_glass::backdrop_layers(&app, 0, false, 0, 0, &cache, &gamut, &rot, &frost, false, &crate::window_glass::Behind::default())
            .unwrap()[0]
            .mip
            .is_none(),
        "developer frost toggle still gates the fallback"
    );
    cache.borrow_mut().insert(
        0,
        crate::tick::FastEntry {
            rendition: Default::default(),
            img: slint::Image::default(),
            w: 1,
            h: 1,
            blur: Arc::from([0u8, 255, 0, 255]),
            bw: 1,
            bh: 1,
            dim: 2048,
            turns: 0,
        },
    );
    gamut.borrow_mut().insert(0, falcon_color::Gamut::Rec2020);
    assert_eq!(
        snapshot()[0].mip.as_ref().unwrap().0.as_ref(),
        [0, 255, 0, 255],
        "fast mip wins over thumb fallback"
    );
    assert_eq!(
        snapshot()[0].mip.as_ref().unwrap().3,
        falcon_color::Gamut::Rec2020
    );
    let guard = frost.lock().unwrap();
    assert!(
        crate::window_glass::backdrop_layers(&app, 0, false, 0, 0, &cache, &gamut, &rot, &frost, true, &crate::window_glass::Behind::default())
            .is_none(),
        "contention skips; UI must never block"
    );
    drop(guard);
}

/// "AS TODAY" WITH THE SWITCH OFF, pinned on a production `GlassPanel` (the probe fixture) and in the
/// window: the frosted backdrop shown, the `#1c1c1cc8` tint, the 55 % drop shadow cast, the `#333333`
/// rules and the `#cccccc` values; no glass Image mounted.
///
/// FALSIFIER: make any of `GlassPanel`'s five trial values differ while `glass` is false (e.g. the shadow
/// `transparent`), or mount the glass Images without `if root.glass-on`, and the matching assertion fails.
#[test]
fn the_floating_panels_keep_todays_look_with_the_glass_trial_off() {
    use i_slint_backend_testing::ElementHandle as E;
    let c = |b: slint::Brush| b.color();
    let rgba = |r: u8, g: u8, b: u8, a: u8| slint::Color::from_argb_u8(a, r, g, b);
    let app = boot(); // first: it arms this thread's testing platform, which the probe uses too
    let probe = GlassPanelProbe::new().expect("the probe");
    probe.set_hover_glass(true);
    probe.set_glass(false);
    assert!(probe.get_backdrop_shown(), "the frost is shown");
    assert_eq!(c(probe.get_tint_shown()), rgba(0x1c, 0x1c, 0x1c, 0xc8), "today's frost tint");
    assert_eq!(probe.get_shadow_shown(), rgba(0, 0, 0, 0x8c), "today's 55 % drop shadow");
    assert_eq!(c(probe.get_rule_ink()), rgba(0x33, 0x33, 0x33, 0xff), "today's rules");
    assert_eq!(c(probe.get_value_ink()), rgba(0xcc, 0xcc, 0xcc, 0xff), "today's values");
    probe.set_hover_glass(false);
    assert_eq!(c(probe.get_tint_shown()), rgba(0x17, 0x17, 0x17, 0xff), "a non-glass host keeps Theme.base");
    assert!(!probe.get_backdrop_shown());
    // …and while it is glass: no frost, no tint, no Slint shadow (the glass pass draws it), HAIRLINE 30,
    // values in the title's white.
    probe.set_hover_glass(true);
    probe.set_glass(true);
    assert!(!probe.get_backdrop_shown());
    assert_eq!(c(probe.get_tint_shown()).alpha(), 0);
    assert_eq!(probe.get_shadow_shown().alpha(), 0, "never a double shadow");
    assert_eq!(c(probe.get_rule_ink()), rgba(0xff, 0xff, 0xff, 0x4d), "HAIRLINE 30");
    assert_eq!(c(probe.get_value_ink()), rgba(0xf7, 0xf7, 0xf7, 0xff), "#f7f7f7");
    // Lane G, G4: a SOLID host (`hover-glass` false) keeps `Theme.base` whatever `glass` says unless it asks
    // for the big panels' rule (`solid-rest`): then no fill while its glass is drawn, today's solid otherwise.
    probe.set_hover_glass(false);
    probe.set_glass(true);
    assert_eq!(c(probe.get_tint_shown()), rgba(0x17, 0x17, 0x17, 0xff), "a solid host with its glass: Theme.base, as before");
    probe.set_solid_rest(true);
    assert_eq!(c(probe.get_tint_shown()).alpha(), 0, "a big panel with its glass: no fill of its own");
    assert_eq!(probe.get_shadow_shown().alpha(), 0, "and no Slint shadow");
    probe.set_glass(false);
    assert_eq!(c(probe.get_tint_shown()), rgba(0x17, 0x17, 0x17, 0xff), "a big panel without its glass: today's solid");
    assert_eq!(probe.get_shadow_shown(), rgba(0, 0, 0, 0x8c), "with today's shadow");
    probe.set_solid_rest(false);

    // The window, switch off, panels up.
    app.set_info_view(crate::support::INFO_VIEW_STANDARD);
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    let _glass = crate::glass_trial::Glass::with_values(&app, Default::default(), None, None);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    hover(&app, 700.0, 300.0);
    assert!(E::find_by_element_id(&app, "MainWindow::exifpanel").next().is_some(), "premise: the info panel is up");
    for id in [
        "MainWindow::glassinfo",
        "MainWindow::glassraw",
        "MainWindow::magstub / CornerStub::picture",
        "MainWindow::infostub / CornerStub::picture",
        "MainWindow::glasscull",
    ] {
        assert_eq!(crate::test_rig::find(&app, id).len(), 0, "{id}: no glass Image while off");
    }
    assert!(!app.get_glass_info().on && !app.global::<ui::GlassReg>().invoke_drawn_for(app.get_glass_info(), ui::GlassRect::default()));
}

/// THE GUARD AND THE PLACE. Each panel pushes its own laid-out rectangle (what the canvas is drawn
/// for); a slot drawn for exactly that rectangle lights the panel, and a slot drawn for any other one
/// (the frame before a resize catches up) keeps today's look; the glass Image lands where its slot says.
///
/// FALSIFIER: push `self.width` as the height, compare one edge less in `GlassReg.drawn-for`, or place the glass
/// Image at the panel's x instead of the slot's, and the matching assertion fails.
#[test]
fn a_panels_glass_is_used_only_for_the_rectangle_it_was_drawn_for() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    // Step 3: today's panels are the Today's layout ("Panels" starts at Pills, where the pills replace
    // the RAW / zoom panel).
    let mut today = crate::glass_trial::TrialValues { on: true, ..Default::default() };
    today.sel[crate::glass_trial::LAYOUT] = 0;
    let _glass = crate::glass_trial::Glass::with_values(&app, today, None, None);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    hover(&app, 700.0, 300.0);
    hover(&app, 700.0, 310.0);
    let origin = (app.get_stage_x(), app.get_content_top());
    for (id, geo) in [("MainWindow::exifpanel", crate::glass_wire_tests::stage_rect(&app, crate::glass_registry::GlassId::Info.index())), ("MainWindow::rawpanel", crate::glass_wire_tests::stage_rect(&app, crate::glass_registry::SceneHost::Raw.index()))] {
        let e = E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
        let (p, s) = (e.absolute_position(), e.size());
        assert!(s.width > 1.0 && s.height > 1.0, "premise: {id} is laid out");
        assert!(
            (geo.x + origin.0 - p.x).abs() < 0.01
                && (geo.y + origin.1 - p.y).abs() < 0.01
                && (geo.w - s.width).abs() < 0.01
                && (geo.h - s.height).abs() < 0.01,
            "{id}: pushed {geo:?} vs laid out {p:?} {s:?}"
        );
    }
    let geo = crate::glass_wire_tests::stage_rect(&app, crate::glass_registry::GlassId::Info.index());
    let slot = ui::GlassSlot {
        on: true,
        fx: geo.x,
        fy: geo.y,
        fw: geo.w,
        fh: geo.h,
        clip_x: 2,
        clip_y: 3,
        clip_w: 400,
        clip_h: 300,
        x: geo.x - 20.0,
        y: geo.y - 18.0,
        w: geo.w + 40.0,
        h: geo.h + 44.0,
        gen: 1,
    };
    let fits = |s: &ui::GlassSlot| app.global::<ui::GlassReg>().invoke_drawn_for(s.clone(), geo.clone());
    assert!(fits(&slot), "drawn for exactly this rectangle");
    for (what, s) in [
        ("x", ui::GlassSlot { fx: geo.x + 0.5, ..slot.clone() }),
        ("y", ui::GlassSlot { fy: geo.y - 1.0, ..slot.clone() }),
        ("width", ui::GlassSlot { fw: geo.w + 1.0, ..slot.clone() }),
        ("height", ui::GlassSlot { fh: geo.h + 9.0, ..slot.clone() }),
        ("off", ui::GlassSlot { on: false, ..slot.clone() }),
    ] {
        assert!(!fits(&s), "a slot drawn for another {what} is not used");
    }
    // The engine plans the slot for the panel's report (window px; `GlassSpot.scene-fits`), its tile in the stage.
    let w = crate::glass_registry::report(&app, crate::glass_registry::GlassId::Info).rect;
    app.set_glass_info(ui::GlassSlot { fx: w.x, fy: w.y, fw: w.w, fh: w.h, ..slot.clone() });
    hover(&app, 700.0, 320.0);
    let img = E::find_by_element_id(&app, "MainWindow::glassinfo").next().expect("the glass Image is mounted while on");
    let (p, s) = (img.absolute_position(), img.size());
    assert!(
        (p.x - (origin.0 + slot.x)).abs() < 0.01
            && (p.y - (origin.1 + slot.y)).abs() < 0.01
            && (s.width - slot.w).abs() < 0.01
            && (s.height - slot.h).abs() < 0.01,
        "the tile lands where its slot says: {p:?} {s:?}"
    );
}

/// THE REAL FRAME STEP ON A REAL GPU (child process, time limit): the first frame draws and lights the
/// panel's slot for its pushed rectangle; the same frame again draws NOTHING (the rule "nothing at
/// rest", through the entry point the app calls from `BeforeRendering`); a changed value draws again;
/// a loading photo keeps the glass; in A/B Compare the scene model lets the panel go to the real backdrop
/// (lane G: idle, no fallback) and a failed file falls back; a CPU picture is uploaded once and
/// redrawn only when it changes; the stale state is drawn through the pushed scrim; switching off writes
/// the log's lines (with logging on, the only time the log is written); and a
/// GPU error (a photo texture the glass cannot bind) switches the glass off for the session without a
/// panic (the test device keeps wgpu's default handler, which panics on any error that escapes).
///
/// FALSIFIER: drop the key comparison in `plan` (the second frame draws), forget to turn the slots off
/// on a fallback, compare CPU pictures by anything but identity or skip the early return in
/// `ensure_cpu_photo` (the same picture uploads again), remake the CPU texture on every upload (a new
/// texture for a same-size picture), pass zeros instead of `key.scrim` or drop the scrim's `changed`
/// handler (the stale row fails), drop the error scopes in `draw` (wgpu's handler panics) or the `stop`
/// on an error (the next frame draws again), or never write the window line on switch-off.
#[test]
fn the_glass_step_draws_once_keeps_falls_back_and_stops_on_a_gpu_error() {
    if !crate::hw_child::run_here(module_path!(), "the_glass_step_draws_once_keeps_falls_back_and_stops_on_a_gpu_error") {
        return;
    }
    use crate::glass_trial::{frame_stats, set_detail_for_tests, Glass, TrialValues, SHADOW};
    use slint::wgpu_29::wgpu;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = poll_until_ready(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("glass trial: no GPU adapter - skipping");
        return;
    };
    // The log's lines are read below: glass-perf.log is written only while logging is on (3 December 2026).
    set_detail_for_tests(Some(true));
    let ts = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let (device, queue) = poll_until_ready(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: ts,
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()), // the app's own device limits (fix 0)
        ..Default::default()
    }))
    .expect("device");
    // `samples` 4 makes a texture the glass cannot bind (its photo slot is a plain 2D texture): the
    // GPU error the last block needs, from a texture Slint itself accepts.
    let texture = |samples: u32| {
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glass-trial-test-photo"),
            size: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        slint::Image::try_from(t).expect("Slint imports it")
    };
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    let log = std::env::temp_dir().join(format!("falcon-glass-trial-rig-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let glass = Glass::with_values(&app, TrialValues { on: true, ..Default::default() }, None, Some(log.clone()));
    app.set_info_view(crate::support::INFO_VIEW_STANDARD);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_photo(texture(1));
    app.set_photo_ready(true);
    hover(&app, 700.0, 300.0);
    hover(&app, 700.0, 310.0);
    let dq = || Some((device.clone(), queue.clone()));
    let frame = |g: &std::rc::Rc<std::cell::RefCell<Glass>>| {
        g.borrow_mut().before_render(&app, dq());
        g.borrow_mut().after_render(&app);
    };
    let s0 = frame_stats();

    // ── the first frame draws, for the panel's own rectangle.
    frame(&glass);
    let s1 = frame_stats();
    assert_eq!(s1.draws, s0.draws + 1, "the first frame draws");
    let geo = crate::glass_registry::report(&app, crate::glass_registry::GlassId::Info).rect; // the slot is drawn for the panel's report (window px)
    assert!(app.global::<ui::GlassReg>().invoke_drawn_for(app.get_glass_info(), geo.clone()), "the info panel's slot is lit for it");
    assert!(app.get_glass_canvas().to_wgpu_29_texture().is_some(), "the canvas is imported once");

    // ── nothing at rest.
    frame(&glass);
    frame(&glass);
    let s2 = frame_stats();
    assert_eq!((s2.draws, s2.keeps), (s1.draws, s1.keeps + 2), "the same frame draws nothing");

    // ── a changed value draws again.
    glass.borrow_mut().pick(&app, SHADOW, 0);
    frame(&glass);
    assert_eq!(frame_stats().draws, s2.draws + 1, "a trial value changed");

    // ── a photo still loading is NOT a fallback any more (follow-up): photo-ready alone changes nothing.
    app.set_photo_ready(false);
    frame(&glass);
    assert_eq!(frame_stats().fallbacks, s2.fallbacks, "loading alone keeps the glass");
    assert!(app.get_glass_info().on);
    app.set_photo_ready(true);
    // ── Lane G, G2: in A/B Compare the real backdrop has the panel: the scene model is idle (no fallback)
    //    and its slot goes off.
    app.set_compare(true);
    frame(&glass);
    assert_eq!(frame_stats().fallbacks, s2.fallbacks, "A/B Compare: the scene model is idle, not falling back");
    assert!(!app.get_glass_info().on, "the scene model's slot goes off");
    app.set_compare(false);
    frame(&glass);
    assert!(app.get_glass_info().on, "and comes back");
    // ── a failed file still falls back: today's look for that frame.
    app.set_cur_failed(true);
    frame(&glass);
    assert_eq!(frame_stats().fallbacks, s2.fallbacks + 1);
    assert!(!app.get_glass_info().on, "the slot goes off: the panel shows today's look");
    app.set_cur_failed(false);
    frame(&glass);
    assert!(app.get_glass_info().on, "and comes back");

    // ── a CPU picture on the stage (the stand-in): uploaded once, drawn; the same picture again
    //    uploads and draws nothing; another picture of the same size draws again in the same texture.
    let cpu = |seed: u8| {
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(32, 24);
        for (i, b) in buf.make_mut_bytes().iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(seed) | 0x03;
        }
        slint::Image::from_rgba8(buf)
    };
    let a = cpu(7);
    let c0 = frame_stats();
    app.set_photo(a.clone());
    frame(&glass);
    let c1 = frame_stats();
    assert_eq!((c1.draws, c1.uploads, c1.cpu_textures), (c0.draws + 1, c0.uploads + 1, c0.cpu_textures + 1), "a CPU picture draws");
    assert!(app.get_glass_info().on, "the panel shows its glass over the stand-in");
    app.set_photo(a.clone());
    frame(&glass);
    frame(&glass);
    let c2 = frame_stats();
    assert_eq!((c2.draws, c2.uploads, c2.keeps), (c1.draws, c1.uploads, c1.keeps + 2), "the same picture draws and uploads nothing");
    // …and a redraw for another reason (a value changed) reuses the uploaded picture.
    glass.borrow_mut().pick(&app, SHADOW, 1);
    frame(&glass);
    let c2 = frame_stats();
    assert_eq!((c2.draws, c2.uploads), (c1.draws + 1, c1.uploads), "redrawn over the same picture without uploading it again");
    app.set_photo(cpu(11));
    frame(&glass);
    let c3 = frame_stats();
    assert_eq!((c3.draws, c3.uploads, c3.cpu_textures), (c2.draws + 1, c2.uploads + 1, c2.cpu_textures), "same size: drawn again, no new texture");

    // ── the stale state: the previous photo under the scrim, with the scrim's colour as drawn.
    app.set_photo(texture(1));
    app.set_stage_stale(true);
    app.set_cur_loading(true);
    hover(&app, 700.0, 330.0);
    let pushed = app.get_glass_scrim().color();
    assert!(pushed.alpha() > 0, "premise: the mounted scrim's colour, as drawn");
    frame(&glass);
    let want = [pushed.red(), pushed.green(), pushed.blue(), pushed.alpha()].map(|c| f32::from(c) / 255.0);
    assert_eq!(glass.borrow().last_scrim(), Some(want), "the glass is drawn through this frame's scrim");
    assert!(app.get_glass_info().on, "and shown");
    app.set_cur_loading(false);
    app.set_stage_stale(false);
    hover(&app, 700.0, 340.0);
    assert_eq!(app.get_glass_scrim().color().alpha(), 0, "the scrim gone, its colour cleared");
    frame(&glass);
    assert_eq!(glass.borrow().last_scrim(), Some([0.0; 4]));

    // ── a failed GPU read-back (a lost device) ends the timestamps, never the app: the next frames
    //    run, and the window's line says why there are no GPU times. FALSIFIER: free a FAILED slot
    //    for reuse instead of dropping the ring (the next `map_async` on it asserts "Buffer is already
    //    mapped" inside `after_render`).
    let had_ring = glass.borrow_mut().fail_a_readback();
    for _ in 0..6 {
        glass.borrow_mut().pick(&app, SHADOW, frame_stats().draws as usize % 4);
        frame(&glass);
    }
    assert!(app.get_glass_info().on, "the glass goes on after a failed read-back");

    // ── switching off writes the window's line, the start line before it and the off line after.
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    glass.borrow_mut().set_on(&app, false);
    assert!(!app.get_glass_info().on && app.get_glass_canvas().size().width == 0, "off frees the canvas");
    let text = wait_for(&log, "switched off");
    let started = text.find("new glass started").expect("the start line");
    let window = text.find("updates=").expect("a window line");
    let off = text.find("new glass switched off").expect("the off line");
    assert!(started < window && window < off, "{text}");
    assert!(text.contains("shadow=55%"), "the values are on the line: {text}");
    if !ts.is_empty() {
        assert!(text.contains("gpu_times=timestamps"), "with timestamps: {text}");
    }
    if had_ring {
        assert!(text.contains("GPU times stopped for this session"), "the failed read-back is on the line: {text}");
    }

    // ── a GPU error switches the glass off for the session (no panic).
    glass.borrow_mut().set_on(&app, true);
    app.set_photo(texture(4));
    frame(&glass);
    assert!(app.get_glass_note().contains("Stopped for this session"), "{}", app.get_glass_note());
    assert!(!app.get_glass_info().on, "today's look");
    let s3 = frame_stats();
    app.set_photo(texture(1));
    frame(&glass);
    assert_eq!(frame_stats(), s3, "stopped for the session: nothing more is drawn");
    let _ = wait_for(&log, "stopped for this session");
    let _ = std::fs::remove_file(&log);
    set_detail_for_tests(None);
}

/// THE STALE LOADING SCRIM (13 November 2026, the darkened glass's window check: every scene-fed glass surface
/// read #0a0a0a at 187 / 255 long after the loading scrim had left the screen). The glass reads the scrim
/// AS DRAWN (`glass-scrim`); it must be the scrim on screen in every frame, and transparent once the scrim is
/// gone, whenever the photo lands: before, during or after the scrim's fade, in the orders the tick sets
/// `cur-loading` and `stage-stale` (`render_display.rs`: `cur-loading` first, then `stage-stale`, in one tick). The
/// scrim itself looks as before: mounted with `stage-stale` already true it is at full strength at once,
/// mounted with it false it is clear at once (whatever the scrim before it did); while mounted a change of
/// `stage-stale` fades.
/// The fault was measured in the real window and NOT reproduced here (the testing backend's order of
/// handlers always let the old push lose to the clear); this pins the binding that replaced the push.
/// FALSIFIER: push `glass-scrim` from the scrim's own handlers again, or bind it without the mount gate (it
/// stays dark after the photo lands), or give the root colour a plain `animate` (a mount fades in from the
/// last scrim's value).
#[test]
fn the_glass_reads_the_loading_scrim_as_drawn_and_nothing_once_it_is_gone() {
    let app = boot();
    app.set_motion_ui(true);
    // The rest of a frame as the app runs it: the animations have advanced by `ms`; Slint runs the change
    // handlers; THEN the frame visits the item tree, which is when an `if` whose condition went false drops
    // its element.
    let step = |ms: u64| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        hover(&app, 600.0, 400.0);
        app.get_glass_scrim().color()
    };
    const FRAME: u64 = 8;
    let full = slint::Color::from_argb_u8(0xc0, 0x0a, 0x0a, 0x0a);
    // (what the case is, the ticks: (cur-loading, stage-stale, then frames to let pass before the next tick))
    type Case = (&'static str, &'static [(bool, bool, u64)]);
    let cases: [Case; 5] = [
        // At start-up: the stage stale at once (no picture yet), then a stand-in (the scrim fades out), and the
        // photo lands in the next tick: the fade has run one frame.
        ("start-up: the photo one frame into the fade-out", &[(true, true, 3), (true, false, 0), (false, false, 0)]),
        // The photo lands in the same tick as the stage stops being stale.
        ("the photo and the stand-in in one tick", &[(true, true, 3), (false, false, 0)]),
        // Loading over a stand-in, the stage goes stale (the scrim fades in), the photo lands 5 frames into it.
        ("the photo during the fade-in", &[(true, false, 3), (true, true, 5), (false, false, 0)]),
        // The photo lands 5 frames into a fade-out.
        ("the photo during the fade-out", &[(true, true, 3), (true, false, 5), (false, false, 0)]),
        // A scrim that ended stale, then a load over a stand-in: clear at once, no fade from the last scrim.
        ("a clear load after a stale one", &[(true, true, 3), (false, false, 0), (true, false, 3), (false, false, 0)]),
    ];
    for set_first in [false, true] {
        for (what, ticks) in cases {
            app.set_cur_loading(false);
            app.set_stage_stale(false);
            step(1000);
            assert_eq!(step(FRAME).alpha(), 0, "{what}: premise, no scrim");
            let mut was_loading = false;
            for &(loading, stale, frames) in ticks {
                // The frame's animation tick first, then the Rust tick sets the values (`render_display.rs`: `cur-loading`,
                // then `stage-stale`), then the change handlers and the frame.
                if !set_first {
                    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(FRAME));
                }
                app.set_cur_loading(loading);
                app.set_stage_stale(stale);
                let c = step(if set_first { FRAME } else { 0 });
                if loading && !was_loading {
                    let want = if stale { full } else { slint::Color::from_argb_u8(0, 0, 0, 0) };
                    assert_eq!(c.alpha(), want.alpha(), "{what} ({set_first}): mounted, at its strength at once");
                    if stale {
                        assert_eq!(c, full, "{what} ({set_first}): mounted stale, the scrim at full strength");
                    }
                }
                if !loading {
                    assert_eq!(c.alpha(), 0, "{what} ({set_first}): the photo landed, the glass reads no scrim");
                }
                was_loading = loading;
                for _ in 0..frames {
                    step(FRAME);
                }
            }
            // The photo has landed: the glass reads no scrim, in the next frames and after any fade would have ended.
            for (n, c) in [step(FRAME), step(FRAME), step(500)].into_iter().enumerate() {
                assert_eq!(c.alpha(), 0, "{what} ({set_first}): no scrim {n} frames after the photo");
            }
        }
    }
    // While mounted, a change of `stage-stale` fades (the scrim as drawn, as before), both ways.
    app.set_cur_loading(true);
    app.set_stage_stale(false);
    step(1000);
    app.set_stage_stale(true);
    step(0);
    let mid = step(40);
    assert!(mid.alpha() > 0 && mid.alpha() < 0xc0, "fading in: {mid:?}");
    assert_eq!(step(1000), full, "faded in");
    app.set_stage_stale(false);
    step(0);
    let mid = step(40);
    assert!(mid.alpha() > 0 && mid.alpha() < 0xc0, "fading out: {mid:?}");
    assert_eq!(step(1000).alpha(), 0, "faded out");
    app.set_cur_loading(false);
    app.set_stage_stale(false);
    step(1000);
}

/// SLINT RUNS THE PANELS' `changed` HANDLERS BEFORE EVERY RENDER. `WindowInner::draw_contents` (the call
/// FemtoVG renders inside, `BeforeRendering` included) first calls `ensure_tree_instantiated`, which
/// instantiates every `if` and runs every pending change handler. So the rectangle a panel pushes is
/// already this frame's when the glass is drawn: on a view change, on a window resize and on a fresh
/// mount, each made here with NO handler run between the change and the render.
///
/// FALSIFIER: drop the info panel's `changed glass-geo` handler or its `init` push, or push a value
/// derived from anything but its own laid-out rectangle, and the in-render comparison fails.
#[test]
fn the_panels_rectangles_are_this_frames_inside_the_render() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(0);
    hover(&app, 700.0, 300.0);
    hover(&app, 700.0, 310.0);
    let live = |a: &ui::MainWindow| {
        let e = E::find_by_element_id(a, "MainWindow::exifpanel").next().expect("the info panel is mounted");
        let (p, s) = (e.absolute_position(), e.size());
        (p.x - a.get_stage_x(), p.y - a.get_content_top(), s.width, s.height)
    };
    let pushed = |a: &ui::MainWindow| {
        let g = crate::glass_wire_tests::stage_rect(a, crate::glass_registry::GlassId::Info.index());
        (g.x, g.y, g.w, g.h)
    };
    let in_render = |a: &ui::MainWindow| {
        i_slint_core::window::WindowInner::from_pub(a.window())
            .draw_contents(|_, _| (pushed(a), live(a)))
            .expect("a component to render")
    };
    let close = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01
    };
    assert!(close(pushed(&app), live(&app)), "premise: settled");

    // (1) a view change: Simple → Standard, the panel grows; no handler has run yet.
    app.set_info_view(1);
    assert!(!close(pushed(&app), live(&app)), "premise: before the render the pushed rectangle is the old one");
    let (p, l) = in_render(&app);
    assert!(close(p, l), "view change: inside the render the pushed rectangle is this frame's ({p:?} vs {l:?})");

    // (2) a window resize.
    app.window().set_size(slint::LogicalSize::new(1100.0, 760.0));
    let (p, l) = in_render(&app);
    assert!(close(p, l), "resize: inside the render the pushed rectangle is this frame's ({p:?} vs {l:?})");

    // (3) a fresh mount: minimised, settled, then expanded straight into a render.
    app.set_info_min(true);
    hover(&app, 600.0, 300.0);
    app.set_info_min(false);
    let (p, l) = in_render(&app);
    assert!(close(p, l), "mount: inside the render the pushed rectangle is the new panel's ({p:?} vs {l:?})");
}

fn poll_until_ready<F: std::future::Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// The glass trial's log, once it holds `needle` (its writer is a thread of its own).
fn wait_for(path: &std::path::Path, needle: &str) -> String {
    let start = std::time::Instant::now();
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return text;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{needle:?} never reached {}: {text}", path.display());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

// ─────────────────────────────────────────────────────────────────────────────────────────────────────
// GLASS TRIAL, STEP 3 (BRIEF-3, 12 November 2026): the owner's two pills on the stage's bottom corners,
// the opened panel's new grid, the bottom edge's two ends, and the "Under the pointer" row. All of it only
// while the switch is on and "Panels" says Pills; otherwise the app is as at `b50227d`.
// ─────────────────────────────────────────────────────────────────────────────────────────────────────

/// The owner's sample text on the board (`one-bar/sizes.png`).
fn glass_sample_brief() -> ui::ExifBrief {
    ui::ExifBrief {
        camera: "Canon EOS R6m2".into(),
        shutter: "1/250 s".into(),
        iso: "ISO 400".into(),
        lens: "RF24-70mm F2.8 L IS USM".into(),
        focal: "50 mm".into(),
        wb: "AWB 5650K".into(),
        ev: "0 EV".into(),
        aperture: "f/4".into(),
        datetime: "2026-10-03 18:22:05".into(),
        colorspace: "sRGB".into(),
        artist: "Author".into(),
        files: "RAW 25 MB · JPG 8 MB".into(),
        dims: "6000 × 4000".into(),
    }
}

/// A window of `w` x `h` with the sample photo's details, the panels on (the info panel in `view`), the
/// glass trial's switch at `on` and its Panels row at `pills`. Interface motion off, so every width and
/// fade lands at once.
fn glass_pills_rig(
    w: f32,
    h: f32,
    on: bool,
    pills: bool,
    view: i32,
) -> (ui::MainWindow, std::rc::Rc<std::cell::RefCell<crate::glass_trial::Glass>>) {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(w, h));
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_film_visible(true);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(view);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_raw(true);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_zoom_pct(23);
    app.set_zoom_pct_valid(true);
    app.set_info_name("IMG_1017".into());
    app.set_exif_brief(glass_sample_brief());
    app.set_cs_chip("sRGB".into());
    let mut v = crate::glass_trial::TrialValues { on, ..Default::default() };
    v.sel[crate::glass_trial::LAYOUT] = usize::from(pills);
    let glass = crate::glass_trial::Glass::with_values(&app, v, None, None);
    hover(&app, w / 2.0, h / 3.0);
    hover(&app, w / 2.0, h / 3.0 + 1.0);
    (app, glass)
}

/// An element's box in STAGE logical px: (x, y, w, h).
fn stage_box(app: &ui::MainWindow, e: &i_slint_backend_testing::ElementHandle) -> (f32, f32, f32, f32) {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x - app.get_stage_x(), p.y - app.get_content_top(), s.width, s.height)
}

fn glass_count(app: &ui::MainWindow, id: &str) -> usize {
    i_slint_backend_testing::ElementHandle::find_by_element_id(app, &format!("MainWindow::{id}")).count()
}

/// THE PILLS ON THE STAGE'S CORNERS, AT THEIR SIZES (BRIEF-3 sections 2 and 3; `one-bar/sizes.png`). At 960
/// and 1440 wide and for a landscape and a portrait photo: the left pill 18 px from the stage's left
/// and bottom, the right pill 18 px from its right and bottom, both 34 high; the right pill SHORT at 228
/// with the pointer away, EXTENDED under the pointer to the sample's width (585 with Inter) with its
/// right edge and marks where they were. The left pill hugs the format, the zoom control and the colour space. Every
/// label inside its pill; the marks at the board's offsets from the right edge.
///
/// FALSIFIER: anchor the right pill's x to anything but `parent.width - self.width - 18px` (the right
/// edge moves when it extends), size a mark from the left (the marks move when it extends), let the
/// photo's aspect reach a pill, change a gap of the SHORT layout (228 fails), or drop a value from the
/// extended row (its label is not found inside the pill).
#[test]
fn the_glass_pills_sit_on_the_stage_corners_at_their_sizes() {
    use i_slint_backend_testing::ElementHandle as E;
    for (w, h) in [(960.0f32, 600.0f32), (1440.0, 900.0)] {
        for aspect in [1.5f32, 2.0 / 3.0] {
            let (app, _g) = glass_pills_rig(w, h, true, true, 0);
            // The board's numbers are the pill as built: the Pill values row's "Sketch" step (brief 4, T2).
            app.invoke_glass_pick(crate::glass_trial::PILL_VALUES as i32, 0);
            app.set_img_aspect(aspect);
            hover(&app, w / 2.0, h / 3.0);
            let (sw, sh) = (app.get_stage_w(), app.get_stage_h());
            let l = stage_box(&app, &one(&app, "MainWindow::glpill"));
            let r = stage_box(&app, &one(&app, "MainWindow::grpill"));
            let at = format!("{w} x {h}, aspect {aspect:.2}");
            assert_eq!((l.0, l.1 + l.3, l.3), (18.0, sh - 18.0, 34.0), "{at}: the left pill on the stage's bottom-left corner");
            assert_eq!((r.0 + r.2, r.1 + r.3, r.3), (sw - 18.0, sh - 18.0, 34.0), "{at}: the right pill on the bottom-right corner");
            assert_eq!(r.2, 228.0, "{at}: SHORT with the pointer away and the pin off");
            // "Fit 23 %" in Inter, with the Compare bar's zoom button and its padding.
            // The shared sample has 180 px of format, gaps and colour space.
            let zoom_w = stage_box(&app, &one(&app, "MainWindow::lpzoom")).2;
            assert!((l.2 - (180.0 + zoom_w)).abs() <= 0.5, "{at}: the left pill hugs the sample ({:.1} px)", l.2);
            assert!((app.get_lpill_w() - l.2).abs() < 0.01, "{at}: the bottom edge uses the left pill's own width");
            // the marks, from the right edge (the board): flag at 216, reject 188, stars 159 (87 wide),
            // the dots' 28 px button at 61, the pin's at 34; each icon centred on the pill's middle line.
            let right = r.0 + r.2;
            let marks = |app: &ui::MainWindow| -> Vec<(f32, f32)> {
                ["rpflag", "rprej", "rpdots", "rppin"]
                    .iter()
                    .map(|id| {
                        let b = stage_box(app, &one(app, &format!("MainWindow::{id}")));
                        (right - b.0, b.1 + b.3 / 2.0)
                    })
                    .collect()
            };
            let mid = r.1 + 17.0;
            assert_eq!(marks(&app), vec![(222.0, mid), (194.0, mid), (61.0, mid), (34.0, mid)], "{at}: the marks' buttons");
            let stars = E::find_by_element_id(&app, "CullStarCell::starbox")
                .map(|e| stage_box(&app, &e))
                .find(|b| b.1 > r.1 - 1.0 && b.1 < r.1 + r.3)
                .expect("the pill's stars");
            // The stars DRAW at 15 px at an 18 px pitch (20 px boxes overlapping by 2): the cell starts 2.5 px
            // before the first drawn star, 159 px in from the right edge.
            assert_eq!((right - stars.0, stars.2), (161.5, 92.0), "{at}: five 15 px stars at an 18 px pitch");
            assert!((stars.1 + stars.3 / 2.0 - mid).abs() < 0.01, "{at}: the stars on the middle line");
            for t in ["JPG", "RAW", "Fit", "23", "%", "sRGB"] {
                let inside = E::find_by_accessible_label(&app, t).map(|e| stage_box(&app, &e)).any(|b| {
                    b.0 >= l.0 - 0.01 && b.0 + b.2 <= l.0 + l.2 + 0.01 && b.1 >= l.1 - 0.01 && b.1 + b.3 <= l.1 + l.3 + 0.01
                });
                assert!(inside, "{at}: {t:?} inside the left pill");
            }

            // EXTENDED under the pointer: the right edge and the marks stay; the name and values join.
            hover(&app, app.get_stage_x() + right - 100.0, app.get_content_top() + mid);
            let x = stage_box(&app, &one(&app, "MainWindow::grpill"));
            assert_eq!(x.0 + x.2, right, "{at}: the right edge never moves");
            assert_eq!(x.2, app.get_rpill_ext_w(), "{at}: extended to its full width");
            // The measured numbers, for the round's report (`--nocapture`).
            eprintln!(
                "glass pills {at}: left {:.2}, right short {:.0}, extended {:.2}, name {:.2} of {:.2}, edge ends {:.2} / {:.2}",
                l.2, r.2, x.2, app.get_rpill_name_w(), app.get_rpill_name_nat(), app.get_edge_lend(), app.get_edge_rend()
            );
            assert_eq!(marks(&app), vec![(222.0, mid), (194.0, mid), (61.0, mid), (34.0, mid)], "{at}: the marks keep their places");
            if w >= 1440.0 {
                assert!((x.2 - 585.0).abs() <= 15.0, "{at}: the sample's extended width with Inter {:.1}", x.2);
                assert_eq!(app.get_rpill_name_w(), app.get_rpill_name_nat(), "{at}: the name is not elided at this width");
            } else {
                assert!(app.get_rpill_name_w() <= app.get_rpill_name_nat(), "{at}: the name may elide here");
            }
            for t in ["IMG_1017", "1/250 s", "f/4", "ISO 400", "50 mm", "0 EV"] {
                let b = E::find_by_accessible_label(&app, t)
                    .map(|e| stage_box(&app, &e))
                    .find(|b| b.1 >= x.1 - 0.01 && b.1 + b.3 <= x.1 + x.3 + 0.01)
                    .unwrap_or_else(|| panic!("{at}: {t:?} in the extended pill"));
                assert!(b.0 >= x.0 + 11.99 && b.0 + b.2 <= right - 246.0 + 0.01, "{at}: {t:?} inside the pill and left of the marks: {b:?} in {x:?}");
            }
            // The name starts 12 px in; the values end 30 px before the flag's 16 px icon.
            let name = E::find_by_accessible_label(&app, "IMG_1017").map(|e| stage_box(&app, &e)).find(|b| b.1 >= x.1 - 0.01).expect("the name");
            assert!((name.0 - (x.0 + 12.0)).abs() <= 1.0, "{at}: the name 12 px from the pill's left edge ({:.2})", name.0 - x.0);
            let ev = E::find_by_accessible_label(&app, "0 EV").map(|e| stage_box(&app, &e)).find(|b| b.1 >= x.1 - 0.01).expect("0 EV");
            assert!((right - 216.0 - (ev.0 + ev.2) - 30.0).abs() < 0.01, "{at}: 30 px between the values and the flag");
        }
    }
}

/// THE PIN, THE THREE DOTS AND EVERY WAY BACK (BRIEF-3 sections 2 and 4), through the real controls: the
/// pill extends under the pointer and returns to SHORT when the pointer leaves; the pin keeps it extended
/// (and reaches the trial's file through its callback) until it is pressed again; the dots open today's
/// panel in Standard (the right pill gives way to it, the left pill stays); the panel's down arrow and its
/// "-" both lead back to the pill; "…" still toggles the Full list; the i key toggles pill and panel and
/// from the Simple pill opens Standard; "Floating panels: Hidden" hides both pills.
///
/// FALSIFIER: extend on `hot` without the pin term, write the pin without its callback, open the panel
/// from the dots without setting Standard (the panel never mounts from Simple), let the panel mount in
/// the Simple view, or make the i key minimise from the Simple pill.
#[test]
fn the_glass_pill_pin_dots_and_every_way_back() {
    use i_slint_core::items::PointerEventButton::Left;
    let (app, glass) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let centre = |app: &ui::MainWindow, id: &str| {
        let e = one(app, &format!("MainWindow::{id}"));
        let (p, s) = (e.absolute_position(), e.size());
        (p.x + s.width / 2.0, p.y + s.height / 2.0)
    };
    let width = |app: &ui::MainWindow| one(app, "MainWindow::grpill").size().width;
    // The panel's header buttons sit in a layout, so they are read through their own TouchArea at x = 0
    // (review-checklists section 3): the three rightmost in the header row, left to right "…", the
    // chevron, "-".
    let header = |app: &ui::MainWindow, k: usize| {
        let panel = one(app, "MainWindow::exifpanel");
        let (pp, ps) = (panel.absolute_position(), panel.size());
        let mut tas: Vec<(f32, f32)> = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "IconBtn::ta")
            .map(|e| (e.absolute_position(), e.size()))
            .filter(|(p, s)| p.x >= pp.x && p.x + s.width <= pp.x + ps.width && p.y >= pp.y && p.y < pp.y + 50.0)
            .map(|(p, s)| (p.x + s.width / 2.0, p.y + s.height / 2.0))
            .collect();
        tas.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(tas.len(), 3, "the header's three buttons");
        tas[k]
    };
    let away = |app: &ui::MainWindow| hover(app, 700.0, 300.0);
    // under the pointer, and back
    let (dx, dy) = centre(&app, "rpdots");
    hover(&app, dx, dy);
    assert!(width(&app) > 228.0, "extended under the pointer");
    away(&app);
    assert_eq!(width(&app), 228.0, "short again when the pointer leaves");
    // the pin
    let (px, py) = centre(&app, "rppin");
    click(&app, px, py, Left);
    assert!(app.get_glass_pin() && glass.borrow().values.pin, "the pin is on, in the trial's values (its file)");
    away(&app);
    assert_eq!(width(&app), app.get_rpill_ext_w(), "the pin keeps it extended with the pointer away");
    let (px, py) = centre(&app, "rppin");
    click(&app, px, py, Left);
    away(&app);
    assert!(!app.get_glass_pin() && !glass.borrow().values.pin);
    assert_eq!(width(&app), 228.0, "unpinned: short again");

    // the dots open today's panel in Standard; the left pill stays
    let (dx, dy) = centre(&app, "rpdots");
    click(&app, dx, dy, Left);
    away(&app);
    assert_eq!((app.get_info_min(), app.get_info_view()), (false, 1), "not minimised, Standard (it was Simple)");
    assert_eq!((glass_count(&app, "exifpanel"), glass_count(&app, "grpill"), glass_count(&app, "glpill")), (1, 0, 1));
    // the panel's down arrow -> the pill
    let (cx, cy) = header(&app, 1);
    click(&app, cx, cy, Left);
    away(&app);
    assert_eq!((glass_count(&app, "exifpanel"), glass_count(&app, "grpill")), (0, 1), "the down arrow leads back to the pill");
    // dots again, then "-" -> the pill
    let (dx, dy) = centre(&app, "rpdots");
    click(&app, dx, dy, Left);
    away(&app);
    let (mx, my) = header(&app, 2);
    click(&app, mx, my, Left);
    away(&app);
    assert!(app.get_info_min(), "the '-' minimises, as today");
    assert_eq!((glass_count(&app, "exifpanel"), glass_count(&app, "grpill"), glass_count(&app, "infostub")), (0, 1, 0), "…which is the pill now, not the stub");
    // dots from the minimised pill: the view it had (Standard)
    let (dx, dy) = centre(&app, "rpdots");
    click(&app, dx, dy, Left);
    away(&app);
    assert_eq!((app.get_info_min(), app.get_info_view(), glass_count(&app, "exifpanel")), (false, 1, 1));
    // "…" still toggles the Full list, in the panel
    let (ex, ey) = header(&app, 0);
    click(&app, ex, ey, Left);
    away(&app);
    assert_eq!((app.get_info_view(), glass_count(&app, "exifpanel")), (2, 1), "Full, still the panel");
    let (ex, ey) = header(&app, 0);
    click(&app, ex, ey, Left);
    away(&app);
    assert_eq!(app.get_info_view(), 1);

    // the i key (the one dispatch body main.rs calls)
    let (info_left, pms) = (std::cell::Cell::new(0), std::cell::Cell::new((false, false, 1)));
    crate::operation_notices::apply_info_key(&app, &info_left, &pms);
    away(&app);
    assert_eq!((glass_count(&app, "exifpanel"), glass_count(&app, "grpill")), (0, 1), "i: panel -> pill");
    crate::operation_notices::apply_info_key(&app, &info_left, &pms);
    away(&app);
    assert_eq!((glass_count(&app, "exifpanel"), glass_count(&app, "grpill")), (1, 0), "i: pill -> panel");
    app.set_info_min(false);
    app.set_info_view(0);
    away(&app);
    assert_eq!(glass_count(&app, "grpill"), 1, "Simple is the pill");
    crate::operation_notices::apply_info_key(&app, &info_left, &pms);
    away(&app);
    assert_eq!((app.get_info_min(), app.get_info_view(), glass_count(&app, "exifpanel")), (false, 1, 1), "i from the Simple pill opens Standard");

    // "Floating panels: Hidden" hides both pills
    app.set_info_open(false);
    app.set_raw_open(false);
    away(&app);
    assert_eq!((glass_count(&app, "grpill"), glass_count(&app, "glpill"), glass_count(&app, "exifpanel")), (0, 0, 0));
}

/// THE OPENED PANEL'S GRID (BRIEF-3 section 4, `as_chosen_19.png`): rows 1 to 3 as today; row 4 the date,
/// then the author; row 5 the pixel size, then the file sizes; both divided where rows 1 and 3 have their
/// first divider; the colour space no longer in the panel. Today's grid (switch off) is unchanged.
///
/// FALSIFIER: put the author or the file sizes in column 1, span the date over three columns (no row-4
/// divider at column 2), or leave the colour-space cell in the Pills grid.
#[test]
fn the_glass_pills_panel_grid_has_the_owners_rows_four_and_five() {
    use i_slint_backend_testing::ElementHandle as E;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 1);
    let panel = stage_box(&app, &one(&app, "MainWindow::exifpanel"));
    assert_eq!(glass_count(&app, "pillgrid"), 1, "the Pills layout's grid");
    let b = |id: &str| stage_box(&app, &one(&app, &format!("MainWindow::{id}")));
    let (date, sep4, artist, dims, sep5, files) = (b("pgdate"), b("pgsep4"), b("pgartist"), b("pgdims"), b("pgsep5"), b("pgfiles"));
    // row 4 above row 5, each a date-size cell, a divider, then a cell spanning to the right
    assert!(date.1 < dims.1 && (date.1 - artist.1).abs() < 0.01 && (dims.1 - files.1).abs() < 0.01);
    // the first divider of rows 1 and 3: the leftmost column rule in the grid's first row
    let first_rule = E::find_by_element_type_name(&app, "BriefSep")
        .map(|e| stage_box(&app, &e))
        .filter(|r| r.0 > panel.0 && r.0 < panel.0 + panel.2 && r.1 < date.1 - 1.0)
        .map(|r| r.0)
        .fold(f32::INFINITY, f32::min);
    assert!((sep4.0 - first_rule).abs() < 0.01 && (sep5.0 - first_rule).abs() < 0.01, "rows 4 and 5 divided at the first divider ({first_rule}): {sep4:?} {sep5:?}");
    assert!(artist.0 > sep4.0 && files.0 > sep5.0 && date.0 < sep4.0 && dims.0 < sep5.0);
    assert!(date.0 + date.2 <= sep4.0, "the date fits its column");
    for (t, want) in [("2026-10-03 18:22:05", date), ("Author", artist), ("6000 × 4000", dims), ("RAW 25 MB · JPG 8 MB", files)] {
        assert!(E::find_by_accessible_label(&app, t).any(|e| { let x = stage_box(&app, &e); (x.0 - want.0).abs() < 0.01 && (x.1 - want.1).abs() < 0.01 }), "{t:?}");
    }
    let in_panel = |t: &str| E::find_by_accessible_label(&app, t).map(|e| stage_box(&app, &e)).any(|x| x.0 >= panel.0 && x.0 < panel.0 + panel.2 && x.1 >= panel.1 && x.1 < panel.1 + panel.3);
    assert!(!in_panel("sRGB"), "the colour space has left the panel (it is the left pill's tag)");
    // Today's grid, switch off: unchanged, the colour space in it, no pills grid.
    let (app, _g) = glass_pills_rig(1440.0, 900.0, false, true, 1);
    let panel = stage_box(&app, &one(&app, "MainWindow::exifpanel"));
    assert_eq!(glass_count(&app, "pillgrid"), 0);
    assert!(E::find_by_accessible_label(&app, "sRGB").map(|e| stage_box(&app, &e)).any(|x| x.0 >= panel.0 && x.1 >= panel.1 && x.1 < panel.1 + panel.3));
}

/// THE SELECTION GLOW, BEHAVIOUR (the owner's LIGHTBOX; it replaces "the pill's marks are single-photo
/// always"). While a selection is armed — the same `bulk-actions-armed` that arms the opened panel's row
/// — the pill's flag, reject and stars go through that row's own doors (`bulk-mark`, `bulk-rate-ask`)
/// with its meaning; not armed, through the single-photo ones as before.
///
/// FALSIFIER: leave a mark on its single-photo door while armed (or the other way round).
#[test]
fn the_glass_pill_marks_act_on_the_selection_while_armed() {
    use i_slint_core::items::PointerEventButton::Left;
    use std::cell::RefCell;
    use std::rc::Rc;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = log.clone();
    app.on_set_flag(move |v| l.borrow_mut().push(format!("flag {v}")));
    let l = log.clone();
    app.on_set_reject(move |v| l.borrow_mut().push(format!("reject {v}")));
    let l = log.clone();
    app.on_set_rating(move |v| l.borrow_mut().push(format!("rate {v}")));
    let l = log.clone();
    app.on_bulk_mark(move |k| l.borrow_mut().push(format!("bulk-mark {k}")));
    let l = log.clone();
    app.on_bulk_rate_ask(move |k| l.borrow_mut().push(format!("bulk-rate {k}")));
    let press_all = |app: &ui::MainWindow| {
        for id in ["rpflag", "rprej"] {
            let e = one(app, &format!("MainWindow::{id}"));
            let (p, s) = (e.absolute_position(), e.size());
            hover(app, p.x + s.width / 2.0, p.y + s.height / 2.0);
            click(app, p.x + s.width / 2.0, p.y + s.height / 2.0, Left);
        }
        let third = glass_pill_star_boxes(app)[2];
        click(app, third.0 + third.2 / 2.0, third.1 + third.3 / 2.0, Left);
        hover(app, 700.0, 300.0);
    };
    press_all(&app);
    assert_eq!(*log.borrow(), vec!["flag true".to_string(), "reject true".into(), "rate 3".into()], "not armed: this photo");
    log.borrow_mut().clear();
    app.set_count_selected(12);
    app.set_glass_count_label(crate::glass_trial::count_label(12).into());
    hover(&app, 700.0, 301.0);
    assert!(app.get_bulk_actions_armed(), "premise: armed, as the opened panel's row is");
    press_all(&app);
    assert_eq!(*log.borrow(), vec!["bulk-mark 0".to_string(), "bulk-mark 1".into(), "bulk-rate 3".into()], "armed: the selection");
}

/// The right pill's five stars, as their 20 px boxes (read through each `Star`'s own TouchArea at x = 0),
/// in window px: (x, y, w, h), left to right.
fn glass_pill_star_boxes(app: &ui::MainWindow) -> Vec<(f32, f32, f32, f32)> {
    let pill = one(app, "MainWindow::grpill");
    let (pp, ps) = (pill.absolute_position(), pill.size());
    let mut v: Vec<(f32, f32, f32, f32)> = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "Star::ta")
        .map(|e| (e.absolute_position(), e.size()))
        .filter(|(p, _)| p.y >= pp.y - 1.0 && p.y < pp.y + ps.height && p.x >= pp.x - 1.0 && p.x < pp.x + ps.width)
        .map(|(p, s)| (p.x, p.y, s.width, s.height))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(v.len(), 5, "the pill's five stars");
    v
}

/// THE SELECTION GLOW, LOOK: the count "12 photos" stands 14 px left of the flag and the pill grows
/// leftward by it; no mark moves on arm or disarm, short or extended; in the extended pill the count sits
/// between the values and the flag with the 30 px gap kept; the lit patch is where the numbers say (the
/// Selection glow row's sizes, Larger = the owner's 9 px past the marks); a frame without its glass shows
/// the patch as a plain 82 % white rounded rectangle, and a frame with its glass does not.
///
/// FALSIFIER: anchor the count to the pill's left edge (it moves when the pill extends), grow the pill
/// rightward, measure the patch from the flag instead of the count, put 8 back for Larger, or mount the
/// fallback rectangle without `!grpill.glass`.
#[test]
fn the_glass_pill_glow_count_and_patch_stand_where_the_numbers_say() {
    use i_slint_backend_testing::ElementHandle as E;
    let (app, glass) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let marks = |app: &ui::MainWindow| -> Vec<f32> {
        let mut v: Vec<f32> = ["rpflag", "rprej", "rpdots", "rppin"]
            .iter()
            .map(|id| stage_box(app, &one(app, &format!("MainWindow::{id}"))).0)
            .collect();
        v.extend(glass_pill_star_boxes(app).iter().map(|b| b.0 - app.get_stage_x()));
        v
    };
    let right = app.get_stage_w() - 18.0;
    let away = |app: &ui::MainWindow| hover(app, 700.0, 300.0);
    for pinned in [false, true] {
        app.set_glass_pin(pinned);
        app.set_count_selected(0);
        away(&app);
        let rest = marks(&app);
        let w0 = stage_box(&app, &one(&app, "MainWindow::grpill")).2;
        assert_eq!(glass_count(&app, "rpcount") + glass_count(&app, "rplight"), 0, "not armed: no count, no patch");
        app.set_count_selected(12);
        app.set_glass_count_label(crate::glass_trial::count_label(12).into());
        away(&app);
        let at = format!("pinned {pinned}");
        assert_eq!(marks(&app), rest, "{at}: no mark moves on arming");
        let count = E::find_by_accessible_label(&app, "12 photos").map(|e| stage_box(&app, &e)).next().expect("the count");
        assert!((count.0 + count.2 - (right - 216.0 - 14.0)).abs() < 0.01, "{at}: the count ends 14 px left of the flag: {count:?}");
        let pill = stage_box(&app, &one(&app, "MainWindow::grpill"));
        assert_eq!(pill.0 + pill.2, right, "{at}: the right edge stays");
        assert_eq!(pill.2 - w0, app.get_rpill_armed_w(), "{at}: the pill grew leftward by the count and its gap");
        assert_eq!(app.get_rpill_armed_w(), (app.get_rpill_count_nat() + 14.0).ceil());
        assert!(count.0 >= pill.0, "{at}: the count inside the pill");
        if pinned {
            let ev = E::find_by_accessible_label(&app, "0 EV").map(|e| stage_box(&app, &e)).find(|b| b.1 >= pill.1 - 0.01).expect("0 EV");
            let gap = app.get_rpill_gap_marks();
            assert!((count.0 - (ev.0 + ev.2) - gap).abs() <= 1.0, "{at}: the last-value gap ({gap}) between the last value and the count ({:.2})", count.0 - ev.0 - ev.2);
        }
        app.set_count_selected(0);
        away(&app);
        assert_eq!(marks(&app), rest, "{at}: no mark moves on disarming");
        app.set_count_selected(12);
        away(&app);
    }
    // The patch: from `grow` left of the count to `grow` right of the last star, 2 x half high, on the
    // pill's middle line, for each of the three sizes.
    app.set_glass_pin(false);
    away(&app);
    let count = E::find_by_accessible_label(&app, "12 photos").map(|e| stage_box(&app, &e)).next().expect("the count");
    let pill = stage_box(&app, &one(&app, "MainWindow::grpill"));
    let last_star = glass_pill_star_boxes(&app)[4];
    let last_star_right = last_star.0 - app.get_stage_x() + last_star.2 / 2.0 + 7.5; // the drawn star: 15 px, centred
    assert!((last_star_right - (right - 72.0)).abs() < 0.01, "premise: the last star ends 72 px in from the right edge");
    for (k, (grow, half, rad)) in [(5.0f32, 12.0f32, 10.0f32), (9.0, 14.0, 11.0), (11.0, 16.0, 12.0)].into_iter().enumerate() {
        app.invoke_glass_pick(crate::glass_trial::GLOW as i32, k as i32);
        away(&app);
        assert_eq!((app.get_glass_glow_grow(), app.get_glass_glow_half(), app.get_glass_glow_rad()), (grow, half, rad));
        let l = app.get_glass_light_rpill();
        assert!(app.get_glass_light_on());
        assert!((l.x - (count.0 - grow)).abs() < 0.01 && (l.x + l.w - (last_star_right + grow)).abs() < 0.01, "size {k}: {l:?}");
        assert!((l.y + l.h / 2.0 - (pill.1 + 17.0)).abs() < 0.01 && (l.h - 2.0 * half).abs() < 0.01, "size {k}: {l:?}");
    }
    assert_eq!(glass.borrow().values.sel[crate::glass_trial::GLOW], 2);
    app.invoke_glass_pick(crate::glass_trial::GLOW as i32, 1);
    away(&app);
    // Without a glass slot (a frame that shows today's look): the plain rectangle, at the patch.
    let l = app.get_glass_light_rpill();
    let r = stage_box(&app, &one(&app, "MainWindow::rplight"));
    assert!((r.0 - l.x).abs() < 0.01 && (r.1 - l.y).abs() < 0.01 && (r.2 - l.w).abs() < 0.01 && (r.3 - l.h).abs() < 0.01, "{r:?} vs {l:?}");
    // With a slot drawn for the pill's rectangle (its glass shows): no rectangle, the glass carries the light.
    app.set_glass_rpill(ui::GlassSlot { clip_w: 10, clip_h: 10, ..crate::glass_wire_tests::scene_slot(&app, crate::glass_registry::GlassId::RightPill.index()) });
    away(&app);
    assert_eq!(glass_count(&app, "rplight"), 0, "the glass draws the light itself");
}

/// THE SELECTION GLOW, INKS AND HOVER: on the patch the neutral marks take the dark ink `#171717`, the
/// flagged flag and the rejected icon keep their colours, a hovered control is back in today's light ink
/// (the hover face is today's dark square); the empty stars `#606060` and the gold ones edged (the pill's
/// star cell gets both only while armed; not checked here); and while armed the pill never shows the solid
/// surface under the pointer, even in the Solid step. The rig checks the window's `glow-ink` and
/// `pill-solid-hover` functions.
///
/// FALSIFIER: darken a mark that is on, keep the dark ink under the pointer, or let the armed pill take
/// `under-pills == 0` alone as its solid hover.
#[test]
fn the_glass_pill_glow_inks_and_hover() {
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let c = |r: u8, g: u8, b: u8| slint::Color::from_rgb_u8(r, g, b);
    let theme = app.global::<ui::Theme>();
    // IC13 (14 November 2026): off the light, the host's icon ink (the pill's: the icon white on its glass).
    let (accent, danger, dim) = (theme.get_accent(), theme.get_danger(), theme.get_icon_glass());
    for (armed, on, hovered, want) in [
        (true, false, false, c(0x17, 0x17, 0x17)), // neutral on the light: dark
        (true, false, true, dim),                   // hovered: today's light ink over the hover face
        (true, true, false, accent),                // flagged: blue
        (true, true, true, accent),
        (false, false, false, dim),                 // not armed: as built
        (false, true, false, accent),
    ] {
        assert_eq!(app.invoke_glow_ink(armed, on, hovered, accent, dim), want, "armed {armed}, on {on}, hovered {hovered}");
    }
    assert_eq!(app.invoke_glow_ink(true, true, false, danger, dim), danger, "rejected: red");
    // Solid hover: the armed pill keeps its glass; not armed, Solid is today's
    for (under, armed, want) in [(0, false, true), (0, true, false), (1, false, false), (2, true, false)] {
        app.invoke_glass_pick(crate::glass_trial::UNDER as i32, under);
        assert_eq!(app.invoke_pill_solid_hover(armed), want, "under {under}, armed {armed}");
    }
}

/// THE PILL'S STARS DRAW AT 15 PX AT AN 18 PX PITCH (the sketch), today's `Star` at a 20 px box with the
/// boxes overlapping by 2 px: the drawn stars start 159 px in from the right edge; a hovered star grows to
/// 17.5 px and still clears its neighbours; a press anywhere on a drawn star (its middle and 7 px either
/// side) lands on that star. Today's panel and cull card keep their 19 px boxes 3 px apart.
///
/// FALSIFIER: give the pill's cell a 15 px box (drawn 11.25), or a gap of 3 (an 23 px pitch), or let the
/// boxes overlap so that a drawn star's edge belongs to its neighbour.
#[test]
fn the_glass_pill_stars_draw_at_15_px_on_an_18_px_pitch() {
    use i_slint_core::items::PointerEventButton::Left;
    use std::cell::RefCell;
    use std::rc::Rc;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let boxes = glass_pill_star_boxes(&app);
    let right = app.get_stage_x() + app.get_stage_w() - 18.0;
    for (i, b) in boxes.iter().enumerate() {
        assert_eq!(b.2, 20.0, "star {i}: a 20 px box, drawn at three quarters: 15 px");
        let drawn_left = b.0 + (b.2 - 15.0) / 2.0;
        assert!((drawn_left - (right - 159.0 + 18.0 * i as f32)).abs() < 0.01, "star {i}: drawn from {drawn_left}");
    }
    for k in 0..4 {
        let gap = (boxes[k + 1].0 + 10.0 - 17.5 / 2.0) - (boxes[k].0 + 10.0 + 15.0 / 2.0);
        assert!(gap > 1.0, "a hovered star ({k}+1 grown to 17.5) clears its neighbour by {gap}");
        let gap = (boxes[k + 1].0 + 10.0 - 15.0 / 2.0) - (boxes[k].0 + 10.0 + 17.5 / 2.0);
        assert!(gap > 1.0, "a hovered star ({k} grown) clears the next by {gap}");
    }
    let got: Rc<RefCell<Vec<i32>>> = Rc::default();
    let g = got.clone();
    app.on_set_rating(move |v| g.borrow_mut().push(v));
    let y = boxes[0].1 + boxes[0].3 / 2.0;
    for (i, b) in boxes.iter().enumerate() {
        for dx in [-7.0f32, 0.0, 7.0] {
            got.borrow_mut().clear();
            hover(&app, b.0 + 10.0 + dx, y);
            click(&app, b.0 + 10.0 + dx, y, Left);
            hover(&app, 700.0, 300.0);
            assert_eq!(*got.borrow(), vec![i as i32 + 1], "a press at star {i}'s middle {dx:+}");
        }
    }
    // today's star cells (the opened panel) are unchanged: 19 px boxes, 3 px apart
    app.set_info_view(1);
    hover(&app, 700.0, 300.0);
    let mut panel_stars: Vec<(f32, f32)> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "Star::ta")
        .map(|e| (e.absolute_position().x, e.size().width))
        .collect();
    panel_stars.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(panel_stars.len(), 5, "only the panel's row now");
    for k in 0..4 {
        assert_eq!((panel_stars[k].1, panel_stars[k + 1].0 - panel_stars[k].0), (19.0, 22.0), "today's 19 px boxes at a 22 px pitch");
    }
}

/// THE BOTTOM EDGE (BRIEF-3 section 5, `as_chosen.png`): the two ends belong to the pills, and the
/// filmstrip handle comes up only while the pointer is in the middle; the right end is as wide for the
/// short pill as for the extended one; the handle keeps the window's middle when it lies in the middle
/// zone and otherwise sits in the middle of that zone; the middle is never narrower than the handle.
/// Checked from the surface that brings the handle (the stage's bottom band, the strip hidden: A3d, the strip's
/// top band brought only the hide handle, which is gone), at 960 and 1440 wide, the pill short and pinned
/// extended. Off (or "Panels: Today's"), the whole edge answers as today.
///
/// FALSIFIER: drop `root.edge-mid(...)` from the stage band, size the right end
/// from the pill's live width (it changes when the pill extends), or leave the handle at the window's
/// middle when that lies in an end.
#[test]
fn the_glass_pills_bottom_edge_gives_the_handle_only_the_middle() {
    for w in [960.0f32, 1440.0] {
        for pinned in [false, true] {
            let (app, _g) = glass_pills_rig(w, 700.0, true, true, 0);
            app.set_film_visible(false); // A3d: the show handle's edge
            app.set_glass_pin(pinned);
            hover(&app, w / 2.0, 200.0);
            let (sx, top, sw, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_w(), app.get_stage_h());
            let (lend, rend) = (app.get_edge_lend(), app.get_edge_rend());
            let at = format!("{w}, pinned {pinned}");
            assert!(rend - lend >= 86.0 - 0.01, "{at}: the middle ({:.1}) is at least the handle's width", rend - lend);
            let r = stage_box(&app, &one(&app, "MainWindow::grpill"));
            assert_eq!(rend, sw - 18.0 - app.get_rpill_ext_w() - 12.0, "{at}: 12 px left of the EXTENDED pill");
            assert_eq!(r.2, if pinned { app.get_rpill_ext_w() } else { 228.0 }, "{at}: premise, the pill's state");
            let handle = |app: &ui::MainWindow| glass_count(app, "bpill") > 0;
            // the stage's own bottom band, below the pills (no pill takes the pointer there)
            let band_y = top + sh - 8.0;
            for y in [band_y] {
                for (x, want) in [
                    (8.0, false),                // the left end, left of the pill
                    (lend - 4.0, false),         // the left end, in its 12 px past the pill
                    (lend + 4.0, true),          // the middle
                    ((lend + rend) / 2.0, true), // the middle
                    (rend - 4.0, true),          // the middle
                    (rend + 4.0, false),         // the right end (empty stage while the pill is short)
                    (sw - 8.0, false),           // the right end, right of the pill
                ] {
                    hover(&app, w / 2.0, 200.0);
                    hover(&app, sx + x, y);
                    assert_eq!(handle(&app), want, "{at}: pointer at stage x {x:.1}, window y {y:.1}");
                }
            }
            // the handle's place: inside the middle
            hover(&app, sx + (lend + rend) / 2.0, band_y);
            let b = one(&app, "MainWindow::bpill");
            let (bx, bw) = (b.absolute_position().x - sx, b.size().width);
            assert!(bx >= lend - 1.0 && bx + bw <= rend + 1.0, "{at}: the handle {bx:.1}..{:.1} in the middle {lend:.1}..{rend:.1}", bx + bw);
            let today = ((w - bw) / 2.0 / 2.0).round() * 2.0 - sx;
            if today >= lend && today + bw <= rend {
                assert_eq!(bx, today, "{at}: today's place, which lies in the middle");
            } else {
                assert!((bx - ((lend + rend - bw) / 2.0)).abs() <= 1.0, "{at}: the middle of the middle");
            }
        }
    }
    // Off, and on with "Panels: Today's": the whole edge brings the handle, at today's place.
    for (on, pills) in [(false, true), (true, false)] {
        let (app, _g) = glass_pills_rig(1440.0, 700.0, on, pills, 0);
        app.set_film_visible(false); // A3d: the show handle's edge
        hover(&app, 700.0, 200.0); // the stage's new height laid out
        let (sx, top, sw, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_w(), app.get_stage_h());
        for x in [8.0, 30.0, sw / 2.0, sw - 30.0, sw - 8.0] {
            hover(&app, 700.0, 200.0);
            hover(&app, sx + x, top + sh - 8.0);
            let b = one(&app, "MainWindow::bpill");
            assert_eq!(b.absolute_position().x, ((1440.0 - b.size().width) / 2.0 / 2.0f32).round() * 2.0, "today's place");
        }
    }
}

/// "AS AT b50227d" WITH THE SWITCH OFF, AND WITH IT ON AND "Panels: Today's": no pill, no measurer;
/// today's info panel in all three views, its stub, the RAW / zoom panel and its stub mount exactly as
/// before; today's grid; the hover is today's (Solid) on every surface. And in the Pills layout fullscreen
/// keeps today's surfaces; A/B Compare (lane G, G2) takes the info side's new design and no left pill.
///
/// FALSIFIER: mount a pill without `pills-shown`, drop `!root.pills-shown` from a mount predicate (two
/// surfaces in one corner) or from `pills-shown` the immersive term, mount the left pill in A/B Compare,
/// or start `glass-pills` in the window as the trial's row without the switch.
#[test]
fn the_glass_pills_leave_todays_surfaces_alone_unless_the_layout_is_on() {
    let snapshot = |app: &ui::MainWindow| {
        ["exifpanel", "infostub", "rawpanel", "magstub", "glpill", "grpill", "rpmeasure", "pillgrid"].map(|id| glass_count(app, id))
    };
    for (on, pills) in [(false, true), (false, false), (true, false)] {
        for view in [0, 1, 2] {
            let (app, _g) = glass_pills_rig(1440.0, 900.0, on, pills, view);
            let at = format!("on {on}, pills {pills}, view {view}");
            assert_eq!(snapshot(&app), [1, 0, 1, 0, 0, 0, 0, 0], "{at}: today's two panels, nothing of the pills");
            app.set_info_min(true);
            app.set_raw_min(true);
            hover(&app, 700.0, 310.0);
            assert_eq!(snapshot(&app), [0, 1, 0, 1, 0, 0, 0, 0], "{at}: today's two stubs");
            // with the switch off nothing of the row applies; on (Today's layout) the row's start, Snap
            // (the owner's), reaches today's five panels
            let want_today = if on { crate::glass_trial::ROWS[crate::glass_trial::UNDER].start as i32 } else { 0 };
            assert_eq!((app.get_under_pills(), app.get_under_today()), (0, want_today), "{at}: the hover row's reach");
        }
    }
    // The Pills layout, then A/B Compare and fullscreen: today's surfaces there.
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 1);
    assert_eq!(snapshot(&app), [1, 0, 0, 0, 1, 0, 1, 1], "Pills: the panel (Standard), the left pill, the measurer, the new grid");
    // Lane G, G2 (the owner, 13 November): A/B Compare takes the info side's new design (the opened panel's
    // new grid, the right pill for the stub and the small panel); no left pill there (the bar has its parts).
    app.set_compare(true);
    hover(&app, 700.0, 310.0);
    assert_eq!(snapshot(&app), [1, 0, 0, 0, 0, 0, 1, 1], "A/B Compare: the panel (Standard) with the new grid, no left pill");
    app.set_info_min(true);
    hover(&app, 700.0, 311.0);
    assert_eq!(snapshot(&app), [0, 0, 0, 0, 0, 1, 1, 0], "A/B Compare, minimised: the right pill, no stub");
    app.set_info_min(false);
    app.set_compare(false);
    app.set_immersive(true);
    hover(&app, 700.0, 320.0);
    assert_eq!(glass_count(&app, "glpill") + glass_count(&app, "grpill"), 0, "fullscreen: no pill (motion off: the fade is instant)");
    assert!(!app.get_pills_shown());
}

/// UNDER THE POINTER (BRIEF-3 section 6). On a production `GlassPanel`: SOLID fades the solid surface in
/// as today; CALM, SNAP and LIFT never show it while the panel has its glass, and a frame that falls back
/// to today's look hovers as today; only SNAP and LIFT ease a hover amount, with today's hover timing
/// (120 ms in, 200 ms out), and it rests once there. In the window: the row reaches the pills and the
/// opened panel in the Pills layout and today's five panels in the Today's layout; a pill pushes its eased
/// amount for the renderer while the pointer is on it.
///
/// FALSIFIER: drop `!root.glass` from `solid-target` (a fallback frame stops hovering), drop the
/// `solid-hover` term (CALM shows the solid surface), animate `hover-amt` without `track-hover` (SOLID
/// eases an amount), or swap the in and out durations.
#[test]
fn the_under_the_pointer_row_reaches_every_glass_surface() {
    let app = boot(); // first: it arms this thread's testing platform, which the probe uses too
    let probe = GlassPanelProbe::new().expect("the probe");
    probe.set_hover_glass(true);
    for (glass, solid_hover, hot, want) in [
        (true, true, true, 1.0),    // SOLID over the glass: as today
        (true, false, true, 0.0),   // CALM / SNAP / LIFT over the glass: never solid
        (false, false, true, 1.0),  // a fallback frame (today's look): solid as today
        (true, false, false, 0.0),
        (false, true, false, 0.0),
    ] {
        probe.set_glass(glass);
        probe.set_solid_hover(solid_hover);
        probe.set_hot(hot);
        assert_eq!(probe.get_solid_target(), want, "glass {glass}, solid-hover {solid_hover}, hot {hot}");
    }
    // the hover amount: only while tracked, 120 ms in, 200 ms out, then at rest
    let mock = |ms: u64| i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    probe.set_hot(false);
    probe.set_track_hover(false);
    mock(300);
    probe.set_hot(true);
    mock(300);
    assert_eq!(probe.get_hover_amt(), 0.0, "SOLID / CALM: no amount");
    probe.set_hot(false);
    probe.set_track_hover(true);
    mock(300);
    assert_eq!(probe.get_hover_amt(), 0.0);
    probe.set_hot(true);
    let a0 = probe.get_hover_amt();
    mock(60);
    let a1 = probe.get_hover_amt();
    mock(70);
    let a2 = probe.get_hover_amt();
    assert!(a0 < 0.01 && a1 > 0.05 && a1 < 0.95 && a2 == 1.0, "in over 120 ms: {a0} {a1} {a2}");
    mock(500);
    assert_eq!(probe.get_hover_amt(), 1.0, "and rests");
    probe.set_hot(false);
    mock(130);
    let b1 = probe.get_hover_amt();
    mock(80);
    assert!(b1 > 0.05 && b1 < 0.95 && probe.get_hover_amt() == 0.0, "out over 200 ms: {b1} {}", probe.get_hover_amt());

    // the window: the row's step reaches the layout it applies to, through the real callback
    drop(app);
    let (app, glass) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    use crate::glass_trial::{LAYOUT, UNDER};
    for (k, want) in [(1, 1), (2, 2), (3, 3), (0, 0)] {
        app.invoke_glass_pick(UNDER as i32, k);
        assert_eq!(glass.borrow().values.sel[UNDER], k as usize);
        assert_eq!((app.get_glass_under(), app.get_under_pills(), app.get_under_today()), (k, want, 0), "Pills: the pills and the panel");
    }
    app.invoke_glass_pick(LAYOUT as i32, 0);
    app.invoke_glass_pick(UNDER as i32, 2);
    assert!(!app.get_glass_pills() && !app.get_pills_shown(), "Panels: Today's");
    assert_eq!((app.get_under_pills(), app.get_under_today()), (0, 2), "Today's: the five panels");

    // a pill pushes its eased amount while the pointer is on it (SNAP), and nothing under SOLID
    app.invoke_glass_pick(LAYOUT as i32, 1);
    app.invoke_glass_pick(UNDER as i32, 2);
    hover(&app, 700.0, 300.0);
    mock(300);
    hover(&app, 700.0, 301.0);
    assert_eq!(crate::glass_registry::scene_report(&app, crate::glass_registry::SceneHost::LeftPill).hover, 0.0, "at rest");
    let lp = one(&app, "MainWindow::glpill");
    let (p, s) = (lp.absolute_position(), lp.size());
    hover(&app, p.x + s.width - 6.0, p.y + 4.0);
    mock(60);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let mid = crate::glass_registry::scene_report(&app, crate::glass_registry::SceneHost::LeftPill).hover;
    mock(200);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(mid > 0.05 && mid < 0.95 && crate::glass_registry::scene_report(&app, crate::glass_registry::SceneHost::LeftPill).hover == 1.0, "pushed while it moves ({mid}) and at rest (1)");
    app.invoke_glass_pick(UNDER as i32, 0);
    hover(&app, 700.0, 300.0);
    mock(300);
    hover(&app, p.x + s.width - 6.0, p.y + 4.0);
    mock(300);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(crate::glass_registry::scene_report(&app, crate::glass_registry::SceneHost::LeftPill).hover, 0.0, "SOLID: no amount, so the glass never redraws for the pointer");
}

/// REVIEW R1 (679ba60): THE PILL'S DETAILS ARE THE CURRENT PHOTO'S. In the Pills layout "-" and the i key
/// make the pill by minimising, and the details used to refresh only while the panel counted as open, so a
/// minimised pill showed the last panel-open photo's values beside the current name. Through the real
/// settle step: a minimised pill, a change of photo, the new photo's values; today's layout (switch off)
/// still does not refresh behind the stub.
///
/// FALSIFIER: drop `|| app.get_rpill_mounted()` from `step_settle_exif`'s `mounted_now`.
#[test]
fn the_glass_pill_shows_the_current_photos_values_when_minimised() {
    let pairs = |shutter: &str, ev: &str| exif_pairs(&[("Shutter", shutter), ("Aperture", "f/4"), ("ISO", "400"), ("Focal length", "50 mm"), ("Exposure bias", ev)]);
    for (on, want_refresh) in [(true, true), (false, false)] {
        let (app, _g) = glass_pills_rig(1440.0, 900.0, on, true, 1);
        app.set_info_min(true);
        hover(&app, 700.0, 300.0);
        assert_eq!(app.get_rpill_mounted(), on, "premise: the minimised pill (on) or today's stub (off)");
        let rig = ExifPanelRig::new(&app);
        rig.exif_cache.borrow_mut().insert(0, pairs("1/80 s", "+0.3 EV"));
        rig.exif_cache.borrow_mut().insert(1, pairs("1/60 s", "-1 EV"));
        rig.settle(&app, 0);
        rig.settle(&app, 1);
        let b = app.get_exif_brief();
        if want_refresh {
            assert_eq!((b.shutter.as_str(), b.ev.as_str()), ("1/60 s", "-1 EV"), "the pill's values are the new photo's");
        } else {
            assert_eq!(b.shutter.as_str(), "1/250 s", "today's layout: no refresh behind the stub, as at b50227d");
        }
    }
}

/// REVIEW R2 (679ba60): THE PILLS FIT THE STAGE, THE GRID DOCK INCLUDED. At stage widths 1440, 960, 696 and
/// 568 (960 with each dock), pinned extended, unarmed and (where it fits) armed: the pills never overlap;
/// the name gives way first, then the values from the last (exposure bias first), and if not even the
/// bare marks fit the pill does not extend; the armed count never gives way; the handle comes up in the
/// middle and can be pressed there. Where the stage leaves room (all but 568) the middle is at least
/// the handle's width; at 568 the two SHORT pills (228 + 228 + 18 + 12 + 12 + 18) leave 52 px, which no
/// giving-way can widen (see the round's report).
///
/// FALSIFIER: cap only the name again (`rpill-keep` always 5), drop a value from the first instead of the
/// last, let the count give way, or let the pill extend when even the bare marks do not fit.
#[test]
fn the_glass_pills_fit_the_stage_with_the_grid_dock_open() {
    use i_slint_core::items::PointerEventButton::Left;
    for (w, dock, armed) in [(1440.0f32, 0.0f32, false), (960.0, 0.0, false), (960.0, 0.0, true), (960.0, 264.0, false), (960.0, 264.0, true), (960.0, 392.0, false)] {
        let (app, _g) = glass_pills_rig(w, 760.0, true, true, 0);
        if dock > 0.0 {
            app.set_grid_open(true);
            app.set_grid_dock_w(dock);
        }
        app.set_glass_pin(true);
        if armed {
            app.set_count_selected(12);
            app.set_glass_count_label(crate::glass_trial::count_label(12).into());
        }
        hover(&app, w - 300.0, 200.0);
        hover(&app, w - 300.0, 201.0);
        let sw = app.get_stage_w();
        let at = format!("stage {sw}, armed {armed}");
        let l = stage_box(&app, &one(&app, "MainWindow::glpill"));
        let r = stage_box(&app, &one(&app, "MainWindow::grpill"));
        assert!(l.0 + l.2 < r.0, "{at}: no overlap ({:.1} vs {:.1})", l.0 + l.2, r.0);
        let (lend, rend, keep) = (app.get_edge_lend(), app.get_edge_rend(), app.get_rpill_keep());
        if sw > 600.0 {
            assert!(rend - lend >= bw_handle() - 1.0, "{at}: the middle {:.1} holds the handle", rend - lend);
        }
        // the order things give way in
        if keep < 5 {
            assert_eq!(app.get_rpill_name_w(), 0.0, "{at}: the name gave way first");
        }
        for (k, t) in [(1, "1/250 s"), (2, "f/4"), (3, "ISO 400"), (4, "50 mm"), (5, "0 EV")] {
            let shown = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t)
                .any(|e| stage_box(&app, &e).1 >= r.1 - 0.01 && stage_box(&app, &e).1 < r.1 + r.3);
            assert_eq!(shown, keep >= k, "{at}: {t:?} (keep {keep})");
        }
        if !app.get_rpill_extendable() {
            assert_eq!(r.2, app.get_rpill_short_w(), "{at}: not even the bare marks fit: it does not extend");
        }
        if armed {
            assert!(i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "12 photos").next().is_some(), "{at}: the count stays");
            assert_eq!(app.get_rpill_armed_w(), (app.get_rpill_count_nat() + 14.0).ceil(), "{at}: the count never gives way");
        }
        eprintln!("glass pills fit: {at}: keep {keep}, name {:.1}, extended {:.1}, middle {:.1}..{:.1}", app.get_rpill_name_w(), r.2, lend, rend);
        // the handle: up in the middle, and pressable there (A3d: the show handle, so with the strip hidden; the hide
        // handle that came up above the shown strip is gone)
        app.set_film_visible(false);
        hover(&app, w - 300.0, 202.0); // the stage's new height laid out
        let (sx, top, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_h());
        let y = top + sh - 8.0;
        hover(&app, sx + (lend + rend) / 2.0, y);
        let b = one(&app, "MainWindow::bpill");
        let (bp, bs) = (b.absolute_position(), b.size());
        hover(&app, bp.x + bs.width / 2.0, bp.y + bs.height / 2.0);
        let before = app.get_film_visible();
        click(&app, bp.x + bs.width / 2.0, bp.y + bs.height / 2.0, Left);
        assert_ne!(app.get_film_visible(), before, "{at}: the handle can be pressed");
    }
}

fn bw_handle() -> f32 {
    86.0
}

/// REVIEW R3 (679ba60): THE CONTEXT MENU'S INFO ROW IN THE PILLS LAYOUT does what the i key does, and says
/// it: "Expand info panel" from the pill (minimised or Simple), "Minimise info panel" from the panel.
/// Through the row's own callback. Off, the row is today's.
///
/// FALSIFIER: keep the row toggling `info-min` alone (from the Simple pill nothing visible happens), or
/// keep its title on `info-min` alone (the Simple pill says "Minimise").
#[test]
fn the_info_menu_row_swaps_the_pill_and_the_panel() {
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let away = |app: &ui::MainWindow| hover(app, 700.0, 300.0);
    assert_eq!(glass_count(&app, "grpill"), 1, "premise: the Simple pill");
    assert_eq!(app.get_info_cmd_title().as_str(), "Expand info panel");
    app.invoke_toggle_info_panel();
    away(&app);
    assert_eq!((app.get_info_min(), app.get_info_view(), glass_count(&app, "exifpanel")), (false, 1, 1), "the panel, Standard");
    assert_eq!(app.get_info_cmd_title().as_str(), "Minimise info panel");
    app.invoke_toggle_info_panel();
    away(&app);
    assert_eq!((app.get_info_min(), glass_count(&app, "grpill")), (true, 1), "the pill");
    assert_eq!(app.get_info_cmd_title().as_str(), "Expand info panel");
    app.invoke_toggle_info_panel();
    away(&app);
    assert_eq!(glass_count(&app, "exifpanel"), 1, "the panel again");
    // switch off: today's row (Simple is the panel, the title follows `info-min`)
    let (app, _g) = glass_pills_rig(1440.0, 900.0, false, true, 0);
    assert_eq!(app.get_info_cmd_title().as_str(), "Minimise info panel");
    app.invoke_toggle_info_panel();
    assert_eq!((app.get_info_min(), app.get_info_view()), (true, 0), "today: the row minimises and leaves the view");
}

/// REVIEW O2 (679ba60) had THE STRIP UNDER THE GRID DOCK bring the (hide) handle as today in the Pills layout.
/// A3d (PLAN-A3 section 10, ruling 1): the strip's top band brought only the hide handle, which is gone, so the
/// strip under the dock brings nothing now, and neither does the stage's left end.
///
/// FALSIFIER: put the strip's top band back (`fs-edge` feeding the overlay): the strip under the dock brings the
/// handle.
#[test]
fn the_strip_under_the_grid_dock_brings_no_handle() {
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    app.set_grid_open(true);
    app.set_grid_dock_w(264.0);
    hover(&app, 900.0, 300.0);
    let (sx, top, sh) = (app.get_stage_x(), app.get_content_top(), app.get_stage_h());
    assert!(sx > 100.0, "premise: the dock is open ({sx})");
    let strip_y = top + sh + 10.0;
    hover(&app, sx - 60.0, strip_y);
    assert_eq!(glass_count(&app, "bpill"), 0, "under the dock: no handle (A3d)");
    hover(&app, 900.0, 300.0);
    hover(&app, sx + 8.0, strip_y);
    assert_eq!(glass_count(&app, "bpill"), 0, "the stage's left end: no handle");
}

/// THE OPENED PANEL'S ARMED ROW ON ITS LIGHT (the owner's faces with the LIGHTBOX ROW), on the production
/// row: lit, the two buttons keep their REST faces (the light comes through the wash), cast no halo, and
/// their label and glyph take the deeper shade (accent x 0.62, danger x 0.70); the stars lose the block
/// pill. Under the pointer a button shows today's hover face and its usual colour. Not lit (a frame
/// without the glass, the Full list, the switch off), today's armed row exactly: the opaque twins, the
/// halos, the stars' pill.
///
/// FALSIFIER: keep the opaque armed face or the halo while lit, keep the deeper ink under the pointer,
/// scale the accent by the danger's factor, or leave the star pill on while lit.
#[test]
fn the_opened_panels_armed_row_on_its_light() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot(); // arms this thread's testing platform for the probe
    let probe = GlassRowProbe::new().expect("the probe");
    let theme = app.global::<ui::Theme>();
    let (accent, danger) = (theme.get_accent(), theme.get_danger());
    let scale = |c: slint::Color, f: f32| {
        let m = |v: u8| (f32::from(v) * f).round() as i32;
        (m(c.red()), m(c.green()), m(c.blue()))
    };
    let rgb = |c: slint::Color| (i32::from(c.red()), i32::from(c.green()), i32::from(c.blue()));
    let near = |a: (i32, i32, i32), b: (i32, i32, i32)| (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1 && (a.2 - b.2).abs() <= 1;
    // today's armed row (not lit)
    probe.set_bulk_armed(true);
    probe.set_lit(false);
    assert_eq!(probe.get_flag_face().color(), theme.get_accent_soft_flat(), "today: the opaque armed twin");
    assert_eq!(probe.get_rej_face().color(), theme.get_danger_soft_flat());
    assert_eq!(probe.get_flag_halo(), theme.get_glow_select(), "today: the halo");
    assert_eq!((probe.get_flag_ink(), probe.get_rej_ink()), (accent, danger));
    assert!(probe.get_stars_pill(), "today: the stars' block pill");
    // lit
    probe.set_lit(true);
    assert_eq!(probe.get_flag_face().color(), theme.get_accent_soft(), "lit: the REST face");
    assert_eq!(probe.get_rej_face().color(), theme.get_danger_soft());
    assert_eq!((probe.get_flag_halo().alpha(), probe.get_rej_halo().alpha()), (0, 0), "lit: no halo");
    assert!(near(rgb(probe.get_flag_ink()), scale(accent, 0.62)), "lit: the accent x 0.62, got {:?}", probe.get_flag_ink());
    assert!(near(rgb(probe.get_rej_ink()), scale(danger, 0.70)), "lit: the danger colour x 0.70, got {:?}", probe.get_rej_ink());
    assert!(!probe.get_stars_pill(), "lit: no star pill");
    // a hovered button: today's hover face and its usual colour
    i_slint_core::window::WindowInner::from_pub(probe.window())
        .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(20.0, 13.0), touch_finger_id: 0 });
    assert_eq!(probe.get_flag_face().color(), theme.get_accent_hover_flat(), "hovered: today's hover face");
    assert_eq!(probe.get_flag_ink(), accent, "hovered: its usual colour");
    i_slint_core::window::WindowInner::from_pub(probe.window())
        .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(300.0, 100.0), touch_finger_id: 0 });
    // not armed: as today, lit or not
    probe.set_bulk_armed(false);
    assert_eq!((probe.get_flag_face().color(), probe.get_flag_ink(), probe.get_flag_halo().alpha()), (theme.get_accent_soft(), accent, 0));
}

/// THE OPENED PANEL'S GLASS (P1 and P2, both layouts): idle, the backings under Flag and Reject are
/// exactly the two buttons' rectangles; armed, no backing and the row light from `grow` left of Flag to
/// `grow` right of the last star, `rise` above and below the row, for the three steps of Selection glow;
/// the lit row only while the panel really shows its glass (not a fallback frame, not the Full list, not
/// with the switch off); and the armed panel never goes solid under the pointer, Full aside.
///
/// FALSIFIER: place a backing anywhere but its button, keep the backing while armed, measure the light to
/// the star CELL's edge instead of the last star's, light the Full list or a fallback frame, or let the
/// armed panel take Solid's solid surface.
#[test]
fn the_opened_panels_backings_and_row_light_stand_where_the_numbers_say() {
    use i_slint_backend_testing::ElementHandle as E;
    for pills in [true, false] {
        let (app, _g) = glass_pills_rig(1440.0, 900.0, true, pills, 1);
        let away = |app: &ui::MainWindow| hover(app, 700.0, 300.0);
        let panel = stage_box(&app, &one(&app, "MainWindow::exifpanel"));
        let inside = |b: &(f32, f32, f32, f32)| b.0 >= panel.0 && b.0 < panel.0 + panel.2 && b.1 >= panel.1 && b.1 < panel.1 + panel.3;
        // the two buttons, through their own TouchAreas at x = 0
        let mut btns: Vec<(f32, f32, f32, f32)> = E::find_by_element_id(&app, "CullButton::ta").map(|e| stage_box(&app, &e)).filter(|b| inside(b)).collect();
        btns.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(btns.len(), 2, "pills {pills}: Flag and Reject");
        assert!(app.get_glass_back_on() && !app.get_glass_rowlight_on(), "pills {pills}: idle = backings, no light");
        let g = |r: ui::GlassRect| (r.x, r.y, r.w, r.h);
        let close = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01;
        assert!(close(g(app.get_glass_back_flag()), btns[0]), "pills {pills}: the Flag backing is the button: {:?} vs {:?}", app.get_glass_back_flag(), btns[0]);
        assert!(close(g(app.get_glass_back_rej()), btns[1]), "pills {pills}: the Reject backing is the button");
        // armed
        app.set_count_selected(12);
        app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", 12, true).as_str().into());
        app.set_bulk_reject_label(crate::support::bulk_btn_label("Reject", "Un-reject", 12, true).as_str().into());
        away(&app);
        assert!(!app.get_glass_back_on() && app.get_glass_rowlight_on(), "pills {pills}: armed = the light, no backing");
        // the armed panel is wider (counted labels): read it again
        let panel = stage_box(&app, &one(&app, "MainWindow::exifpanel"));
        let inside = |b: &(f32, f32, f32, f32)| b.0 >= panel.0 && b.0 < panel.0 + panel.2 && b.1 >= panel.1 && b.1 < panel.1 + panel.3;
        let flag = E::find_by_element_id(&app, "CullButton::ta").map(|e| stage_box(&app, &e)).filter(|b| inside(b)).fold((f32::INFINITY, 0.0, 0.0, 0.0), |m, b| if b.0 < m.0 { b } else { m });
        let stars = E::find_by_element_id(&app, "CullStarCell::starbox").map(|e| stage_box(&app, &e)).find(|b| inside(b)).expect("the panel's stars");
        for (k, (grow, rise)) in [(5.0f32, 4.0f32), (9.0, 6.0), (11.0, 8.0)].into_iter().enumerate() {
            app.invoke_glass_pick(crate::glass_trial::GLOW as i32, k as i32);
            away(&app);
            let l = app.get_glass_rowlight();
            assert!((l.x - (flag.0 - grow)).abs() < 0.01, "pills {pills}, size {k}: left {l:?} vs Flag {flag:?}");
            assert!((l.x + l.w - (stars.0 + stars.2 + grow)).abs() < 0.01, "pills {pills}, size {k}: right {l:?} vs the last star {stars:?}");
            assert!((l.y - (flag.1 - rise)).abs() < 0.01 && (l.h - (26.0 + 2.0 * rise)).abs() < 0.01, "pills {pills}, size {k}: {l:?}");
        }
        app.invoke_glass_pick(crate::glass_trial::GLOW as i32, 1);
        // lit only with the glass; A9 (the owner's "version 1"): in the Full list too
        assert!(app.invoke_info_row_lit(true) && !app.invoke_info_row_lit(false), "a fallback frame shows today's armed row");
        app.set_info_view(2);
        away(&app);
        assert!(app.invoke_info_row_lit(true) && app.get_glass_rowlight_on() && !app.get_glass_back_on(), "the Full list: the normal view's armed row");
        app.set_info_view(1);
        away(&app);
        // under the pointer: armed, never solid, in every step; not armed, Solid is today's; Full solid
        for under in 0..4 {
            app.invoke_glass_pick(crate::glass_trial::UNDER as i32, under);
            assert!(!app.invoke_info_solid_hover(), "armed, under {under}: the glass stays");
        }
        app.invoke_glass_pick(crate::glass_trial::UNDER as i32, 0);
        app.set_count_selected(0);
        away(&app);
        assert!(app.invoke_info_solid_hover(), "not armed, Solid: today's");
        app.set_info_view(2);
        assert!(app.invoke_info_solid_hover(), "Full: solid");
    }
    // the switch off: nothing of it
    let (app, _g) = glass_pills_rig(1440.0, 900.0, false, true, 1);
    app.set_count_selected(12);
    hover(&app, 700.0, 300.0);
    assert!(!app.get_glass_back_on() && !app.get_glass_rowlight_on() && !app.invoke_info_row_lit(true));
    assert!(app.invoke_info_solid_hover(), "off: today's hover");
}

/// THE LEFT PILL, THE OWNER'S TWO POINTS. L1 (as revised 12 November, 20:56: "for photos without a raw it
/// should simply show its file type in a small rounded rectangle"): with no RAW the pill holds the file type
/// alone (its press ignored; `glass_wire_tests` pins the box), and the full switch for JPG | RAW and for
/// Preview | RAW on a RAW-only shot. L2: the zoom's word AND number take the value ink the host passes
/// (the pill's: #f7f7f7 over the glass, #cccccc without), the accent at a sharp 1:1 and the warning
/// colour while zoomed and loading as before; today's boxed badge is unchanged.
///
/// FALSIFIER: show the box for a RAW-only shot, let a press through without a RAW, keep today's muted
/// grey for the bare word, or let the bare ink reach the boxed badge.
#[test]
fn the_left_pills_switch_and_zoom_ink() {
    use i_slint_core::items::PointerEventButton::Left;
    use std::cell::RefCell;
    use std::rc::Rc;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let opts = |app: &ui::MainWindow| {
        let l = stage_box(app, &one(app, "MainWindow::glpill"));
        ["JPG", "Preview", "RAW"].iter().filter(|t| {
            i_slint_backend_testing::ElementHandle::find_by_accessible_label(app, t).map(|e| stage_box(app, &e)).any(|b| b.1 >= l.1 && b.1 < l.1 + l.3)
        }).map(|t| t.to_string()).collect::<Vec<_>>()
    };
    for (has_raw, finished, want_opts) in [(true, true, vec!["JPG", "RAW"]), (true, false, vec!["Preview", "RAW"]), (false, true, vec!["JPG"])] {
        app.set_cur_has_raw(has_raw);
        app.set_cur_has_finished(finished);
        hover(&app, 700.0, 300.0);
        assert_eq!(opts(&app), want_opts, "has RAW {has_raw}, finished {finished}");
    }
    let raw: Rc<RefCell<Vec<bool>>> = Rc::default();
    let r = raw.clone();
    app.on_set_raw(move |v| r.borrow_mut().push(v));
    let cell = stage_box(&app, &one(&app, "MainWindow::lpseg"));
    let (ox, oy) = (app.get_stage_x(), app.get_content_top());
    click(&app, ox + cell.0 + cell.2 / 2.0, oy + cell.1 + cell.3 / 2.0, Left);
    assert!(raw.borrow().is_empty(), "no RAW: the press is ignored");
    // the zoom's inks, on a production FocusBadge
    let probe = GlassRowProbe::new().expect("the probe");
    let theme = app.global::<ui::Theme>();
    let white = slint::Color::from_rgb_u8(0xf7, 0xf7, 0xf7);
    probe.set_bare(true);
    probe.set_bare_ink(white.into());
    assert_eq!((probe.get_word_ink().color(), probe.get_num_ink().color()), (white, white), "bare: the host's ink for both");
    probe.set_bare_ink(slint::Color::from_rgb_u8(0xcc, 0xcc, 0xcc).into());
    assert_eq!(probe.get_word_ink().color(), slint::Color::from_rgb_u8(0xcc, 0xcc, 0xcc), "bare, no glass: #cccccc");
    probe.set_pct(100);
    assert_eq!((probe.get_word_ink().color(), probe.get_num_ink().color()), (theme.get_accent(), theme.get_accent()), "sharp 1:1: the accent");
    probe.set_zoom(2.0);
    probe.set_detail_live(false);
    assert_eq!(probe.get_word_ink().color(), theme.get_warn(), "zoomed and loading: the warning colour");
    probe.set_bare(false);
    probe.set_pct(23);
    probe.set_zoom(1.0);
    probe.set_detail_live(true);
    assert_eq!((probe.get_word_ink().color(), probe.get_num_ink().color()), (theme.get_text_mute(), theme.get_text_dim()), "today's boxed badge");
}

/// BRIEF 4, T1: THE LEFT PILL'S TAG NAMES ONLY THE PHOTO'S OWN COLOUR SPACE. Through the real settle step:
/// while converting the chip still reads "Adobe RGB → Display P3" (today's RAW / zoom panel keeps it) and the
/// pill's tag "Adobe RGB", in the accent and bold as built; not converting both read "sRGB"; with no reading
/// both read "—". The pill's tag draws `cs-source` (the rig finds "Adobe RGB" in the pill and not the chip's
/// text); the pill gets narrower with it, and the bottom edge's left end follows.
///
/// FALSIFIER: draw `cs-chip` in the pill again, compose `cs-source` from anything but the chip's own source
/// name, or forget to blank it when the chip blanks (the previous photo's name stays in the pill).
#[test]
fn the_left_pills_tag_names_only_the_photos_colour_space() {
    use i_slint_backend_testing::ElementHandle as E;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    let rig = ExifPanelRig::new(&app);
    rig.output_gamut.store(falcon_color::Gamut::DisplayP3.to_i32() as u32, std::sync::atomic::Ordering::Relaxed);
    rig.shot_gamut.borrow_mut().insert(0, falcon_color::Gamut::AdobeRgb);
    rig.cs_built.set(None);
    rig.settle(&app, 0);
    assert_eq!((app.get_cs_chip().as_str(), app.get_cs_source().as_str()), ("Adobe RGB → Display P3", "Adobe RGB"));
    assert!(app.get_cs_converting(), "the tag stays in the accent, bold, while converting");
    hover(&app, 700.0, 300.0);
    let l = stage_box(&app, &one(&app, "MainWindow::glpill"));
    let in_pill = |t: &str| E::find_by_accessible_label(&app, t).map(|e| stage_box(&app, &e)).any(|b| b.1 >= l.1 && b.1 < l.1 + l.3);
    assert!(in_pill("Adobe RGB") && !in_pill("Adobe RGB → Display P3"), "the pill names the photo's space only");
    let narrow = l.2;
    assert!((app.get_lpill_w() - narrow).abs() < 0.01 && (app.get_edge_lend() - (18.0 + narrow + 12.0)).abs() < 0.01, "the bottom edge's left end follows the narrower pill");
    // the same chip text would have been this much wider
    app.set_cs_source(app.get_cs_chip());
    hover(&app, 700.0, 301.0);
    assert!(stage_box(&app, &one(&app, "MainWindow::glpill")).2 > narrow + 40.0, "premise: the arrow and the display's name took room");
    // not converting, and no reading
    rig.output_gamut.store(falcon_color::Gamut::Srgb.to_i32() as u32, std::sync::atomic::Ordering::Relaxed);
    rig.shot_gamut.borrow_mut().insert(1, falcon_color::Gamut::Srgb);
    rig.settle(&app, 1);
    assert_eq!((app.get_cs_chip().as_str(), app.get_cs_source().as_str()), ("sRGB", "sRGB"));
    rig.settle(&app, 2);
    assert_eq!((app.get_cs_chip().as_str(), app.get_cs_source().as_str()), ("—", "—"), "no reading: the honest blank in both");
}

/// BRIEF 4, T2: THE PILL VALUES ROW SETS THE RIGHT PILL'S THREE GAPS, and the layout, the width arithmetic and
/// the room for the name all follow it. For each step, measured on the extended pill's own labels: the gap
/// between two values, from the name to the first value, and from the last value to the flag; the pill's
/// width is the arithmetic's; and in a 1070 px stage whose left pill carries "ProPhoto RGB" the room for a
/// long name grows as the steps tighten. (The name widths are printed for the round's report.)
///
/// FALSIFIER: keep the values' spacing at 18 in the layout (the arithmetic and the drawing disagree), or
/// leave a literal 24 / 30 in the width arithmetic.
#[test]
fn the_pill_values_row_tightens_the_right_pills_values() {
    use i_slint_backend_testing::ElementHandle as E;
    for (w, tag, name) in [(1440.0f32, "sRGB", "IMG_1017"), (1070.0, "ProPhoto RGB", "IMG_1017"), (1070.0, "ProPhoto RGB", "IMG_20261012_183045_edit")] {
        let mut last_room = -1.0f32;
        for (k, (gv, gn, gm)) in [(18.0f32, 24.0f32, 30.0f32), (12.0, 16.0, 22.0), (9.0, 12.0, 16.0)].into_iter().enumerate() {
            let (app, _g) = glass_pills_rig(w, 760.0, true, true, 0);
            app.set_cs_source(tag.into());
            app.set_info_name(name.into());
            app.invoke_glass_pick(crate::glass_trial::PILL_VALUES as i32, k as i32);
            app.set_glass_pin(true);
            hover(&app, 300.0, 200.0);
            hover(&app, 300.0, 201.0);
            let at = format!("stage {w}, {tag}, {name}, step {k}");
            let x = stage_box(&app, &one(&app, "MainWindow::grpill"));
            let right = x.0 + x.2;
            let label = |t: &str| E::find_by_accessible_label(&app, t).map(|e| stage_box(&app, &e)).find(|b| b.1 >= x.1 - 0.01 && b.1 < x.1 + x.3);
            let keep = app.get_rpill_keep();
            let vals: Vec<(f32, f32, f32, f32)> = ["1/250 s", "f/4", "ISO 400", "50 mm", "0 EV"].iter().take(keep as usize).map(|t| label(t).unwrap_or_else(|| panic!("{at}: {t:?}"))).collect();
            for pair in vals.windows(2) {
                assert!((pair[1].0 - (pair[0].0 + pair[0].2) - gv).abs() < 0.01, "{at}: {gv} px between two values");
            }
            if let Some(last) = vals.last() {
                assert!((right - 216.0 - (last.0 + last.2) - gm).abs() < 0.01, "{at}: {gm} px from the last value to the flag");
                let first = vals[0];
                // the name's box ends `gap-name` before the first value
                let name_end = first.0 - gn;
                assert!(name_end >= x.0 + 12.0 - 1.01, "{at}: the name's room starts 12 px in ({name_end})");
                assert!((app.get_rpill_vals_w() - (gn + (last.0 + last.2 - first.0))).abs() < 0.01, "{at}: the arithmetic's values width is the drawn one");
            }
            assert_eq!(x.2, app.get_rpill_ext_w(), "{at}: the pill is the arithmetic's width");
            let room = app.get_rpill_name_w();
            eprintln!("pill values: {at}: name gets {room:.1} px of its {:.1}; keep {keep}; extended {:.1}; left pill {:.1}", app.get_rpill_name_nat(), x.2, app.get_lpill_w());
            // tighter values never take room from the name, and give it more while it is still cut short
            assert!(room >= last_room, "{at}: tighter values never shrink the name's room ({room} vs {last_room})");
            if name.len() > 10 && last_room >= 0.0 && last_room < app.get_rpill_name_nat() {
                assert!(room > last_room, "{at}: a cut-short name gets more room ({room} vs {last_room})");
            }
            last_room = room;
        }
    }
}

/// BRIEF 4, T3: AN ON FLAG OR REJECT IS CLEAN ON THE GLASS. The two causes of the dark rim, each removed only
/// where the panel shows its glass: the ON state's 1 px `Theme.divider` rim is not drawn (`clean`), and the
/// glass draws no backing under a button that is ON (its rectangle is pushed with no width, which the
/// shader skips; the GPU half is in falcon-gpu's glass test). Off the glass — the switch off, a fallback
/// frame, the Full list — the ON button keeps today's rim, and an idle button keeps its backing.
///
/// FALSIFIER: keep `Theme.divider` on an ON button while `clean`, drop the rim off the glass too, or keep
/// the Flag's backing while the photo is flagged.
#[test]
fn an_on_flag_or_reject_is_clean_on_the_glass() {
    let app = boot(); // arms this thread's testing platform for the probe
    let probe = GlassRowProbe::new().expect("the probe");
    let divider = app.global::<ui::Theme>().get_divider();
    probe.set_flagged(true);
    probe.set_clean(false);
    assert_eq!(probe.get_flag_rim(), divider, "off the glass: today's rim on the ON button");
    assert_eq!(probe.get_rej_rim().alpha(), 0, "an idle button has none");
    probe.set_clean(true);
    assert_eq!(probe.get_flag_rim().alpha(), 0, "on the glass: no rim");
    // the window: the row is clean only on the glass, never in the Full list or with the switch off
    drop(app);
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 1);
    assert!(app.invoke_info_row_clean(true) && !app.invoke_info_row_clean(false), "a fallback frame keeps today's rim");
    // no backing under an ON button; the other keeps its own
    let rej_w = app.get_glass_back_rej().w;
    assert!(app.get_glass_back_flag().w > 1.0 && rej_w > 1.0, "premise: both idle buttons have their backing");
    app.set_flagged(true);
    hover(&app, 700.0, 300.0);
    assert_eq!(app.get_glass_back_flag().w, 0.0, "ON Flag: no backing under its opaque face");
    assert_eq!(app.get_glass_back_rej().w, rej_w, "Reject keeps its backing");
    app.set_flagged(false);
    app.set_rejected(true);
    hover(&app, 700.0, 301.0);
    assert!(app.get_glass_back_flag().w > 1.0 && app.get_glass_back_rej().w == 0.0, "ON Reject: likewise");
    app.set_info_view(2);
    hover(&app, 700.0, 302.0);
    // A9 (the owner's "version 1"): the Full list's row is the normal view's: no rim on an ON button on the glass.
    assert!(app.invoke_info_row_clean(true), "the Full list: the normal view's rim rule");
    let (app, _g) = glass_pills_rig(1440.0, 900.0, false, true, 1);
    assert!(!app.invoke_info_row_clean(true), "the switch off: today's rim");
}

/// The single-photo arrow and number share one backing, 26 px high with 4 px of clearance.
/// The number aligns to the left when no status precedes it. At a sharp 1:1 the backing
/// gives way to the accent fill. Compare retains its own action on the shared badge.
///
/// FALSIFIER: drop the hover branch of the compact face, or publish the backing from the pill's own box (or keep
/// its width at a sharp 1:1).
#[test]
fn the_left_pills_zoom_has_a_backing_and_room_for_the_arrow() {
    use i_slint_backend_testing::ElementHandle as E;
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    hover(&app, 700.0, 300.0);
    let l = stage_box(&app, &one(&app, "MainWindow::glpill"));
    let z = stage_box(&app, &one(&app, "MainWindow::lpzoom"));
    let seg = stage_box(&app, &one(&app, "MainWindow::lpseg"));
    assert_eq!(z.3, 26.0, "the switch's height");
    assert_eq!((z.1 - l.1, l.1 + l.3 - (z.1 + z.3)), (seg.1 - l.1, l.1 + l.3 - (seg.1 + seg.3)), "the switch's margins");
    assert_eq!(z.1 - l.1, 4.0);
    // the backing: the button's own rectangle while the pill shows
    assert!(app.get_glass_zoomback_on(), "the glass is on and the left pill is mounted");
    let b = app.get_glass_zoomback();
    assert!((b.x - z.0).abs() < 0.01 && (b.y - z.1).abs() < 0.01 && (b.w - z.2).abs() < 0.01 && (b.h - z.3).abs() < 0.01, "{b:?} vs the button {z:?}");
    // the pill's widths for the report (`--nocapture`)
    let mut widths = Vec::new();
    for (pct, zoom, live, word) in [(23, 1.0f32, true, "Fit"), (99, 2.0, true, ""), (100, 2.0, true, "Focus 1:1")] {
        app.set_zoom_mode(if zoom == 1. { 0 } else { 4 });
        app.set_zoom_pct(pct);
        app.set_zoom(zoom);
        app.set_detail_live(live);
        hover(&app, 700.0, 301.0);
        if word.is_empty() {
            let num = stage_box(&app, &one(&app, "FocusBadge::fbpct"));
            let button = stage_box(&app, &one(&app, "MainWindow::lpzoom"));
            assert!((num.0 - button.0 - 8.0).abs() < 1., "the number starts on the left when there is no status: {num:?} in {button:?}");
        } else {
            assert!(E::find_by_accessible_label(&app, word).any(|e| stage_box(&app, &e).1 >= l.1 - 0.01 && stage_box(&app, &e).1 < l.1 + l.3), "{word:?} in the pill");
        }
        let lw = stage_box(&app, &one(&app, "MainWindow::glpill")).2;
        assert!((app.get_lpill_w() - lw).abs() < 0.01, "the bottom edge follows the pill's width");
        widths.push(format!("\"{word} {pct} %\" {lw:.2} (zoom {:.2})", stage_box(&app, &one(&app, "MainWindow::lpzoom")).2));
    }
    eprintln!("left pill widths: {}", widths.join(", "));
    // at a sharp 1:1 (the last state) the face is solid: no backing under it
    assert_eq!(app.get_glass_zoomback().w, 0.0, "a solid face: no backing");
    app.set_zoom_pct(23);
    app.set_zoom(1.0);
    hover(&app, 700.0, 302.0);
    assert!(app.get_glass_zoomback().w > 1.0);
    let (off, _g2) = glass_pills_rig(1440.0, 900.0, false, true, 0);
    assert!(!off.get_glass_zoomback_on(), "the glass off: no backing");

    // a production badge in that dialect: inks, hover face, solid face
    let probe = GlassRowProbe::new().expect("the probe");
    let theme = app.global::<ui::Theme>();
    let white = slint::Color::from_rgb_u8(0xf7, 0xf7, 0xf7);
    probe.set_compact(true);
    probe.set_host_ink(true);
    probe.set_bare_ink(white.into());
    assert_eq!((probe.get_word_ink().color(), probe.get_num_ink().color()), (white, white), "the pill's bright ink for both");
    let rest = probe.get_badge_face().color();
    assert_eq!(rest, slint::Color::from_argb_u8(0, 0, 0, 0), "transparent at rest, as in the Compare bar");
    let move_to = |x: f32, y: f32| {
        use i_slint_core::input::MouseEvent;
        use i_slint_core::lengths::LogicalPoint;
        i_slint_core::window::WindowInner::from_pub(probe.window())
            .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400)); // the face's ease
    };
    move_to(10.0, 80.0);
    assert_eq!(probe.get_badge_face().color(), theme.get_hover(), "under the pointer: the Compare bar's hover face");
    move_to(300.0, 110.0);
    assert_eq!(probe.get_badge_face().color(), rest, "and back");
    assert!(!probe.get_badge_solid());
    probe.set_pct(100);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400));
    assert!(probe.get_badge_solid(), "a sharp 1:1 fills the face");
    assert_eq!(probe.get_badge_face().color(), theme.get_accent());
    assert_eq!(probe.get_word_ink().color(), theme.get_text_on_accent(), "the compact dialect's ink on the accent");
}


/// BRIEF 4, T7: THE LEFT PILL'S ZOOM BUTTON TAKES THE SWITCH'S CORNER RADIUS. The owner: "the focus/zoom
/// button on the pill has corner radius not matching the rest go make it align with the seg slider next to
/// it". The button wears the JPG / RAW switch's own outer radius (`Theme.radius-ctrl`), and the glass's
/// backing under it takes the same radius from the same theme token. What this row checks is that both are
/// 26 px high, so the same radius reads the same; the rig cannot read a corner radius, so it only prints the
/// window theme's `radius-ctrl`.
///
/// FALSIFIER: give the zoom button or the switch a height other than `pill-ctrl-h` (26 px).
#[test]
fn the_left_pills_zoom_takes_the_switchs_corner_radius() {
    let (app, _g) = glass_pills_rig(1440.0, 900.0, true, true, 0);
    hover(&app, 700.0, 300.0);
    let theme = app.global::<ui::Theme>();
    let z = stage_box(&app, &one(&app, "MainWindow::lpzoom"));
    let s = stage_box(&app, &one(&app, "MainWindow::lpseg"));
    eprintln!("left pill: zoom {} high, switch {} high, radius {}", z.3, s.3, theme.get_radius_ctrl());
    assert_eq!((z.3, s.3), (26.0, 26.0), "the same height, so the same radius reads the same");
}

//! A7 (16 November 2026): what the owner picked after the new look's first test build, batch 1
//! (`memory_archive/rounds/2026-11-15_library_build/BRIEF-A7-picks.md`). Rig and source tests (Slint's testing
//! backend, no window, no GPU). Every item applies while the new look is on (the soft edge, `stage-under`, or the
//! host's glass); with it off each stays exactly as before (the 105 offscreen frames of `platform-tests/stage_look.rs`
//! are equal to the step's start).

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot_folder as boot, boot_title_row as boot_row, count, even, flush, rect, whole};
use crate::ui;

/// ITEM 1 (the owner, 16 November 2026: "there's a weird line above the filmstrip that should not be there(need
/// fix)"): WITH THE SOFT EDGE ON, NEITHER OLD DIVIDER IS DRAWN. The filmstrip's top rule (`fsrule`) and the title
/// bar's bottom rule (`barrule`) are mounted only while the soft edge is off, as the dock's divider already is; with it
/// off both are there as before.
///
/// FALSIFIER (run): mount `fsrule` unconditionally again (drop its `if !root.stage-under :`): "edge on: the
/// filmstrip's top rule" fails.
#[test]
fn the_two_old_dividers_are_not_drawn_on_the_soft_edge() {
    let app = boot(1440.0, 900.0);
    app.set_film_visible(true);
    for under in [false, true] {
        app.set_stage_under_on(under);
        flush();
        assert!(app.get_stage_under() == under, "the soft edge's switch");
        let want = usize::from(!under);
        assert_eq!(count(&app, "MainWindow::fsrule"), want, "edge {}: the filmstrip's top rule", if under { "on" } else { "off" });
        assert_eq!(count(&app, "MainToolbar::barrule"), want, "edge {}: the title bar's bottom rule", if under { "on" } else { "off" });
        assert_eq!(count(&app, "MainWindow::dockdiv"), 0, "the grid is closed: no dock divider either way");
    }
}

// ── Item 2: the title bar's pieces as glass ──────────────────────────────────────────────────────────────────────────

/// ITEM 2 (CHOSEN 5zzd: "the 3 buttons as I circled should be glass instead of the old opaque look"; the path "otherwise
/// need fix"; the chosen window's title bar, Figma group "hud" `1248:11677`): WITH THE SOFT EDGE ON, THE TITLE BAR'S
/// SIX PIECES ARE THE SKETCH'S. At 100, 150 and 200 %: the two toggles are 26 x 26 (`even-px`, so the centred 16 px icon
/// starts on a whole real pixel), every piece is one height, 6 px apart; the path's text sits 14 px in from its piece's
/// sides. With the edge off: the toggles 34 wide and 8 px between the pieces, as before. Their fills and inks (the rig
/// cannot read them as colours; this test does not check them): every piece `Theme.bar-piece` (an alias of the badges' black
/// 32 %, one definition), corner `radius-ctrl` (8), no hairline; a toggle that is on the accent at 16 % (`accent-soft`);
/// the bar's icons `icon-glass`; the counts' numbers Medium (500); the path 12 px; all as before with the bar solid.
///
/// FALSIFIER (run): `hudrow`'s spacing back to `Theme.space-2` whatever the bar: "edge on: 8 px between ... not 6".
#[test]
fn the_title_bar_s_pieces_are_the_sketch_s_glass_pieces() {
    for s in [1.0f32, 1.5, 2.0] {
        let app = boot_row(1440.0, 900.0);
        app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
        app.global::<ui::Theme>().set_device_scale(s);
        app.set_film_visible(true);
        app.set_grid_open(false);
        for under in [false, true] {
            app.set_stage_under_on(under);
            flush();
            let tag = format!("{s} edge {}", if under { "on" } else { "off" });
            let chips: Vec<_> = E::find_by_element_type_name(&app, "SectionChip").map(|e| rect(&e)).collect();
            // the two toggles and the Library button (whose own width and icon are library_titlebar_tests.rs's)
            assert_eq!(chips.len(), 3, "{tag}: the two toggles and the Library button");
            let cw = even(if under { 26.0 } else { 34.0 }, s);
            let ch = even(26.0, s);
            for c in &chips[..2] {
                assert!((c.2 - cw).abs() < 1e-3 && (c.3 - ch).abs() < 1e-3, "{tag}: a toggle {} x {}, not {cw} x {ch}", c.2, c.3);
                let icon = E::find_by_element_type_name(&app, "FilmViewGlyph")
                    .chain(E::find_by_element_type_name(&app, "GridViewGlyph"))
                    .map(|e| rect(&e))
                    .find(|r| r.0 >= c.0 && r.0 + r.2 <= c.0 + c.2 && r.1 >= c.1 && r.1 + r.3 <= c.1 + c.3 && r.2 == 16.0)
                    .unwrap_or_else(|| panic!("{tag}: the toggle's icon"));
                let (dx, dy) = ((icon.0 + 8.0) - (c.0 + c.2 / 2.0), (icon.1 + 8.0) - (c.1 + c.3 / 2.0));
                assert!(dx.abs() < 1e-3 && dy.abs() < 1e-3 && whole(icon.0, s) && whole(icon.1, s), "{tag}: the icon centred on whole pixels");
            }
            let path = E::find_by_element_id(&app, "MainToolbar::pathtxt").next().map(|e| rect(&e)).expect("the path");
            let mut counts: Vec<_> = E::find_by_element_type_name(&app, "HudChip").map(|e| rect(&e)).collect();
            counts.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(counts.len(), 3, "{tag}: the position, picks and rejects");
            let inset = if under { 14.0 } else { 0.0 };
            let gap = if under { 6.0 } else { 8.0 };
            // left to right: toggle, toggle, the Library button, the path's piece, position, picks, rejects
            let mut row = vec![chips[0], chips[1], chips[2], (path.0 - inset, path.1, path.2 + 2.0 * inset, path.3)];
            row.extend(counts.iter().copied());
            for pair in row.windows(2) {
                let between = pair[1].0 - (pair[0].0 + pair[0].2);
                assert!((between - gap).abs() < 1e-3, "{tag}: {between} px between two pieces, not {gap}");
            }
            for m in &row {
                assert!((m.3 - ch).abs() < 1e-3 && (m.1 - row[0].1).abs() < 1e-3, "{tag}: every piece one height at one y");
            }
        }
    }
}

// ── Item 3: one hover on glass, the white 15 % wash ──────────────────────────────────────────────────────────────────

// ── Item 4: the scroll bars' white thumb with a thin dark edge ───────────────────────────────────────────────────────

/// ITEM 4 (S3 and P6 B, the owner's picks): THE SCROLL BARS ON THE SOFT EDGE AND ON GLASS ARE THE WHITE THUMB WITH A
/// THIN DARK EDGE, ONE DEFINITION FOR ALL FIVE. The grid's bar and the filmstrip's seek bar with the soft edge on, and
/// Settings', the Review panel's and the EXIF list's bars while their panel is glass, draw `BarThumb` with `soft`:
/// under the thumb a black 40 % edge (`Theme.bar-rim`, `#00000066`) exactly 1 px outside it all round, corner 4 (the
/// thumb's 3 + 1); the thumb white 35 % / 55 % with the pointer on the bar / the accent while dragging; the track
/// white 12 %. With the edge off, no edge is mounted and the colours are the hosts' own (as before).
///
/// FALSIFIER (run): give `thumbrim` `x: 0px;` (the edge not outside the thumb on the left): "the edge 1 px outside".
#[test]
fn the_scroll_thumb_has_its_thin_dark_edge_on_the_soft_edge_and_on_glass() {
    let app = boot(1440.0, 900.0);
    app.set_film_visible(true);
    app.set_film_vis_frac(0.3);
    app.set_film_frac(0.5);
    app.set_grid_open(true);
    app.set_grid_dock_w(392.0);
    app.set_grid_virtual_h(4000.0);
    for under in [false, true] {
        app.set_stage_under_on(under);
        flush();
        let thumbs: Vec<_> = E::find_by_element_type_name(&app, "BarThumb").map(|e| rect(&e)).collect();
        let rims: Vec<_> = E::find_by_element_id(&app, "BarThumb::thumbrim").map(|e| rect(&e)).collect();
        assert_eq!(thumbs.len(), 2, "edge {under}: the grid's bar and the seek bar");
        if !under {
            assert!(rims.is_empty(), "edge off: no edge");
            continue;
        }
        assert_eq!(rims.len(), 2, "edge on: an edge under each thumb");
        for t in &thumbs {
            let r = rims.iter().find(|r| (r.0 - (t.0 - 1.0)).abs() < 2.0 && (r.1 - (t.1 - 1.0)).abs() < 2.0).expect("its edge");
            assert!(
                (r.0 - (t.0 - 1.0)).abs() < 1e-3 && (r.1 - (t.1 - 1.0)).abs() < 1e-3 && (r.2 - (t.2 + 2.0)).abs() < 1e-3 && (r.3 - (t.3 + 2.0)).abs() < 1e-3,
                "the edge 1 px outside the thumb {t:?}: {r:?}"
            );
        }
    }
}

// ── Item 5: a big panel's list fades out by itself ───────────────────────────────────────────────────────────────────

/// ITEM 5 (P2 C, the owner's pick: the list itself fades out, nothing painted on the glass): WHILE SETTINGS IS GLASS,
/// ITS LIST'S LAST 56 PX FADE INTO THE PANEL'S OWN GLASS (A7 batch 2, the architect's ruling B: 56 px, as the pictures
/// the owner picked drew it; batch 1 built 28). With the panel's glass drawn (a slot planned for its exact
/// rectangle), the dark `PanelBottomFade` is not mounted and ONE `ListFadeGlass` image shows the fade texture's band 0
/// (the panel's own glass rows with a rising alpha, written by the panel's glass encode: `falcon_gpu::list_fade`, its
/// pixels proven in `falcon-gpu/tests/list_fade.rs`): on whole real pixels, from the rounded top of the list's last
/// 56 px down to the row holding its bottom edge, over every column the list touches, pushing that rectangle (window
/// logical px) for Rust (`glass-geo-setfade`). With the panel
/// solid (no slot): today's dark fade and no image. The texture is no marker (the renderer skips a marker image it did
/// not draw: the first build's strips of the canvas would never have shown in the app). The Review panel and the
/// notifications panel mount the same component (bands 1 and 2; Rust's `fade_band` is checked below); Rust's
/// arithmetic for the rows it copies (`glass_backdrop::fade_src`) is pinned below.
///
/// FALSIFIER (run): `strip-rows` from `fade-h / 2` (batch 1), or `fade-h: 28px` again (batch 2): "the fade's rows";
/// the strip back on the rounded place (17 November 2026): "every column the list touches" at 150 %.
#[test]
fn a_big_panel_s_list_fades_into_its_own_glass() {
    for s in [1.0f32, 1.5, 2.0] {
        let app = boot(1200.0, 640.0);
        app.global::<ui::Theme>().set_device_scale(s);
        app.set_glass_on(true);
        app.set_glass_big(true);
        app.set_glass_under(2);
        app.set_settings_open(true);
        app.set_motion_ui(false);
        flush();
        let fades = |app: &ui::MainWindow| E::find_by_element_type_name(app, "PanelBottomFade").count();
        let images = |app: &ui::MainWindow| -> Vec<(f32, f32, f32, f32)> { E::find_by_element_type_name(app, "ListFadeGlass").map(|e| rect(&e)).collect() };
        let solid_fades = fades(&app);
        assert!(solid_fades >= 1 && images(&app).is_empty(), "{s}: solid, today's fade, no image");
        // The panel's glass, planned for its exact rectangle (what `set_d_slots` gives: the tile 1:1 on whole real pixels).
        let g = crate::glass_registry::report(&app, crate::glass_registry::GlassId::Settings).rect;
        let slot = ui::GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: 40,
            clip_y: 30,
            clip_w: (g.w * s).round() as i32,
            clip_h: (g.h * s).round() as i32,
            x: (g.x * s).round() / s,
            y: (g.y * s).round() / s,
            w: (g.w * s).round() / s,
            h: (g.h * s).round() / s,
            gen: 0,
        };
        crate::glass_registry::set_slot(&app, crate::glass_registry::GlassId::Settings, slot);
        // A7 batch 2: the big panels' glass drawn this frame (Rust sets it with the slots: `set_d_slots`), so the fade is 56 px.
        app.global::<ui::BigGlass>().set_set(true);
        flush();
        let flick = E::find_by_element_id(&app, "MainWindow::setflick").next().map(|e| rect(&e)).expect("the list");
        let v = images(&app);
        assert_eq!(v.len(), 1, "{s}: one fade image");
        let f = v[0];
        let bottom = flick.1 + flick.3;
        assert!(whole(f.0, s) && whole(f.1, s) && whole(f.2, s) && whole(f.3, s), "{s}: on whole real pixels: {f:?}");
        // 17 November 2026 (the owner's pick): the strip covers every real pixel the list touches: from the column
        // holding its left edge to the one holding its right edge, down to the row holding its bottom edge; its
        // first row is the rounded top of the 56 px.
        let first = ((bottom - 56.0) * s).round();
        let last = (bottom * s - 1e-3).ceil();
        assert!((f.1 * s - first).abs() < 1e-3 && ((f.1 + f.3) * s - last).abs() < 1e-3, "{s}: the fade's rows {} .. {}, not {first} .. {last}", f.1 * s, (f.1 + f.3) * s);
        let (l, r) = ((flick.0 * s + 1e-3).floor(), ((flick.0 + flick.2) * s - 1e-3).ceil());
        assert!((f.0 * s - l).abs() < 1e-3 && ((f.0 + f.2) * s - r).abs() < 1e-3, "{s}: every column the list touches ({f:?} vs {flick:?})");
        let geo = app.get_glass_geo_setfade();
        assert!((geo.x - f.0).abs() < 1e-3 && (geo.y - f.1).abs() < 1e-3 && (geo.w - f.2).abs() < 1e-3 && (geo.h - f.3).abs() < 1e-3, "{s}: the rectangle pushed for Rust is the strip's: {geo:?}");
        assert_eq!(fades(&app), solid_fades - 1, "{s}: on the glass Settings' dark fade is not mounted");
    }
    // Rust's rows: the fade's rectangle (window device px) inside the panel's tile (canvas corner `at`, window corner
    // `org`), wholly inside it and its band, else none.
    use crate::glass_backdrop::{fade_band, fade_src, Surface, FADE_BAND_H, FADE_W};
    assert_eq!((fade_band(Surface::Settings), fade_band(Surface::Review), fade_band(Surface::Events), fade_band(Surface::Tip)), (Some(0), Some(1), Some(2), None));
    assert_eq!(FADE_BAND_H, 256, "the band height `ListFadeGlass` reads (`band * 256`): 56 px at up to 450 %");
    let (at, tile, org) = ([100u32, 50u32], [100u32, 50u32, 560u32, 1000u32], [-11i32, 60i32]);
    assert_eq!(fade_src(at, tile, org, [19, 1000, 480, 42]), Some([130, 990, 480, 42]), "taken into the tile");
    assert_eq!(fade_src(at, tile, org, [-20, 1000, 480, 42]), None, "left of the tile");
    assert_eq!(fade_src(at, tile, org, [19, 1030, 480, 42]), None, "below the tile");
    assert_eq!(fade_src(at, tile, org, [19, 1000, 0, 42]), None, "empty");
    assert_eq!(fade_src([0, 0], [0, 0, 4000, 4000], [0, 0], [0, 0, FADE_W as i32 + 1, 10]), None, "wider than the fade texture");
    assert_eq!(fade_src([0, 0], [0, 0, 4000, 4000], [0, 0], [0, 0, 10, FADE_BAND_H as i32 + 1]), None, "taller than a band");
}

// ── Item 6: the small labels over the photo are dark glass 55 ────────────────────────────────────────────────────────

/// ITEM 6 (P4 C, the owner's pick): THE SMALL LABELS OVER THE PHOTO ARE DARK GLASS 55 WITH THE NEW GLASS. While the new glass is chosen
/// (`glass-on`, the switch that makes the tooltips glass) each takes `Theme.dark-glass` (black 55 %) with
/// `Theme.dark-glass-rim` (a white 10 % line just inside its edge) and no shadow of its own: the three "Loading…" pills
/// (the stage's and A/B Compare's two halves'), the both-pinned hint, the hover preview's "Loading…", "Scanning…" and
/// the export and reading-dates cards (GlassPanel's `dark-glass`). Otherwise each is as before. (The rig cannot read
/// colours: it checks that the export card mounts its line with the new glass and none without.)
///
/// FALSIFIER: the export card's `dark-glass` set to `false`: "glass true: the card's line".
#[test]
fn the_small_labels_over_the_photo_are_dark_glass_55() {
    // The rig: the export card with the new glass carries the line; without, none.
    let app = boot(1440.0, 900.0);
    app.set_export_running(true);
    for on in [false, true] {
        app.set_glass_on(on);
        flush();
        assert_eq!(count(&app, "GlassPanel::darkrim"), usize::from(on), "glass {on}: the card's line");
    }
}

// ── Item 7: the colour-space note and the preload meter's tooltip on the tooltips' glass, at 7 : 1 ───────────────────

/// ITEM 7 (P5 B, the owner's pick: "the tooltips' glass"; then "Also P5B should use 7:1"): ONE TOOLTIP GLASS, WHOSE
/// TEXT KEEPS 7 TO 1, FOR THE TOOLTIP, THE COLOUR SPACE'S NOTE AND THE PRELOAD METER'S TOOLTIP. The three surfaces
/// (`Surface::Tip`, `Note`, `MeterTip`) are in `Material::Tip`: the corner pills' glass (frost, tint, shadow, thin rim)
/// darkened to the menus' step of the same rule, their own three values (the adaptive contrast `glass::MENU_RATIO`, 7;
/// the fixed transmission; the dim-first ceiling), no new number. With the new glass the note (in either of its places) and the
/// meter's tooltip register on the real backdrop while they show, at their live rectangle, at the tooltip's corner
/// (6 px), outside every Slint layer, and their own fill gives way to the glass; hidden, nothing registers. Their
/// text is `Theme.tip-ink` (the text white), one place for all four (the rig does not read it).
///
/// FALSIFIER (run): put the three back on the pills' glass (`=> Material::Pills`): "7 to 1".
#[test]
fn the_tooltips_glass_keeps_its_text_at_7_to_1_and_covers_the_note_and_the_meter() {
    use crate::glass_backdrop::{Material, Surface};
    use crate::glass_wire_tests as gw;
    use falcon_gpu::glass;
    let m = crate::glass_trial::materials_for(&crate::glass_trial::TrialValues::default(), 1.0, glass::GLASS_TINT);
    assert_eq!(glass::MENU_RATIO, 7.0, "the menus' step: 7 to 1");
    for s in [Surface::Tip, Surface::Note, Surface::MeterTip] {
        assert_eq!(s.material(), Material::Tip, "{s:?}: the tooltips' glass, 7 to 1");
        assert!(s.thin(), "{s:?}: the pills' thin rim");
    }
    let tip = m.of(Material::Tip);
    assert_eq!((tip.contrast, tip.transmission, tip.ceiling), (m.menu.contrast, m.menu.transmission, m.menu.ceiling), "the menus' darkening, all three forms");
    assert!(tip.contrast == 0.0 || tip.contrast == 7.0, "the adaptive step is 7 to 1 (or the trial's fixed dimming)");
    assert_eq!((tip.frost, tip.twoway_sigma, tip.tint, tip.shadow, tip.shadow_a), (m.pills.frost, m.pills.twoway_sigma, m.pills.tint, m.pills.shadow, m.pills.shadow_a), "the pills' frost, tint and shadow");
    // The two new places, in the window.
    let app = crate::test_rig::boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    crate::test_rig::frame(&app);
    assert!(gw::scene(&app).iter().all(|s| s.surf != Surface::Note && s.surf != Surface::MeterTip), "hidden: nothing registers");
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cs_note("Adobe RGB, converted to the display".into());
    app.set_cs_hover(true);
    crate::test_rig::frame(&app);
    let d = gw::scene(&app);
    let n = d.iter().find(|s| s.surf == Surface::Note).expect("the note registers while it shows");
    let g = crate::glass_registry::report(&app, crate::glass_registry::GlassId::NoteStage).rect;
    assert_eq!(n.rect, [g.x, g.y, g.w, g.h], "at its live rectangle");
    assert_eq!(n.radius, 6.0, "the tooltip's corner");
    let img = &gw::items_with_id(&app, "MainWindow::glassnote");
    assert_eq!(img.len(), 1, "its glass image under it");
    assert!(gw::layers_round(&img[0]).is_empty(), "the note's glass lies in a layer: {:?}", gw::layers_round(&img[0]));
    app.set_cs_hover(false);
    app.set_cache_meter_tip("Cache: behind 4/9, ahead 12/20".into());
    app.set_cache_meter_cx(300.0);
    app.set_cache_meter_cy(47.0);
    app.set_cache_meter_hover(true);
    crate::test_rig::frame(&app);
    let d = gw::scene(&app);
    assert!(d.iter().all(|s| s.surf != Surface::Note), "the note hidden again");
    let t = d.iter().find(|s| s.surf == Surface::MeterTip).expect("the meter's tooltip registers while it shows");
    let g = crate::glass_registry::report(&app, crate::glass_registry::GlassId::MeterTip).rect;
    assert_eq!(t.rect, [g.x, g.y, g.w, g.h]);
    let img = &gw::items_with_id(&app, "MainWindow::glassmtip");
    assert!(img.len() == 1 && gw::layers_round(&img[0]).is_empty(), "the meter tooltip's glass outside every layer");
}


// ── Item 8: the Review panel's two dividers ──────────────────────────────────────────────────────────────────────────


// ── A9, item 1 (AMENDMENT 2): no shadow inside a tile's rounded clip ──────────────────────────────────────────────────

// (A9, item 1: that a tile's rounded clip holds no shadow but its own is the rule
// `a_tiles_rounded_clip_holds_no_shadow_but_its_own` in `slint_rules_tests.rs`.)

// ── Item 9: a thumbnail's side fill is black 32 % ────────────────────────────────────────────────────────────────────

/// ITEM 9 (P3 B, the owner: "I would like to use B for the grid and filmstrip"): A THUMBNAIL'S SIDE FILL IS BLACK 32 %.
/// Where a photo does not fill its tile, the tile's fill on the soft edge and on glass is `Theme.tile-side`, the
/// badges' black 32 % (one definition): the booted window's token is `#00000052`, the same colour as
/// `Theme.photo-badge`. Which tiles take it is drawn in the offscreen frames.
///
/// FALSIFIER (run): `tile-side: #000000cc;` in the theme: "the side fill: black 32 %".
#[test]
fn a_thumbnail_s_side_fill_is_black_32() {
    let app = boot(1400.0, 900.0);
    let theme = app.global::<ui::Theme>();
    assert_eq!(theme.get_tile_side(), slint::Color::from_argb_u8(0x52, 0, 0, 0), "the side fill: black 32 %");
    assert_eq!(theme.get_tile_side(), theme.get_photo_badge(), "the badges' black 32 %, one definition");
}

// ── B4 (19 November 2026): the soft top edge of a scrolling panel's list ────────────────────────────────────────────

/// A slot planned for exactly the rectangle `g` (window logical px) at `s`, as `set_d_slots` gives it.
fn slot_for(g: ui::GlassRect, s: f32) -> ui::GlassSlot {
    ui::GlassSlot {
        on: true,
        fx: g.x,
        fy: g.y,
        fw: g.w,
        fh: g.h,
        clip_x: 40,
        clip_y: 30,
        clip_w: (g.w * s).round() as i32,
        clip_h: (g.h * s).round() as i32,
        x: (g.x * s).round() / s,
        y: (g.y * s).round() / s,
        w: (g.w * s).round() / s,
        h: (g.h * s).round() / s,
        gen: 0,
    }
}

/// A wheel notch at (x, y) and the glide after it, on Slint's clock.
fn wheel_at(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(x, y),
        delta_x: 0.0,
        delta_y: dy,
        phase: i_slint_core::input::TouchPhase::Cancelled,
    });
    flush();
    for _ in 0..6 {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        flush();
    }
}

/// B4 (the owner, 19 November 2026, looking at Settings in the new glass: "the upper edge of the scrollable panel like
/// settings uses a sharp cut while there is a nice soft falloff on the bottom - use a soft falloff for the top too
/// (appear when scrolled up for a bit, same logic as the bottom one which disappears if reaches the end)"): EACH BIG
/// PANEL'S LIST GETS ITS BOTTOM EDGE MIRRORED AT ITS TOP WHILE IT IS SCROLLED DOWN. Settings (at 100, 150 and 200 %),
/// the Review panel and the notifications panel (at 150 %), each on its glass: one `ListTopFadeGlass` image is mounted
/// with the glass and none without it (legacy blur, every pixel as before); at the very top it is not shown (the
/// rectangle it pushes for Rust is empty, so nothing is written for it); scrolled down it covers the list's first 56 px
/// (the panel's bottom edge's own height) on whole real pixels: from the row holding the list's top edge (floor) to the
/// rounded end of the 56 px, over every column the list touches (as the bottom edge's), and pushes that rectangle; the
/// bottom edge's own strip stays where its row (`a_big_panel_s_list_fades_into_its_own_glass`) pins it; scrolled back to
/// the top it is gone again. Rust's top-edge bands are the bottom edges' four (stage 6: the Folders panel's tree the
/// fourth) plus four (`top_fade_band`, checked below).
///
/// FALSIFIERS (main_window.slint): `settopfade`'s `more` taken from the bottom edge's (`setflick.viewport-height +
/// setflick.viewport-y > setflick.height + 1px`): "shown at rest"; `more: true`: likewise; `fade-h: 28px` on
/// `settopfade`: "the top edge's rows".
#[test]
fn a_big_panel_s_list_gets_its_bottom_edge_mirrored_at_its_top_while_scrolled_down() {
    type Geo = fn(&ui::MainWindow) -> ui::GlassRect;
    struct Member {
        name: &'static str,
        scales: &'static [f32],
        open: fn(&ui::MainWindow),
        panel: Geo,
        plan: fn(&ui::MainWindow, ui::GlassSlot),
        drawn: fn(&ui::MainWindow),
        list: &'static str,
        bottom: Geo,
        top: Geo,
    }
    let members = [
        Member {
            name: "Settings",
            scales: &[1.0, 1.5, 2.0],
            open: |app| app.set_settings_open(true),
            panel: |app| crate::glass_registry::report(app, crate::glass_registry::GlassId::Settings).rect,
            plan: |app, s| crate::glass_registry::set_slot(app, crate::glass_registry::GlassId::Settings, s),
            drawn: |app| app.global::<ui::BigGlass>().set_set(true),
            list: "MainWindow::setflick",
            bottom: |app| app.get_glass_geo_setfade(),
            top: |app| app.get_glass_geo_settopfade(),
        },
        Member {
            name: "the Review panel",
            scales: &[1.5],
            open: |app| {
                let tile = |idx: i32| ui::FilmItem { number: (idx + 1).to_string().into(), badge: "JPG".into(), valid: true, idx, ..Default::default() };
                let rows: Vec<ui::SelTileRow> = (0..30).map(|k| ui::SelTileRow { a: tile(2 * k), b: tile(2 * k + 1), has_b: true }).collect();
                crate::review_rows_tests::show_whole_list(app, slint::ModelRc::new(slint::VecModel::from(rows)));
                app.set_sel_open(true);
            },
            panel: |app| crate::glass_registry::report(app, crate::glass_registry::GlassId::Review).rect,
            plan: |app, s| crate::glass_registry::set_slot(app, crate::glass_registry::GlassId::Review, s),
            drawn: |app| app.global::<ui::BigGlass>().set_sel(true),
            list: "MainWindow::selwrap / ReviewPanel::selgrid",
            bottom: |app| app.get_glass_geo_selfade(),
            top: |app| app.get_glass_geo_seltopfade(),
        },
        Member {
            name: "the notifications panel",
            scales: &[1.5],
            open: |app| {
                let rows: Vec<ui::NotifRow> = (0..40).map(|i| ui::NotifRow { text: format!("Row {i}").into(), when: "just now".into(), seq: -1, jump_to: -1, ..Default::default() }).collect();
                app.set_notif_model(slint::ModelRc::new(slint::VecModel::from(rows)));
                app.set_notif_open(true);
            },
            panel: |app| crate::glass_registry::report(app, crate::glass_registry::GlassId::Events).rect,
            plan: |app, s| crate::glass_registry::set_slot(app, crate::glass_registry::GlassId::Events, s),
            drawn: |app| app.global::<ui::BigGlass>().set_ev(true),
            list: "MainWindow::notifflick",
            bottom: |app| app.get_glass_geo_evfade(),
            top: |app| app.get_glass_geo_evtopfade(),
        },
    ];
    let tops = |app: &ui::MainWindow| -> Vec<(f32, f32, f32, f32)> { E::find_by_element_type_name(app, "ListTopFadeGlass").map(|e| rect(&e)).collect() };
    for m in &members {
        for &s in m.scales {
            let what = format!("{} at {s}", m.name);
            let app = boot(1200.0, 640.0);
            app.global::<ui::Theme>().set_device_scale(s);
            app.set_glass_on(true);
            app.set_glass_big(true);
            app.set_glass_under(2);
            (m.open)(&app);
            flush();
            assert!(tops(&app).is_empty(), "{what}: solid, no top edge");
            (m.plan)(&app, slot_for((m.panel)(&app), s));
            (m.drawn)(&app);
            flush();
            assert_eq!(tops(&app).len(), 1, "{what}: one top edge with the glass");
            let empty = |g: &ui::GlassRect| g.w <= 0.0 || g.h <= 0.0;
            assert!(empty(&(m.top)(&app)), "{what}: not shown at rest (the very top): {:?}", (m.top)(&app));
            let bottom_at_rest = (m.bottom)(&app);
            let list = crate::test_rig::find(&app, m.list).first().map(rect).expect("the list");
            wheel_at(&app, list.0 + list.2 / 2.0, list.1 + list.3 / 2.0, -160.0);
            let list = crate::test_rig::find(&app, m.list).first().map(rect).expect("the list");
            let g = (m.top)(&app);
            assert!(!empty(&g), "{what}: shown once scrolled down");
            let f = tops(&app)[0];
            assert!(whole(f.0, s) && whole(f.1, s) && whole(f.2, s) && whole(f.3, s), "{what}: on whole real pixels: {f:?}");
            let first = (list.1 * s + 1e-3).floor();
            let last = ((list.1 + 56.0) * s).round();
            assert!((f.1 * s - first).abs() < 1e-3 && ((f.1 + f.3) * s - last).abs() < 1e-3, "{what}: the top edge's rows {} .. {}, not {first} .. {last}", f.1 * s, (f.1 + f.3) * s);
            let (l, r) = ((list.0 * s + 1e-3).floor(), ((list.0 + list.2) * s - 1e-3).ceil());
            assert!((f.0 * s - l).abs() < 1e-3 && ((f.0 + f.2) * s - r).abs() < 1e-3, "{what}: every column the list touches ({f:?} vs {list:?})");
            assert!((g.x - f.0).abs() < 1e-3 && (g.y - f.1).abs() < 1e-3 && (g.w - f.2).abs() < 1e-3 && (g.h - f.3).abs() < 1e-3, "{what}: the rectangle pushed for Rust is the strip's: {g:?}");
            let b = (m.bottom)(&app);
            assert!((b.x - bottom_at_rest.x).abs() < 1e-3 && (b.y - bottom_at_rest.y).abs() < 1e-3 && (b.w - bottom_at_rest.w).abs() < 1e-3 && (b.h - bottom_at_rest.h).abs() < 1e-3, "{what}: the bottom edge stays where it was: {b:?}");
            wheel_at(&app, list.0 + list.2 / 2.0, list.1 + list.3 / 2.0, 4000.0);
            assert!(empty(&(m.top)(&app)), "{what}: gone again at the very top");
            app.set_glass_on(false);
            flush();
            assert!(tops(&app).is_empty(), "{what}: legacy blur, no top edge");
        }
    }
    use crate::glass_backdrop::{fade_band, top_fade_band, Surface, FADE_BANDS, FADE_BAND_H};
    assert_eq!(
        (top_fade_band(Surface::Settings), top_fade_band(Surface::Review), top_fade_band(Surface::Events), top_fade_band(Surface::FoldersPanel), top_fade_band(Surface::Tip)),
        (Some(4), Some(5), Some(6), Some(7), None)
    );
    assert_eq!((FADE_BANDS, FADE_BAND_H), (8, 256), "four bottom edges and four top edges, `(band + 4) * 256`");
    assert_eq!(fade_band(Surface::Settings), Some(0), "the bottom edges' bands as before");
}

/// B4 (the owner, 19 November 2026: "use a soft falloff for the top too"): EVERY OTHER SURFACE THAT SHOWS A SOFT BOTTOM
/// EDGE WITH THE NEW GLASS GETS IT MIRRORED AT ITS TOP, BY THE SAME MEANS, ONLY WHILE IT SHOWS THE NEW GLASS. The four
/// menus (the photo's, the Review tile's, the Language list and Sort) and the welcome dialog wear `PanelBottomFade` (the
/// dark gradient in the panel's colour) in both looks; each gets `PanelTopFade` (the same gradient, its opaque stop at the
/// top, the same 28 px and ease) over its list's first 28 px, mounted only while that surface shows its glass (its own
/// `glass`), shown while its list continues above (`viewport-y < -1px`, so not at the very top). The rig checks the
/// Language list: on its glass it mounts one `PanelTopFade` on its list's top edge, as wide as its list; with legacy
/// blur none is mounted anywhere. The EXIF list (`ExifRowsView`) shows no soft edge with the new glass (`glass-list`: its scroll
/// bar instead), so it gets none at the top.
///
/// FALSIFIER: the menu shell's `topfade` mounted without its `panel.glass` condition: "legacy blur, no top edge".
#[test]
fn the_menus_and_the_welcome_dialog_get_the_mirrored_dark_top_edge_on_their_glass_only() {
    let fades = |app: &ui::MainWindow| -> Vec<(f32, f32, f32, f32)> { E::find_by_element_type_name(app, "PanelTopFade").map(|e| rect(&e)).collect() };
    let s = 1.5f32;
    let app = boot(1200.0, 640.0);
    app.global::<ui::Theme>().set_device_scale(s);
    let names: Vec<slint::SharedString> = (0..12).map(|i| format!("Language {i}").into()).collect();
    app.set_language_options(slint::ModelRc::new(slint::VecModel::from(names)));
    app.set_language_menu_x(300.0);
    app.set_language_menu_y(120.0);
    app.set_language_menu_open(true);
    flush();
    assert!(fades(&app).is_empty(), "legacy blur, no top edge");
    app.set_glass_on(true);
    app.set_glass_big(true);
    app.set_glass_under(2);
    flush();
    let g = crate::glass_registry::report(&app, crate::glass_registry::GlassId::LanguageList).rect;
    crate::glass_registry::set_slot(&app, crate::glass_registry::GlassId::LanguageList, slot_for(g, s));
    flush();
    let v = fades(&app);
    assert_eq!(v.len(), 1, "the Language list on its glass: one top edge");
    let list = crate::test_rig::find(&app, "MainWindow::langmenu / MenuPanel::flick").into_iter().next().map(|e| rect(&e)).expect("the list");
    let f = v[0];
    assert!((f.0 - list.0).abs() < 1e-3 && (f.1 - list.1).abs() < 1e-3 && (f.2 - list.2).abs() < 1e-3 && (f.3 - 28.0).abs() < 1e-3, "its list's first 28 px: {f:?} on {list:?}");
    app.set_glass_on(false);
    flush();
    assert!(fades(&app).is_empty(), "legacy blur again, no top edge");
}

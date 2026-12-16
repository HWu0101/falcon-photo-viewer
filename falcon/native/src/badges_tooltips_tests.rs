//! A4 (16 November 2026): the small badges on a picture take the owner's samples (GL25), and the tooltip takes the
//! corner pills' glass (LB8 A). Brief: `memory_archive/rounds/2026-11-15_library_build/BRIEF-A4-badges-tooltips.md`.
//! Rig tests (Slint's testing backend, no window, no GPU). The pixels (each badge over a white, a black
//! and a mid picture; the tooltip's glass over the photo, a bar and a panel) are measured offscreen by
//! `platform-tests/stage_look.rs` (`FALCON_LOOK_A4=1`).

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::glass_backdrop::{self, Material, Surface};
use crate::glass_trial::{self, TrialValues};
use crate::glass_wire_tests::{image_of, items_with_id, layers_round, scene};
use crate::test_rig::{boot, flush, frame};
use crate::ui;

/// ITEM 1 (GL25, the owner: "update the small badges to match the samples here"): THE SMALL DARK BADGES ON A PICTURE
/// TAKE THEIR OWN TOKEN, BLACK 32 %. The booted window's `Theme.photo-badge` is `#00000052` (black at 32 %: 0x52 = 82
/// of 255), and `Theme.badge-bg` (80 % near-black, `#0a0a0acc`) keeps its value for its other users, none on a
/// picture. The badges themselves over a white, a black and a mid picture are measured offscreen
/// (`platform-tests/stage_look.rs`, `FALCON_LOOK_A4=1`).
///
/// FALSIFIER (run): `photo-badge: #000000cc;` in the theme: "the token: black at 32 %".
#[test]
fn the_badge_token_on_a_picture_is_black_32() {
    let app = boot(1400.0, 900.0);
    let theme = app.global::<ui::Theme>();
    assert_eq!(theme.get_photo_badge(), slint::Color::from_argb_u8(0x52, 0, 0, 0), "the token: black at 32 %");
    assert_eq!(theme.get_badge_bg(), slint::Color::from_argb_u8(0xcc, 0x0a, 0x0a, 0x0a), "the old token keeps its value for its other users");
}

// ── Item 3: the tooltip in glass (LB8 A) ─────────────────────────────────────────────────────────────────────────

/// Shows `text` from a host at (cx, cy) (cy 0: the title bar's sentinel), as a host's hover does.
fn tip(app: &ui::MainWindow, text: &str, cx: f32, cy: f32) {
    let t = app.global::<ui::Tip>();
    t.set_cx(cx);
    t.set_cy(cy);
    t.set_text(text.into());
    flush();
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
}

fn tip_opacity(app: &ui::MainWindow) -> f32 {
    E::find_by_element_id(app, "MainWindow::tiplayer").next().map_or(0.0, |e| e.computed_opacity())
}

fn tip_rect(app: &ui::MainWindow) -> [f32; 4] {
    [app.get_tip_x(), app.get_tip_y(), app.get_tip_w(), app.get_tip_h()]
}

/// The surfaces' tiles planned and their slots set, as `glass_trial::Glass::frame_backdrop` does each frame.
fn plan_frame(app: &ui::MainWindow) -> (Vec<glass_backdrop::DSurface>, Vec<glass_backdrop::Tile>) {
    let d = scene(app);
    let tiles = glass_backdrop::plan(&d, 1.0, &tip_materials(), (2048, 2048)).expect("fits");
    glass_trial::set_d_slots(app, &tiles, &d);
    flush();
    (d, tiles)
}

fn tip_materials() -> glass_backdrop::Materials {
    glass_trial::materials_for(&TrialValues::default(), 1.0, falcon_gpu::glass::GLASS_TINT)
}

/// ITEM 3 (LB8 A, the owner: a tooltip is "Glass, like the corner pills."): WITH THE NEW GLASS THE TOOLTIP IS THE CORNER
/// PILLS' GLASS, AT ITS OWN SIZE AND CORNER, ONLY WHILE IT SHOWS. The tooltip registers on the real backdrop from the
/// first frame of its fade in (after the 600 ms pause, as today) to the moment it hides, at its live rectangle (the
/// title bar's 47 px line and a positioned host's place alike), with the pills' glass (their tint and shadow; since A7 the
/// tooltips' own `Material::Tip`, darkened to the menus' 7 to 1, the owner: "Also P5B should use 7:1") and their thin rim, at `Theme.radius-sm` (6 px); its image fades with it and is drawn
/// only for the rectangle planned (a tooltip re-labelled in place waits for its next tile, today's dark look meanwhile);
/// it lies outside every Slint layer and is the last surface of the frame, above the toast. Not while hidden, not with
/// legacy blur, not under the Mac's separate title bar (today's dark tooltip).
///
/// FALSIFIER: report the tooltip whether it shows or not (drop `shown: tiplayer.visible` from its `GlassSpot`,
/// `tipspot` in main_window.slint): a hidden tooltip is registered (it would cost a read of the frame at rest).
#[test]
fn the_tooltip_takes_the_pills_glass_only_while_it_shows() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    // With legacy blur: nothing registers, no glass image.
    app.set_glass_on(false);
    tip(&app, "Browse speed", 300.0, 0.0);
    wait(800);
    assert!(tip_opacity(&app) > 0.99, "the tooltip shows (today's) with Blur");
    assert!(scene(&app).is_empty(), "Blur: nothing registers");
    assert_eq!(items_with_id(&app, "MainWindow::glasstip").len(), 0, "Blur: no glass image");
    tip(&app, "", 300.0, 0.0);
    // With the new glass.
    app.set_glass_on(true);
    frame(&app);
    assert_eq!(items_with_id(&app, "MainWindow::glasstip").len(), 1, "with Glass the image is always mounted");
    assert!(scene(&app).iter().all(|s| s.surf != Surface::Tip), "hidden: not registered");
    assert_eq!(image_of(&app, "MainWindow::glasstip").map_or(-1.0, |(_, o)| o), 0.0, "hidden: not drawn");
    let glass = &items_with_id(&app, "MainWindow::glasstip")[0];
    assert!(layers_round(glass).is_empty(), "the tooltip's glass lies in a layer: {:?}", layers_round(glass));
    for (cx, cy, what) in [(300.0f32, 0.0f32, "the title bar's line"), (700.0, 500.0, "a positioned host")] {
        tip(&app, "Browse speed", cx, cy);
        wait(300);
        assert!(scene(&app).iter().all(|s| s.surf != Surface::Tip), "{what}: during the 600 ms pause, not registered");
        wait(330);
        let fade = tip_opacity(&app);
        assert!(fade > 0.0 && fade < 1.0, "{what}: mid-fade ({fade})");
        let (d, tiles) = plan_frame(&app);
        let s = d.last().expect("a surface");
        assert_eq!(s.surf, Surface::Tip, "{what}: the tooltip is the frame's last surface");
        assert_eq!(s.surf.material(), Material::Tip, "the tooltips' glass: the corner pills' at the menus' 7 to 1 (A7)");
        assert!(s.surf.thin(), "the pills' thin rim");
        assert_eq!(s.radius, 6.0, "its own corner, Theme.radius-sm");
        assert_eq!(s.hover, 0.0, "no look under the pointer");
        let live = tip_rect(&app);
        assert_eq!(s.rect, live, "{what}: pushed at its live rectangle");
        if cy == 0.0 {
            assert_eq!(live[1], 47.0, "the title bar's tooltip keeps its 47 px line");
        } else {
            assert_eq!(live[1], cy, "a positioned host's tooltip keeps its place");
        }
        let t = tiles.iter().find(|t| t.surf == Surface::Tip).expect("its tile");
        let m = tip_materials();
        assert_eq!(t.params.rims[0], m.pill_rim, "planned with the pills' thin rim");
        assert_eq!((t.params.tint, t.params.shadow, t.params.shadow_a), (m.pills.tint, m.pills.shadow, m.pills.shadow_a), "the pills' tint and shadow");
        // A7 (the owner: "Also P5B should use 7:1"): the darkening is the menus' step of the same rule.
        assert_eq!((t.params.contrast, t.params.transmission, t.params.ceiling), (m.menu.contrast, m.menu.transmission, m.menu.ceiling), "the menus' 7 to 1");
        assert_eq!(t.shape.radius, 6.0, "drawn at its own corner");
        let (r, o) = image_of(&app, "MainWindow::glasstip").expect("the tooltip's glass");
        assert!((o - fade).abs() < 1e-6, "{what}: the glass fades with the tooltip: {o} against {fade}");
        assert!(r.0 <= live[0] && r.1 <= live[1] && r.0 + r.2 >= live[0] + live[2] && r.1 + r.3 >= live[1] + live[3], "{what}: the tile {r:?} round the tooltip {live:?}");
        wait(200);
        let (_, _) = plan_frame(&app);
        assert_eq!(image_of(&app, "MainWindow::glasstip").map_or(0.0, |(_, o)| o), 1.0, "{what}: at rest, drawn whole");
        // Re-labelled in place (another host under the pointer): a new width waits for its next tile.
        tip(&app, "Compare two photos side by side", cx, cy);
        assert_eq!(image_of(&app, "MainWindow::glasstip").map_or(0.0, |(_, o)| o), 0.0, "{what}: a re-labelled tooltip waits for its next tile");
        let (d, _) = plan_frame(&app);
        assert_eq!(d.last().map(|s| s.rect), Some(tip_rect(&app)), "{what}: the next frame plans the new rectangle");
        assert_eq!(image_of(&app, "MainWindow::glasstip").map_or(0.0, |(_, o)| o), 1.0);
        // Hidden at once (tooltip convention): not registered, not drawn.
        tip(&app, "", cx, cy);
        let (d, _) = plan_frame(&app);
        assert!(d.iter().all(|s| s.surf != Surface::Tip), "{what}: hidden, not registered");
        assert_eq!(image_of(&app, "MainWindow::glasstip").map_or(-1.0, |(_, o)| o), 0.0);
    }
    // Paint order: the toast is up too; the tooltip is still last.
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    app.set_toast_show(true);
    tip(&app, "Browse speed", 300.0, 0.0);
    wait(800);
    let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).collect();
    assert_eq!(order.last(), Some(&Surface::Tip), "the tooltip above the toast: {order:?}");
    // Under the Mac's separate title bar: today's dark tooltip.
    app.set_mac_experiment_host(true);
    assert!(scene(&app).iter().all(|s| s.surf != Surface::Tip), "the Mac's separate title bar: not registered");
    app.set_mac_experiment_host(false);
}

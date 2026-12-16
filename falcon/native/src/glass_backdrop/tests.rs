//! Stage 5a: the real backdrop's plan (pure, no GPU). The renderer and the hook on a real GPU are pinned
//! by `falcon-gpu/tests/glass_backdrop.rs` (the two-path proof) and `platform-tests/backdrop.rs` (the
//! patched renderer).

use super::*;
use crate::glass_trial::{materials_for, TrialValues};

fn m(scale: f32) -> Materials {
    materials_for(&TrialValues::default(), scale, [16.0 / 255.0; 3])
}

fn surf(surf: Surface, x: f32, y: f32, w: f32, h: f32) -> DSurface {
    DSurface { surf, rect: [x, y, w, h], radius: 13.0, hover: 0.0, backing: None, hole: None, light: None }
}

/// Fails if a surface gets the other material (the menus' frost x2 and dim 7, or their 15 % darkened glass,
/// on Compare, or the pills' on a menu), the pills' thin rim on a menu, or loses its hover amount.
#[test]
fn each_surface_wears_its_own_material() {
    let mats = m(1.5);
    assert_eq!(mats.menu.frost, glass::Frost::TwoWay);
    assert_eq!(mats.menu.twoway_sigma, glass::MENU_FROST_SIGMA);
    assert_eq!(mats.menu.ceiling, glass::ceiling_for(glass::MENU_RATIO));
    assert_eq!(mats.pills.frost, glass::Frost::Half);
    assert_eq!(mats.pills.ceiling, glass::E_BRIGHT_3);
    // 13 November: the darkened glass, 15 % of the light on the menus' material, 40 % on the pills'.
    assert_eq!((mats.menu.tint, mats.menu.transmission), (glass::Tint::Glass, glass::MENU_TRANSMISSION));
    assert_eq!((mats.pills.tint, mats.pills.transmission), (glass::Tint::Glass, glass::PANEL_TRANSMISSION));
    // And the adaptive darkened glass (the trial's start): 7 to 1 on the menus' material, 3 to 1 on the pills'.
    assert_eq!((mats.menu.contrast, mats.pills.contrast), (7.0, 3.0));
    assert!(mats.pill_rim.depth > 0.0, "the pills' glass is THIN 6");
    let mut exif = surf(Surface::FloatExif(2), 40.0, 60.0, 308.0, 400.0);
    exif.hover = 0.6;
    let s = [exif, surf(Surface::PhotoMenu, 500.0, 80.0, 224.0, 600.0), surf(Surface::CompareBar, 700.0, 8.0, 400.0, 34.0)];
    let t = plan(&s, 1.5, &mats, (4096, 4096)).expect("fits");
    assert_eq!(t.iter().map(|t| t.surf).collect::<Vec<_>>(), s.iter().map(|s| s.surf).collect::<Vec<_>>());
    assert_eq!(t[0].params.frost, glass::Frost::TwoWay);
    assert_eq!(t[0].params.hover[0], 0.6);
    assert_eq!(t[0].params.rims[0], glass::ShapeRim::default(), "the floating panels keep the panels' 11 px rim");
    assert_eq!(t[1].params.ceiling, glass::ceiling_for(7.0));
    assert_eq!((t[0].params.transmission, t[1].params.transmission), (0.15, 0.15), "the floating panel and the menu: GLASS 15");
    // 16 November 2026 (AB6 reverted; a small panel): the Compare bar wears the corner pills' glass, with its thin rim.
    assert_eq!(t[2].params.transmission, glass::PANEL_TRANSMISSION, "the Compare bar: the pills' 40 %");
    assert_eq!((t[0].params.contrast, t[1].params.contrast, t[2].params.contrast), (7.0, 7.0, 3.0), "adaptive: the menus' 7 to 1, the Compare bar the pills' 3 to 1");
    assert_eq!(t[2].params.frost, mats.pills.frost);
    assert_eq!(t[2].params.rims[0], mats.pill_rim, "the Compare bar keeps the thin rim (AB1)");
    assert_eq!(t[2].params.ceiling, mats.pills.ceiling);
    // The toast: the menus' material with the thin rim (the owner, 12 November 19:33).
    let toast = plan(&[surf(Surface::Toast, 900.0, 60.0, 360.0, 70.0)], 1.5, &mats, (4096, 4096)).expect("fits").remove(0);
    assert_eq!(toast.params.frost, glass::Frost::TwoWay);
    assert_eq!(toast.params.ceiling, glass::ceiling_for(7.0));
    assert_eq!(toast.params.transmission, glass::MENU_TRANSMISSION);
    assert_eq!(toast.params.contrast, 7.0, "the toast: the menus' 7 to 1");
    assert_eq!(toast.params.rims[0], mats.pill_rim);
    // Device px, from the window's logical rectangles.
    assert_eq!(t[0].shape, GlassShape { x: 60.0, y: 90.0, w: 462.0, h: 600.0, radius: 19.5 });
    // Lane G: in A/B Compare the opened panel (Standard) and the "i" stub wear the panels' own glass (the
    // rows' glass with the 11 px rim), the right pill the pills' thin glass; the Full view the panels' own glass too
    // (below).
    let s = [
        surf(Surface::InfoStub, 1200.0, 700.0, 40.0, 40.0),
        surf(Surface::Info, 900.0, 400.0, 323.0, 300.0),
        surf(Surface::RightPill, 700.0, 706.0, 228.0, 34.0),
        surf(Surface::InfoFull, 100.0, 100.0, 323.0, 600.0),
    ];
    let t = plan(&s, 1.5, &mats, (4096, 4096)).expect("fits");
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for k in 0..2 {
        assert_eq!((t[k].params.frost, t[k].params.ceiling), (mats.pills.frost, mats.pills.ceiling), "{:?}: the panels' glass", t[k].surf);
        assert_eq!(t[k].params.transmission, glass::PANEL_TRANSMISSION, "{:?}: GLASS 40", t[k].surf);
        assert_eq!(t[k].params.rims[0], glass::ShapeRim::default(), "{:?}: the panels' own 11 px rim", t[k].surf);
    }
    assert_eq!(t[2].params.rims[0], mats.pill_rim, "the right pill's THIN 6");
    // 16 November 2026: the Full view is a medium panel (`Kind`): the normal info panel's glass (its look under the
    // pointer is the hover amount `d_scene` holds at 1), on every platform.
    assert_eq!((t[3].params.frost, t[3].params.ceiling, t[3].params.hover_look), (mats.pills.frost, mats.pills.ceiling, mats.pills.hover_look), "the Full view: the info panel's glass");
    assert_eq!((t[3].params.transmission, t[3].params.contrast), (glass::PANEL_TRANSMISSION, mats.pills.contrast), "the Full view: the pills' rule (3 : 1)");
    assert_eq!(t[3].params.rims[0], glass::ShapeRim::default());
}

/// Fails if a state with more surfaces than one draw holds stops anything but this frame, or a canvas
/// too small is not answered by growing it.
#[test]
fn too_many_surfaces_fall_back_for_the_frame_and_a_small_canvas_grows() {
    let mats = m(1.5);
    // Up to 32 surfaces at once keep the new glass (the owner, 3 December 2026: "do not give up when there's >16 glass
    // components, increase it to a impossible number like 32"): 17 and 32 are planned, every one a tile; the 33rd is
    // the frame's fallback.
    let many = |n: usize| -> Vec<DSurface> { (0..n).map(|i| surf(Surface::FloatExif(i as u8), 10.0 * i as f32, 0.0, 50.0, 30.0)).collect() };
    for n in [17, 32] {
        let t = plan(&many(n), 1.5, &mats, (100_000, 100_000)).unwrap_or_else(|e| panic!("{n} surfaces: {e:?}"));
        assert_eq!(t.len(), n, "{n} surfaces, {n} tiles");
    }
    assert_eq!(plan(&many(33), 1.5, &mats, (100_000, 100_000)).unwrap_err(), PlanError::TooMany(33));
    let two = [surf(Surface::FloatExif(0), 0.0, 0.0, 308.0, 900.0), surf(Surface::FloatExif(1), 400.0, 0.0, 308.0, 900.0)];
    match plan(&two, 1.5, &mats, (600, 600)) {
        Err(PlanError::Grow((w, h))) => assert!(w >= 462 && h >= 1350, "{w}x{h}"),
        other => panic!("{other:?}"),
    }
    assert!(plan(&[], 1.5, &mats, (1, 1)).expect("nothing to do").is_empty());
}

/// Fails if the renderer's placement stops being the authority on where a surface's glass lies (whole
/// device pixels of difference move the shape), or a glass drawn at another size is accepted.
#[test]
fn the_shape_follows_where_slint_drew_the_tile() {
    let t = plan(&[surf(Surface::SortMenu, 100.0, 50.0, 190.0, 300.0)], 1.5, &m(1.5), (4096, 4096)).expect("fits").remove(0);
    let at = [t.org[0] as f32, t.org[1] as f32, t.canvas[2] as f32, t.canvas[3] as f32];
    assert_eq!(shape_in_frame(&t, at), Some(t.shape));
    let moved = shape_in_frame(&t, [at[0] + 3.0, at[1] - 2.0, at[2], at[3]]).expect("same size");
    assert_eq!((moved.x, moved.y), (t.shape.x + 3.0, t.shape.y - 2.0));
    assert!(shape_in_frame(&t, [at[0], at[1], at[2] + 5.0, at[3]]).is_none());
}

/// No two tiles of a plan share a canvas pixel, and each lies inside the canvas.
fn assert_apart(t: &[Tile], canvas: (u32, u32), at: &str) {
    for (i, a) in t.iter().enumerate() {
        assert!(a.canvas[0] + a.canvas[2] <= canvas.0 && a.canvas[1] + a.canvas[3] <= canvas.1, "{at}: {:?} outside {canvas:?}", a.surf);
        for b in &t[i + 1..] {
            let apart = a.canvas[0] + a.canvas[2] <= b.canvas[0]
                || b.canvas[0] + b.canvas[2] <= a.canvas[0]
                || a.canvas[1] + a.canvas[3] <= b.canvas[1]
                || b.canvas[1] + b.canvas[3] <= a.canvas[1];
            assert!(apart, "{at}: {:?} and {:?} overlap", a.surf, b.surf);
        }
    }
}

/// Fails if the canvas the glass turns on with cannot hold the usual worst state IN ITS PAINT ORDER (A/B
/// Compare's three pieces, the right pill extended with a long name, the Review panel or Settings in its
/// place, the notifications panel, a floating EXIF panel, a menu), at the worst sizes and with the tall
/// ones shorter than the window, or the frost targets cannot hold the tallest tile (either would grow a
/// target on first use). REVIEW-G4 finding 1: FALSIFIER: plan with `plan` (no places kept, rows tallest
/// first) instead of `plan_in`, and the frame with a shorter floating panel needs a taller canvas at 150 %.
#[test]
fn the_canvas_made_at_turn_on_holds_the_usual_worst_state() {
    for scale in [1.0f32, 1.25, 1.5, 2.0, 2.25] {
        let mats = m(scale);
        let rows = glass::twoway_radius(mats.menu.twoway_sigma_device());
        for win in [(1920.0 / scale * 1.5, 1080.0 / scale * 1.5), (3840.0 / scale, 2160.0 / scale), (2560.0 / scale, 1440.0 / scale)] {
            let (canvas, atlas) = sizes_for(win, scale, rows);
            let keep = reserve(win, scale, rows);
            // (menu height, floating panel height, the big panel, notifications height): the worst, and
            // shorter ones that change which tile is tallest.
            let big = |settings: bool| if settings { (Surface::Settings, 360.0) } else { (Surface::Review, 500.0) };
            // Lane H: beside it, its jump list (the Review list's card, grown by the zoom past the window's
            // usable height; or Settings' section list).
            let side = |settings: bool, h: f32| if settings { (Surface::Sections, 148.0, 312.0f32.min(h)) } else { (Surface::Jump, 116.0, h) };
            for (menu_h, fx_h, settings, ev_h) in [
                (win.1 - 6.0, win.1 - 60.0, false, 440.0f32.min(win.1 - 6.0)),
                (win.1 * 0.7, 300.0, false, 440.0f32.min(win.1 - 6.0)),
                (520.0f32.min(win.1 - 6.0), win.1 - 60.0, true, 200.0),
                (180.0, 250.0, false, 440.0f32.min(win.1 - 6.0)),
            ] {
                let (big_s, big_w) = big(settings);
                let (side_s, side_w, side_h) = side(settings, win.1 - 20.0);
                let s = [
                    surf(Surface::CompareA, 380.5, 8.0, 240.0, 34.0),
                    surf(Surface::CompareB, 1220.0, 8.0, 240.0, 34.0),
                    surf(Surface::CompareBar, 600.0, 8.5, 640.0, 34.0),
                    surf(Surface::RightPill, 900.3, win.1 - 52.0, 760.0, 34.0),
                    surf(big_s, 3.0, 47.0, big_w, win.1 - 50.0),
                    surf(side_s, big_w + 11.3, 10.0, side_w, side_h),
                    surf(Surface::Events, win.0 - 363.0, 47.0, 360.0, ev_h),
                    surf(Surface::FloatExif(0), 120.7, 30.0, 308.0, fx_h),
                    surf(Surface::PhotoMenu, 300.0, 3.3, 420.0, menu_h),
                ];
                let at = format!("{scale} {win:?} {menu_h} {fx_h} {settings}");
                let t = plan_in(&s, scale, &mats, canvas, &keep).unwrap_or_else(|e| panic!("{at}: {e:?}"));
                assert_apart(&t, canvas, &at);
                // Every tile fits the frost targets: the widest (the right pill) and the tallest (the menu).
                for tile in &t {
                    assert!(tile.canvas[2] <= atlas.0 && tile.canvas[3] <= atlas.1, "{at}: {:?} vs {atlas:?}", tile.canvas);
                }
            }
            // The Language list opens over Settings: the two, with the toast fading out, fit too.
            let s = [
                surf(Surface::Settings, 3.0, 47.0, 360.0, win.1 - 50.0),
                surf(Surface::Toast, win.0 - 380.0, 60.0, 360.0, 70.0),
                surf(Surface::LanguageList, 200.0, 300.0, 220.0, (win.1 - 320.0).max(100.0)),
            ];
            let t = plan_in(&s, scale, &mats, canvas, &keep).unwrap_or_else(|e| panic!("{scale} {win:?} Settings: {e:?}"));
            assert_apart(&t, canvas, "Settings");
            // Lane H: the speed popup in the big panel's place, with the notifications panel, the toast and
            // a title bar menu (the Sort menu).
            let s = [
                surf(Surface::Speed, 44.0, 47.0, 440.0, 300.0f32.min(win.1 - 50.0)),
                surf(Surface::Toast, win.0 - 380.0, 60.0, 360.0, 70.0),
                surf(Surface::Events, win.0 - 363.0, 47.0, 360.0, 440.0f32.min(win.1 - 6.0)),
                surf(Surface::SortMenu, 120.0, 47.0, 160.0, 60.0),
            ];
            let t = plan_in(&s, scale, &mats, canvas, &keep).unwrap_or_else(|e| panic!("{scale} {win:?} speed: {e:?}"));
            assert_apart(&t, canvas, "speed");
        }
    }
}

/// REVIEW-G4 finding 1: THE CANVAS AT TURN-ON on a 4K screen (the window as large as the screen), pinned.
/// G4 packed its list in the written order, 2048 px wide: 2048 x 5312 at 150 % (43.5 MB at 8 bits a
/// channel) and 1984 x 4992 at 200 % (39.6 MB); before G4 (no big panels) it was 1920 x 2496 (19.2 MB)
/// and 1984 x 2752 (21.8 MB). Packed tallest first into the smallest room that holds each tile, at the
/// width that gives the smallest canvas: at 150 % the three window-tall shapes share one 2048 px row
/// (2048 x 3008, 24.6 MB); at 200 % they share a 3584 px row and the canvas is one window tall (3584 x
/// 2432, 34.9 MB). The frost targets are unchanged (1216 x 2240 and 1664 x 2304). Lane H adds the place
/// kept beside the big panel for its jump list (160 px, as tall as the window): one row of four window-tall
/// shapes, 2368 x 3008 at 150 % (28.5 MB; smallest area alone took two columns, 1280 x 5440 and 27.9 MB, until
/// REVIEW-H finding 1 preferred a canvas about one window tall) and 3968 x 2432 at 200 % (38.6 MB).
/// FALSIFIER: size the canvas with `glass::canvas_size_for` over the list in its written order at 2048 (G4's
/// code), pack at 2048 only, drop the jump list's place, or rank by area alone, and this fails.
#[test]
fn the_canvas_at_turn_on_is_as_small_as_its_packing_allows() {
    for (scale, want, frost) in [(1.5f32, (2368u32, 3008u32), (1216u32, 2240u32)), (2.0, (3968, 2432), (1664, 2304))] {
        let mats = m(scale);
        let rows = glass::twoway_radius(mats.menu.twoway_sigma_device());
        let (canvas, atlas) = sizes_for((3840.0 / scale, 2160.0 / scale), scale, rows);
        assert_eq!((canvas, atlas), (want, frost), "at {scale}");
    }
}

/// REVIEW-H finding 1: THE TURN-ON CANVAS IS ABOUT ONE WINDOW TALL. At every window size in the review's table
/// (1080p at 100 % and 125 %, 1440p at 100 %, 2560 x 1600 at 150 %, 4K at 100 %, 150 %, 175 % and 200 %, 4K
/// maximised over a taskbar at 150 %, 5K and 6K at 200 %) the canvas made at turn-on is no taller than
/// `FLAT_WINDOWS` (1.5) windows, unless a taller one saved at least `TALL_SAVING` (10 %) of it, which none of these
/// does; so it stays far under an 8192 texture limit (the 6K window at 200 %, the review's first case over it,
/// included). Prints each size and its MB at 8 bits a channel.
///
/// FALSIFIER: rank by the smallest area alone again (the `flat` candidate never preferred), and this fails.
#[test]
fn the_canvas_at_turn_on_is_about_one_window_tall() {
    for (dw, dh, scale) in [
        (1920.0f32, 1080.0f32, 1.0f32),
        (1920.0, 1080.0, 1.25),
        (2560.0, 1440.0, 1.0),
        (2560.0, 1600.0, 1.5),
        (3840.0, 2160.0, 1.0),
        (3840.0, 2160.0, 1.5),
        (3840.0, 2088.0, 1.5),
        (3840.0, 2160.0, 1.75),
        (3840.0, 2160.0, 2.0),
        (5120.0, 2880.0, 2.0),
        (6016.0, 3384.0, 2.0),
    ] {
        let rows = glass::twoway_radius(m(scale).menu.twoway_sigma_device());
        let (canvas, _) = sizes_for((dw / scale, dh / scale), scale, rows);
        eprintln!("{dw} x {dh} at {:.0} %: {} x {} ({:.1} MB)", scale * 100.0, canvas.0, canvas.1, canvas.0 as f64 * canvas.1 as f64 * 4.0 / 1e6);
        assert!(canvas.1 as f32 <= dh * FLAT_WINDOWS, "{dw} x {dh} at {scale}: {canvas:?} is taller than {FLAT_WINDOWS} windows");
        assert!(canvas.0.max(canvas.1) <= 8192, "{dw} x {dh} at {scale}: {canvas:?} passes an 8192 limit");
    }
}

/// REVIEW-5A finding 5, the main session's decision: a structural failure (the glass inside a Slint
/// layer) holds for the session; a transient one holds for about a second and is re-armed, at most three
/// times per surface, then holds for the session; other surfaces are untouched. FALSIFIER: make every
/// failure sticky, or never count the re-arms, and this fails.
#[test]
fn only_a_structural_failure_is_sticky_and_a_transient_one_is_rearmed_three_times() {
    let t0 = std::time::Instant::now();
    let mut f = Fallbacks::default();
    let line = f.fail(Surface::PhotoMenu, "inside a layer", true, t0);
    assert!(line.contains("for this session"), "{line}");
    assert!(f.blocked(Surface::PhotoMenu, t0 + HOLD * 100));
    assert!(f.rearm(t0 + HOLD * 100).is_empty(), "a structural failure is never re-armed");
    let s = Surface::FloatExif(1);
    let mut now = t0;
    for k in 1..=MAX_REARMS {
        let line = f.fail(s, "a size mismatch", false, now);
        assert!(line.contains(&format!("re-arm {k} of {MAX_REARMS}")), "{line}");
        assert!(f.blocked(s, now) && f.blocked(s, now + HOLD / 2), "held at failure {k}");
        assert!(f.rearm(now + HOLD / 2).is_empty(), "not before the hold ends");
        now += HOLD;
        assert_eq!(f.rearm(now).len(), 1, "re-armed after the hold ({k})");
        assert!(!f.blocked(s, now), "its glass is back ({k})");
    }
    let line = f.fail(s, "a size mismatch", false, now);
    assert!(line.contains("for this session"), "the fourth failure holds: {line}");
    assert!(f.blocked(s, now + HOLD * 100));
    assert!(!f.blocked(Surface::SortMenu, now), "another surface is untouched");
}

/// Lane H, H5: THE FIRST HOVER PREVIEW GROWS WHAT IT NEEDS ONCE, IN ITS OWN FRAME. The preview (at 4K, the
/// largest real-backdrop surface: `support::hover_box` for a 3:2 and a 2:3 photo) is NOT in the turn-on canvas
/// (`worst_state`), so the frame that first shows it, with the Review panel and everything that can be up with it
/// (the toast, four floating EXIF panels, the opened panel's Full view; the notifications panel and the menus
/// take the preview down), does not fit
/// the turn-on canvas; the grow path `glass_trial::frame_backdrop` takes (`grown_canvas`, then `plan_in` again
/// on the grown canvas, before the frame's slots are set) fits it in that same frame, so no frame falls back; a
/// later frame without the preview still uses the kept places; and the frost targets and the frame copy grow
/// inside that frame's encode (`a_ring_round_a_hole_is_the_whole_tiles_ring` on the GPU) to its tile and read.
/// Prints the sizes before and after (device px and MB: the canvas RGBA8, the two frost targets RGBA16F, the
/// copy RGBA8). The preview's hole goes through the plan in device px.
///
/// FALSIFIER: put the preview into the turn-on reserve (`worst_state`), or grow the canvas to the usual one
/// only (`grown_canvas` ignoring `needed`), and this fails.
#[test]
fn the_first_hover_preview_grows_the_canvas_once_in_its_frame() {
    for scale in [1.5f32, 2.0] {
        let mats = m(scale);
        let rows = glass::twoway_radius(mats.menu.twoway_sigma_device());
        let win = (3840.0 / scale, 2160.0 / scale);
        let (canvas, atlas) = sizes_for(win, scale, rows);
        let keep = reserve(win, scale, rows);
        let mb = |w: u32, h: u32, bytes: u32| (w as f64) * (h as f64) * bytes as f64 / 1e6;
        let (mut cur, mut growths) = (canvas, 0);
        for aspect in [1.5f32, 2.0 / 3.0, 1.0, 2.0] {
            let (bw, bh) = crate::support::hover_box(win.0, win.1, aspect);
            let mut prev = surf(Surface::Preview, 511.0, 52.0, bw, bh);
            prev.hover = 1.0;
            prev.radius = crate::support::HOVER_RIM; // its corner is its rim (13 November 2026)
            prev.hole = Some([517.0, 58.0, bw - 12.0, bh - 12.0]);
            let s = [
                surf(Surface::Review, 3.0, 47.0, 500.0, win.1 - 50.0),
                surf(Surface::Toast, win.0 - 380.0, 60.0, 360.0, 70.0),
                surf(Surface::InfoFull, 600.0, 100.0, 323.0, win.1 - 300.0),
                surf(Surface::FloatExif(0), 120.7, 30.0, 308.0, win.1 - 60.0),
                surf(Surface::FloatExif(1), 900.0, 30.0, 308.0, 400.0),
                surf(Surface::FloatExif(2), 1300.0, 30.0, 308.0, 400.0),
                surf(Surface::FloatExif(3), 1700.0, 30.0, 308.0, 400.0),
                prev,
            ];
            let needed = match plan_in(&s, scale, &mats, canvas, &keep) {
                Err(PlanError::Grow(n)) => n,
                other => panic!("{scale} {aspect}: the turn-on canvas must not hold the preview: {other:?}"),
            };
            let grown = grown_canvas(needed, canvas);
            // In a session the canvas only grows (`Backdrop::grow`): the next preview of another shape on the
            // canvas the first one grew.
            match plan_in(&s, scale, &mats, cur, &keep) {
                Ok(_) => {}
                Err(PlanError::Grow(n)) => {
                    let g = grown_canvas(n, canvas);
                    cur = (cur.0.max(g.0), cur.1.max(g.1));
                    growths += 1;
                    plan_in(&s, scale, &mats, cur, &keep).unwrap_or_else(|e| panic!("{scale} {aspect}: after growing in a session: {e:?}"));
                }
                Err(e) => panic!("{scale} {aspect}: {e:?}"),
            }
            let t = plan_in(&s, scale, &mats, grown, &keep).unwrap_or_else(|e| panic!("{scale} {aspect}: the same frame after growing: {e:?}"));
            assert_apart(&t, grown, "with the preview");
            let p = t.iter().find(|t| t.surf == Surface::Preview).expect("the preview's tile");
            let hole = p.hole.expect("its hole, in device px");
            assert_eq!((hole.x, hole.y, hole.w, hole.h), (517.0 * scale, 58.0 * scale, (bw - 12.0) * scale, (bh - 12.0) * scale));
            // Without the preview, a later frame still plans into the kept places on the grown canvas.
            let rest: Vec<DSurface> = s.iter().copied().filter(|d| d.surf != Surface::Preview).collect();
            plan_in(&rest, scale, &mats, grown, &keep).expect("the kept places still hold the rest");
            // The frost targets and the copy grow (inside that frame's encode) to the preview's tile and read.
            let a2 = (atlas.0.max(p.canvas[2]), atlas.1.max(p.canvas[3]));
            let read = glass::backdrop_read(&p.shape, &p.params, (3840, 2160)).expect("on screen");
            let c2 = (atlas.0.max(read.w), atlas.1.max(read.h));
            eprintln!(
                "4K at {:.0} %, preview {bw:.0} x {bh:.0} (tile {} x {}): canvas {} x {} ({:.1} MB) -> {} x {} ({:.1} MB); frost targets {} x {} ({:.1} MB) -> {} x {} ({:.1} MB); frame copy {} x {} ({:.1} MB) -> {} x {} ({:.1} MB)",
                scale * 100.0,
                p.canvas[2],
                p.canvas[3],
                canvas.0,
                canvas.1,
                mb(canvas.0, canvas.1, 4),
                grown.0,
                grown.1,
                mb(grown.0, grown.1, 4),
                atlas.0,
                atlas.1,
                2.0 * mb(atlas.0, atlas.1, 8),
                a2.0,
                a2.1,
                2.0 * mb(a2.0, a2.1, 8),
                atlas.0,
                atlas.1,
                mb(atlas.0, atlas.1, 4),
                c2.0,
                c2.1,
                mb(c2.0, c2.1, 4),
            );
        }
        eprintln!("4K at {:.0} %: a session showing a 3:2, a 2:3, a square and a 2:1 preview in turn grows the canvas {growths} time(s), to {} x {}", scale * 100.0, cur.0, cur.1);
        assert!(growths >= 1, "the first preview grows the canvas");
    }
}

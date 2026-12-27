//! LGLASS3 (26 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-LGLASS3-the-menus-glass-at-5px-and-5-to-1.md`): THE MENUS' FROSTED
//! GLASS, the third step of Settings, DEVELOPER, "Menus' glass" and its default. The owner, of the options shown: "frost
//! 5 px at 5 : 1"; "also remember this applies to all dropdown or context menus, like the sorting list, but not non-menu
//! items as this is only tuned for menus; it should be default on"; "the font list and jump lists should use the menu
//! glass too".
//!
//! A child of `library_glass_tests.rs`, beside `lglass2_tests` (whose GPU helpers it uses). Rig rows (Slint's testing
//! backend, no window, no GPU), table rows and GPU rows (skipped with a line when there is no adapter). Each row names
//! the edit that makes it fail.

use slint::wgpu_29::wgpu;

use super::lglass2_tests::{backdrop, busy, device, draw, open_menu, read, H, MENUS, MENU_AT, SCALE, W};
use crate::glass_backdrop::{self, Backdrop, DSurface, Material, MenuGlass, Surface};
use crate::glass_registry;
use crate::glass_trial::{self, TrialValues};
use crate::test_rig::{boot, find, flush, frame, hover, rect};
use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::{self, PanelGlass};

/// The lists that wear the menus' frosted glass at its step: the export sheet's font list, Settings' section list, the
/// Review panel's jump list and the Library scroll bar's jump list.
const LISTS: [Surface; 4] = [Surface::FontPicker, Surface::Sections, Surface::Jump, Surface::RollJump];

/// The menus' frosted glass's parameters as this file reads the brief, written out here (not through the code under
/// test): the big panels' parameters (the pills' with no frost of their own and nothing under the pointer) with white
/// text at 5 : 1 in the darkening's three forms.
fn menu_frost_by_hand(pills: GlassParams) -> GlassParams {
    GlassParams {
        frost: glass::Frost::None,
        hover_look: glass::HoverLook::None,
        contrast: 5.0,
        ceiling: glass::ceiling_for(5.0),
        transmission: 0.226,
        ..pills
    }
}

/// AT THE DEFAULT STEP EVERY MENU, THE FONT LIST AND THE JUMP LISTS TAKE THE MENUS' FROSTED GLASS, AND NOTHING ELSE: on
/// every platform the seven menus and the four lists are `Material::MenuFrost` at step 2; at 0
/// and 1 the four lists keep their big panels' glass; every other surface keeps its own material at every step (the
/// hover preview, the speed popup, the notifications panel, Settings, the dialogs, the tooltips, the toast, the floating
/// EXIF panels among them). The material is the big panels' way with the frost made first at 5 px (Settings' 12) and white
/// text at 5 : 1 in all three forms of the darkening, every other value the big panels'. A fresh window is on step 2,
/// and each menu, opened there, is in the scene of the frame it opens and is planned in it.
///
/// FALSIFIERS (each seen red): `Surface::Jump` left out of `Surface::wears_menu_glass`; `#[default]` on
/// `MenuGlass::Today` (and `menu-glass-way: 0` in main_window.slint).
#[test]
fn at_the_default_step_every_menu_and_the_four_lists_take_the_menus_frosted_glass_and_nothing_else() {
    for s in MENUS {
        assert_eq!(s.material_with(MenuGlass::MenuFrost), Material::MenuFrost, "{s:?}: the menus' frosted glass");
    }
    for s in LISTS {
        assert!(s.wears_menu_glass() && !s.is_menu(), "{s:?}: a list that wears the menus' glass, not a menu");
        let own = s.material();
        assert_eq!(own, Material::BigPanel, "{s:?}: its own glass, the big panels'");
        assert_eq!(s.material_with(MenuGlass::MenuFrost), Material::MenuFrost, "{s:?} at 2");
        for way in [MenuGlass::Today, MenuGlass::BigPanels] {
            assert_eq!(s.material_with(way), own, "{s:?}, {way:?}: its own glass, as at bfe1ed4c");
        }
    }
    let others = glass_registry::TABLE.iter().flat_map(|r| r.surface.surfaces()).chain([Surface::ShapeRow]).filter(|s| !MENUS.contains(s) && !LISTS.contains(s));
    for s in others {
        assert!(!s.wears_menu_glass(), "{s:?}");
        assert_eq!(s.material_with(MenuGlass::MenuFrost), s.material(), "{s:?}: its own material at 2");
    }
    assert_eq!(MenuGlass::default(), MenuGlass::MenuFrost, "the default step");
    assert_eq!((Material::BigPanel.frost_first(), Material::MenuFrost.frost_first(), Material::Menu.frost_first()), (Some(12.0), Some(5.0), None), "the frost made first");
    let m = glass_trial::materials_for(&TrialValues::default(), 1.0, glass::GLASS_TINT);
    assert!(m.pills.contrast > 0.0, "premise: the trial's start rows give the adaptive darkened glass");
    assert_eq!(format!("{:?}", m.of(Material::MenuFrost)), format!("{:?}", menu_frost_by_hand(m.pills)), "5 : 1, every other value the big panels'");
    // A fresh window: step 2; each menu in the scene of the frame it opens, planned in the menus' frosted glass.
    for s in MENUS {
        let app = boot(1400.0, 900.0);
        assert_eq!(app.get_menu_glass_way(), 2, "a fresh window: the default step");
        app.set_empty_state(false);
        app.set_glass_on(true);
        open_menu(&app, s);
        frame(&app);
        let d = glass_trial::d_scene(&app);
        let menu = *d.iter().find(|x| x.surf == s).unwrap_or_else(|| panic!("{s:?}: in the scene of the frame it opens ({d:?})"));
        let m = glass_trial::materials_for(&TrialValues::default(), 1.0, glass::GLASS_TINT).with_menus(MenuGlass::of(&app));
        let t = &glass_backdrop::plan(&[menu], 1.0, &m, (4096, 4096)).expect("planned")[0];
        assert_eq!(t.material, Material::MenuFrost, "{s:?}: planned in the menus' frosted glass");
        assert_eq!(t.params.hover[0], 0.0, "{s:?}: nothing under the pointer");
    }
}

/// THE SWITCH "MENUS' GLASS", THREE STEPS: a settings file without the field and a new install read the default, 2; the
/// three values load and save; a value out of range reads 2; in the open Settings sheet (the new glass and the fold
/// "Customize new glass UI" open, where the card stands) the card's `Seg` says the three steps, each once, left to right
/// ("Today", "Big panels' glass", "5 px, 5 : 1"), on Windows and on the Mac (`is-mac`) alike.
///
/// FALSIFIERS (each seen red): `menu_glass_way: 0` in `impl Default for Settings`; `else { 0 }` in
/// `apply_library_settings`; the card's `if !root.is-mac` (main_window.slint, before 7 December 2026: "the Mac: one card"
/// fails with 0).
#[test]
fn the_menus_glass_row_has_three_steps_defaults_to_the_third_and_shows_on_every_platform() {
    let old: crate::support::Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.menu_glass_way, 2, "a file without the field: the default");
    assert_eq!(crate::support::Settings::default().menu_glass_way, 2, "a new install: the default");
    for v in 0..3 {
        let saved = serde_json::to_string(&crate::support::Settings { menu_glass_way: v, ..old.clone() }).unwrap();
        let back: crate::support::Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.menu_glass_way, v);
        let app = boot(1200.0, 800.0);
        crate::apply_library_settings(&app, &back);
        assert_eq!(app.get_menu_glass_way(), v, "value {v} loads");
        assert_eq!(MenuGlass::of(&app), [MenuGlass::Today, MenuGlass::BigPanels, MenuGlass::MenuFrost][v as usize], "value {v}");
    }
    for bad in [7, -1] {
        let app = boot(1200.0, 800.0);
        crate::apply_library_settings(&app, &crate::support::Settings { menu_glass_way: bad, ..old.clone() });
        assert_eq!(app.get_menu_glass_way(), 2, "{bad} is out of range: the default");
    }
    for mac in [false, true] {
        let app = boot(1200.0, 9000.0);
        app.set_is_mac(mac);
        app.set_welcome_open(false);
        app.set_glass_on(true);
        app.set_settings_open(true);
        app.set_dev_glass_open(true);
        flush();
        hover(&app, 800.0, 400.0);
        let seg = find(&app, "MainWindow::menuglassseg");
        let tag = if mac { "the Mac" } else { "Windows" };
        assert_eq!(seg.len(), 1, "{tag}: one card");
        let seg = rect(&seg[0]);
        let inside = |r: crate::test_rig::R| r.2 > 0.0 && r.0 >= seg.0 - 0.5 && r.0 + r.2 <= seg.0 + seg.2 + 0.5 && r.1 >= seg.1 - 0.5 && r.1 + r.3 <= seg.1 + seg.3 + 0.5;
        let xs: Vec<f32> = ["Today", "Big panels' glass", "5 px, 5 : 1"]
            .into_iter()
            .map(|word| {
                let at: Vec<crate::test_rig::R> = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, word).map(|e| rect(&e)).filter(|r| inside(*r)).collect();
                assert_eq!(at.len(), 1, "the card's `Seg` ({seg:?}) says `{word}` once: {at:?}");
                at[0].0
            })
            .collect();
        assert!(xs.windows(2).all(|p| p[0] < p[1]), "the three steps in that order, left to right: {xs:?}");
    }
}

fn target(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass3-frame"),
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    queue.write_texture(t.as_image_copy(), &busy(), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W * 4), rows_per_image: Some(H) }, wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 });
    t
}

/// The glass at the menu's place drawn WITHOUT the window's backdrop, planner or hook: `falcon_gpu`'s panel glass driven
/// directly, as Settings' path draws (the frame's read rectangle, the frost made first, the glass from it), with the frost
/// `frost` and the parameters `p`, into a canvas the size of `b`'s at the tile's place `at`; the tile read back.
fn by_hand(device: &wgpu::Device, queue: &wgpu::Queue, frame: &wgpu::Texture, canvas: (u32, u32), tile: [u32; 4], frost: f32, p: &GlassParams) -> Vec<u8> {
    let shape = GlassShape { x: MENU_AT[0] * SCALE, y: MENU_AT[1] * SCALE, w: MENU_AT[2] * SCALE, h: MENU_AT[3] * SCALE, radius: 12.0 * SCALE };
    let mut gr = GlassRenderer::with_kit(GlassKit::new(device), canvas.0, canvas.1).expect("renderer");
    gr.prepare(p);
    gr.prepare_backdrop(frame.format());
    let mut pg = PanelGlass::new(device);
    pg.prepare(gr.canvas_texture().format());
    let mut enc = device.create_command_encoder(&Default::default());
    let rr = PanelGlass::read_rect(&shape, SCALE, frost, glass::bend_reach(p), None, (W, H)).expect("read").expect("inside");
    let f = pg.frost(queue, &mut enc, frame, rr, &shape, SCALE, frost, glass::bend_reach(p)).expect("frost");
    let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
    gr.encode_backdrop_given(queue, &mut enc, &v, t0, sz, valid, &shape, [tile[0], tile[1]], p, None).expect("glass");
    queue.submit([enc.finish()]);
    read(device, queue, gr.canvas_texture(), tile)
}

/// THE PHOTO MENU AT 2 IS THE GLASS FROM A 5 PX FROST AT 5 : 1, FROM ITS FIRST FRAME, AND NEVER SHOWS A FROST OF ANOTHER
/// RADIUS (skipped with a line without an adapter): through the real backdrop and hook (keeping on, as in the
/// app) over a busy picture, the menu's tile in its first frame at 2 is, byte for byte, the tile `falcon_gpu`'s panel
/// glass draws when driven by hand (not through the planner or the hook) with a 5 px frost and the parameters written
/// out here; and it differs from the tile at 1 (a 12 px frost at 3 : 1) and at 0 (the menus' glass). The next frame,
/// nothing beneath changed, is the same bytes (kept). On one backdrop, the menu's place unchanged, switching 1 → 2 → 1 →
/// 2 draws, each time, exactly the step's own first frame: a kept glass of the other radius is never shown. Settings at
/// 2 is still the hand-driven 12 px, 3 : 1 glass. The three lists at 2 draw the menu's glass (Settings' section list
/// here). It prints the first frame's cost at each step.
///
/// FALSIFIERS (each seen red): the hook's frost made first at `panel_glass::PANEL_FROST` whatever the material
/// (`frost_first.unwrap_or(..)` read as the constant) ("the 5 px frost at 5 : 1 in its first frame"); BOTH of the kept
/// glass's two guards taken away, `PanelGlass::finish` with `let force = !kept.has;` (the key ignored) and
/// `PanelGlass::read_rect` reading the reach of `PANEL_FROST.max(frost)` (so the copy the graphics card compares keeps its
/// size across radii): "switch 1, to 2: the step's own first frame". (Either guard alone keeps the row green: each forces
/// the whole glass to be drawn again when the radius changes.)
#[test]
fn the_photo_menu_at_2_is_the_glass_from_a_5_px_frost_at_5_to_1_and_never_shows_another_radius() {
    let Some((device, queue)) = device() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let frame = target(&device, &queue);
    let mk = |menus| glass_trial::materials_for(&TrialValues::default(), SCALE, glass::GLASS_TINT).with_menus(menus);
    let (m0, m1, m2) = (mk(MenuGlass::Today), mk(MenuGlass::BigPanels), mk(MenuGlass::MenuFrost));
    let menu = [(Surface::PhotoMenu, MENU_AT)];
    let fresh = |m: &glass_backdrop::Materials| -> Vec<u8> {
        let mut b = backdrop(&device, m);
        draw(&device, &queue, &mut b, &frame, m, &menu).0.remove(0)
    };
    let (t0, t1) = (fresh(&m0), fresh(&m1));
    let mut b2 = backdrop(&device, &m2);
    let canvas = b2.canvas_size();
    let place = glass_backdrop::plan(&[DSurface { surf: Surface::PhotoMenu, rect: MENU_AT, radius: 12.0, hover: 0.0, backing: None, hole: None, light: None }], SCALE, &m2, canvas).expect("planned")[0].canvas;
    let (first, _) = draw(&device, &queue, &mut b2, &frame, &m2, &menu);
    let (second, _) = draw(&device, &queue, &mut b2, &frame, &m2, &menu);
    let hand = by_hand(&device, &queue, &frame, canvas, place, 5.0, &menu_frost_by_hand(m2.pills));
    assert!(first[0].chunks_exact(4).any(|p| p[3] > 0), "the menu's tile holds its glass");
    assert!(first[0] == hand, "the 5 px frost at 5 : 1 in its first frame");
    assert!(first[0] != t1 && first[0] != t0, "not the glass at 1, not the glass at 0");
    assert!(second[0] == first[0], "the next frame, nothing beneath changed: the same glass (kept)");
    // Settings at 2: still the big panels' 12 px at 3 : 1.
    let mut bs = backdrop(&device, &m2);
    let (settings, _) = draw(&device, &queue, &mut bs, &frame, &m2, &[(Surface::Settings, MENU_AT)]);
    let big_by_hand = glass::GlassParams { contrast: 3.0, ..menu_frost_by_hand(m2.pills) };
    let big_by_hand = glass::GlassParams { ceiling: glass::ceiling_for(3.0), transmission: glass::PANEL_TRANSMISSION, ..big_by_hand };
    assert!(settings[0] == by_hand(&device, &queue, &frame, canvas, place, panel_glass::PANEL_FROST, &big_by_hand), "Settings at 2: the 12 px frost at 3 : 1");
    // Switching on one backdrop, the menu's place unchanged: each step's own first frame, every time.
    let mut bw = backdrop(&device, &m1);
    for (k, (m, want, step)) in [(&m1, &t1, "1"), (&m2, &first[0], "2"), (&m1, &t1, "1"), (&m2, &first[0], "2")].into_iter().enumerate() {
        let (got, _) = draw(&device, &queue, &mut bw, &frame, m, &menu);
        assert!(got[0] == *want, "switch {k}, to {step}: the step's own first frame");
    }
    // A list at 2: the menus' frosted glass (Settings' section list at the menu's place).
    let (list, _) = {
        let mut bl = backdrop(&device, &m2);
        draw(&device, &queue, &mut bl, &frame, &m2, &[(Surface::Sections, MENU_AT)])
    };
    assert!(list[0] == first[0], "Settings' section list at 2: the menus' frosted glass");
    // What opening the menu costs in its first frame at each step: the median of nine openings, each after a frame without
    // it, on a backdrop that has drawn once.
    let cost = |b: &mut Backdrop, m: &glass_backdrop::Materials| -> f64 {
        let mut v: Vec<f64> = (0..9)
            .map(|_| {
                let _ = draw(&device, &queue, b, &frame, m, &[]);
                draw(&device, &queue, b, &frame, m, &menu).1.as_secs_f64() * 1e3
            })
            .collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let mut bc: Vec<(Backdrop, &glass_backdrop::Materials)> = [&m0, &m1, &m2].into_iter().map(|m| (backdrop(&device, m), m)).collect();
    let c: Vec<f64> = bc.iter_mut().map(|(b, m)| cost(b, m)).collect();
    println!("LGLASS3 menu opening, its first frame at 150 % ({} x {} app px), median of 9: 0 today's glass {:.3} ms, 1 the big panels' glass {:.3} ms, 2 the menus' frosted glass {:.3} ms", MENU_AT[2], MENU_AT[3], c[0], c[1], c[2]);
}

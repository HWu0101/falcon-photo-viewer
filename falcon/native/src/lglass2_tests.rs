//! LGLASS2 (26 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-LGLASS2-darkened-library-pieces-and-the-menus-glass-trial.md`).
//!
//! Part 1: the Library's surfaces over the roll wear the medium panels' look under the pointer, held at rest (the
//! owner, 25 November 2026: "these new small glass pieces should use the darkened glass (reuse the same glass for the
//! hovered state of medium glass pieces like exif panel that should make the contrast more acceptable) instead to boost
//! readability"). Part 2: a trial of the big panels' glass for the menus, a step of a saved switch (Settings, DEVELOPER,
//! "Menus' glass"; the owner: "I want to try the big panel's glass for the menus for better readability (it is not just
//! contrast, also the complexity of content behind the text)"). The switch's third step, its default since LGLASS3, and
//! its row: `lglass3_tests`; its GPU helpers here serve both.
//!
//! A child of `library_glass_tests.rs` (its window with the Library's four up). Rig rows (Slint's testing backend, no
//! window, no GPU), table rows and one GPU row (skipped with a line when there is no adapter). Each row names the edit
//! that makes it fail.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::wgpu_29::wgpu;

use super::{library, FOUR};
use crate::glass_backdrop::{self, Backdrop, DSurface, Material, MenuGlass, Surface};
use crate::glass_registry::{self, Hover, Pick};
use crate::glass_trial::{self, TrialValues};
use crate::test_rig::{boot, flush, frame, hover};
use crate::ui;
use falcon_gpu::glass::{self, GlassKit, GlassParams, HoverLook, ShapeRim};

/// The menus: every surface of the MENU kind (`MenuPanel`'s mounts in `docs/development/interface-kinds.md`: the photo
/// menu and the Review tile's on `PhotoMenu`, the Language list, the Sort menu, the title bar's folder row's menu and
/// the list behind its "…"), in the window's paint order.
pub(super) const MENUS: [Surface; 6] =
    [Surface::PhotoMenu, Surface::TileMenu, Surface::LanguageList, Surface::SortMenu, Surface::RowMenu, Surface::RowList];

/// A material's parameters with the rim left out (the only thing a small panel's glass and the medium panel's differ
/// in), as text: every other field compared at once.
fn without_rim(mut p: GlassParams) -> String {
    p.rims = [ShapeRim::default(); glass::MAX_SHAPES];
    format!("{p:?}")
}

fn materials(menus: MenuGlass) -> glass_backdrop::Materials {
    glass_trial::materials_for(&TrialValues::default(), 1.0, glass::GLASS_TINT).with_menus(menus)
}

/// THE FOUR WEAR THE INFO PANEL'S HOVERED GLASS AT REST, AND STILL EASE: each row holds the look under the pointer at 1
/// (`Hover::Fixed(1.0)`, as the big panels and the info panel's Full view); the scene gives each at 1 with the
/// pointer away from them and with it over the bar (the pointer changes nothing); planned, each is the corner pills'
/// material with the trial's look under the pointer ("Under the pointer": Snap, the dark fill `SNAP_TINT`, 45 %) at its
/// full amount, which is the info panel's glass at its full amount under the pointer in every value but the rim (the
/// small panels' thin rim); each still eases.
///
/// FALSIFIER (seen red): the bar's row with `hover: Hover::Zero` (glass_registry.rs): "held at the look under the
/// pointer".
#[test]
fn the_four_wear_the_info_panels_hovered_glass_at_rest_and_still_ease() {
    for (id, surface, ..) in FOUR {
        assert_eq!(glass_registry::row(id).hover, Hover::Fixed(1.0), "{id:?}: held at the look under the pointer");
        assert!(surface.eases(), "{id:?}: its darkness still eases");
    }
    let app = library(true);
    hover(&app, 1300.0, 300.0);
    flush();
    let rest = glass_trial::d_scene(&app);
    let bar = rest.iter().find(|s| s.surf == Surface::LibraryBar).expect("the bar in the scene");
    hover(&app, bar.rect[0] + bar.rect[2] / 2.0, bar.rect[1] + bar.rect[3] / 2.0);
    flush();
    let over = glass_trial::d_scene(&app);
    let m = materials(MenuGlass::Today);
    let info = DSurface { surf: Surface::Info, rect: [40.0, 120.0, 300.0, 400.0], radius: 12.0, hover: 1.0, backing: None, hole: None, light: None };
    let info_tile = &glass_backdrop::plan(&[info], 1.0, &m, (4096, 4096)).expect("planned")[0];
    assert_eq!(info_tile.params.hover_look, HoverLook::Snap { tint: glass::SNAP_TINT }, "premise: the trial's start rows: Snap, 45 %");
    assert_eq!(info_tile.params.hover_weights(0), (1.0, 0.0), "premise: the info panel under the pointer, its fill at its full amount");
    for (id, surface, ..) in FOUR {
        for (when, scene) in [("at rest", &rest), ("the pointer over the bar", &over)] {
            let s = scene.iter().find(|s| s.surf == surface).unwrap_or_else(|| panic!("{id:?}: in the scene ({when})"));
            assert_eq!(s.hover, 1.0, "{id:?}, {when}: held at the look under the pointer");
        }
        let s = *rest.iter().find(|s| s.surf == surface).expect("in the scene");
        let t = &glass_backdrop::plan(&[s], 1.0, &m, (4096, 4096)).expect("planned")[0];
        assert_eq!(t.material, Material::Pills, "{id:?}: the corner pills' material");
        assert_eq!(t.params.hover_weights(0), (1.0, 0.0), "{id:?}: the dark fill at its full amount");
        assert_eq!(t.params.rims[0], m.pill_rim, "{id:?}: its thin rim");
        assert_eq!(without_rim(t.params), without_rim(info_tile.params), "{id:?}: the info panel's hovered glass in every value but the rim");
    }
}

/// WITHOUT THE NEW GLASS NONE OF THE FOUR HAS GLASS: with legacy blur the scene holds none of them (each is today's solid
/// surface, value for value: `library_glass_tests::without_its_glass_each_surface_is_todays_and_with_it_has_no_fill_shadow_or_line`).
///
/// FALSIFIER (seen red): `glass_trial::d_scene` without its `if !app.get_glass_on() { return v; }`.
#[test]
fn with_legacy_blur_none_of_the_four_has_glass() {
    let app = library(false);
    let scene = glass_trial::d_scene(&app);
    for (id, surface, ..) in FOUR {
        assert!(!scene.iter().any(|s| s.surf == surface), "{id:?}: no glass with legacy blur ({scene:?})");
    }
}

/// Opens one menu where a person would.
pub(super) fn open_menu(app: &ui::MainWindow, s: Surface) {
    match s {
        Surface::PhotoMenu => {
            app.set_ctx_x(300.0);
            app.set_ctx_y(120.0);
            crate::photo_menu::show(app, false);
        }
        Surface::TileMenu => {
            app.set_sel_ctx_x(120.0);
            app.set_sel_ctx_y(200.0);
            crate::photo_menu::show(app, true);
        }
        Surface::LanguageList => {
            let names: Vec<slint::SharedString> = ["English", "Deutsch", "Français"].iter().map(|n| (*n).into()).collect();
            app.set_language_options(Rc::new(slint::VecModel::from(names)).into());
            app.set_language_menu_x(600.0);
            app.set_language_menu_y(240.0);
            app.set_language_menu_w(220.0);
            app.set_language_menu_open(true);
        }
        Surface::SortMenu => {
            app.set_sort_menu_x(900.0);
            app.set_sort_menu_y(3.0);
            app.set_sort_open(true);
        }
        Surface::RowMenu => {
            app.set_row_menu_x(700.0);
            app.set_row_menus_y(3.0);
            app.set_row_menu_open(true);
        }
        _ => {
            let rows: Vec<ui::TbCrumb> = ["Pictures", "D:"].iter().map(|n| ui::TbCrumb { text: (*n).into(), ..Default::default() }).collect();
            app.set_row_list_rows(Rc::new(slint::VecModel::from(rows)).into());
            app.set_row_list_x(600.0);
            app.set_row_menus_y(3.0);
            app.set_row_list_open(true);
        }
    }
}

/// AT 0 EVERY MENU IS TODAY'S GLASS, AT 1 THE BIG PANELS', IN THE FRAME IT OPENS; NOTHING ELSE CHANGES: the six
/// menus are the registry's rows of the menu kind; with "Today" each is the menus' glass and with "Big panels' glass"
/// Settings' material, on every platform; every other surface keeps its material either way (the tooltips,
/// the toast, the floating EXIF panels among them). In a window with the switch at 1, each menu is in the scene of the
/// frame it opens in and is planned there in Settings' glass: Settings' parameters exactly, the same rim, no look under
/// the pointer; at 0 in today's menus' glass.
///
/// FALSIFIERS (each seen red): `Surface::RowList` left out of `Surface::is_menu`; `glass_backdrop::plan_in` taking
/// `s.surf.material()` instead of `material_with(m.menus)`.
#[test]
fn at_0_every_menu_is_todays_glass_and_at_1_the_big_panels_in_the_frame_it_opens() {
    for s in MENUS {
        assert!(s.is_menu(), "{s:?}: a menu");
        assert!(matches!(glass_registry::row_for(s).map(|r| r.surface), Some(Pick::One(one)) if one == s), "{s:?}: its own row");
        assert_eq!(s.material_with(MenuGlass::Today), Material::Menu, "{s:?}, Today: the menus' glass");
        assert_eq!(s.material_with(MenuGlass::BigPanels), Material::BigPanel, "{s:?}, Big panels' glass: Settings' material");
    }
    let others = glass_registry::TABLE.iter().flat_map(|r| r.surface.surfaces()).chain([Surface::ShapeRow]).filter(|s| !MENUS.contains(s));
    for s in others {
        assert!(!s.is_menu(), "{s:?}: not a menu");
        for way in [MenuGlass::Today, MenuGlass::BigPanels] {
            assert_eq!(s.material_with(way), s.material(), "{s:?}, {way:?}: its own material, unchanged");
        }
    }
    assert_eq!((MenuGlass::of_way(0), MenuGlass::of_way(1), MenuGlass::of_way(7), MenuGlass::of_way(-1)), (MenuGlass::Today, MenuGlass::BigPanels, MenuGlass::MenuFrost, MenuGlass::MenuFrost), "0, 1; out of range: the default");
    for way in [0, 1] {
        for s in MENUS {
            let app = boot(1400.0, 900.0);
            app.set_empty_state(false);
            app.set_glass_on(true);
            app.set_menu_glass_way(way);
            open_menu(&app, s);
            frame(&app);
            let d = glass_trial::d_scene(&app);
            let menu = *d.iter().find(|x| x.surf == s).unwrap_or_else(|| panic!("way {way}, {s:?}: in the scene of the frame it opens ({d:?})"));
            let m = glass_trial::materials_for(&TrialValues::default(), 1.0, glass::GLASS_TINT).with_menus(MenuGlass::of(&app));
            let t = &glass_backdrop::plan(&[menu], 1.0, &m, (4096, 4096)).expect("planned")[0];
            let settings = DSurface { surf: Surface::Settings, ..menu };
            let st = &glass_backdrop::plan(&[settings], 1.0, &m, (4096, 4096)).expect("planned")[0];
            if way == 1 {
                assert_eq!(t.material, Material::BigPanel, "{s:?}: Settings' material");
                assert_eq!(format!("{:?}", t.params), format!("{:?}", st.params), "{s:?}: Settings' parameters exactly (its rim, nothing under the pointer)");
            } else {
                assert_eq!(t.material, Material::Menu, "way {way}, {s:?}: the menus' glass");
                assert_eq!((t.params.twoway_sigma, t.params.contrast, t.params.transmission), (m.menu.twoway_sigma, m.menu.contrast, m.menu.transmission), "way {way}, {s:?}: today's");
            }
        }
    }
}

// ---- the GPU row ------------------------------------------------------------------------------------------------------

pub(super) fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

/// A texture's rectangle, read back (tight rows, 4 bytes a texel).
pub(super) fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, r: [u32; 4]) -> Vec<u8> {
    let row = (r[2] * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("lglass2-read"), size: u64::from(row * r[3]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(r[3]) } },
        wgpu::Extent3d { width: r[2], height: r[3], depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = buf.slice(..).get_mapped_range();
    (0..r[3] as usize).flat_map(|y| data[y * row as usize..y * row as usize + r[2] as usize * 4].to_vec()).collect()
}

pub(super) const SCALE: f32 = 1.5;
pub(super) const W: u32 = 2160;
pub(super) const H: u32 = 1350;
/// The photo menu's place and size as it opens at 150 % (window logical px; 260 x 420, its corner the panels' 12).
pub(super) const MENU_AT: [f32; 4] = [600.0, 140.0, 260.0, 420.0];

/// A busy picture beneath: colour ramps with a fine pattern and bright patches, so the frosts and the measure have work.
pub(super) fn busy() -> Vec<u8> {
    let mut px = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        for x in 0..W {
            let i = ((y * W + x) * 4) as usize;
            let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).rotate_left(7) % 97;
            let bright = ((x / 90) + (y / 70)) % 3 == 0;
            let base = if bright { 200u8 } else { 60 };
            px[i] = base.wrapping_add((x * 50 / W) as u8).wrapping_add(n as u8 / 2);
            px[i + 1] = base.wrapping_add((y * 40 / H) as u8).wrapping_add(n as u8 / 3);
            px[i + 2] = base / 2 + 40 + (n as u8 / 4);
            px[i + 3] = 255;
        }
    }
    px
}

/// One frame through `b` as the app draws it (the plan with `m`, `begin_frame`, each marker in paint order submitted at
/// once, `end_frame`): each surface's tile read back, and the time from the first marker to its commands done on the
/// graphics card (the CPU's encode, the submit and the GPU's work).
pub(super) fn draw(device: &wgpu::Device, queue: &wgpu::Queue, b: &mut Backdrop, target: &wgpu::Texture, m: &glass_backdrop::Materials, f: &[(Surface, [f32; 4])]) -> (Vec<Vec<u8>>, Duration) {
    let surfaces: Vec<DSurface> = f.iter().map(|(s, r)| DSurface { surf: *s, rect: *r, radius: 12.0, hover: 0.0, backing: None, hole: None, light: None }).collect();
    let tiles = glass_backdrop::plan(&surfaces, SCALE, m, b.canvas_size()).expect("planned");
    b.set_blocks(&[], SCALE);
    let _ = b.set_fades(&[], SCALE);
    b.begin_frame(tiles.clone(), None, None);
    let mut out = Vec::new();
    let mut spent = Duration::ZERO;
    for t in &tiles {
        let canvas = b.canvas_texture();
        let req = i_slint_renderer_femtovg::backdrop::BackdropRequest {
            device,
            queue,
            target,
            marker: &canvas,
            rect: [t.org[0] as f32, t.org[1] as f32, t.canvas[2] as f32, t.canvas[3] as f32],
            clip: [0.0, 0.0, W as f32, H as f32],
            window_origin: [t.org[0] as f32, t.org[1] as f32],
            source_clip: t.canvas.map(|v| v as i32),
            in_layer: false,
            alpha: 1.0,
        };
        let t0 = Instant::now();
        let cb = b.drive_marker(&req).expect("the surface's commands");
        queue.submit([cb]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        spent += t0.elapsed();
        out.push(read(device, queue, &canvas, t.canvas));
    }
    let rep = b.end_frame(Instant::now());
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    (out, spent)
}

pub(super) fn backdrop(device: &wgpu::Device, m: &glass_backdrop::Materials) -> Backdrop {
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (dc, da) = glass_backdrop::sizes_for((W as f32 / SCALE, H as f32 / SCALE), SCALE, rows);
    Backdrop::new_with(GlassKit::new(device), dc, da, m, true).expect("the backdrop")
}

/// A MENU ON THE BIG PANELS' GLASS IS SETTINGS' GLASS FROM ITS FIRST FRAME (skipped with a line when there is no
/// adapter): through the real backdrop and its hook, driven headless as the renderer drives them (keeping on, as in
/// the app), over a busy picture: with the switch at 1, the photo menu's tile in the first frame it is drawn is, byte for
/// byte, the tile Settings draws at the same place and size in its first frame (the 12 px frost made before the glass,
/// one darkening for the whole surface, the panels' rim, lit edge, line and shadow), and the next frame, nothing beneath
/// changed, the same (kept); at 0 the menu draws today's glass, which differs. It prints what opening the menu costs in
/// its first frame, each way (the median of several openings, each after a frame without it).
///
/// FALSIFIER (seen red): the hook's `let big = st.tiles[i].material == Material::BigPanel;` read as
/// `surf.material() == Material::BigPanel` in `Hook::encode` (the menu planned in Settings' material but drawn without
/// its frost: "Settings' glass in its first frame").
#[test]
fn a_menu_on_the_big_panels_glass_is_settings_glass_from_its_first_frame() {
    let Some((device, queue)) = device() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass2-frame"),
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let px = busy();
    queue.write_texture(target.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(W * 4), rows_per_image: Some(H) }, wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 });
    let mk = |menus| glass_trial::materials_for(&TrialValues::default(), SCALE, glass::GLASS_TINT).with_menus(menus);
    let (big, today) = (mk(MenuGlass::BigPanels), mk(MenuGlass::Today));
    // Settings at the menu's place, in its first frame.
    let mut bs = backdrop(&device, &big);
    let (settings, _) = draw(&device, &queue, &mut bs, &target, &big, &[(Surface::Settings, MENU_AT)]);
    // The menu at 1: its first frame, then the next.
    let mut bm = backdrop(&device, &big);
    let (first, _) = draw(&device, &queue, &mut bm, &target, &big, &[(Surface::PhotoMenu, MENU_AT)]);
    let (second, _) = draw(&device, &queue, &mut bm, &target, &big, &[(Surface::PhotoMenu, MENU_AT)]);
    assert!(first[0].chunks_exact(4).any(|p| p[3] > 0), "the menu's tile holds its glass");
    assert!(first[0] == settings[0], "Settings' glass in its first frame");
    assert!(second[0] == first[0], "the next frame, nothing beneath changed: the same glass (kept)");
    // At 0: today's menus' glass.
    let mut bt = backdrop(&device, &today);
    let (todays, _) = draw(&device, &queue, &mut bt, &target, &today, &[(Surface::PhotoMenu, MENU_AT)]);
    assert!(todays[0] != first[0], "at 0 the menus' glass, not Settings'");
    // What opening the menu costs in its first frame, each way: the median of nine openings, each after a frame without
    // it (its kept glass given back), on a backdrop that has drawn once.
    let cost = |b: &mut Backdrop, m: &glass_backdrop::Materials| -> f64 {
        let mut v: Vec<f64> = (0..9)
            .map(|_| {
                let _ = draw(&device, &queue, b, &target, m, &[]);
                draw(&device, &queue, b, &target, m, &[(Surface::PhotoMenu, MENU_AT)]).1.as_secs_f64() * 1e3
            })
            .collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (c_today, c_big) = (cost(&mut bt, &today), cost(&mut bm, &big));
    println!("LGLASS2 menu opening, its first frame at 150 % ({} x {} app px), median of 9: today's glass {c_today:.3} ms, the big panels' glass {c_big:.3} ms", MENU_AT[2], MENU_AT[3]);
}

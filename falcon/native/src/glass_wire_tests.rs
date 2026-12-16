//! Glass trial, stages 5b to 5d (12 November 2026, branch `claude/glass-trial`): rig tests for the surfaces
//! wired to the real backdrop (`glass_backdrop.rs`): each registers its rectangle, material and slot, nothing
//! does with legacy blur chosen, every wired glass `Image` lies outside any Slint layer, and the pointer behaviour.
//! Headless (Slint's testing backend, no window, no GPU). Each test names the edit that makes it fail.
//! Brief: `memory_archive/rounds/2026-11-12_glass_trial/BRIEF-5.md` (A1, C2 to C4, D) and `BRIEF-5-LANE-A.md`.

use std::cell::Cell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::{Clip, Layer, Opacity};
use slint::{ComponentHandle, Model};

use crate::glass_backdrop::{self, Material, Surface};
use crate::glass_registry::{self, GlassId, SceneHost};
use crate::glass_trial::{self, TrialValues};
use crate::test_rig::{boot, click, find, flush, frame, hover, mouse, rect};
use crate::ui;

// The menu shell, `MenuPanel` (the clean-up, step 1.4 a, 23 November 2026): its placements, `placed`, the click-away and
// the top fade (a child module here, beside the menus' glass rows).
#[path = "menu_panel_tests.rs"]
mod menu_panel;

/// Lets every `animate` land (the hover amount eases with today's hover timing).
fn settle() {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    flush();
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.51
}

/// This frame's real-backdrop surfaces, read where the app reads them (after the frame's start).
pub(crate) fn scene(app: &ui::MainWindow) -> Vec<glass_backdrop::DSurface> {
    frame(app);
    glass_trial::d_scene(app)
}

/// A photo-fed panel's rectangle in the stage (stage logical px, the space its old root rectangle had): its host's report
/// to the glass registry (`row`: a `GlassId` or `SceneHost` index; window px) less the stage's place.
pub(crate) fn stage_rect(app: &ui::MainWindow, row: usize) -> ui::GlassRect {
    let g = glass_registry::reports(app, [row])[0].rect.clone();
    ui::GlassRect { x: g.x - app.get_stage_x(), y: g.y - app.get_content_top(), w: g.w, h: g.h }
}

/// A photo-fed panel's slot planned for its host's report (`row`), as `glass_trial::slot_for` writes one: drawn for the
/// report (window px), the tile placed at the panel's place in the stage.
pub(crate) fn scene_slot(app: &ui::MainWindow, row: usize) -> ui::GlassSlot {
    let w = glass_registry::reports(app, [row])[0].rect.clone();
    let g = stage_rect(app, row);
    ui::GlassSlot { on: true, fx: w.x, fy: w.y, fw: w.w, fh: w.h, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1, ..Default::default() }
}

/// Every item carrying the element id `id`, in tree (paint) order, mounted or clipped away alike. `id` may name a part of a
/// named instance, as `test_rig::find` (`"MainWindow::sortmenu / MenuPanel::picture"`): the part's items under the
/// instance's.
pub(crate) fn items_with_id(app: &ui::MainWindow, id: &str) -> Vec<ItemRc> {
    frame(app);
    fn walk(item: &ItemRc, id: &str, out: &mut Vec<ItemRc>) {
        let n = item.element_count().unwrap_or(0);
        if (0..n).any(|k| item.element_type_names_and_ids(k).is_some_and(|v| v.iter().any(|(_, i)| i.as_str() == id))) {
            out.push(item.clone());
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, id, out);
            c = ch.next_sibling();
        }
    }
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    match id.split_once(" / ") {
        Some((instance, part)) => {
            let mut hosts = Vec::new();
            walk(&root, instance, &mut hosts);
            for host in &hosts {
                let mut c = host.first_child();
                while let Some(ch) = c {
                    walk(&ch, part, &mut out);
                    c = ch.next_sibling();
                }
            }
        }
        None => walk(&root, id, &mut out),
    }
    out
}

/// What would put `item` into a Slint layer (cached, so a glass in it would go stale), the item itself
/// and every ancestor: an opacity whose subtree is more than one lone childless item (Slint's own
/// `Opacity::need_layer`, asked as if the opacity were below 1, which a binding can make it), a
/// `cache-rendering-hint`, or a clip with a corner radius (the femtovg renderer draws those into a layer).
pub(crate) fn layers_round(item: &ItemRc) -> Vec<String> {
    let mut why = Vec::new();
    let mut cur = Some(item.clone());
    let mut depth = 0;
    while let Some(a) = cur {
        if a.downcast::<Opacity>().is_some() && Opacity::need_layer(&a, 0.5) {
            why.push(format!("an opacity with more inside it, {depth} up"));
        }
        if let Some(l) = a.downcast::<Layer>() {
            if l.as_pin_ref().cache_rendering_hint() {
                why.push(format!("a cache-rendering-hint, {depth} up"));
            }
        }
        if let Some(c) = a.downcast::<Clip>() {
            let c = c.as_pin_ref();
            if c.clip() && !c.logical_border_radius().is_zero() {
                why.push(format!("a rounded clip, {depth} up ({:?})", a.element_type_names_and_ids(0)));
            }
        }
        cur = a.parent_item(ParentItemTraversalMode::FindAllParents);
        depth += 1;
    }
    why
}

// ── Stage 5b: the floating EXIF panels ────────────────────────────────────────────────────────────────

/// `n` floating EXIF panels at the given window positions, a few rows each.
pub(crate) fn panels(app: &ui::MainWindow, at: &[(f32, f32)]) -> Rc<slint::VecModel<ui::FloatExifPanel>> {
    let list: Vec<ui::FloatExifPanel> = at
        .iter()
        .enumerate()
        .map(|(k, &(x, y))| {
            let rows: Vec<ui::ExifRow> =
                (0..4).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
            ui::FloatExifPanel {
                name: format!("IMG_10{k}.JPG").into(),
                pinned: true,
                x,
                y,
                rows: Rc::new(slint::VecModel::from(rows)).into(),
            }
        })
        .collect();
    let model = Rc::new(slint::VecModel::from(list));
    app.set_float_exif(model.clone().into());
    frame(app);
    model
}

/// The floating panels' rectangles, in the list's order (each found by its header's name).
pub(crate) fn panel_rects(app: &ui::MainWindow) -> Vec<(f32, f32, f32, f32)> {
    let mut v: Vec<(f32, f32, f32, f32)> = E::find_by_element_type_name(app, "FloatingExif").map(|e| rect(&e)).collect();
    // The rig lists them in tree order, which is the list's order.
    v.truncate(4);
    v
}

/// The glass images of the floating panels: (rect, opacity), in tree order.
fn fx_images(app: &ui::MainWindow) -> Vec<((f32, f32, f32, f32), f32)> {
    E::find_by_element_id(app, "MainWindow::glassfx").map(|e| (rect(&e), e.computed_opacity())).collect()
}

fn materials() -> glass_backdrop::Materials {
    glass_trial::materials_for(&TrialValues::default(), 1.0, falcon_gpu::glass::GLASS_TINT)
}

/// EACH FLOATING PANEL PUSHES ITS RECTANGLE AND TAKES ITS SLOT: the menu's material with the panels' rim,
/// its image placed 1:1 on its tile around it, shown only while the slot was planned for its live
/// rectangle; a move hides it until the next frame's plan; a panel that moves up the list (one below it
/// closed) pushes into its new slot.
///
/// FALSIFIER: drop `changed glass-idx`, read another slot in the image, or leave the fit check out of
/// `glass`, and this fails. (Dropping only the `init` push does not: a new panel's first layout changes
/// its rectangle again before the frame, and the `changed` push covers it; the `init` stays as the
/// cheap belt.)
#[test]
fn the_floating_exif_panels_push_their_rectangles_and_take_their_slots() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    let model = panels(&app, &[(100.0, 120.0), (600.0, 200.0)]);
    let live = panel_rects(&app);
    assert_eq!(live.len(), 2);
    let d = scene(&app);
    assert_eq!(d.len(), 2, "both panels take the real backdrop");
    let radius = app.global::<ui::Theme>().get_radius();
    for (k, s) in d.iter().enumerate() {
        assert_eq!(s.surf, Surface::FloatExif(k as u8));
        assert_eq!(s.surf.material(), Material::Menu, "the menu's glass (frost x2, dim 7)");
        assert!(!s.surf.thin(), "the panels' 11 px rim, not the thin one");
        let r = live[k];
        assert!(near(s.rect[0], r.0) && near(s.rect[1], r.1) && near(s.rect[2], r.2) && near(s.rect[3], r.3), "panel {k}: pushed {:?}, live {r:?}", s.rect);
        assert_eq!(s.radius, radius);
        assert_eq!(s.hover, 0.0, "nothing under the pointer");
    }
    // Before any plan: no slot, no glass drawn (the legacy blur). (The rig's finder skips an image of no
    // size, so the count comes from the item tree.)
    assert_eq!(items_with_id(&app, "MainWindow::glassfx").len(), 2, "one glass image per panel");
    assert!(fx_images(&app).iter().all(|(_, o)| *o == 0.0), "no slot yet: nothing drawn");
    let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("they fit");
    for t in &tiles {
        assert_eq!(t.params.twoway_sigma, materials().menu.twoway_sigma, "planned in the menu's material");
        assert_eq!(t.params.rims[0], falcon_gpu::glass::ShapeRim::default(), "the panels' own rim");
    }
    glass_trial::set_d_slots(&app, &tiles, &d);
    flush();
    let imgs = fx_images(&app);
    for (k, t) in tiles.iter().enumerate() {
        let ((x, y, w, h), o) = imgs[k];
        assert_eq!(o, 1.0, "panel {k}: its glass is shown");
        assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32), "panel {k}: the image on its tile's place");
        assert!(near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "panel {k}: 1:1 with its tile");
        let r = live[k];
        assert!(x < r.0 && y < r.1 && x + w > r.0 + r.2 && y + h > r.1 + r.3, "panel {k}: the tile reaches round it (the shadow)");
    }
    // Panel 1 moves (a drag landing): its slot no longer fits, so its glass is not drawn until the next plan.
    model.set_row_data(1, ui::FloatExifPanel { x: 700.0, ..model.row_data(1).expect("row 1") });
    flush();
    let imgs = fx_images(&app);
    assert_eq!((imgs[0].1, imgs[1].1), (1.0, 0.0), "only the moved panel waits for its new tile");
    let d2 = scene(&app);
    assert!(near(d2[1].rect[0], 700.0), "the move is pushed: {:?}", d2[1].rect);
    // Panel 0 closes: the other moves up to the first slot and pushes its rectangle there.
    model.remove(0);
    flush();
    let left = panel_rects(&app);
    let d3 = scene(&app);
    assert_eq!(d3.len(), 1);
    assert_eq!(d3[0].surf, Surface::FloatExif(0));
    assert!(near(d3[0].rect[0], left[0].0) && near(d3[0].rect[1], left[0].1), "slot 0 holds the remaining panel: {:?} vs {:?}", d3[0].rect, left[0]);
    // Every slot off (a frame the glass cannot draw): nothing drawn.
    glass_trial::set_d_slots(&app, &[], &d3);
    flush();
    assert!(fx_images(&app).iter().all(|(_, o)| *o == 0.0));
}

/// WITH LEGACY BLUR CHOSEN THE FLOATING PANELS ARE TODAY'S: no glass image is mounted, nothing registers with
/// the real backdrop, and the pointer does not ease a hover amount.
///
/// FALSIFIER: mount the glass image without `glass-on`, let `d_scene` push panels with legacy blur, or let
/// `track-hover` ignore the switch, and this fails.
#[test]
fn with_blur_chosen_the_floating_panels_register_nothing() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(false);
    app.set_glass_under(2);
    panels(&app, &[(100.0, 120.0)]);
    assert!(scene(&app).is_empty(), "nothing registers with Blur");
    assert_eq!(fx_images(&app).len(), 0, "no glass image mounted");
    assert_eq!(items_with_id(&app, "MainWindow::glassfx").len(), 0);
    let r = panel_rects(&app)[0];
    hover(&app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::FloatExif0).hover, 0.0, "no hover amount with Blur");
    assert_eq!(app.get_under_stubs(), 0, "Under the pointer is today's (solid) with Blur");
}

/// EVERY WIRED GLASS IMAGE LIES OUTSIDE ANY SLINT LAYER (a cached layer would freeze its glass): no
/// opacity with more inside it, no cache-rendering-hint, no rounded clip, on the image or above it.
///
/// The window's own rounded corners are part of it: with the new glass `winroot` drops its rounded clip (which
/// drew the whole window into one layer) and the renderer erases the corners instead.
///
/// FALSIFIER: mount the glass inside `FloatingExif` (its rounded clip), give it `visible:` beside its
/// opacity, put an opacity on its host, or keep `winroot`'s clip with the new glass, and this fails.
#[test]
fn the_wired_glass_images_lie_outside_every_layer() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    panels(&app, &[(100.0, 120.0), (500.0, 140.0), (900.0, 160.0), (300.0, 500.0)]);
    // Stage 5c: the four menus open at once (only the rig does that) and the toast fading in.
    for (_, _, s) in MENUS {
        open_menu(&app, s);
    }
    app.set_motion_ui(true);
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    app.set_toast_show(true);
    // Stage 5d: A/B Compare, one label muted (its own fading layer).
    app.set_compare(true);
    app.set_name_a("IMG_1017.JPG".into());
    app.set_name_b("IMG_1018.JPG".into());
    app.set_cmp_loading_a(true);
    // Lane G, G1: the opened panel in its Full view.
    open_info(&app, 2, 6);
    frame(&app);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
    flush();
    for (id, n) in [
        ("MainWindow::glassca", 1),
        ("MainWindow::glasscb", 1),
        ("MainWindow::glasscbar", 1),
        ("MainWindow::glassdinfo", 1),
        // (Lane G, G2: the stub's and the right pill's are checked below, each in its own layout.)
        ("MainWindow::glassfx", 4),
        ("MainWindow::ctxmenu / MenuPanel::picture", 1),
        ("MainWindow::sctxmenu / MenuPanel::picture", 1),
        ("MainWindow::langmenu / MenuPanel::picture", 1),
        ("MainWindow::sortmenu / MenuPanel::picture", 1),
        ("MainWindow::glasstoast", 1),
    ] {
        let found = items_with_id(&app, id);
        assert_eq!(found.len(), n, "{id}: one per surface");
        for (k, item) in found.iter().enumerate() {
            let why = layers_round(item);
            assert!(why.is_empty(), "{id} {k} lies in a layer: {why:?}");
        }
    }
    // Every surface in paint order (the toast lies beneath the floating panels, the menus above them).
    let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).collect();
    assert_eq!(
        order,
        [
            Surface::CompareA,
            Surface::CompareB,
            Surface::CompareBar,
            Surface::InfoFull,
            Surface::Toast,
            Surface::FloatExif(0),
            Surface::FloatExif(1),
            Surface::FloatExif(2),
            Surface::FloatExif(3),
            Surface::PhotoMenu,
            Surface::TileMenu,
            Surface::LanguageList,
            Surface::SortMenu
        ]
    );
    // The check itself sees a layer: the panel's own body is a rounded clip, a menu's body too, and the
    // toast's body fades in a layer of its own.
    for id in ["FloatingExif::fxswallow", "MainWindow::ctxmenu / MenuPanel::flick", "MainWindow::langmenu / MenuPanel::flick", "MainWindow::tbody", "ComparePinLabel::cplta"] {
        let body = items_with_id(&app, id);
        assert!(!body.is_empty() && body.iter().all(|i| !layers_round(i).is_empty()), "the rig must see the layer round {id}");
    }
    // Lane G, G2: in A/B Compare the right pill (Pills, the panel minimised) and the "i" stub (Today's), each
    // in the stage's paint order after the bar.
    for (pills, id, surf) in [(true, "MainWindow::glassdrpill", Surface::RightPill), (false, "MainWindow::infostub / CornerStub::dpicture", Surface::InfoStub)] {
        app.set_glass_pills(pills);
        app.set_info_min(true);
        frame(&app);
        let found = items_with_id(&app, id);
        assert_eq!(found.len(), 1, "{id}: mounted");
        assert!(layers_round(&found[0]).is_empty(), "{id} lies in a layer: {:?}", layers_round(&found[0]));
        let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).take(5).collect();
        assert_eq!(order, [Surface::CompareA, Surface::CompareB, Surface::CompareBar, surf, Surface::Toast], "{id}: paint order");
        let body = items_with_id(&app, if pills { "MainWindow::rpswallow" } else { "MainWindow::infostub / CornerStub::ta" });
        assert!(!body.is_empty() && body.iter().all(|i| !layers_round(i).is_empty()), "the rig must see the layer round {id}'s surface");
    }
    app.set_glass_pills(true);
    app.set_info_min(false);
    // The window's own rounded corners: with the new glass the renderer erases them (no clip, so no layer round
    // the whole window); square windows (fullscreen here) need neither; with legacy blur today's clip.
    assert!(app.get_win_corner_erase(), "a window that is not square erases its corners with Glass");
    app.set_immersive(true);
    flush();
    assert!(!app.get_win_corner_erase(), "a square window erases nothing");
    // (A fresh window: leaving fullscreen keeps the window square until its size changes.)
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(false);
    panels(&app, &[(100.0, 120.0)]);
    assert!(!app.get_win_corner_erase(), "with Blur the clip rounds the corners, as today");
    let fx = items_with_id(&app, "FloatingExif::fxswallow");
    assert!(!fx.is_empty());
    assert!(fx.iter().all(|i| layers_round(i).len() >= 2), "with Blur the window's rounded clip is back (a second layer round the panel)");
}

/// UNDER THE POINTER THE FLOATING PANELS AND THE STUBS TAKE THE ROW'S LOOK (SNAP at its start) in both
/// layouts: the hovered panel's amount reaches the real backdrop, the other's stays 0; Solid tracks
/// nothing; the "i" stub, which the Pills layout still shows when the panel is closed, tracks it too.
///
/// FALSIFIER: leave the floating panels or the stubs on `under-today` (today's solid in the Pills
/// layout), push another panel's amount, or read the hover from anything but the panel, and this fails.
#[test]
fn under_the_pointer_the_floating_panels_and_the_stubs_take_the_rows_look() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_glass_under(2); // Snap
    panels(&app, &[(100.0, 120.0), (600.0, 200.0)]);
    let r = panel_rects(&app);
    hover(&app, r[1].0 + r[1].2 / 2.0, r[1].1 + 20.0);
    settle();
    assert_eq!((glass_registry::report(&app, GlassId::FloatExif0).hover, glass_registry::report(&app, GlassId::FloatExif1).hover), (0.0, 1.0), "only the hovered panel");
    let d = scene(&app);
    assert_eq!((d[0].hover, d[1].hover), (0.0, 1.0), "the amount reaches the backdrop's plan");
    // Solid: nothing tracked (the panel goes opaque as today).
    app.set_glass_under(0);
    flush();
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::FloatExif1).hover, 0.0);
    // The "i" stub in the Pills layout (the info panel closed, revealed at the edge), Snap.
    app.set_glass_under(2);
    app.set_float_exif(Rc::new(slint::VecModel::<ui::FloatExifPanel>::default()).into());
    app.set_info_open(false);
    app.set_info_revealed(true);
    flush();
    assert!(app.get_info_stub_mounted(), "the stub shows");
    let s = rect(&E::find_by_element_id(&app, "MainWindow::infostub").next().expect("the stub"));
    hover(&app, s.0 + s.2 / 2.0, s.1 + s.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::InfoStub).hover, 1.0, "the stub eases its amount for SNAP in the Pills layout");
}

// ── Stage 5c: the four menus and the notification toast ───────────────────────────────────────────────

/// The four menus, each with its open flag, its `GlassPanel`'s element id, its glass image's id and its
/// surface, in the window's paint order.
const MENUS: [(&str, &str, Surface); 4] = [
    ("MainWindow::ctxmenu / MenuPanel::panel", "MainWindow::ctxmenu / MenuPanel::picture", Surface::PhotoMenu),
    ("MainWindow::sctxmenu / MenuPanel::panel", "MainWindow::sctxmenu / MenuPanel::picture", Surface::TileMenu),
    ("MainWindow::langmenu / MenuPanel::panel", "MainWindow::langmenu / MenuPanel::picture", Surface::LanguageList),
    ("MainWindow::sortmenu / MenuPanel::panel", "MainWindow::sortmenu / MenuPanel::picture", Surface::SortMenu),
];

/// Opens one menu (by its surface) where a person would: the photo menu at a right-click on the stage,
/// the Review-tile menu at a tile, the Language list under its trigger, the Sort menu under the chip.
fn open_menu(app: &ui::MainWindow, s: Surface) {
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
            let names: Vec<slint::SharedString> = ["English", "Deutsch", "Français", "日本語"].iter().map(|n| (*n).into()).collect();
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
        _ => unreachable!(),
    }
}

pub(crate) fn image_of(app: &ui::MainWindow, id: &str) -> Option<((f32, f32, f32, f32), f32)> {
    find(app, id).first().map(|e| (rect(e), e.computed_opacity()))
}

/// EACH MENU PUSHES ITS RECTANGLE IN THE FRAME IT OPENS AND TAKES ITS SLOT: the menu's material with the
/// panels' 11 px rim; the rectangle pushed by that first frame is the one the menu is drawn at (its height
/// is final then: nothing moves it in the frames after); its glass image is drawn 1:1 on its tile around
/// it as soon as the slot is set (no second frame), and not at all without a slot (today's frosted look).
///
/// FALSIFIER: read another menu's slot, push the rectangle without the overlay's offset, or leave the fit
/// check out of `glass`, and this fails. (Dropping only a menu's `init` push does not: the menu's first
/// layout changes its rectangle again before the frame and the `changed` push covers it, as with the
/// floating panels; the `init` stays as the cheap belt.)
#[test]
fn the_four_menus_push_their_rectangles_in_the_frame_they_open_and_take_their_slots() {
    for (panel, image, surf) in MENUS {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        open_menu(&app, surf);
        // The frame the menu opens in: what `d_scene` reads at that frame's `BeforeRendering`.
        frame(&app);
        let d = glass_trial::d_scene(&app);
        assert_eq!(d.len(), 1, "{panel}: one surface");
        let s = d[0];
        assert_eq!(s.surf, surf);
        assert_eq!(s.surf.material(), Material::Menu, "{panel}: the menu's glass (frost x2, dim 7)");
        assert!(!s.surf.thin(), "{panel}: the panels' 11 px rim");
        assert_eq!(s.hover, 0.0, "{panel}: no look under the pointer");
        assert_eq!(s.radius, app.global::<ui::Theme>().get_radius());
        let live = rect(find(&app, panel).first().expect("the menu"));
        assert!(live.3 > 100.0, "{panel}: laid out: {live:?}");
        let pushed = (s.rect[0], s.rect[1], s.rect[2], s.rect[3]);
        assert!(near(pushed.0, live.0) && near(pushed.1, live.1) && near(pushed.2, live.2) && near(pushed.3, live.3), "{panel}: pushed {pushed:?}, drawn {live:?}");
        // Final: later frames move nothing.
        settle();
        frame(&app);
        assert_eq!(glass_trial::d_scene(&app)[0].rect, s.rect, "{panel}: the rectangle of its first frame is final");
        // No slot yet: nothing drawn.
        assert_eq!(items_with_id(&app, image).len(), 1, "{image}: mounted with Glass");
        assert!(image_of(&app, image).is_none_or(|(_, o)| o == 0.0), "{image}: no slot, nothing drawn");
        let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits");
        assert_eq!(tiles[0].params.rims[0], falcon_gpu::glass::ShapeRim::default(), "{panel}: planned with the panels' own rim");
        assert_eq!(tiles[0].params.twoway_sigma, materials().menu.twoway_sigma, "{panel}: planned in the menu's material");
        glass_trial::set_d_slots(&app, &tiles, &d);
        flush();
        let ((x, y, w, h), o) = image_of(&app, image).expect("the glass image");
        assert_eq!(o, 1.0, "{image}: drawn once its slot is set");
        let t = &tiles[0];
        assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32), "{image}: on its tile's place: {:?} vs {:?}", (x, y), t.org);
        assert!(near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "{image}: 1:1 with its tile");
        assert!(x < live.0 && y < live.1 && x + w > live.0 + live.2 && y + h > live.1 + live.3, "{image}: the tile reaches round the menu");
        // Moved (opened again elsewhere): the old tile no longer fits; nothing drawn until the next plan.
        match surf {
            Surface::PhotoMenu => app.set_ctx_x(340.0),
            Surface::TileMenu => app.set_sel_ctx_x(160.0),
            Surface::LanguageList => app.set_language_menu_x(640.0),
            _ => app.set_sort_menu_x(940.0),
        }
        flush();
        assert_eq!(image_of(&app, image).map_or(0.0, |(_, o)| o), 0.0, "{image}: a moved menu waits for its next tile");
        glass_trial::set_d_slots(&app, &tiles, &d);
        flush();
        // Another surface's slot never shows here: every slot off but the toast's.
        let other = glass_backdrop::DSurface { surf: Surface::Toast, ..s };
        glass_trial::set_d_slots(&app, &glass_backdrop::plan(&[other], 1.0, &materials(), (2048, 2048)).expect("fits"), &[other]);
        flush();
        assert_eq!(image_of(&app, image).map_or(0.0, |(_, o)| o), 0.0, "{image}: no glass without its own slot");
    }
}

/// WITH LEGACY BLUR CHOSEN THE MENUS AND THE TOAST ARE TODAY'S: no glass image is mounted, nothing registers.
///
/// FALSIFIER: mount a menu's or the toast's glass without `glass-on`, or let `d_scene` push them with
/// legacy blur, and this fails.
#[test]
fn with_blur_chosen_the_menus_and_the_toast_register_nothing() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(false);
    for (_, _, s) in MENUS {
        open_menu(&app, s);
    }
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    app.set_toast_show(true);
    frame(&app);
    assert!(crate::glass_registry::report(&app, crate::glass_registry::GlassId::Toast).rect.w > 0.0, "the toast shows");
    assert!(scene(&app).is_empty(), "nothing registers with Blur");
    for id in ["MainWindow::ctxmenu / MenuPanel::picture", "MainWindow::sctxmenu / MenuPanel::picture", "MainWindow::langmenu / MenuPanel::picture", "MainWindow::sortmenu / MenuPanel::picture", "MainWindow::glasstoast"] {
        assert_eq!(items_with_id(&app, id).len(), 0, "{id}: not mounted with Blur");
    }
}

/// THE TOAST TAKES THE MENU'S GLASS WITH THE THIN RIM, AND ITS GLASS FADES WITH IT FROM OUTSIDE ITS LAYER:
/// registered from its first frame of fading in to its last of fading out (not while hidden), at its live
/// rectangle as it slides; its image carries the card's fade as its own opacity; at rest it is drawn whole.
///
/// FALSIFIER: register the toast while hidden, give its glass a full opacity during the fade, give it the
/// panels' rim, or read its rectangle from anything but the card, and this fails.
#[test]
fn the_toast_takes_the_menus_glass_with_the_thin_rim_and_fades_with_it() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_motion_ui(true);
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    frame(&app);
    assert!(scene(&app).is_empty(), "a hidden toast is not registered");
    assert_eq!(items_with_id(&app, "MainWindow::glasstoast").len(), 1, "its glass image is always mounted with Glass");
    // Fading and sliding in.
    app.set_toast_show(true);
    frame(&app);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
    flush();
    let card = || E::find_by_element_id(&app, "MainWindow::toastcard").next().expect("the card");
    let fade = card().computed_opacity();
    assert!(fade > 0.0 && fade < 1.0, "mid-fade: {fade}");
    let d = scene(&app);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].surf, Surface::Toast);
    assert_eq!(d[0].surf.material(), Material::Menu, "the menu's glass");
    assert!(d[0].surf.thin(), "the thin rim (THIN 6)");
    let live = rect(&card());
    assert!(near(d[0].rect[0], live.0) && near(d[0].rect[1], live.1) && near(d[0].rect[2], live.2) && near(d[0].rect[3], live.3), "pushed {:?}, live {live:?}", d[0].rect);
    let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits");
    assert_eq!(tiles[0].params.rims[0], materials().pill_rim, "planned with the thin rim");
    glass_trial::set_d_slots(&app, &tiles, &d);
    flush();
    let (_, o) = image_of(&app, "MainWindow::glasstoast").expect("the toast's glass");
    assert!((o - fade).abs() < 1e-6, "the glass fades with the card: {o} against {fade}");
    // The slide moves the card: the old tile no longer fits until the next frame's plan.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(40));
    flush();
    assert_eq!(image_of(&app, "MainWindow::glasstoast").map_or(0.0, |(_, o)| o), 0.0, "a moved card waits for its next tile");
    // At rest: whole.
    settle();
    let d = scene(&app);
    let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits");
    glass_trial::set_d_slots(&app, &tiles, &d);
    flush();
    assert_eq!(image_of(&app, "MainWindow::glasstoast").expect("the toast's glass").1, 1.0, "at rest, drawn whole");
    // Fading out: still registered until the card is gone.
    app.set_toast_show(false);
    frame(&app);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
    flush();
    assert_eq!(scene(&app).len(), 1, "registered while it fades out");
    settle();
    assert!(scene(&app).is_empty(), "gone: not registered");
}

// ── Stage 5d: A/B Compare's bar and its A / B labels ──────────────────────────────────────────────────

const COMPARE: [(&str, &str, Surface); 3] = [
    ("MainWindow::pinlabel-a", "MainWindow::glassca", Surface::CompareA),
    ("MainWindow::pinlabel-b", "MainWindow::glasscb", Surface::CompareB),
    ("MainWindow::ctlbar", "MainWindow::glasscbar", Surface::CompareBar),
];

pub(crate) fn compare_app(glass: bool) -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(glass);
    // The info side closed (lane G puts it on the real backdrop in Compare; its own tests open it).
    app.set_info_open(false);
    app.set_compare(true);
    app.set_name_a("IMG_1017.JPG".into());
    app.set_name_b("IMG_1018.JPG".into());
    frame(&app);
    app
}

fn one_rect(app: &ui::MainWindow, id: &str) -> (f32, f32, f32, f32) {
    rect(find(app, id).first().unwrap_or_else(|| panic!("{id}")))
}

fn same_rect(a: [f32; 4], b: (f32, f32, f32, f32)) -> bool {
    near(a[0], b.0) && near(a[1], b.1) && near(a[2], b.2) && near(a[3], b.3)
}

/// A/B COMPARE'S BAR AND ITS LABELS ARE ONE GLASS WITH ONE BEHAVIOUR, A CORNER PILL'S (the owner, 16 November 2026:
/// "they are both small panels - make the middle part same to the smaller ones"; "revert my old decision of making it
/// always hovered; make sure they are consistent"; "I already said consistency why they are still not having the right
/// hover?"). With A/B Compare and the right pill on the glass, on the row "Under the pointer"'s Snap: the bar, the two
/// labels and the right pill have the same kind (a small panel), the same material and the same rim rule, and each
/// one's look under the pointer comes from the pointer on that piece, eased as the pill's: the pointer on it, the
/// hovered look (1); off it, the rest look (0). On the Solid step none of the four sends a hover amount (each goes
/// solid under the pointer instead).
///
/// FALSIFIER (run): the bar pushed with its hover held at 1 again: "the bar: the pointer elsewhere".
#[test]
fn the_compare_bar_and_labels_are_small_panels_like_the_corner_pill() {
    let app = compare_app(true);
    app.set_glass_pills(true);
    app.set_glass_under(2);
    app.set_info_open(true);
    app.set_info_min(true); // A/B Compare minimises the panel on entry (Q19): the right pill stands for it
    settle();
    let pieces = [
        ("the A label", "MainWindow::pinlabel-a", Surface::CompareA),
        ("the B label", "MainWindow::pinlabel-b", Surface::CompareB),
        ("the bar", "MainWindow::ctlbar", Surface::CompareBar),
        ("the right pill", "MainWindow::grpill", Surface::RightPill),
    ];
    let d = scene(&app);
    let pill = d.iter().find(|s| s.surf == Surface::RightPill).expect("the right pill on the real backdrop in A/B Compare");
    for (what, _, surf) in pieces {
        assert_eq!(surf.kind(), glass_backdrop::Kind::Small, "{what}: a small panel");
        assert_eq!(surf.material(), pill.surf.material(), "{what}: the pill's material");
        assert_eq!(surf.thin(), pill.surf.thin(), "{what}: the pill's rim rule");
    }
    let hov = |s: Surface| scene(&app).iter().find(|d| d.surf == s).map(|d| d.hover).unwrap_or(-1.0);
    for (what, id, surf) in pieces {
        let r = one_rect(&app, id);
        hover(&app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        settle();
        assert_eq!(hov(surf), 1.0, "{what}: the pointer on it: the hovered look");
        for (other, _, s) in pieces.iter().filter(|p| p.2 != surf) {
            assert_eq!(hov(*s), 0.0, "{other}: the pointer elsewhere (on {what}): the rest look");
        }
        hover(&app, 700.0, 450.0);
        settle();
        assert_eq!(hov(surf), 0.0, "{what}: the pointer gone: the rest look");
    }
    // The Solid step: each goes solid under the pointer (as the pill), no hover amount for the glass.
    app.set_glass_under(0);
    settle();
    for (what, id, surf) in pieces {
        let r = one_rect(&app, id);
        hover(&app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        settle();
        assert_eq!(hov(surf), 0.0, "{what}: Solid: no hover amount");
    }
}

/// A/B COMPARE'S THREE PIECES TAKE THE THIN GLASS: the A label, the B label and the bar, in the stage's paint
/// order, each at the rectangle it is drawn at, with the thin rim; all three in the pills' material, at rest
/// with the pointer away (since 16 November 2026: AB6 reverted, see the row above); the bar carries the ADAPTIVE, HELD BACK fill under Fit and Center (level 0.30, cap
/// 75 %, the buttons' own 8 px corner), with none under Fit while its face is solid; each image is drawn 1:1
/// on its tile once its slot is set, a muted label's glass dims with it, and a resized stage (the bar
/// re-centred) waits for the next plan.
///
/// FALSIFIER: give a label the menu's material, any piece the panels' rim, the bar the pills' material or no
/// hover amount, push the bar's fill in stage px, read another piece's slot, leave the fit check out of a
/// piece's `glass`, or draw a muted label's glass at full strength, and this fails.
#[test]
fn the_compare_pieces_take_the_thin_glass_with_the_held_back_fill() {
    let app = compare_app(true);
    let d = glass_trial::d_scene(&app);
    assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), [Surface::CompareA, Surface::CompareB, Surface::CompareBar]);
    for (k, (id, _, surf)) in COMPARE.iter().enumerate() {
        let s = d[k];
        assert_eq!(s.surf, *surf);
        assert!(s.surf.thin(), "{id}: THIN 6");
        // 16 November 2026 (small panels; AB6 reverted): all three in the pills' glass, at rest with the pointer away.
        assert_eq!(s.surf.material(), Material::Pills, "{id}: the pills' glass (dim 3)");
        assert_eq!(s.hover, 0.0, "{id}: the pointer away: the rest look");
        assert!(same_rect(s.rect, one_rect(&app, id)), "{id}: pushed {:?}, drawn {:?}", s.rect, one_rect(&app, id));
    }
    assert!(d[0].backing.is_none() && d[1].backing.is_none(), "no fill on the labels");
    let glass_backdrop::Backing { rects, radius, level } = d[2].backing.expect("the bar's fill");
    assert_eq!(level, [glass_backdrop::BACKING_LEVEL; 2], "the bar's own level");
    assert!(same_rect(rects[0], one_rect(&app, "MainWindow::cmpbadge")), "under Fit: {:?}", rects[0]);
    assert!(same_rect(rects[1], one_rect(&app, "MainWindow::cmpcenter")), "under Center: {:?}", rects[1]);
    assert_eq!(radius, app.global::<ui::Theme>().get_radius_ctrl(), "the buttons' own corner (8 px, unchanged)");
    let m = materials();
    let tiles = glass_backdrop::plan(&d, 1.0, &m, (2048, 2048)).expect("fits");
    for t in &tiles {
        assert_eq!(t.params.rims[0], m.pill_rim, "{:?}: planned with the thin rim", t.surf);
        assert_eq!(t.params.twoway_sigma, m.pills.twoway_sigma, "{:?}: in its material", t.surf);
    }
    let b = tiles[2].params.backings[0];
    assert_eq!(b.v, [glass_backdrop::BACKING_LEVEL; 2]);
    assert_eq!(glass_backdrop::BACKING_LEVEL, 0.30, "level 0.30");
    assert_eq!(b.cap, 0.75, "never past 75 %");
    assert_eq!(b.rects, rects, "at scale 1, the window px as pushed");
    assert_eq!(tiles[0].params.backings[0].cap, 0.0, "no fill on a label");
    // The slots: each image 1:1 on its own tile.
    glass_trial::set_d_slots(&app, &tiles, &d);
    flush();
    for (k, (id, image, _)) in COMPARE.iter().enumerate() {
        let ((x, y, w, h), o) = image_of(&app, image).unwrap_or_else(|| panic!("{image}"));
        let t = &tiles[k];
        assert_eq!(o, 1.0, "{image}: drawn");
        assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "{image}: on its own tile");
        let r = one_rect(&app, id);
        assert!(x < r.0 && y < r.1 && x + w > r.0 + r.2 && y + h > r.1 + r.3, "{image}: round its piece");
    }
    // A label whose half is loading dims to 45 %: its glass with it.
    app.set_cmp_loading_a(true);
    settle();
    let la = E::find_by_element_id(&app, "MainWindow::pinlabel-a").next().expect("A").computed_opacity();
    let (_, o) = image_of(&app, "MainWindow::glassca").expect("A's glass");
    assert!((la - 0.45).abs() < 1e-3 && (o - la).abs() < 1e-6, "the glass dims with the label: {o} against {la}");
    // A sharp 1:1 fills Fit's face: no fill under it.
    app.set_cmp_zoom_pct(100);
    app.set_cmp_zoom_pct_valid(true);
    app.set_cmp_detail_live(true);
    flush();
    let bar = glass_trial::d_scene(&app)[2];
    assert_eq!(bar.backing.expect("the fill").rects[0][2], 0.0, "no fill under a solid Fit");
    // A narrower window re-centres the bar: its old tile no longer fits.
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    flush();
    assert_eq!(image_of(&app, "MainWindow::glasscbar").map_or(0.0, |(_, o)| o), 0.0, "a moved bar waits for its next tile");
}

// (16 November 2026: the row that held the bar at the hovered floating EXIF panel's glass, AB6, is gone with AB6; the
// bar and the labels are small panels now: `the_compare_bar_and_labels_are_small_panels_like_the_corner_pill`.)

/// UNDER THE POINTER A COMPARE LABEL DOES WHAT A CORNER PILL DOES (16 November 2026, small panels): on the glass at
/// the row "Under the pointer"'s Solid step its solid face fades in, on Snap it keeps its glass (the glass's own look
/// under the pointer); with legacy blur it goes solid as today.
///
/// FALSIFIER: leave the labels' `solid-hover` at `!glass-on`, and the Solid step fails.
#[test]
fn a_compare_label_goes_solid_under_the_pointer_as_a_corner_pill() {
    for (glass, under) in [(true, 0), (true, 2), (false, 0)] {
        let app = compare_app(glass);
        app.set_glass_under(under);
        if glass {
            let d = glass_trial::d_scene(&app);
            glass_trial::set_d_slots(&app, &glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits"), &d);
            flush();
        }
        let r = one_rect(&app, "MainWindow::pinlabel-b");
        hover(&app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        settle();
        let solid: Vec<f32> = E::find_by_element_id(&app, "GlassPanel::solid")
            .filter(|e| {
                let s = rect(e);
                near(s.0, r.0) && near(s.1, r.1)
            })
            .map(|e| e.computed_opacity())
            .collect();
        assert_eq!(solid.len(), 1, "glass {glass}: the label's solid face");
        assert_eq!(solid[0], if glass && under != 0 { 0.0 } else { 1.0 }, "glass {glass}, under {under}: the face under the pointer");
    }
}

/// WITH LEGACY BLUR A/B COMPARE'S BAR STAYS FROSTED UNDER THE POINTER, AS IN THE RELEASED APP (the owner, 17 November 2026:
/// "I did not ask you to make it solid, why are you making it solid?"): with the pointer on the bar's background its
/// solid face stays at 0, with legacy blur and with the new glass in a frame without the bar's glass. With its glass drawn, on the row
/// "Under the pointer"'s Solid step, the face fades in (a corner pill's look, unchanged).
///
/// FALSIFIER (run): the bar's `hot` the real pointer whatever its glass, with GlassPanel's `frost-holds` left at false
/// (the form of 16 November 2026): "Blur: the bar's solid face under the pointer".
#[test]
fn with_blur_the_compare_bar_stays_frosted_under_the_pointer() {
    for (what, glass, drawn) in [("Blur", false, false), ("Glass, a frame without the bar's glass", true, false), ("Glass, on its glass, Solid", true, true)] {
        let app = compare_app(glass);
        app.set_glass_under(0);
        if drawn {
            let d = glass_trial::d_scene(&app);
            glass_trial::set_d_slots(&app, &glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits"), &d);
            flush();
        }
        let r = one_rect(&app, "MainWindow::ctlbar");
        hover(&app, r.0 + 3.0, r.1 + r.3 / 2.0); // the bar's own background, left of its first control
        settle();
        let solid: Vec<f32> = E::find_by_element_id(&app, "GlassPanel::solid")
            .filter(|e| {
                let s = rect(e);
                near(s.0, r.0) && near(s.1, r.1) && near(s.2, r.2)
            })
            .map(|e| e.computed_opacity())
            .collect();
        assert_eq!(solid.len(), 1, "{what}: the bar's solid face");
        assert_eq!(solid[0], if drawn { 1.0 } else { 0.0 }, "{what}: the bar's solid face under the pointer");
    }
}

/// WITH LEGACY BLUR CHOSEN A/B COMPARE IS TODAY'S: nothing registers, no glass image is mounted.
///
/// FALSIFIER: mount a piece's glass without `glass-on`, or let `d_scene` push Compare with legacy blur, and this
/// fails.
#[test]
fn with_blur_chosen_compare_registers_nothing() {
    let app = compare_app(false);
    assert!(scene(&app).is_empty());
    for (_, image, _) in COMPARE {
        assert_eq!(items_with_id(&app, image).len(), 0, "{image}: not mounted with Blur");
    }
}

/// THE BAR'S FILL MOVES WITH THE BAR: when Slint draws a tile's piece a few whole device pixels from where
/// it was planned, the fill under Fit and Center moves with it; a button of no size stays without a fill.
///
/// FALSIFIER: leave the fill where it was planned (`params_in_frame` returning the tile's own values), and
/// this fails.
#[test]
fn the_bars_fill_moves_with_the_bar_in_the_frame() {
    let bar = glass_backdrop::DSurface {
        surf: Surface::CompareBar,
        rect: [400.0, 52.0, 420.0, 34.0],
        radius: 12.0,
        hover: 0.0,
        light: None,
        backing: Some(glass_backdrop::Backing {
            rects: [[407.0, 59.0, 116.0, 20.0], [531.0, 59.0, 0.0, 0.0]],
            radius: 8.0,
            level: [glass_backdrop::BACKING_LEVEL; 2],
        }),
        hole: None,
    };
    let t = glass_backdrop::plan(&[bar], 1.5, &glass_trial::materials_for(&TrialValues::default(), 1.5, falcon_gpu::glass::GLASS_TINT), (4096, 4096))
        .expect("fits")
        .remove(0);
    let moved = falcon_gpu::glass::GlassShape { x: t.shape.x + 3.0, y: t.shape.y - 2.0, ..t.shape };
    let p = glass_backdrop::params_in_frame(&t, &moved);
    let r = t.params.backings[0].rects;
    assert_eq!(p.backings[0].rects[0], [r[0][0] + 3.0, r[0][1] - 2.0, r[0][2], r[0][3]], "Fit's fill moves with the bar");
    assert_eq!([p.backings[0].rects[1][2], p.backings[0].rects[1][3]], [0.0, 0.0], "a button of no size: still no fill");
    assert_eq!(r[0], [407.0 * 1.5, 59.0 * 1.5, 116.0 * 1.5, 20.0 * 1.5], "planned in device px");
}

// ── A photo with no RAW shows its file type (the owner, 12 November, 20:56) ───────────────────────────

/// Whether a label with this text lies inside `r` (window logical px).
fn label_in(app: &ui::MainWindow, text: &str, r: (f32, f32, f32, f32)) -> bool {
    E::find_by_accessible_label(app, text).map(|e| rect(&e)).any(|b| {
        let (cx, cy) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
        cx >= r.0 && cx <= r.0 + r.2 && cy >= r.1 && cy <= r.1 + r.3
    })
}

/// A PHOTO WITH NO RAW SHOWS ITS FILE TYPE. The owner: "for photos without a raw it should simply show its
/// file type in a small rounded rectangle". In the left glass pill: the switch's own frame (the same
/// `SegPill`, so the same 26 px height, radius, fill and border) around the file type alone, narrower,
/// not clickable, the pill following it; in the fullscreen line: the file type alone, as the chosen word,
/// without the underline, at full opacity. A RAW brings the switch back in both. With legacy blur today's panel
/// keeps its "no RAW for this shot".
///
/// FALSIFIER: keep the two-cell switch (or the RAW cell) with no RAW, let the box take a press, keep the
/// underline or the old 45 % on the line, or let the box reach a shot with a RAW, and this fails.
#[test]
fn a_photo_with_no_raw_shows_its_file_type_in_the_pill_and_the_line() {
    use std::cell::RefCell;
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("TIFF".into());
    app.set_cur_has_raw(true);
    frame(&app);
    assert!(app.get_lpill_mounted(), "the left pill shows");
    let sw = E::find_by_element_id(&app, "MainWindow::lpseg").next().expect("the switch");
    let sw_r = rect(&sw);
    let w_with = app.get_lpill_w();
    assert!(label_in(&app, "TIFF", sw_r) && label_in(&app, "RAW", sw_r), "with a RAW: the switch");
    let raw: Rc<RefCell<Vec<bool>>> = Rc::default();
    let r = raw.clone();
    app.on_set_raw(move |v| r.borrow_mut().push(v));
    click(&app, sw_r.0 + sw_r.2 * 0.75, sw_r.1 + sw_r.3 / 2.0);
    assert_eq!(*raw.borrow(), vec![true], "with a RAW the switch takes its press");
    raw.borrow_mut().clear();
    // No RAW: the box.
    app.set_cur_has_raw(false);
    frame(&app);
    let bx = E::find_by_element_id(&app, "MainWindow::lpseg").next().expect("the box");
    let bx_r = rect(&bx);
    let pill = rect(&E::find_by_element_id(&app, "MainWindow::glpill").next().expect("the pill"));
    assert_eq!(bx.type_name().as_deref(), Some("SegPill"), "the switch's own frame");
    assert!(near(bx_r.3, 26.0) && near(bx_r.3, sw_r.3), "the switch's height");
    assert!(label_in(&app, "TIFF", bx_r), "the file type in the box");
    assert!(!label_in(&app, "RAW", pill), "no RAW cell anywhere in the pill");
    assert!(bx_r.2 < sw_r.2 - 20.0, "the box hugs its one label: {} against the switch's {}", bx_r.2, sw_r.2);
    assert!(near(w_with - app.get_lpill_w(), sw_r.2 - bx_r.2), "the pill narrows by the difference (its measured width)");
    click(&app, bx_r.0 + bx_r.2 / 2.0, bx_r.1 + bx_r.3 / 2.0);
    assert!(raw.borrow().is_empty(), "the box takes no press");
    // The fullscreen line (pinned up, so its left end shows).
    app.set_glass_line_pin(true);
    app.set_immersive(true);
    frame(&app);
    let seg = E::find_by_element_id(&app, "MainWindow::fsseg").next().expect("the line's switch");
    let seg_r = rect(&seg);
    assert!(label_in(&app, "TIFF", seg_r) && !label_in(&app, "RAW", seg_r), "the file type alone on the line");
    assert_eq!(E::find_by_element_id(&app, "SegUnderline::uline").count(), 0, "no underline");
    assert!((seg.computed_opacity() - 1.0).abs() < 1e-6, "full opacity, not 45 %: {}", seg.computed_opacity());
    app.set_cur_has_raw(true);
    frame(&app);
    let seg_r = rect(&E::find_by_element_id(&app, "MainWindow::fsseg").next().expect("the line's switch"));
    assert!(label_in(&app, "RAW", seg_r), "a RAW: the switch is back");
    assert_eq!(E::find_by_element_id(&app, "SegUnderline::uline").count(), 1, "with its underline");
    // Legacy blur: today's panel, its "no RAW for this shot".
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("TIFF".into());
    app.set_cur_has_raw(false);
    frame(&app);
    assert_eq!(E::find_by_accessible_label(&app, "no RAW for this shot").count(), 1, "Blur keeps today's words");
}

// ── Closing step: the old blur pauses while nothing shows it ──────────────────────────────────────────

/// Every panel and menu closed, so only what a row opens samples the frost.
fn all_closed(app: &ui::MainWindow) {
    for f in [ui::MainWindow::set_info_open, ui::MainWindow::set_info_min, ui::MainWindow::set_raw_open, ui::MainWindow::set_raw_min] {
        f(app, false);
    }
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_revealed(false);
    app.set_chip_revealed(false);
    app.set_raw_revealed(false);
    app.set_float_exif(Rc::new(slint::VecModel::<ui::FloatExifPanel>::default()).into());
    for f in [ui::MainWindow::set_ctx_open, ui::MainWindow::set_sel_ctx_open, ui::MainWindow::set_sort_open, ui::MainWindow::set_language_menu_open, ui::MainWindow::set_settings_open] {
        f(app, false);
    }
}

/// THE OLD BLUR'S GATE (`blur-sampler-mounted`, which `window_glass::step_blur_backdrop` obeys): with legacy blur exactly
/// today's (a surface that reads the frost is shown), the Language list included; with the new glass only while one
/// of those surfaces is drawn without its glass (`glass-legacy-shown`, decided by each frame), or while
/// Settings, where the material is switched, is open.
///
/// FALSIFIER: drop `|| root.language-menu-open` and the Language rows fail; drop the new glass's term (today's
/// gate) and "every surface drawn as glass" fails; drop `glass-legacy-shown` from it and "one surface without
/// its glass" fails; drop `settings-open` and the Settings row fails; let the new glass's term open the gate with
/// no sampler shown and "nothing shown" fails; let it apply with legacy blur and the legacy blur rows fail.
#[test]
fn the_old_blur_runs_only_while_a_surface_shows_its_frost() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    let gate = || app.get_blur_sampler_mounted();
    all_closed(&app);

    // Legacy blur: today's gate, whatever the glass's flag says.
    app.set_glass_on(false);
    app.set_glass_legacy_shown(false);
    assert!(!gate(), "Blur, nothing shown: nothing built");
    for (what, s) in [("the photo menu", Surface::PhotoMenu), ("the Sort menu", Surface::SortMenu), ("the Language list", Surface::LanguageList)] {
        open_menu(&app, s);
        assert!(gate(), "Blur: {what} reads the frost, so the frost is built");
        all_closed(&app);
        assert!(!gate(), "Blur: {what} closed, the gate shuts");
    }
    app.set_info_open(true);
    assert!(gate(), "Blur: the docked EXIF panel reads the frost");
    all_closed(&app);

    // The new glass, every shown surface drawn as glass: the old blur pauses.
    app.set_glass_on(true);
    for (what, s) in [("the photo menu", Surface::PhotoMenu), ("the Sort menu", Surface::SortMenu), ("the Language list", Surface::LanguageList)] {
        open_menu(&app, s);
        app.set_glass_legacy_shown(false);
        assert!(!gate(), "Glass, {what} drawn as glass: nothing built");
        // One surface without its glass: the frost is built for it.
        app.set_glass_legacy_shown(true);
        assert!(gate(), "Glass, a surface without its glass over {what}: the frost is built");
        all_closed(&app);
        assert!(!gate(), "Glass: {what} closed, nothing shown, nothing built");
    }
    app.set_raw_open(true);
    app.set_info_open(true);
    app.set_glass_legacy_shown(false);
    assert!(!gate(), "Glass: the pills and the panel drawn as glass build nothing");
    app.set_glass_legacy_shown(true);
    assert!(gate(), "Glass: a pill without its glass (the first frames at launch) builds the frost");
    // Settings open: the frost is kept current for a switch to legacy blur.
    app.set_glass_legacy_shown(false);
    app.set_settings_open(true);
    assert!(gate(), "Glass with Settings open: the frost is ready for a switch to Blur");
    all_closed(&app);
    app.set_settings_open(true);
    assert!(!gate(), "…but only while something that reads it is shown");
}

/// WHICH REAL-BACKDROP SURFACES SHOW THE LEGACY FROST THIS FRAME: those shown (`d_scene`) without a planned
/// tile, except the notification toast, which without its glass is today's solid card.
///
/// FALSIFIER: count the toast, ignore the tiles, or answer for surfaces not shown, and this fails.
#[test]
fn a_surface_shown_without_its_tile_shows_the_frost_and_the_toast_never_does() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    all_closed(&app);
    assert!(!glass_trial::d_legacy_frost(&scene(&app), &[]), "nothing shown, no frost");
    open_menu(&app, Surface::LanguageList);
    panels(&app, &[(100.0, 120.0)]);
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    app.set_toast_show(true);
    let d = scene(&app);
    assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), [Surface::Toast, Surface::FloatExif(0), Surface::LanguageList]);
    let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits");
    assert!(!glass_trial::d_legacy_frost(&d, &tiles), "every surface drawn as glass");
    for gone in [Surface::FloatExif(0), Surface::LanguageList] {
        let some: Vec<_> = tiles.iter().filter(|t| t.surf != gone).cloned().collect();
        assert!(glass_trial::d_legacy_frost(&d, &some), "{gone:?} without its tile shows the frost");
    }
    let no_toast: Vec<_> = tiles.iter().filter(|t| t.surf != Surface::Toast).cloned().collect();
    assert!(!glass_trial::d_legacy_frost(&d, &no_toast), "the toast without its glass is a solid card: no frost");
    assert!(glass_trial::d_legacy_frost(&d, &[]), "no tile at all (an unreadable frame): the frost");
}

/// A PAUSE FORGETS THE FROST, WITH THE NEW GLASS ONLY: the gate shut with the new glass empties the full canvas and the menu
/// crop and takes the crop's readiness, and a canvas still in flight from before the pause is not shown when
/// it lands; with legacy blur both pictures stay and a late canvas shows, as before. An open gate touches nothing.
///
/// FALSIFIER: keep either picture or the crop's readiness at a pause with the new glass, clear them with legacy blur, let a
/// canvas invalidated in flight land with the new glass, or drop one with legacy blur, and this fails.
#[test]
fn a_pause_forgets_the_frost_with_glass_and_blur_keeps_it() {
    use crate::tick::{BackdropKey, BlurKey};
    use crate::window_glass::blur_backdrop_wanted;
    use std::cell::RefCell;
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    all_closed(&app);
    let picture = || slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 4));
    let fill = || {
        app.set_blur_backdrop(picture());
        app.set_menu_backdrop(picture());
        app.set_menu_blur_ready(true);
    };
    let held = || (app.get_blur_backdrop().size().width > 0, app.get_menu_backdrop().size().width > 0, app.get_menu_blur_ready());
    let k = BlurKey { scene: 7, cm: 1 };
    let key = RefCell::new(BackdropKey { shown: Some(k), pending: Some(k) });

    // The new glass, the photo menu drawn as glass: paused, and the pictures forgotten.
    app.set_glass_on(true);
    open_menu(&app, Surface::PhotoMenu);
    app.set_glass_legacy_shown(false);
    fill();
    assert!(!blur_backdrop_wanted(&app, &key), "paused");
    assert!(key.borrow().shown.is_none() && key.borrow().pending.is_none(), "the key is cleared, as before");
    assert_eq!(held(), (false, false, false), "Glass: nothing of an older scene is kept");
    assert!(!key.borrow().lands(true), "Glass: a canvas from before the pause is dropped when it lands");
    // The surface falls back: the gate opens and nothing is touched.
    app.set_glass_legacy_shown(true);
    fill();
    assert!(blur_backdrop_wanted(&app, &key));
    assert_eq!(held(), (true, true, true), "an open gate touches nothing");
    key.borrow_mut().pending = Some(k);
    assert!(key.borrow().lands(true), "Glass: the canvas composed for the fallback lands");

    // Legacy blur: the gate shut keeps both pictures (today's), and a late canvas still shows.
    app.set_glass_on(false);
    all_closed(&app);
    fill();
    assert!(!blur_backdrop_wanted(&app, &key));
    assert!(key.borrow().pending.is_none());
    assert_eq!(held(), (true, true, true), "Blur: today's, the pictures stay");
    assert!(key.borrow().lands(false), "Blur: a canvas invalidated in flight still shows, as today");
}

// ── Lane G, G1: the opened panel's Full view on the floating EXIF panels' dark glass ──────────────────

/// The docked info panel opened in `view` (0 Simple, 1 Standard, 2 Full) with `n` EXIF rows.
pub(crate) fn open_info(app: &ui::MainWindow, view: i32, n: usize) {
    let rows: Vec<ui::ExifRow> = (0..n).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
    app.set_exif_rows(Rc::new(slint::VecModel::from(rows)).into());
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(view);
    frame(app);
}

/// The opacity of the solid face of the `GlassPanel` drawn at `r` (its top-left and size).
fn solid_face(app: &ui::MainWindow, r: (f32, f32, f32, f32)) -> f32 {
    let faces: Vec<f32> = E::find_by_element_id(app, "GlassPanel::solid")
        .filter(|e| {
            let s = rect(e);
            near(s.0, r.0) && near(s.1, r.1) && near(s.2, r.2) && near(s.3, r.3)
        })
        .map(|e| e.computed_opacity())
        .collect();
    assert_eq!(faces.len(), 1, "one solid face at {r:?}");
    faces[0]
}

/// Plans this frame's real-backdrop surfaces at scale 1 and hands them their slots, as a frame does.
fn plan_frame(app: &ui::MainWindow) -> (Vec<glass_backdrop::DSurface>, Vec<glass_backdrop::Tile>) {
    let d = scene(app);
    let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (4096, 4096)).expect("fits");
    glass_trial::set_d_slots(app, &tiles, &d);
    flush();
    (d, tiles)
}

/// THE FULL VIEW TAKES THE FLOATING EXIF PANELS' GLASS FROM THE REAL BACKDROP: registered at the panel's drawn
/// rectangle (window px) in the info panel's own glass (the medium panel, 16 November 2026), held at its look under the
/// pointer, on every platform, with the panels' 11 px rim; since A9 (the owner's
/// "version 1") with the normal view's darker patch under Flag and Reject; the scene model leaves it out; its image is drawn 1:1 on its own tile once its slot is
/// set and not before; at rest on the glass it is never solid, and a frame without its glass shows today's
/// solid surface; its list ends as the floating panel's does on the glass (no fade).
///
/// FALSIFIER: leave the Full view in the scene model (`scene_panels_mounted`), register it in the panels'
/// material, read the scene model's slot in its `glass`, drop `solid-rest` (a frame without the glass shows
/// the frost), leave `hot` forced in Full with the new glass, or keep the list's fade, and this fails.
#[test]
fn the_full_view_takes_the_floating_panels_glass_from_the_real_backdrop() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    open_info(&app, 2, 8);
    assert!(app.get_info_panel_mounted() && app.get_info_d(), "the Full view is the real backdrop's");
    let live = one_rect(&app, "MainWindow::exifpanel");
    let d = scene(&app);
    assert_eq!(d.len(), 1, "one surface: {:?}", d.iter().map(|s| s.surf).collect::<Vec<_>>());
    let s = d[0];
    assert_eq!(s.surf, Surface::InfoFull);
    // 16 November 2026 (the medium panel): the normal info panel's glass, held at its look under the pointer, on every
    // platform (7 December 2026, the owner: "the mac must have consistent looks to the windows version").
    assert_eq!(s.surf.material(), Material::Panel, "the medium panel: the info panel's own glass");
    assert!(!s.surf.thin(), "the panels' 11 px rim");
    assert!(same_rect(s.rect, live), "pushed {:?}, drawn {live:?}", s.rect);
    assert_eq!(s.radius, app.global::<ui::Theme>().get_radius());
    assert_eq!(s.hover, 1.0, "held at the normal view's look under the pointer");
    // A9 (the owner's "version 1"): the Full view's row is the normal view's: the darker patch under Flag and Reject.
    has_the_panels_backing(&app, &s);
    assert!(!glass_trial::scene_panels_mounted(&app)[0], "the scene model leaves it out (no double glass)");
    // No slot yet: no glass drawn, and the panel is today's solid surface.
    assert_eq!(items_with_id(&app, "MainWindow::glassdinfo").len(), 1, "its glass image is mounted with Glass");
    assert!(image_of(&app, "MainWindow::glassdinfo").is_none_or(|(_, o)| o == 0.0), "no slot: nothing drawn");
    settle();
    assert_eq!(solid_face(&app, live), 1.0, "a frame without its glass: today's solid surface");
    // Its slot: drawn 1:1 on its own tile, round the panel.
    let (_, tiles) = plan_frame(&app);
    let t = &tiles[0];
    assert_eq!(t.params.hover[0], 1.0, "planned at the normal view's look under the pointer (the medium panel)");
    assert_eq!(t.params.rims[0], falcon_gpu::glass::ShapeRim::default(), "planned with the panels' own rim");
    // A9 (the owner's "version 1"): the normal view's darker patch, and no light at rest
    assert_eq!((t.params.backings[0].cap, t.params.lights[0].strength), (falcon_gpu::glass::BACKING_CAP, 0.0), "the patch, no light at rest");
    let ((x, y, w, h), o) = image_of(&app, "MainWindow::glassdinfo").expect("the glass image");
    assert_eq!(o, 1.0, "drawn once its slot is set");
    assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "1:1 on its tile");
    assert!(x < live.0 && y < live.1 && x + w > live.0 + live.2 && y + h > live.1 + live.3, "the tile reaches round the panel");
    settle();
    assert_eq!(solid_face(&app, live), 0.0, "at rest on the glass: never solid");
    // The list ends as the floating panel's on the glass: no dark fade.
    assert_eq!(E::find_by_element_id(&app, "ExifRowsView::exfade").count(), 0, "no fade on the glass");
}

/// UNDER THE POINTER THE FULL VIEW FOLLOWS THE ROW AS THE FLOATING EXIF PANELS DO: on SNAP the real pointer
/// decides (at rest nothing, on the list and on its scroll bar the panel is under the pointer, its amount
/// reaching the real backdrop), never solid; on Solid it goes solid under the pointer.
///
/// FALSIFIER: keep `hot` forced in the Full view with the new glass (at rest it counts as hovered), leave the scroll
/// bar out of `hot` (the bar drops the panel out of its hovered look), or keep the Full view solid whatever
/// the row (`info-solid-hover`), and this fails.
#[test]
fn under_the_pointer_the_full_view_follows_the_row_as_the_floating_panels_do() {
    let app = boot(1400.0, 700.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_glass_under(2); // Snap
    open_info(&app, 2, 60);
    plan_frame(&app);
    hover(&app, 10.0, 300.0);
    settle();
    let live = one_rect(&app, "MainWindow::exifpanel");
    assert_eq!(glass_registry::report(&app, GlassId::Info).hover, 0.0, "at rest: not under the pointer");
    let list = one_rect(&app, "ExifRowsView::exflick");
    hover(&app, list.0 + 30.0, list.1 + list.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::Info).hover, 1.0, "on the list: under the pointer");
    assert_eq!(scene(&app)[0].hover, 1.0, "the amount reaches the real backdrop");
    plan_frame(&app);
    settle();
    assert_eq!(solid_face(&app, live), 0.0, "SNAP: never solid");
    let bar = E::find_by_element_type_name(&app, "MiniVBar")
        .map(|e| rect(&e))
        .find(|b| b.0 > live.0 && b.0 < live.0 + live.2)
        .expect("the list overflows: its scroll bar shows");
    hover(&app, bar.0 + bar.2 / 2.0, bar.1 + bar.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::Info).hover, 1.0, "on the scroll bar: still under the pointer");
    hover(&app, 10.0, 300.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::Info).hover, 0.0, "off the panel");
    // Solid: opaque under the pointer, glass at rest.
    app.set_glass_under(0);
    flush();
    settle();
    assert_eq!(solid_face(&app, live), 0.0, "Solid, at rest: the glass");
    hover(&app, list.0 + 30.0, list.1 + list.3 / 2.0);
    settle();
    assert_eq!(solid_face(&app, live), 1.0, "Solid, under the pointer: solid");
}

/// WITH LEGACY BLUR CHOSEN THE FULL VIEW IS TODAY'S: nothing registers, no real-backdrop image is mounted, it is
/// solid at rest and its list keeps its fade.
///
/// FALSIFIER: register the Full view with legacy blur, mount its glass image without `glass-on`, or let the real
/// pointer decide `hot` with legacy blur, and this fails.
#[test]
fn with_blur_chosen_the_full_view_is_todays_solid_panel() {
    let app = boot(1400.0, 700.0);
    app.set_empty_state(false);
    app.set_glass_on(false);
    open_info(&app, 2, 60);
    assert!(!app.get_info_d());
    assert!(scene(&app).is_empty(), "nothing registers with Blur");
    assert_eq!(items_with_id(&app, "MainWindow::glassdinfo").len(), 0, "no real-backdrop image with Blur");
    hover(&app, 10.0, 300.0);
    settle();
    assert_eq!(solid_face(&app, one_rect(&app, "MainWindow::exifpanel")), 1.0, "solid at rest, as today");
    assert_eq!(E::find_by_element_id(&app, "ExifRowsView::exfade").count(), 1, "today's fade");
}

/// CHANGING BETWEEN STANDARD AND FULL DOES NOT FLASH: in the frame the view changes, exactly one of the two
/// glasses is planned for the panel, at its live rectangle of that frame (its new height): Standard -> Full
/// the real backdrop's (the scene model leaves the panel out), Full -> Standard the scene model's (the real
/// backdrop registers nothing and its image shows nothing).
///
/// FALSIFIER: let either side keep the panel after the change, or push the rectangle late (a frame behind
/// the height), and this fails.
#[test]
fn the_view_change_hands_the_panel_from_one_glass_to_the_other_in_its_frame() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    open_info(&app, 1, 8);
    let standard = one_rect(&app, "MainWindow::exifpanel");
    assert!(scene(&app).is_empty() && glass_trial::scene_panels_mounted(&app)[0], "Standard: the scene model's");
    let g = stage_rect(&app, GlassId::Info.index());
    assert!(near(g.y, standard.1 - app.get_content_top()) && near(g.h, standard.3), "Standard: its rectangle pushed for the scene model");
    // "…": Full, in the next frame.
    app.set_info_view(2);
    let d = scene(&app);
    let full = one_rect(&app, "MainWindow::exifpanel");
    assert!((full.3 - standard.3).abs() > 1.0, "the height changes with the view: {standard:?} -> {full:?}");
    assert_eq!(d.len(), 1);
    assert!(same_rect(d[0].rect, full), "Full: planned at the live rectangle of the frame it changes in: {:?} vs {full:?}", d[0].rect);
    assert!(!glass_trial::scene_panels_mounted(&app)[0], "the scene model lets go in the same frame");
    plan_frame(&app);
    assert_eq!(image_of(&app, "MainWindow::glassdinfo").expect("drawn").1, 1.0);
    // "…" again: Standard.
    app.set_info_view(1);
    let d = scene(&app);
    assert!(d.is_empty(), "Standard: the real backdrop lets go in the same frame");
    assert!(glass_trial::scene_panels_mounted(&app)[0], "the scene model takes it back");
    let g = stage_rect(&app, GlassId::Info.index());
    let back = one_rect(&app, "MainWindow::exifpanel");
    assert!(near(g.y, back.1 - app.get_content_top()) && near(g.h, back.3), "its live rectangle is pushed for the scene model in that frame");
    assert!(image_of(&app, "MainWindow::glassdinfo").is_none_or(|(_, o)| o == 0.0), "the real backdrop's image shows nothing");
}

// ── Lane G, G2: the info side in A/B Compare on the new design and glass ──────────────────────────────

/// A stage rectangle (as the panels push them) in window px.
fn win_px(app: &ui::MainWindow, g: ui::GlassRect) -> [f32; 4] {
    [g.x + app.get_stage_x(), g.y + app.get_content_top(), g.w, g.h]
}

/// The surfaces after Compare's three pieces.
fn info_side(d: &[glass_backdrop::DSurface]) -> Vec<glass_backdrop::DSurface> {
    assert_eq!(d.iter().take(3).map(|s| s.surf).collect::<Vec<_>>(), [Surface::CompareA, Surface::CompareB, Surface::CompareBar], "Compare's pieces first");
    d[3..].to_vec()
}

/// The opened panel's backing as the scene model would draw it (window px), checked on a surface.
fn has_the_panels_backing(app: &ui::MainWindow, s: &glass_backdrop::DSurface) {
    let b = s.backing.expect("the held-back fill under Flag and Reject");
    assert_eq!(b.rects, [win_px(app, app.get_glass_back_flag()), win_px(app, app.get_glass_back_rej())], "under Flag and Reject, window px");
    assert_eq!((b.radius, b.level), (glass_trial::BUTTON_RADIUS, falcon_gpu::glass::BACKING_V), "the scene model's radius and levels");
}

/// IN A/B COMPARE WITH "PILLS" THE RIGHT PILL STANDS FOR THE "i" BUTTON AND THE SMALL PANEL, ON THE REAL
/// BACKDROP: mounted (minimised, and in the Simple view) with no stub, no left pill and no develop panel;
/// registered after Compare's pieces at its drawn rectangle in the pills' thin glass; its image 1:1 on its
/// tile; the scene model idle, so nothing shows the old look. As in the normal view: under the pointer it
/// extends and its amount reaches the real backdrop; its three dots open the glass panel (Standard, with
/// the held-back fill under Flag and Reject); the panel's minus and the i key bring the pill back.
///
/// FALSIFIER: keep `!root.compare` in `pills-on` (today's stub), mount the left pill in Compare, leave the
/// pill in the scene model (`scene_panels_mounted`), give it the panels' rim, read the scene model's slot
/// in its `glass`, leave the opened panel's backing out of `d_scene`, or keep the i key's `!compare`, and
/// this fails.
#[test]
fn in_compare_the_right_pill_stands_for_the_stub_and_the_small_panel_on_the_real_backdrop() {
    let app = compare_app(true);
    app.set_glass_pills(true);
    app.set_glass_under(2); // Snap
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_info_open(true);
    app.set_info_min(true); // A/B Compare minimises the panel on entry (Q19)
    frame(&app);
    assert!(app.get_rpill_mounted() && !app.get_info_stub_mounted() && !app.get_info_panel_mounted(), "the right pill, no stub");
    assert!(!app.get_lpill_mounted() && !app.get_raw_panel_mounted() && !app.get_raw_stub_mounted(), "no left pill, no develop panel");
    assert!(glass_trial::scene_panels_mounted(&app).iter().all(|m| !m), "the scene model is idle in Compare");
    let d = scene(&app);
    let side = info_side(&d);
    assert_eq!(side.len(), 1);
    let p = side[0];
    assert_eq!(p.surf, Surface::RightPill);
    assert_eq!(p.surf.material(), Material::Pills, "the pills' glass");
    assert!(p.surf.thin(), "THIN 6");
    assert!(same_rect(p.rect, one_rect(&app, "MainWindow::grpill")), "pushed {:?}, drawn {:?}", p.rect, one_rect(&app, "MainWindow::grpill"));
    assert!(p.backing.is_none());
    let (_, tiles) = plan_frame(&app);
    assert_eq!(tiles[3].params.rims[0], materials().pill_rim, "planned with the thin rim");
    let ((x, y, w, h), o) = image_of(&app, "MainWindow::glassdrpill").expect("its glass image");
    let t = &tiles[3];
    assert_eq!(o, 1.0, "drawn");
    assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "1:1 on its tile");
    assert!(!glass_trial::d_legacy_frost(&d, &tiles), "nothing in Compare shows the old look");
    // The small panel (Simple) is the pill too.
    app.set_info_min(false);
    app.set_info_view(0);
    frame(&app);
    assert!(app.get_rpill_mounted() && !app.get_info_panel_mounted(), "Simple: the right pill");
    // Under the pointer: extended, the amount reaching the real backdrop, the rectangle followed.
    let short = one_rect(&app, "MainWindow::grpill");
    hover(&app, short.0 + short.2 - 20.0, short.1 + short.3 / 2.0);
    settle();
    let long = one_rect(&app, "MainWindow::grpill");
    assert!(long.2 > short.2 + 20.0, "extended under the pointer: {short:?} -> {long:?}");
    let p = info_side(&scene(&app))[0];
    assert!(p.hover == 1.0 && same_rect(p.rect, long), "the amount and the extended rectangle reach the real backdrop: {p:?}");
    // The three dots: the glass panel, Standard, with its backing.
    let dots = one_rect(&app, "MainWindow::rpdots");
    click(&app, dots.0 + dots.2 / 2.0, dots.1 + dots.3 / 2.0);
    frame(&app);
    assert!(app.get_info_panel_mounted() && !app.get_rpill_mounted() && app.get_info_view() == 1, "the three dots open the panel");
    assert_eq!(E::find_by_element_id(&app, "MainWindow::pillgrid").count(), 1, "the opened panel's new grid");
    hover(&app, 10.0, 300.0);
    let side = info_side(&scene(&app));
    assert_eq!(side.len(), 1);
    assert_eq!(side[0].surf, Surface::Info);
    assert_eq!(side[0].surf.material(), Material::Panel, "the panel's own glass");
    assert!(!side[0].surf.thin(), "the panels' 11 px rim");
    assert!(same_rect(side[0].rect, one_rect(&app, "MainWindow::exifpanel")));
    has_the_panels_backing(&app, &side[0]);
    let (_, tiles) = plan_frame(&app);
    assert_eq!(tiles[3].params.backings[0].v, falcon_gpu::glass::BACKING_V, "planned with the panel's fill");
    assert_eq!(image_of(&app, "MainWindow::glassdinfo").expect("its glass").1, 1.0);
    // Its minus: the pill again.
    let minus = one_rect(&app, "MainWindow::infohdr / PanelHeader::phclose");
    click(&app, minus.0 + minus.2 / 2.0, minus.1 + minus.3 / 2.0);
    frame(&app);
    assert!(app.get_rpill_mounted() && !app.get_info_panel_mounted(), "the minus: the pill");
    // The i key: from the pill the panel (Standard, from the Simple view too), and back.
    app.set_info_min(false);
    app.set_info_view(0);
    frame(&app);
    assert!(app.get_rpill_mounted(), "premise: the pill as the Simple view");
    let (left, seen) = (Cell::new(0), Cell::new((false, false, 0)));
    crate::operation_notices::apply_info_key(&app, &left, &seen);
    frame(&app);
    assert!(app.get_info_panel_mounted() && app.get_info_view() == 1, "the i key opens the panel from the pill, Standard");
    crate::operation_notices::apply_info_key(&app, &left, &seen);
    frame(&app);
    assert!(app.get_rpill_mounted(), "and brings the pill back");
}

/// IN A/B COMPARE WITH "TODAY'S" THE "i" BUTTON, THE SMALL PANEL AND THE OPENED PANEL KEEP TODAY'S SHAPES, ON
/// GLASS: the stub and the panel (Simple and Standard with the held-back fill under Flag and Reject, the
/// panels' own glass; Full in the floating EXIF panels' glass) registered after Compare's pieces at their
/// drawn rectangles; the stub's amount under the pointer reaches the real backdrop; a selection never arms
/// in Compare, so no light is ever needed there.
///
/// FALSIFIER: leave the stub in the scene model, give the stub or the panel the pills' rim or the menus'
/// glass, drop the panel's backing, read the scene model's slot in the stub's `glass`, or let a selection
/// arm in Compare, and this fails.
#[test]
fn in_compare_with_todays_layout_the_stub_and_the_panel_keep_their_shapes_on_glass() {
    let app = compare_app(true);
    app.set_glass_pills(false);
    app.set_glass_under(2);
    open_info(&app, 1, 8);
    app.set_info_min(true);
    frame(&app);
    assert!(app.get_info_stub_mounted() && !app.get_rpill_mounted(), "today's stub");
    assert!(glass_trial::scene_panels_mounted(&app).iter().all(|m| !m), "the scene model is idle in Compare");
    let side = info_side(&scene(&app));
    assert_eq!(side.len(), 1);
    let s = side[0];
    assert_eq!(s.surf, Surface::InfoStub);
    assert_eq!(s.surf.material(), Material::Panel);
    assert!(!s.surf.thin());
    let live = one_rect(&app, "MainWindow::infostub");
    assert!(same_rect(s.rect, live));
    let (d, tiles) = plan_frame(&app);
    assert_eq!(tiles[3].params.rims[0], falcon_gpu::glass::ShapeRim::default(), "the panels' 11 px rim");
    assert_eq!(image_of(&app, "MainWindow::infostub / CornerStub::dpicture").expect("its glass").1, 1.0);
    assert!(!glass_trial::d_legacy_frost(&d, &tiles));
    hover(&app, live.0 + live.2 / 2.0, live.1 + live.3 / 2.0);
    settle();
    assert_eq!(info_side(&scene(&app))[0].hover, 1.0, "the stub under the pointer (Snap)");
    hover(&app, 10.0, 300.0);
    // The small panel and the Standard panel: the panel's own glass with its fill; Full: the same glass (the medium panel).
    for (view, surf) in [(0, Surface::Info), (1, Surface::Info), (2, Surface::InfoFull)] {
        app.set_info_min(false);
        app.set_info_view(view);
        frame(&app);
        let side = info_side(&scene(&app));
        assert_eq!(side.len(), 1, "view {view}");
        assert_eq!(side[0].surf, surf, "view {view}");
        assert!(same_rect(side[0].rect, one_rect(&app, "MainWindow::exifpanel")), "view {view}: at its drawn rectangle");
        assert_eq!(side[0].surf.material(), Material::Panel, "view {view}: the medium panel's glass");
        // A9 (the owner's "version 1"): the darker patch under Flag and Reject in every view.
        has_the_panels_backing(&app, &side[0]);
        let (d, tiles) = plan_frame(&app);
        assert_eq!(image_of(&app, "MainWindow::glassdinfo").expect("its glass").1, 1.0, "view {view}: drawn");
        assert!(!glass_trial::d_legacy_frost(&d, &tiles));
    }
    // A selection never arms in Compare: no light is ever asked of the real backdrop there.
    app.set_info_view(1);
    app.set_count_selected(12);
    frame(&app);
    assert!(!app.get_bulk_actions_armed() && !app.get_glass_rowlight_on() && app.get_glass_back_on(), "Compare: never armed");
    app.set_glass_pills(true);
    app.set_info_min(true);
    frame(&app);
    assert!(app.get_rpill_mounted() && !app.get_glass_light_on(), "the pill: never armed either");
}

/// WITH LEGACY BLUR CHOSEN THE INFO SIDE IN A/B COMPARE IS TODAY'S: the stub and today's panel and grid, no pill,
/// nothing registered, no real-backdrop image.
///
/// FALSIFIER: let `pills-on` or `scene-d` ignore the switch, or mount a real-backdrop image without it.
#[test]
fn with_blur_chosen_the_info_side_in_compare_is_todays() {
    let app = compare_app(false);
    app.set_glass_pills(true);
    open_info(&app, 1, 8);
    assert!(app.get_info_panel_mounted() && E::find_by_element_id(&app, "MainWindow::pillgrid").count() == 0, "today's grid");
    app.set_info_min(true);
    frame(&app);
    assert!(app.get_info_stub_mounted() && !app.get_rpill_mounted(), "today's stub, no pill");
    assert!(!app.get_scene_d() && !app.get_info_d());
    assert!(scene(&app).is_empty(), "nothing registers");
    for id in ["MainWindow::glassdinfo", "MainWindow::infostub / CornerStub::dpicture", "MainWindow::glassdrpill"] {
        assert_eq!(items_with_id(&app, id).len(), 0, "{id}: not mounted with Blur");
    }
}

/// ENTERING AND LEAVING A/B COMPARE, AND CHANGING THE FOCUSED HALF, NEVER LEAVE A FRAME WITHOUT THE BACKING:
/// in the frame A/B Compare starts with the panel open, the real backdrop has the panel at its live rectangle
/// with its fill and the scene model has let go; a new focused half (another name, Flag on) is pushed in its
/// own frame (no fill under an ON Flag); in the frame A/B Compare ends the scene model has the panel again
/// (its fill with it) and the real backdrop has let go.
///
/// FALSIFIER: leave the panel in the scene model in Compare, register it outside Compare (not Full), or push
/// the fill a frame late, and this fails.
#[test]
fn entering_and_leaving_compare_and_changing_halves_keep_the_panels_backing() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    open_info(&app, 1, 8);
    assert!(scene(&app).is_empty() && glass_trial::scene_panels_mounted(&app)[0] && app.get_glass_back_on(), "the normal view: the scene model's, with its fill");
    // Enter, the panel open.
    app.set_compare(true);
    app.set_name_a("IMG_1017.JPG".into());
    app.set_name_b("IMG_1018.JPG".into());
    let side = info_side(&scene(&app));
    assert_eq!(side.len(), 1);
    assert_eq!(side[0].surf, Surface::Info);
    assert!(same_rect(side[0].rect, one_rect(&app, "MainWindow::exifpanel")), "at its live rectangle in the first frame");
    has_the_panels_backing(&app, &side[0]);
    assert!(!glass_trial::scene_panels_mounted(&app)[0], "the scene model let go in the same frame");
    // The other half takes the focus: its name and its Flag.
    app.set_info_name("IMG_1018_with_a_much_longer_name.JPG".into());
    app.set_flagged(true);
    let side = info_side(&scene(&app));
    assert!(same_rect(side[0].rect, one_rect(&app, "MainWindow::exifpanel")));
    has_the_panels_backing(&app, &side[0]);
    assert_eq!(side[0].backing.expect("the fill").rects[0][2], 0.0, "an ON Flag has no fill, in the frame it turns on");
    // Leave.
    app.set_compare(false);
    assert!(scene(&app).is_empty(), "the real backdrop let go in the frame Compare ends");
    assert!(glass_trial::scene_panels_mounted(&app)[0] && app.get_glass_back_on(), "the scene model has it, with its fill");
    // Entering minimised (Compare's default): the right pill in the first frame.
    app.set_info_min(true);
    app.set_compare(true);
    let side = info_side(&scene(&app));
    assert_eq!(side.iter().map(|s| s.surf).collect::<Vec<_>>(), [Surface::RightPill]);
    assert!(same_rect(side[0].rect, one_rect(&app, "MainWindow::grpill")));
}

/// UNDER THE POINTER A FLOATING EXIF PANEL KEEPS ITS LOOK OVER ITS OWN SCROLL BAR (the owner's chosen look;
/// the bar's band takes the hover, so it must count as the panel): on Snap the amount stays 1 on the bar and
/// reaches the real backdrop, and drops to 0 off the panel.
///
/// FALSIFIER: leave `fxrows.bar-engaged` out of `FloatingExif`'s `hot`, and this fails.
#[test]
fn a_floating_exif_panel_keeps_its_hovered_look_over_its_scroll_bar() {
    let app = boot(1400.0, 500.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2); // Snap
    let rows: Vec<ui::ExifRow> = (0..60).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
    let one = ui::FloatExifPanel { name: "IMG_1017.JPG".into(), pinned: true, x: 100.0, y: 60.0, rows: Rc::new(slint::VecModel::from(rows)).into() };
    app.set_float_exif(Rc::new(slint::VecModel::from(vec![one])).into());
    frame(&app);
    let p = panel_rects(&app)[0];
    let bar = E::find_by_element_type_name(&app, "MiniVBar")
        .map(|e| rect(&e))
        .find(|b| b.0 > p.0 && b.0 < p.0 + p.2)
        .expect("the list overflows: its scroll bar shows");
    hover(&app, p.0 + 40.0, p.1 + p.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::FloatExif0).hover, 1.0, "premise: on the list, under the pointer");
    hover(&app, bar.0 + bar.2 / 2.0, bar.1 + bar.3 / 2.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::FloatExif0).hover, 1.0, "on its scroll bar: still under the pointer");
    assert_eq!(scene(&app)[0].hover, 1.0, "the amount reaches the real backdrop");
    hover(&app, 10.0, 400.0);
    settle();
    assert_eq!(glass_registry::report(&app, GlassId::FloatExif0).hover, 0.0, "off the panel");
}

// ── Lane G, G4: the big panels on the glass (Settings, the Review panel, the notifications panel) ──────

/// The three big panels: how each opens, its `GlassPanel`'s id, its glass image's id and its surface.
const BIG: [(&str, &str, Surface); 3] = [
    ("MainWindow::setpanel", "MainWindow::glassset", Surface::Settings),
    ("MainWindow::selwrap / ReviewPanel::selpanel", "MainWindow::selwrap / ReviewPanel::glasssel", Surface::Review),
    ("MainWindow::evpanel", "MainWindow::glassev", Surface::Events),
];

fn open_big(app: &ui::MainWindow, s: Surface) {
    match s {
        Surface::Settings => app.set_settings_open(true),
        Surface::Review => app.set_sel_open(true),
        _ => app.set_notif_open(true),
    }
    frame(app);
}

/// The fill a `GlassPanel` drawn at `r` paints (its tint rectangle's background).
fn fill_of(app: &ui::MainWindow, r: (f32, f32, f32, f32)) -> slint::Color {
    let found: Vec<slint::Color> = items_with_id(app, "GlassPanel::tint")
        .into_iter()
        .filter_map(|it| {
            let p = it.map_to_window(i_slint_core::lengths::LogicalPoint::default());
            let g = it.geometry();
            (near(p.x, r.0) && near(p.y, r.1) && near(g.width(), r.2) && near(g.height(), r.3)).then(|| {
                it.downcast::<i_slint_core::items::Rectangle>().expect("a plain rectangle").as_pin_ref().background().color()
            })
        })
        .collect();
    assert_eq!(found.len(), 1, "one panel fill at {r:?}");
    found[0]
}

fn base(app: &ui::MainWindow) -> slint::Color {
    app.global::<ui::Theme>().get_base()
}

/// THE BIG PANELS TAKE THE FLOATING EXIF PANELS' GLASS HELD UNDER THE POINTER, FROM THE REAL BACKDROP: each
/// registers at its drawn rectangle (window px) in the menu's material with the panels' 11 px rim and its
/// hover amount at 1 (so the row "Under the pointer" decides its look at rest: Snap's tint at the start);
/// its image is drawn 1:1 on its own tile once its slot is set, and then the panel has no fill of its own;
/// a frame without its tile paints today's solid panel; the old blur is never asked for.
///
/// FALSIFIER: register a panel with no hover amount, in the pills' material or the thin rim, leave its fill on
/// while its glass is drawn (`solid-rest`), read another panel's slot, or count it in `d_legacy_frost`, and
/// this fails.
#[test]
fn the_big_panels_take_the_hovered_floating_panels_glass_from_the_real_backdrop() {
    for (panel, image, surf) in BIG {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2); // the row's start (Snap), as Rust publishes it
        open_big(&app, surf);
        let live = one_rect(&app, panel);
        let d = scene(&app);
        assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), [surf], "{panel}: one surface");
        let s = d[0];
        assert_eq!(s.surf.material(), Material::BigPanel, "{panel}: A7 batch 2, the big panels' glass (Q7-G)");
        assert!(!s.surf.thin(), "{panel}: the panels' 11 px rim");
        assert_eq!(s.hover, 1.0, "{panel}: held under the pointer");
        assert!(same_rect(s.rect, live), "{panel}: pushed {:?}, drawn {live:?}", s.rect);
        assert_eq!(s.radius, app.global::<ui::Theme>().get_radius());
        // No slot yet: nothing drawn; today's solid panel.
        assert_eq!(items_with_id(&app, image).len(), 1, "{image}: mounted");
        assert!(image_of(&app, image).is_none_or(|(_, o)| o == 0.0), "{image}: no slot, nothing drawn");
        assert_eq!(fill_of(&app, live), base(&app), "{panel}: without its glass, today's solid fill");
        let (d, tiles) = plan_frame(&app);
        let t = &tiles[0];
        // A7 batch 2 (Q7-G): no fill and nothing under the pointer; its frost (12 px) is made before its glass.
        assert_eq!((t.params.hover[0], t.params.hover_look), (0.0, falcon_gpu::glass::HoverLook::None), "{panel}: no look under the pointer");
        assert_eq!((t.params.frost, t.params.contrast), (falcon_gpu::glass::Frost::None, materials().pills.contrast), "{panel}: the pills' rule on its own frost");
        assert_eq!(t.params.rims[0], falcon_gpu::glass::ShapeRim::default());
        let ((x, y, w, h), o) = image_of(&app, image).expect("the glass image");
        assert_eq!(o, 1.0, "{image}: drawn");
        assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "{image}: 1:1 on its tile");
        assert_eq!(fill_of(&app, live).alpha(), 0, "{panel}: on its glass, no fill of its own");
        assert!(!glass_trial::d_legacy_frost(&d, &[]), "{panel}: never the old blur, even without its tile");
        // A frame without its tile: today's solid panel again.
        glass_trial::set_d_slots(&app, &[], &d);
        flush();
        assert_eq!(fill_of(&app, live), base(&app), "{panel}: a frame without the glass is today's solid panel");
        // Another surface's slot never shows here.
        let other = glass_backdrop::DSurface { surf: Surface::Toast, ..s };
        glass_trial::set_d_slots(&app, &glass_backdrop::plan(&[other], 1.0, &materials(), (4096, 4096)).expect("fits"), &[other]);
        flush();
        assert!(image_of(&app, image).is_none_or(|(_, o)| o == 0.0), "{image}: no glass without its own slot");
    }
}

/// SETTINGS AND THE REVIEW PANEL'S GLASS CARRIES THE PANEL'S OPEN FADE: the image's opacity is the panel's
/// own opacity expression (`set-eff` / `sel-eff`), so in every frame of the fade they agree, and at the
/// rectangle of that frame (the 8 px slide rides on the same value); the notifications panel has no fade and
/// its glass is whole. (The rig cannot hold a mid-fade frame: an animated binding read for the first time takes
/// its end value at once, and nothing reads these two while their panels are closed; so the agreement is
/// checked at rest in the window.)
///
/// FALSIFIER: push a glass's rectangle from anything but its panel ("the rectangle of this frame"), or give a glass
/// an opacity its panel does not have at rest ("the glass's opacity is the panel's"), and this fails.
#[test]
fn the_big_panels_glass_carries_the_panels_fade() {
    for (panel, image, surf) in BIG {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2); // the row's start, as Rust publishes it
        app.set_motion_ui(true);
        frame(&app);
        open_big(&app, surf);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
        flush();
        let fade = find(&app, panel).first().expect("the panel").computed_opacity();
        let d = scene(&app);
        assert!(same_rect(d[0].rect, one_rect(&app, panel)), "{panel}: the rectangle of this frame");
        plan_frame(&app);
        let (_, o) = image_of(&app, image).expect("the glass image");
        assert!((o - fade).abs() < 1e-6, "{image}: the glass's opacity is the panel's: {o} against {fade}");
    }
}

/// "TODAY'S" IN THE ROW "BIG PANELS", THE ROW "UNDER THE POINTER" ON SOLID, AND LEGACY BLUR: nothing registers, no
/// glass image is mounted and the three panels paint today's solid fill.
///
/// FALSIFIER: let `big-d` ignore the Big panels row, the Solid step or the switch, or mount the images
/// without it, and this fails.
#[test]
fn the_big_panels_stay_todays_with_todays_row_solid_or_blur() {
    for (what, glass, big, under) in [("Today's", true, false, 2), ("Solid", true, true, 0), ("Blur", false, true, 2)] {
        for (panel, image, surf) in BIG {
            let app = boot(1400.0, 900.0);
            app.set_empty_state(false);
            app.set_glass_on(glass);
            app.set_glass_big(big);
            app.set_glass_under(under);
            open_big(&app, surf);
            assert!(scene(&app).is_empty(), "{what}, {panel}: nothing registers");
            assert_eq!(items_with_id(&app, image).len(), 0, "{what}, {image}: not mounted");
            assert_eq!(fill_of(&app, one_rect(&app, panel)), base(&app), "{what}, {panel}: today's solid fill");
        }
    }
}

/// THE BIG PANELS IN PAINT ORDER, EACH IMAGE OUTSIDE EVERY LAYER: Settings, then the toast, the notifications
/// panel and the Language list (which opens over Settings and reads it); Review, then the toast, the
/// notifications panel, the floating EXIF panels and the Review-tile menu (over Review). Each upper glass reads
/// what is drawn beneath it, so the order is the file's.
///
/// FALSIFIER: mount a big panel's glass inside the panel (its rounded clip and its fading layer), give it
/// `visible:` beside its opacity, or register the notifications panel before the toast, and this fails.
#[test]
fn the_big_panels_lie_outside_every_layer_in_paint_order() {
    for review in [false, true] {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2); // the row's start (Snap), as Rust publishes it
        app.set_motion_ui(true);
        app.set_toast_text("Flagged — IMG_1017.JPG".into());
        app.set_toast_show(true);
        open_big(&app, if review { Surface::Review } else { Surface::Settings });
        open_big(&app, Surface::Events);
        if review {
            panels(&app, &[(600.0, 120.0)]);
            open_menu(&app, Surface::TileMenu);
        } else {
            open_menu(&app, Surface::LanguageList);
        }
        frame(&app);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
        flush();
        let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).collect();
        let want: Vec<Surface> = if review {
            vec![Surface::Review, Surface::Toast, Surface::Events, Surface::FloatExif(0), Surface::TileMenu]
        } else {
            vec![Surface::Settings, Surface::Toast, Surface::Events, Surface::LanguageList]
        };
        assert_eq!(order, want, "review {review}: the file's paint order");
        for (panel, image, surf) in BIG {
            if (surf == Surface::Settings && review) || (surf == Surface::Review && !review) {
                continue;
            }
            let found = items_with_id(&app, image);
            assert_eq!(found.len(), 1, "{image}");
            assert!(layers_round(&found[0]).is_empty(), "{image} lies in a layer: {:?}", layers_round(&found[0]));
            // The rig sees the layer round the panel's insides (its rounded clip).
            let inner = match surf {
                Surface::Settings => "MainWindow::setflick",
                Surface::Review => "MainWindow::selwrap / ReviewPanel::selflick",
                _ => "MainWindow::notifflick",
            };
            let body = items_with_id(&app, inner);
            assert!(!body.is_empty() && body.iter().all(|i| !layers_round(i).is_empty()), "the rig must see the layer round {panel}'s insides");
        }
    }
}

// ── REVIEW-G finding 2: a press held on the list or its scroll bar keeps the panel under the pointer ─────

/// The list's scroll position (its `Flickable`'s `viewport-y`), the first one in the window.
fn list_scroll(app: &ui::MainWindow) -> f32 {
    let f = items_with_id(app, "ExifRowsView::exflick");
    let f = f.first().expect("the list");
    f.downcast::<i_slint_core::items::Flickable>().expect("a Flickable").as_pin_ref().viewport_y().get()
}

/// Presses at `from` as a person does, twice: a quick drag (moves every 16 ms from the press: the list
/// scrolls) and a press held still for 300 ms then dragged (the list's delayed press reaches its content
/// first); 40 px down in steps. Checks `hovered` while each press is held, then releases.
fn drag_held(app: &ui::MainWindow, from: (f32, f32), step: f32, hovered: &dyn Fn() -> f32, what: &str) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton::Left;
    use i_slint_core::lengths::LogicalPoint;
    let tick = |ms: u64| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
        flush();
    };
    let at = |dy: f32| LogicalPoint::new(from.0, from.1 + dy);
    for hold in [0u64, 300] {
        mouse(app, MouseEvent::Moved { position: at(0.0), touch_finger_id: 0 });
        settle();
        assert_eq!(hovered(), 1.0, "{what}: under the pointer before the press");
        mouse(app, MouseEvent::Pressed { position: at(0.0), button: Left, click_count: 1, touch_finger_id: 0 });
        tick(16 + hold);
        assert_eq!(hovered(), 1.0, "{what}, held {hold} ms: under the pointer while the press is held still");
        for k in 1..=8 {
            mouse(app, MouseEvent::Moved { position: at(step * k as f32), touch_finger_id: 0 });
            tick(16);
        }
        settle();
        assert_eq!(hovered(), 1.0, "{what}, held {hold} ms: under the pointer while the drag is held");
        mouse(app, MouseEvent::Released { position: at(8.0 * step), button: Left, click_count: 1, touch_finger_id: 0 });
        settle();
    }
}

/// REVIEW-G finding 2, checked in Slint's own input handling: A PRESS HELD ON THE LIST OR ON ITS SCROLL BAR
/// KEEPS THE PANEL UNDER THE POINTER (Snap's tint does not lift for the length of a drag), in the opened
/// panel's Full view and in a floating EXIF panel, for a quick drag that scrolls the list and for a press
/// held still before the drag. (While the list or the bar holds the press, Slint sends the panel's own area
/// no exit: its hover stays until the release; the bar counts through `bar-engaged`, `pressed` included.)
///
/// FALSIFIER: make the list not scroll (its premise: the drag really moves the list) and this fails; the
/// structural change the finding proposed (the swallow area as the content's parent) was built, and putting
/// the swallow back as a sibling did NOT fail this test, so it was not kept.
#[test]
fn a_press_held_on_the_list_or_its_bar_keeps_the_panel_under_the_pointer() {
    // The opened panel's Full view.
    let app = boot(1400.0, 700.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_glass_under(2); // Snap
    open_info(&app, 2, 60);
    plan_frame(&app);
    let live = one_rect(&app, "MainWindow::exifpanel");
    let list = one_rect(&app, "ExifRowsView::exflick");
    let bar = |app: &ui::MainWindow, p: (f32, f32, f32, f32)| {
        E::find_by_element_type_name(app, "MiniVBar").map(|e| rect(&e)).find(|b| b.0 > p.0 && b.0 < p.0 + p.2).expect("the scroll bar")
    };
    drag_held(&app, (list.0 + 40.0, list.1 + 100.0), -5.0, &|| glass_registry::report(&app, GlassId::Info).hover, "the Full view's list");
    assert!(list_scroll(&app) < -1.0, "premise: the drag scrolled the list: {}", list_scroll(&app));
    let b = bar(&app, live);
    drag_held(&app, (b.0 + b.2 / 2.0, b.1 + 30.0), 5.0, &|| glass_registry::report(&app, GlassId::Info).hover, "the Full view's scroll bar");
    // A floating EXIF panel.
    let app = boot(1400.0, 500.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    let rows: Vec<ui::ExifRow> = (0..60).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
    let one = ui::FloatExifPanel { name: "IMG_1017.JPG".into(), pinned: true, x: 100.0, y: 60.0, rows: Rc::new(slint::VecModel::from(rows)).into() };
    app.set_float_exif(Rc::new(slint::VecModel::from(vec![one])).into());
    frame(&app);
    let p = panel_rects(&app)[0];
    let list = one_rect(&app, "ExifRowsView::exflick");
    drag_held(&app, (list.0 + 40.0, list.1 + 100.0), -5.0, &|| glass_registry::report(&app, GlassId::FloatExif0).hover, "a floating panel's list");
    assert!(list_scroll(&app) < -1.0, "premise: the drag scrolled the list: {}", list_scroll(&app));
    let b = bar(&app, p);
    drag_held(&app, (b.0 + b.2 / 2.0, b.1 + 30.0), 5.0, &|| glass_registry::report(&app, GlassId::FloatExif0).hover, "a floating panel's scroll bar");
}


// ── Lane H: the speed popup and the two jump lists' cards (the big panels' glass) ───────────────────────────

/// A rectangle (x, y, w, h), window logical px.
type Rect4 = (f32, f32, f32, f32);

/// Every item of the window, in tree (paint) order, WITHOUT starting a frame (what a render walks).
fn all_items_now(app: &ui::MainWindow) -> Vec<ItemRc> {
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        out.push(item.clone());
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    walk(&root, &mut out);
    out
}

/// What is painted exactly at `r` (window px), read the way a render reads it (no frame started): the
/// fills of the rectangles drawn there and the colours of the drop shadows cast by them.
fn paint_at(app: &ui::MainWindow, r: (f32, f32, f32, f32)) -> (Vec<slint::Color>, Vec<slint::Color>) {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, BoxShadow, Rectangle};
    let (mut fills, mut shadows) = (Vec::new(), Vec::new());
    for it in all_items_now(app) {
        // (`map_to_window` takes a point in the item's parent's frame: its own origin is `geometry().origin`.)
        let g = it.geometry();
        let p = it.map_to_window(g.origin);
        if !(near(p.x, r.0) && near(p.y, r.1) && near(g.width(), r.2) && near(g.height(), r.3)) {
            continue;
        }
        // Nothing is painted under an opacity of 0 (a solid face faded out).
        let mut up = it.parent_item(ParentItemTraversalMode::FindAllParents);
        let mut hidden = false;
        while let Some(a) = up {
            if a.downcast::<Opacity>().is_some_and(|o| o.as_pin_ref().opacity() == 0.0) {
                hidden = true;
            }
            up = a.parent_item(ParentItemTraversalMode::FindAllParents);
        }
        if hidden {
            continue;
        }
        if let Some(x) = it.downcast::<Rectangle>() {
            fills.push(x.as_pin_ref().background().color());
        } else if let Some(x) = it.downcast::<BasicBorderRectangle>() {
            fills.push(x.as_pin_ref().background().color());
        } else if let Some(x) = it.downcast::<BorderRectangle>() {
            fills.push(x.as_pin_ref().background().color());
        } else if let Some(x) = it.downcast::<BoxShadow>() {
            shadows.push(x.as_pin_ref().color());
        }
    }
    (fills, shadows)
}

/// The three lane H surfaces on the big panels' glass: the element drawn at the registered rectangle, its
/// glass image's id, its surface.
const LANE_H: [(&str, &str, Surface); 3] = [
    ("MainWindow::spdpanel", "MainWindow::glassspd", Surface::Speed),
    ("MainWindow::secjump", "MainWindow::glasssecj", Surface::Sections),
    ("PhotoJump::card", "MainWindow::selwrap / ReviewPanel::glassjump", Surface::Jump),
];

pub(crate) fn review_rows(n: usize) -> slint::ModelRc<ui::SelTileRow> {
    let rows: Vec<ui::SelTileRow> = (0..n)
        .map(|i| ui::SelTileRow {
            a: ui::FilmItem { idx: (i * 2) as i32, name: slint::format!("A{i}.JPG"), valid: true, ..Default::default() },
            b: ui::FilmItem { idx: (i * 2 + 1) as i32, name: slint::format!("B{i}.JPG"), valid: true, ..Default::default() },
            has_b: true,
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(rows))
}

/// Opens a lane H surface: the speed popup; Settings with its section list shown; the Review panel with 300
/// rows (the entries Rust publishes for its tier) and its jump list shown. (The lists show through
/// `FALCON_DEBUG_JUMPLIST`'s input, as if the pointer rested beside the bar: no zoom.)
fn open_h(app: &ui::MainWindow, s: Surface) {
    match s {
        Surface::Speed => app.set_loading_open(true),
        Surface::Sections => {
            app.set_settings_open(true);
            app.set_dbg_jumplist(true);
        }
        _ => {
            app.set_sel_open(true);
            crate::review_rows_tests::show_whole_list(app, review_rows(300));
            frame(app);
            let picks = crate::support::jump_rows(300, app.get_review_jump_n().max(0) as usize);
            app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
            crate::review_rows_tests::show_jump_entries(app);
            app.set_dbg_jumplist(true);
        }
    }
    frame(app);
}

/// Today's look of a lane H surface at `r`: its solid fill and today's shadow.
fn assert_todays(app: &ui::MainWindow, surf: Surface, r: (f32, f32, f32, f32), what: &str) {
    let theme = app.global::<ui::Theme>();
    let want = if surf == Surface::Speed { theme.get_base() } else { theme.get_block() };
    let (fills, shadows) = paint_at(app, r);
    assert!(fills.contains(&want), "{what}: today's fill {want:?} in {fills:?}");
    assert!(fills.iter().all(|c| *c == want || c.alpha() == 0), "{what}: no other fill: {fills:?}");
    assert_eq!(shadows, [theme.get_shadow_control()], "{what}: today's shadow");
}

/// On its glass: no fill and no shadow of its own (the shadow's binding is still there, ledger L47).
fn assert_on_glass(app: &ui::MainWindow, r: (f32, f32, f32, f32), what: &str) {
    let (fills, shadows) = paint_at(app, r);
    assert!(!fills.is_empty() && fills.iter().all(|c| c.alpha() == 0), "{what}: no fill of its own: {fills:?}");
    assert!(shadows.len() == 1 && shadows[0].alpha() == 0, "{what}: no shadow of its own: {shadows:?}");
}

/// THE SPEED POPUP AND THE TWO JUMP LISTS' CARDS TAKE THE BIG PANELS' GLASS FROM THE REAL BACKDROP: each
/// registers at its drawn rectangle (window px) in the menu's material with the panels' 11 px rim and its
/// hover amount at 1, right after its panel (the file's paint order); its image is drawn 1:1 on its own tile
/// once its slot is set, and then it has no fill and no shadow of its own; a frame without its tile paints
/// today's solid surface; the old blur is never asked for; another surface's slot never shows on it.
///
/// FALSIFIER: register one with no hover amount or the thin rim, leave a card's fill or shadow on while its
/// glass is drawn, read another surface's slot, or count it in `d_legacy_frost`, and this fails.
#[test]
fn the_speed_popup_and_the_jump_lists_take_the_big_panels_glass_from_the_real_backdrop() {
    for (drawn, image, surf) in LANE_H {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2); // the row's start (Snap), as Rust publishes it
        open_h(&app, surf);
        let live = one_rect(&app, drawn);
        assert!(live.2 > 50.0 && live.3 > 50.0, "{drawn}: laid out: {live:?}");
        let d = scene(&app);
        let want = match surf {
            Surface::Speed => vec![Surface::Speed],
            Surface::Sections => vec![Surface::Settings, Surface::Sections],
            _ => vec![Surface::Review, Surface::Jump],
        };
        assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), want, "{drawn}: after its panel, in the file's order");
        let s = *d.last().expect("registered");
        assert_eq!(s.surf.material(), Material::BigPanel, "{drawn}: the big panels' glass (Q7-G since 16 November 2026)");
        assert!(!s.surf.thin(), "{drawn}: the panels' 11 px rim");
        assert_eq!(s.hover, 1.0, "{drawn}: held under the pointer");
        assert!(same_rect(s.rect, live), "{drawn}: pushed {:?}, drawn {live:?}", s.rect);
        assert_eq!(s.radius, app.global::<ui::Theme>().get_radius());
        // No slot yet: nothing drawn; today's solid surface.
        assert_eq!(items_with_id(&app, image).len(), 1, "{image}: mounted");
        assert!(image_of(&app, image).is_none_or(|(_, o)| o == 0.0), "{image}: no slot, nothing drawn");
        assert_todays(&app, surf, live, drawn);
        let (d, tiles) = plan_frame(&app);
        let t = tiles.iter().find(|t| t.surf == surf).expect("its tile");
        // 16 November 2026: the big panels' glass (Q7-G: no look under the pointer, its frost made beforehand).
        assert_eq!((t.params.hover[0], t.params.hover_look, t.params.frost), (0.0, falcon_gpu::glass::HoverLook::None, falcon_gpu::glass::Frost::None), "{drawn}: the big panels' glass");
        assert_eq!(t.params.rims[0], falcon_gpu::glass::ShapeRim::default());
        let ((x, y, w, h), o) = image_of(&app, image).expect("the glass image");
        assert_eq!(o, 1.0, "{image}: drawn");
        assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "{image}: 1:1 on its tile");
        assert_on_glass(&app, live, drawn);
        assert!(!glass_trial::d_legacy_frost(&d, &[]), "{drawn}: never the old blur, even without its tile");
        // A frame without its tile: today's solid surface again.
        glass_trial::set_d_slots(&app, &[], &d);
        flush();
        assert_todays(&app, surf, live, &format!("{drawn}, a frame without the glass"));
        // Another surface's slot never shows here.
        let other = glass_backdrop::DSurface { surf: Surface::Toast, ..s };
        glass_trial::set_d_slots(&app, &glass_backdrop::plan(&[other], 1.0, &materials(), (4096, 4096)).expect("fits"), &[other]);
        flush();
        assert!(image_of(&app, image).is_none_or(|(_, o)| o == 0.0), "{image}: no glass without its own slot");
    }
}

/// THE JUMP LIST'S CARD HAS ITS GLASS IN EVERY FRAME OF THE DOCK ZOOM. The card moves and grows with every
/// pointer move, with no easing. Each frame is run as the window runs it: the pointer's event (whose end,
/// `process_mouse_input` -> `ensure_tree_instantiated`, already runs the `changed` handlers it queued; REVIEW-H
/// finding 2), then Slint's start of frame (`draw_contents` -> `ensure_tree_instantiated`, which runs any left),
/// then `BeforeRendering` (the scene, the plan, the slots), then what the render reads: in
/// every frame the rectangle registered is the one drawn, the card has no fill and no shadow of its own and
/// its glass image is drawn 1:1 on that frame's tile. No frame of the solid card, none of a stale shape. (It
/// does not tell "pushed at the end of the event" from "pushed at the start of the frame": both hold in the app.)
///
/// FALSIFIER: push the card's rectangle one change late (`changed glass-geo` pushing the previous value), or
/// drop the `changed` push (only `init`), and this fails.
#[test]
fn the_jump_lists_card_has_its_glass_in_every_frame_of_the_dock_zoom() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    open_h(&app, Surface::Jump);
    plan_frame(&app);
    let card0 = one_rect(&app, "PhotoJump::card");
    let cx = card0.0 + card0.2 / 2.0;
    let mut seen: Vec<(f32, f32, f32, f32)> = Vec::new();
    let steps = 80;
    for k in 0..=steps {
        let y = card0.1 - 10.0 + (card0.3 + 20.0) * k as f32 / steps as f32;
        // The pointer moves: Slint dispatches it, and its own end runs the `changed` handlers it queued.
        i_slint_core::window::WindowInner::from_pub(app.window())
            .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(cx, y), touch_finger_id: 0 });
        // The frame starts, then BeforeRendering.
        frame(&app);
        let d = glass_trial::d_scene(&app);
        let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (4096, 4096)).expect("fits");
        glass_trial::set_d_slots(&app, &tiles, &d);
        // What this frame's render reads.
        let live = one_rect(&app, "PhotoJump::card");
        let s = d.iter().find(|s| s.surf == Surface::Jump).unwrap_or_else(|| panic!("frame {k}: the card is registered"));
        assert!(same_rect(s.rect, live), "frame {k}: registered {:?}, drawn {live:?}", s.rect);
        assert_on_glass(&app, live, &format!("frame {k}"));
        let t = tiles.iter().find(|t| t.surf == Surface::Jump).expect("its tile");
        let ((x, iy, w, h), o) = image_of(&app, "MainWindow::selwrap / ReviewPanel::glassjump").expect("the glass image");
        assert_eq!(o, 1.0, "frame {k}: its glass is drawn");
        assert!(near(x, t.org[0] as f32) && near(iy, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "frame {k}: 1:1 on this frame's tile");
        seen.push(live);
    }
    // The zoom really moved and grew the card through the sweep.
    let distinct = |f: &dyn Fn(&Rect4) -> f32| {
        let mut v: Vec<f32> = seen.iter().map(f).collect();
        v.sort_by(f32::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        v.len()
    };
    let (ys, hs) = (distinct(&|r| r.1), distinct(&|r| r.3));
    assert!(ys >= 20 && hs >= 5, "the card moved {ys} and grew {hs} ways");
    assert!(seen.iter().any(|r| r.3 > card0.3 + 10.0), "the zoom grew the card");
}

/// THE SPEED POPUP'S GLASS CARRIES ITS OPEN FADE: the image's opacity is the popup's own opacity expression
/// (`speed-eff`), so in every frame of the fade they agree, at the rectangle of that frame (the 8 px slide
/// rides on the same value). The two jump lists have no fade: their glass is whole. The rig checks the popup at
/// rest (it cannot hold a mid-fade frame).
///
/// FALSIFIER: push the popup's glass rectangle from anything but the popup ("the rectangle of this frame"), or give
/// its glass an opacity the popup does not have at rest ("the glass's opacity is the popup's"), and this fails.
#[test]
fn the_speed_popups_glass_carries_its_fade() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    app.set_motion_ui(true);
    frame(&app);
    open_h(&app, Surface::Speed);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
    flush();
    let fade = E::find_by_element_id(&app, "MainWindow::spdpanel").next().expect("the popup").computed_opacity();
    let d = scene(&app);
    assert!(same_rect(d[0].rect, one_rect(&app, "MainWindow::spdpanel")), "the rectangle of this frame");
    plan_frame(&app);
    let (_, o) = image_of(&app, "MainWindow::glassspd").expect("the glass image");
    assert!((o - fade).abs() < 1e-6, "the glass's opacity is the popup's: {o} against {fade}");
}

/// "TODAY'S" IN THE ROW "BIG PANELS", THE ROW "UNDER THE POINTER" ON SOLID, AND LEGACY BLUR: nothing registers, no
/// glass image is mounted and the speed popup and the two cards paint today's fill and shadow.
///
/// FALSIFIER: gate one of the three on `glass-on` instead of `big-d`, mount an image without it, or leave a
/// card's fill to `glass` alone, and this fails.
#[test]
fn the_speed_popup_and_the_jump_lists_stay_todays_with_todays_row_solid_or_blur() {
    for (what, glass, big, under) in [("Today's", true, false, 2), ("Solid", true, true, 0), ("Blur", false, true, 2)] {
        for (drawn, image, surf) in LANE_H {
            let app = boot(1400.0, 900.0);
            app.set_empty_state(false);
            app.set_glass_on(glass);
            app.set_glass_big(big);
            app.set_glass_under(under);
            open_h(&app, surf);
            assert!(scene(&app).iter().all(|s| s.surf != surf), "{what}, {drawn}: not registered");
            assert_eq!(items_with_id(&app, image).len(), 0, "{what}, {image}: not mounted");
            assert_todays(&app, surf, one_rect(&app, drawn), &format!("{what}, {drawn}"));
        }
    }
}

/// THE LANE H GLASSES IN PAINT ORDER, EACH IMAGE OUTSIDE EVERY LAYER: Settings, its section list, then the
/// toast, the notifications panel and the Language list (over Settings and its list); Review, its jump list,
/// then the toast, the notifications panel, a floating EXIF panel and the Review-tile menu (over the jump
/// list); the speed popup, then the toast, the notifications panel and the Sort menu. Each upper glass reads
/// what is drawn beneath it, so the order is the file's.
///
/// FALSIFIER: mount the speed popup's glass inside the popup (its rounded clip and fading layer), give a
/// glass `visible:` beside its opacity, or register a list before its panel, and this fails.
#[test]
fn the_lane_h_glasses_lie_outside_every_layer_in_paint_order() {
    for case in 0..3 {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2);
        app.set_motion_ui(true);
        app.set_toast_text("Flagged — IMG_1017.JPG".into());
        app.set_toast_show(true);
        open_h(&app, [Surface::Sections, Surface::Jump, Surface::Speed][case]);
        open_big(&app, Surface::Events);
        match case {
            0 => open_menu(&app, Surface::LanguageList),
            1 => {
                panels(&app, &[(900.0, 120.0)]);
                open_menu(&app, Surface::TileMenu);
            }
            _ => open_menu(&app, Surface::SortMenu),
        }
        frame(&app);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
        flush();
        let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).collect();
        let want = match case {
            0 => vec![Surface::Settings, Surface::Sections, Surface::Toast, Surface::Events, Surface::LanguageList],
            1 => vec![Surface::Review, Surface::Jump, Surface::Toast, Surface::Events, Surface::FloatExif(0), Surface::TileMenu],
            _ => vec![Surface::Speed, Surface::Toast, Surface::Events, Surface::SortMenu],
        };
        assert_eq!(order, want, "case {case}: the file's paint order");
        let images: &[&str] = match case {
            0 => &["MainWindow::glassset", "MainWindow::glasssecj", "MainWindow::langmenu / MenuPanel::picture"],
            1 => &["MainWindow::selwrap / ReviewPanel::glasssel", "MainWindow::selwrap / ReviewPanel::glassjump", "MainWindow::sctxmenu / MenuPanel::picture"],
            _ => &["MainWindow::glassspd", "MainWindow::sortmenu / MenuPanel::picture"],
        };
        for image in images {
            let found = items_with_id(&app, image);
            assert_eq!(found.len(), 1, "{image}");
            assert!(layers_round(&found[0]).is_empty(), "{image} lies in a layer: {:?}", layers_round(&found[0]));
        }
        if case == 2 {
            // The rig sees the layer round the popup's insides (its rounded clip and its fade).
            let body = items_with_id(&app, "MainWindow::spdbox");
            assert!(!body.is_empty() && body.iter().all(|i| !layers_round(i).is_empty()), "the rig must see the layer round the popup's insides");
        }
    }
}

/// Lane H: Settings' section list (English) fits the place the canvas keeps beside the big panel for a jump
/// list (`SIDE_LIST_W`), so opening it never grows a target mid-frame.
///
/// FALSIFIER: keep a narrower place (`SIDE_LIST_W` below the list's width), and this fails.
#[test]
fn the_section_list_fits_the_place_kept_for_a_jump_list() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    open_h(&app, Surface::Sections);
    let r = one_rect(&app, "MainWindow::secjump");
    assert!(r.2 <= glass_backdrop::SIDE_LIST_W && r.3 < 900.0, "the section list {r:?} fits the side list's place ({})", glass_backdrop::SIDE_LIST_W);
}

// ── Lane H, H5: the Review panel's hover preview (its frame on the big panels' glass) ───────────────────

/// The Review panel open with rows, and the hover preview published for a tile centred at `cy` with a box of
/// `w` x `h` (what `folder_grid::step_hover_preview` writes; the tile's own hover writes `sel-hover-cy`).
fn open_preview(app: &ui::MainWindow, cy: f32, w: f32, h: f32) {
    app.set_hover_to_preview(true);
    app.set_sel_open(true);
    crate::review_rows_tests::show_whole_list(app, review_rows(20));
    app.set_sel_hover_cy(cy);
    app.set_sel_preview_w(w);
    app.set_sel_preview_h(h);
    app.set_sel_preview_shown(true);
    frame(app);
}

/// Today's frame of the preview at `r`: the solid `Theme.base` rim and today's shadow.
fn assert_preview_todays(app: &ui::MainWindow, r: Rect4, what: &str) {
    let theme = app.global::<ui::Theme>();
    let (fills, shadows) = paint_at(app, r);
    assert!(fills.contains(&theme.get_base()), "{what}: today's solid frame in {fills:?}");
    assert!(fills.iter().all(|c| *c == theme.get_base() || c.alpha() == 0), "{what}: no other fill: {fills:?}");
    assert_eq!(shadows, [theme.get_shadow_control()], "{what}: today's shadow");
}

/// THE HOVER PREVIEW'S FRAME TAKES THE BIG PANELS' GLASS, DRAWN ROUND ITS PHOTO BOX: registered right after
/// the Review panel (nothing else up) at the card's drawn rectangle (window px) in the menu's material with the
/// panels' 11 px rim and its hover amount at 1; its hole is exactly the photo's ground as drawn (the frame inset
/// by its 6 px rim), and goes through the plan in device px, moving with the shape where Slint draws it; its image
/// is drawn 1:1 on its own tile once its slot is set, and then the frame has no fill and no shadow of its own
/// while the photo's ground stays `Theme.stage`; a frame without its tile paints today's solid frame; the old
/// blur is never asked for; another surface's slot never shows on it.
///
/// FALSIFIER: register it with no hover amount or a hole other than the photo's ground, leave the frame's fill
/// or shadow on while its glass is drawn, read another surface's slot, or count it in `d_legacy_frost`, and this
/// fails.
#[test]
fn the_hover_previews_frame_takes_the_big_panels_glass_round_its_photo_box() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2); // the row's start (Snap), as Rust publishes it
    let (bw, bh) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
    open_preview(&app, 400.0, bw, bh);
    let live = one_rect(&app, "MainWindow::hprev");
    let ground = one_rect(&app, "HoverPreview::hpground");
    assert!(live.2 > 300.0 && ground.2 > 280.0, "laid out: {live:?} {ground:?}");
    let d = scene(&app);
    assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), [Surface::Review, Surface::Preview], "after the Review panel");
    let s = d[1];
    assert_eq!(s.surf.material(), Material::BigPanel, "the big panels' glass (Q7-G since 16 November 2026)");
    assert!(!s.surf.thin(), "the panels' 11 px rim");
    assert_eq!(s.hover, 1.0, "held under the pointer");
    assert!(same_rect(s.rect, live), "pushed {:?}, drawn {live:?}", s.rect);
    assert_eq!(s.radius, crate::support::HOVER_RIM, "its corner is its rim (13 November)");
    let hole = s.hole.expect("its photo box is its hole");
    assert!(same_rect(hole, ground), "the hole {hole:?} is the photo's ground {ground:?}");
    // No slot yet: nothing drawn; today's solid frame.
    assert_eq!(items_with_id(&app, "MainWindow::glassprev").len(), 1, "mounted");
    assert!(image_of(&app, "MainWindow::glassprev").is_none_or(|(_, o)| o == 0.0), "no slot, nothing drawn");
    assert_preview_todays(&app, live, "no slot");
    let (d, tiles) = plan_frame(&app);
    let t = tiles.iter().find(|t| t.surf == Surface::Preview).expect("its tile");
    assert_eq!((t.params.hover[0], t.params.hover_look, t.params.frost), (0.0, falcon_gpu::glass::HoverLook::None, falcon_gpu::glass::Frost::None), "the big panels' glass (16 November 2026)");
    assert_eq!(t.params.rims[0], falcon_gpu::glass::ShapeRim::default());
    let th = t.hole.expect("planned with its hole");
    assert!(same_rect([th.x, th.y, th.w, th.h], ground), "device px at scale 1: {th:?}");
    let moved = falcon_gpu::glass::GlassShape { x: t.shape.x + 2.0, y: t.shape.y - 3.0, ..t.shape };
    let mh = glass_backdrop::hole_in_frame(t, &moved).expect("moved with it");
    assert_eq!((mh.x, mh.y, mh.w, mh.h), (th.x + 2.0, th.y - 3.0, th.w, th.h), "the hole moves with the shape");
    let ((x, y, w, h), o) = image_of(&app, "MainWindow::glassprev").expect("the glass image");
    assert_eq!(o, 1.0, "drawn");
    assert!(near(x, t.org[0] as f32) && near(y, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "1:1 on its tile");
    assert_on_glass(&app, live, "on its glass");
    let (fills, _) = paint_at(&app, ground);
    assert_eq!(fills, [app.global::<ui::Theme>().get_stage()], "the photo's ground is untouched");
    assert!(!glass_trial::d_legacy_frost(&d, &[]), "never the old blur, even without its tile");
    // A frame without its tile: today's solid frame again.
    glass_trial::set_d_slots(&app, &[], &d);
    flush();
    assert_preview_todays(&app, live, "a frame without the glass");
    // Another surface's slot never shows here.
    let other = glass_backdrop::DSurface { surf: Surface::Toast, hole: None, ..s };
    glass_trial::set_d_slots(&app, &glass_backdrop::plan(&[other], 1.0, &materials(), (4096, 4096)).expect("fits"), &[other]);
    flush();
    assert!(image_of(&app, "MainWindow::glassprev").is_none_or(|(_, o)| o == 0.0), "no glass without its own slot");
}

/// THE HOVER PREVIEW'S GLASS FOLLOWS THE TILE AND THE PHOTO IN EVERY FRAME. Its rectangle moves with the hovered
/// tile (y) and takes the photo's shape (size), with no easing. Each frame is run as the window runs it: the new
/// tile centre and box are written (by the tile's hover and the preview's step; nothing runs the `changed`
/// handlers after them), then Slint's start of frame (`ensure_tree_instantiated`, which runs them), then
/// `BeforeRendering` (the scene, the plan, the slots), then what the render reads: in every frame the rectangle
/// registered is the one drawn, its hole is the photo's ground drawn, the frame has no fill and no shadow of its
/// own and its glass image is drawn 1:1 on that frame's tile. No frame of the solid frame, none of a stale shape.
///
/// FALSIFIER: push the card's rectangle one change late (`changed glass-geo` pushing the previous value), or drop
/// the `changed` push (only `init`), and this fails.
#[test]
fn the_hover_previews_glass_follows_the_tile_and_the_photo_in_every_frame() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    let boxes: Vec<(f32, f32)> = [1.5f32, 0.75, 1.0, 2.0, 4.0 / 3.0].iter().map(|&a| crate::support::hover_card(1400.0, 900.0, a, 1.0).card).collect();
    open_preview(&app, 300.0, boxes[0].0, boxes[0].1);
    plan_frame(&app);
    let mut seen: Vec<Rect4> = Vec::new();
    for k in 0..=40usize {
        // The tile's hover and the preview's step write; no `changed` handler runs after them here.
        app.set_sel_hover_cy(120.0 + 17.0 * k as f32);
        let (w, h) = boxes[k % boxes.len()];
        app.set_sel_preview_w(w);
        app.set_sel_preview_h(h);
        // The frame starts, then BeforeRendering.
        frame(&app);
        let d = glass_trial::d_scene(&app);
        let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (4096, 4096)).expect("fits");
        glass_trial::set_d_slots(&app, &tiles, &d);
        // What this frame's render reads.
        let live = one_rect(&app, "MainWindow::hprev");
        let ground = one_rect(&app, "HoverPreview::hpground");
        let s = d.iter().find(|s| s.surf == Surface::Preview).unwrap_or_else(|| panic!("frame {k}: the preview is registered"));
        assert!(same_rect(s.rect, live), "frame {k}: registered {:?}, drawn {live:?}", s.rect);
        assert!(same_rect(s.hole.expect("its hole"), ground), "frame {k}: the hole {:?}, the ground drawn {ground:?}", s.hole);
        assert_on_glass(&app, live, &format!("frame {k}"));
        let t = tiles.iter().find(|t| t.surf == Surface::Preview).expect("its tile");
        let ((x, iy, w, h), o) = image_of(&app, "MainWindow::glassprev").expect("the glass image");
        assert_eq!(o, 1.0, "frame {k}: its glass is drawn");
        assert!(near(x, t.org[0] as f32) && near(iy, t.org[1] as f32) && near(w, t.canvas[2] as f32) && near(h, t.canvas[3] as f32), "frame {k}: 1:1 on this frame's tile");
        seen.push(live);
    }
    let distinct = |f: &dyn Fn(&Rect4) -> f32| {
        let mut v: Vec<f32> = seen.iter().map(f).collect();
        v.sort_by(f32::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        v.len()
    };
    let (ys, ws) = (distinct(&|r| r.1), distinct(&|r| r.2));
    assert!(ys >= 10 && ws >= 4, "the card moved {ys} and changed shape {ws} ways");
}

/// "TODAY'S" IN THE ROW "BIG PANELS", THE ROW "UNDER THE POINTER" ON SOLID, AND LEGACY BLUR: the preview registers
/// nothing, no glass image is mounted and its frame paints today's solid rim and shadow.
///
/// FALSIFIER: gate the preview on `glass-on` instead of `big-d` (in `d_scene` or the mount), or leave its fill to
/// `glass` alone, and this fails.
#[test]
fn the_hover_preview_stays_todays_with_todays_row_solid_or_blur() {
    for (what, glass, big, under) in [("Today's", true, false, 2), ("Solid", true, true, 0), ("Blur", false, true, 2)] {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(glass);
        app.set_glass_big(big);
        app.set_glass_under(under);
        let (bw, bh) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
        open_preview(&app, 400.0, bw, bh);
        assert!(scene(&app).iter().all(|s| s.surf != Surface::Preview), "{what}: not registered");
        assert_eq!(items_with_id(&app, "MainWindow::glassprev").len(), 0, "{what}: not mounted");
        assert_preview_todays(&app, one_rect(&app, "MainWindow::hprev"), what);
    }
}

/// The corner radii of what is drawn exactly at `r` (window px) with a corner of its own: a rounded clip, a
/// rectangle with corner radii, a drop shadow; each with its four corners (top-left, top-right, bottom-right,
/// bottom-left), logical px.
fn corners_at(app: &ui::MainWindow, r: Rect4) -> Vec<(&'static str, [f32; 4])> {
    use i_slint_core::items::{BorderRectangle, BoxShadow};
    let mut out = Vec::new();
    for it in all_items_now(app) {
        let g = it.geometry();
        let p = it.map_to_window(g.origin);
        if !(near(p.x, r.0) && near(p.y, r.1) && near(g.width(), r.2) && near(g.height(), r.3)) {
            continue;
        }
        if let Some(c) = it.downcast::<Clip>() {
            let c = c.as_pin_ref();
            out.push(("clip", [c.border_top_left_radius().get(), c.border_top_right_radius().get(), c.border_bottom_right_radius().get(), c.border_bottom_left_radius().get()]));
        } else if let Some(b) = it.downcast::<BorderRectangle>() {
            let b = b.as_pin_ref();
            out.push(("rectangle", [b.border_top_left_radius().get(), b.border_top_right_radius().get(), b.border_bottom_right_radius().get(), b.border_bottom_left_radius().get()]));
        } else if let Some(s) = it.downcast::<BoxShadow>() {
            let s = s.as_pin_ref();
            out.push(("shadow", [s.border_top_left_radius().get(), s.border_top_right_radius().get(), s.border_bottom_right_radius().get(), s.border_bottom_left_radius().get()]));
        }
    }
    out
}

/// 13 November 2026 (the owner: "the rounded corners does not fit the photo - either give the image a mask to fit
/// the rounding or reduce the rounding to fit the sharp corners"; the main session chose the second) — **THE HOVER
/// PREVIEW'S CORNER IS ITS RIM.** In the solid look (legacy blur; "Big panels" at Today's) and the glass look, the card's
/// rounded clip, its frame and its shadow all take `support::HOVER_RIM` (= `Theme.space-1h`, 6 px) on all four
/// corners, so the photo box's sharp corner is the centre of the frame's arc and the rim is as wide round the corner
/// as along the sides. With the glass, the surface registered for it takes the same radius and its planned glass
/// shape takes it times the scale (100, 125, 150 and 200 %). Every other panel keeps `Theme.radius`: the Review
/// panel beside it, as drawn and (with the glass) as registered.
///
/// FALSIFIER: drop `corner-radius: Theme.space-1h;` from `HoverPreview` (the frame and shadow go back to 12 px),
/// drop `s.radius = inset;` from `d_scene` (the glass keeps 12 px), or change `GlassPanel`'s default
/// `corner-radius` (the Review panel moves), and this fails.
#[test]
fn the_hover_previews_corner_is_its_rim() {
    let rim = crate::support::HOVER_RIM;
    for (what, glass, big) in [("Blur", false, true), ("Today's", true, false), ("Glass", true, true)] {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(glass);
        app.set_glass_big(big);
        app.set_glass_under(2);
        let (bw, bh) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
        open_preview(&app, 400.0, bw, bh);
        let theme = app.global::<ui::Theme>();
        assert_eq!(theme.get_space_1h(), rim, "premise: the rim is one number");
        let live = one_rect(&app, "MainWindow::hprev");
        let c = corners_at(&app, live);
        eprintln!("{what}: the preview's corners {c:?}");
        for kind in ["clip", "rectangle", "shadow"] {
            assert!(c.iter().any(|(k, _)| *k == kind), "{what}: the card's {kind} is found: {c:?}");
        }
        for (k, v) in &c {
            assert!(v.iter().all(|r| (r - rim).abs() < 1e-4), "{what}: the card's {k} has corners {v:?}, not the rim's {rim}");
        }
        let sel = one_rect(&app, "MainWindow::selwrap / ReviewPanel::selpanel");
        let cs = corners_at(&app, sel);
        assert!(cs.iter().any(|(k, _)| *k == "clip"), "{what}: the Review panel's clip is found: {cs:?}");
        for (k, v) in &cs {
            assert!(v.iter().all(|r| (r - theme.get_radius()).abs() < 1e-4), "{what}: the Review panel's {k} has corners {v:?}, not Theme.radius");
        }
        let d = scene(&app);
        let prev = d.iter().find(|s| s.surf == Surface::Preview);
        if !(glass && big) {
            assert!(prev.is_none(), "{what}: no glass registered");
            continue;
        }
        let prev = *prev.expect("the preview is registered");
        assert_eq!(prev.radius, rim, "the registered glass's corner is the rim");
        let review = d.iter().find(|s| s.surf == Surface::Review).expect("the Review panel is registered");
        assert_eq!(review.radius, theme.get_radius(), "the Review panel's glass keeps Theme.radius");
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let tiles = glass_backdrop::plan(&d, scale, &materials(), (8192, 8192)).expect("fits");
            let t = tiles.iter().find(|t| t.surf == Surface::Preview).expect("its tile");
            assert!((t.shape.radius - rim * scale).abs() < 1e-4, "at {scale}: the glass shape's corner {} is not the rim's {}", t.shape.radius, rim * scale);
            let h = t.hole.expect("its hole");
            assert!((h.x - t.shape.x - t.shape.radius).abs() < 1e-3 && (h.y - t.shape.y - t.shape.radius).abs() < 1e-3, "at {scale}: the hole's corner is the arc's centre");
        }
    }
}

/// THE HOVER PREVIEW'S GLASS IN PAINT ORDER, OUTSIDE EVERY LAYER: the Review panel, the toast, a floating EXIF
/// panel, then the preview (after the floating EXIF panels in the file, before the menus; the notifications
/// panel and every menu take the preview down, `hover-preview-live`): its glass reads all of them beneath it. Its image lies outside every layer; the rig sees the layer
/// round the photo's ground (the frame's rounded clip).
///
/// FALSIFIER: mount the preview's glass inside the card's `GlassPanel` (its rounded clip), give it `visible:`
/// beside its opacity, or register it before the floating EXIF panels, and this fails.
#[test]
fn the_hover_previews_glass_lies_outside_every_layer_after_the_floating_panels() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    app.set_motion_ui(true);
    app.set_toast_text("Flagged — IMG_1017.JPG".into());
    app.set_toast_show(true);
    panels(&app, &[(1000.0, 120.0)]);
    let (bw, bh) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
    open_preview(&app, 400.0, bw, bh);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(60));
    flush();
    let order: Vec<Surface> = scene(&app).iter().map(|s| s.surf).collect();
    assert_eq!(order, [Surface::Review, Surface::Toast, Surface::FloatExif(0), Surface::Preview], "the file's paint order");
    for image in ["MainWindow::selwrap / ReviewPanel::glasssel", "MainWindow::glassprev"] {
        let found = items_with_id(&app, image);
        assert_eq!(found.len(), 1, "{image}");
        assert!(layers_round(&found[0]).is_empty(), "{image} lies in a layer: {:?}", layers_round(&found[0]));
    }
    let ground = items_with_id(&app, "HoverPreview::hpground");
    assert!(!ground.is_empty() && ground.iter().all(|i| !layers_round(i).is_empty()), "the rig must see the layer round the photo's ground");
}

// ── 13 November: the pill-style switch's track as a DARK GLASS 55 on the trial's clear glass. ──────────────

/// DARK GLASS 55: the track black at 55 %, the hairline white at 10 %.
/// No line: what `seg_track` reports for a switch that draws none (B4: every `SegPill` with the new glass).
const NO_LINE: slint::Color = slint::Color::from_argb_u8(0, 0, 0, 0);
/// DARK GLASS 55 and, with the new glass, no line round it (B4, the owner: "remove that inner line only keep the
/// glass's lit edge").
const SEG_GLASS: (slint::Color, slint::Color) = (slint::Color::from_argb_u8(0x8c, 0, 0, 0), NO_LINE);

/// Today's track and hairline (`Theme.well`, `Theme.border-strong`).
fn seg_today(app: &ui::MainWindow) -> (slint::Color, slint::Color) {
    let t = app.global::<ui::Theme>();
    (t.get_well(), t.get_border_strong())
}

/// A rectangle item's fill, line colour and line width (a plain `Rectangle` draws no line).
fn painted(it: &ItemRc) -> (slint::Color, slint::Color, f32) {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, Rectangle};
    if let Some(r) = it.downcast::<BorderRectangle>() {
        let r = r.as_pin_ref();
        (r.background().color(), r.border_color().color(), r.border_width().get())
    } else if let Some(r) = it.downcast::<BasicBorderRectangle>() {
        let r = r.as_pin_ref();
        (r.background().color(), r.border_color().color(), r.border_width().get())
    } else if let Some(r) = it.downcast::<Rectangle>() {
        (r.as_pin_ref().background().color(), NO_LINE, 0.0)
    } else {
        panic!("not a rectangle")
    }
}

/// The first item under `item` (itself excluded) carrying the element id `id`.
fn within(item: &ItemRc, id: &str) -> Option<ItemRc> {
    let mut c = item.first_child();
    while let Some(ch) = c {
        let n = ch.element_count().unwrap_or(0);
        if (0..n).any(|k| ch.element_type_names_and_ids(k).is_some_and(|v| v.iter().any(|(_, i)| i.as_str() == id))) {
            return Some(ch);
        }
        if let Some(f) = within(&ch, id) {
            return Some(f);
        }
        c = ch.next_sibling();
    }
    None
}

/// The track and the line round it that the `SegPill` `id` paints: with legacy blur its root rectangle's fill and
/// border (the box is the track); with the new glass (B4) the fill of its track `trk`, drawn inside the box, and the
/// line of none (the root draws nothing). `NO_LINE` where no line is drawn.
fn seg_track(app: &ui::MainWindow, id: &str) -> (slint::Color, slint::Color) {
    let found = items_with_id(app, id);
    assert_eq!(found.len(), 1, "one {id}");
    let (fill, line, w) = painted(&found[0]);
    if fill.alpha() == 0 && w == 0.0 {
        let trk = within(&found[0], "SegPill::trk").unwrap_or_else(|| panic!("{id}: the box draws nothing and has no track"));
        let (t, tl, tw) = painted(&trk);
        return (t, if tw > 0.0 { tl } else { NO_LINE });
    }
    (fill, if w > 0.0 { line } else { NO_LINE })
}

/// The reference for `SegTrack.fade`: `a` fading out under `b` fading in, as one straight-alpha colour.
fn seg_fade(a: slint::Color, b: slint::Color, k: f32) -> [f32; 4] {
    let (wa, wb) = (f32::from(a.alpha()) / 255.0 * (1.0 - k), f32::from(b.alpha()) / 255.0 * k);
    let al = wa + wb;
    let ch = |x: u8, y: u8| (f32::from(x) * wa + f32::from(y) * wb) / al;
    [ch(a.red(), b.red()), ch(a.green(), b.green()), ch(a.blue(), b.blue()), al * 255.0]
}

fn seg_near(got: slint::Color, want: [f32; 4]) -> bool {
    let g = [got.red(), got.green(), got.blue(), got.alpha()].map(f32::from);
    g.iter().zip(want).all(|(x, y)| (x - y).abs() <= 1.0)
}

/// The left pill with a RAW (the two-cell switch), on the trial's glass, Pills layout, the row "Under the
/// pointer" at `under`; with its glass slot planned for its rectangle when `slot`.
fn seg_pill_app(glass: bool, under: i32, slot: bool) -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(glass);
    app.set_glass_pills(true);
    app.set_glass_under(under);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
    frame(&app);
    assert!(app.get_lpill_mounted(), "the left pill shows");
    if slot {
        app.set_glass_lpill(scene_slot(&app, SceneHost::LeftPill.index()));
        frame(&app);
    }
    app
}

/// THE LEFT PILL'S SWITCH: A DARK GLASS ON ITS CLEAR GLASS, EASING BACK WITH THE PILL (13 November, the owner:
/// "use dark glass 55 for the ones that are on clear glass (non-hover state of the raw/jpg panel) and any clear
/// panel only the rest stay as is for now"). On its glass at rest the track is black at 55 %. Under the pointer on
/// Snap the pill takes its dark fill and the track eases to today's `Theme.well` with the pill's own hover amount
/// (half-way: exactly the fade at that amount; fully: today's), and back when the pointer leaves. On Solid it follows
/// the pill's solid surface likewise. Calm and Lift keep the pill clear, so the track stays a dark glass. A frame
/// without the pill's glass is today's track. With the new glass there is no line round the track in any of these
/// states (B4); legacy blur keeps today's track and its `Theme.border-strong` line.
///
/// FALSIFIER: paint `Theme.well` whatever the host passes, ease the track on its own clock or flip it on
/// `hot`, let Lift's hover amount reach it, keep the dark glass in a frame without the glass, or draw the line with
/// the new glass, and this fails.
#[test]
fn the_left_pills_switch_is_a_dark_glass_on_its_clear_glass() {
    let id = "MainWindow::lpseg";
    // Snap: at rest, half-way, fully under the pointer, and back.
    let app = seg_pill_app(true, 2, true);
    assert_eq!(seg_track(&app, id), SEG_GLASS, "at rest on its glass: DARK GLASS 55, no line");
    let today = (seg_today(&app).0, NO_LINE);
    let sw = one_rect(&app, id);
    hover(&app, sw.0 + 4.0, sw.1 + sw.3 / 2.0);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    flush();
    let k = glass_registry::scene_report(&app, SceneHost::LeftPill).hover;
    assert!(k > 0.05 && k < 0.95, "premise: half-way under the pointer ({k})");
    let (t, h) = seg_track(&app, id);
    assert!(seg_near(t, seg_fade(SEG_GLASS.0, today.0, k)), "half-way ({k}): the track {t:?} is the fade at the pill's amount");
    assert_eq!(h, NO_LINE, "half-way ({k}): no line");
    assert!(t.alpha() > SEG_GLASS.0.alpha() && t.alpha() < 255, "half-way: between the two ({t:?})");
    settle();
    assert_eq!(glass_registry::scene_report(&app, SceneHost::LeftPill).hover, 1.0, "premise: fully under the pointer");
    assert_eq!(seg_track(&app, id), today, "fully under the pointer on Snap: today's track, no line");
    hover(&app, 700.0, 300.0);
    settle();
    assert_eq!(seg_track(&app, id), SEG_GLASS, "the pointer gone: a dark glass again");
    // Solid: the pill's solid surface, eased; Calm and Lift: the pill stays clear.
    for (under, what, want) in [(0, "Solid", today), (1, "Calm", SEG_GLASS), (3, "Lift", SEG_GLASS)] {
        let app = seg_pill_app(true, under, true);
        assert_eq!(seg_track(&app, id), SEG_GLASS, "{what}, at rest: DARK GLASS 55");
        let sw = one_rect(&app, id);
        hover(&app, sw.0 + 4.0, sw.1 + sw.3 / 2.0);
        settle();
        assert_eq!(seg_track(&app, id), want, "{what}, fully under the pointer");
    }
    // A frame without the pill's glass, and legacy blur: today's.
    assert_eq!(seg_track(&seg_pill_app(true, 2, false), id), today, "a frame without the glass: today's track");
    let blur = boot(1440.0, 900.0);
    blur.set_empty_state(false);
    blur.set_glass_on(false);
    blur.set_raw_open(true);
    blur.set_raw_min(false);
    blur.set_cur_has_raw(true);
    frame(&blur);
    assert_eq!(seg_track(&blur, "MainWindow::rawseg"), seg_today(&blur), "Blur: today's track and its line");
}

/// A/B COMPARE'S TWO SWITCHES AND THE TODAY'S-LAYOUT RAW PANEL'S: on their host's clear glass, a dark glass.
/// The Compare bar (AB6) rests on the floating EXIF panels' hovered look, so its switches follow it there: on
/// Snap (its dark fill, held) today's solid dark wells, on Solid today's (its solid face), on Calm and Lift
/// (the glass stays clear) a dark glass; the pointer on the bar changes none of it; without its glass, and
/// with legacy blur, today's. The RAW panel (the row "Panels" at Today's): a dark glass at rest on its glass, today's
/// fully under the pointer on Snap, today's without its glass. With the new glass no track has a line (B4); with
/// legacy blur today's `Theme.border-strong` line.
///
/// FALSIFIER: leave a host's switch on today's track on clear glass, keep the bar's switches a dark glass on
/// Snap, keep the dark glass in a frame without the host's glass, or draw the line with the new glass, and this fails.
#[test]
fn the_compare_bars_and_the_raw_panels_switches_are_a_dark_glass_on_clear_glass() {
    for (glass, under) in [(true, 0), (true, 1), (true, 2), (true, 3), (false, 2)] {
        let app = compare_app(glass);
        app.set_glass_under(under);
        frame(&app);
        let today = if glass { (seg_today(&app).0, NO_LINE) } else { seg_today(&app) };
        let ids = ["MainWindow::cmpwheel", "MainWindow::cmpraw"];
        for id in ids {
            assert_eq!(seg_track(&app, id), today, "glass {glass}, under {under}, no slot yet: today's track ({id})");
        }
        if glass {
            let d = glass_trial::d_scene(&app);
            glass_trial::set_d_slots(&app, &glass_backdrop::plan(&d, 1.0, &materials(), (2048, 2048)).expect("fits"), &d);
            flush();
            // 16 November 2026 (small panels, AB6 reverted): at rest the bar is clear glass on every step, so its switches
            // are dark glass; under the pointer the bar does what a corner pill does (Solid: its solid face; Snap: its dark
            // fill), and on those two steps they are today's solid wells, as on a hovered floating EXIF panel.
            for id in ids {
                assert_eq!(seg_track(&app, id), SEG_GLASS, "under {under}, at rest on the bar's glass ({id})");
            }
            let r = one_rect(&app, "MainWindow::ctlbar");
            hover(&app, r.0 + 3.0, r.1 + r.3 / 2.0);
            settle();
            let want = if under == 1 || under == 3 { SEG_GLASS } else { today };
            for id in ids {
                assert_eq!(seg_track(&app, id), want, "under {under}, the bar under the pointer ({id})");
            }
        }
    }
    // The RAW panel, Today's layout, Snap.
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(false);
    app.set_glass_under(2);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
    frame(&app);
    let today = (seg_today(&app).0, NO_LINE);
    let id = "MainWindow::rawseg";
    assert_eq!(seg_track(&app, id), today, "without its glass: today's track");
    app.set_glass_raw(scene_slot(&app, SceneHost::Raw.index()));
    frame(&app);
    assert_eq!(seg_track(&app, id), SEG_GLASS, "at rest on its glass: DARK GLASS 55");
    let sw = one_rect(&app, id);
    hover(&app, sw.0 + 4.0, sw.1 + sw.3 / 2.0);
    settle();
    assert_eq!(seg_track(&app, id), today, "fully under the pointer on Snap: today's track");
}

/// A9 (16 November 2026), the owner's "version 1" ("I want consistency, so these icons must be the same in all
/// places"): THE INFO PANEL'S ACTION ROW IS ONE ROW IN EVERY VIEW. For the same inputs (at rest, Flag on, a selection
/// armed), the detailed (full) view's row has what the normal view's has: the darker patch under Flag and Reject, the
/// rim rule (`clean`), the lit armed row and the light under it; and the real backdrop, which draws the full view,
/// carries the same patch (at the buttons' rectangles, the scene model's radius and levels) and the light.
/// FALSIFIER (run): the patch left out of the detailed view (`!full` back in `d_scene`'s backing condition): "the full
/// view: the darker patch under Flag and Reject".
#[test]
fn the_info_panels_row_is_the_same_in_the_normal_and_the_detailed_view() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    for (state, flagged, armed) in [("at rest", false, false), ("Flag on", true, false), ("armed", false, true)] {
        app.set_flagged(flagged);
        app.set_count_selected(if armed { 12 } else { 0 });
        let mut rows = vec![];
        for view in [1, 2] {
            open_info(&app, view, 8);
            frame(&app);
            rows.push((app.get_glass_back_on(), app.get_glass_rowlight_on(), app.invoke_info_row_lit(true), app.invoke_info_row_clean(true), app.get_glass_back_flag(), app.get_glass_back_rej()));
            if view == 2 {
                let full: Vec<_> = scene(&app).into_iter().filter(|s| s.surf == Surface::InfoFull).collect();
                assert_eq!(full.len(), 1, "{state}: the full view on the real backdrop");
                if armed {
                    assert!(full[0].backing.is_none(), "{state}: no patch while armed (the light instead)");
                    let l = full[0].light.expect("the full view: the light under the armed row");
                    assert_eq!([l.x, l.y, l.w, l.h], win_px(&app, app.get_glass_rowlight()), "{state}: the light at the row, window px");
                } else {
                    let b = full[0].backing.expect("the full view: the darker patch under Flag and Reject");
                    assert_eq!(b.rects, [win_px(&app, app.get_glass_back_flag()), win_px(&app, app.get_glass_back_rej())], "{state}: under Flag and Reject");
                    assert_eq!((b.radius, b.level), (glass_trial::BUTTON_RADIUS, falcon_gpu::glass::BACKING_V), "{state}: the scene model's radius and levels");
                    assert!(full[0].light.is_none(), "{state}: no light at rest");
                }
            }
        }
        let (a, b) = (&rows[0], &rows[1]);
        assert_eq!((a.0, a.1, a.2, a.3), (b.0, b.1, b.2, b.3), "{state}: the row's patch, light, lit and clean rules differ between the views");
        assert_eq!((a.4.w > 0.0, a.5.w > 0.0), (b.4.w > 0.0, b.5.w > 0.0), "{state}: which buttons have a patch");
    }
}

// ── B4 (19 November 2026): the small switch is the seg slider with the new glass; the tile badges' hover wash ──────

/// The RAW panel in the row "Panels" at Today's, with a RAW, the look chosen.
fn raw_panel_app(glass: bool) -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(glass);
    app.set_glass_pills(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
    frame(&app);
    app
}

/// The first element called `id` whose top-left lies in `b`.
fn one_in(app: &ui::MainWindow, id: &str, b: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
    E::find_by_element_id(app, id).map(|e| rect(&e)).find(|r| r.0 >= b.0 - 0.01 && r.0 <= b.0 + b.2 && r.1 >= b.1 - 0.01 && r.1 <= b.1 + b.3)
}

/// B4 (the owner, on the JPG | RAW switch: "the jpg raw switch actually had no spacing between the hover and the
/// active, which is incorrect - it also must comply with the consistency requirement of all seg slider instances";
/// "remove that inner line only keep the glass's lit edge"): WITH THE NEW GLASS EVERY `SegPill` IS FALCON'S SEG SLIDER.
/// For its four users (Compare's Browse | Zoom and format | RAW, the RAW panel's, the corner pill's) at 100, 125, 150,
/// 175 and 200 %: no line; the box keeps its host's height down (26 px; Compare's bar and the corner pill give the floor
/// of 26 px in whole real pixels, B4's whole-pixel job); across it is the track ("the track gives", B4's
/// follow-up: a whole number of real pixels, no spare pixel beside the track), the track's left edge on the next whole
/// real pixel at or right of the box's; the track's top and bottom edges on whole real pixels, less than one real pixel
/// inside the box;
/// the chosen cell is one distance from the track's top and bottom edges and from the track's left edge or the other
/// cell, and two cells and three distances fill the track's width; the distance is the nearest whole number of real
/// pixels to 2 px and a cell is whole real pixels wide. (The lane `stage_look_pill.rs` measures the same in the drawn
/// pixels.)
///
/// FALSIFIER: the line back with the new glass (`border-width: root.glass ? 0px : 1px` to `1px`), the box at the host's
/// room with the new glass (`width: root.room` alone), or the cells touching (`root.gap` out of the handle's `x`), and
/// this fails.
#[test]
fn every_small_switch_is_the_seg_slider_with_the_new_glass() {
    let cmp = compare_app(true);
    let raw = raw_panel_app(true);
    let pill = seg_pill_app(true, 2, true);
    for (app, id) in [(&cmp, "MainWindow::cmpwheel"), (&cmp, "MainWindow::cmpraw"), (&raw, "MainWindow::rawseg"), (&pill, "MainWindow::lpseg")] {
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            app.global::<ui::Theme>().set_device_scale(s);
            frame(app);
            settle(); // the chosen cell glides to its new place
            let key = format!("{id} at {:.0} %", s * 100.0);
            assert_eq!(seg_track(app, id).1, NO_LINE, "{key}: no line");
            let b = one_rect(app, id);
            let want_h = if id == "MainWindow::rawseg" { 26.0 } else { (26.0 * s).floor() / s };
            assert!((b.3 - want_h).abs() < 1e-3, "{key}: the box is its host's height ({} px, want {want_h})", b.3);
            let trk = one_in(app, "SegPill::trk", b).unwrap_or_else(|| panic!("{key}: the track"));
            let hd = one_in(app, "SegPill::handle", b).unwrap_or_else(|| panic!("{key}: the chosen cell"));
            let (px, gap) = (1.0 / s, (2.0 * s).round() / s);
            let whole = |v: f32| (v * s - (v * s).round()).abs() < 0.01;
            let eq = |a: f32, b: f32| (a - b).abs() < 0.01 * px;
            for (what, v) in [("left", trk.0), ("top", trk.1), ("right", trk.0 + trk.2), ("bottom", trk.1 + trk.3), ("a cell's width", hd.2)] {
                assert!(whole(v), "{key}: the track's {what} on a whole real pixel ({})", v * s);
            }
            assert!(whole(b.2) && eq(trk.2, b.2), "{key}: the box is the track across ({} and {} px)", b.2, trk.2);
            assert!(trk.0 - b.0 > -0.01 * px && trk.0 - b.0 < px, "{key}: the track's left edge {} from the box's", trk.0 - b.0);
            let ins = [trk.1 - b.1, b.1 + b.3 - (trk.1 + trk.3)];
            assert!(ins.iter().all(|&v| v > -0.01 * px && v < px), "{key}: the track's top and bottom less than one real pixel inside the box ({ins:?})");
            let left = hd.0 - trk.0;
            assert!(eq(left, gap) || eq(left, 2.0 * gap + hd.2), "{key}: the chosen cell {left} from the track's left (distance {gap})");
            assert!(eq(hd.1 - trk.1, gap) && eq(trk.1 + trk.3 - (hd.1 + hd.3), gap), "{key}: one distance above and below the cell");
            assert!(eq(trk.2, 2.0 * hd.2 + 3.0 * gap), "{key}: two cells and three distances fill the track ({} vs {})", trk.2, 2.0 * hd.2 + 3.0 * gap);
        }
        app.global::<ui::Theme>().set_device_scale(1.0);
    }
}

/// B4: WITH LEGACY BLUR THE SMALL SWITCH IS TODAY'S, exactly: the box is the track with today's 1 px `Theme.border-strong`
/// line, no track of the new glass's inside it, and the chosen cell (`legacy-handle`) 2 px in from the box, (box - 4 px)
/// / 2 wide and 22 px high, the cells touching (Compare's two and the RAW panel's).
///
/// FALSIFIER: draw the new glass's track with legacy blur (the hosts' `glass: root.glass-on` to `true`, or the
/// wrapper's `!root.glass` out), or move the legacy cells, and this fails.
#[test]
fn the_small_switch_with_legacy_blur_is_todays() {
    let cmp = compare_app(false);
    let raw = raw_panel_app(false);
    for (app, id) in [(&cmp, "MainWindow::cmpwheel"), (&cmp, "MainWindow::cmpraw"), (&raw, "MainWindow::rawseg")] {
        assert_eq!(seg_track(app, id), seg_today(app), "{id}: today's track and line");
        let b = one_rect(app, id);
        assert!(one_in(app, "SegPill::trk", b).is_none(), "{id}: no track of the new glass's");
        let hd = one_in(app, "SegPill::legacy-handle", b).unwrap_or_else(|| panic!("{id}: the chosen cell"));
        let e = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(e(hd.1 - b.1, 2.0) && e(hd.3, b.3 - 4.0) && e(hd.2, (b.2 - 4.0) / 2.0), "{id}: today's cell {hd:?} in {b:?}");
        assert!(e(hd.0 - b.0, 2.0) || e(hd.0 - b.0, 2.0 + hd.2), "{id}: the chosen cell 2 px in or touching the other ({hd:?} in {b:?})");
    }
}

/// The wash colour of the corner badge `id` (`GridThumb::fwash`, `SelTile::rwash`...) on tile `k` (tree order).
fn wash(app: &ui::MainWindow, id: &str, k: usize) -> slint::Color {
    let found = items_with_id(app, id);
    painted(found.get(k).unwrap_or_else(|| panic!("{id} {k} ({} found)", found.len()))).0
}

/// The centre of tile `k`'s badge `ta` (its touch area: `GridThumb::fta`, `SelTile::fbta`...) for the tile rects `tiles`.
fn badge_at(app: &ui::MainWindow, ta: &str, tile: (f32, f32, f32, f32)) -> (f32, f32) {
    let b = one_in(app, ta, tile).unwrap_or_else(|| panic!("{ta} on the tile {tile:?}"));
    (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0)
}

/// B4 (19 November 2026; the owner: "the new lighter badges (flag, reject) has no hover effect - it needs one"): WITH
/// THE NEW GLASS A TILE'S FLAG AND REJECT BADGES WASH UNDER THE POINTER, AS `CullButton` DOES ("A HOVER IS THE REST FACE
/// WASHED BY Theme.hover"). In the grid dock (`GridThumb`) and the Review panel (`SelTile`), each badge on its own: the
/// pointer on the tile's picture leaves the faces as they are; the pointer on a badge that is not set washes its face
/// with `Theme.hover`, eased (`Theme.anim`: part of the way after 50 ms); a set badge takes no wash; marking switched
/// off (`edits-enabled` false) takes it away. With legacy blur there is no wash.
///
/// FALSIFIER: key the wash on the tile's hover (`root.hot`, `jta.has-hover`) instead of the badge's, drop
/// `!root.item.flag` / `!root.item.reject` (a wash on a set badge), drop `root.edits-enabled`, or mount it with legacy
/// blur, and this fails.
#[test]
fn a_tiles_badges_wash_under_the_pointer_with_the_new_glass() {
    for glass in [true, false] {
        // The grid dock: tile 0 flagged and rejected, tile 1 neither.
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(glass);
        app.set_grid_open(true);
        app.set_grid_cols(3);
        app.set_grid_win_y(8.0);
        let items: Vec<ui::FilmItem> = (0..3)
            .map(|i| ui::FilmItem { badge: "JPG".into(), number: slint::format!("{i}"), idx: i, valid: true, flag: i == 0, reject: i == 0, ..Default::default() })
            .collect();
        app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
        // The Review panel beside it: tile 0 flagged and rejected, tile 1 neither.
        app.set_sel_open(true);
        let mk = |i: i32| ui::FilmItem { idx: i, badge: "HEIC".into(), valid: true, flag: i == 0, reject: i == 0, ..Default::default() };
        crate::review_rows_tests::show_whole_list(&app, slint::ModelRc::new(slint::VecModel::from(vec![ui::SelTileRow { a: mk(0), b: mk(1), has_b: true }])));
        hover(&app, 700.0, 450.0);
        frame(&app);
        let hover_c = app.global::<ui::Theme>().get_hover();
        for (tile, flag_ta, rej_ta, fw, rw) in [
            ("GridThumb", "GridThumb::fta", "GridThumb::rta", "GridThumb::fwash", "GridThumb::rwash"),
            ("SelTile", "SelTile::fbta", "SelTile::rbta", "SelTile::fwash", "SelTile::rwash"),
        ] {
            // One of the two at a time (the Review panel lies over the grid dock).
            app.set_sel_open(tile == "SelTile");
            app.set_grid_open(tile == "GridThumb");
            hover(&app, 700.0, 450.0);
            frame(&app);
            let tiles: Vec<_> = E::find_by_element_type_name(&app, tile).map(|e| rect(&e)).filter(|r| r.2 > 1.0).collect();
            assert!(tiles.len() >= 2, "{tile}: two tiles mounted");
            if !glass {
                frame(&app);
                assert!(items_with_id(&app, fw).is_empty() && items_with_id(&app, rw).is_empty(), "{tile}: no wash with legacy blur");
                continue;
            }
            let t1 = tiles[1];
            // The pointer on tile 1's picture: its badges show, their faces as they are.
            hover(&app, t1.0 + t1.2 / 2.0, t1.1 + t1.3 * 0.6);
            settle();
            assert_eq!((wash(&app, fw, 1).alpha(), wash(&app, rw, 1).alpha()), (0, 0), "{tile}: the tile's hover is not the badges'");
            for (ta, w, other) in [(flag_ta, fw, rw), (rej_ta, rw, fw)] {
                let (x, y) = badge_at(&app, ta, t1);
                hover(&app, x, y);
                hover(&app, x + 0.25, y); // the badge takes the pointer once the tile shows it
                let _ = wash(&app, w, 1); // an animation starts when its property is first read
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
                flush();
                let mid = wash(&app, w, 1).alpha();
                assert!(mid > 0 && mid < hover_c.alpha(), "{tile} {w}: eased, part of the way after 50 ms ({mid})");
                settle();
                assert_eq!(wash(&app, w, 1), hover_c, "{tile} {w}: the pointer on the badge washes it with Theme.hover");
                assert_eq!(wash(&app, other, 1).alpha(), 0, "{tile} {other}: only the badge under the pointer");
                // Marking switched off (a sheet open): no wash.
                app.set_settings_open(true);
                settle();
                assert_eq!(wash(&app, w, 1).alpha(), 0, "{tile} {w}: no wash with marking switched off");
                app.set_settings_open(false);
                settle();
            }
            // Tile 0's set badges: no wash under the pointer.
            let t0 = tiles[0];
            hover(&app, t0.0 + t0.2 / 2.0, t0.1 + t0.3 * 0.6);
            for (ta, w) in [(flag_ta, fw), (rej_ta, rw)] {
                let (x, y) = badge_at(&app, ta, t0);
                hover(&app, x, y);
                hover(&app, x + 0.25, y);
                settle();
                assert_eq!(wash(&app, w, 0).alpha(), 0, "{tile} {w}: a set badge takes no wash");
            }
            hover(&app, 700.0, 450.0);
            settle();
        }
    }
}

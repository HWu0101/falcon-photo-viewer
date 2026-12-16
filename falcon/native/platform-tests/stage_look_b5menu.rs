//! B5 part 1c (22 November 2026): the photo menu on a roll tile beside the photo menu on a grid tile, pictures for
//! measuring (`FALCON_LOOK_B5MENU=<folder>`). The REAL main window drawn offscreen by the patched renderer, twice per
//! state: (1) the Library with a roll of nine generated photos in a 3 by 3 block (the roll's own GPU pass, its 4 px
//! gaps), a REAL right press on its middle tile, the window's own open site (`tile-menu`), the rig's `roll-tile-menu`
//! publishing the facts the roll's populate publishes (`roll_menu.rs`); (2) THE REFERENCE: the photo view with its
//! grid dock, a REAL right press on a grid tile (its `ctx` open site), the same facts. Single (no selection) and plural
//! (the clicked tile and two more chosen: their rims drawn as each draws them), over dark and over bright photos, the
//! new glass and legacy blur, 100 % and 150 %. Each frame is raw RGBA (`<name>.rgba`, `<name>.size`: device width,
//! height), and `<name>.menu`: the pointer, the menu's panel and every row (`MenuItem`, `MenuHeader`) in device
//! pixels, with its words and whether it is enabled; `b5menu.py` crops and measures them. The rig plans no glass
//! slots (that is `glass_trial.rs`, the app's), so the menus in the new glass are drawn in the look a menu has before
//! its slot is planned, the same for both: the rows' geometry is the new glass's (`tight`). Generated pictures only;
//! it checks nothing.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{halo_margin, Instance, RollRenderer, Style, Tier, HALO};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use slint::platform::PointerEventButton;
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;

/// A generated photo, all dark (about 10 to 40 of 255) or all bright (about 200 to 250), with a little texture.
fn toned(w: u32, h: u32, seed: u32, bright: bool) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let base = if bright { 200u32 } else { 10 };
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)) >> 9;
        p.r = (base + x * 20 / w.max(1) + (n & 7)) as u8;
        p.g = (base + y * 20 / h.max(1) + ((n >> 3) & 7)) as u8;
        p.b = (base + 10 + ((n >> 6) & 15)) as u8;
        p.a = 255;
    }
    Image::from_rgba8(buf)
}

/// The facts the roll's populate (`roll_menu.rs`) and the open folder's (`clipboard::populate`) hand the menu's door
/// for a photo named p000004 with three stars (single) or three chosen photos (plural), in the reference's words, handed
/// to the same door (`photo_menu::set_facts`: the Library's source while the roll's facts are there).
pub(super) fn facts(ui: &MainWindow, plural: bool, roll: bool) {
    let n = if plural { 3 } else { 0 };
    ui.set_reveal_verb("Reveal in Explorer".into());
    crate::photo_menu::set_facts(ui, |m| {
        m.header = if plural { "3 images" } else { "p000004" }.into();
        m.plural = plural;
        m.tile_selected = plural;
        m.rate_label = if plural { "Rate 3" } else { "Rating" }.into();
        m.rating = 3;
        m.flag = false;
        m.reject = false;
        m.bulk_flag_label = "Flag 3".into();
        m.bulk_reject_label = "Reject 3".into();
        m.bulk_unmark_label = "Unmark 3".into();
        m.clear_sel_label = if plural { "Clear selection (3)" } else { "Clear selection" }.into();
        m.reveal_label = "Reveal 3 in Explorer".into();
        m.bulk_rot_cw_label = "Rotate 3 right".into();
        m.bulk_rot_ccw_label = "Rotate 3 left".into();
        m.bulk_delete_label = "Delete 3 photos…".into();
        m.delete_asks = true;
        m.copy_fmt_label = "Copy JPG".into();
        m.has_finished = true;
        m.has_raw = false;
        m.rank_mode = 0;
        m.bulk_copy_fin_label = "Copy JPG (3)".into();
        m.bulk_copy_raw_label = "Copy RAW".into();
        m.bulk_copy_both_label = "Copy both".into();
        m.bulk_copy_fin_on = true;
        m.bulk_copy_raw_on = false;
        m.bulk_copy_both_on = false;
        m.has_manifest = (!roll).then_some(false); // the open folder's record; over the Library none is stated
        m.sel_new_label = "Select new / edited".into();
        m.roll = roll.then_some(crate::photo_menu::RollFacts { armed: plural, count: n, uniform: -1, flag_sets: true, reject_sets: true, choose: true, photos: 9 });
    });
    ui.set_count_selected(if roll { 0 } else { n });
    ui.set_bulk_uniform_rating(-1);
}

fn write(folder: &Path, name: &str, r: &Rig, px: &[u8], phys: (u32, u32), scale: f32, pointer: (f32, f32)) {
    std::fs::write(folder.join(format!("{name}.rgba")), px).expect("a frame");
    std::fs::write(folder.join(format!("{name}.size")), format!("{} {}", phys.0, phys.1)).expect("its size");
    let d = |v: f32| (v * scale).round() as i64;
    let mut m = format!("pointer {} {}\n", d(pointer.0), d(pointer.1));
    if let Some(p) = E::find_by_element_id(&r.ui, "MainWindow::ctxmenu").next().and_then(|m| m.query_descendants().match_id("MenuPanel::panel").find_first()) {
        let (a, s) = (p.absolute_position(), p.size());
        m += &format!("panel {} {} {} {}\n", d(a.x), d(a.y), d(s.width), d(s.height));
    }
    let mut rows: Vec<(f32, String)> = Vec::new();
    for kind in ["MenuHeader", "MenuItem", "MenuSep"] {
        for e in E::find_by_element_type_name(&r.ui, kind) {
            let (a, s) = (e.absolute_position(), e.size());
            let words = e.accessible_label().map(|l| l.to_string()).unwrap_or_default();
            let on = e.accessible_enabled().unwrap_or(true);
            rows.push((a.y, format!("row {kind}|{words}|{}|{}|{}|{}|{on}\n", d(a.x), d(a.y), d(s.width), d(s.height))));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, line) in rows { m += &line; }
    std::fs::write(folder.join(format!("{name}.menu")), m).expect("its menu");
}

fn right_press(r: &Rig, at: (f32, f32)) {
    let position = slint::LogicalPosition::new(at.0, at.1);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position });
    r.adapter.window.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Right });
    r.adapter.window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Right });
}

fn finish(gpu: &Gpu, r: &Rig, edge: &EdgeRun, glass: bool, state: &State) -> Vec<u8> {
    if glass {
        let _ = r.draw_with(gpu, state, Some((edge, true)));
        super::stage_look_c2::settle(gpu, r, edge)
    } else {
        let _ = r.draw(gpu, state);
        r.draw(gpu, state)
    }
}

fn roll(gpu: &Gpu, name: &str, scale: f32, glass: bool, plural: bool, bright: bool, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (1000.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(true);
    let state = State { name: "b5menu-roll", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let (at, size) = (image.absolute_position(), image.size());
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 9).expect("picture pages");
    let keys: Vec<_> = (0..9).map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n))).collect();
    store.slots.set_view(&keys);
    let (cw, ch, gap) = (154.0f32, 102.0f32, 4.0f32);
    let place = |n: usize| (24.0 + (n % 3) as f32 * (cw + gap), 60.0 + (n / 3) as f32 * (ch + gap));
    let t = r.ui.global::<Theme>();
    let mut instances = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for n in 0..9usize {
        let reservation = store.slots.reserve(keys[n].0, keys[n].1).expect("picture slot");
        let photo = toned(128, 85, n as u32 + 50, bright).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
            wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
        );
        let (x, y) = place(n);
        let mut i = Instance {
            cell: [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()],
            photo: [0.0, 0.0, (cw * scale).round(), (ch * scale).round()],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            outline_opacity: 0.0,
            tier: Tier::Medium as u32,
            ..Default::default()
        };
        // Plural: the middle row chosen (the clicked tile and its two neighbours), the rim as `roll_frames::look`.
        if plural && (3..6).contains(&n) {
            let c = t.get_border_select();
            i.band = [c.red(), c.green(), c.blue(), c.alpha()].map(|v| f32::from(v) / 255.0);
            i.edge = [t.get_border_select_w(), 1.0, f32::from(t.get_glow_select().alpha()) / 255.0, 0.0];
        }
        instances.push(i);
    }
    let halos: Vec<Instance> = instances.iter().filter(|i| i.edge[2] > 0.0)
        .map(|i| Instance { kind: HALO, edge: [i.edge[0], i.edge[1], i.edge[2], halo_margin(scale)], ..*i }).collect();
    let all: Vec<Instance> = halos.into_iter().chain(instances).collect();
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui))
        .expect("the app's badge page");
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    let target = pass.encode(&gpu.queue, &mut enc, device, style, &all, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    // The roll's populate, as the app's (`roll_menu.rs`) publishes it for this tile.
    let ui = r.ui.as_weak();
    r.ui.on_roll_tile_menu(move |_, _, _, _| { if let Some(ui) = ui.upgrade() { facts(&ui, plural, true); } true });
    let (x, y) = place(4);
    let pointer = (at.x + x + cw / 2.0, at.y + y + ch / 2.0);
    right_press(&r, pointer);
    assert!(r.ui.get_ctx_open() && crate::photo_menu::facts(&r.ui).roll.is_some(), "the menu opened on the roll tile");
    let pixels = finish(gpu, &r, &edge, glass, &state);
    write(folder, name, &r, &pixels, phys, scale, pointer);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

fn grid(gpu: &Gpu, name: &str, scale: f32, glass: bool, plural: bool, bright: bool, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (1000.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    let subject = 4usize;
    r.ui.set_photo(toned(1500, 1000, 1, bright));
    let items: Vec<FilmItem> = (0..12usize).map(|i| FilmItem {
        thumb: toned(120, 80, 100 + i as u32, bright), number: (i + 1).to_string().into(), badge: "JPG".into(),
        valid: true, idx: i as i32, current: false,
        selected: plural && (3..6).contains(&i),
        ..Default::default()
    }).collect();
    r.ui.set_cur_idx(11);
    r.ui.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    let state = State { name: "b5menu-grid", grid: true, film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    facts(&r.ui, plural, false);
    let tile = E::find_by_element_type_name(&r.ui, "GridThumb").nth(subject).expect("the subject tile");
    let (at, size) = (tile.absolute_position(), tile.size());
    let pointer = (at.x + size.width / 2.0, at.y + size.height / 2.0);
    right_press(&r, pointer);
    assert!(r.ui.get_ctx_open() && crate::photo_menu::facts(&r.ui).roll.is_none(), "the menu opened on the grid tile");
    let pixels = finish(gpu, &r, &edge, glass, &state);
    write(folder, name, &r, &pixels, phys, scale, pointer);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

/// One frame's render passes (the meter's counters, `stage_look_passes.rs`'s `one`): the clock moved on, the frame drawn.
fn passes_of(r: &Rig) -> u64 {
    use i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer;
    CLOCK.with(|c| c.set(c.get() + std::time::Duration::from_secs(60)));
    slint::platform::update_timers_and_animations();
    let a = WGPURenderer::render_counts().passes;
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    WGPURenderer::render_counts().passes - a
}

/// THE PASSES (the meter's window: 1800 by 1200 at 150 %, legacy blur's tree and the new glass's, the glass not armed):
/// a still frame without the menu, the frame the menu opens in, a still frame with it open; the grid tile's menu over
/// the photo view and the roll tile's over the Library (the roll's picture a plain image here: the pass's own frame is
/// not the window's).
fn passes(gpu: &Gpu) {
    for glass in [false, true] {
        for roll in [false, true] {
            let r = rig(gpu, 1.5, (1800, 1200));
            r.ui.set_glass_on(glass);
            let state = if roll {
                r.ui.set_library_view(true);
                r.ui.set_roll_picture(toned(1200, 800, 7, false));
                let ui = r.ui.as_weak();
                r.ui.on_roll_tile_menu(move |_, _, _, _| { if let Some(ui) = ui.upgrade() { facts(&ui, false, true); } true });
                State { name: "b5menu-passes-roll", film: false, ..BASE }
            } else {
                facts(&r.ui, false, false);
                State { name: "b5menu-passes-grid", grid: true, film: false, ..BASE }
            };
            let _ = r.draw(gpu, &state);
            passes_of(&r);
            passes_of(&r);
            let still = passes_of(&r);
            let at = if roll {
                let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
                let (a, _) = (image.absolute_position(), image.size());
                (a.x + 100.0, a.y + 110.0)
            } else {
                let tile = E::find_by_element_type_name(&r.ui, "GridThumb").nth(4).expect("a grid tile");
                let (a, s) = (tile.absolute_position(), tile.size());
                (a.x + s.width / 2.0, a.y + s.height / 2.0)
            };
            right_press(&r, at);
            assert!(r.ui.get_ctx_open(), "the menu opened");
            let opened = passes_of(&r);
            passes_of(&r);
            let open_still = passes_of(&r);
            println!("B5MENU PASSES {} {}: still {still}, the menu opening {opened}, still with it open {open_still}",
                if glass { "new-glass-tree" } else { "legacy-blur" }, if roll { "roll tile" } else { "grid tile" });
            r.ui.hide().ok();
        }
    }
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    passes(gpu);
    for (look, glass) in [("new-glass", true), ("legacy-blur", false)] {
        for (pct, scale) in [("100", 1.0f32), ("150", 1.5)] {
            for (scope, plural) in [("single", false), ("plural", true)] {
                for (tone, bright) in [("dark", false), ("bright", true)] {
                    let tail = format!("{scope}-{tone}-{look}-{pct}");
                    roll(gpu, &format!("roll-{tail}"), scale, glass, plural, bright, folder);
                    grid(gpu, &format!("grid-{tail}"), scale, glass, plural, bright, folder);
                }
            }
        }
    }
}

//! GROUPS (27 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-GROUPS-categories-a-folder-count-and-expanding-into-folders.md`):
//! the Library's Folder groups as categories, their folder hint and their expansion, pictures only
//! (`FALCON_LOOK_GROUPS=<folder>`). The REAL main window drawn offscreen by the patched renderer with the Library shown,
//! in the new glass's look at 100 %: a roll picture of generated photos drawn by the roll's own GPU pass, with the
//! headings placed as `roll_headings::place` places them (whole real pixels of the picture, the first heading 6 px under
//! the title bar, the layout's 28 px line, 20 px between groups, and a folder's heading in an opened group 8 px above
//! its text and 8 px under it (its text 5 px down its line):
//! `roll_layout::FixedCells::with_parts`). Frames (`<name>.rgba` with `<name>.size`: the device width and height, then the roll's box x,
//! y, w, h in device pixels), for the sheet (`agent_scratch/groups/sheet.py`); it checks nothing. THE FLOATING HEADING'S
//! GLASS is drawn by the Python real glass (the lanes' own glass is never in a picture for the owner), as the LGLASS
//! sheet's lane prepares it (`stage_look_lglass::sheet`): for each `float-*` frame, `<name>-backdrop` (the frame as the
//! heading's glass reads it), `<name>-black` and `<name>-white` (the same contents over an all-black and an all-white
//! roll: each content pixel's colour and coverage follow exactly) and `<name>.place` (the heading's rectangle and corner
//! in the window's pixels, then how much lower the mattes have it).
//! - `combined`: a shoot with Picks and two export folders, every group combined;
//! - `tip`: the same; `tip.hint` is the Exports hint's box (the sheet draws the pointer there and names the tooltip's
//!   lines: the tooltip's own glass, `Material::Tip`, is not one the Python real glass draws yet);
//! - `exports-open`: Exports expanded;
//! - `own-open`: the shoot's own group expanded ("(this folder)" for its own folder); for the LOOKS sheet's comparisons
//!   (27 November 2026), `own-before`: the same as it stood before that day ("/", the standard heading's spaces), and
//!   `own-4`: the folders' headings 4 px above their text and under it (the other step shown to the owner);
//! - `float-exports`: the floating heading inside the combined Exports group;
//! - `float-folder`: inside the expanded "/ Picks / export"; `float-own`: inside the shoot's own folder
//!   ("(this folder), 12 photos"), and `float-own-slash`: the same reading "/, 12 photos" (the other reading shown to
//!   the owner).
//!
//! Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use glass_registry::GlassId;
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::{RollFloat, RollHead};
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;

const COLS: usize = 7;
const CELL: (f32, f32) = (154.0, 102.0);
const PITCH: (f32, f32) = (162.0, 110.0);
const LEFT: f32 = 12.0;

/// The top of heading row `i` on the window, app px.
fn tops_y(r: &Rig, i: usize) -> f32 {
    E::find_by_element_id(&r.ui, "RollStage::head").nth(i).map_or(f32::NAN, |e| e.absolute_position().y)
}

/// One group or folder heading and the tiles under it.
struct Part {
    name: &'static str,
    detail: &'static str,
    hint: &'static str,
    tip: &'static str,
    open: bool,
    part: bool,
    tiles: usize,
    /// The space from the line above (the last tile row, or a heading with no tiles) to this heading: the standard 20 px.
    gap: f32,
    /// From the top of this heading's line to its tiles: the line's 28 px.
    under: f32,
}
const fn head(name: &'static str, detail: &'static str, tiles: usize) -> Part {
    Part { name, detail, hint: "", tip: "", open: false, part: false, tiles, gap: 20.0, under: 28.0 }
}

const TRIP: &str = "Trip 2026";
const TRIP_DETAIL: &str = "412 photos · 24 – 25 October 2026";
const PICKS_DETAIL: &str = "40 photos · 24 – 25 October 2026";
const EXPORTS_DETAIL: &str = "233 photos · 25 October 2026";
const EXPORT_TIP: &str = "/ export\n/ Picks / export";

fn trip(tiles: usize) -> Part { Part { hint: "3 folders", tip: "(this folder)\n/ day1\n/ day2", ..head(TRIP, TRIP_DETAIL, tiles) } }
fn exports(open: bool) -> Part { Part { hint: "2 folders", tip: EXPORT_TIP, open, ..head("Exports", EXPORTS_DETAIL, if open { 0 } else { 14 }) } }
fn folder(name: &'static str, detail: &'static str, tiles: usize) -> Part { Part { part: true, ..head(name, detail, tiles) } }

pub fn run(gpu: &Gpu, folder_out: &Path) {
    std::fs::create_dir_all(folder_out).expect("the pictures' folder");
    let scale = 1.0f32;
    let phys = (1200u32, 800u32);
    let r = rig(gpu, scale, phys);
    r.ui.set_motion_ui(false);
    r.ui.set_glass_on(true);
    // The floating heading's glass as the app plans it, read back by the probe (`stage_look_lglass::sheet`'s set-up).
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    let probe = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("groups-probe"),
        size: wgpu::Extent3d { width: 2048, height: 512, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(probe.clone()).expect("the probe as an image"));
    edge.probe.borrow_mut().tex = Some(probe);
    edge.attach(&r.ui);
    edge.register();
    r.ui.set_library_view(true);
    let state = State { name: "groups", film: false, ..BASE };
    let _ = r.draw(gpu, &state);
    // Frames with the soft edge on first, so the picture's size and its reach under the title bar are the ones every
    // frame below is drawn with (the edge puts the stage under the bars: the picture reaches up under the title bar).
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, true);
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        edge.after();
    }
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let reach = r.ui.get_under_top();
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui))
        .expect("the app's badge page");
    let mut pass = RollRenderer::new(&gpu.device);
    let n = 64usize;
    let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let mut reserved = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let reservation = store.slots.reserve(key.0, key.1).expect("picture slot");
        let photo = super::picture(128, 85, i as u32 + 140).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
            wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
        );
        reserved.push(reservation);
    }
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    // One frame: the parts from the picture's top (`start`: the first heading's top in the roll, app px, may be above
    // the picture when its heading is scrolled out), the floating heading, the pointer.
    // One settled frame with the soft edge `edge_on` and the floating heading's glass slot planned (`on`): its pixels,
    // and the probe's copy of the frame at the heading's glass marker (`stage_look_lglass::sheet_frame`'s steps, with
    // this lane's own Library state).
    let settled = |edge_on: bool, on: bool| -> (Vec<u8>, Option<Vec<u8>>) {
        let mut copy = None;
        let mut px = Vec::new();
        for _ in 0..4 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, edge_on);
            slint::platform::update_timers_and_animations();
            super::stage_look_lglass::probe_slots(&r, if on { &[GlassId::LibraryHeading] } else { &[] });
            edge.probe.borrow_mut().copy = None;
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            px = read_rgba(gpu, &r.target);
            copy = edge.probe.borrow_mut().copy.take().map(|(buf, row, (w, h))| {
                buf.slice(..).map_async(wgpu::MapMode::Read, |m| m.expect("map"));
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
                let v = buf.slice(..).get_mapped_range();
                (0..h).flat_map(|y| v[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect()
            });
        }
        (px, copy)
    };
    let flat = |v: u8| -> Image {
        let tex = super::stage_look_lglass::roll_picture(gpu, device[0], device[1], 0, scale, None);
        let px: Vec<u8> = (0..device[0] * device[1]).flat_map(|_| [v, v, v, 255]).collect();
        gpu.queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(device[0] * 4), rows_per_image: None },
            wgpu::Extent3d { width: device[0], height: device[1], depth_or_array_layers: 1 });
        Image::try_from(tex).expect("a flat roll")
    };
    let mut frame = |name: &str, parts: &[Part], start: f32, float: Option<(&str, &str)>, pointer: Option<usize>| {
        let mut heads = Vec::new();
        let mut tops = Vec::new();
        let mut instances = Vec::new();
        let mut y = reach + start;
        let mut photo = 0usize;
        let (x, w) = ((LEFT * scale).round() as i32, ((COLS as f32 * PITCH.0 - 8.0) * scale).round() as i32);
        for (i, p) in parts.iter().enumerate() {
            if i > 0 { y += p.gap; }
            heads.push(RollHead { name: p.name.into(), detail: p.detail.into(), hint: p.hint.into(), tip: p.tip.into(), open: p.open, part: p.part, x, w });
            tops.push((y * scale).round() as i32);
            y += p.under;
            for k in 0..p.tiles {
                let (tx, ty) = (LEFT + (k % COLS) as f32 * PITCH.0, y + (k / COLS) as f32 * PITCH.1);
                let cell = [(tx * scale).round(), (ty * scale).round(), (CELL.0 * scale).round(), (CELL.1 * scale).round()];
                let res = reserved[photo % n];
                photo += 1;
                instances.push(Instance {
                    cell, photo: [0.0, 0.0, cell[2], cell[3]],
                    uv: store.image_uv(res, [128, 85]).expect("photo UV"),
                    layer: store.spec.origin(res.index).z, state: 2, tier: Tier::Medium as u32, ..Default::default()
                });
            }
            if p.tiles > 0 { y += p.tiles.div_ceil(COLS) as f32 * PITCH.1 - (PITCH.1 - CELL.1); }
        }
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let style = Style { scale, cell_fill: [0.0, 0.0, 0.0, 0.32], ..Style::default() };
        let target = pass.encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
        gpu.queue.submit([enc.finish()]);
        let picture = Image::try_from(target).expect("the Library's texture");
        r.ui.set_roll_picture(picture.clone());
        r.ui.set_roll_heads(ModelRc::new(VecModel::from(heads)));
        r.ui.set_roll_head_tops(ModelRc::new(VecModel::from(tops)));
        match float {
            Some((bold, grey)) => {
                // Its box 2 px right of the tiles' left edge (`roll_headings::FLOAT_INSET`), its room to their right edge.
                let inset = (2.0 * scale).round() as i32;
                r.ui.set_roll_float(RollFloat { name: bold.into(), detail: grey.into(), x: x + inset, y: ((reach + 8.0) * scale).round() as i32, w: w - inset });
                r.ui.set_roll_float_on(true);
            }
            None => r.ui.set_roll_float_on(false),
        }
        // The pointer: on the hint of heading `i`, or resting on the bar's padding (no tile hovered, no tooltip).
        let rest = |x: f32, y: f32| r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        let _ = settled(true, false);
        match pointer {
            Some(i) => {
                let hints: Vec<_> = E::find_by_element_id(&r.ui, "RollHeading::hint").collect();
                let tops: Vec<_> = E::find_by_element_id(&r.ui, "RollStage::head").map(|e| e.absolute_position().y).collect();
                let h = hints.iter().find(|h| (h.absolute_position().y - tops[i]).abs() < 0.5).expect("the hint");
                let (p, s) = (h.absolute_position(), h.size());
                rest(p.x + s.width / 2.0, p.y + s.height / 2.0);
            }
            None => {
                let b = E::find_by_element_id(&r.ui, "RollStage::bottombar").next().expect("the bar");
                let p = b.absolute_position();
                rest(p.x + 3.0, p.y + 3.0);
            }
        }
        let (pixels, backdrop) = settled(true, float.is_some());
        if float.is_some() {
            std::fs::write(folder_out.join(format!("{name}-backdrop.rgba")), backdrop.expect("the heading's marker was reached")).expect("a backdrop");
            // The mattes are drawn with the soft edge off (its shade over the roll would read as content), so the picture
            // reaches nowhere under the title bar and the heading layer stands lower by that reach: `.place` says how much.
            let mut matte_y = 0.0;
            for (matte, v) in [("black", 0u8), ("white", 255u8)] {
                r.ui.set_roll_picture(flat(v));
                let (px, _) = settled(false, true);
                matte_y = E::find_by_element_id(&r.ui, "RollStage::headlayer").next().expect("the headings' layer").absolute_position().y;
                std::fs::write(folder_out.join(format!("{name}-{matte}.rgba")), px).expect("a matte");
            }
            r.ui.set_roll_picture(picture.clone());
            let _ = settled(true, true);
            // The registry's rectangle is in the heading layer's own place (`glasshead`'s `ox`, `oy`): written in the
            // window's pixels.
            let g = glass_registry::report(&r.ui, GlassId::LibraryHeading).rect;
            let layer = E::find_by_element_id(&r.ui, "RollStage::headlayer").next().expect("the headings' layer").absolute_position();
            std::fs::write(folder_out.join(format!("{name}.place")), format!("{} {} {} {} 8 {}", g.x + layer.x * scale, g.y + layer.y * scale, g.w, g.h,
                ((matte_y - layer.y) * scale).round())).expect("the place");
        }
        if let Some(h) = E::find_by_element_id(&r.ui, "RollHeading::hint").find(|h| (h.absolute_position().y - tops_y(&r, 2)).abs() < 0.5).filter(|_| name == "tip") {
            let (p, s) = (h.absolute_position(), h.size());
            std::fs::write(folder_out.join("tip.hint"), format!("{} {} {} {}", p.x * scale, p.y * scale, s.width * scale, s.height * scale)).expect("the hint's box");
        }
        let roll = E::find_by_element_id(&r.ui, "MainWindow::rollstage").next().expect("the roll");
        let (rp, rs) = (roll.absolute_position(), roll.size());
        std::fs::write(folder_out.join(format!("{name}.rgba")), &pixels).expect("a frame");
        std::fs::write(folder_out.join(format!("{name}.size")), format!("{} {} {} {} {} {}", phys.0, phys.1,
            (rp.x * scale).round(), (rp.y * scale).round(), (rs.width * scale).round(), (rs.height * scale).round())).expect("its size");
        println!("GROUPS {name}");
    };
    let picks = || head("Picks", PICKS_DETAIL, 7);
    frame("combined", &[trip(14), picks(), exports(false)], 6.0, None, None);
    frame("tip", &[trip(14), picks(), exports(false)], 6.0, None, None);
    // A folder's heading in an opened group, `space` px above its text and under it (its text's box is 15 high, 5 px down
    // its 28 px line; `first`: it stands under its group's own heading, whose text ends 12 px above that line's end): the
    // built 8 (`FixedCells::with_parts`) or another step for a comparison; `None`: the standard heading's spaces.
    let spaced = |space: Option<f32>, first: bool, p: Part| match space {
        Some(s) => Part { gap: if first { s - 5.0 - 12.0 } else { s - 5.0 }, under: 20.0 + s, ..p },
        None => p,
    };
    let open = |space: Option<f32>| vec![picks(), exports(true),
        spaced(space, true, folder("/ export", "40 photos · 25 October 2026", 7)),
        spaced(space, false, folder("/ Picks / export", "193 photos · 25 October 2026", 14))];
    frame("exports-open", &open(Some(8.0)), 6.0, None, None);
    let own = |own_name: &'static str, space: Option<f32>| vec![Part { open: true, ..trip(0) },
        spaced(space, true, folder(own_name, "12 photos · 24 October 2026", 3)),
        spaced(space, false, folder("/ day1", "200 photos · 24 October 2026", 7)),
        spaced(space, false, folder("/ day2", "200 photos · 25 October 2026", 7))];
    frame("own-open", &own("(this folder)", Some(8.0)), 6.0, None, None);
    frame("own-before", &own("/", None), 6.0, None, None);
    frame("own-4", &own("(this folder)", Some(4.0)), 6.0, None, None);
    // Scrolled into the groups: their headings are out above the roll's top edge.
    frame("float-exports", &[Part { tiles: 28, ..exports(false) }], -60.0, Some((TRIP, "Exports, 233 photos")), None);
    frame("float-folder", &[folder("/ Picks / export", "193 photos · 25 October 2026", 28)], -60.0, Some((TRIP, "/ Picks / export, 193 photos")), None);
    frame("float-own", &[folder("(this folder)", "12 photos · 24 October 2026", 28)], -60.0, Some((TRIP, "(this folder), 12 photos")), None);
    frame("float-own-slash", &[folder("/", "12 photos · 24 October 2026", 28)], -60.0, Some((TRIP, "/, 12 photos")), None);
    r.ui.hide().ok();
}

//! HEADSPACE (28 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-HEADSPACE-the-library-headings-spacing.md`):
//! the spacing of the Library's headings at the owner's size (3840 x 2160 real pixels, 150 %), pictures only
//! (`FALCON_LOOK_HEADSPACE=<folder>`; `FALCON_LOOK_HEADSPACE_MODE=` `built` (the default: the layout's 28 px line, 12 px
//! under a heading's text, a folder heading in an opened group 5 px down its line) or `before` (the 24 px line of before
//! 28 November 2026: run it only on a build whose `RollHeading` is that day's); `FALCON_LOOK_HEADSPACE_TOP=<px>`: the
//! space from the title bar's lower edge to the first heading's line, `roll_view::TOP_PAD`: 6 built, 18 before). The REAL main
//! window drawn offscreen by the patched renderer with the Library shown, in the new glass's look: a roll picture of
//! generated photos drawn by the roll's own GPU pass at Medium (13 columns here), laid out as `roll_layout.rs` lays it
//! (`FixedCells::with_parts`, mirrored here), the headings placed as `roll_headings::place` places them (whole real
//! pixels: a heading's top is its tiles' rounded top less its line's height). The content: a combined group of two
//! rows ("Trip 2026", its hint), the next group ("Picks", one row), and an opened group ("Exports") with two folder
//! headings. Writes `headspace-<mode>.rgba` (the window's top-left `CROP` real pixels) and `.size` (the crop's width
//! and height, the title bar's lower edge, then each heading's top, in real pixels). It checks nothing. Generated
//! photos only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::RollHead;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f64 = 1.5;
const PHYS: (u32, u32) = (3840, 2160);
const CROP: (u32, u32) = (1500, 1400);
/// Medium at 3840 real pixels (`roll_layout.rs`): 13 columns of 288 x 191 real pixels, 6 apart, the first 6 in.
const COLS: usize = 13;
const CELL: (f64, f64) = (288.0, 191.0);
const GAP: f64 = 6.0;

/// One heading and its tiles.
struct Part {
    name: &'static str,
    detail: &'static str,
    hint: &'static str,
    open: bool,
    part: bool,
    tiles: usize,
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let before = std::env::var("FALCON_LOOK_HEADSPACE_MODE").is_ok_and(|m| m == "before");
    let top_pad: f64 = std::env::var("FALCON_LOOK_HEADSPACE_TOP").ok().and_then(|v| v.parse().ok()).unwrap_or(if before { 18.0 } else { 6.0 });
    // `roll_layout.rs`: the line, the space under a heading's text, and the folder heading's drop in its line and space.
    let (heading, part_drop, part_space) = if before { (24.0, 1.0, 8.0) } else { (28.0, 5.0, 8.0) };
    let under_text = heading - 16.0;
    let between = 20.0;
    let mode = if before { "before" } else { "built" };
    let r = rig(gpu, SCALE as f32, PHYS);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    edge.attach(&r.ui);
    r.ui.set_motion_ui(false);
    r.ui.set_glass_on(true);
    r.ui.set_library_view(true);
    let st = State { name: "headspace", film: false, ..BASE };
    let _ = r.draw_with(gpu, &st, Some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let isize = image.size();
    let dev = [(f64::from(isize.width) * SCALE).round() as u32, (f64::from(isize.height) * SCALE).round() as u32];
    let reach = f64::from(r.ui.get_under_top());
    let parts = [
        Part { name: "Trip 2026", detail: "412 photos · 24 – 25 October 2026", hint: "3 folders", open: false, part: false, tiles: 26 },
        Part { name: "Picks", detail: "40 photos · 24 – 25 October 2026", hint: "", open: false, part: false, tiles: 13 },
        Part { name: "Exports", detail: "233 photos · 25 October 2026", hint: "2 folders", open: true, part: false, tiles: 0 },
        Part { name: "/ export", detail: "40 photos · 25 October 2026", hint: "", open: false, part: true, tiles: 13 },
        Part { name: "/ Picks / export", detail: "193 photos · 25 October 2026", hint: "", open: false, part: true, tiles: 13 },
    ];
    let n: usize = parts.iter().map(|p| p.tiles).sum();
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let pitch = (CELL.1 + GAP) / SCALE;
    // The picture's top in the roll's own coordinates (`roll_headings::place`: `pos - TOP_PAD - reach`, at rest at 0).
    let top = -top_pad - reach;
    let device = |y: f64| ((y - top) * SCALE).round();
    let (mut heads, mut tops, mut instances) = (Vec::new(), Vec::new(), Vec::new());
    let (mut y, mut photo) = (0.0f64, 0usize);
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            y += if !p.part { between } else if parts[i - 1].tiles == 0 { part_space - under_text - part_drop } else { part_space - part_drop };
        }
        let tiles_y = y + heading;
        tops.push((device(tiles_y) - (heading * SCALE).round()) as i32);
        heads.push(RollHead { name: p.name.into(), detail: p.detail.into(), hint: p.hint.into(), open: p.open, part: p.part,
            x: GAP as i32, w: (COLS as f64 * (CELL.0 + GAP) - GAP) as i32, ..Default::default() });
        for k in 0..p.tiles {
            let reservation = store.slots.reserve(keys[photo].0, keys[photo].1).expect("picture slot");
            let picture = super::picture(128, 85, photo as u32 + 140).to_rgba8().expect("generated photo");
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
                picture.as_bytes(),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
                wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
            );
            photo += 1;
            let cell = [(GAP + (k % COLS) as f64 * (CELL.0 + GAP)) as f32, device(tiles_y + (k / COLS) as f64 * pitch) as f32, CELL.0 as f32, CELL.1 as f32];
            instances.push(Instance {
                cell, photo: [0.0, 0.0, cell[2], cell[3]],
                uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
                layer: store.spec.origin(reservation.index).z, state: 2, tier: Tier::Medium as u32, ..Default::default()
            });
        }
        y = tiles_y + if p.tiles == 0 { 0.0 } else { p.tiles.div_ceil(COLS) as f64 * pitch - GAP / SCALE };
    }
    let pages = pass.bind_pages(store.view());
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style { scale: SCALE as f32, cell_fill: [0.0, 0.0, 0.0, 0.32], ..Style::default() };
    let target = pass.encode(&gpu.queue, &mut enc, dev, style, &instances, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    r.ui.set_roll_heads(ModelRc::new(VecModel::from(heads)));
    r.ui.set_roll_head_tops(ModelRc::new(VecModel::from(tops.clone())));
    r.ui.set_roll_float_on(false);
    // The pointer rests on the bottom bar's padding: no tile hovered, no tooltip.
    let b = E::find_by_element_id(&r.ui, "RollStage::bottombar").next().expect("the bar");
    let p = b.absolute_position();
    r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(p.x + 3.0, p.y + 3.0) });
    let _ = r.draw_with(gpu, &st, Some((&edge, true)));
    let px = super::stage_look_c2::settle(gpu, &r, &edge);
    let mut out = Vec::with_capacity((CROP.0 * CROP.1 * 4) as usize);
    for row in 0..CROP.1 {
        let i = (row * PHYS.0 * 4) as usize;
        out.extend_from_slice(&px[i..i + (CROP.0 * 4) as usize]);
    }
    let name = format!("headspace-{mode}");
    std::fs::write(folder.join(format!("{name}.rgba")), out).expect("a picture");
    let roll = E::find_by_element_id(&r.ui, "MainWindow::rollstage").next().expect("the roll");
    let bar = (f64::from(roll.absolute_position().y) * SCALE).round();
    let sz = format!("{} {} {} {}", CROP.0, CROP.1, bar, tops.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(" "));
    std::fs::write(folder.join(format!("{name}.size")), &sz).expect("its size");
    println!("HEADSPACE {name}: {sz}");
    r.ui.hide().ok();
}

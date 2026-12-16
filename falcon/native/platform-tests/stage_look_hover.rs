//! B3 (18 November 2026): the Library's hovered tile, pictures only (`FALCON_LOOK_HOVER=<folder>`). The REAL main window
//! drawn offscreen by the patched renderer with the Library shown: a roll picture of nine generated photos (the roll's
//! own GPU pass), one of them hovered (the frame, the lift, the format and name badges, and the path in the tooltip under
//! it): the new glass at 100 % and 150 %, legacy blur at 100 %, and the smallest tile size (94 px) in the new glass at
//! 100 %; the largest tile (357 px, where the path fits ON the tile, in the file name's look) at 150 % in both looks,
//! and legacy blur at 150 %. B3 (19 November 2026, item 3 of `BRIEF-B3-kind-fixes.md`): the hovered tile as the roll's CURRENT photo too
//! (the pass's blue line on it), in the new glass at 100 % and 150 %, twice: with `roll-hover-current` false (`-before`:
//! the white frame over the line, as every hovered tile had it before) and true (`-after`: no white frame).
//! Each frame is written to the folder as raw RGBA (`<name>.rgba`, with `<name>.size`: the device width and
//! height, then the hovered cell in device pixels: x, y, w, h) for the main session to look at.
//! ONE CHECK (22 November 2026, the corner audit's finding 8 on the Library's tile): THE LIFT REACHES THE CELL'S ROUNDED
//! CORNER IN THE NEW GLASS. Drawn again at 100 % and 150 % on a mid-grey stage (the app's stage is near black, where a
//! black shadow moves a pixel by two levels at most; `-grey` frames): in each corner of the hovered cell, the pixels of
//! the cell's box that its rounded edge leaves wholly outside are in the lift's shadow, so none is lighter than the
//! pixel one step further out along the diagonal (a shadow only grows toward its tile). With the lift's four bands,
//! cut at the cell's box, those pixels have no shadow at all: the shadow starts at a square box, lighter pixels
//! between it and the round corner. With legacy blur the bands stay (the released look) and nothing is checked.
//! FALSIFIER: roll.slint, `hovershade`: drop `to-curve: root.glass;`.
//! Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

/// One frame: its pixels (RGBA, `width` px across) and the hovered cell in device pixels (x, y, w, h).
struct HoverFrame {
    pixels: Vec<u8>,
    width: u32,
    cell: (f32, f32, f32, f32),
}

/// The check at the top: what it found wrong in `frame` (nothing: the lift reaches the corner), and for each corner
/// the worst pixel's level against the pixel further out, printed.
fn lift_reaches_the_corner(name: &str, frame: &HoverFrame, scale: f32) -> Vec<String> {
    let level = |x: i32, y: i32| {
        let i = ((y as u32 * frame.width + x as u32) * 4) as usize;
        (f32::from(frame.pixels[i]) + f32::from(frame.pixels[i + 1]) + f32::from(frame.pixels[i + 2])) / 3.0
    };
    let (x0, y0, w, h) = (frame.cell.0 as i32, frame.cell.1 as i32, frame.cell.2 as i32, frame.cell.3 as i32);
    let radius = 4.0 * scale; // `Theme.radius-xs`, a tile's corner
    let mut failures = vec![];
    for (corner, left, top) in [("top left", true, true), ("top right", false, true), ("bottom left", true, false), ("bottom right", false, false)] {
        let (cx, sx) = if left { (x0, 1) } else { (x0 + w - 1, -1) };
        let (cy, sy) = if top { (y0, 1) } else { (y0 + h - 1, -1) };
        let outer = level(cx - sx, cy - sy);
        let (mut worst, mut looked) = (f32::MIN, 0);
        for j in 0..radius.ceil() as i32 {
            for i in 0..radius.ceil() as i32 {
                // Wholly outside the rounded edge: the pixel's middle is half a pixel or more past the arc.
                if (radius - i as f32 - 0.5).hypot(radius - j as f32 - 0.5) < radius + 0.5 { continue; }
                worst = worst.max(level(cx + sx * i, cy + sy * j) - outer);
                looked += 1;
            }
        }
        println!("HOVER-CORNER {name}, {corner}: {looked} pixels between the box and the curve, the lightest {worst:+.2} levels against the pixel further out ({outer:.2})");
        if looked == 0 || worst > 0.75 {
            failures.push(format!("{name}, {corner}: the lift starts at the cell's square box (a pixel between the box and the round corner is {worst:+.2} levels lighter than the shadow further out)"));
        }
    }
    failures
}

fn sheet(gpu: &Gpu, name: &str, scale: f32, glass: bool, cell: (f32, f32), current: Option<bool>, grey: bool, folder: &Path) -> HoverFrame {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let stage = r.ui.global::<Theme>().get_stage();
    if grey {
        r.ui.global::<Theme>().set_stage(slint::Color::from_rgb_u8(128, 128, 128));
    }
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(true);
    let state = State { name: "hover", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let (at, size) = (image.absolute_position(), image.size());
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 9).expect("picture pages");
    let keys: Vec<_> = (0..9).map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n))).collect();
    store.slots.set_view(&keys);
    let (cw, ch) = cell;
    let place = |n: usize| (24.0 + (n % 3) as f32 * (cw + 8.0), 60.0 + (n / 3) as f32 * (ch + 8.0));
    let mut instances = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for n in 0..9usize {
        let reservation = store.slots.reserve(keys[n].0, keys[n].1).expect("picture slot");
        let photo = super::picture(128, 85, n as u32 + 50).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: store.texture(),
                mip_level: 0,
                origin: store.spec.origin(reservation.index),
                aspect: wgpu::TextureAspect::All,
            },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
            wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
        );
        let (x, y) = place(n);
        instances.push(Instance {
            cell: [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()],
            photo: [0.0, 0.0, (cw * scale).round(), (ch * scale).round()],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            current: u32::from(current.is_some() && n == 4),
            outline_opacity: if current.is_some() && n == 4 { 1.0 } else { 0.0 },
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let pages = pass.bind_pages(store.view());
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    let target = pass
        .encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None])
        .expect("the roll's picture")
        .clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    // The hovered tile: the fifth, in window logical px on its device pixels (as Rust hands it over).
    let (x, y) = place(4);
    let c = [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()];
    r.ui.set_roll_hover_x(at.x + c[0] / scale);
    r.ui.set_roll_hover_y(at.y + c[1] / scale);
    r.ui.set_roll_hover_w(c[2] / scale);
    r.ui.set_roll_hover_h(c[3] / scale);
    r.ui.set_roll_hover_format("R+J".into());
    r.ui.set_roll_hover_name("p000004.jpg".into());
    r.ui.set_roll_hover_short_name("000004".into());
    r.ui.set_roll_hover_path(r"Event\Camera\100".into());
    r.ui.set_roll_hover_current(current == Some(true));
    r.ui.set_roll_hover_on(true);
    let pixels = if glass {
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        super::stage_look_c2::settle(gpu, &r, &edge)
    } else {
        r.draw(gpu, &state)
    };
    let cell_px = (
        (at.x * scale).round() + c[0],
        (at.y * scale).round() + c[1],
        c[2],
        c[3],
    );
    std::fs::write(folder.join(format!("{name}.rgba")), &pixels).expect("a hover frame");
    std::fs::write(
        folder.join(format!("{name}.size")),
        format!("{} {} {} {} {} {}", phys.0, phys.1, cell_px.0, cell_px.1, cell_px.2, cell_px.3),
    )
    .expect("its size");
    println!(
        "HOVER {name}: stage-under {}, glass-on {}, tip shown {}, tip {:?}",
        r.ui.get_stage_under(),
        r.ui.get_glass_on(),
        super::glass_registry::report(&r.ui, super::glass_registry::GlassId::Tip).rect.w > 0.0,
        super::glass_registry::report(&r.ui, super::glass_registry::GlassId::Tip).rect
    );
    r.ui.global::<Theme>().set_stage(stage);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
    HoverFrame { pixels, width: phys.0, cell: cell_px }
}

pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = vec![];
    for (name, scale, glass, cell) in [
        ("hover-new-glass-100", 1.0f32, true, (154.0, 102.0)),
        ("hover-new-glass-150", 1.5, true, (154.0, 102.0)),
        ("hover-legacy-blur-100", 1.0, false, (154.0, 102.0)),
        ("hover-smallest-new-glass-100", 1.0, true, (94.0, 62.0)),
        // The path ON the tile in the file name's look where it fits beside the file name (1 December 2026, roll.slint
        // `path-inside`): the largest tile, at the owner's 150 %, in both looks; at 154 and 94 it stays under, in the tooltip.
        ("hover-wide-new-glass-150", 1.5, true, (357.0, 239.0)),
        ("hover-wide-legacy-blur-150", 1.5, false, (357.0, 239.0)),
        ("hover-legacy-blur-150", 1.5, false, (154.0, 102.0)),
    ] {
        sheet(gpu, name, scale, glass, cell, None, false, folder);
    }
    // The lift at the corner, on a mid-grey stage (the check at the top); legacy blur's is drawn for the eye only.
    for (name, scale, glass) in [
        ("hover-new-glass-100-grey", 1.0f32, true),
        ("hover-new-glass-150-grey", 1.5, true),
        ("hover-legacy-blur-100-grey", 1.0, false),
        ("hover-legacy-blur-150-grey", 1.5, false),
    ] {
        let frame = sheet(gpu, name, scale, glass, (154.0, 102.0), None, true, folder);
        if glass {
            failures.extend(lift_reaches_the_corner(name, &frame, scale));
        }
    }
    for (name, scale, after) in [
        ("current-before-new-glass-100", 1.0f32, false),
        ("current-after-new-glass-100", 1.0, true),
        ("current-before-new-glass-150", 1.5, false),
        ("current-after-new-glass-150", 1.5, true),
    ] {
        sheet(gpu, name, scale, true, (154.0, 102.0), Some(after), false, folder);
    }
    failures
}

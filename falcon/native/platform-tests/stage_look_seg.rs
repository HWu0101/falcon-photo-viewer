//! B3 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-switch-seg-scrollbar.md`): pictures
//! only (`FALCON_LOOK_SEG=<folder>`), for the main session to look at; it checks nothing. Generated samples only.
//! - THE TITLE BAR: the real main window, the Library (the Photo | Library switch) and the photo view (its Library
//!   button), each at rest and with the pointer on the cell that is not chosen (the switch's Photo cell; the Library
//!   button, which is never lit): the new glass at 100, 125, 150, 175 and 200 %, legacy blur at 100 and 150 %. Each is
//!   the title bar's centre group (`hudrow`) with 12 real pixels round it, as raw RGBA (`bar-<view>-<look>-<pct>-<state>
//!   .rgba`; `.size`: the crop's width and height, then the control's x, y, width, height in it, in real pixels).
//! - THE LIBRARY'S RIGHT EDGE: the roll of generated photos laid out by `roll_layout.rs`'s rule (154 px tiles, 4 px
//!   apart, the first one 4 px in, the last column at least the scroll bar's 12 px from the right edge, the leftover
//!   on the right), longer than the view so the scroll bar shows, in the window and in the full view, the new glass at
//!   100 %, in a window 1200 px wide and 1440 px wide. The right 64 px of the window, its whole height
//!   (`edge-<view>-<width>.rgba`; `.size`: width and height, then the scroll bar's x, y, width, height in it, in real
//!   pixels).

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

type Rect = (f32, f32, f32, f32);

fn device(e: &E, s: f32) -> Rect {
    let (p, z) = (e.absolute_position(), e.size());
    (p.x * s, p.y * s, z.width * s, z.height * s)
}

fn crop(px: &[u8], fw: u32, r: (u32, u32, u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity((r.2 * r.3 * 4) as usize);
    for y in r.1..r.1 + r.3 {
        let i = ((y * fw + r.0) * 4) as usize;
        out.extend_from_slice(&px[i..i + (r.2 * 4) as usize]);
    }
    out
}

fn frame(gpu: &Gpu, r: &Rig, st: &State, edge: Option<&EdgeRun>) -> Vec<u8> {
    match edge {
        Some(e) => {
            let _ = r.draw_with(gpu, st, Some((e, true)));
            super::stage_look_c2::settle(gpu, r, e)
        }
        None => r.draw(gpu, st),
    }
}

fn move_to(r: &Rig, x: f32, y: f32) {
    r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

fn bars(gpu: &Gpu, edge: &EdgeRun, folder: &Path) {
    let cases = [(true, 1.0f32), (true, 1.25), (true, 1.5), (true, 1.75), (true, 2.0), (false, 1.0), (false, 1.5)];
    for (glass, scale) in cases {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        let pct = format!("{:.0}", scale * 100.0);
        let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let r = rig(gpu, scale, phys);
        if glass {
            edge.attach(&r.ui);
        }
        r.ui.set_motion_ui(false);
        let st = State { name: "seg-bar", ..BASE };
        for library in [true, false] {
            r.ui.set_library_view(library);
            move_to(&r, 600.0, 400.0);
            let _ = frame(gpu, &r, &st, glass.then_some(edge));
            let control = if library {
                device(&E::find_by_element_type_name(&r.ui, "ViewSwitch").next().expect("the switch"), scale)
            } else {
                let g = device(&E::find_by_element_type_name(&r.ui, "LibraryViewGlyph").next().expect("the button's icon"), scale);
                let (cx, cy) = (g.0 + g.2 / 2.0, g.1 + g.3 / 2.0);
                E::find_by_element_type_name(&r.ui, "SectionChip")
                    .map(|e| device(&e, scale))
                    .find(|c| cx > c.0 && cx < c.0 + c.2 && cy > c.1 && cy < c.1 + c.3)
                    .expect("the Library button")
            };
            let row = device(&E::find_by_element_id(&r.ui, "MainToolbar::hudrow").next().expect("the centre group"), scale);
            let m = 12.0;
            let c = ((row.0 - m).floor() as u32, (row.1 - m).max(0.0).floor() as u32, (row.2 + 2.0 * m).ceil() as u32, (row.3 + 2.0 * m).ceil() as u32);
            let view = if library { "library" } else { "photo" };
            // the pointer on the cell that is not chosen: the switch's Photo cell (its left quarter's middle is inside
            // it in every geometry), or the Library button
            let (hx, hy) = if library { (control.0 + control.2 * 0.25, control.1 + control.3 / 2.0) } else { (control.0 + control.2 / 2.0, control.1 + control.3 / 2.0) };
            for (state, at) in [("rest", (600.0 * scale, 400.0 * scale)), ("hover", (hx, hy))] {
                move_to(&r, at.0 / scale, at.1 / scale);
                let px = frame(gpu, &r, &st, glass.then_some(edge));
                let name = format!("bar-{view}-{look}-{pct}-{state}");
                std::fs::write(folder.join(format!("{name}.rgba")), crop(&px, phys.0, c)).expect("a picture");
                let size = format!("{} {} {} {} {} {}", c.2, c.3, control.0 - c.0 as f32, control.1 - c.1 as f32, control.2, control.3);
                std::fs::write(folder.join(format!("{name}.size")), &size).expect("its size");
                println!("SEG {name}: {size}");
            }
        }
        r.ui.hide().ok();
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
    }
}

fn edges(gpu: &Gpu, folder: &Path) {
    for width in [1200.0f32, 1440.0] {
        for full in [false, true] {
            let scale = 1.0f32;
            let phys = ((width * scale) as u32, (800.0 * scale) as u32);
            let r = rig(gpu, scale, phys);
            let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
            edge.attach(&r.ui);
            r.ui.set_motion_ui(false);
            r.ui.set_library_view(true);
            r.ui.set_roll_bar_vis(0.25);
            r.ui.set_roll_bar_frac(0.3);
            let st = State { name: "seg-edge", film: false, immersive: full, ..BASE };
            let _ = r.draw_with(gpu, &st, Some((&edge, true)));
            let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
            let size = image.size();
            let dev = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
            let reach = r.ui.get_under_top();
            // the roll's layout's rule (`roll_layout.rs`, `ColumnGrid`): as many columns as fit between the left edge's one
            // gap and the scroll bar's 12 px (its inset 4 px and width 8 px), 4 px apart, the first one gap in
            let (cw, ch, gap, right) = (154.0f32, 102.0f32, 4.0f32, 12.0f32);
            let roll_w = size.width;
            let cols = ((roll_w - gap - right + gap) / (cw + gap)).floor().max(1.0) as usize;
            let left = gap;
            let rows = ((size.height + 40.0) / (ch + gap)).ceil() as usize + 1;
            let n = cols * rows;
            let mut pass = RollRenderer::new(&gpu.device);
            let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
            let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
            store.slots.set_view(&keys);
            let mut instances = Vec::new();
            #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
            for i in 0..n {
                let reservation = store.slots.reserve(keys[i].0, keys[i].1).expect("picture slot");
                let photo = super::picture(128, 85, i as u32 + 70).to_rgba8().expect("generated photo");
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
                let (x, y) = (left + (i % cols) as f32 * (cw + gap), reach - 40.0 + (i / cols) as f32 * (ch + gap));
                instances.push(Instance {
                    cell: [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()],
                    photo: [0.0, 0.0, (cw * scale).round(), (ch * scale).round()],
                    uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
                    layer: store.spec.origin(reservation.index).z,
                    state: 2,
                    tier: Tier::Medium as u32,
                    ..Default::default()
                });
            }
            let pages = pass.bind_pages(store.view());
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            let style = Style { scale, cell_fill: [0.0, 0.0, 0.0, 0.32], ..Style::default() };
            let target = pass
                .encode(&gpu.queue, &mut enc, dev, style, &instances, [None, Some(&pages), None, None])
                .expect("the roll's picture")
                .clone();
            gpu.queue.submit([enc.finish()]);
            r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
            move_to(&r, width / 2.0, 400.0);
            let px = frame(gpu, &r, &st, Some(&edge));
            let bar = E::find_by_element_type_name(&r.ui, "MiniVBar").next().map(|e| device(&e, scale)).unwrap_or((0.0, 0.0, 0.0, 0.0));
            let cw_px = (64.0 * scale) as u32;
            let c = (phys.0 - cw_px, 0, cw_px, phys.1);
            let view = if full { "full" } else { "window" };
            let name = format!("edge-{view}-{}", width as u32);
            std::fs::write(folder.join(format!("{name}.rgba")), crop(&px, phys.0, c)).expect("a picture");
            let sz = format!("{} {} {} {} {} {}", c.2, c.3, bar.0 - c.0 as f32, bar.1, bar.2, bar.3);
            std::fs::write(folder.join(format!("{name}.size")), &sz).expect("its size");
            println!("SEG {name}: {sz}; roll {roll_w} wide, {cols} columns, the first {left} px in");
            r.ui.hide().ok();
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        }
    }
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    bars(gpu, edge, folder);
    edges(gpu, folder);
}

//! EDGES (27 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-EDGES-the-librarys-side-borders.md`):
//! the Library's two side edges at the owner's size (3840 x 2160 real pixels, 150 %), pictures only
//! (`FALCON_LOOK_EDGES=<folder>`, `FALCON_LOOK_EDGES_MODE=` `built` (the default: the bar 4 px in, and on the window's
//! edge with Settings, DEVELOPER, "Library scroll bar at the window's edge") or `before` (the layout of before 27
//! November 2026, 16 px each side and the columns centred; run it only on a build whose `rollbar` stands 16 px in, as
//! that day's)). The REAL main window drawn offscreen by the patched renderer with the Library shown, in the new glass's
//! look: a roll picture of generated photos drawn by the roll's own GPU pass, laid out as `roll_layout.rs` lays it at
//! Small, Medium and Large (26, 13 and 7 columns here), the roll longer than the view so the scroll bar shows. For each
//! (`edges-<mode>-<size>`): the left and right 200 real pixels of the window from 300 to 1500 real pixels down (no glass
//! surface there: the title bar's glass is above, the bottom bar's is centred), as raw RGBA (`-left.rgba`,
//! `-right.rgba`), and `.size` (the crops' width and height, the window's width, the first tile's left edge and the last
//! column's right edge, the scroll bar's x and width, in real pixels). It checks nothing. Generated photos only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (3840, 2160);
const CROP: (u32, u32, u32) = (200, 300, 1200); // width, top, height

fn crop(px: &[u8], fw: u32, x0: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((CROP.0 * CROP.2 * 4) as usize);
    for y in CROP.1..CROP.1 + CROP.2 {
        let i = ((y * fw + x0) * 4) as usize;
        out.extend_from_slice(&px[i..i + (CROP.0 * 4) as usize]);
    }
    out
}

/// `roll_layout.rs`'s columns at a preset, in real pixels: the count, the tile's width and height, and the first
/// tile's left edge. `before`: 16 px each side, the leftover split (the left half rounded down); built: the left edge
/// one gap, the right edge the bar's inset and width (`inset` px), the leftover on the right.
fn columns(window: f32, target: (f32, f32), before: bool, inset: f32) -> (usize, f32, f32, f32) {
    let gap = (4.0 * SCALE).round();
    let span = if before { window - 2.0 * (16.0 * SCALE).round() + gap } else { window - gap - ((inset + 8.0) * SCALE).ceil() + gap };
    let width = |n: usize| (span / n as f32).floor() - gap;
    let desired = target.0 * SCALE;
    let mut n = ((span / (desired + gap)).floor() as usize).max(1);
    if (width(n + 1) - desired).abs() < (width(n) - desired).abs() {
        n += 1;
    }
    let w = width(n);
    let h = (w * target.1 / target.0).round();
    let used = w * n as f32 + gap * (n - 1) as f32;
    let left = if before { ((window - used) / 2.0).floor() } else { gap };
    (n, w, h, left)
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let before = std::env::var("FALCON_LOOK_EDGES_MODE").is_ok_and(|m| m == "before");
    let states: &[(&str, bool)] = if before { &[("before", false)] } else { &[("off", false), ("on", true)] };
    for &(mode, on_edge) in states {
        for (size, target, want) in [("small", (94.0f32, 62.0f32), 26usize), ("medium", (190.0, 126.0), 13), ("large", (357.0, 239.0), 7)] {
            let r = rig(gpu, SCALE, PHYS);
            let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
            edge.attach(&r.ui);
            r.ui.set_motion_ui(false);
            r.ui.set_library_view(true);
            r.ui.set_roll_bar_on_edge(on_edge);
            r.ui.set_roll_bar_vis(0.25);
            r.ui.set_roll_bar_frac(0.3);
            let st = State { name: "edges", film: false, ..BASE };
            let _ = r.draw_with(gpu, &st, Some((&edge, true)));
            let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
            let isize = image.size();
            let dev = [(isize.width * SCALE).round() as u32, (isize.height * SCALE).round() as u32];
            let window = dev[0] as f32;
            let (cols, cw, ch, left) = columns(window, target, before, if on_edge { 0.0 } else { 4.0 });
            assert_eq!(cols, want, "{mode} {size}: the columns at 3840 px");
            let gap = (4.0 * SCALE).round();
            let rows = ((dev[1] as f32 + 200.0) / (ch + gap)).ceil() as usize + 1;
            let n = cols * rows;
            let mut pass = RollRenderer::new(&gpu.device);
            let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
            let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
            store.slots.set_view(&keys);
            let mut instances = Vec::new();
            #[expect(clippy::needless_range_loop, reason = "the index is also the photo's seed and its place in the grid")]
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
                let (x, y) = (left + (i % cols) as f32 * (cw + gap), -100.0 + (i / cols) as f32 * (ch + gap));
                instances.push(Instance {
                    cell: [x, y, cw, ch],
                    photo: [0.0, 0.0, cw, ch],
                    uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
                    layer: store.spec.origin(reservation.index).z,
                    state: 2,
                    tier: Tier::Medium as u32,
                    ..Default::default()
                });
            }
            let pages = pass.bind_pages(store.view());
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            let style = Style { scale: SCALE, cell_fill: [0.0, 0.0, 0.0, 0.32], ..Style::default() };
            let target_tex = pass
                .encode(&gpu.queue, &mut enc, dev, style, &instances, [None, Some(&pages), None, None])
                .expect("the roll's picture")
                .clone();
            gpu.queue.submit([enc.finish()]);
            r.ui.set_roll_picture(Image::try_from(target_tex).expect("the Library's texture"));
            r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1280.0, 700.0) });
            let _ = r.draw_with(gpu, &st, Some((&edge, true)));
            let px = super::stage_look_c2::settle(gpu, &r, &edge);
            let bar = E::find_by_element_id(&r.ui, "RollStage::rollbar").next().expect("the scroll bar");
            let (bx, bw) = (bar.absolute_position().x * SCALE, bar.size().width * SCALE);
            let name = format!("edges-{mode}-{size}");
            std::fs::write(folder.join(format!("{name}-left.rgba")), crop(&px, PHYS.0, 0)).expect("a picture");
            std::fs::write(folder.join(format!("{name}-right.rgba")), crop(&px, PHYS.0, PHYS.0 - CROP.0)).expect("a picture");
            let last = left + cols as f32 * (cw + gap) - gap;
            let sz = format!("{} {} {} {} {} {} {}", CROP.0, CROP.2, window, left, last, bx, bw);
            std::fs::write(folder.join(format!("{name}.size")), &sz).expect("its size");
            println!("EDGES {name}: {sz}; {cols} columns of {cw} x {ch}");
            r.ui.hide().ok();
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        }
    }
}

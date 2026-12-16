//! B3 (19 November 2026): the Library in the full view, pictures only (`FALCON_LOOK_FULLBAR=<folder>`). The REAL main
//! window drawn offscreen by the patched renderer with the Library shown in the full view: a roll picture of generated
//! photos filling the window (the roll's own GPU pass), scrolled so that the floating heading shows (placed as Rust
//! places it: on the tiles' left edge, 8 px under the roll's upper edge), first with the bottom bar hidden (just after
//! entering), then shown (after a movement of the pointer, which then rests on the bar's padding): the new glass at
//! 100 % and 150 %, legacy blur at 100 %.
//! "Interface motion" is off, so each frame is an end state. Each frame is written to the folder as raw RGBA
//! (`<name>.rgba`, with `<name>.size`: the device width and height, then the floating heading's box and the bar's
//! box in device pixels: x, y, w, h each) for the main session to look at; it checks nothing. Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::RollFloat;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const COLS: usize = 7;
const ROWS: usize = 8;

fn device_box(e: Option<E>, scale: f32) -> [f32; 4] {
    e.map_or([0.0; 4], |e| {
        let (p, s) = (e.absolute_position(), e.size());
        [(p.x * scale).round(), (p.y * scale).round(), (s.width * scale).round(), (s.height * scale).round()]
    })
}

fn sheet(gpu: &Gpu, look: &str, scale: f32, glass: bool, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_motion_ui(false);
    r.ui.set_library_view(true);
    // The full view: the rig sets `immersive` from the state at every draw.
    let state = State { name: "fullbar", film: false, immersive: true, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let reach = r.ui.get_under_top();
    let mut pass = RollRenderer::new(&gpu.device);
    let n = COLS * ROWS;
    let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let (cw, ch) = (154.0f32, 102.0f32);
    // Scrolled: the first row stands 40 px above the roll's upper edge (its slice's heading is out of view).
    let place = |i: usize| (12.0 + (i % COLS) as f32 * (cw + 8.0), reach - 40.0 + (i / COLS) as f32 * (ch + 8.0));
    let mut instances = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for i in 0..n {
        let reservation = store.slots.reserve(keys[i].0, keys[i].1).expect("picture slot");
        let photo = super::picture(128, 85, i as u32 + 50).to_rgba8().expect("generated photo");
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
        let (x, y) = place(i);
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
    // The floating heading, as `roll_headings::place` puts it: on the tiles' left edge, 8 px under the roll's upper
    // edge, in whole real pixels of the picture.
    r.ui.set_roll_float(RollFloat {
        name: "Event".into(),
        detail: "56 photos".into(),
        x: (12.0 * scale).round() as i32,
        y: ((reach + 8.0) * scale).round() as i32,
        w: ((COLS as f32 * (cw + 8.0) - 8.0) * scale).round() as i32,
    });
    r.ui.set_roll_float_on(true);
    let frame = |name: &str| {
        let pixels = if glass {
            let _ = r.draw_with(gpu, &state, Some((&edge, true)));
            super::stage_look_c2::settle(gpu, &r, &edge)
        } else {
            r.draw(gpu, &state)
        };
        let head = device_box(E::find_by_element_id(&r.ui, "RollStage::floathead").next(), scale);
        let bar = device_box(E::find_by_element_id(&r.ui, "RollStage::bottombar").next(), scale);
        let name = format!("{name}-{look}");
        std::fs::write(folder.join(format!("{name}.rgba")), &pixels).expect("a frame");
        let mut size = format!("{} {}", phys.0, phys.1);
        for v in head.iter().chain(bar.iter()) {
            size += &format!(" {v}");
        }
        std::fs::write(folder.join(format!("{name}.size")), size).expect("its size");
        println!(
            "FULLBAR {name}: immersive {}, glass-on {}, under-top {}, float-on {}, bar opacity {}",
            r.ui.get_immersive(),
            r.ui.get_glass_on(),
            r.ui.get_under_top(),
            r.ui.get_roll_float_on(),
            E::find_by_element_id(&r.ui, "RollStage::bottombar").next().map_or(-1.0, |e| e.computed_opacity())
        );
    };
    frame("hidden");
    // A movement of the pointer over the roll, then onto the bar's padding (its top left corner, beside no control),
    // where it rests: the rig's clock moves a minute between frames, so only the pointer on the bar keeps it shown.
    let bar = E::find_by_element_id(&r.ui, "RollStage::bottombar").next().expect("the bar");
    let (b, _) = (bar.absolute_position(), bar.size());
    for (x, y) in [(600.0f32, 300.0f32), (610.0, 300.0), (b.x + 3.0, b.y + 3.0)] {
        r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    }
    frame("shown");
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, scale, glass) in
        [("new-glass-100", 1.0f32, true), ("new-glass-150", 1.5, true), ("legacy-blur-100", 1.0, false)]
    {
        sheet(gpu, look, scale, glass, folder);
    }
}

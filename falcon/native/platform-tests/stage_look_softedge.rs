//! SOFTEDGE (5 December 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-SOFTEDGE-the-soft-edge-in-the-glass-
//! steps.md`): THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_SOFTEDGE=<folder>`): the soft edge at the glass quality's Full
//! beside its Efficient. The real main window is drawn offscreen by the patched renderer at 150 % in a
//! 1200 x 800 window, the soft edge drawn by the app's own wiring (`soft_edge_wire.rs`, compiled in by
//! `stage_look_edge.rs`) at each step (`EdgeGpu::set_work`), over the light and the dark busy generated pictures
//! (`stage_look_glasseff`'s: `stage_look_lglass2::busy_photo`, and the same at a tenth of its light), zoomed in so the
//! photo lies under the title bar and the filmstrip, the filmstrip shown, the grid closed. Each frame settles on a fresh
//! edge (its tones and C2's weight taken at once, the clock on a fixed step), so the two steps' frames have the same
//! history.
//!
//! Written: `<picture>-<step>.rgba` (raw RGBA, 1800 x 1200), and `places.txt`: one line a frame (its name, its size,
//! the title bar's crop and the filmstrip's crop, `label x y w h` in real pixels), then one line a frame with the band
//! markers the renderer reached in its last frame (`markers <name> <reached> <drawn> <flushed>`: each band marker it
//! reached, each that recorded passes of its own, each that flushed the frame first).

use super::stage_look_edge::{soft_edge_wire, EdgeRun};
use super::*;
use soft_edge_wire::EdgeWork;
use std::fmt::Write as _;
use std::path::Path;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (1800, 1200);

/// The light busy picture, or the same at a tenth of its light (`stage_look_glasseff::picture`'s two).
fn picture(light: bool) -> Image {
    let busy = super::stage_look_lglass2::busy_photo(1500, 1000).to_rgba8().expect("the busy picture's pixels");
    if light {
        return Image::from_rgba8(busy);
    }
    let dark = |v: u8| {
        let e = f64::from(v) / 255.0;
        let lin = if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) } * 0.1;
        let e = if lin <= 0.0031308 { lin * 12.92 } else { 1.055 * lin.powf(1.0 / 2.4) - 0.055 };
        (e * 255.0).round() as u8
    };
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(busy.width(), busy.height());
    for (o, p) in buf.make_mut_slice().iter_mut().zip(busy.as_slice()) {
        *o = Rgba8Pixel { r: dark(p.r), g: dark(p.g), b: dark(p.b), a: 255 };
    }
    Image::from_rgba8(buf)
}

/// Frames with the clock moved a minute between them until every animation is over and the edge's tones and C2's
/// weight have settled (three frames in a row with nothing easing). The last frame's pixels.
fn settle(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Vec<u8> {
    let mut calm = 0;
    for i in 0..2000 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, true);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        edge.after();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = edge.edge.borrow_mut().collect(true);
        calm = if i >= 3 && !edge.edge.borrow().easing() { calm + 1 } else { 0 };
        if calm >= 3 {
            break;
        }
    }
    read_rgba(gpu, &r.target)
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the frames' folder");
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_img_aspect(1.5);
    ui.set_zoom(1.6);
    ui.set_pan_x(0.0);
    ui.set_pan_y(0.0);
    ui.set_region_active(false);
    ui.set_grid_open(false);
    ui.set_film_visible(true);
    ui.set_compare(false);
    ui.set_immersive(false);
    ui.set_raw_open(false);
    ui.set_info_open(false);
    let mut places = String::new();
    let mut markers = String::new();
    // The crops: the title bar's band and C2's overlay below it (to 103 px and a little past), and the filmstrip's band
    // (108 px from the window's bottom and a little above), over the window's middle 900 real pixels.
    let (cx, cw) = (450u32, 900u32);
    let top_h = (120.0 * SCALE) as u32;
    let film_h = (130.0 * SCALE) as u32;
    for (light, pic) in [(true, "light"), (false, "dark")] {
        ui.set_photo(picture(light));
        for (work, step) in [(EdgeWork::Full, "full"), (EdgeWork::Efficient, "efficient")] {
            let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
            edge.step.set(Some((std::time::Instant::now(), 0)));
            edge.edge.borrow_mut().set_work(work);
            edge.attach(ui);
            let px = settle(gpu, &r, &edge);
            let name = format!("{pic}-{step}");
            std::fs::write(folder.join(format!("{name}.rgba")), &px).expect("a frame");
            let _ = writeln!(places, "{name} {} {} titlebar {cx} 0 {cw} {top_h} filmstrip {cx} {} {cw} {film_h}", PHYS.0, PHYS.1, PHYS.1 - film_h);
            let stats = edge.stats.borrow();
            let bands: Vec<_> = stats.iter().filter(|s| s.source_clip[2] > 0).collect();
            let merged = edge.edge.borrow().frame.merged;
            let _ = writeln!(
                markers,
                "markers {name} {} {} {} merged={merged}",
                bands.len(),
                bands.iter().filter(|s| s.encoded).count() - usize::from(merged),
                bands.iter().filter(|s| s.flushed).count()
            );
            println!("SOFTEDGE {name}: band markers reached {}, merged {merged}", bands.len());
        }
    }
    std::fs::write(folder.join("places.txt"), places + &markers).expect("the places");
    println!("SOFTEDGE frames written to {}", folder.display());
}

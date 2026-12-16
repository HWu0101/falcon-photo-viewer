//! THE LIBRARY'S TITLE BAR BEFORE ANY PHOTO WAS OPENED, AND THE FLOATING HEADING UNDER THE POINTER: THE OWNER'S SHEET'S
//! FRAMES (`FALCON_LOOK_FIX21B=<folder>`, 30 November 2026; brief `BRIEF-FIX21B-three-things-in-the-library-and-on-the-
//! start-screen.md`, jobs 2 and 3). It checks nothing. The real main window drawn offscreen at 2560 x 1440 and 150 % (a
//! 4K screen), the Library by folder over a roll of real photos drawn by the roll's own pass (`stage_look_bar::roll`;
//! `FALCON_LOOK_FIX21B_COVERS=<folder>`: covers made from the approved test set, as for `FALCON_LOOK_BAR`). The photo
//! view never had a list (`count-all` 0, as when Falcon starts into the Library); the Library's own numbers are written
//! where its frame writes them (`lib-count-all`, the roll's counter, the whole Library's two counts). Shots (`SHOTS`), in
//! the new glass and in legacy blur: the roll at its top (the title bar); scrolled into a folder, the floating heading at
//! rest; the same with the pointer on it.
//!
//! THE FLOATING HEADING'S GLASS is the Python real glass's (the lanes' own glass is never in a picture for the owner),
//! as `stage_look_bar`'s bars: with the new glass each shot writes `<shot>-backdrop` (the frame as the heading's glass
//! reads it), `<shot>-frame` (the whole frame, the heading on glass that shows nothing), `<shot>-black` and
//! `<shot>-white` (the soft edge off, the roll all black and all white: the heading's own drawing, its words and its
//! wash, in colour and coverage). Legacy blur: `<shot>-frame` alone. `<shot>.txt`: the frame's size and scale, the
//! roll's top (`reach`, real px), the heading (`head`: x, y, w, h and its corner, real px) while it shows, and each of
//! the title bar's chips (`chip`: x, y, w, h).

use super::stage_look_bar::{covers, roll, Shot};
use super::stage_look_edge::EdgeRun;
use super::*;
use crate::title_row;
use falcon_ui::{GlassSlot, LibraryCounter, RollFloat};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALE: f32 = 1.5;
const LOGICAL: (u32, u32) = (2560, 1440);
/// The Library's photos and the whole Library's flags and rejects.
const PHOTOS: i32 = 864;
const FLAGS: i32 = 76;
const REJECTS: i32 = 9;

struct Look {
    name: &'static str,
    glass: bool,
    /// App px the roll is scrolled from its top (0: at rest, no floating heading).
    scroll: f32,
    hover: bool,
}

const LOOKS: [Look; 6] = [
    Look { name: "bar", glass: true, scroll: 0.0, hover: false },
    Look { name: "float", glass: true, scroll: 400.0, hover: false },
    Look { name: "float-hover", glass: true, scroll: 400.0, hover: true },
    Look { name: "bar-legacy", glass: false, scroll: 0.0, hover: false },
    Look { name: "float-legacy", glass: false, scroll: 400.0, hover: false },
    Look { name: "float-hover-legacy", glass: false, scroll: 400.0, hover: true },
];

fn shot(l: &Look) -> Shot {
    Shot { name: l.name, logical: LOGICAL, scale: SCALE, glass: l.glass, level: 1, scroll: l.scroll }
}

/// The Library by folder, entered with no photo ever opened, as its frame leaves the window: the roll's counter on its
/// first photo, the Library's photos and counts; the floating heading over the folder scrolled into, where Rust places
/// it (its name 12 px right of the tiles' left edge, 8 px under the roll's top; to the tiles' right edge).
fn library(r: &Rig, l: &Look) {
    let ui = &r.ui;
    ui.set_library_view(true);
    ui.set_roll_levels_ready(4);
    ui.set_roll_timeline(false);
    ui.set_roll_scrolled(l.scroll > 0.0);
    ui.set_count_all(0);
    ui.set_lib_count_all(PHOTOS);
    ui.set_lib_count_picks(FLAGS);
    ui.set_lib_count_rejects(REJECTS);
    let n = PHOTOS.to_string().len();
    ui.set_roll_counter(LibraryCounter {
        order: 1,
        text: format!("1/{PHOTOS}").into(),
        widest_a: format!("{}/{PHOTOS}", "0".repeat(n)).into(),
        widest_b: format!("{}/{PHOTOS}", "8".repeat(n)).into(),
    });
    let image = E::find_by_element_id(ui, "RollStage::rollimage").next().expect("the Library's picture");
    let s = SCALE;
    let x = (14.0 * s).round();
    let w = ((image.size().width - 12.0) * s).round() - x;
    ui.set_roll_float(RollFloat { name: "2026-02-11 Islands".into(), detail: "412 photos".into(), x: x as i32, y: ((ui.get_under_top() + 8.0) * s).round() as i32, w: w as i32 });
    ui.set_roll_float_on(l.scroll > 0.0);
}

/// The heading's slot: planned at exactly the rectangle it reports, on the probe's canvas (which holds nothing), so it
/// shows no glass, no fill, no shadow and no line (`on`); else off.
fn probe_slot(r: &Rig, on: bool) {
    let g = glass_registry::report(&r.ui, GlassId::LibraryHeading).rect;
    let slot = if on && g.w > 0.0 && g.h > 0.0 {
        let (cw, ch) = ((g.w * SCALE).ceil(), (g.h * SCALE).ceil());
        GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: cw as i32, clip_h: ch as i32, x: g.x, y: g.y, w: cw / SCALE, h: ch / SCALE, gen: 0 }
    } else {
        GlassSlot::default()
    };
    glass_registry::set_slot(&r.ui, GlassId::LibraryHeading, slot);
}

/// One settled frame (the soft edge `edge_on`; the heading's slot planned when `head`): its pixels, and the probe's
/// copy of the frame at the heading's glass marker. Legacy blur: no edge, no probe.
fn settled(gpu: &Gpu, r: &Rig, l: &Look, edge: Option<&EdgeRun>, edge_on: bool, head: bool) -> (Vec<u8>, Option<Vec<u8>>) {
    let (mut px, mut copy) = (Vec::new(), None);
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        title_row::tick(&r.ui, None, None);
        if let Some(e) = edge {
            e.before(&r.ui, edge_on);
        }
        library(r, l);
        slint::platform::update_timers_and_animations();
        if let Some(e) = edge {
            probe_slot(r, head);
            e.probe.borrow_mut().copy = None;
        }
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        if let Some(e) = edge {
            e.after();
        }
        px = read_rgba(gpu, &r.target);
        copy = edge.and_then(|e| e.probe.borrow_mut().copy.take()).map(|(buf, row, (w, h))| {
            buf.slice(..).map_async(wgpu::MapMode::Read, |m| m.expect("map"));
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let v = buf.slice(..).get_mapped_range();
            (0..h).flat_map(|y| v[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect()
        });
    }
    (px, copy)
}

fn part(e: &E) -> String {
    let (p, z) = (e.absolute_position(), e.size());
    format!("{} {} {} {}", p.x * SCALE, p.y * SCALE, z.width * SCALE, z.height * SCALE)
}

fn shoot(gpu: &Gpu, out: &Path, l: &Look, covers: &[Vec<u8>]) {
    let s = shot(l);
    let phys = ((LOGICAL.0 as f32 * SCALE) as u32, (LOGICAL.1 as f32 * SCALE) as u32);
    let r = rig(gpu, SCALE, phys);
    r.ui.set_motion_ui(false);
    r.ui.set_glass_on(l.glass);
    r.ui.set_stage_under_on(l.glass);
    r.ui.set_title_bar_way(if l.glass { 1 } else { 0 });
    r.ui.set_path_text("".into());
    title_row::wire(&r.ui);
    title_row::set_crumbs(&r.ui, &super::stage_look_rowmenu::crumbs(&["Photos", "2026"], None));
    let save = |name: &str, px: &[u8]| std::fs::write(out.join(format!("{}-{name}.rgba", l.name)), px).expect("a frame");
    let state = State { name: "fix21b", film: false, ..BASE };
    let edge = l.glass.then(|| {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let probe = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fix21b-probe"),
            size: wgpu::Extent3d { width: 4096, height: 512, depth_or_array_layers: 1 },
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
        edge
    });
    library(&r, l);
    let _ = r.draw_with(gpu, &state, edge.as_ref().map(|e| (e, true)));
    r.ui.set_roll_picture(roll(gpu, &r, &s, covers, None));
    library(&r, l);
    if l.hover {
        let e = E::find_by_element_id(&r.ui, "RollStage::floathead").next().expect("the floating heading");
        let (p, z) = (e.absolute_position(), e.size());
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(p.x + z.width / 2.0, p.y + z.height / 2.0) });
    } else {
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    }
    let head = l.scroll > 0.0;
    if let Some(e) = &edge {
        if head {
            let (_, backdrop) = settled(gpu, &r, l, Some(e), true, true);
            save("backdrop", &backdrop.expect("the heading's marker was reached"));
        }
        let (frame, _) = settled(gpu, &r, l, Some(e), true, head);
        save("frame", &frame);
        if head {
            for (name, v) in [("black", 0u8), ("white", 255u8)] {
                r.ui.set_roll_picture(roll(gpu, &r, &s, covers, Some(v)));
                let (m, _) = settled(gpu, &r, l, Some(e), false, true);
                save(name, &m);
            }
        }
    } else {
        let (frame, _) = settled(gpu, &r, l, None, false, false);
        save("frame", &frame);
    }
    let mut text = format!("{} {} {SCALE}\nreach {}\n", phys.0, phys.1, r.ui.get_under_top() * SCALE);
    if head {
        let e = E::find_by_element_id(&r.ui, "RollStage::floathead").next().expect("the floating heading");
        text += &format!("head {} {}\n", part(&e), 8.0 * SCALE);
    }
    for e in E::find_by_element_type_name(&r.ui, "HudChip") {
        if e.size().width > 0.0 && e.absolute_position().y < 44.0 {
            text += &format!("chip {}\n", part(&e));
        }
    }
    std::fs::write(out.join(format!("{}.txt", l.name)), text).expect("its places");
    println!("FIX21B: {} ({} x {})", l.name, phys.0, phys.1);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let dir = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_FIX21B_COVERS").expect("FALCON_LOOK_FIX21B_COVERS: the covers' folder"));
    let covers = covers(&dir);
    for l in &LOOKS {
        shoot(gpu, out, l, &covers);
    }
    println!("FIX21B: frames written to {}", out.display());
}

//! THE LIBRARY'S BOTTOM BAR IN NARROW WINDOWS AND THE ROLL'S SOFT TOP EDGE: THE OWNER'S SHEET'S FRAMES
//! (`FALCON_LOOK_BAR=<folder>`, 30 November 2026). It checks nothing. The real main window drawn offscreen, the Library
//! in Timeline over a roll of real photos drawn by the roll's own pass (`FALCON_LOOK_BAR_COVERS=<folder>`: covers made
//! from the approved test set, `c<NN>.rgba`, 240 x 160 each, in turn across the rows). Shots (`SHOTS`): the owner's size
//! (2560 x 1440 at 150 %, where the bar's one row fits), the smallest window (560 x 720 at 100 %) and half a 1080p screen
//! at 150 % (640 x 720), in the new glass and in legacy blur, with Days (and at 640 with Months); the owner's size at
//! the roll's top at rest and scrolled (the soft top edge).
//!
//! THE BARS' GLASS is the Python real glass's (the lanes' own glass is never in a picture for the owner): with the new
//! glass each shot writes `<shot>-backdrop` (the frame as the bar's glass reads it: the copy at the bar's glass marker,
//! the upper bar not drawn yet), `<shot>-frame` (the whole frame with both bars on glass that shows nothing),
//! `<shot>-black` and `<shot>-white` (the soft edge off, the roll all black and all white: the bars' contents' colour
//! and coverage, exactly). Legacy blur: `<shot>-frame` alone. `<shot>.txt`: the frame's size and scale, then one line a
//! bar shown (`bar` or `levels`: x, y, w, h in real pixels, and its corner in real pixels).
//!
//! WITH `FALCON_LOOK_BAR_GONE=1` (GONELIB, 3 December 2026) the shots are [`GONE`] instead, and no covers are read: the
//! Library by folder on a folder it cannot read (the window's `roll-unreadable`: the folder with an x and "Couldn't read
//! this folder"), its roll empty as the app draws it (the roll's own pass with no tile; the mattes all black and all
//! white), in a 1200 x 800 window at 100 % and 150 %, in both looks. Beside each, the photo view's own "Couldn't read
//! this folder" in the same window (`stage_look_pins::unreadable`: its plain folder before GONEFOLDER, the folder with
//! an x after it, 6 December 2026), and that screen alone at 125 % and 200 % in the new glass.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::GlassSlot;
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;

/// The two bars, in paint order: their glass id, the element drawn and their name in `<shot>.txt`.
const BARS: [(GlassId, &str, &str); 2] = [(GlassId::LibraryBar, "RollStage::bottombar", "bar"), (GlassId::LibraryLevels, "RollStage::levelsbar", "levels")];
const COVER: (u32, u32) = (240, 160);

/// One shot (also `stage_look_fix21b`'s, which draws its roll with [`roll`]).
pub(super) struct Shot {
    pub(super) name: &'static str,
    pub(super) logical: (u32, u32),
    pub(super) scale: f32,
    pub(super) glass: bool,
    pub(super) level: i32,
    /// App px the roll is scrolled from its top (0: at rest).
    pub(super) scroll: f32,
}

const SHOTS: [Shot; 12] = [
    Shot { name: "wide", logical: (2560, 1440), scale: 1.5, glass: true, level: 1, scroll: 0.0 },
    Shot { name: "wide-legacy", logical: (2560, 1440), scale: 1.5, glass: false, level: 1, scroll: 0.0 },
    Shot { name: "small", logical: (560, 720), scale: 1.0, glass: true, level: 1, scroll: 0.0 },
    Shot { name: "small-legacy", logical: (560, 720), scale: 1.0, glass: false, level: 1, scroll: 0.0 },
    Shot { name: "half", logical: (640, 720), scale: 1.5, glass: true, level: 1, scroll: 0.0 },
    Shot { name: "half-legacy", logical: (640, 720), scale: 1.5, glass: false, level: 1, scroll: 0.0 },
    Shot { name: "half-months", logical: (640, 720), scale: 1.5, glass: true, level: 2, scroll: 0.0 },
    Shot { name: "half-months-legacy", logical: (640, 720), scale: 1.5, glass: false, level: 2, scroll: 0.0 },
    Shot { name: "top-rest", logical: (2560, 1440), scale: 1.5, glass: true, level: 1, scroll: 0.0 },
    Shot { name: "top-scrolled", logical: (2560, 1440), scale: 1.5, glass: true, level: 1, scroll: 70.0 },
    Shot { name: "top-rest-legacy", logical: (2560, 1440), scale: 1.5, glass: false, level: 1, scroll: 0.0 },
    Shot { name: "top-scrolled-legacy", logical: (2560, 1440), scale: 1.5, glass: false, level: 1, scroll: 70.0 },
];

/// The Library on a folder it cannot read (`FALCON_LOOK_BAR_GONE`; [`gone`] tells them by name).
const GONE: [Shot; 4] = [
    Shot { name: "gone-100", logical: (1200, 800), scale: 1.0, glass: true, level: 0, scroll: 0.0 },
    Shot { name: "gone-100-legacy", logical: (1200, 800), scale: 1.0, glass: false, level: 0, scroll: 0.0 },
    Shot { name: "gone-150", logical: (1200, 800), scale: 1.5, glass: true, level: 0, scroll: 0.0 },
    Shot { name: "gone-150-legacy", logical: (1200, 800), scale: 1.5, glass: false, level: 0, scroll: 0.0 },
];

/// A shot of [`GONE`]: the Library by folder on a folder it cannot read, its roll empty.
fn gone(s: &Shot) -> bool {
    s.name.starts_with("gone")
}

pub(super) fn covers(dir: &Path) -> Vec<Vec<u8>> {
    let want = (COVER.0 * COVER.1 * 4) as usize;
    let mut out = Vec::new();
    while let Ok(px) = std::fs::read(dir.join(format!("c{:02}.rgba", out.len()))) {
        assert_eq!(px.len(), want, "a cover is 240 x 160 RGBA");
        out.push(px);
    }
    assert!(!out.is_empty(), "covers in FALCON_LOOK_BAR_COVERS");
    out
}

/// The roll's picture: rows of 3:2 tiles about 154 x 102 app px, 8 px apart, filling the roll's width 12 px in from each
/// side, the first row 18 px under the roll's top less `scroll`, each tile a cover in turn (`flat`: every pixel that grey instead, the tiles
/// still there: the mattes).
pub(super) fn roll(gpu: &Gpu, r: &Rig, s: &Shot, covers: &[Vec<u8>], flat: Option<u8>) -> Image {
    let scale = s.scale;
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    // An empty roll's mattes: the whole picture that grey (the pass with no tile leaves its ground clear).
    if let (true, Some(v)) = (gone(s), flat) {
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(device[0], device[1]);
        buf.make_mut_bytes().chunks_mut(4).for_each(|p| p.copy_from_slice(&[v, v, v, 255]));
        return Image::from_rgba8(buf);
    }
    let reach = r.ui.get_under_top();
    let cols = ((size.width - 24.0 + 8.0) / 162.0).round().max(1.0) as usize;
    let pitch_x = (size.width - 24.0 + 8.0) / cols as f32;
    let (cw, ch) = (pitch_x - 8.0, (pitch_x - 8.0) * 2.0 / 3.0);
    let pitch_y = ch + 8.0;
    let first = reach + 18.0 - s.scroll;
    let rows = ((size.height - first + pitch_y) / pitch_y).ceil().max(1.0) as usize + 1;
    // A folder it cannot read: the roll's own pass with no tile, as the app draws an empty roll.
    let n = if gone(s) { 0 } else { cols * rows };
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, (n as u32).max(1)).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let mut instances = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let (x, y) = (12.0 + (i % cols) as f32 * pitch_x, first + (i / cols) as f32 * pitch_y);
        let cell = [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()];
        let reservation = store.slots.reserve(key.0, key.1).expect("picture slot");
        let px: Vec<u8> = match flat {
            Some(v) => (0..COVER.0 * COVER.1).flat_map(|_| [v, v, v, 255]).collect(),
            None => covers[i % covers.len()].clone(),
        };
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
            &px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(COVER.0 * 4), rows_per_image: Some(COVER.1) },
            wgpu::Extent3d { width: COVER.0, height: COVER.1, depth_or_array_layers: 1 },
        );
        instances.push(Instance {
            cell,
            photo: [0.0, 0.0, cell[2], cell[3]],
            uv: store.image_uv(reservation, [COVER.0, COVER.1]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui)).expect("the app's badge page");
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    // The roll's ground: the stage's colour (legacy blur) or black 32 % over the window's ground (the new glass); the
    // mattes' ground is the matte's grey, so the whole roll is that grey.
    let cell_fill = match flat {
        Some(v) => [f32::from(v) / 255.0, f32::from(v) / 255.0, f32::from(v) / 255.0, 1.0],
        None if s.glass => [0.0, 0.0, 0.0, 0.32],
        None => [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0],
    };
    let style = Style { scale, cell_fill, ..Style::default() };
    let target = pass.encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    Image::try_from(target).expect("the Library's texture")
}

/// The Library in Timeline at the shot's level, the levels ready, the roll's flag of the soft top edge as its place.
fn library(r: &Rig, s: &Shot) {
    let ui = &r.ui;
    ui.set_library_view(true);
    ui.set_roll_levels_ready(4);
    // A folder it cannot read: by folder (the Library's own default), the folder with an x and the words.
    ui.set_roll_timeline(!gone(s));
    ui.set_roll_unreadable(gone(s));
    ui.set_roll_timeline_level(s.level);
    // The Up button (2 December 2026): ready in the owner's size's shots (the roll scrolled into a slice), held in the
    // others (at a slice's first photo), so the sheet shows both of its looks.
    ui.set_roll_up_ready(s.name.starts_with("wide"));
    ui.set_roll_scrolled(s.scroll > 0.0);
    ui.set_roll_float_on(false);
}

/// The bars' slots: those of `on` planned at exactly the rectangle each reports, on the probe's canvas (which holds
/// nothing), so each shows no glass and has no fill, no shadow and no line; the others off.
fn probe_slots(r: &Rig, scale: f32, on: &[GlassId]) {
    for (id, ..) in BARS {
        let g = glass_registry::report(&r.ui, id).rect;
        let slot = if on.contains(&id) && g.w > 0.0 && g.h > 0.0 {
            let (cw, ch) = ((g.w * scale).ceil(), (g.h * scale).ceil());
            GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: cw as i32, clip_h: ch as i32, x: g.x, y: g.y, w: cw / scale, h: ch / scale, gen: 0 }
        } else {
            GlassSlot::default()
        };
        glass_registry::set_slot(&r.ui, id, slot);
    }
}

/// One settled frame (the soft edge `edge_on`, the bars of `on` planned): its pixels, and the probe's copy of the frame
/// at the LAST of those bars' glass markers.
fn probe_frame(gpu: &Gpu, r: &Rig, s: &Shot, edge: &EdgeRun, edge_on: bool, on: &[GlassId]) -> (Vec<u8>, Option<Vec<u8>>) {
    let (mut px, mut copy) = (Vec::new(), None);
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, edge_on);
        library(r, s);
        slint::platform::update_timers_and_animations();
        probe_slots(r, s.scale, on);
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
}

fn shoot(gpu: &Gpu, out: &Path, s: &Shot, covers: &[Vec<u8>]) {
    let phys = ((s.logical.0 as f32 * s.scale) as u32, (s.logical.1 as f32 * s.scale) as u32);
    let r = rig(gpu, s.scale, phys);
    r.ui.set_motion_ui(false);
    let save = |name: &str, px: &[u8]| std::fs::write(out.join(format!("{}-{name}.rgba", s.name)), px).expect("a frame");
    let state = State { name: "bar", film: false, ..BASE };
    if s.glass {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let probe = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bar-probe"),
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
        library(&r, s);
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        r.ui.set_roll_picture(roll(gpu, &r, s, covers, None));
        let (_, backdrop) = probe_frame(gpu, &r, s, &edge, true, &[GlassId::LibraryBar]);
        save("backdrop", &backdrop.expect("the bar's marker was reached"));
        let both: Vec<GlassId> = BARS.iter().map(|b| b.0).collect();
        let (frame, _) = probe_frame(gpu, &r, s, &edge, true, &both);
        save("frame", &frame);
        for (name, v) in [("black", 0u8), ("white", 255u8)] {
            r.ui.set_roll_picture(roll(gpu, &r, s, covers, Some(v)));
            let (m, _) = probe_frame(gpu, &r, s, &edge, false, &both);
            save(name, &m);
        }
    } else {
        r.ui.set_glass_on(false);
        r.ui.set_stage_under_on(false);
        library(&r, s);
        let _ = r.draw(gpu, &state);
        r.ui.set_roll_picture(roll(gpu, &r, s, covers, None));
        library(&r, s);
        save("frame", &r.draw(gpu, &state));
    }
    let mut text = format!("{} {} {}\n", phys.0, phys.1, s.scale);
    for (_, id, name) in BARS {
        if let Some(e) = E::find_by_element_id(&r.ui, id).next() {
            let (p, z) = (e.absolute_position(), e.size());
            text += &format!("{name} {} {} {} {} {}\n", p.x * s.scale, p.y * s.scale, z.width * s.scale, z.height * s.scale, 12.0 * s.scale);
        }
    }
    // A folder it cannot read: the roll's, the folder's and the words' places (real pixels; no corner).
    for (id, name) in [("MainWindow::rollstage", "roll"), ("RollStage::gonefolder", "folder"), ("RollStage::gonewords", "words")] {
        if let Some(e) = E::find_by_element_id(&r.ui, id).next().filter(|_| gone(s)) {
            let (p, z) = (e.absolute_position(), e.size());
            text += &format!("{name} {} {} {} {} 0\n", p.x * s.scale, p.y * s.scale, z.width * s.scale, z.height * s.scale);
        }
    }
    std::fs::write(out.join(format!("{}.txt", s.name)), text).expect("its places");
    println!("BAR: {} ({} x {})", s.name, phys.0, phys.1);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let gone = std::env::var_os("FALCON_LOOK_BAR_GONE").is_some();
    let covers = if gone {
        Vec::new() // an empty roll has no tile
    } else {
        covers(&std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_BAR_COVERS").expect("FALCON_LOOK_BAR_COVERS: the covers' folder")))
    };
    for s in if gone { &GONE[..] } else { &SHOTS[..] } {
        shoot(gpu, out, s, &covers);
        // Beside it, the photo view's own "Couldn't read this folder" in the same window, scale and look (GONEFOLDER).
        if let Some(tag) = s.name.strip_prefix("gone-") {
            super::stage_look_pins::unreadable(gpu, out, tag, s.logical, s.scale, s.glass);
        }
    }
    // The photo view's screen also at 125 % and 200 % (its folder with an x sharp at every scale; no Library shot).
    if gone {
        for (tag, scale) in [("125", 1.25), ("200", 2.0)] {
            super::stage_look_pins::unreadable(gpu, out, tag, (1200, 800), scale, true);
        }
    }
    println!("BAR: frames written to {}", out.display());
}

//! LGLASS (25 November 2026): THE LIBRARY'S GLASS OVER THE MOVING ROLL, its cost while the roll moves
//! (`FALCON_LOOK_LGLASS_COST=1`). The REAL main window offscreen at 1800 x 1200 (app px) and 150 % (2700 x 1800 real
//! pixels), the Library shown in Timeline (Days), the soft edge on by the app's own wiring
//! (`EdgeRun`), a generated roll that moves 16 real pixels a frame under the bar and the floating heading (a new picture
//! each frame, made before the frame). The four surfaces' glass is the corner pills' (`stage_look_a4::pills`), each
//! planned where its host reports it, with its ease request, and drawn on the lane's hook as the app's hook draws a
//! surface (`TipGlass`'s tiles), so every glass marker the app draws here is drawn here.
//!
//! Three ways, each over the same moving roll, with the heading and the bar shown, then with the reading line and the
//! note shown too:
//! - "today": the four surfaces solid and the shade below the bar not shown: what the frame draws before this job;
//! - "the shade only": the title bar's shade below the bar over the roll (C2's overlay), the surfaces solid;
//! - "glass": the shade and the four surfaces' glass, as the app draws them now.
//!
//! Per frame: the interface's time (the main thread's render of the frame: what Slint draws, flushes and submits,
//! the glass markers' work included; not the wait for the graphics card) and the graphics card's span (a timestamp
//! before the frame's first command and one after its last); the markers drawn and how many flushed the frame. Medians
//! and the 95th percentile over 40 frames after 12 to settle. This lane draws in the test build (the app's own crates
//! unoptimised, the libraries optimised), so the interface's times are an upper bound of the app's.

use super::stage_look_a4::{pills, rows};
use super::stage_look_edge::{EdgeRun, TipGlass, TipTile};
use super::*;
use falcon_gpu::glass::{self, GlassShape, ShapeEase};
use falcon_ui::{GlassSlot, RollFloat};
use glass_registry::GlassId;

/// The four surfaces, in paint order, with their corners (app px): the heading and the line 8, the note 6, the bar 12.
const FOUR: [(GlassId, f32); 4] = [(GlassId::LibraryHeading, 8.0), (GlassId::LibraryLine, 8.0), (GlassId::LibraryNote, 6.0), (GlassId::LibraryBar, 12.0)];

/// A generated roll picture `w` x `h` real pixels at `scale`, moved up by `off` real pixels: cells of 154 x 102 app px
/// (the Medium tiles) 4 app px apart, each with fine detail, clear between the cells; their tones mixed (`tone` None),
/// or a bright stretch (near-white, yellow and light blue cells: `Some(true)`) or a dark one (`Some(false)`).
pub fn roll_picture(gpu: &Gpu, w: u32, h: u32, off: u32, scale: f32, tone: Option<bool>) -> wgpu::Texture {
    let px = roll_pixels(w, h, off, scale, tone);
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass-roll"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        // Slint takes a texture it can draw from and into (as the roll's own pass makes it).
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    gpu.queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    tex
}

/// [`roll_picture`]'s pixels (`w` x `h`, RGBA).
fn roll_pixels(w: u32, h: u32, off: u32, scale: f32, tone: Option<bool>) -> Vec<u8> {
    let (cw, ch, gap) = ((154.0 * scale).round() as u32, (102.0 * scale).round() as u32, (4.0 * scale).round() as u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let ry = y + off;
        let (row, in_y) = (ry / (ch + gap), ry % (ch + gap));
        if in_y >= ch {
            continue;
        }
        for x in 0..w {
            if x < gap {
                continue;
            }
            let (col, in_x) = ((x - gap) / (cw + gap), (x - gap) % (cw + gap));
            if in_x >= cw {
                continue;
            }
            let k = match tone {
                None => (row * 7 + col * 3) % 5,
                Some(true) => [0, 1, 3][((row * 7 + col * 3) % 3) as usize],
                Some(false) => [2, 4][((row + col) % 2) as usize],
            };
            let base: [f32; 3] = match k {
                0 => [244.0, 242.0, 236.0],
                1 => [236.0, 196.0, 64.0],
                2 => [40.0, 46.0, 58.0],
                3 => [120.0, 170.0, 220.0],
                _ => [18.0, 20.0, 22.0],
            };
            let n = ((in_x * 131 + in_y * 71 + (in_x / 9) * (in_y / 7) * 17) % 41) as f32 / 40.0 - 0.5;
            let i = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                px[i + c] = (base[c] + 24.0 * n).clamp(0.0, 255.0) as u8;
            }
            px[i + 3] = 255;
        }
    }
    px
}

/// The Library shown in Timeline (Days), the floating heading at the place Rust gives it, the reading line and the note
/// as asked; frames until the note's wait and fade have passed.
pub fn library(r: &Rig, line_and_note: bool) {
    let ui = &r.ui;
    ui.set_library_view(true);
    ui.set_roll_timeline(true);
    ui.set_roll_timeline_level(1);
    ui.set_roll_levels_ready(4);
    let s = ui.window().scale_factor();
    ui.set_roll_float(RollFloat { name: "Saturday 24 October".into(), detail: "412 photos".into(), x: (16.0 * s).round() as i32, y: ((ui.get_under_top() + 8.0) * s).round() as i32, w: ((ui.get_roll_view_w() - 32.0) * s).round() as i32 });
    ui.set_roll_float_on(true);
    ui.set_roll_date_progress_text("Reading dates: 18400 of about 240000 · a few minutes".into());
    ui.set_roll_date_progress_on(line_and_note);
    ui.set_roll_putting_dates_in_order(line_and_note);
}

/// Plans the four surfaces' glass as the app's planner does (each where its host reports it, its own tile of the
/// canvas, its slot written) with this frame's ease request, or none (`glass` false: their slots off, today's look).
pub fn plan(r: &Rig, tip: &mut TipGlass, scale: f32, glass: bool, ease: Option<(f32, f32, bool)>) {
    plan_with(r, tip, scale, glass, ease, pills(scale));
}

/// [`plan`] with the surfaces' material `base` (GLASSEFF: the pills' at a glass quality's step).
pub(super) fn plan_with(r: &Rig, tip: &mut TipGlass, scale: f32, glass: bool, ease: Option<(f32, f32, bool)>, base: falcon_gpu::glass::GlassParams) {
    let ui = &r.ui;
    let s = scale;
    tip.tiles.clear();
    let (mut x, mut y, mut row_h) = (0u32, 0u32, 0u32);
    for (id, radius) in FOUR {
        let g = glass_registry::report(ui, id).rect;
        if !glass || g.w <= 0.0 || g.h <= 0.0 {
            glass_registry::set_slot(ui, id, GlassSlot::default());
            continue;
        }
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let size = glass::place(&shape, s, [0.0, 0.0], [0, 0], rows(s)).canvas;
        if x + size[2] > 2048 {
            (x, y, row_h) = (0, y + row_h, 0);
        }
        let lay = glass::place(&shape, s, [0.0, 0.0], [x, y], rows(s));
        x += size[2];
        row_h = row_h.max(size[3]);
        let mut params = base;
        if let Some((k_dark, k_clear, snap)) = ease {
            params.ease[0] = Some(ShapeEase { slot: id as u16, k_dark, k_clear, snap });
        }
        let tile = TipTile { shape, canvas: lay.canvas, org: lay.canvas_org, params };
        glass_registry::set_slot(ui, id, GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: tile.canvas[0] as i32,
            clip_y: tile.canvas[1] as i32,
            clip_w: tile.canvas[2] as i32,
            clip_h: tile.canvas[3] as i32,
            x: tile.org[0] as f32 / s,
            y: tile.org[1] as f32 / s,
            w: tile.canvas[2] as f32 / s,
            h: tile.canvas[3] as f32 / s,
            gen: 0,
        });
        tip.tiles.push(tile);
    }
}

/// A timestamp on the queue: an empty compute pass that writes index `at` of `set` at its start.
fn stamp(gpu: &Gpu, set: &wgpu::QuerySet, at: u32) {
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    {
        let _p = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("lglass-stamp"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites { query_set: set, beginning_of_pass_write_index: Some(at), end_of_pass_write_index: None }),
        });
    }
    gpu.queue.submit([enc.finish()]);
}

fn span_ms(gpu: &Gpu, set: &wgpu::QuerySet) -> f64 {
    let res = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.resolve_query_set(set, 0..2, &res, 0);
    enc.copy_buffer_to_buffer(&res, 0, &read, 0, 16);
    gpu.queue.submit([enc.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let t: Vec<u64> = read.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    t[1].wrapping_sub(t[0]) as f64 * f64::from(gpu.queue.get_timestamp_period()) / 1e6
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * p).round() as usize]
}

pub fn cost(gpu: &Gpu) {
    let scale = 1.5f32;
    let phys = (2700u32, 1800u32);
    if !gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        println!("LGLASS-COST: this adapter has no GPU timestamps: skipped");
        return;
    }
    let r = rig(gpu, scale, phys);
    r.ui.set_glass_on(true);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    let mut tip = TipGlass::new(&gpu.device, r.target.format(), &pills(scale), false);
    glass_registry::set_canvas(&r.ui, Image::try_from(tip.renderer.canvas_texture().clone()).expect("the canvas as an image"));
    println!("LGLASS-COST: the pills' params adaptive: {}", pills(scale).adaptive());
    tip.tiles.clear();
    *edge.tip.borrow_mut() = Some(tip);
    edge.attach(&r.ui);
    edge.register();
    let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("lglass-frame"), ty: wgpu::QueryType::Timestamp, count: 2 });
    library(&r, false);
    let _ = r.draw_with(gpu, &State { name: "library", film: false, ..BASE }, Some((&edge, true)));
    let pic = |ui: &MainWindow| -> (u32, u32) {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(ui, "RollStage::rollimage").next().expect("the roll's picture");
        let z = e.size();
        ((z.width * scale).round() as u32, (z.height * scale).round() as u32)
    };
    let (pw, ph) = pic(&r.ui);
    let pictures: Vec<Image> = (0..8).map(|k| Image::try_from(roll_picture(gpu, pw, ph, 16 * k, scale, None)).expect("the roll's picture")).collect();
    println!("LGLASS-COST: the roll's picture {pw} x {ph} real px, moving 16 px a frame");
    for line_and_note in [false, true] {
        library(&r, line_and_note);
        for (way, shade, glass) in [("today", false, false), ("the shade only", true, false), ("glass", true, true)] {
            let (mut ui_ms, mut gpu_ms, mut markers, mut flushes) = (Vec::new(), Vec::new(), 0usize, 0usize);
            for n in 0..52u32 {
                CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
                slint::platform::update_timers_and_animations();
                r.ui.set_roll_picture(pictures[(n % 8) as usize].clone());
                edge.before(&r.ui, true);
                if !shade {
                    r.ui.set_edge_c2(GlassSlot { on: false, ..r.ui.get_edge_c2() });
                }
                // The ease's steps for 16 ms (the app's defaults: darkening 1/15 s, clearing 0.2 s), its first frame at once.
                let k = |tau: f32| 1.0 - (-0.016f32 / tau).exp();
                let ease = Some((k(1.0 / 15.0), k(0.2), n == 0));
                if let Some(t) = edge.tip.borrow_mut().as_mut() {
                    plan(&r, t, scale, glass, ease);
                }
                stamp(gpu, &set, 0);
                let t0 = std::time::Instant::now();
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                let cpu = t0.elapsed().as_secs_f64() * 1e3;
                stamp(gpu, &set, 1);
                edge.after();
                let g = span_ms(gpu, &set);
                let _ = edge.edge.borrow_mut().collect(true);
                if n >= 12 {
                    ui_ms.push(cpu);
                    gpu_ms.push(g);
                    let stats = edge.stats.borrow();
                    markers += stats.iter().filter(|m| m.encoded).count();
                    flushes += stats.iter().filter(|m| m.encoded && m.flushed).count();
                }
            }
            let n = ui_ms.len();
            println!(
                "LGLASS-COST 1800x1200@1.5, the Library over a moving roll, {}, {way}: {n} frames; markers drawn {:.1} a frame ({:.1} flushed); the interface's time ms p50/p95 {:.3}/{:.3}; the graphics card's span ms p50/p95 {:.3}/{:.3}",
                if line_and_note { "the heading, the bar, the reading line and the note" } else { "the heading and the bar" },
                markers as f64 / n as f64,
                flushes as f64 / n as f64,
                pct(&mut ui_ms.clone(), 0.5),
                pct(&mut ui_ms, 0.95),
                pct(&mut gpu_ms.clone(), 0.5),
                pct(&mut gpu_ms, 0.95),
            );
        }
    }
    r.ui.hide().ok();
}

/// The four surfaces' slots for this frame: those of `on` planned at exactly the rectangle each host reports, on a
/// canvas that holds nothing (the probe's), so each shows no glass of its own and has no fill, no shadow and no line;
/// the others off (their solid look).
pub(super) fn probe_slots(r: &Rig, on: &[GlassId]) {
    for (id, _) in FOUR {
        let g = glass_registry::report(&r.ui, id).rect;
        let slot = if on.contains(&id) && g.w > 0.0 && g.h > 0.0 {
            GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: g.w.ceil() as i32, clip_h: g.h.ceil() as i32, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
        } else {
            GlassSlot::default()
        };
        glass_registry::set_slot(&r.ui, id, slot);
    }
}

/// One settled frame at 100 % with the soft edge `edge_on`, the slots of `on` planned (`probe_slots`): its pixels, and
/// the probe's copy of the frame as it stood at the LAST of those surfaces' glass markers (what that glass reads).
fn sheet_frame(gpu: &Gpu, r: &Rig, edge: &EdgeRun, edge_on: bool, on: &[GlassId]) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut copy = None;
    let mut px = Vec::new();
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, edge_on);
        library(r, true);
        slint::platform::update_timers_and_animations();
        probe_slots(r, on);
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

/// THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_LGLASS_SHEET=<folder>`), at 100 % in a 1200 x 800 window, the Library in
/// Timeline (Days) with the floating heading, the bar, the reading line and the note, over a generated roll with a
/// bright stretch and over one with a dark stretch. For the Python real glass, which draws the glass under the lane's
/// contents (the lanes' own glass is never in a picture for the owner): for each roll, the frame as the heading's glass
/// reads it (`<roll>-backdrop`: the roll, the shade below the bar; the first glass marker, so before every surface and
/// before the title bar's band) and the whole frame with the four surfaces on glass that shows nothing (`<roll>-frame`:
/// the title bar and its band, the contents with no fill, no line, no shadow); with the soft edge off, the same contents
/// over an all-black and an all-white roll (`black-matte`, `white-matte`), from which each content pixel's colour and
/// coverage follow exactly; and `places.txt`: each surface's rectangle (app px = real px) and corner.
pub fn sheet(gpu: &Gpu, out: &std::path::Path) {
    std::fs::create_dir_all(out).expect("the sheet's folder");
    let (scale, phys) = (1.0f32, (1200u32, 800u32));
    let r = rig(gpu, scale, phys);
    r.ui.set_glass_on(true);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    let probe = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lglass-probe"),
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
    library(&r, true);
    let _ = r.draw_with(gpu, &State { name: "library", film: false, ..BASE }, Some((&edge, true)));
    let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the roll's picture");
    let (pw, ph) = (e.size().width.round() as u32, e.size().height.round() as u32);
    let save = |name: &str, px: &[u8]| std::fs::write(out.join(format!("{name}.rgba")), px).expect("a sheet frame");
    let flat = |v: u8| -> Image {
        let tex = roll_picture(gpu, pw, ph, 0, scale, None);
        let px: Vec<u8> = (0..pw * ph).flat_map(|_| [v, v, v, 255]).collect();
        gpu.queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw * 4), rows_per_image: None }, wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 });
        Image::try_from(tex).expect("a flat roll")
    };
    // A bright stretch of the roll and a dark one under the four surfaces.
    for (name, bright) in [("bright", true), ("dark", false)] {
        r.ui.set_roll_picture(Image::try_from(roll_picture(gpu, pw, ph, 0, scale, Some(bright))).expect("the roll's picture"));
        let (_, backdrop) = sheet_frame(gpu, &r, &edge, true, &[GlassId::LibraryHeading]);
        save(&format!("{name}-backdrop"), &backdrop.expect("the heading's marker was reached"));
        let all: Vec<GlassId> = FOUR.iter().map(|(id, _)| *id).collect();
        let (frame, _) = sheet_frame(gpu, &r, &edge, true, &all);
        save(&format!("{name}-frame"), &frame);
    }
    let all: Vec<GlassId> = FOUR.iter().map(|(id, _)| *id).collect();
    for (name, v) in [("black", 0u8), ("white", 255u8)] {
        r.ui.set_roll_picture(flat(v));
        let (frame, _) = sheet_frame(gpu, &r, &edge, false, &all);
        save(&format!("{name}-matte"), &frame);
    }
    let _ = sheet_frame(gpu, &r, &edge, true, &all);
    let mut places = format!("window {} {} content_top {}\n", phys.0, phys.1, r.ui.get_content_top());
    for (id, radius) in FOUR {
        let g = glass_registry::report(&r.ui, id).rect;
        places += &format!("{id:?} {} {} {} {} {radius}\n", g.x, g.y, g.w, g.h);
    }
    std::fs::write(out.join("places.txt"), places).expect("the places");
    println!("LGLASS-SHEET: frames written to {}", out.display());
    r.ui.hide().ok();
}

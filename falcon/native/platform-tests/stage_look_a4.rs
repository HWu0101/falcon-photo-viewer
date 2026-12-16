//! A4 (16 November 2026): the small badges on a picture (GL25) and the tooltip in glass (LB8 A), drawn offscreen in the
//! real main window by the patched renderer and measured (`FALCON_LOOK_A4=1`). Brief:
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-A4-badges-tooltips.md`. Nothing is written but the report.

use super::*;
use super::glass_registry::{self, GlassId};

/// A picture of one flat colour.
pub fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for p in buf.make_mut_slice() {
        *p = Rgba8Pixel { r: rgb[0], g: rgb[1], b: rgb[2], a: 255 };
    }
    Image::from_rgba8(buf)
}

/// The grounds the badges are measured over: white, black and a mid grey, in turn along the filmstrip.
const GROUNDS: [([u8; 3], &str); 3] = [([255, 255, 255], "white"), ([0, 0, 0], "black"), ([128, 128, 128], "mid")];

fn film_of() -> slint::ModelRc<FilmItem> {
    let v: Vec<FilmItem> = (0..17)
        .map(|i| FilmItem {
            thumb: solid(120, 80, GROUNDS[i % 3].0),
            number: (1000 + i).to_string().into(),
            badge: "JPG".into(),
            current: false,
            valid: true,
            idx: i as i32,
            rating: 3,
            ..Default::default()
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

/// WCAG relative luminance of an 8-bit sRGB grey.
fn lum(v: f64) -> f64 {
    let c = v / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn contrast(a: f64, b: f64) -> f64 {
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// THE SMALL BADGES ON A PICTURE (GL25), MEASURED. The filmstrip's thumbnails are flat white, black and mid grey in
/// turn, each with its file type ("JPG"), its frame number and a rating; at 100, 125, 150, 175 and 200 %:
/// - the fill: inside each badge, beside its text, every pixel is black at 32 % (`Theme.photo-badge`, alpha 82) over
///   the thumbnail, within 1 of 255;
/// - the shape: where the fill changes the picture (drawn once with the fill made transparent), the badge's device
///   rectangle: 16 high for the file type and the frame number, 18 x 18 for the rating, 4 px in from the tile's
///   edges (reported with whether each edge falls on a whole device pixel);
/// - the text: its brightest pixel on each ground, and its contrast with the fill (WCAG), against the old fill's.
pub fn badges(gpu: &Gpu) -> Vec<String> {
    let mut failures = vec![];
    let a = 82.0 / 255.0; // `#00000052`
    let old = (0x0a as f64, 0xcc as f64 / 255.0); // `badge-bg`, the fill before
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let r = rig(gpu, scale, phys);
        r.ui.set_film(film_of());
        r.ui.set_cur_idx(99);
        let s = State { name: "badges", ..BASE };
        let th = r.ui.global::<Theme>();
        let fill = th.get_photo_badge();
        th.set_photo_badge(slint::Color::from_argb_u8(0, 0, 0, 0));
        let ground = r.draw(gpu, &s);
        th.set_photo_badge(fill);
        let on = r.draw(gpu, &s);
        let (w, h) = phys;
        let sc = f64::from(scale);
        let off_x = f64::from(r.ui.get_film_offset_px());
        let ty = f64::from(h) / sc - 102.0 + 11.0;
        let px = |x: u32, y: u32| ((y * w + x) * 4) as usize;
        let mut worst = [0.0f64; 3];
        let mut text_seen = [(0.0f64, 0usize); 3];
        for k in 0..17usize {
            let tx = off_x + k as f64 * 128.0;
            if tx < 0.0 || (tx + 120.0) * sc > f64::from(w) {
                continue;
            }
            let (g, gname) = GROUNDS[k % 3];
            let want = f64::from(g[0]) * (1.0 - a);
            // Beside each badge's text: (name, logical x0, x1, y0, y1).
            for (name, lx0, lx1, ly0, ly1) in [
                ("file type", tx + 5.5, tx + 7.5, ty + 8.0, ty + 16.0),
                ("frame number", tx + 112.5, tx + 114.5, ty + 64.0, ty + 72.0),
                ("rating", tx + 99.5, tx + 101.5, ty + 9.0, ty + 17.0),
            ] {
                let (x0, x1) = ((lx0 * sc).ceil() as u32, (lx1 * sc).floor() as u32);
                let (y0, y1) = ((ly0 * sc).ceil() as u32, (ly1 * sc).floor() as u32);
                let mut mx = 0.0f64;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = px(x, y);
                        for c in 0..3 {
                            if ground[i + c] != g[c] {
                                failures.push(format!("A4 {scale} slot {k} {name}: the ground there is not the thumbnail"));
                            }
                            mx = mx.max((f64::from(on[i + c]) - want).abs());
                        }
                    }
                }
                let gi = GROUNDS.iter().position(|q| q.1 == gname).unwrap_or(0);
                worst[gi] = worst[gi].max(mx);
                if mx > 1.0 {
                    failures.push(format!("A4 {scale} slot {k} {name} over {gname}: the fill is {mx:.2} of 255 from black 32 %"));
                }
            }
            // The text's brightest pixel in the file type badge.
            let gi = k % 3;
            let (x0, x1) = (((tx + 9.0) * sc).ceil() as u32, ((tx + 22.0) * sc).floor() as u32);
            let (y0, y1) = (((ty + 6.0) * sc).ceil() as u32, ((ty + 18.0) * sc).floor() as u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let v = f64::from(on[px(x, y)]);
                    if v > text_seen[gi].0 {
                        text_seen[gi].0 = v;
                    }
                    text_seen[gi].1 += 1;
                }
            }
            // The shapes, where the fill changes the picture (not on black: black 32 % over black is black).
            if gi != 1 && (k == 0 || k == 2 || k == 3) {
                let quad = |qx0: f64, qx1: f64, qy0: f64, qy1: f64| -> Option<(u32, u32, u32, u32)> {
                    let mut bb: Option<(u32, u32, u32, u32)> = None;
                    for y in ((ty + qy0) * sc) as u32..((ty + qy1) * sc) as u32 {
                        for x in ((tx + qx0) * sc) as u32..((tx + qx1) * sc) as u32 {
                            let i = px(x, y);
                            if on[i..i + 3] != ground[i..i + 3] {
                                bb = Some(bb.map_or((x, y, x + 1, y + 1), |q| (q.0.min(x), q.1.min(y), q.2.max(x + 1), q.3.max(y + 1))));
                            }
                        }
                    }
                    bb
                };
                let frac = |v: f64| if (v - v.round()).abs() < 1e-3 { "whole".to_string() } else { format!("{:.2}", v - v.floor()) };
                for (name, q, lx, ly, lw, lh) in [
                    ("file type", quad(0.0, 60.0, 0.0, 40.0), tx + 4.0, ty + 4.0, None, 16.0),
                    ("rating", quad(60.0, 120.0, 0.0, 40.0), tx + 98.0, ty + 4.0, Some(18.0), 18.0),
                    ("frame number", quad(60.0, 120.0, 40.0, 80.0), f64::NAN, ty + 60.0, None, 16.0),
                ] {
                    let Some(b) = q else {
                        failures.push(format!("A4 {scale} slot {k} {name}: the fill changes nothing"));
                        continue;
                    };
                    let (bw, bh) = (b.2 - b.0, b.3 - b.1);
                    // The box at most one device pixel over its logical size each way (an edge between pixels).
                    let need_h = lh * sc;
                    if f64::from(bh) < need_h - 0.01 || f64::from(bh) > need_h.ceil() + 1.0 {
                        failures.push(format!("A4 {scale} slot {k} {name}: {bh} device px high, the badge is {lh}"));
                    }
                    if let Some(lw) = lw {
                        if f64::from(bw) < lw * sc - 0.01 || f64::from(bw) > (lw * sc).ceil() + 1.0 {
                            failures.push(format!("A4 {scale} slot {k} {name}: {bw} device px wide, the badge is {lw}"));
                        }
                    }
                    let left = if lx.is_nan() { "right-anchored".to_string() } else { frac(lx * sc) };
                    println!(
                        "A4-BADGE {}x{}@{scale} slot {k} {name} over {gname}: device box {bw} x {bh} at ({}, {}); left edge {left}, top edge {}, right edge {}",
                        w, h, b.0, b.1, frac(ly * sc), if lx.is_nan() { frac((tx + 116.0) * sc) } else { "follows the text".into() }
                    );
                }
            }
        }
        for (gi, (g, gname)) in GROUNDS.iter().enumerate() {
            let fill_v = f64::from(g[0]) * (1.0 - a);
            let old_v = f64::from(g[0]) * (1.0 - old.1) + old.0 * old.1;
            println!(
                "A4-BADGE {}x{}@{scale} over {gname}: fill within {:.2} of black 32 % ({:.1} of 255 there, was {:.1}); the text's brightest pixel {:.0}; contrast #f7f7f7 to the fill {:.2} (was {:.2}), its brightest pixel {:.2}",
                w,
                h,
                worst[gi],
                fill_v,
                old_v,
                text_seen[gi].0,
                contrast(247.0, fill_v),
                contrast(247.0, old_v),
                contrast(text_seen[gi].0, fill_v)
            );
            let _ = g;
        }
        r.ui.hide().ok();
    }
    failures
}

// ── Item 3: the tooltip in glass (LB8 A) ─────────────────────────────────────────────────────────────────────────

use crate::stage_look_edge::{EdgeRun, TipGlass, TipTile};
use falcon_gpu::glass::{self, CurveShape, Frost, FrostCurve, GlassParams, GlassShape, HoverLook, Softness, Strength, Tint};

/// The pills' material at the trial's starting rows, with their thin rim: a copy, written here again, of what
/// `glass_trial::materials_for(&TrialValues::default(), scale, GLASS_TINT)` gives for the pills (the app's `params_for`
/// with Rim width 11 px, Bend Strong, Frost Half, Softness Soft, Frost at the edge 10 %, Frost curve "Wide, early", Lit
/// edge Half, Sheen Off, Dimming Adaptive, Tint at the edge 30 %, Colour fringe Off, Shadow 18 %, Load x1, Under the
/// pointer Snap; Pill glass Thin 6). The app's own rig pins that the tooltip is planned with exactly the pills' material
/// and rim (`badges_tooltips_tests`); this copy only lets the harness draw it.
pub(super) fn pills(scale: f32) -> GlassParams {
    let mut p = GlassParams {
        scale,
        depth: glass::RIM_DEPTHS[1],
        strength: Strength::Strong,
        frost: Frost::Half,
        softness: Softness::Soft,
        twoway_sigma: glass::TWOWAY_SIGMAS[1],
        curve: FrostCurve { floor: glass::CURVE_FLOORS[4], width: 2.0, shape: CurveShape::Early },
        tint: Tint::Glass,
        prism: false,
        shadow: true,
        light: glass::LIGHTS[1],
        sheen: false,
        repeat: 1,
        tint_rgb: glass::GLASS_TINT,
        tint_floor: glass::TINT_FLOORS[2],
        shadow_a: glass::SHADOW_STRENGTHS[3],
        scrim_skip: 0,
        hover_look: HoverLook::Snap { tint: glass::SNAP_TINT },
        hover: [0.0; glass::MAX_SHAPES],
        lights: [glass::GlassLight::default(); glass::MAX_SHAPES],
        backings: [glass::GlassBacking::default(); glass::MAX_SHAPES],
        rims: [glass::ShapeRim::default(); glass::MAX_SHAPES],
        ceiling: glass::E_BRIGHT_3,
        transmission: glass::PANEL_TRANSMISSION,
        contrast: glass::PANEL_RATIO as f32,
        ..GlassParams::default()
    };
    p.rims[0] = glass::ShapeRim { depth: 6.0, refraction: glass::THIN_REFRACTION };
    p
}

/// The menus' frost rows (the widest frost the real backdrop's tiles keep a margin for: `Materials::rows`).
pub(super) fn rows(scale: f32) -> usize {
    glass::twoway_radius(glass::MENU_FROST_SIGMA * scale)
}

/// The window, the soft edge by the app's wiring (`EdgeRun`), and the tooltip's glass on the same hook.
struct Run {
    edge: EdgeRun,
    scale: f32,
}

/// Where the tooltip is drawn as its host on the glass registry reports it (no size while it does not show), read where
/// `BeforeRendering` reads it: after the frame's change handlers (`update_timers_and_animations`).
fn tip_report(ui: &MainWindow) -> falcon_ui::GlassRect {
    glass_registry::report(ui, GlassId::Tip).rect
}

impl Run {
    fn new(gpu: &Gpu, r: &Rig, scale: f32) -> Run {
        let ts = gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, ts);
        let tip = TipGlass::new(&gpu.device, r.target.format(), &pills(scale), ts);
        glass_registry::set_canvas(&r.ui, Image::try_from(tip.renderer.canvas_texture().clone()).expect("the canvas as an image"));
        *edge.tip.borrow_mut() = Some(tip);
        edge.attach(&r.ui);
        edge.register();
        Run { edge, scale }
    }

    /// One frame (the clock moved by `dt`): the edge as `glass_trial::Glass::frame_edge` does it, the tooltip's tile as
    /// `d_scene` pushes it and `plan_in` places it (when `tip_glass`), its slot set as `set_d_slots` sets it; rendered.
    /// The pixels, the tooltip's marker (if drawn), the tooltip's GPU ms, and its tile.
    fn frame(&self, gpu: &Gpu, r: &Rig, dt: Duration, edge_on: bool, tip_glass: bool) -> (Vec<u8>, Option<backdrop_stat::Stat>, Option<f64>, Option<TipTile>) {
        let ui = &r.ui;
        CLOCK.with(|c| c.set(c.get() + dt));
        slint::platform::update_timers_and_animations();
        self.edge.before(ui, edge_on);
        let s = self.scale;
        let tile = (tip_glass && tip_report(ui).w > 0.0).then(|| {
            let g = tip_report(ui);
            let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: ui.global::<Theme>().get_radius_sm() * s };
            let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], rows(s));
            TipTile { shape, canvas: lay.canvas, org: lay.canvas_org, params: pills(s) }
        });
        let slot = match tile {
            Some(t) => {
                let g = tip_report(ui);
                falcon_ui::GlassSlot {
                    on: true,
                    fx: g.x,
                    fy: g.y,
                    fw: g.w,
                    fh: g.h,
                    clip_x: t.canvas[0] as i32,
                    clip_y: t.canvas[1] as i32,
                    clip_w: t.canvas[2] as i32,
                    clip_h: t.canvas[3] as i32,
                    x: t.org[0] as f32 / s,
                    y: t.org[1] as f32 / s,
                    w: t.canvas[2] as f32 / s,
                    h: t.canvas[3] as f32 / s,
                    gen: 0,
                }
            }
            None => Default::default(),
        };
        glass_registry::set_slot(ui, GlassId::Tip, slot);
        if let Some(t) = self.edge.tip.borrow_mut().as_mut() {
            t.tile = tile;
        }
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        self.edge.after();
        let clip = tile.map(|t| t.canvas.map(|v| v as i32));
        let stat = self.edge.stats.borrow().iter().find(|m| Some(m.source_clip) == clip && m.encoded).map(|m| backdrop_stat::Stat { flushed: m.flushed, micros: m.micros, flush_micros: m.flush_micros });
        let gpu_ms = match (stat, self.edge.tip.borrow().as_ref().and_then(|t| t.stamps.clone())) {
            (Some(_), Some(set)) => {
                let res = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
                let read = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
                let mut enc = gpu.device.create_command_encoder(&Default::default());
                enc.resolve_query_set(&set, 0..2, &res, 0);
                enc.copy_buffer_to_buffer(&res, 0, &read, 0, 16);
                gpu.queue.submit([enc.finish()]);
                read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
                let t: Vec<u64> = read.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
                Some(t[1].wrapping_sub(t[0]) as f64 * f64::from(gpu.queue.get_timestamp_period()) / 1e6)
            }
            _ => None,
        };
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = self.edge.edge.borrow_mut().collect(true);
        (read_rgba(gpu, &r.target), stat, gpu_ms, tile)
    }
}

/// What one marker cost, from the renderer's report.
mod backdrop_stat {
    #[derive(Clone, Copy, Debug)]
    pub struct Stat {
        pub flushed: bool,
        pub micros: f32,
        pub flush_micros: f32,
    }
}

fn set_tip(ui: &MainWindow, text: &str, cx: f32, cy: f32) {
    let t = ui.global::<falcon_ui::Tip>();
    t.set_cx(cx);
    t.set_cy(cy);
    t.set_text(text.into());
}

fn mean_max(px: &[u8], w: u32, rect: (u32, u32, u32, u32), keep: &dyn Fn(u32, u32) -> bool) -> (f64, f64, usize) {
    let (mut sum, mut mx, mut n) = (0.0f64, 0.0f64, 0usize);
    for y in rect.1..rect.3 {
        for x in rect.0..rect.2 {
            if !keep(x, y) {
                continue;
            }
            let i = ((y * w + x) * 4) as usize;
            let v = (f64::from(px[i]) + f64::from(px[i + 1]) + f64::from(px[i + 2])) / 3.0;
            sum += v;
            mx = mx.max(v);
            n += 1;
        }
    }
    (if n > 0 { sum / n as f64 } else { 0.0 }, mx, n)
}

/// THE TOOLTIP IN GLASS (LB8 A), DRAWN BY THE APP'S OWN REAL BACKDROP AND MEASURED. At 100, 150 and 200 % (1200 x 800),
/// with the soft edge on and off, the tooltip over the photo (a positioned host mid-stage), over a bar (the title bar's
/// own tooltip line under the bar, and a positioned host over the filmstrip) and over a panel (Settings, on its glass),
/// over a white and a black photo:
/// - nothing outside the tooltip's tile (its glass and shadow) changes from the frame with no tooltip;
/// - the text's fully covered pixels are today's (`#f7f7f7`); the body is not today's dark fill but the glass, the
///   pills' material at the tooltip's own size and corner (the tile's shape: the tooltip's rectangle, radius 6);
/// - one marker for it, after everything beneath it, and one flush (the frame it reads holds the bands and the panel:
///   the glass over the title bar's band differs from the glass over the solid bar);
/// - in every frame of its fade in (16 ms steps from the end of the 600 ms pause) the glass is drawn: never a frame
///   of today's dark look first;
/// - with no tile (the tooltip left out of the plan: a failed backdrop) it is today's dark tooltip exactly.
///   Reported: the glass's level behind the text over white and over black, and the text's contrast with it.
pub fn tooltips(gpu: &Gpu) -> Vec<String> {
    let mut failures = vec![];
    for scale in [1.0f32, 1.5, 2.0] {
        let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let (w, h) = phys;
        for (photo, pname) in [([255u8, 255, 255], "white"), ([0u8, 0, 0], "black")] {
            let r = rig(gpu, scale, phys);
            r.ui.set_photo(solid(1500, 1000, photo));
            r.ui.set_glass_under(2); // Under the pointer: Snap, the trial's start (the big panels on their glass)
            // Zoomed: the photo passes under the title bar and the filmstrip, so the soft edge has a picture to show there.
            let s = State { name: "tip", zoom: 2.2, ..BASE };
            let _ = r.draw(gpu, &s); // the state laid out
            let run = Run::new(gpu, &r, scale);
            let mut bodies: std::collections::HashMap<(&str, bool, &str), f64> = std::collections::HashMap::new();
            let settle = |run: &Run, edge: bool, glass: bool| {
                let mut last = None;
                for _ in 0..3 {
                    last = Some(run.frame(gpu, &r, Duration::from_secs(60), edge, glass));
                }
                last.expect("a frame")
            };
            for edge in [false, true] {
                for (place, cx, cy, settings) in [
                    ("over the photo", 600.0f32, 400.0f32, false),
                    ("under the title bar", 600.0, 0.0, false),
                    ("over the filmstrip", 600.0, 800.0 - 64.0, false),
                    ("over a panel", -1.0, 300.0, true),
                ] {
                    let key = format!("{w}x{h}@{scale} {pname} edge {} {place}", if edge { "on" } else { "off" });
                    r.ui.set_settings_open(settings);
                    set_tip(&r.ui, "", 0.0, 0.0);
                    let (none, rep0, _, _) = settle(&run, edge, true);
                    if rep0.is_some() {
                        failures.push(format!("{key}: with no tooltip its glass was drawn"));
                    }
                    let cx = if cx < 0.0 {
                        let g = glass_registry::report(&r.ui, GlassId::Settings).rect;
                        g.x + g.w / 2.0
                    } else {
                        cx
                    };
                    set_tip(&r.ui, "Browse speed: how far ahead photos are prepared", cx, cy);
                    // The fade in, frame by frame: the glass from the first frame the tooltip shows.
                    let _ = run.frame(gpu, &r, Duration::from_millis(1), edge, true);
                    let mut t_ms = 0;
                    let mut shown_frames = 0;
                    while t_ms < 760 {
                        let (_, st, _, _) = run.frame(gpu, &r, Duration::from_millis(16), edge, true);
                        t_ms += 16;
                        if tip_report(&r.ui).w > 0.0 {
                            shown_frames += 1;
                            if st.is_none() {
                                failures.push(format!("{key}: at {t_ms} ms the tooltip shows without its glass"));
                            }
                        }
                    }
                    if shown_frames == 0 {
                        failures.push(format!("{key}: the tooltip never showed"));
                    }
                    let (on, rep1, gms, tile) = settle(&run, edge, true);
                    super::reference_frame(&format!("tooltip-{scale}-{pname}-{edge}-{place}"), &on);
                    let (dark, _, _, _) = settle(&run, edge, false);
                    let tg = tip_report(&r.ui);
                    let tr = [tg.x * scale, tg.y * scale, tg.w * scale, tg.h * scale];
                    let Some(tile) = tile else {
                        failures.push(format!("{key}: no tile for the tooltip"));
                        continue;
                    };
                    // The tile's shape is the tooltip's rectangle at radius 6.
                    let sh = tile.shape;
                    if (sh.x - tr[0]).abs() > 1e-3 || (sh.y - tr[1]).abs() > 1e-3 || (sh.w - tr[2]).abs() > 1e-3 || (sh.h - tr[3]).abs() > 1e-3 || (sh.radius - 6.0 * scale).abs() > 1e-4 {
                        failures.push(format!("{key}: the glass's shape {sh:?} is not the tooltip {tr:?} at radius 6"));
                    }
                    if !rep1.is_some_and(|m| m.flushed) {
                        failures.push(format!("{key}: the tooltip's marker {rep1:?} (want drawn, flushed)"));
                    }
                    // 1. Nothing outside the tile changes.
                    let (ox, oy) = (tile.org[0].max(0) as u32, tile.org[1].max(0) as u32);
                    let (ex, ey) = ((tile.org[0] + tile.canvas[2] as i32).min(w as i32) as u32, (tile.org[1] + tile.canvas[3] as i32).min(h as i32) as u32);
                    let inside = |x: u32, y: u32| x >= ox && x < ex && y >= oy && y < ey;
                    let mut outside = 0usize;
                    for p in 0..(w * h) as usize {
                        let (x, y) = (p as u32 % w, p as u32 / w);
                        if !inside(x, y) && on[p * 4..p * 4 + 3] != none[p * 4..p * 4 + 3] {
                            outside += 1;
                        }
                    }
                    if outside > 0 {
                        failures.push(format!("{key}: {outside} pixels outside the tooltip's tile changed"));
                    }
                    // 2. The text's fully covered pixels, and the body.
                    let body = ((tr[0] + 3.0 * scale).ceil() as u32, (tr[1] + 2.0 * scale).ceil() as u32, (tr[0] + tr[2] - 3.0 * scale).floor() as u32, (tr[1] + tr[3] - 2.0 * scale).floor() as u32);
                    let px = |f: &[u8], x: u32, y: u32| -> [u8; 3] {
                        let i = ((y * w + x) * 4) as usize;
                        [f[i], f[i + 1], f[i + 2]]
                    };
                    let (mut text_n, mut text_bad) = (0usize, 0usize);
                    for y in body.1..body.3 {
                        for x in body.0..body.2 {
                            if px(&dark, x, y) == [247, 247, 247] {
                                text_n += 1;
                                if px(&on, x, y) != [247, 247, 247] {
                                    text_bad += 1;
                                }
                            }
                        }
                    }
                    if text_n == 0 || text_bad > 0 {
                        failures.push(format!("{key}: of {text_n} fully covered text pixels {text_bad} differ from today's"));
                    }
                    // The body beside the text (where today's tooltip shows its plain fill over what lies beneath).
                    let fill = |g: u8| f64::from(g) * 0.2 + 10.0 * 0.8;
                    let plain = |x: u32, y: u32| {
                        let (d, n) = (px(&dark, x, y), px(&none, x, y));
                        (0..3).all(|c| (f64::from(d[c]) - fill(n[c])).abs() <= 1.5)
                    };
                    let (gm, gx, gn) = mean_max(&on, w, body, &plain);
                    let (dm, _, _) = mean_max(&dark, w, body, &plain);
                    if gn == 0 || (gm - dm).abs() < 0.5 && pname == "white" {
                        failures.push(format!("{key}: the body is today's dark fill ({gm:.1} against {dm:.1})"));
                    }
                    // The shadow: the darkest drop just below the tooltip.
                    let below = (body.0, (tr[1] + tr[3]).ceil() as u32 + 1, body.2, ((tr[1] + tr[3] + 6.0 * scale).floor() as u32).min(h));
                    let mut shade = 0.0f64;
                    for y in below.1..below.3 {
                        for x in below.0..below.2 {
                            let (a, b) = (px(&none, x, y), px(&on, x, y));
                            let fa = (f64::from(a[0]) + f64::from(a[1]) + f64::from(a[2])) / 3.0;
                            let fb = (f64::from(b[0]) + f64::from(b[1]) + f64::from(b[2])) / 3.0;
                            if fa > 8.0 {
                                shade = shade.max(1.0 - fb / fa);
                            }
                        }
                    }
                    let (flush_us, micros) = rep1.map_or((0.0, 0.0), |m| (m.flush_micros, m.micros));
                    println!(
                        "A4-TIP {key}: tooltip {:.1} x {:.1} at ({:.2}, {:.2}) device px, glass radius {:.1}; body beside the text {gm:.1} of 255 (brightest {gx:.0}; today's {dm:.1}) over {gn} px, text #f7f7f7 to the brightest {:.2} : 1; text {text_n} px as today; shadow below darkens by up to {:.0} %; one marker, flushed {}, {micros:.0} us main thread ({flush_us:.0} us flush){}; nothing outside the tile changed",
                        tr[2], tr[3], tr[0], tr[1], sh.radius, contrast(247.0, gx), shade * 100.0, rep1.is_some_and(|m| m.flushed),
                        gms.map_or(String::new(), |g| format!(", GPU {g:.3} ms"))
                    );
                    // 3. With no tile (a failed backdrop): today's dark tooltip, its body the 80 % near-black over what lies
                    // beneath wherever the text does not cover it.
                    let (mut plain_n, mut all_n) = (0usize, 0usize);
                    for y in body.1..body.3 {
                        for x in body.0..body.2 {
                            all_n += 1;
                            if plain(x, y) {
                                plain_n += 1;
                            }
                        }
                    }
                    if (plain_n as f64) < 0.6 * all_n as f64 {
                        failures.push(format!("{key}: without its tile the body is not today's fill ({plain_n} of {all_n})"));
                    }
                    bodies.insert((pname, edge, place), gm);
                    set_tip(&r.ui, "", 0.0, 0.0);
                    r.ui.set_settings_open(false);
                }
            }
            // The glass reads the frame as it stands beneath it: over the filmstrip it lies over the strip's soft edge (the
            // photo blurred and shaded) with the edge on, and over the strip's solid ground with it off, so the two differ.
            let (a, b) = (bodies.get(&(pname, true, "over the filmstrip")), bodies.get(&(pname, false, "over the filmstrip")));
            println!("A4-TIP {w}x{h}@{scale} {pname}: over the filmstrip the glass's body is {a:?} with the edge on, {b:?} with it off");
            // (Over black the band is near-black and the strip's ground #171717: the two are within a level, so only white is held.)
            if pname == "white" && a.zip(b).is_none_or(|(a, b)| (a - b).abs() < 2.0) {
                failures.push(format!("{w}x{h}@{scale} {pname}: the tooltip's glass over the filmstrip does not see the soft edge"));
            }
            drop(run);
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            r.ui.hide().ok();
        }
    }
    failures
}

/// THE COST, OFFSCREEN (`FALCON_LOOK_A4_COST=1`), at 3840 x 2160, 150 %, zoomed with the grid open and the filmstrip
/// shown (a full filmstrip and a full grid of badges), the soft edge on, by the app's own real backdrop: per frame the
/// markers drawn and the flushes, with no tooltip and with one; the tooltip's marker time and GPU time; and the
/// window's render time with the badges' new fill and with their old one.
pub fn cost(gpu: &Gpu) {
    let scale = 1.5f32;
    let phys = (3840u32, 2160u32);
    let r = rig(gpu, scale, phys);
    r.ui.set_glass_under(2);
    let s = State { name: "zoom-grid", zoom: 3.3, pan: (-55.5, 63.75), region: true, grid: true, ..BASE };
    let _ = r.draw(gpu, &s);
    let run = Run::new(gpu, &r, scale);
    let pct = |v: &mut Vec<f64>, p: f64| -> f64 {
        if v.is_empty() {
            return f64::NAN;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        v[((v.len() - 1) as f64 * p).round() as usize]
    };
    for (what, shown) in [("no tooltip", false), ("one tooltip", true), ("no tooltip again", false)] {
        set_tip(&r.ui, if shown { "Browse speed: how far ahead photos are prepared" } else { "" }, 1280.0, 0.0);
        for _ in 0..3 {
            let _ = run.frame(gpu, &r, Duration::from_secs(60), true, true);
        }
        let (mut tip_draws, mut tip_flushes, mut edge_flushes, mut markers) = (0usize, 0usize, 0usize, 0usize);
        let (mut tip_us, mut tip_flush_us, mut tip_gpu) = (Vec::new(), Vec::new(), Vec::new());
        let n = 60;
        for _ in 0..n {
            let (_, st, g, _) = run.frame(gpu, &r, Duration::from_millis(16), true, true);
            markers += run.edge.stats.borrow().iter().filter(|m| m.encoded).count();
            edge_flushes += run.edge.flushes.borrow().iter().filter(|f| f.0).count();
            if let Some(m) = st {
                tip_draws += 1;
                tip_us.push(f64::from(m.micros));
                tip_flush_us.push(f64::from(m.flush_micros));
                if m.flushed {
                    tip_flushes += 1;
                }
            }
            if let Some(g) = g {
                tip_gpu.push(g);
            }
        }
        println!(
            "A4-COST 3840x2160@1.5 zoom-grid, {what}, {n} frames: {markers} markers drawn; the tooltip's glass {tip_draws} times ({tip_flushes} flushed); the edge's band markers flushed {edge_flushes} times; tooltip marker main-thread us p50/p95 {:.0}/{:.0} (its flush {:.0}/{:.0}); tooltip GPU ms p50/p95 {:.3}/{:.3}",
            pct(&mut tip_us.clone(), 0.5),
            pct(&mut tip_us, 0.95),
            pct(&mut tip_flush_us.clone(), 0.5),
            pct(&mut tip_flush_us, 0.95),
            pct(&mut tip_gpu.clone(), 0.5),
            pct(&mut tip_gpu, 0.95)
        );
    }
    drop(run);
    // The run's hook stays registered after it is dropped: cleared, so the frames below are the plain renderer's.
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    // The badges' fill: the same draw work with either colour; the window's render time with each.
    let th = r.ui.global::<Theme>();
    let new = th.get_photo_badge();
    let old = slint::Color::from_argb_u8(0xcc, 0x0a, 0x0a, 0x0a);
    for round in 0..2 {
        for (what, c) in [("the new fill", new), ("the old fill", old)] {
            th.set_photo_badge(c);
            let _ = r.draw(gpu, &s);
            let mut t = Vec::new();
            for _ in 0..60 {
                CLOCK.with(|k| k.set(k.get() + Duration::from_millis(16)));
                slint::platform::update_timers_and_animations();
                r.ui.window().request_redraw();
                let t0 = std::time::Instant::now();
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                t.push(t0.elapsed().as_secs_f64() * 1e3);
            }
            println!("A4-COST 3840x2160@1.5 zoom-grid, badges with {what} (round {}): render + GPU wait ms p50/p95 {:.3}/{:.3}", round + 1, pct(&mut t.clone(), 0.5), pct(&mut t, 0.95));
        }
    }
    th.set_photo_badge(new);
    r.ui.hide().ok();
}

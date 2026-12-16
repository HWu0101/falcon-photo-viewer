//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-soft-edge-at-fit-and-panel-gap.md`),
//! measured on the drawn pixels of the REAL main window with the new glass's soft edge on by the app's own wiring
//! (`FALCON_LOOK_B4EDGE=<folder>`; generated pictures only). Every frame is written there as raw RGBA (`<key>.rgba`, with
//! `<key>.size`: the device width and height); with `FALCON_LOOK_B4EDGE_REF=<folder>` (the same lane drawn on the commit
//! before the change) the frames that must not change are compared with those byte for byte.
//!
//! PART 1, THE CORNER SURFACES' DISTANCE TO THE FILMSTRIP. The corner pill (`glpill`, left) and the info panel
//! (`exifpanel`, right) above the filmstrip, at 100, 125, 150, 175 and 200 %. Each shows its glass: its slot is planned for
//! its live rectangle over a stand-in tile drawn here (a flat face and, in the tile's margin, the glass's own drop shadow:
//! sigma 6 px, 4 px down, the Shadow row's 18 %), placed as the app's glass is, so the shadow is the very image the app
//! draws there. Measured in the pictures, through the straight parts of each shape: down the panel's middle column, from
//! its bottom edge to the first row of the thumbnail below (the first row where the frame differs from the same frame
//! without the strip's thumbnails), and along its middle row from its side edge to the window's edge (the edge found as
//! the first pixel where the frame differs from the frame with the panel closed by more than the shadow could). The two
//! runs are equal or differ by the one pixel the thumbnails' fractional row gives (125 / 150 / 175 %). THE SHADOW: zoomed
//! so the photo lies under the strip, the rows just below the old clip (the strip's top) in the panel's column are darker
//! with the panel than without it (its shadow is drawn there), while a column far from the panels is not.
//! FALSIFIERS (main_window.slint): `18px` back in a surface's `y`: the runs differ by 11 px; `float-room` taken out of
//! `stageclip`'s height: no shadow below the old clip.
//!
//! PART 2, THE BARS WITH NO PHOTO UNDER THEM: the whole-bar fall at the default size and zoomed in (bright, dark and grey
//! photos, A/B Compare; 100 and 150 %), `check_whole` down the title bar beside the photo, up the filmstrip between two
//! thumbnails and along the grid's side band between two rows of tiles, each from the window's edge to the bar's own edge.
//! Every frame drawn by both commits must be equal byte for byte (`BRIEF-B4-bars-row-removed.md`: the reference is this
//! lane drawn on the commit before, its `stage_look_b4edge_api.rs` in the reference form that sets the whole-bar fall).
//! FALSIFIER (soft_edge_wire.rs): end the whole-bar fall at the band's end instead of the bar's own edge, and the runs
//! do not reach the stage's level at the bar's edge.

use super::*;
use falcon_ui::{ExifRow, GlassSlot};

use super::stage_look_b4edge_api as api;

/// One pixel (r, g, b).
type Px = [i32; 3];

struct Frame {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Frame {
    fn at(&self, x: i32, y: i32) -> Px {
        let i = ((y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) * 4) as usize;
        [i32::from(self.px[i]), i32::from(self.px[i + 1]), i32::from(self.px[i + 2])]
    }
}

fn diff(a: Px, b: Px) -> i32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).max().unwrap_or(0)
}

fn save(folder: &Path, key: &str, f: &Frame, failures: &mut Vec<String>) {
    std::fs::write(folder.join(format!("{key}.rgba")), &f.px).expect("a frame");
    std::fs::write(folder.join(format!("{key}.size")), format!("{} {}", f.w, f.h)).expect("its size");
    if let Some(r) = std::env::var_os("FALCON_LOOK_B4EDGE_REF") {
        let p = std::path::PathBuf::from(r).join(format!("{key}.rgba"));
        if let Ok(old) = std::fs::read(&p) {
            let n = old.chunks(4).zip(f.px.chunks(4)).filter(|(a, b)| a != b).count();
            println!("B4EDGE-REF {key}: {n} pixels differ from the reference");
            if n > 0 {
                failures.push(format!("{key}: {n} pixels differ from the reference, which it must equal byte for byte"));
            }
        }
    }
}

/// Frames with the clock moved a minute between them, the edge on by the app's wiring, each frame's means read back as
/// the app's tick reads them (`EdgeGpu::collect`), until every animation is over and the bands' tones have settled
/// exactly on their targets (they ease by the real time between frames, `soft_edge_wire::ease`): three frames in a row
/// with nothing easing. So a frame does not depend on the state drawn before it. The last frame's pixels.
fn settle(gpu: &Gpu, r: &Rig, edge: &EdgeRun, on: bool) -> Frame {
    let mut calm = 0;
    for i in 0..2000 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        edge.before(&r.ui, on);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        edge.after();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = edge.edge.borrow_mut().collect(true);
        calm = if i >= 3 && !edge.edge.borrow().easing() { calm + 1 } else { 0 };
        if calm >= 3 {
            break;
        }
    }
    Frame { px: read_rgba(gpu, &r.target), w: r.target.width() as i32, h: r.target.height() as i32 }
}

/// A frame drawn by a FRESH soft edge (its bands' first means taken at once, as for a band that has just come back:
/// no easing), so a frame compared with the reference's has the same history in both runs. The bands' tone reads back what
/// it is drawn over (the side band's image and C2's overlay carry it), and a tone that has eased from another state's
/// lands within its own tolerance (`TONE_SETTLED`) at a point that depends on that state: one level in a few hundred
/// pixels, on the commit before the change too. Then the lane's own edge is the window's again.
fn fresh(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Frame {
    let e = EdgeRun::new(&gpu.device, &gpu.queue, false);
    e.step.set(Some((std::time::Instant::now(), 0)));
    api::bars(&e, &r.ui);
    let f = settle(gpu, r, &e, true);
    drop(e);
    edge.register();
    edge.attach(&r.ui);
    f
}

// ── Part 1 ──────────────────────────────────────────────────────────────────────────────────────────────────
/// The normal distribution's cumulative function (Abramowitz and Stegun 7.1.26 for erf; error under 2e-7).
fn phi(x: f64) -> f64 {
    let z = x / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z.abs());
    let y = 1.0 - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592) * t * (-z * z).exp();
    0.5 * (1.0 + if z >= 0.0 { y } else { -y })
}

/// The stand-in glass tiles for `shapes` (device px: width, height, corner radius), stacked down one canvas: a flat face
/// inside the shape and the glass's drop shadow round it (sigma 6 logical px, 4 down, 18 %), straight alpha. Returns
/// the canvas and each tile's top in it; every tile has the glass's margin (`falcon_gpu::glass::shadow_margin`).
fn stand_in(scale: f32, shapes: &[(u32, u32, f32)]) -> (Image, Vec<u32>, u32) {
    let m = falcon_gpu::glass::shadow_margin(scale);
    let (sigma, dy, a) = (6.0 * f64::from(scale), 4.0 * f64::from(scale), 0.18);
    let cw = shapes.iter().map(|s| s.0 + 2 * m).max().unwrap_or(1);
    let tops: Vec<u32> = shapes.iter().scan(0u32, |y, s| {
        let t = *y;
        *y += s.1 + 2 * m;
        Some(t)
    }).collect();
    let ch = shapes.iter().map(|s| s.1 + 2 * m).sum::<u32>().max(1);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(cw, ch);
    let px = buf.make_mut_slice();
    for (k, &(w, h, r)) in shapes.iter().enumerate() {
        let (w, h, r) = (f64::from(w), f64::from(h), f64::from(r));
        for ty in 0..h as u32 + 2 * m {
            for tx in 0..w as u32 + 2 * m {
                let (sx, sy) = (f64::from(tx) - f64::from(m) + 0.5, f64::from(ty) - f64::from(m) + 0.5);
                // The rounded rectangle's coverage (its signed distance, one pixel of anti-aliasing).
                let (qx, qy) = ((sx - w / 2.0).abs() - (w / 2.0 - r), (sy - h / 2.0).abs() - (h / 2.0 - r));
                let sd = (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - r;
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                let sh = a * (phi(sx / sigma) - phi((sx - w) / sigma)) * (phi((sy - dy) / sigma) - phi((sy - dy - h) / sigma));
                let fa = 0.92 * cov;
                let out_a = fa + (1.0 - fa) * sh;
                let rgb = if out_a > 0.0 { [44.0, 46.0, 52.0].map(|c: f64| c * fa / out_a) } else { [0.0; 3] };
                px[((tops[k] + ty) * cw + tx) as usize] =
                    Rgba8Pixel { r: rgb[0].round() as u8, g: rgb[1].round() as u8, b: rgb[2].round() as u8, a: (out_a * 255.0).round() as u8 };
            }
        }
    }
    (Image::from_rgba8(buf), tops, m)
}

/// A host's glass slot for its live rectangle `g` (stage logical px), its tile at `top` in the canvas: the image covers
/// the shape and the glass's margin round it, as the app's does.
fn slot(g: falcon_ui::GlassRect, s: f32, top: u32, m: u32) -> GlassSlot {
    let (w, h) = ((g.w * s).round() as i32, (g.h * s).round() as i32);
    let ml = m as f32 / s;
    GlassSlot {
        on: true,
        fx: g.x,
        fy: g.y,
        fw: g.w,
        fh: g.h,
        clip_x: 0,
        clip_y: top as i32,
        clip_w: w + 2 * m as i32,
        clip_h: h + 2 * m as i32,
        x: g.x - ml,
        y: g.y - ml,
        w: g.w + 2.0 * ml,
        h: g.h + 2.0 * ml,
        gen: 1,
    }
}

/// The window for part 1: the corner pill (Pills layout) and the info panel (its middle view, the panel at the right).
fn part1_window(gpu: &Gpu, scale: f32) -> Rig {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_glass_on(true);
    ui.set_glass_pills(true);
    ui.set_glass_under(0);
    ui.set_raw_mode(false);
    ui.set_cur_has_finished(true);
    ui.set_cur_finished_format("JPG".into());
    ui.set_cur_has_raw(true);
    let rows: Vec<ExifRow> = (0..6).map(|i| ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
    ui.set_exif_rows(Rc::new(slint::VecModel::from(rows)).into());
    r
}

/// Opens or closes the two surfaces and plans their glass (the stand-in tiles) for where they stand now.
fn panels(gpu: &Gpu, r: &Rig, edge: &EdgeRun, open: bool) {
    let ui = &r.ui;
    ui.set_raw_open(open);
    ui.set_raw_min(false);
    ui.set_info_open(open);
    ui.set_info_min(false);
    ui.set_info_view(1);
    let s = r.adapter.window.scale_factor();
    let _ = settle(gpu, r, edge, true);
    if open {
        let (lp, inf) = (stage_rect(ui, glass_registry::SceneHost::LeftPill.index()), stage_rect(ui, glass_registry::GlassId::Info.index()));
        let shapes = [((lp.w * s).round() as u32, (lp.h * s).round() as u32, lp.h * s / 2.0), ((inf.w * s).round() as u32, (inf.h * s).round() as u32, 12.0 * s)];
        let (canvas, tops, m) = stand_in(s, &shapes);
        ui.set_glass_canvas(canvas);
        // Each slot drawn for its panel's report to the glass registry (window px), as the photo-fed engine plans it.
        for (row, g, top, set) in [
            (glass_registry::SceneHost::LeftPill.index(), lp, tops[0], MainWindow::set_glass_lpill as fn(&MainWindow, GlassSlot)),
            (glass_registry::GlassId::Info.index(), inf, tops[1], MainWindow::set_glass_info),
        ] {
            let w = glass_registry::reports(ui, [row])[0].rect.clone();
            set(ui, GlassSlot { fx: w.x, fy: w.y, fw: w.w, fh: w.h, ..slot(g, s, top, m) });
        }
    } else {
        ui.set_glass_lpill(GlassSlot::default());
        ui.set_glass_info(GlassSlot::default());
    }
}

/// The measured frames draw a wide photo (2.2), so the plain stage lies under the surfaces' lower parts and beside them,
/// where their shadow is faint: over a bright photo their shadow (18 % black) would read as part of them.
fn set_state(ui: &MainWindow, zoom: f32, film: bool) {
    ui.set_img_aspect(if zoom > 1.0 { 1.5 } else { 2.2 });
    ui.set_zoom(zoom);
    ui.set_pan_x(0.0);
    ui.set_pan_y(if zoom > 1.0 { -60.0 } else { 0.0 });
    ui.set_region_active(false);
    ui.set_grid_open(false);
    ui.set_film_visible(film);
    ui.set_compare(false);
    ui.set_immersive(false);
}

pub fn part1(gpu: &Gpu, edge: &EdgeRun, folder: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    for s in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let pct = (s * 100.0).round() as u32;
        let r = part1_window(gpu, s);
        edge.attach(&r.ui);
        api::bars(edge, &r.ui);
        let ui = &r.ui;
        set_state(ui, 1.0, true);
        panels(gpu, &r, edge, true);
        let with = settle(gpu, &r, edge, true);
        save(folder, &format!("p1-fit-{pct}"), &with, &mut failures);
        let film = ui.get_film();
        ui.set_film(slint::ModelRc::new(slint::VecModel::<FilmItem>::default()));
        let bare = settle(gpu, &r, edge, true);
        ui.set_film(film);
        panels(gpu, &r, edge, false);
        let closed = settle(gpu, &r, edge, true);
        // The two surfaces: the pill at the left, the panel at the right (stage logical px; the stage starts at 44).
        panels(gpu, &r, edge, true);
        let _ = settle(gpu, &r, edge, true);
        for (name, g, left) in [("corner pill", stage_rect(ui, glass_registry::SceneHost::LeftPill.index()), true), ("info panel", stage_rect(ui, glass_registry::GlassId::Info.index()), false)] {
            let top = ui.get_content_top();
            let cx = ((g.x + g.w / 2.0) * s).floor() as i32;
            let geo_bottom = ((top + g.y + g.h) * s).round() as i32; // the first row below the shape
            // The first thumbnail row below, in a column through a thumbnail (a gap moves the column by 16 px).
            let thumb = |x: i32| (geo_bottom..with.h).find(|&y| diff(with.at(x, y), bare.at(x, y)) > 0);
            let (tx, ty) = match thumb(cx) {
                Some(y) => (cx, y),
                None => (cx + (16.0 * s) as i32, thumb(cx + (16.0 * s) as i32).unwrap_or(-1)),
            };
            // The shape's bottom edge: up the same column from the thumbnail, the first row that differs from the frame
            // with the surfaces closed by more than the shadow could (its face is 30 levels off the dark ground).
            let bottom = (0..ty).rev().find(|&y| diff(with.at(tx, y), closed.at(tx, y)) > 12).map_or(-1, |y| y + 1);
            // Along a straight part of its side: the pill's middle row (its round end's outermost point), the panel's
            // row 14 px above its bottom edge (below its 12 px corner, over the plain stage).
            let mid = if left { ((top + g.y + g.h / 2.0) * s).floor() as i32 } else { ((top + g.y + g.h - 14.0) * s).floor() as i32 };
            let side = if left {
                (0..with.w).find(|&x| diff(with.at(x, mid), closed.at(x, mid)) > 12).unwrap_or(-1)
            } else {
                (0..with.w).rev().find(|&x| diff(with.at(x, mid), closed.at(x, mid)) > 12).map_or(-1, |x| with.w - 1 - x)
            };
            let down = ty - bottom;
            // The thumbnail's picture starts inside the 2 px slot of its identity frame (transparent on every tile but the
            // current one), so the current tile's frame (at the box) lies that much higher (the answer to question 3).
            let frame_slot = (2.0 * s).round() as i32;
            println!("B4EDGE-GAP {pct} % {name}: side {side} real px, down to the thumbnails {down} real px (its bottom edge at row {bottom}, the thumbnail's first row {ty}; the geometry's {geo_bottom})");
            println!("B4EDGE-GAP {pct} % {name}: down to the current tile's frame (the box) {} real px", down - frame_slot);
            if bottom < 0 || ty < 0 || side < 0 || (side - down).abs() > 1 {
                failures.push(format!("{pct} % {name}: side {side} real px, down {down} real px"));
            }
        }
        // The shadow below the old clip: zoomed, the photo under the strip.
        set_state(ui, 3.0, true);
        panels(gpu, &r, edge, true);
        let zw = settle(gpu, &r, edge, true);
        save(folder, &format!("p1-zoom-{pct}"), &zw, &mut failures);
        panels(gpu, &r, edge, false);
        let zc = settle(gpu, &r, edge, true);
        let g = {
            panels(gpu, &r, edge, true);
            stage_rect(ui, glass_registry::GlassId::Info.index())
        };
        let strip_top = ((ui.get_content_top() + ui.get_stage_h()) * s).round() as i32;
        let col = ((g.x + g.w / 2.0) * s) as i32;
        let far = zw.w / 2;
        let rows = strip_top..strip_top + (3.0 * s).ceil() as i32;
        let under: i32 = rows.clone().map(|y| zc.at(col, y).iter().sum::<i32>() - zw.at(col, y).iter().sum::<i32>()).max().unwrap_or(0);
        let away: i32 = rows.map(|y| diff(zc.at(far, y), zw.at(far, y))).max().unwrap_or(0);
        println!("B4EDGE-SHADOW {pct} %: below the old clip in the info panel's column, darker by up to {under} (sum of channels); far from the panels, {away}");
        if under < 6 || away > 1 {
            failures.push(format!("{pct} %: the shadow below the old clip: {under} under the panel, {away} far from it"));
        }
        // The filmstrip off and legacy blur: equal to the reference.
        set_state(ui, 1.0, false);
        panels(gpu, &r, edge, true);
        let nf = fresh(gpu, &r, edge);
        save(folder, &format!("p1-nofilm-{pct}"), &nf, &mut failures);
        if s == 1.0 || s == 1.5 {
            set_state(ui, 1.0, true);
            ui.set_glass_pills(false);
            ui.set_raw_open(true);
            ui.set_info_open(true);
            let lg = {
                let mut px = Vec::new();
                for _ in 0..3 {
                    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
                    slint::platform::update_timers_and_animations();
                    ui.set_glass_on(false);
                    ui.set_stage_under_on(false);
                    r.adapter.renderer.render_to_texture(&r.target).expect("render");
                    px = read_rgba(gpu, &r.target);
                }
                Frame { px, w: r.target.width() as i32, h: r.target.height() as i32 }
            };
            save(folder, &format!("p1-legacy-{pct}"), &lg, &mut failures);
            ui.set_glass_on(true);
            ui.set_glass_pills(true);
        }
        let _ = (with, bare, closed);
    }
    failures
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the frames' folder");
    // The soft edge's clock on a fixed step (`EdgeRun::step`): the tones and C2's weight ease by it, so two builds' frames
    // do not depend on how fast this machine draws them.
    edge.step.set(Some((std::time::Instant::now(), 0)));
    let mut failures = part1(gpu, edge, folder);
    failures.extend(part2(gpu, edge, folder));
    failures
}

// ── Part 2 ──────────────────────────────────────────────────────────────────────────────────────────────────
/// A generated photo with detail everywhere: `c` with noise of +-`n` levels.
fn noisy(w: u32, h: u32, c: [i32; 3], n: i32, seed: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let r = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)) >> 9;
        let k = |j: u32| c[j as usize] + ((r >> (j * 6)) & 63) as i32 * 2 * n / 63 - n;
        let g = if c[0] == c[1] && c[1] == c[2] { k(0) } else { 0 };
        let v = |j: u32| (if g != 0 { g } else { k(j) }).clamp(0, 255) as u8;
        *p = Rgba8Pixel { r: v(0), g: v(1), b: v(2), a: 255 };
    }
    Image::from_rgba8(buf)
}

/// The photos: one dark (a deep blue), one bright and strongly coloured (orange), one grey; and the aspect each is drawn
/// at: the bright one square (fitted, it touches the title bar's and the filmstrip's bands: a photo partly under a bar),
/// the dark and the grey ones wide (fitted, no part of them under a bar).
const PHOTOS: [(&str, [i32; 3], f32); 3] = [("bright", [235, 120, 30], 1.0), ("dark", [18, 30, 62], 1.6), ("grey", [120, 120, 120], 1.6)];
fn part2_state(ui: &MainWindow, aspect: f32, zoom: f32, grid: bool) {
    ui.set_img_aspect(aspect);
    ui.set_zoom(zoom);
    ui.set_pan_x(0.0);
    ui.set_pan_y(0.0);
    ui.set_region_active(false);
    ui.set_grid_open(grid);
    ui.set_grid_vp_y(0.0);
    ui.set_film_visible(true);
    ui.set_compare(false);
    ui.set_immersive(false);
    ui.set_raw_open(false);
    ui.set_info_open(false);
}

/// The sum of a pixel's channels.
fn sum(p: Px) -> i32 {
    p.iter().sum()
}

/// A pixel's lightness, (max + min) / 2 (the HSL lightness the bands' tone is fixed at: its hue and saturation are the
/// photo's now, so "within two levels" of the solid frame is measured on this).
fn light(p: Px) -> f32 {
    (*p.iter().max().unwrap_or(&0) + *p.iter().min().unwrap_or(&0)) as f32 / 2.0
}

/// The whole-bar fall: a run of pixels from a bar's window edge inward (`pts`), the bar's own edge at index `bar` (the
/// first device row, or column, whose centre lies past the bar). The checks: the levels fall from the window's edge to the
/// stage's level without rising (lightness: the tone's hue is the photo's), reach it by the bar's own edge, and no two
/// neighbouring pixels differ by more than one level anywhere in the run. The largest step and every channel that rises
/// are printed with the run (`B4EDGE-WHOLE`); a step over one level is a failure only past the first `tone_rows`, where
/// the band's tone itself changes by more than a level a row (the title bar's band, steepest at the window's edge:
/// measured over a flat ground at 100 and 150 %, 6 to 15 device rows; none in the filmstrip's and the grid's).
fn check_whole(key: &str, pts: &[Px], tone_rows: usize, bar: usize, failures: &mut Vec<String>) {
    let n = pts.len();
    let (mut big, mut at) = (0, 0);
    let mut rises = Vec::new();
    for i in 0..n - 1 {
        let d = diff(pts[i], pts[i + 1]);
        if d > big {
            (big, at) = (d, i);
        }
        if d > 1 && i >= tone_rows {
            failures.push(format!("{key}: a step of {d} levels at {i}, past the tone's own gradient (to {tone_rows}): {:?} {:?}", pts[i], pts[i + 1]));
        }
        if i < bar && light(pts[i + 1]) > light(pts[i]) + 0.5 {
            failures.push(format!("{key}: rises at {i} inward (lightness, {:?} then {:?})", pts[i], pts[i + 1]));
        }
        if (0..3).any(|c| pts[i + 1][c] > pts[i][c]) && i < bar {
            rises.push(i);
        }
    }
    if diff(pts[bar.min(n - 1)], [10, 10, 10]) > 1 {
        failures.push(format!("{key}: {:?} at the bar's own edge ({bar}), want the stage's colour", pts[bar.min(n - 1)]));
    }
    let lv: Vec<i32> = pts.iter().map(|&p| sum(p) / 3).collect();
    println!("B4EDGE-WHOLE {key}: bar's edge at {bar}; largest step {big} at {at}; the tone's own gradient to {tone_rows}; a channel rises at {rises:?}");
    println!("B4EDGE-WHOLE-PX {key}: {pts:?}");
    println!("B4EDGE-RUN {key}: {lv:?}");
}

pub fn part2(gpu: &Gpu, edge: &EdgeRun, folder: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    let mut edge_tone: Vec<(String, Px)> = Vec::new();
    for s in [1.0f32, 1.5] {
        let pct = (s * 100.0).round() as u32;
        let phys = ((1200.0 * s) as u32, (800.0 * s) as u32);
        let r = rig(gpu, s, phys);
        edge.attach(&r.ui);
        api::bars(edge, &r.ui);
        let ui = &r.ui;
        ui.set_motion_ui(false);
        ui.set_grid_virtual_h(100.0); // the grid fits: no scroll bar in the dock's pad
        for (name, c, aspect) in PHOTOS {
            if name == "grey" && s != 1.0 {
                continue;
            }
            let img = noisy(1200, (1200.0 / aspect) as u32, c, 14, 7);
            ui.set_photo(img);
            // The grey photo with the grid closed: the grid's tiles under the title bar would tint its tone.
            let grid = name != "grey";
            part2_state(ui, aspect, 1.0, grid);
            let f = fresh(gpu, &r, edge);
            save(folder, &format!("p2-{name}-whole-fit-{pct}"), &f, &mut failures);
            // Nothing new on a frame where nothing changed: the strips' pass and the side band are not drawn again (the
            // lane's own edge first settles on this state, which the fresh one drew).
            let settled = settle(gpu, &r, edge, true);
            let before = api::near_passes(edge);
            let again = settle(gpu, &r, edge, true);
            let after = api::near_passes(edge);
            println!("B4EDGE-REST p2-{name}-whole-fit-{pct}: the strips' pass ran {before:?} -> {after:?} times over the frames with nothing changed");
            if before != after || edge.edge.borrow().frame.side_redrawn || again.px != settled.px {
                failures.push(format!("p2-{name}-whole-fit-{pct}: frames with nothing changed drew again (strips {before:?} -> {after:?})"));
            }
            let (sx, top) = (ui.get_stage_x(), ui.get_content_top());
            let (ix, iw) = (sx + ui.get_img_x(), ui.get_img_w());
            let dev = |v: f32| (v * s).floor() as i32;
            let end = (55.0 * s).ceil() as usize + 2;
            // Down a column through the title bar: beside the photo (the square one), through the photo's column (the
            // wide one: no part of it under the bar); a column where the bar draws nothing of its own (its run falls
            // without rising: no control, no word).
            let clear = |x: i32| (0..end as i32).all(|y| sum(f.at(x, y + 1)) <= sum(f.at(x, y)) + 3);
            // (Past the side band's end, 8 px into the stage, so the column is the title bar's band alone.)
            let (c0, c1) = if ix > sx + 30.0 { (sx + 14.0, ix - 4.0) } else { (ix.max(sx + 14.0), ix + iw - 4.0) };
            let col = (0..((c1 - c0) / 7.0) as i32).map(|k| dev(c0 + 7.0 * k as f32)).find(|&x| clear(x)).unwrap_or(dev(c0));
            let pts: Vec<Px> = (0..end as i32 + 1).map(|y| f.at(col, y)).collect();
            check_whole(&format!("p2-{name}-whole-{pct} title bar x {col}"), &pts, (16.0 * s) as usize, (ui.get_titlebar_h() * s).round() as usize, &mut failures);
            println!("B4EDGE-PLACE p2-{name}-whole-{pct}: title bar column {col}");
            edge_tone.push((format!("{name}-whole-{pct}"), f.at(col, 0)));
            // Up a column through the filmstrip between two thumbnails (the 8 px gap after the ninth, beside the square
            // photo, under the wide one's stage).
            let gx = dev(ui.get_film_offset_px() + 8.0 * 128.0 + 124.0);
            let fh = f.h;
            let pts: Vec<Px> = (0..end as i32 * 2 + 1).map(|i| f.at(gx, fh - 1 - i)).collect();
            check_whole(&format!("p2-{name}-whole-{pct} filmstrip x {gx}"), &pts, 0, (ui.get_film_band() * s).round() as usize, &mut failures);
            // Along a row through the grid's side band, from the window's left edge: a row between two rows of tiles,
            // beside the square photo and above the wide one.
            if grid {
                let tiles = ui.get_grid_tiles_right();
                // A row in the gap between two rows of tiles: 10 px and 2 px inside the tiles' edge the frame shows within
                // a few levels of 4 px past it (the band over the ground, no tile), for 4 px in a row; its middle.
                let gap = |yy: i32| [(tiles - 10.0), (tiles - 2.0)].iter().all(|&x| diff(f.at(dev(x), yy), f.at(dev(tiles + 4.0), yy)) <= 6);
                // Above or below a photo that reaches the dock's side (the wide one): the run would cross into it at the old
                // edge; beside the square one anywhere.
                let (py0, py1) = (top + ui.get_img_y(), top + ui.get_img_y() + ui.get_img_h());
                let bottom = top + ui.get_stage_h();
                let ranges = if ix < tiles + 30.0 { vec![(top + 2.0, py0 - 2.0), (py1 + 2.0, bottom - 2.0)] } else { vec![(top + 2.0, bottom - 2.0)] };
                let run = (s * 4.0) as i32;
                let y = ranges
                    .iter()
                    .flat_map(|&(a, b)| dev(a)..dev(b) - run)
                    .find(|&yy| (yy..yy + run).all(gap))
                    .map_or(dev(top + 30.0), |y0| y0 + run / 2);
                println!("B4EDGE-PLACE p2-{name}-whole-{pct}: grid row {y}");
                let send = ((tiles + 16.0) * s).ceil() as usize;
                // From the window's left edge, the whole row (between two rows of tiles: no tile on it).
                let pts: Vec<Px> = (0..send as i32 + 3).map(|x| f.at(x, y)).collect();
                check_whole(&format!("p2-{name}-whole-{pct} grid y {y}"), &pts, 0, (sx * s).round() as usize, &mut failures);
            }
            // Zoomed in with the photo under the whole of every bar.
            if name != "grey" {
                part2_state(ui, aspect, 4.0, true);
                let f = fresh(gpu, &r, edge);
                save(folder, &format!("p2-{name}-whole-cover-{pct}"), &f, &mut failures);
            }
            // Legacy blur at the default size.
            if name != "grey" {
                part2_state(ui, aspect, 1.0, true);
                for _ in 0..10 {
                    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
                    slint::platform::update_timers_and_animations();
                    ui.set_glass_on(false);
                    ui.set_stage_under_on(false);
                    r.adapter.renderer.render_to_texture(&r.target).expect("render");
                }
                let f = Frame { px: read_rgba(gpu, &r.target), w: r.target.width() as i32, h: r.target.height() as i32 };
                save(folder, &format!("p2-{name}-legacy-{pct}"), &f, &mut failures);
            }
        }
    }
    // A/B Compare at the default size, the grid shown, 100 %: half A the bright photo, half B the dark one.
    {
        let r = rig(gpu, 1.0, (1200, 800));
        edge.attach(&r.ui);
        api::bars(edge, &r.ui);
        let ui = &r.ui;
        ui.set_motion_ui(false);
        ui.set_grid_virtual_h(100.0);
        ui.set_photo_a(noisy(1200, 1200, PHOTOS[0].1, 14, 7));
        ui.set_photo_b(noisy(1200, 750, PHOTOS[1].1, 14, 7));
        ui.set_cmp_aspect_a(1.0);
        ui.set_cmp_aspect_b(1.6);
        part2_state(ui, 1.0, 1.0, true);
        ui.set_compare(true);
        let f = fresh(gpu, &r, edge);
        save(folder, "p2-compare-whole-fit-100", &f, &mut failures);
        println!("B4EDGE-TONE compare-whole-100: the title bar's edge pixel {:?}", f.at((ui.get_stage_x() + 20.0) as i32, 0));
    }
    // The tone at the window's edge carries the photo's hue: the bright and the dark photos give different tones, the grey
    // one a grey.
    let chroma = |p: Px| p.iter().max().unwrap_or(&0) - p.iter().min().unwrap_or(&0);
    for (k, p) in &edge_tone {
        println!("B4EDGE-TONE {k}: the title bar's edge pixel {p:?}");
        // (Compare's is printed where it is drawn; the rows pin its tone.)
        let grey = k.starts_with("grey");
        if (grey && chroma(*p) > 1) || (!grey && chroma(*p) < 2) {
            failures.push(format!("{k}: the edge pixel {p:?} (chroma {})", chroma(*p)));
        }
    }
    let get = |n: &str| edge_tone.iter().find(|(k, _)| *k == format!("{n}-whole-100")).map(|(_, p)| *p);
    if let (Some(a), Some(b)) = (get("bright"), get("dark")) {
        let dom = |p: Px| (0..3).max_by_key(|&c| p[c]).unwrap_or(0);
        if dom(a) == dom(b) {
            failures.push(format!("the bright photo's tone {a:?} and the dark one's {b:?} have the same hue"));
        }
    }
    failures
}

use std::path::Path;

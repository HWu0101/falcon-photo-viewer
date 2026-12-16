//! Codex review 61, findings B1 and B2 (22 November 2026), LEGACY BLUR, measured on the drawn pixels of the REAL main
//! window (`FALCON_LOOK_FIX61=<folder>`), generated flat pictures only. Both findings are about what the whole-pixel
//! standing of the thumbnails (the corner audit's findings 5 and 6) moved besides the thumbnails.
//!
//! B1, THE REVIEW TILE'S CAPTION OVER ITS PICTURE BOX'S SHADOW. In legacy blur a Review tile's picture box casts the
//! tile's glow (a chosen tile) or lift shadow (the pointer on it), 9 px blurred and 2 px down, which reaches into the
//! caption under the picture (the frame number and the five stars). The caption is drawn OVER that shadow. THE CHECK,
//! at 100 % and 150 %: the five stars of a tile with the shadow (chosen; then hovered, the real pointer moved onto its
//! picture, off it and on again over several frames) against the five stars of its neighbour in the same row without
//! one (same rating, a whole number of real pixels to the side): every pixel that is the stars' full ink in the
//! neighbour has exactly that colour in the tile with the shadow. A shadow drawn over the caption tints them.
//!
//! FALSIFIER (run red before the fix): filmstrip.slint, `SelTile`: the column (`imgslot` and the caption) before
//! `imgbox` again: the stars' ink under the glow is lighter, under the lift darker.
//!
//! B2, THE FILMSTRIP'S FOLDER DIVIDER. At 150 % in an 800 px high window the tiles' design top (709) is half a real
//! pixel; the thumbnails stand on the next whole one, and in legacy blur the divider's line keeps the design top. THE
//! CHECK: the line's first real row is the half-covered one (row 1063: neither the strip's ground nor the full line),
//! and so is its last (row 1183), as before the thumbnails were moved.
//!
//! FALSIFIER (run red before the fix): main_window.slint: the `FilmDivider` repeater's `y: fsinner.tile-y` in legacy
//! blur (row 1063 is the strip's ground: the line starts one row lower).
//!
//! It writes, as raw RGBA (`<name>.rgba`, `<name>.size`: the width and height in real pixels): each measured Review
//! tile with its caption and 14 px around it (`b1-chosen-…`, `b1-hover-…`, in legacy blur and, unmeasured, in the new
//! glass), and the strip round the divider (`b2-divider-legacy-blur-150`), for a comparison with another build's.

use super::*;
use falcon_ui::{GlassSlot, SelTileRow};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

type Px = [u8; 3];
type Rect = (f32, f32, f32, f32);

fn flat(w: u32, h: u32, c: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    buf.make_mut_slice().fill(Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 });
    Image::from_rgba8(buf)
}

struct Frame {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Frame {
    fn at(&self, x: i32, y: i32) -> Px {
        let (x, y) = (x.clamp(0, self.w - 1), y.clamp(0, self.h - 1));
        let i = ((y * self.w + x) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2]]
    }
    /// A part of the frame as raw RGBA with its size file.
    fn write(&self, folder: &Path, name: &str, x0: i32, y0: i32, w: i32, h: i32) {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let p = self.at(x, y);
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        std::fs::write(folder.join(format!("{name}.rgba")), &out).expect("a picture");
        std::fs::write(folder.join(format!("{name}.size")), format!("{w} {h}")).expect("its size");
    }
}

fn far(a: Px, b: Px) -> i32 {
    (0..3).map(|k| (a[k] as i32 - b[k] as i32).abs()).max().unwrap_or(0)
}

/// Frames with the clock moved between them, until every animation has ended.
fn settle(gpu: &Gpu, r: &Rig) -> Frame {
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    Frame { px, w: r.target.width() as i32, h: r.target.height() as i32 }
}

fn pointer(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

/// The window with the Review panel open over six tiles, every one rated five stars; `chosen` is in the selection.
fn review(gpu: &Gpu, scale: f32, glass: bool, chosen: i32) -> Rig {
    let r = rig(gpu, scale, ((1400.0 * scale) as u32, (900.0 * scale) as u32));
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_photo(flat(300, 200, [70, 84, 104]));
    let canvas = flat(64, 64, [88, 96, 112]);
    ui.set_glass_canvas(canvas.clone());
    glass_registry::set_canvas(ui, canvas);
    ui.set_glass_on(glass);
    ui.set_stage_under_on(glass);
    ui.set_glass_big(true);
    ui.set_glass_under(1);
    ui.set_cur_idx(40); // no tile is the current photo: no blue frame
    ui.set_film_visible(true);
    let it: Vec<FilmItem> = (0..6)
        .map(|idx| FilmItem {
            thumb: flat(120, 80, [200, 170, 90]),
            number: (idx + 1).to_string().into(),
            badge: "JPG".into(),
            valid: true,
            idx,
            rating: 5,
            selected: idx == chosen,
            ..Default::default()
        })
        .collect();
    let rows: Vec<SelTileRow> = (0..3).map(|k| SelTileRow { a: it[2 * k].clone(), b: it[2 * k + 1].clone(), has_b: true }).collect();
    ui.set_sel_open(true);
    super::stage_look_review::whole_list(ui, slint::ModelRc::new(slint::VecModel::from(rows)));
    pointer(&r, 900.0, 450.0);
    let _ = settle(gpu, &r);
    if glass {
        let g = glass_registry::report(ui, glass_registry::GlassId::Review).rect;
        glass_registry::set_slot(ui, glass_registry::GlassId::Review, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 });
        let _ = settle(gpu, &r);
    }
    r
}

fn tiles(ui: &MainWindow) -> Vec<Rect> {
    E::find_by_element_type_name(ui, "SelTile")
        .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
        .filter(|r| r.2 > 1.0)
        .collect()
}

/// B1's check on one frame: the stars of `with` (the tile with the shadow) against those of `without` (its neighbour
/// in the same row). Returns (the stars' full-ink pixels in the neighbour, how many of them differ in the tile with
/// the shadow, the largest difference in levels).
fn stars_under_shadow(f: &Frame, s: f32, with: Rect, without: Rect) -> (usize, usize, i32) {
    // The caption's row: 4 px under the picture's place (two thirds of the tile's width), 20 px high; the five stars
    // are its right 90 px.
    let row_top = |t: Rect| ((t.1 + t.2 * 2.0 / 3.0 + 4.0) * s).floor() as i32;
    let left = |t: Rect| ((t.0 + t.2 - 90.0) * s).round() as i32;
    let (w, h) = ((90.0 * s).round() as i32, (20.0 * s).ceil() as i32 + 1);
    let (x0, y0, x1, y1) = (left(without), row_top(without), left(with), row_top(with));
    // The stars' full ink: the commonest colour of the neighbour's star box that is far from the panel's ground (the
    // ground: the pixel left of the stars' box, in the caption's row between the number and the stars).
    let ground = f.at(x0 - 3, y0 + h / 2);
    let mut seen: std::collections::HashMap<Px, usize> = std::collections::HashMap::new();
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let p = f.at(x, y);
            if far(p, ground) > 60 {
                *seen.entry(p).or_default() += 1;
            }
        }
    }
    let Some((&ink, _)) = seen.iter().max_by_key(|(_, &n)| n) else { return (0, 0, 0) };
    let (mut n, mut bad, mut worst) = (0, 0, 0);
    for dy in 0..h {
        for dx in 0..w {
            if f.at(x0 + dx, y0 + dy) == ink {
                n += 1;
                let d = far(f.at(x1 + dx, y1 + dy), ink);
                if d > 0 {
                    bad += 1;
                    worst = worst.max(d);
                }
            }
        }
    }
    (n, bad, worst)
}

fn crop_tile(f: &Frame, folder: &Path, name: &str, s: f32, t: Rect) {
    let (x0, y0) = (((t.0 - 14.0) * s).floor() as i32, ((t.1 - 14.0) * s).floor() as i32);
    f.write(folder, name, x0, y0, ((t.2 + 28.0) * s).ceil() as i32, ((t.3 + 28.0) * s).ceil() as i32);
}

fn b1(gpu: &Gpu, folder: &Path, failures: &mut Vec<String>) {
    for glass in [false, true] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in [1.0f32, 1.5] {
            let pct = format!("{:.0}", scale * 100.0);
            // Tile 2 (the second row's left tile) is chosen; tile 3, beside it, is not.
            let r = review(gpu, scale, glass, 2);
            let t = tiles(&r.ui);
            if t.len() < 6 {
                failures.push(format!("b1 {look} {pct}%: {} Review tiles drawn, six wanted", t.len()));
                continue;
            }
            let f = settle(gpu, &r);
            crop_tile(&f, folder, &format!("b1-chosen-{look}-{pct}"), scale, t[2]);
            let chosen = stars_under_shadow(&f, scale, t[2], t[3]);
            // The pointer onto the picture of tile 0 (not chosen), off it, and on again, frames drawn at each step.
            let on = (t[0].0 + t[0].2 / 2.0, t[0].1 + t[0].2 / 3.0);
            pointer(&r, on.0, on.1);
            let _ = settle(gpu, &r);
            pointer(&r, 900.0, 450.0);
            let _ = settle(gpu, &r);
            pointer(&r, on.0 - 3.0, on.1);
            let _ = settle(gpu, &r);
            pointer(&r, on.0, on.1);
            let f = settle(gpu, &r);
            crop_tile(&f, folder, &format!("b1-hover-{look}-{pct}"), scale, t[0]);
            let hover = stars_under_shadow(&f, scale, t[0], t[1]);
            println!("FIX61 B1 {look} {pct}%: chosen tile: {} ink pixels, {} differ (worst {} levels); hovered tile: {} ink pixels, {} differ (worst {} levels)",
                chosen.0, chosen.1, chosen.2, hover.0, hover.1, hover.2);
            if !glass {
                for (what, m) in [("chosen", chosen), ("hovered", hover)] {
                    if m.0 < 40 {
                        failures.push(format!("b1 {look} {pct}% {what}: only {} ink pixels found in the neighbour's stars (the measure is blind)", m.0));
                    }
                    if m.1 > 0 {
                        failures.push(format!("b1 {look} {pct}% {what}: {} of {} ink pixels of the stars are tinted by the picture box's shadow (worst {} levels): the shadow is drawn over the caption", m.1, m.0, m.2));
                    }
                }
            }
            r.ui.hide().ok();
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        }
    }
}

fn b2(gpu: &Gpu, folder: &Path, failures: &mut Vec<String>) {
    use slint::Model;
    let scale = 1.5f32;
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    // The ninth tile after a divider: far from the current photo's tile (the fifth), whose frame has a glow.
    let film = r.ui.get_film();
    let rows: Vec<FilmItem> = (0..film.row_count())
        .map(|i| {
            let mut it = film.row_data(i).expect("a tile");
            if i == 8 {
                it.divider_before = true;
                it.divider_name = "EOS R5 II".into();
            }
            it
        })
        .collect();
    r.ui.set_film(slint::ModelRc::new(slint::VecModel::from(rows)));
    r.ui.set_motion_ui(false);
    pointer(&r, 600.0, 300.0);
    let px = r.draw(gpu, &State { name: "fix61-divider", ..BASE });
    let f = Frame { px, w: phys.0 as i32, h: phys.1 as i32 };
    let one = |id: &str| E::find_by_element_id(&r.ui, id).next().map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height));
    let (Some(strip), Some(line)) = (one("MainWindow::fsinner"), one("FilmDivider::line")) else {
        failures.push("b2: the strip or the divider's line is not drawn".into());
        return;
    };
    let col = (line.0 * scale).round() as i32;
    let design_top = ((strip.1 + 11.0) * scale).floor() as i32; // the half-covered row when the design top is half a pixel
    let design_end = ((strip.1 + 11.0 + 80.0) * scale).floor() as i32;
    let ground = f.at(col - 3, design_top + 30);
    let full = f.at(col, design_top + 30);
    let (top, end) = (f.at(col, design_top), f.at(col, design_end));
    let above = f.at(col, design_top - 1);
    println!("FIX61 B2 legacy-blur 150%: strip top {} (design tile top {} = real row {}.5), line at x {} y {} (real column {col}); ground {ground:?}, full line {full:?}, row {design_top}: {top:?}, row {design_end}: {end:?}, row above: {above:?}",
        strip.1, strip.1 + 11.0, design_top, line.0, line.1);
    if ((strip.1 + 11.0) * scale).fract() != 0.5 {
        failures.push(format!("b2: the design top {} is not half a real pixel at 150 % (the case is not the fractional one)", strip.1 + 11.0));
    }
    if far(full, ground) < 12 {
        failures.push(format!("b2: no line found at real column {col} (line {full:?}, ground {ground:?})"));
    }
    let partly = |p: Px| far(p, ground) >= 3 && far(p, full) >= 3;
    if !partly(top) {
        failures.push(format!("b2: the line's first row {design_top} is {top:?}, not the half-covered row (ground {ground:?}, full {full:?}): the line does not start at the design top"));
    }
    if !partly(end) {
        failures.push(format!("b2: the line's last row {design_end} is {end:?}, not the half-covered row (ground {ground:?}, full {full:?}): the line does not end at the design bottom"));
    }
    let (x0, y0) = (((line.0 - 150.0) * scale) as i32, ((strip.1 - 20.0) * scale) as i32);
    f.write(folder, "b2-divider-legacy-blur-150", x0, y0, (300.0 * scale) as i32, phys.1 as i32 - y0);
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    b1(gpu, folder, &mut failures);
    b2(gpu, folder, &mut failures);
    failures
}

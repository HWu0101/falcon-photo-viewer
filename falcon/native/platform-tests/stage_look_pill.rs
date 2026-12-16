//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-pill-switch-and-badges.md`), measured on
//! the drawn pixels of the REAL main window (`FALCON_LOOK_PILL=<folder>`), drawn offscreen by the patched renderer at
//! 100, 125, 150, 175 and 200 %, generated flat pictures only:
//!
//! PART 1, THE SMALL SWITCH (`SegPill`, the owner: "the jpg raw switch actually had no spacing between the hover and the
//! active, which is incorrect - it also must comply with the consistency requirement of all seg slider instances";
//! "remove that inner line only keep the glass's lit edge"). Its four users, each with the pointer on the cell that is
//! not chosen: Compare's Browse | Zoom (`cmpwheel`, the pointer on Zoom) and its format | RAW (`cmpraw`, on RAW), the
//! RAW panel's (`rawseg`, the row "Panels" at Today's, on RAW) and the corner pill's (`lpseg`, on RAW; the pill exists
//! with the new glass only). In the new glass each host's glass slot is planned for its rectangle (a flat stand-in for
//! the glass picture), so the host is in the state the app shows: under the pointer on the default "Solid" step.
//! THE CHECK, by run length in the pictures: along the box's middle row and down a column through the hovered cell (8 px
//! in from its left edge: the straight part of its shape, left of its word), each pixel is the ground (the host beside
//! the box, to 1 level), the track's own fill (the track colour over the ground, to 2 levels) or something else. In the
//! new glass, at every scale: the fill runs the SAME number of real pixels at the left edge, between the cells, at the
//! right edge, above and below the cell (three runs across, two down: cells that touch have no run between them); no
//! pixel that is neither lies between the ground and the track's fill (`extra`: a line on or inside the track, or the
//! track's edge half covered); and every cell edge the lines cross is sharp (the cell's edge pixel the colour of the cell
//! two pixels further in, to 2 levels). With legacy blur it prints the same measures and checks nothing (those frames
//! are pinned byte for byte by the closing frames run). FALSIFIERS (segs.slint): the line back with the new glass
//! (`border-width: root.glass ? 0px : 1px` to `1px`): `extra` at both ends of every line; the cells touching again (the
//! legacy cells, or `gap-px` 0): no run between them.
//!
//! PART 2, COMPARE'S TWO BUTTONS (`cmpbadge`, `cmpcenter`) take the Fit button's 26 px. In the Compare frames, down a
//! column through the straight part of each shape (10 px in from its left edge), the first and the last row that is not
//! the bar's face: in the new glass the buttons' top and bottom rows are the switches', at every scale (B4 whole pixels).
//! FALSIFIER (main_window.slint): a button left at 20 px: its rows are not the switches' at 150 %.
//!
//! B4 WHOLE PIXELS (the owner: "how hard is the fix for 125% and 175%? if there's no other unexpected consequences then
//! fix it too"): with the new glass, Compare's bar and the corner pill are whole real pixels: their own face left of the
//! first control, above it and below it, and (the bar) right of the last switch, are the same number of real pixels at
//! every scale (`EVEN`), and the switch's track and the zoom button(s) share their top and bottom rows (`ROWS`, and the
//! corner pill's line). FALSIFIER: the 34 px bar or pill, or the 26 px controls, back (at 125 % and 175 % the face below
//! is a different run and the rows differ by one).
//!
//! PART 3, THE TILE'S FLAG BADGE HOVER: the grid dock, a tile with its flag not set and one with it set, in the new glass
//! at 100 and 150 %. Down the middle of the badge's left side, the face (1.5 px in: inside the outline, outside the
//! glyph's box) with the pointer on the badge is the face with the pointer on the tile (off the badges) washed by
//! `Theme.hover`, to 2 levels, and the outline's pixel is unchanged (to 1 level); on the set badge nothing changes.
//! FALSIFIER (grid.slint): the wash keyed on the tile's hover (it shows in both frames) or drawn on a set badge.
//!
//! It writes each frame's host, cropped, to the folder as raw RGBA (`<name>.rgba`, `.size`: the crop's width and
//! height) for the main session to look at.

use super::*;
use falcon_ui::GlassSlot;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const TOL: i32 = 2;
const TOL_GROUND: i32 = 1;

type Px = [u8; 3];
type Rect = (f32, f32, f32, f32);

fn near(a: Px, b: Px, tol: i32) -> bool {
    (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= tol)
}

/// `top` (straight alpha) over the opaque `under`, as the renderer blends.
fn over(top: slint::Color, under: Px) -> Px {
    let a = top.alpha() as f32 / 255.0;
    let c = [top.red(), top.green(), top.blue()];
    let mut out = [0u8; 3];
    for k in 0..3 {
        out[k] = (c[k] as f32 * a + under[k] as f32 * (1.0 - a)).round() as u8;
    }
    out
}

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
    fn crop(&self, r: Rect, s: f32, m: f32, folder: &Path, name: &str) {
        let x0 = ((r.0 - m) * s).floor().max(0.0) as i32;
        let y0 = ((r.1 - m) * s).floor().max(0.0) as i32;
        let x1 = (((r.0 + r.2 + m) * s).ceil() as i32).min(self.w);
        let y1 = (((r.1 + r.3 + m) * s).ceil() as i32).min(self.h);
        let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
        for y in y0..y1 {
            let i = ((y * self.w + x0) * 4) as usize;
            out.extend_from_slice(&self.px[i..i + ((x1 - x0) * 4) as usize]);
        }
        std::fs::write(folder.join(format!("{name}.rgba")), &out).expect("a picture");
        std::fs::write(folder.join(format!("{name}.size")), format!("{} {}", x1 - x0, y1 - y0)).expect("its size");
    }
}

/// A line of pixels classified: `G` ground, `F` the track's fill, `C` anything else (a cell, a line, a half pixel).
#[derive(Clone, Copy, PartialEq, Debug)]
enum K {
    G,
    F,
    C,
}

/// What one line measured: the fill's runs in order, the pixels that are neither before the first run and after the
/// last (`extra`), and the cell edges that are not sharp (the edge pixel, the cell's colour two pixels further in).
#[derive(Default, Debug)]
struct Line {
    runs: Vec<u32>,
    extra: (Vec<Px>, Vec<Px>),
    soft: Vec<(Px, Px)>,
    /// Where each stretch of `C` between two runs starts and ends (the cells), in the line's own pixels.
    cells: Vec<(usize, usize)>,
}

fn measure(px: &[Px], fill: Px, ground: (Px, Px)) -> Line {
    let k: Vec<K> = px
        .iter()
        .map(|&p| {
            if near(p, ground.0, TOL_GROUND) || near(p, ground.1, TOL_GROUND) {
                K::G
            } else if near(p, fill, TOL) {
                K::F
            } else {
                K::C
            }
        })
        .collect();
    let mut m = Line::default();
    let (Some(a), Some(b)) = (k.iter().position(|&c| c != K::G), k.iter().rposition(|&c| c != K::G)) else {
        return m;
    };
    let mut i = a;
    let mut seen_fill = false;
    let mut pending: Vec<usize> = Vec::new();
    while i <= b {
        if k[i] == K::F {
            let st = i;
            while i <= b && k[i] == K::F {
                i += 1;
            }
            if !seen_fill {
                m.extra.0 = pending.iter().map(|&j| px[j]).collect();
            } else if let (Some(&c0), Some(&c1)) = (pending.first(), pending.last()) {
                m.cells.push((c0, c1));
                let n = c1 - c0 + 1;
                if n >= 3 {
                    if !near(px[c0], px[c0 + 2], TOL) {
                        m.soft.push((px[c0], px[c0 + 2]));
                    }
                    if !near(px[c1], px[c1 - 2], TOL) {
                        m.soft.push((px[c1], px[c1 - 2]));
                    }
                }
            }
            pending.clear();
            seen_fill = true;
            m.runs.push((i - st) as u32);
        } else {
            pending.push(i);
            i += 1;
        }
    }
    m.extra.1 = pending.iter().map(|&j| px[j]).collect();
    m
}

fn rect_of(ui: &MainWindow, id: &str) -> Rect {
    let e = E::find_by_element_id(ui, id).find(|e| e.size().width > 1.0).unwrap_or_else(|| panic!("{id} is drawn"));
    let (p, z) = (e.absolute_position(), e.size());
    (p.x, p.y, z.width, z.height)
}

fn move_to(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

/// Three frames with the clock moved a minute between them (every animation over), then the last frame's pixels.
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

/// The host's glass slot, planned for its live rectangle over a flat stand-in canvas: the host shows its glass.
fn slot(g: falcon_ui::GlassRect) -> GlassSlot {
    GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 }
}

fn plan_slots(ui: &MainWindow) {
    glass_registry::set_slot(ui, glass_registry::GlassId::CompareBar, slot(glass_registry::report(ui, glass_registry::GlassId::CompareBar).rect));
    // The photo-fed engine's slots: drawn for each host's report (window px), the tile at its place in the stage.
    for (row, set) in [
        (glass_registry::SceneHost::Raw.index(), MainWindow::set_glass_raw as fn(&MainWindow, GlassSlot)),
        (glass_registry::SceneHost::LeftPill.index(), MainWindow::set_glass_lpill),
    ] {
        let w = glass_registry::reports(ui, [row])[0].rect.clone();
        set(ui, GlassSlot { fx: w.x, fy: w.y, fw: w.w, fh: w.h, ..slot(stage_rect(ui, row)) });
    }
}

/// A window in the state of `user` (the pointer away), the look chosen, flat pictures.
fn window(gpu: &Gpu, scale: f32, glass: bool, user: &str) -> Rig {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    for (i, c) in [[70u8, 84, 104], [96, 80, 72], [60, 92, 70]].iter().enumerate() {
        let img = flat(300, 200, *c);
        match i {
            0 => {
                ui.set_photo(img.clone());
                ui.set_region_photo(img);
            }
            1 => ui.set_photo_a(img),
            _ => ui.set_photo_b(img),
        }
    }
    let canvas = flat(64, 64, [88, 96, 112]);
    ui.set_glass_canvas(canvas.clone());
    glass_registry::set_canvas(ui, canvas);
    ui.set_glass_on(glass);
    ui.set_glass_pills(user == "lpseg");
    ui.set_glass_under(0);
    ui.set_compare(user.starts_with("cmp"));
    ui.set_cmp_has_raw(true);
    ui.set_cmp_raw_only(false);
    ui.set_cmp_finished_format("JPG".into());
    ui.set_cmp_wheel(0);
    ui.set_raw_mode(false);
    ui.set_raw_open(true);
    ui.set_raw_min(false);
    ui.set_cur_has_finished(true);
    ui.set_cur_finished_format("JPG".into());
    ui.set_cur_has_raw(true);
    ui.set_film_visible(true);
    ui.set_grid_open(false);
    move_to(&r, 600.0, 760.0);
    let _ = settle(gpu, &r);
    if glass {
        plan_slots(ui);
        let _ = settle(gpu, &r);
    }
    r
}

/// The first and last row (real pixels) down column `x` from 2 px above `b` to 2 px below it that is not the ground.
fn rows(f: &Frame, s: f32, b: Rect, x: f32) -> (i32, i32) {
    let cx = (x * s).floor() as i32;
    let (y0, y1) = (((b.1 - 2.0) * s).floor() as i32, ((b.1 + b.3 + 2.0) * s).ceil() as i32);
    let (g0, g1) = (f.at(cx, y0), f.at(cx, y1));
    let col: Vec<i32> = (y0..=y1).filter(|&y| !near(f.at(cx, y), g0, TOL_GROUND) && !near(f.at(cx, y), g1, TOL_GROUND)).collect();
    (*col.first().unwrap_or(&-1), *col.last().unwrap_or(&-1))
}

const USERS: [(&str, &str); 4] = [
    ("cmpwheel", "MainWindow::ctlbar"),
    ("cmpraw", "MainWindow::ctlbar"),
    ("rawseg", "MainWindow::rawpanel"),
    ("lpseg", "MainWindow::glpill"),
];

fn switch(gpu: &Gpu, folder: &Path, failures: &mut Vec<String>) {
    for glass in [true, false] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in SCALES {
            let pct = format!("{:.0}", scale * 100.0);
            for (user, host) in USERS {
                if user == "lpseg" && !glass {
                    continue; // the corner pill exists with the new glass only
                }
                let key = format!("{user} {look} {pct}%");
                let r = window(gpu, scale, glass, user);
                let b = rect_of(&r.ui, &format!("MainWindow::{user}"));
                // the pointer on the right cell (not chosen: Browse and the format are chosen)
                move_to(&r, b.0 + b.2 * 0.75, b.1 + b.3 / 2.0);
                let _ = settle(gpu, &r);
                if glass {
                    plan_slots(&r.ui);
                }
                let f = settle(gpu, &r);
                let t = r.ui.global::<Theme>();
                let s = scale;
                let row_y = ((b.1 + b.3 / 2.0) * s).floor() as i32;
                let (x0, x1) = (((b.0 - 2.0) * s).floor() as i32, ((b.0 + b.2 + 2.0) * s).ceil() as i32);
                let ground_x = (f.at(x0, row_y), f.at(x1, row_y));
                let fill = over(t.get_well(), ground_x.0);
                let across: Vec<Px> = (x0..=x1).map(|x| f.at(x, row_y)).collect();
                let a = measure(&across, fill, ground_x);
                // the hovered cell: the stretch between runs that holds the pointer (or, cells touching, the right half)
                let px_ptr = (((b.0 + b.2 * 0.75) * s).floor() as i32 - x0) as usize;
                let cell = a.cells.iter().find(|c| c.0 <= px_ptr && px_ptr <= c.1).copied();
                let col_x = match cell {
                    Some(c) if a.runs.len() == 3 => x0 + c.0 as i32 + (8.0 * s).round() as i32,
                    _ => ((b.0 + b.2 / 2.0 + 8.0) * s).round() as i32,
                };
                let (y0, y1) = (((b.1 - 2.0) * s).floor() as i32, ((b.1 + b.3 + 2.0) * s).ceil() as i32);
                let ground_y = (f.at(col_x, y0), f.at(col_x, y1));
                let down: Vec<Px> = (y0..=y1).map(|y| f.at(col_x, y)).collect();
                let d = measure(&down, fill, ground_y);
                let names = ["left", "between", "right"];
                let mut runs: Vec<(String, u32)> = Vec::new();
                if a.runs.len() == 3 {
                    runs.extend(a.runs.iter().enumerate().map(|(i, r)| (names[i].to_string(), *r)));
                } else if a.runs.len() == 2 {
                    runs.extend([("left".to_string(), a.runs[0]), ("between".to_string(), 0), ("right".to_string(), a.runs[1])]);
                } else {
                    runs.extend(a.runs.iter().enumerate().map(|(i, r)| (format!("run{i}"), *r)));
                }
                if d.runs.len() == 2 {
                    runs.extend([("above".to_string(), d.runs[0]), ("below".to_string(), d.runs[1])]);
                } else {
                    runs.extend(d.runs.iter().enumerate().map(|(i, r)| (format!("down{i}"), *r)));
                }
                let extra = [("left", &a.extra.0), ("right", &a.extra.1), ("above", &d.extra.0), ("below", &d.extra.1)];
                let line: Vec<String> = runs.iter().map(|(n, r)| format!("{n} {r}")).collect();
                let ex: Vec<String> = extra.iter().filter(|e| !e.1.is_empty()).map(|(n, e)| format!("{n} +{}", e.len())).collect();
                let soft = a.soft.len() + d.soft.len();
                let same = runs.len() == 5 && runs.windows(2).all(|p| p[0].1 == p[1].1);
                println!(
                    "PILL {key}: {}; extra: {}; soft cell edges: {soft}; box {:.2},{:.2} {:.2}x{:.2} px; fill {fill:?}, ground {:?} ({})",
                    line.join(", "),
                    if ex.is_empty() { "none".to_string() } else { ex.join(", ") },
                    b.0,
                    b.1,
                    b.2,
                    b.3,
                    ground_x.0,
                    if same { "one distance" } else { "NOT ONE DISTANCE" }
                );
                if glass {
                    if !same {
                        failures.push(format!("{key}: the runs are not one distance: {}", line.join(", ")));
                    }
                    for (n, e) in extra.iter().filter(|e| !e.1.is_empty()) {
                        failures.push(format!("{key}: {} pixel(s) between the ground and the track's fill, {n}: {e:?}", e.len()));
                    }
                    if soft > 0 {
                        failures.push(format!("{key}: half-covered cell edges: {:?} {:?}", a.soft, d.soft));
                    }
                }
                let hb = rect_of(&r.ui, host);
                // the host with 6 px round it; the RAW panel (tall) as the switch with 12 px round it
                let crop = if user == "rawseg" { (b.0 - 12.0, b.1 - 12.0, b.2 + 24.0, b.3 + 24.0) } else { hb };
                f.crop(crop, s, if user == "rawseg" { 0.0 } else { 6.0 }, folder, &format!("{user}-{look}-{pct}"));
                // PART 2: in the Compare frame with the pointer on Browse | Zoom, the four controls' top and bottom rows
                if user == "cmpwheel" {
                    let mut tb = Vec::new();
                    for id in ["cmpbadge", "cmpcenter", "cmpwheel", "cmpraw"] {
                        let c = rect_of(&r.ui, &format!("MainWindow::{id}"));
                        let (top, bot) = rows(&f, s, c, c.0 + 10.0);
                        tb.push((id, top, bot, c.3));
                    }
                    let txt: Vec<String> = tb.iter().map(|(id, t, b, h)| format!("{id} {h} px high, rows {t} to {b}")).collect();
                    let level = tb.iter().all(|x| x.1 == tb[0].1 && x.2 == tb[0].2);
                    println!("ROWS compare bar {look} {pct}%: {} ({})", txt.join("; "), if level { "level" } else { "NOT LEVEL" });
                    // B4 whole pixels: at every scale (the controls share one whole-pixel height)
                    if glass && !level {
                        failures.push(format!("compare bar {look} {pct}%: the buttons' rows are not the switches': {}", txt.join("; ")));
                    }
                    // B4 follow-up: the bar's own surface left of the zoom button, above and below it (a column 10 px in
                    // from its left edge: the straight part) and right of the last switch (at its middle row), each run
                    // walked both ways from a pixel 2 px inside the bar's edge, to 1 level of that pixel.
                    let (bar, bd, rw) = (hb, rect_of(&r.ui, "MainWindow::cmpbadge"), rect_of(&r.ui, "MainWindow::cmpraw"));
                    let run = |x: f32, y: f32, d: (i32, i32)| -> u32 {
                        let (x0, y0) = ((x * s).floor() as i32, (y * s).floor() as i32);
                        let face = f.at(x0, y0);
                        let mut n = 1;
                        for sign in [-1, 1] {
                            let (mut px, mut py) = (x0 + sign * d.0, y0 + sign * d.1);
                            while near(f.at(px, py), face, TOL_GROUND) && n < 200 {
                                n += 1;
                                px += sign * d.0;
                                py += sign * d.1;
                            }
                        }
                        n
                    };
                    let col = bd.0 + 10.0;
                    let even = [
                        ("left", run(bar.0 + 2.0, bd.1 + bd.3 / 2.0, (1, 0))),
                        ("above", run(col, bar.1 + 2.0, (0, 1))),
                        ("below", run(col, bar.1 + bar.3 - 2.0, (0, 1))),
                        ("right", run(bar.0 + bar.2 - 2.0, rw.1 + rw.3 / 2.0, (1, 0))),
                    ];
                    let txt: Vec<String> = even.iter().map(|(n, v)| format!("{n} {v}")).collect();
                    let same = even.iter().all(|e| e.1 == even[0].1);
                    println!(
                        "EVEN compare bar {look} {pct}%: {} real pixels of the bar's surface; bar at {:.2},{:.2} px, {:.2} x {:.2} ({})",
                        txt.join(", "),
                        bar.0,
                        bar.1,
                        bar.2,
                        bar.3,
                        if same { "even" } else { "NOT EVEN" }
                    );
                    // B4 whole pixels: all four at every scale (the bar is whole real pixels down too).
                    if glass && !same {
                        failures.push(format!("compare bar {look} {pct}%: the bar's ends are not even: {}", txt.join(", ")));
                    }
                    // The corner: along the 45-degree line through the bar's and the zoom button's common corner centre
                    // (12 px in from the bar's top-left corner: the bar's radius 12 is the button's 8 plus the 4 px
                    // distance), from outside the bar inward, the run of the bar's face between the two curves.
                    if glass {
                        let (cx, cy) = (((bar.0 + 12.0) * s).floor() as i32, ((bar.1 + 12.0) * s).floor() as i32);
                        let face = f.at((col * s).floor() as i32, ((bar.1 + 2.0) * s).floor() as i32);
                        let start = (11.0 * s).ceil() as i32;
                        let (mut k, mut diag, mut entered) = (start, 0u32, false);
                        while k > 0 {
                            let p = f.at(cx - k, cy - k);
                            if near(p, face, TOL_GROUND) {
                                entered = true;
                                diag += 1;
                            } else if entered {
                                break;
                            }
                            k -= 1;
                        }
                        println!(
                            "CORNER compare bar {look} {pct}%: {diag} diagonal pixels of the bar's face between the two curves = {:.2} real pixels; straight above {} real pixels",
                            diag as f32 * std::f32::consts::SQRT_2,
                            even[1].1
                        );
                    }
                }
                // B4 whole pixels: the corner pill's own face left of its switch, above and below it (a column 10 px into
                // the switch: the straight part of its track), each walked both ways from 2 px inside the pill's edge; and
                // the switch's and the zoom button's top and bottom rows.
                if user == "lpseg" {
                    let z = rect_of(&r.ui, "MainWindow::lpzoom");
                    let run = |x: f32, y: f32, d: (i32, i32)| -> u32 {
                        let (x0, y0) = ((x * s).floor() as i32, (y * s).floor() as i32);
                        let face = f.at(x0, y0);
                        let mut n = 1;
                        for sign in [-1, 1] {
                            let (mut px, mut py) = (x0 + sign * d.0, y0 + sign * d.1);
                            while near(f.at(px, py), face, TOL_GROUND) && n < 200 {
                                n += 1;
                                px += sign * d.0;
                                py += sign * d.1;
                            }
                        }
                        n
                    };
                    let col = b.0 + 10.0;
                    let even = [("left", run(hb.0 + 2.0, b.1 + b.3 / 2.0, (1, 0))), ("above", run(col, hb.1 + 2.0, (0, 1))), ("below", run(col, hb.1 + hb.3 - 2.0, (0, 1)))];
                    let txt: Vec<String> = even.iter().map(|(n, v)| format!("{n} {v}")).collect();
                    let same = even.iter().all(|e| e.1 == even[0].1);
                    let (st, sb) = rows(&f, s, b, b.0 + 10.0);
                    let (zt, zb) = rows(&f, s, z, z.0 + 10.0);
                    println!(
                        "EVEN corner pill {look} {pct}%: {} real pixels of the pill's surface ({}); switch rows {st} to {sb}, zoom rows {zt} to {zb} ({}); pill at {:.2},{:.2} px, {:.2} x {:.2}",
                        txt.join(", "),
                        if same { "even" } else { "NOT EVEN" },
                        if (st, sb) == (zt, zb) { "level" } else { "NOT LEVEL" },
                        hb.0,
                        hb.1,
                        hb.2,
                        hb.3
                    );
                    if glass && !same {
                        failures.push(format!("corner pill {look} {pct}%: the pill's distances are not even: {}", txt.join(", ")));
                    }
                    if glass && (st, sb) != (zt, zb) {
                        failures.push(format!("corner pill {look} {pct}%: the switch's rows {st}-{sb} are not the zoom button's {zt}-{zb}"));
                    }
                }
                r.ui.hide().ok();
            }
        }
    }
}

/// Grid tiles with flat pictures: tile 4 unmarked, tile 3 flagged.
fn grid_items() -> slint::ModelRc<FilmItem> {
    let v: Vec<FilmItem> = (0..12)
        .map(|idx| FilmItem {
            thumb: flat(120, 80, [110, 120, 136]),
            number: (idx + 1).to_string().into(),
            badge: "JPG".into(),
            valid: true,
            idx,
            flag: idx == 3,
            ..Default::default()
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

fn badges(gpu: &Gpu, folder: &Path, failures: &mut Vec<String>) {
    for (glass, scale) in [(true, 1.0f32), (true, 1.5), (false, 1.0)] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        let pct = format!("{:.0}", scale * 100.0);
        let r = window(gpu, scale, glass, "grid");
        r.ui.set_raw_open(false);
        r.ui.set_grid_open(true);
        r.ui.set_grid_cols(3);
        r.ui.set_grid_items(grid_items());
        r.ui.set_grid_virtual_h(4.0 * 88.0 + 8.0);
        r.ui.set_grid_win_y(0.0);
        r.ui.set_grid_vp_y(0.0);
        let _ = settle(gpu, &r);
        let fta: Vec<Rect> = E::find_by_element_id(&r.ui, "GridThumb::fta")
            .filter(|e| e.size().width > 1.0)
            .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
            .collect();
        let tiles: Vec<Rect> = E::find_by_element_type_name(&r.ui, "GridThumb")
            .filter(|e| e.size().width > 1.0)
            .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
            .collect();
        for (tile, set) in [(4usize, false), (3, true)] {
            let tr = tiles[tile];
            // the pointer on the tile's picture (its badges show), then on its flag badge
            move_to(&r, tr.0 + tr.2 / 2.0, tr.1 + tr.3 - 14.0);
            let rest = settle(gpu, &r);
            // the flag badge: the one inside this tile, read again now that the tile is hot (it steps by visibility)
            let fb = E::find_by_element_id(&r.ui, "GridThumb::fta")
                .filter(|e| e.size().width > 1.0)
                .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
                .find(|b| b.0 > tr.0 && b.0 < tr.0 + tr.2 && b.1 > tr.1 && b.1 < tr.1 + tr.3)
                .unwrap_or(fta[tile]);
            move_to(&r, fb.0 + fb.2 / 2.0, fb.1 + fb.3 / 2.0);
            let _ = settle(gpu, &r);
            move_to(&r, fb.0 + fb.2 / 2.0 + 0.25, fb.1 + fb.3 / 2.0);
            let hov = settle(gpu, &r);
            let s = scale;
            let (fx, ox, y) = (((fb.0 + 1.5) * s).floor() as i32, (fb.0 * s).floor() as i32, ((fb.1 + fb.3 / 2.0) * s).floor() as i32);
            let hover = r.ui.global::<Theme>().get_hover();
            let (face0, face1) = (rest.at(fx, y), hov.at(fx, y));
            let (rim0, rim1) = (rest.at(ox, y), hov.at(ox, y));
            let want = if glass && !set { over(hover, face0) } else { face0 };
            let what = if set { "set" } else { "not set" };
            println!("BADGE {look} {pct}% flag {what}: face {face0:?} -> {face1:?} (want {want:?}); outline {rim0:?} -> {rim1:?}");
            if !near(face1, want, TOL) {
                failures.push(format!("badge {look} {pct}% flag {what}: the face under the pointer is {face1:?}, want {want:?} (rest {face0:?})"));
            }
            if !near(rim1, rim0, TOL_GROUND) {
                failures.push(format!("badge {look} {pct}% flag {what}: the outline changed {rim0:?} -> {rim1:?}"));
            }
            if !set {
                rest.crop(tr, s, 6.0, folder, &format!("tile-off-{look}-{pct}"));
                hov.crop(tr, s, 6.0, folder, &format!("tile-badge-{look}-{pct}"));
            }
        }
        r.ui.hide().ok();
    }
}

pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    switch(gpu, folder, &mut failures);
    badges(gpu, folder, &mut failures);
    failures
}

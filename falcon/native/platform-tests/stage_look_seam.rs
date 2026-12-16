//! B4 seam (19 November 2026; `agent_scratch/b4pill/MESSAGE-seam.md`; the owner, on a tile's blue frame with its four
//! corners circled: "what are these gaps in the corners", then "fix both looks"): measured on the drawn pixels of the
//! REAL main window (`FALCON_LOOK_SEAM=<folder>`), at 100, 125, 150, 175 and 200 %, in legacy blur and in the new
//! glass (the grid dock and the filmstrip on the soft edge, `stage-under-on`; the Review panel on its glass, its slot
//! planned over a flat stand-in), generated flat pictures only.
//!
//! The three tile kinds that draw a frame round a picture: the grid dock's (`GridThumb`), the filmstrip's (`FilmThumb`)
//! and the Review panel's (`SelTile`), each with the CURRENT frame (photo 4), the SELECTED frame (photo 2) and the
//! REJECTED frame (photo 6; photo 1 in the Review panel, which shows six tiles); the pictures are one flat colour that fills the tile; the pointer is away.
//!
//! The Review tile's picture box is measured as drawn (`SelTile::imgbox`, on whole real pixels): the tile's own top
//! lies between pixels in most rows, and a corner placed from it misses the box's by up to half a real pixel, which at
//! 100 % puts the arc's samples of the one-pixel selected frame on its outer edge.
//!
//! THE CHECK, at each corner of a framed tile that no badge stands in (bottom-left; top-right without a mark badge; the Review tile's bottom-right): down the 45-degree line from the corner's centre (the centre of
//! its rounded corner) outward into the frame's band, and along the arc of the frame's inner edge (every 3 degrees,
//! half a real pixel inside it, on it, and up to half a real pixel into the band: a band one real pixel wide is its
//! own outer edge, the frame against the outside, and is left out there), every pixel is the frame's colour as drawn
//! (its token over the tile's opaque ground `Theme.block` with legacy blur, the opaque token on the glass side), the
//! picture's colour (sampled 2.5 px inside the band at the middle of the left side, and deeper in: the Review tile's
//! reject glow tints it near the frame, so any shade between the two is the picture's), or a blend of THOSE TWO ONLY (within 8 levels of the straight line
//! between them): no pixel shows the ground between them (the seam). The one frame kept as it is by the main
//! session's answer (`ANSWER-B4-seam.md`, A: the grid's and the filmstrip's see-through reject frame on the glass
//! side, measured against the colour sampled in its band) is reported and not failed.
//!
//! FALSIFIER (grid.slint, filmstrip.slint): the picture clipped inside the frame again (`clipbox`'s border back to the
//! frame's width, the tile's box drawing the frame, `frameover` off): a blend with the ground at every corner.
//!
//! It writes the top-left corner of the grid's current and selected tile (16 px square, from 4 px outside the tile) to
//! the folder as raw RGBA (`seam-<frame>-<look>-<pct>.rgba`, `.size`) for the main session to look at.

use super::*;
use falcon_ui::{GlassSlot, SelTileRow};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
/// The picture: one flat colour, far from the frames' and the ground's.
const PIC: [u8; 3] = [200, 170, 90];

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
}

/// How far `p` lies from the straight line between `a` and `b` (largest channel, in levels).
fn off_blend(p: Px, a: Px, b: Px) -> f32 {
    let (p, a, b) = (p.map(f32::from), a.map(f32::from), b.map(f32::from));
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let dd = d.iter().map(|v| v * v).sum::<f32>().max(1.0);
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1] + (p[2] - a[2]) * d[2]) / dd).clamp(0.0, 1.0);
    (0..3).map(|k| (p[k] - (a[k] + t * d[k])).abs()).fold(0.0, f32::max)
}

fn items(n: i32) -> Vec<FilmItem> {
    (0..n)
        .map(|idx| FilmItem {
            thumb: flat(120, 80, PIC),
            number: (idx + 1).to_string().into(),
            badge: "JPG".into(),
            valid: true,
            idx,
            selected: idx == 2,
            reject: idx == 6 || idx == 1, // photo 1: the Review panel shows six tiles
            current: idx == 4,
            ..Default::default()
        })
        .collect()
}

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

/// The window with the three kinds' tiles shown: the grid dock, the filmstrip and the Review panel.
fn window(gpu: &Gpu, scale: f32, glass: bool, review: bool) -> Rig {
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
    ui.set_cur_idx(4);
    ui.set_film(slint::ModelRc::new(slint::VecModel::from(items(12))));
    ui.set_film_visible(true);
    ui.set_film_offset_px(40.0);
    ui.set_grid_open(!review);
    ui.set_grid_cols(3);
    ui.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items(12))));
    ui.set_grid_virtual_h(4.0 * 88.0 + 8.0);
    ui.set_grid_win_y(0.0);
    ui.set_grid_vp_y(0.0);
    let it = items(8);
    let rows: Vec<SelTileRow> = (0..4).map(|k| SelTileRow { a: it[2 * k].clone(), b: it[2 * k + 1].clone(), has_b: true }).collect();
    ui.set_sel_open(review);
    super::stage_look_review::whole_list(ui, slint::ModelRc::new(slint::VecModel::from(rows)));
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(700.0, 450.0) });
    let _ = settle(gpu, &r);
    if glass && review {
        let g = glass_registry::report(ui, glass_registry::GlassId::Review).rect;
        glass_registry::set_slot(ui, glass_registry::GlassId::Review, GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 64, clip_h: 64, x: g.x, y: g.y, w: g.w, h: g.h, gen: 1 });
        let _ = settle(gpu, &r);
    }
    r
}

fn rects(ui: &MainWindow, kind: &str) -> Vec<Rect> {
    E::find_by_element_type_name(ui, kind)
        .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
        .filter(|r| r.2 > 1.0)
        .collect()
}

pub fn run(gpu: &Gpu, folder: &Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    for glass in [false, true] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in SCALES {
          let pct = format!("{:.0}", scale * 100.0);
          // the grid dock and the filmstrip in one window, the Review panel (which lies over the dock) in another
          for (review, kinds) in [(false, &[("GridThumb", 6.0f32), ("FilmThumb", 6.0)][..]), (true, &[("SelTile", 8.0f32)][..])] {
            let r = window(gpu, scale, glass, review);
            let f = settle(gpu, &r);
            let s = scale;
            for &(kind, radius) in kinds {
                let tiles = rects(&r.ui, kind);
                for (frame, idx, wf) in [("current", 4usize, 2.0f32), ("selected", 2, 1.0), ("rejected", if kind == "SelTile" { 1 } else { 6 }, 2.0)] {
                    let key = format!("{kind} {frame} {look} {pct}%");
                    let Some(&t0) = tiles.get(idx) else {
                        failures.push(format!("{key}: no tile {idx} ({} drawn)", tiles.len()));
                        continue;
                    };
                    // The Review tile's picture box as drawn (`imgbox`): at its place in the tile's column moved to the
                    // nearest whole real pixel, its height two thirds of its width to the nearest real pixel (since
                    // 4ad649b4, 22 November 2026, the corner audit's finding 6); the box whose top lies within a pixel of
                    // the tile's.
                    let t = if kind == "SelTile" {
                        let found = E::find_by_element_id(&r.ui, "SelTile::imgbox")
                            .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
                            .find(|b| (b.0 - t0.0).abs() < 1.0 && (b.1 - t0.1).abs() < 1.0);
                        let Some(b) = found else {
                            failures.push(format!("{key}: no picture box drawn in tile {idx}"));
                            continue;
                        };
                        b
                    } else {
                        t0
                    };
                    // The frame's colour as drawn: its token, over the tile's opaque ground (`Theme.block`) with legacy
                    // blur; on the glass side the opaque tokens as they are, and the see-through reject frame (the
                    // question's case) as sampled in its band.
                    let th = r.ui.global::<Theme>();
                    let token = match (frame, kind) {
                        ("current", _) => th.get_accent(),
                        ("selected", _) => th.get_border_select(),
                        (_, "SelTile") => th.get_danger(),
                        _ => th.get_danger_soft(),
                    };
                    let block = th.get_block();
                    let over = |c: slint::Color, g: slint::Color| -> Px {
                        let a = c.alpha() as f32 / 255.0;
                        [c.red(), c.green(), c.blue()].iter().zip([g.red(), g.green(), g.blue()]).map(|(&x, y)| (x as f32 * a + y as f32 * (1.0 - a)).round() as u8).collect::<Vec<_>>().try_into().unwrap()
                    };
                    let band = if !glass { over(token, block) } else if token.alpha() == 255 { [token.red(), token.green(), token.blue()] } else {
                        f.at(((t.0 + t.2 / 2.0) * s).floor() as i32, ((t.1 + wf / 2.0) * s).floor() as i32)
                    };
                    // the picture next to the frame (2.5 px inside the band: the Review tile's reject glow tints it there)
                    let pic = f.at(((t.0 + wf + 2.5) * s).floor() as i32, ((t.1 + t.3 * 0.55) * s).floor() as i32);
                    let mut worst: (f32, Px, &str) = (0.0, [0; 3], "");
                    let mut bad = 0;
                    // the picture deeper in (the Review tile's reject glow fades inward: any shade between the two is the
                    // picture's)
                    let pic2 = f.at(((t.0 + t.2 * 0.3) * s).floor() as i32, ((t.1 + t.3 * 0.55) * s).floor() as i32);
                    let mut check = |p: Px, at: &'static str| {
                        let d = off_blend(p, band, pic).min(off_blend(p, band, pic2)).min(off_blend(p, pic, pic2));
                        if d > 8.0 {
                            bad += 1;
                        }
                        if d > worst.0 {
                            worst = (d, p, at);
                        }
                    };
                    // The corners no badge stands in (a badge stands 4 px in, over the middle of a rounded corner): every
                    // tile's bottom-left; the top-right where no mark badge shows (the grid's and the filmstrip's, not on
                    // the rejected tile); the Review tile's bottom-right.
                    let corners: Vec<(f32, f32, f32, f32)> = [
                        ("tr", t.0 + t.2 - radius, t.1 + radius, 1.0f32, -1.0f32),
                        ("bl", t.0 + radius, t.1 + t.3 - radius, -1.0, 1.0),
                        ("br", t.0 + t.2 - radius, t.1 + t.3 - radius, 1.0, 1.0),
                    ]
                    .into_iter()
                    .filter(|c| match c.0 {
                        "bl" => true,
                        "tr" => kind != "SelTile" && frame != "rejected",
                        _ => kind == "SelTile",
                    })
                    .map(|c| (c.1, c.2, c.3, c.4))
                    .collect();
                    for (cx, cy, dx, dy) in corners {
                        // the 45-degree line from the corner's centre out to the band (radius less half the frame)
                        // (the band's outer half is the frame against the outside, not the seam: a thin band is left out
                        // half a real pixel short of its outer edge)
                        let reach = (radius - wf) * s + (wf * s / 2.0 - 0.5).clamp(0.0, 0.5);
                        let steps = (reach / std::f32::consts::SQRT_2).floor() as i32;
                        for k in 0..=steps {
                            let x = (cx * s + dx * k as f32).floor() as i32;
                            let y = (cy * s + dy * k as f32).floor() as i32;
                            check(f.at(x, y), "diagonal");
                        }
                        // the arc of the frame's inner edge, half a real pixel either side
                        let ri = (radius - wf) * s;
                        for deg in (0..=90).step_by(3) {
                            let a = (deg as f32).to_radians();
                            for dr in [-0.5f32, 0.0, (wf * s / 2.0 - 0.5).clamp(0.0, 0.5)] {
                                let x = (cx * s + dx * (ri + dr) * a.cos()).floor() as i32;
                                let y = (cy * s + dy * (ri + dr) * a.sin()).floor() as i32;
                                check(f.at(x, y), "arc");
                            }
                        }
                    }
                    let known = glass && frame == "rejected" && kind != "SelTile";
                    println!(
                        "SEAM {key}: {bad} pixel(s) off the frame-picture blend; worst {:.0} levels at {} ({:?}); frame {band:?}, picture {pic:?}{}",
                        worst.0,
                        worst.2,
                        worst.1,
                        if known { " (kept as it is: ANSWER-B4-seam.md A)" } else { "" }
                    );
                    if bad > 0 && !known {
                        failures.push(format!("{key}: {bad} pixel(s) of the ground between the frame and the picture (worst {:?}, {:.0} levels)", worst.1, worst.0));
                    }
                    if kind == "GridThumb" && frame != "rejected" && (pct == "100" || pct == "150") {
                        let (x0, y0) = (((t.0 - 4.0) * s).floor() as i32, ((t.1 - 4.0) * s).floor() as i32);
                        let n = (16.0 * s).ceil() as i32;
                        let mut out = Vec::with_capacity((n * n * 4) as usize);
                        for y in y0..y0 + n {
                            for x in x0..x0 + n {
                                let p = f.at(x, y);
                                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
                            }
                        }
                        std::fs::write(folder.join(format!("seam-{frame}-{look}-{pct}.rgba")), &out).expect("a picture");
                        std::fs::write(folder.join(format!("seam-{frame}-{look}-{pct}.size")), format!("{n} {n}")).expect("its size");
                    }
                }
            }
            r.ui.hide().ok();
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
          }
        }
    }
    failures
}

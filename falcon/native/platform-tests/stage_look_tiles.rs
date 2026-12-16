//! A9 (16 November 2026; AMENDMENT 2, the owner on the third test build: "every photo has this weird edge, remove it
//! unless it is special (like it is a reject)", then "the problem with your thumbnail edge thing is that it might make the
//! other photos seem slightly bigger than the active one"): THE THUMBNAILS' EMPTY SLOT ON THE SOFT EDGE, in the real main
//! window drawn offscreen by the patched renderer at 150 % (`FALCON_LOOK_EDGE=1`, the extra check "tiles"). Light
//! generated thumbnails (one of them portrait, so its cell has side bars) over a near-white photo, in the filmstrip and
//! in the grid dock (both on the glass side). The same frame drawn with no thumbnails at all is "the backdrop".
//! - At rest the tile's 2 px slot shows the backdrop untouched on all four sides (the slot's middle pixel, the middle of
//!   each side, within 2 of 255); a side within the selected tile's glow (its reach, 15 px) is that glow's and not read.
//! - The picture is where it was: the first screen pixel inside the slot is the picture's colour (within 8).
//! - The side bars of the portrait thumbnail are the fill over the backdrop, as before (within 3).
//! - Each frame that means something keeps its pixels: the current photo's accent, the reject frame (`danger-soft` over
//!   the side fill over the backdrop), the selection rim (over the side fill), at the slot's fully covered pixel, against
//!   the composite they had (within 3).
//! - Under the pointer the slot stays empty (within 2 of the backdrop) while the lift's shadow is drawn just outside.
//!
//! FALSIFIERS (run): the fill put back under the slot (`background: root.glass-side ? Theme.tile-side : Theme.block;` in
//! `FilmThumb`'s `content`): "tiles: at rest the slot is not the backdrop"; the shadow back on the whole tile
//! (`drop-shadow-color: root.shade;` there): "tiles: under the pointer the slot is not the backdrop".

use super::stage_look_edge::EdgeRun;
use super::*;
use i_slint_backend_testing::ElementHandle as E;

fn items(thumb: &Image, portrait: &Image, count: usize) -> Vec<FilmItem> {
    (0..count)
        .map(|i| FilmItem {
            thumb: if i == 2 { portrait.clone() } else { thumb.clone() },
            number: (i + 1).to_string().into(),
            badge: "JPG".into(),
            current: i == 4,
            reject: i == 6,
            selected: i == 8,
            valid: true,
            idx: i as i32,
            ..Default::default()
        })
        .collect()
}

fn flat(w: u32, h: u32, c: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for p in buf.make_mut_slice() {
        *p = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 };
    }
    Image::from_rgba8(buf)
}

pub fn run(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
    let mut failures = vec![];
    let (scale, phys) = (1.5f32, (1800u32, 1200u32));
    let s = f64::from(scale);
    let r = rig(gpu, scale, phys);
    edge.attach(&r.ui);
    let w = super::stage_look_c2::near_white();
    r.ui.set_photo(w.clone());
    r.ui.set_region_photo(w);
    let thumbc = [200u8, 215, 235];
    let thumb = flat(120, 80, thumbc);
    let portrait = flat(60, 90, thumbc);
    let st = State { name: "tiles", zoom: 1.0, grid: true, ..BASE };
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    // The backdrop of each host: the same frame with that host's thumbnails taken away (the other host's stay: the
    // grid's pictures show through the filmstrip's soft band).
    let film = || slint::ModelRc::new(slint::VecModel::from(items(&thumb, &portrait, 17)));
    let grid = || slint::ModelRc::new(slint::VecModel::from(items(&thumb, &portrait, 60)));
    let none = || slint::ModelRc::new(slint::VecModel::from(Vec::<FilmItem>::new()));
    r.ui.set_cur_idx(4);
    r.ui.set_film(none());
    r.ui.set_grid_items(grid());
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    let bare_film = super::stage_look_c2::settle(gpu, &r, edge);
    r.ui.set_film(film());
    r.ui.set_grid_items(none());
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    let bare_grid = super::stage_look_c2::settle(gpu, &r, edge);
    r.ui.set_grid_items(grid());
    r.ui.set_cur_idx(4);
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    let px = super::stage_look_c2::settle(gpu, &r, edge);
    if !r.ui.get_stage_under() {
        failures.push("tiles: the soft edge is not on".into());
        return failures;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_DUMP") {
        let o = std::path::PathBuf::from(o);
        std::fs::write(o.join("tiles-px.rgba"), &px).ok();
        std::fs::write(o.join("tiles-bare.rgba"), &bare_film).ok();
    }
    let at = |f: &[u8], x: i64, y: i64| -> [f64; 3] {
        let i = ((y as u32 * phys.0 + x as u32) * 4) as usize;
        [f64::from(f[i]), f64::from(f[i + 1]), f64::from(f[i + 2])]
    };
    let d = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
    let over = |c: [f64; 4], b: [f64; 3]| [0, 1, 2].map(|k| c[k] * c[3] + b[k] * (1.0 - c[3]));
    let theme = r.ui.global::<Theme>();
    let col = |c: slint::Color| [f64::from(c.red()), f64::from(c.green()), f64::from(c.blue()), f64::from(c.alpha()) / 255.0];
    let (accent, soft, white, fill) = (col(theme.get_accent()), col(theme.get_danger_soft()), col(theme.get_border_select()), col(theme.get_tile_side()));
    let tc = thumbc.map(f64::from);
    let acc3 = [accent[0], accent[1], accent[2]];
    // Each tile: its rectangle in screen px (a tile may start on a half screen pixel: the filmstrip's do, on y).
    let tiles = |name: &str| -> Vec<(f64, f64, f64, f64)> {
        E::find_by_element_id(&r.ui, name)
            .map(|e| {
                let (p, z) = (e.absolute_position(), e.size());
                (f64::from(p.x) * s, f64::from(p.y) * s, f64::from(z.width) * s, f64::from(z.height) * s)
            })
            // whole tiles only, clear of the filmstrip's band at the window's bottom (a grid tile there is half hidden)
            .filter(|t| t.0 > 4.0 && t.0 + t.2 < f64::from(phys.0) - 4.0 && t.1 > 4.0 && t.1 + t.3 < f64::from(phys.1) - 4.0 && t.2 > 20.0)
            .filter(|t| !name.starts_with("Grid") || t.1 + t.3 < f64::from(phys.1) - 220.0)
            .collect()
    };
    // The slot is the tile's outer 3 screen px (2 app px): the pixel wholly inside it, and the first pixel wholly inside
    // the picture, on the near (top, left) and the far (bottom, right) side.
    let near = |e: f64| ((e + 1.0).floor() as i64, (e + 3.0).ceil() as i64);
    let far = |e: f64| ((e - 2.5).floor() as i64, (e - 4.0).floor() as i64);
    let mut report = String::new();
    for host in ["FilmThumb::content", "GridThumb::content"] {
        let bare: &[u8] = if host.starts_with("Film") { &bare_film } else { &bare_grid };
        let list = tiles(host);
        // The selected tile's glow (`SlotShade`, a 9 px blur 2 px down, drawn up to 13 px round the tile) falls off over
        // its whole reach (the renderer's shadow, 17 November 2026), so its last levels lie across the gap on the next
        // tile's slot: a slot side within that reach of the selected tile is the glow's, not the tile's own, and is not
        // read. The selected tile is the one whose rim pixel is the selection's white over the fill.
        let glowing: Vec<(f64, f64, f64, f64)> = list
            .iter()
            .copied()
            .filter(|&(xf, yf, _, hf)| {
                let (x, y, h) = (xf.floor() as i64, yf.floor() as i64, hf.round() as i64);
                let g0 = at(&px, x, y + h / 2);
                d(g0, over(white, over(fill, at(bare, x, y + h / 2)))) <= 6.0 && d(g0, at(bare, x, y + h / 2)) > 10.0
            })
            .collect();
        let reach = (9.0 + 4.0 + 2.0) * s;
        let in_glow = |p: (i64, i64)| {
            glowing.iter().any(|&(gx, gy, gw, gh)| {
                let dx = (gx - p.0 as f64).max(p.0 as f64 - (gx + gw)).max(0.0);
                let dy = (gy - p.1 as f64).max(p.1 as f64 - (gy + gh)).max(0.0);
                (dx * dx + dy * dy).sqrt() <= reach && (dx > 0.0 || dy > 0.0)
            })
        };
        let mut glow_sides = 0;
        let (mut rest, mut worst_slot, mut worst_pic, mut bars) = (0, 0.0f64, 0.0f64, None);
        let mut frames = [None::<f64>; 3];
        for &(xf, yf, wf, hf) in &list {
            let (cx, cy) = ((xf + wf / 2.0) as i64, (yf + hf / 2.0) as i64);
            let (l, t, rr, b2) = (near(xf), near(yf), far(xf + wf), far(yf + hf));
            let sides = [((l.0, cy), (l.1, cy)), ((rr.0, cy), (rr.1, cy)), ((cx, t.0), (cx, t.1)), ((cx, b2.0), (cx, b2.1))];
            let (x, y, w, h) = (xf.floor() as i64, yf.floor() as i64, wf.round() as i64, hf.round() as i64);
            let mid = at(&px, x + w / 2, y + h / 2);
            let (sl, inner) = sides[0];
            let b = at(bare, sl.0, sl.1);
            let got = at(&px, sl.0, sl.1);
            let under = over(fill, b);
            if d(mid, tc) <= 8.0 && d(at(&px, inner.0, inner.1), tc) <= 8.0 && d(got, acc3) <= 3.0 {
                frames[0] = Some(d(got, acc3));
                continue;
            }
            if d(got, over(soft, under)) <= 6.0 && d(mid, tc) <= 8.0 {
                frames[1] = Some(d(got, over(soft, under)));
                continue;
            }
            // the selection rim is 1 px (1.5 screen px): its fully covered pixel is offset 0
            let g0 = at(&px, x, y + h / 2);
            if d(g0, over(white, over(fill, at(bare, x, y + h / 2)))) <= 6.0 && d(g0, at(bare, x, y + h / 2)) > 10.0 {
                frames[2] = Some(d(g0, over(white, over(fill, at(bare, x, y + h / 2)))));
                continue;
            }
            if d(mid, tc) > 8.0 || d(at(&px, x + w / 8, y + h / 2), tc) > 8.0 {
                // the portrait thumbnail: its side bars at the cell's left quarter
                let bx = x + w / 8;
                let bb = at(bare, bx, y + h / 2);
                if d(at(&px, bx, y + h / 2), over(fill, bb)) <= 3.0 {
                    bars = Some(d(at(&px, bx, y + h / 2), over(fill, bb)));
                }
                continue;
            }
            rest += 1;
            let tw = sides.iter().map(|(a, b2)| d(at(&px, a.0, a.1), at(bare, a.0, a.1)).max(d(at(&px, b2.0, b2.1), tc) * 0.0)).fold(0.0, f64::max);
            let tp = sides.iter().map(|(_, b2)| d(at(&px, b2.0, b2.1), tc)).fold(0.0, f64::max);
            if std::env::var_os("FALCON_LOOK_DUMP").is_some() && (tw > 2.0 || tp > 8.0) {
                println!("TILE {host} at ({x},{y}) {w}x{h}: sides {:?} / bare {:?} / inner {:?}", sides.map(|(a, _)| at(&px, a.0, a.1)), sides.map(|(a, _)| at(bare, a.0, a.1)), sides.map(|(_, b)| at(&px, b.0, b.1)));
            }
            for (sl, inner) in sides {
                if in_glow(sl) {
                    glow_sides += 1;
                } else {
                    worst_slot = worst_slot.max(d(at(&px, sl.0, sl.1), at(bare, sl.0, sl.1)));
                }
                worst_pic = worst_pic.max(d(at(&px, inner.0, inner.1), tc));
            }
        }
        let _ = std::fmt::Write::write_fmt(
            &mut report,
            format_args!(
                "TILES @1.5 {host}: {} tiles, {rest} at rest: their slot against the backdrop within {worst_slot:.0} of 255 ({glow_sides} sides in the selected tile's glow not read), the picture's first pixel within {worst_pic:.0}; the portrait's side bars {bars:?}; frames (accent, reject, selection) {frames:?}\n",
                list.len()
            ),
        );
        if rest < 4 || worst_slot > 2.0 {
            failures.push(format!("tiles: at rest the slot is not the backdrop ({host}: {rest} tiles, {worst_slot:.0} of 255 off)"));
        }
        if worst_pic > 8.0 {
            failures.push(format!("tiles: the picture does not start where it did ({host}: {worst_pic:.0} of 255 off)"));
        }
        if bars.is_none() {
            failures.push(format!("tiles: the portrait thumbnail's side bars are not the fill over the backdrop ({host})"));
        }
        if host == "FilmThumb::content" && frames.iter().any(Option::is_none) {
            failures.push(format!("tiles: a frame that means something is not drawn as before ({host}: {frames:?})"));
        }
    }
    // Under the pointer: a filmstrip tile and a grid tile at rest (three to the right of the current photo's).
    for (host, bare) in [("FilmThumb::content", &bare_film), ("GridThumb::content", &bare_grid)] {
        let list = tiles(host);
        let cur = list.iter().position(|t| d(at(&px, near(t.0).0, (t.1 + t.3 / 2.0) as i64), acc3) <= 3.0);
        let Some(&(xf, yf, wf, hf)) = cur.and_then(|i| list.get(i + 3)) else {
            failures.push(format!("tiles: no tile to hover ({host})"));
            continue;
        };
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(((xf + wf / 2.0) / s) as f32, ((yf + hf / 2.0) / s) as f32),
        });
        let hov = super::stage_look_c2::settle(gpu, &r, edge);
        let (cx, cy) = ((xf + wf / 2.0) as i64, (yf + hf / 2.0) as i64);
        let (l, t, rr, b2) = (near(xf), near(yf), far(xf + wf), far(yf + hf));
        let mut slot = 0.0f64;
        for (sx, sy) in [(l.0, cy), (rr.0, cy), (cx, t.0), (cx, b2.0)] {
            slot = slot.max(d(at(&hov, sx, sy), at(bare, sx, sy)));
        }
        // the shadow just outside the tile (3 px right and 4 px below), against the same frame with no pointer
        let outside = [((xf + wf) as i64 + 3, cy), (cx, (yf + hf) as i64 + 4)];
        let shade = outside.iter().map(|&(x, y)| at(&px, x, y)[1] - at(&hov, x, y)[1]).fold(0.0, f64::max);
        let _ = std::fmt::Write::write_fmt(&mut report, format_args!("TILES @1.5 {host} under the pointer: the slot against the backdrop within {slot:.0} of 255; just outside the tile the lift's shadow darkens it by {shade:.0} of 255
"));
        if slot > 2.0 {
            failures.push(format!("tiles: under the pointer the slot is not the backdrop ({host}: {slot:.0} of 255 off)"));
        }
        if shade < 3.0 {
            failures.push(format!("tiles: under the pointer the lift's shadow is not drawn round the tile ({host}: {shade:.0})"));
        }
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(600.0, 300.0) });
    }
    print!("{report}");
    r.ui.hide().ok();
    failures
}

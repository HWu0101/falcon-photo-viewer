//! B3 (18 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-switch-picks-library-dots.md`): the
//! Photo | Library switch's icons and the photo view's Library button's icon, measured on the drawn pixels
//! (`FALCON_LOOK_SWITCH=<folder>`). Each frame is drawn twice, the second time with the icons' colours (`Theme.icon`,
//! `Theme.icon-glass`, `Theme.accent`) changed to magenta. A pixel's COVERAGE by the icon is the difference between the
//! two, over the difference of the two colours themselves (the blend is linear in coverage, so the ground under the icon
//! cancels out): 0 outside the icon, 1 where it is fully drawn, a fraction on a soft edge. Every length below is in
//! device (real) pixels, read from the coverage, so a soft edge counts by how much of its pixel it covers, as the eye
//! sees it.
//!
//! THE LIBRARY ICON (the owner's sketch: a thin rounded frame and 4 x 2 squares of 2 px, 2 px apart, 3 px inside the
//! frame; glyphs.slint, `LibraryViewGlyph`). In both looks at 100, 125, 150, 175 and 200 %, in the switch (the real
//! window with the Library chosen, and the switch alone in both states) and in the photo view's Library button:
//! - the eight squares are IDENTICAL (the same pixels with the same coverage, to 0.04);
//! - each square is the sketch's 2 px at that scale, across and down, and every gap between neighbours, across and down,
//!   equals the square (both to 0.08 px; at 125 and 175 % the square is 2.5 and 3.5 px, so the gap is read from the
//!   squares' centres: the period is twice the square);
//! - the group is centred in the frame: the margins from the frame's inner edge to the squares are equal left and right,
//!   top and bottom (to 0.08 px);
//! - the icon is centred in its host (a cell of the switch; the Library button): its ink's rooms to the host's edges,
//!   by coverage, are equal left and right (to 0.08 px), and so are the rooms of the pixels it touches; top and bottom
//!   they are equal too, except at 150 %, where the room above is one real pixel less than the room below (the hosts
//!   are 40 real pixels tall there and the drawing is made for the middle of a real pixel: `Theme.view-y`);
//! - at 100, 150 and 200 % every square is sharp: each of its pixels fully drawn or not at all.
//!   FALSIFIERS (glyphs.slint, theme.slint, library_bar.slint): one square moved right by 2/3 px, a real pixel at 150 %
//!   (`M 4 8 L 6 8 L 6 10 L 4 10 Z` to `M 4.6667 8 L 6.6667 8 L 6.6667 10 L 4.6667 10 Z`: its gaps 2 and 4 there); the
//!   icons centred in the old halves (`x: (root.width / 2 - self.width) / 2` and `root.width / 2 + ...`: the rooms across
//!   unequal); `Theme.view-y` without its half pixel (`(host - box) / 2`: at 150 % the rooms down equal and the squares
//!   on half pixels, not sharp).
//!
//! THE PHOTO ICON, in the switch, both states: its ink is centred in its cell by coverage and by the pixels it touches
//! (down as the Library icon: at 150 % one real pixel less above than below),
//! and each of the frame's four lines is as sharp as it is drawn for that scale: as many fully drawn pixels across the
//! line as its width allows on its centre (`PHOTO_FULL`: 0 at 100 %, where the 1.4 px line lies across two pixels; 1 at
//! 125 %; 2 at 150, 175 and 200 %). FALSIFIER: `Theme.view-y` without its half pixel (at 150 % the frame's top and
//! bottom lines on a pixel's middle, one full pixel and two partial).
//!
//! It also writes to the folder, as raw RGBA, each look and scale's switch from the real window (`switch-<look>-<pct>`,
//! `.size`: the crop's width and height, then the track's x, y, width, height in it) and the real title bar in the
//! Library and in the photo view at 100 % and 150 % in both looks (`bar-<view>-<look>-<pct>`, `.size`: the frame's
//! width and height, then the title bar's centre group, `hudrow`). Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use i_slint_backend_testing::ElementHandle as E;

mod fx {
    slint::slint! {
        import "../assets/fonts/Inter-Regular.ttf";
        import { Theme } from "../ui/theme.slint";
        import { ViewSwitch } from "../ui/library_bar.slint";
        export { Theme }
        export component Oracle inherits Window {
            background: #1c1c1c;
            default-font-family: "Inter";
            in property <bool> library: true;
            in property <bool> glass: false;
            in property <length> cell-width: 34px;
            out property <length> cell: sw.cell;
            out property <length> gap: sw.gap;
            out property <length> track-h: sw.height;
            sw := ViewSwitch { x: 8px; y: 8px; library: root.library; glass: root.glass; cell-width: root.cell-width; }
        }
    }
}

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
/// The cell's width in app px the switch alone is drawn with (the window's default, `view-cell`).
const CELL: f32 = 34.0;
/// The room below an icon less the room above, in real pixels, by scale: one at 150 % (`Theme.view-y`), else none.
fn down(scale: f32) -> f32 {
    if scale == 1.5 { 1.0 } else { 0.0 }
}
/// The photo frame's fully drawn pixels across each of its lines, by scale (see the module's comment).
const PHOTO_FULL: [usize; 5] = [0, 1, 2, 2, 2];
const MARK: slint::Color = slint::Color::from_argb_u8(0xff, 0xff, 0x00, 0xff);
const ICON: [u8; 3] = [0xe8, 0xe8, 0xe8];
const ICON_GLASS: [u8; 3] = [0xf7, 0xf7, 0xf7];
const ACCENT: [u8; 3] = [0x3f, 0x8c, 0xff];
/// Tolerances: lengths in device px, coverage in its own unit.
const LEN: f32 = 0.08;
const SAME: f32 = 0.04;

/// (x, y, width, height) in device pixels.
type Rect = (f32, f32, f32, f32);

fn device(e: &E, s: f32) -> Rect {
    let (p, z) = (e.absolute_position(), e.size());
    (p.x * s, p.y * s, z.width * s, z.height * s)
}

fn whole(v: f32) -> bool {
    (v - v.round()).abs() < 1e-3
}

/// The ink's rooms in `host` by the pixels it touches: left, right, top, bottom; `None` when no pixel differs.
fn rooms(a: &[u8], b: &[u8], w: u32, host: Rect) -> Option<[f32; 4]> {
    let (x0, y0) = (host.0.floor().max(0.0) as u32, host.1.floor().max(0.0) as u32);
    let (x1, y1) = ((host.0 + host.2).ceil() as u32, (host.1 + host.3).ceil() as u32);
    let (mut lo, mut hi) = ((u32::MAX, u32::MAX), (0u32, 0u32));
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            if (0..4).any(|c| a[i + c].abs_diff(b[i + c]) >= 2) {
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
        }
    }
    (lo.0 != u32::MAX).then(|| {
        [lo.0 as f32 - host.0, host.0 + host.2 - (hi.0 + 1) as f32, lo.1 as f32 - host.1, host.1 + host.3 - (hi.1 + 1) as f32]
    })
}

/// The icon's coverage over its host (which lies on whole pixels), row by row from the host's top-left pixel.
struct Cov {
    w: usize,
    h: usize,
    c: Vec<f32>,
}

impl Cov {
    fn new(a: &[u8], b: &[u8], fw: u32, host: Rect, tint: [u8; 3]) -> Cov {
        let full: f32 = (0..3).map(|c| (tint[c] as f32 - [MARK.red(), MARK.green(), MARK.blue()][c] as f32).abs()).sum();
        let (x0, y0) = (host.0.round() as usize, host.1.round() as usize);
        let (w, h) = (host.2.round() as usize, host.3.round() as usize);
        let mut c = Vec::with_capacity(w * h);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = (y * fw as usize + x) * 4;
                let d: f32 = (0..3).map(|k| a[i + k].abs_diff(b[i + k]) as f32).sum();
                c.push((d / full).min(1.0));
            }
        }
        Cov { w, h, c }
    }
    fn at(&self, x: usize, y: usize) -> f32 {
        self.c[y * self.w + x]
    }
    /// The first run of ink along row `y` from the left and the last from the right: (outer, inner) edges of each, and
    /// the run's coverages.
    fn row_ends(&self, y: usize) -> Option<(Run, Run)> {
        let line: Vec<f32> = (0..self.w).map(|x| self.at(x, y)).collect();
        ends(&line)
    }
    fn col_ends(&self, x: usize) -> Option<(Run, Run)> {
        let line: Vec<f32> = (0..self.h).map(|y| self.at(x, y)).collect();
        ends(&line)
    }
}

/// A run of ink across a line of the frame: its outer and inner edge (px from the host's edge it starts at) and the
/// coverage of its pixels.
#[derive(Debug, Clone)]
struct Run {
    outer: f32,
    inner: f32,
    cov: Vec<f32>,
}

const INK: f32 = 0.02;

fn ends(line: &[f32]) -> Option<(Run, Run)> {
    let first = line.iter().position(|&v| v > INK)?;
    let mut last = first;
    while last + 1 < line.len() && line[last + 1] > INK {
        last += 1;
    }
    let lead = Run { outer: first as f32 + 1.0 - line[first], inner: last as f32 + line[last], cov: line[first..=last].to_vec() };
    let end = line.iter().rposition(|&v| v > INK)?;
    let mut start = end;
    while start > 0 && line[start - 1] > INK {
        start -= 1;
    }
    let trail = Run { outer: end as f32 + line[end], inner: start as f32 + 1.0 - line[start], cov: line[start..=end].to_vec() };
    Some((lead, trail))
}

/// One square of the Library icon: its pixel box (x0, y0, w, h), its coverage there, its centre and size.
struct Square {
    bx: (usize, usize, usize, usize),
    grid: Vec<f32>,
    cx: f32,
    cy: f32,
    qx: f32,
    qy: f32,
}

/// The connected pieces of ink (4-connected, coverage over `INK`), each as its pixels.
fn pieces(cov: &Cov) -> Vec<Vec<(usize, usize)>> {
    let mut seen = vec![false; cov.w * cov.h];
    let mut out = vec![];
    for y in 0..cov.h {
        for x in 0..cov.w {
            if seen[y * cov.w + x] || cov.at(x, y) <= INK {
                continue;
            }
            let mut stack = vec![(x, y)];
            seen[y * cov.w + x] = true;
            let mut px = vec![];
            while let Some((u, v)) = stack.pop() {
                px.push((u, v));
                let mut push = |p: usize, q: usize| {
                    if !seen[q * cov.w + p] && cov.at(p, q) > INK {
                        seen[q * cov.w + p] = true;
                        stack.push((p, q));
                    }
                };
                if u > 0 {
                    push(u - 1, v);
                }
                if u + 1 < cov.w {
                    push(u + 1, v);
                }
                if v > 0 {
                    push(u, v - 1);
                }
                if v + 1 < cov.h {
                    push(u, v + 1);
                }
            }
            out.push(px);
        }
    }
    out
}

fn bbox(px: &[(usize, usize)]) -> (usize, usize, usize, usize) {
    let (x0, y0) = (px.iter().map(|p| p.0).min().unwrap(), px.iter().map(|p| p.1).min().unwrap());
    let (x1, y1) = (px.iter().map(|p| p.0).max().unwrap(), px.iter().map(|p| p.1).max().unwrap());
    (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
}

/// What the Library icon measures in its host.
struct Lib {
    q: (f32, f32),
    gaps_x: Vec<f32>,
    gaps_y: Vec<f32>,
    same: f32,
    margins: [f32; 4],
    outer: [f32; 4],
    inner: [f32; 4],
    rooms: [f32; 4],
    sharp: bool,
    squares: Vec<(f32, f32)>,
}

fn library(cov: &Cov) -> Result<Lib, String> {
    let mut ps = pieces(cov);
    ps.sort_by_key(|p| {
        let b = bbox(p);
        std::cmp::Reverse(b.2 * b.3)
    });
    if ps.len() != 9 {
        return Err(format!("{} pieces of ink, not the frame and 8 squares", ps.len()));
    }
    let mut sq: Vec<Square> = ps[1..]
        .iter()
        .map(|p| {
            let bx = bbox(p);
            let grid: Vec<f32> = (0..bx.3).flat_map(|j| (0..bx.2).map(move |i| (i, j))).map(|(i, j)| cov.at(bx.0 + i, bx.1 + j)).collect();
            let area: f32 = grid.iter().sum();
            let (mut sx, mut sy) = (0.0, 0.0);
            for j in 0..bx.3 {
                for i in 0..bx.2 {
                    let v = grid[j * bx.2 + i];
                    sx += v * (bx.0 + i) as f32;
                    sy += v * (bx.1 + j) as f32;
                }
            }
            let qx = (0..bx.3).map(|j| (0..bx.2).map(|i| grid[j * bx.2 + i]).sum::<f32>()).fold(0.0, f32::max);
            let qy = (0..bx.2).map(|i| (0..bx.3).map(|j| grid[j * bx.2 + i]).sum::<f32>()).fold(0.0, f32::max);
            Square { bx, grid, cx: sx / area + 0.5, cy: sy / area + 0.5, qx, qy }
        })
        .collect();
    sq.sort_by(|a, b| a.cy.partial_cmp(&b.cy).unwrap());
    let (top, bot) = sq.split_at_mut(4);
    top.sort_by(|a, b| a.cx.partial_cmp(&b.cx).unwrap());
    bot.sort_by(|a, b| a.cx.partial_cmp(&b.cx).unwrap());
    // 1.0 (the whole unit) where two squares do not even cover the same number of pixels.
    let mut same = 0.0f32;
    for s in &sq[1..] {
        if (s.bx.2, s.bx.3) != (sq[0].bx.2, sq[0].bx.3) {
            same = 1.0;
            continue;
        }
        for (u, v) in s.grid.iter().zip(&sq[0].grid) {
            same = same.max((u - v).abs());
        }
    }
    let q = (sq.iter().map(|s| s.qx).sum::<f32>() / 8.0, sq.iter().map(|s| s.qy).sum::<f32>() / 8.0);
    let mut gaps_x = vec![];
    for row in [&sq[0..4], &sq[4..8]] {
        for p in row.windows(2) {
            gaps_x.push(p[1].cx - p[0].cx - (p[0].qx + p[1].qx) / 2.0);
        }
    }
    let gaps_y: Vec<f32> = (0..4).map(|i| sq[4 + i].cy - sq[i].cy - (sq[i].qy + sq[4 + i].qy) / 2.0).collect();
    let gl = sq.iter().map(|s| s.cx - s.qx / 2.0).fold(f32::MAX, f32::min);
    let gr = sq.iter().map(|s| s.cx + s.qx / 2.0).fold(f32::MIN, f32::max);
    let gt = sq.iter().map(|s| s.cy - s.qy / 2.0).fold(f32::MAX, f32::min);
    let gb = sq.iter().map(|s| s.cy + s.qy / 2.0).fold(f32::MIN, f32::max);
    // The frame's sides, read where no square is: the row halfway between the two rows of squares, the column halfway
    // between the second and the third square.
    let my = ((sq[0].cy + sq[0].qy / 2.0 + sq[4].cy - sq[4].qy / 2.0) / 2.0).floor() as usize;
    let mx = ((sq[1].cx + sq[1].qx / 2.0 + sq[2].cx - sq[2].qx / 2.0) / 2.0).floor() as usize;
    let (l, r) = cov.row_ends(my).ok_or("no frame across")?;
    let (t, b) = cov.col_ends(mx).ok_or("no frame down")?;
    let sharp = sq.iter().all(|s| s.grid.iter().all(|&v| !(0.03..=0.97).contains(&v)));
    Ok(Lib {
        q,
        gaps_x,
        gaps_y,
        same,
        margins: [gl - l.inner, r.inner - gr, gt - t.inner, b.inner - gb],
        outer: [l.outer, r.outer, t.outer, b.outer],
        inner: [l.inner, r.inner, t.inner, b.inner],
        rooms: [l.outer, cov.w as f32 - r.outer, t.outer, cov.h as f32 - b.outer],
        sharp,
        squares: sq.iter().map(|s| (s.cx - s.qx / 2.0, s.cy - s.qy / 2.0)).collect(),
    })
}

fn f2(v: &[f32]) -> String {
    v.iter().map(|x| format!("{x:.2}")).collect::<Vec<_>>().join(" ")
}

/// One measured Library icon: a line for the report, and its failures.
fn judge_library(key: &str, scale: f32, cov: &Cov, lines: &mut Vec<String>, failures: &mut Vec<String>) {
    let m = match library(cov) {
        Ok(m) => m,
        Err(e) => {
            failures.push(format!("{key}: {e}"));
            return;
        }
    };
    let want = 2.0 * scale;
    let mut bad = vec![];
    if m.same > SAME {
        bad.push(format!("the squares differ by {:.3}", m.same));
    }
    if (m.q.0 - want).abs() > LEN || (m.q.1 - want).abs() > LEN {
        bad.push(format!("the square is {:.2} x {:.2}, not {want:.2}", m.q.0, m.q.1));
    }
    if m.gaps_x.iter().chain(&m.gaps_y).any(|g| (g - m.q.0).abs() > LEN) {
        bad.push(format!("gaps across {} down {} are not the square {:.2}", f2(&m.gaps_x), f2(&m.gaps_y), m.q.0));
    }
    let [ml, mr, mt, mb] = m.margins;
    if (ml - mr).abs() > LEN || (mt - mb).abs() > LEN {
        bad.push(format!("margins {}", f2(&m.margins)));
    }
    let [rl, rr, rt, rb] = m.rooms;
    if (rl - rr).abs() > LEN || (rb - rt - down(scale)).abs() > LEN {
        bad.push(format!("rooms {}", f2(&m.rooms)));
    }
    let crisp = [1.0f32, 1.5, 2.0].contains(&scale);
    if crisp && !m.sharp {
        bad.push("a square is not sharp".into());
    }
    let size = |a: f32, b: f32| b - a;
    let l = format!(
        "LIB {key}: host {}x{}; square {:.2} x {:.2} (same to {:.3}{}); gaps across {} down {}; margins l r t b {}; frame outer {:.2} x {:.2}, inner {:.2} x {:.2}, line l r t b {}; rooms l r t b {}{}",
        cov.w,
        cov.h,
        m.q.0,
        m.q.1,
        m.same,
        if m.sharp { ", sharp" } else { "" },
        f2(&m.gaps_x),
        f2(&m.gaps_y),
        f2(&m.margins),
        size(m.outer[0], m.outer[1]),
        size(m.outer[2], m.outer[3]),
        size(m.inner[0], m.inner[1]),
        size(m.inner[2], m.inner[3]),
        f2(&[m.inner[0] - m.outer[0], m.outer[1] - m.inner[1], m.inner[2] - m.outer[2], m.outer[3] - m.inner[3]]),
        f2(&m.rooms),
        if bad.is_empty() { String::new() } else { format!("  <- {}", bad.join("; ")) }
    );
    println!("{l}");
    if std::env::var("FALCON_LOOK_SWITCH_PROFILE").as_deref() == Ok("1") {
        println!("SQUARES {key}: {:?}", m.squares);
    }
    lines.push(l);
    for b in bad {
        failures.push(format!("{key}: {b}"));
    }
}

/// One measured photo icon: centred by coverage and by the pixels it touches, its frame's lines as sharp as drawn.
fn judge_photo(key: &str, si: usize, scale: f32, cov: &Cov, px: Option<[f32; 4]>, lines: &mut Vec<String>, failures: &mut Vec<String>) {
    let ink: Vec<(usize, usize)> = (0..cov.h).flat_map(|y| (0..cov.w).map(move |x| (x, y))).filter(|&(x, y)| cov.at(x, y) > INK).collect();
    if ink.is_empty() {
        failures.push(format!("{key}: no ink"));
        return;
    }
    let b = bbox(&ink);
    let (my, mx) = (b.1 + b.3 / 2, b.0 + b.2 / 2);
    let (Some((l, r)), Some((t, bt))) = (cov.row_ends(my), cov.col_ends(mx)) else {
        failures.push(format!("{key}: no frame"));
        return;
    };
    let rooms = [l.outer, cov.w as f32 - r.outer, t.outer, cov.h as f32 - bt.outer];
    // Each line's own pixels: from the outer edge inwards, as many as the 1.4 px line (`Theme.icon-stroke`) can touch
    // (the mountain's line may run on from it inside the frame).
    let n = (1.4 * scale).ceil() as usize + 1;
    let own = |run: &Run, lead: bool| -> Vec<f32> {
        let k = run.cov.len().min(n);
        if lead { run.cov[..k].to_vec() } else { run.cov[run.cov.len() - k..].to_vec() }
    };
    let lines4 = [own(&l, true), own(&r, false), own(&t, true), own(&bt, false)];
    let full: Vec<usize> = lines4.iter().map(|c| c.iter().filter(|&&v| v >= 0.9).count()).collect();
    let mut bad = vec![];
    if (rooms[0] - rooms[1]).abs() > LEN || (rooms[3] - rooms[2] - down(scale)).abs() > LEN {
        bad.push(format!("rooms by coverage {}", f2(&rooms)));
    }
    match px {
        Some([pl, pr, pt, pb]) if (pl - pr).abs() < 1e-3 && (pb - pt - down(scale)).abs() < 1e-3 => {}
        other => bad.push(format!("rooms by pixels {other:?}")),
    }
    if full.iter().any(|&n| n != PHOTO_FULL[si]) {
        bad.push(format!("full pixels across the frame's lines {full:?}, not {} each", PHOTO_FULL[si]));
    }
    let l = format!(
        "PHOTO {key}: host {}x{}; rooms by coverage l r t b {}; by pixels {:?}; frame line l {} r {} t {} b {}{}",
        cov.w,
        cov.h,
        f2(&rooms),
        px.map(|p| f2(&p)),
        f2(&lines4[0]),
        f2(&lines4[1]),
        f2(&lines4[2]),
        f2(&lines4[3]),
        if bad.is_empty() { String::new() } else { format!("  <- {}", bad.join("; ")) }
    );
    println!("{l}");
    lines.push(l);
    for x in bad {
        failures.push(format!("{key}: {x}"));
    }
}

fn set_marks<T: Fn(slint::Color)>(icon: T, glass: impl Fn(slint::Color), accent: impl Fn(slint::Color), on: bool) {
    let c = |v: [u8; 3]| slint::Color::from_rgb_u8(v[0], v[1], v[2]);
    if on {
        icon(MARK);
        glass(MARK);
        accent(MARK);
    } else {
        icon(c(ICON));
        glass(c(ICON_GLASS));
        accent(c(ACCENT));
    }
}

/// The host must lie on whole pixels for its coverage to be read.
fn on_px(key: &str, host: Rect, failures: &mut Vec<String>) -> bool {
    let ok = whole(host.0) && whole(host.1) && whole(host.2) && whole(host.3);
    if !ok {
        failures.push(format!("{key}: the host {host:?} is not on whole pixels"));
    }
    ok
}

fn crop(px: &[u8], fw: u32, r: (u32, u32, u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity((r.2 * r.3 * 4) as usize);
    for y in r.1..r.1 + r.3 {
        let i = ((y * fw + r.0) * 4) as usize;
        out.extend_from_slice(&px[i..i + (r.2 * 4) as usize]);
    }
    out
}

/// The real main window: the switch in the Library, the Library button in the photo view, both looks, five scales.
fn real(gpu: &Gpu, edge: &EdgeRun, folder: &std::path::Path, lines: &mut Vec<String>, failures: &mut Vec<String>) {
    for (si, scale) in SCALES.into_iter().enumerate() {
        for glass in [false, true] {
            let look = if glass { "new-glass" } else { "legacy-blur" };
            let pct = format!("{:.0}", scale * 100.0);
            let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
            let r = rig(gpu, scale, phys);
            if glass {
                edge.attach(&r.ui);
            }
            let st = State { name: "switch", ..BASE };
            let draw = |marks: bool| -> Vec<u8> {
                let t = r.ui.global::<Theme>();
                set_marks(|c| t.set_icon(c), |c| t.set_icon_glass(c), |c| t.set_accent(c), marks);
                if glass {
                    let _ = r.draw_with(gpu, &st, Some((edge, true)));
                    super::stage_look_c2::settle(gpu, &r, edge)
                } else {
                    r.draw(gpu, &st)
                }
            };
            for library in [true, false] {
                r.ui.set_library_view(library);
                let (a, b) = (draw(false), draw(true));
                let _ = draw(false);
                if library {
                    let sw = E::find_by_element_type_name(&r.ui, "ViewSwitch").next().expect("the switch is mounted");
                    let h = device(&sw, scale);
                    // the cells: the hover wash's place (the Photo cell, not chosen) and the thumb's (the Library cell)
                    let half = device(&E::find_by_element_id(&r.ui, "ViewSwitch::wash").next().expect("the Photo cell"), scale);
                    let lib = device(&E::find_by_element_id(&r.ui, "ViewSwitch::thumb").next().expect("the Library cell"), scale);
                    let kp = format!("real {look} {pct}% switch photo (not chosen)");
                    let kl = format!("real {look} {pct}% switch library (chosen)");
                    if on_px(&kp, h, failures) && on_px(&kp, half, failures) && on_px(&kl, lib, failures) {
                        judge_photo(&kp, si, scale, &Cov::new(&a, &b, phys.0, half, if glass { ICON_GLASS } else { ICON }), rooms(&a, &b, phys.0, half), lines, failures);
                        judge_library(&kl, scale, &Cov::new(&a, &b, phys.0, lib, ACCENT), lines, failures);
                        check_px_rooms(&kl, scale, rooms(&a, &b, phys.0, lib), lines, failures);
                    }
                    // the switch for the pictures: its track and 4 real pixels around it
                    let m = (4.0 * scale).round() as u32;
                    let c = (h.0 as u32 - m, h.1 as u32 - m, h.2 as u32 + 2 * m, h.3 as u32 + 2 * m);
                    std::fs::create_dir_all(folder).expect("the pictures' folder");
                    std::fs::write(folder.join(format!("switch-{look}-{pct}.rgba")), crop(&a, phys.0, c)).expect("a picture");
                    std::fs::write(folder.join(format!("switch-{look}-{pct}.size")), format!("{} {} {m} {m} {} {}", c.2, c.3, h.2, h.3)).expect("its size");
                } else {
                    let g = E::find_by_element_type_name(&r.ui, "LibraryViewGlyph").next().expect("the Library button's icon");
                    let gr = device(&g, scale);
                    let (cx, cy) = (gr.0 + gr.2 / 2.0, gr.1 + gr.3 / 2.0);
                    let chip = E::find_by_element_type_name(&r.ui, "SectionChip")
                        .map(|e| device(&e, scale))
                        .find(|c| cx > c.0 && cx < c.0 + c.2 && cy > c.1 && cy < c.1 + c.3)
                        .expect("the Library button");
                    let key = format!("real {look} {pct}% button library (never lit)");
                    if on_px(&key, chip, failures) {
                        judge_library(&key, scale, &Cov::new(&a, &b, phys.0, chip, if glass { ICON_GLASS } else { ICON }), lines, failures);
                        check_px_rooms(&key, scale, rooms(&a, &b, phys.0, chip), lines, failures);
                    }
                }
            }
            r.ui.hide().ok();
        }
    }
}

/// The rooms of the pixels the icon touches, equal both ways (down: `down`'s difference).
fn check_px_rooms(key: &str, scale: f32, r: Option<[f32; 4]>, lines: &mut Vec<String>, failures: &mut Vec<String>) {
    match r {
        Some([l, rr, t, b]) if (l - rr).abs() < 1e-3 && (b - t - down(scale)).abs() < 1e-3 => lines.push(format!("PX {key}: {l} {rr} {t} {b}")),
        other => {
            println!("PX {key}: {other:?}  <- NOT CENTRED");
            failures.push(format!("{key}: rooms by pixels {other:?}"));
        }
    }
}

/// The switch alone at a whole real pixel, both states, both looks, five scales.
fn alone(gpu: &Gpu, lines: &mut Vec<String>, failures: &mut Vec<String>) {
    for (si, scale) in SCALES.into_iter().enumerate() {
        let phys = ((110.0 * scale) as u32, (50.0 * scale) as u32);
        for glass in [false, true] {
            for library in [false, true] {
                let look = if glass { "new-glass" } else { "legacy-blur" };
                let draw = |marks: bool| -> (Vec<u8>, (Rect, [Rect; 2])) {
                    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
                    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
                        let weak: Weak<dyn WindowAdapter> = weak.clone();
                        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
                    });
                    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
                    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    });
                    let ui = fx::Oracle::new().expect("the switch alone");
                    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
                    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale) });
                    let t = ui.global::<fx::Theme>();
                    t.set_device_scale(scale);
                    set_marks(|c| t.set_icon(c), |c| t.set_icon_glass(c), |c| t.set_accent(c), marks);
                    ui.set_library(library);
                    ui.set_cell_width(CELL);
                    ui.set_glass(glass);
                    ui.show().expect("shown offscreen");
                    let mut px = Vec::new();
                    for _ in 0..3 {
                        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
                        slint::platform::update_timers_and_animations();
                        adapter.renderer.render_to_texture(&target).expect("render");
                        px = read_rgba(gpu, &target);
                    }
                    // The macro's window carries no element debug info: the switch's box from its own numbers (at
                    // 8, 8 px; two cells and three gaps by its height), and its two cells'.
                    let (c, g, th) = (ui.get_cell() * scale, ui.get_gap() * scale, ui.get_track_h() * scale);
                    let h = (8.0 * scale, 8.0 * scale, 2.0 * c + 3.0 * g, th);
                    let cells = [(h.0 + g, h.1 + g, c, th - 2.0 * g), (h.0 + 2.0 * g + c, h.1 + g, c, th - 2.0 * g)];
                    ui.hide().ok();
                    (px, (h, cells))
                };
                let ((a, (h, cells)), (b, _)) = (draw(false), draw(true));
                let (half, lib) = (cells[0], cells[1]);
                let (ps, ls) = if library { ("not chosen", "chosen") } else { ("chosen", "not chosen") };
                // The icon that is not chosen is in the look's icon ink (library_bar.slint, `ViewSwitch`).
                let other = if glass { ICON_GLASS } else { ICON };
                let (pt, lt) = if library { (other, ACCENT) } else { (ACCENT, other) };
                let kp = format!("alone {look} {:.0}% switch photo ({ps})", scale * 100.0);
                let kl = format!("alone {look} {:.0}% switch library ({ls})", scale * 100.0);
                if on_px(&kp, h, failures) && on_px(&kp, half, failures) && on_px(&kl, lib, failures) {
                    judge_photo(&kp, si, scale, &Cov::new(&a, &b, phys.0, half, pt), rooms(&a, &b, phys.0, half), lines, failures);
                    judge_library(&kl, scale, &Cov::new(&a, &b, phys.0, lib, lt), lines, failures);
                    check_px_rooms(&kl, scale, rooms(&a, &b, phys.0, lib), lines, failures);
                }
            }
        }
    }
}

/// The pictures for the owner: the real title bar in the Library and in the photo view (see the module's comment).
fn pictures(gpu: &Gpu, edge: &EdgeRun, folder: &std::path::Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for scale in [1.0f32, 1.5] {
        for glass in [false, true] {
            for library in [true, false] {
                let look = if glass { "new-glass" } else { "legacy-blur" };
                let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
                let r = rig(gpu, scale, phys);
                if glass {
                    edge.attach(&r.ui);
                }
                r.ui.set_library_view(library);
                let st = State { name: "switch-pictures", ..BASE };
                let px = if glass {
                    let _ = r.draw_with(gpu, &st, Some((edge, true)));
                    super::stage_look_c2::settle(gpu, &r, edge)
                } else {
                    r.draw(gpu, &st)
                };
                let row = device(&E::find_by_element_id(&r.ui, "MainToolbar::hudrow").next().expect("the title bar's centre group"), scale);
                let name = format!("bar-{}-{look}-{:.0}", if library { "library" } else { "photo" }, scale * 100.0);
                std::fs::write(folder.join(format!("{name}.rgba")), &px).expect("a picture");
                std::fs::write(folder.join(format!("{name}.size")), format!("{} {} {} {} {} {}", phys.0, phys.1, row.0, row.1, row.2, row.3)).expect("its size");
                println!("PICTURE {name}: centre group at {row:?}");
                r.ui.hide().ok();
            }
        }
    }
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, folder: &std::path::Path) -> Vec<String> {
    pictures(gpu, edge, folder);
    let (mut lines, mut failures) = (vec![], vec![]);
    real(gpu, edge, folder, &mut lines, &mut failures);
    alone(gpu, &mut lines, &mut failures);
    println!("SUMMARY {} lines measured", lines.len());
    failures
}

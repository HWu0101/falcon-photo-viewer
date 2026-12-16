// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Falcon patch (FALCON-CHANGES.md, 16 November 2026; Falcon's rendering round, R3): SMALL SOLID PATHS DRAWN THE WAY
//! LETTERS ARE. A `Path` with plain-colour brushes whose box is at most [`MAX_SIDE`] physical pixels is outlined by zeno
//! (the area-coverage rasteriser the glyphs use: fill, or stroke with its width, ends, joins and miter limit) at its
//! exact sub-pixel place, kept as an alpha mask in an atlas, and drawn as one tinted quad on whole pixels through
//! femtovg's glyph route, instead of femtovg's tessellated path with its one-pixel fringe (which cannot draw thin round
//! ends, joins and notches exactly). Everything else (a gradient, a path under a transform other than a translation,
//! `anti-alias: false`, a bigger path) takes the path route as before.
//!
//! - The atlas: pages of [`PAGE`] x [`PAGE`] Gray8 (shelves, a pixel apart). A full page is RETIRED, not overwritten:
//!   its masks are forgotten, a fresh page takes their place, and the retired texture is deleted at the start of a later
//!   frame (after the flush), so quads already queued from it stay valid. The masks are re-made as they are drawn.
//! - The key: the path's commands relative to its own top-left corner, each part (fill and its rule; stroke and its
//!   width, ends, joins, miter limit) and the sub-pixel place in 64ths of a pixel, so one mask serves every place an
//!   icon is drawn at the same phase. Masks are rasterised [`SUPER`] times larger and averaged (zeno's arcs of under a
//!   pixel are coarse). A MITER JOIN sharper than a right angle is a bevel in zeno whatever the limit: a closed outline
//!   of straight lines (the rating star) is stroked here as the fill of its two offset outlines, mitred as SVG mitres;
//!   any other path with such a join takes the path route. Only a pure translation is accepted, so the scale is in the
//!   commands themselves.
//! - A path that changes every frame (an animation of its shape, or a slide through sub-pixel phases) must neither grow
//!   the atlas nor rasterise every frame: an element whose key changed on [`STREAK`] draws in a row takes the path route
//!   until it is drawn with the same key again. A frame in which a draw took the path route by this rule asks for one
//!   more frame ([`ExactPaths::streak_fell_back`]; the item renderer asks the window), so a shape that has come to rest
//!   is drawn by its mask in the next frame without waiting for an outside repaint; a frame with no such draw asks for
//!   nothing.
//! - Clipping, opacity and the composite operation apply as for text (femtovg's glyph commands take the scissor, the
//!   global alpha and the composite operation).
//! - Cleared with the canvas (`FemtoVGRenderer::reset_canvas`, the window's teardown) and when the scale factor changes.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use femtovg::zeno::{self, Command, Mask, Vector};
use femtovg::{Canvas, Color, ImageFlags, ImageId, Paint, PixelFormat, Renderer};

/// The largest path (physical px, either side, its stroke included) drawn this way.
pub(crate) const MAX_SIDE: f32 = 128.0;
/// An atlas page's side (Gray8: 1 MiB).
const PAGE: u32 = 1024;
/// Sub-pixel places in 64ths of a pixel (an icon is placed within 0.008 px of where it is laid out; glyphs' tenths would
/// leave it 0.05 px off, as much as the whole tolerance of its centring).
const STEPS: f32 = 64.0;
/// The mask is rasterised this many times larger and each block averaged: zeno flattens a round end or join of under a
/// pixel's radius coarsely (0.3 of a pixel's coverage off at an arrow's tip), 4 times larger it is exact to 0.02.
const SUPER: u32 = 4;
/// Draws in a row with a new key after which an element takes the path route.
const STREAK: u32 = 3;
/// THE ROW ICONS' SIGNAL (Falcon's rendering round, R4): a `Path` with ROUND joins whose `stroke-miter-limit` is this
/// value asks to be fitted to the pixel grid ([`fit`]). A miter limit means nothing to a round join, so on the path route,
/// and to every other reader, the value changes nothing. Falcon's `MenuGlyph` (`native/ui/glyphs.slint`, its
/// `fit-signal`) is the one component that sets it; the two constants must agree.
pub(crate) const FIT_MITER: f32 = -2.0;
/// The fitting's measures, in app px (multiplied by the scale factor): a straight axis-aligned stroke at least this long
/// keeps a crisp place across it; a square corner of a stroked line is rounded by this much on the line's centre; two
/// coordinates this close are the same line.
const FIT_LONG: f64 = 3.0;
const FIT_CORNER: f64 = 0.6;
const FIT_SHARE: f64 = 2e-3;

/// What [`ExactPaths::draw`] needs to fit a row icon: its line's width in device px (also for a filled part, which is
/// fitted as the line beside it is), the scale factor, and the element's centre in the commands' own space.
#[derive(Clone, Copy)]
pub(crate) struct Fit {
    pub width: f32,
    pub scale: f32,
    pub centre: (f32, f32),
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(true) };
    static STATS: Cell<Stats> = const { Cell::new(Stats { drawn: 0, rasterised: 0, fallbacks: 0, entries: 0, pages: 0, retired: 0 }) };
}

/// Counters for Falcon's tests: masks drawn and rasterised, draws sent to the path route by the streak rule, and the
/// atlas's live entries, pages and retired pages (as of the last draw or frame start).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub drawn: u64,
    pub rasterised: u64,
    pub fallbacks: u64,
    pub entries: usize,
    pub pages: usize,
    pub retired: usize,
}

/// Falcon: whether small solid paths are drawn as masks (on by default). For Falcon's tests (timings beside the path
/// route, the falsifier); the app never turns it off.
pub fn set_exact_paths(on: bool) {
    ON.with(|o| o.set(on));
}

/// Falcon: the counters since the last [`reset_exact_paths_stats`].
pub fn exact_paths_stats() -> Stats {
    STATS.with(Cell::get)
}

/// Falcon: zeroes the counters (the atlas's sizes are kept).
pub fn reset_exact_paths_stats() {
    STATS.with(|s| {
        let mut v = s.get();
        v.drawn = 0;
        v.rasterised = 0;
        v.fallbacks = 0;
        s.set(v);
    });
}

fn stat(f: impl FnOnce(&mut Stats)) {
    STATS.with(|s| {
        let mut v = s.get();
        f(&mut v);
        s.set(v);
    });
}

/// One part of a path: its fill or its stroke, each in its colour.
#[derive(Clone)]
pub(crate) enum Part {
    Fill { color: Color, even_odd: bool },
    Stroke { color: Color, width: f32, cap: zeno::Cap, join: zeno::Join, miter: f32 },
    /// A stroke made here (its outline, filled even-odd, in the path's own coordinates).
    Outline { color: Color, cmds: Vec<Command> },
}

#[derive(Clone, Copy)]
struct Entry {
    page: u64,
    id: ImageId,
    /// in the page (x, y, w, h); w == 0 for an empty mask
    rect: [u32; 4],
    /// the mask's offset from the path's whole-pixel base
    left: i32,
    top: i32,
}

struct Page {
    serial: u64,
    id: ImageId,
    x: u32,
    y: u32,
    shelf: u32,
}

#[derive(Clone, Copy)]
struct Track {
    key: u64,
    streak: u32,
    frame: u64,
}

/// The atlas and the per-element tracks of one renderer (one canvas).
#[derive(Default)]
pub(crate) struct ExactPaths {
    page: Option<Page>,
    serial: u64,
    retired: Vec<(ImageId, u64)>,
    entries: HashMap<u64, Entry>,
    tracks: HashMap<usize, Track>,
    frame: u64,
    scale: f32,
    /// A draw took the path route by the streak rule since [`ExactPaths::streak_fell_back`] last answered.
    fell_back: bool,
}

impl ExactPaths {
    /// Whether a draw took the path route by the streak rule since the last call (and forgets it). The item renderer
    /// asks right after a draw that returned false: true means that shape is drawn again in the next frame, by its mask
    /// if it has come to rest.
    pub(crate) fn streak_fell_back(&mut self) -> bool {
        std::mem::take(&mut self.fell_back)
    }

    /// The start of a frame: deletes the pages retired in earlier frames (their quads were flushed) and forgets elements
    /// not drawn for a while.
    pub(crate) fn begin_frame<R: Renderer>(&mut self, canvas: &mut Canvas<R>, scale: f32) {
        if scale != self.scale {
            self.scale = scale;
            self.clear();
        }
        self.frame += 1;
        let frame = self.frame;
        self.retired.retain(|&(id, at)| {
            if at < frame {
                canvas.delete_image(id);
                false
            } else {
                true
            }
        });
        if self.tracks.len() > 4096 {
            self.tracks.retain(|_, t| frame - t.frame < 120);
        }
        self.publish();
    }

    /// Deletes everything (the scale factor changed): the pages are retired and deleted at the next frame's start.
    pub(crate) fn clear(&mut self) {
        if let Some(p) = self.page.take() {
            self.retired.push((p.id, self.frame));
        }
        self.entries.clear();
        self.tracks.clear();
        self.publish();
    }

    /// Forgets everything without deleting (the canvas the images belonged to is gone).
    pub(crate) fn forget(&mut self) {
        self.page = None;
        self.retired.clear();
        self.entries.clear();
        self.tracks.clear();
        self.publish();
    }

    fn publish(&self) {
        let (e, p, r) = (self.entries.len(), usize::from(self.page.is_some()), self.retired.len());
        stat(|s| {
            s.entries = e;
            s.pages = p;
            s.retired = r;
        });
    }

    /// Draws the path `cmds` (physical px, in the canvas's current space) as masks. Returns false, having drawn nothing,
    /// when it is not one this draws (the caller takes the path route). `item` identifies the element (its address).
    /// With `fitting` (a row icon, see [`FIT_MITER`]) the commands are first fitted to the pixel grid at their true place.
    pub(crate) fn draw<R: Renderer>(&mut self, canvas: &mut Canvas<R>, item: usize, cmds: &[Command], parts: &[Part], fitting: Option<Fit>) -> bool {
        if !ON.with(Cell::get) || parts.is_empty() {
            return false;
        }
        let t = canvas.transform().0;
        if (t[0] - 1.0).abs() > 1e-5 || (t[3] - 1.0).abs() > 1e-5 || t[1].abs() > 1e-5 || t[2].abs() > 1e-5 {
            return false;
        }
        // A row icon: fitted in device space (the canvas's translation added first, then nothing left to add).
        let fitted;
        let (cmds, tx, ty) = match fitting {
            Some(f) => {
                let stroked = parts.iter().any(|p| matches!(p, Part::Stroke { .. }));
                fitted = fit(cmds, (t[4], t[5]), f, stroked);
                (&fitted[..], 0.0, 0.0)
            }
            None => (cmds, t[4], t[5]),
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in cmds {
            let pts: &[Vector] = match c {
                Command::MoveTo(p) | Command::LineTo(p) => std::slice::from_ref(p),
                Command::QuadTo(a, b) => &[*a, *b],
                Command::CurveTo(a, b, d) => &[*a, *b, *d],
                Command::Close => &[],
            };
            for p in pts {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
        }
        if x0 > x1 {
            return false;
        }
        // Miter joins sharper than a right angle: stroked here when every subpath is a closed outline of straight lines,
        // otherwise the path route (see the module's head).
        let mut parts_owned: Vec<Part> = Vec::new();
        for p in parts {
            if let Part::Stroke { color, width, join: zeno::Join::Miter, miter, .. } = p {
                if has_sharp_turn(cmds) {
                    match miter_outline(cmds, *width, *miter) {
                        Some(o) => {
                            parts_owned.push(Part::Outline { color: *color, cmds: o });
                            continue;
                        }
                        None => return false,
                    }
                }
            }
            parts_owned.push(p.clone());
        }
        let parts = &parts_owned[..];
        let reach = parts
            .iter()
            .map(|p| match p {
                Part::Fill { .. } | Part::Outline { .. } => 0.0,
                Part::Stroke { width, join, miter, .. } => width * 0.5 * if matches!(join, zeno::Join::Miter) { miter.max(1.0) } else { 1.0 },
            })
            .fold(0.0, f32::max);
        if x1 - x0 + 2.0 * reach > MAX_SIDE || y1 - y0 + 2.0 * reach > MAX_SIDE {
            return false;
        }
        // The path's place: a whole-pixel base and the phase, in 64ths of a pixel.
        let place = |v: f32| {
            let base = v.floor();
            let q = ((v - base) * STEPS).round() / STEPS;
            if q >= 1.0 {
                (base + 1.0, 0.0)
            } else {
                (base, q)
            }
        };
        let (bx, fx) = place(x0 + tx);
        let (by, fy) = place(y0 + ty);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ((fx * STEPS) as u8, (fy * STEPS) as u8).hash(&mut h);
        let rel = |p: &Vector| ((p.x - x0).to_bits(), (p.y - y0).to_bits());
        for c in cmds {
            match c {
                Command::MoveTo(p) => (0u8, rel(p)).hash(&mut h),
                Command::LineTo(p) => (1u8, rel(p)).hash(&mut h),
                Command::QuadTo(a, b) => (2u8, rel(a), rel(b)).hash(&mut h),
                Command::CurveTo(a, b, d) => (3u8, rel(a), rel(b), rel(d)).hash(&mut h),
                Command::Close => 4u8.hash(&mut h),
            }
        }
        let path_key = h.finish();
        // The streak rule (on the whole path's key, parts included).
        let mut hk = std::collections::hash_map::DefaultHasher::new();
        path_key.hash(&mut hk);
        for p in parts {
            Self::hash_part(p, &mut hk);
        }
        let whole = hk.finish();
        let frame = self.frame;
        let tr = self.tracks.entry(item).or_insert(Track { key: whole, streak: 0, frame });
        if tr.key == whole {
            tr.streak = 0;
        } else {
            tr.key = whole;
            tr.streak += 1;
        }
        tr.frame = frame;
        if tr.streak >= STREAK {
            stat(|s| s.fallbacks += 1);
            self.fell_back = true;
            return false;
        }
        // The masks (made where missing), then the quads.
        let mut quads: Vec<(Entry, Color)> = Vec::with_capacity(parts.len());
        for part in parts {
            let mut hp = std::collections::hash_map::DefaultHasher::new();
            path_key.hash(&mut hp);
            Self::hash_part(part, &mut hp);
            let key = hp.finish();
            let color = match part {
                Part::Fill { color, .. } | Part::Stroke { color, .. } | Part::Outline { color, .. } => *color,
            };
            let live = self.page.as_ref().map(|p| p.serial);
            let entry = match self.entries.get(&key) {
                Some(e) if Some(e.page) == live => *e,
                _ => match self.rasterise(canvas, cmds, (x0 - fx, y0 - fy), part) {
                    Some(e) => {
                        self.entries.insert(key, e);
                        e
                    }
                    None => return false,
                },
            };
            quads.push((entry, color));
        }
        // A page retired while the parts were made: an earlier part's mask may be in the retired page, which is still
        // alive this frame, so every quad is drawn from its own image. (A failure above draws nothing: the path route.)
        canvas.save();
        canvas.reset_transform();
        for (e, color) in quads {
            let [px, py, w, hgt] = e.rect;
            if w == 0 || hgt == 0 {
                continue;
            }
            let (qx, qy) = (bx + e.left as f32, by + e.top as f32);
            let s = PAGE as f32;
            let quad = femtovg::Quad {
                x0: qx,
                y0: qy,
                x1: qx + w as f32,
                y1: qy + hgt as f32,
                s0: px as f32 / s,
                t0: py as f32 / s,
                s1: (px + w) as f32 / s,
                t1: (py + hgt) as f32 / s,
            };
            canvas.draw_glyph_commands(
                femtovg::GlyphDrawCommands { alpha_glyphs: vec![femtovg::DrawCommand { image_id: e.id, quads: vec![quad] }], color_glyphs: vec![] },
                &Paint::color(color),
            );
        }
        canvas.restore();
        stat(|s| s.drawn += 1);
        self.publish();
        true
    }

    fn hash_part(p: &Part, h: &mut impl Hasher) {
        match p {
            Part::Fill { even_odd, .. } => (5u8, *even_odd).hash(h),
            Part::Stroke { width, cap, join, miter, .. } => (6u8, width.to_bits(), *cap as u8, *join as u8, miter.to_bits()).hash(h),
            Part::Outline { cmds, .. } => {
                7u8.hash(h);
                for c in cmds {
                    if let Command::MoveTo(p) | Command::LineTo(p) = c {
                        (p.x.to_bits(), p.y.to_bits()).hash(h);
                    }
                }
            }
        }
    }

    /// Rasterises one part with the path moved so that `origin` (its top-left less the phase) lands on (0, 0), and stores
    /// it in the atlas. `None` only when femtovg cannot make or fill a page.
    fn rasterise<R: Renderer>(&mut self, canvas: &mut Canvas<R>, cmds: &[Command], origin: (f32, f32), part: &Part) -> Option<Entry> {
        let k = SUPER as f32;
        let mv = |p: &Vector| Vector::new((p.x - origin.0) * k, (p.y - origin.1) * k);
        let scale = |c: &Command| match c {
            Command::MoveTo(p) => Command::MoveTo(mv(p)),
            Command::LineTo(p) => Command::LineTo(mv(p)),
            Command::QuadTo(a, b) => Command::QuadTo(mv(a), mv(b)),
            Command::CurveTo(a, b, d) => Command::CurveTo(mv(a), mv(b), mv(d)),
            Command::Close => Command::Close,
        };
        let local: Vec<Command> = match part {
            Part::Outline { cmds: o, .. } => o.iter().map(scale).collect(),
            _ => cmds.iter().map(scale).collect(),
        };
        let mut m = Mask::new(&local[..]);
        m.format(zeno::Format::Alpha);
        match part {
            Part::Fill { even_odd, .. } => {
                m.style(if *even_odd { zeno::Fill::EvenOdd } else { zeno::Fill::NonZero });
            }
            Part::Outline { .. } => {
                m.style(zeno::Fill::EvenOdd);
            }
            Part::Stroke { width, cap, join, miter, .. } => {
                let mut s = zeno::Stroke::new(*width * k);
                s.cap(*cap).join(*join).miter_limit(*miter);
                m.style(s);
            }
        }
        let (big, pl) = m.render();
        stat(|s| s.rasterised += 1);
        // the 4x mask averaged onto the real pixels (its place in whole real pixels, the rest as part of the cells)
        let left = pl.left.div_euclid(SUPER as i32);
        let top = pl.top.div_euclid(SUPER as i32);
        let w = ((pl.left + pl.width as i32) as f32 / k).ceil() as i32 - left;
        let h = ((pl.top + pl.height as i32) as f32 / k).ceil() as i32 - top;
        if pl.width == 0 || pl.height == 0 || w <= 0 || h <= 0 {
            let id = self.page.as_ref().map(|p| p.id).or_else(|| self.new_page(canvas).map(|p| p.id))?;
            let serial = self.page.as_ref()?.serial;
            return Some(Entry { page: serial, id, rect: [0; 4], left: 0, top: 0 });
        }
        let (w, h) = (w as u32, h as u32);
        let mut acc = vec![0u32; (w * h) as usize];
        for y in 0..pl.height as i32 {
            let gy = ((pl.top + y).div_euclid(SUPER as i32) - top) as u32;
            for x in 0..pl.width as i32 {
                let gx = ((pl.left + x).div_euclid(SUPER as i32) - left) as u32;
                acc[(gy * w + gx) as usize] += u32::from(big[(y as u32 * pl.width + x as u32) as usize]);
            }
        }
        let n = SUPER * SUPER;
        let data: Vec<u8> = acc.iter().map(|&v| ((v + n / 2) / n).min(255) as u8).collect();
        if w + 1 > PAGE || h + 1 > PAGE {
            return None;
        }
        let at = match self.alloc(w, h) {
            Some(at) => at,
            None => {
                // full: retire it (deleted at a later frame's start) and start a fresh page
                if let Some(p) = self.page.take() {
                    self.retired.push((p.id, self.frame));
                }
                self.entries.clear();
                self.new_page(canvas)?;
                self.alloc(w, h)?
            }
        };
        let page = self.page.as_ref()?;
        let px: Vec<femtovg::rgb::alt::Gray<u8>> = data.iter().map(|&a| femtovg::rgb::alt::Gray(a)).collect();
        let img = femtovg::imgref::Img::new(&px[..], w as usize, h as usize);
        canvas.update_image(page.id, femtovg::ImageSource::from(img), at.0 as usize, at.1 as usize).ok()?;
        Some(Entry { page: page.serial, id: page.id, rect: [at.0, at.1, w, h], left, top })
    }

    fn new_page<R: Renderer>(&mut self, canvas: &mut Canvas<R>) -> Option<&Page> {
        if self.page.is_none() {
            let id = canvas.create_image_empty(PAGE as usize, PAGE as usize, PixelFormat::Gray8, ImageFlags::NEAREST).ok()?;
            self.serial += 1;
            self.page = Some(Page { serial: self.serial, id, x: 1, y: 1, shelf: 0 });
        }
        self.page.as_ref()
    }

    /// A shelf allocation of `w` x `h` (a pixel apart) in the live page.
    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let p = self.page.as_mut()?;
        if p.x + w + 1 > PAGE {
            p.x = 1;
            p.y += p.shelf + 1;
            p.shelf = 0;
        }
        if p.y + h + 1 > PAGE {
            return None;
        }
        let at = (p.x, p.y);
        p.x += w + 1;
        p.shelf = p.shelf.max(h);
        Some(at)
    }
}

/// Whether a turn between two straight segments is sharper than a right angle (zeno bevels such a miter join).
fn has_sharp_turn(cmds: &[Command]) -> bool {
    let mut pts: Vec<Vector> = vec![];
    let mut sharp = false;
    let check = |pts: &[Vector], closed: bool| {
        let n = pts.len();
        if n < 3 {
            return false;
        }
        let m = if closed { n } else { n - 2 };
        (0..m).any(|i| {
            let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
            let (d1, d2) = (b - a, c - b);
            d1.dot(d2) < 0.0
        })
    };
    for c in cmds {
        match c {
            Command::MoveTo(p) => {
                sharp |= check(&pts, false);
                pts = vec![*p];
            }
            Command::LineTo(p) => pts.push(*p),
            Command::QuadTo(_, b) => pts.push(*b),
            Command::CurveTo(_, _, d) => pts.push(*d),
            Command::Close => {
                sharp |= check(&pts, true);
                pts.clear();
            }
        }
    }
    sharp | check(&pts, false)
}

/// The stroke of a path made only of CLOSED outlines of straight lines, with miter joins, as the even-odd fill of each
/// outline's two offset outlines (half the width out and in): at each corner the two offset lines meet at their
/// intersection, or, on the turn's outer side past the miter limit (`1 / sin(half the angle)` above it, as SVG), are
/// bevelled. `None` for anything else (an open line, a curve, a degenerate corner).
fn miter_outline(cmds: &[Command], width: f32, limit: f32) -> Option<Vec<Command>> {
    let mut polys: Vec<Vec<Vector>> = vec![];
    let mut cur: Vec<Vector> = vec![];
    for c in cmds {
        match c {
            Command::MoveTo(p) => {
                if !cur.is_empty() {
                    return None;
                }
                cur.push(*p);
            }
            Command::LineTo(p) => cur.push(*p),
            Command::Close => {
                if cur.len() > 1 && (cur[0] - cur[cur.len() - 1]).length() < 1e-4 {
                    cur.pop();
                }
                if cur.len() < 3 {
                    return None;
                }
                polys.push(std::mem::take(&mut cur));
            }
            _ => return None,
        }
    }
    if !cur.is_empty() || polys.is_empty() {
        return None;
    }
    let h = width * 0.5;
    let mut out = vec![];
    for poly in &polys {
        let n = poly.len();
        // the outline's orientation: its signed area (y down)
        let area: f32 = (0..n).map(|i| { let (a, b) = (poly[i], poly[(i + 1) % n]); a.x * b.y - b.x * a.y }).sum();
        let orient = if area >= 0.0 { 1.0 } else { -1.0 };
        for side in [1.0f32, -1.0] {
            let mut ring: Vec<Vector> = vec![];
            for i in 0..n {
                let (a, b, c) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
                let (d1, d2) = ((b - a).normalize(), (c - b).normalize());
                // the normals pointing to `side` of the outline (outward for side 1 on a positive outline)
                let n1 = Vector::new(d1.y, -d1.x) * (side * orient);
                let n2 = Vector::new(d2.y, -d2.x) * (side * orient);
                let dot = n1.dot(n2);
                if 1.0 + dot < 1e-4 {
                    return None;
                }
                let sin_half = ((1.0 + dot) * 0.5).sqrt();
                // the turn's outer side: the offsets move apart (the miter point lies beyond both)
                let turn = d1.x * d2.y - d1.y * d2.x;
                let outer = turn * side * orient < 0.0;
                if outer && 1.0 / sin_half > limit.max(1.0) {
                    ring.push(b + n1 * h);
                    ring.push(b + n2 * h);
                } else {
                    ring.push(b + (n1 + n2) * (h / (1.0 + dot)));
                }
            }
            out.push(Command::MoveTo(ring[0]));
            for p in &ring[1..] {
                out.push(Command::LineTo(*p));
            }
            out.push(Command::Close);
        }
    }
    Some(out)
}

// -- The row icons' fitting (R4) --------------------------------------------------------------------------------------

struct FitOp {
    /// b'M', b'L', b'Q' or b'C'
    tag: u8,
    /// the control points, then the end point (`n` of them)
    p: [[f64; 2]; 3],
    n: usize,
}

impl FitOp {
    fn end(&self) -> [f64; 2] {
        self.p[self.n - 1]
    }
}

struct FitSub {
    ops: Vec<FitOp>,
    closed: bool,
}

/// The place nearest `v` where a line `w` device px wide is crisp across: its centre on a pixel's middle when
/// `floor(w + 0.25)` is odd (a line of about 1, 1.5 or 3 px), on a pixel's edge when even (about 2 px); an exact tie goes
/// away from `centre`, so a drawing that is symmetric about its box stays so.
fn fit_snap(v: f64, w: f64, centre: f64) -> f64 {
    let frac = if ((w + 0.25).floor() as i64).rem_euclid(2) == 1 { 0.5 } else { 0.0 };
    let t = v - frac;
    let lo = (t + 1e-6).floor();
    let k = if (t - lo - 0.5).abs() < 1e-3 {
        if v > centre + 1e-3 { lo + 1.0 } else { lo }
    } else {
        t.round()
    };
    k + frac
}

/// A ROW ICON FITTED TO THE PIXEL GRID, as a font's hinting fits a letter (one drawing per icon, one rule at any scale;
/// the rule the owner's set "E" was drawn by at 150 %, here at the icon's true place). `cmds` in device px less
/// `shift`; the result in device px.
/// 1. Every straight axis-aligned segment at least [`FIT_LONG`] long is moved ACROSS itself to [`fit_snap`]'s place for
///    the line's width. Every point of the path on the same line moves with it, and a curve's control point next to a
///    moved point moves too, so a curve that meets a crisp line keeps its shape there. A subpath with no such segment of
///    its own that touches a moved line is moved whole (an arrow's head on its shaft, the "i"'s dot on its stem).
///    Everything else stays where the drawing puts it: line ends along their stroke, curves, diagonals, short strokes.
/// 2. With `stroked`, a square corner between two straight axis-aligned segments is then rounded by [`FIT_CORNER`] on
///    the line's centre (after the fitting, so the round sits on the fitted lines). A filled part keeps its corners.
fn fit(cmds: &[Command], shift: (f32, f32), f: Fit, stroked: bool) -> Vec<Command> {
    let s = f64::from(f.scale);
    let (long, corner, share) = (FIT_LONG * s, FIT_CORNER * s, FIT_SHARE * s);
    let w = f64::from(f.width);
    let centre = [f64::from(f.centre.0) + f64::from(shift.0), f64::from(f.centre.1) + f64::from(shift.1)];
    let pt = |v: &Vector| [f64::from(v.x) + f64::from(shift.0), f64::from(v.y) + f64::from(shift.1)];
    let mut subs: Vec<FitSub> = vec![];
    for c in cmds {
        let op = match c {
            Command::MoveTo(p) => {
                subs.push(FitSub { ops: vec![], closed: false });
                FitOp { tag: b'M', p: [pt(p), [0.0; 2], [0.0; 2]], n: 1 }
            }
            Command::LineTo(p) => FitOp { tag: b'L', p: [pt(p), [0.0; 2], [0.0; 2]], n: 1 },
            Command::QuadTo(a, b) => FitOp { tag: b'Q', p: [pt(a), pt(b), [0.0; 2]], n: 2 },
            Command::CurveTo(a, b, d) => FitOp { tag: b'C', p: [pt(a), pt(b), pt(d)], n: 3 },
            Command::Close => {
                if let Some(sub) = subs.last_mut() {
                    sub.closed = true;
                }
                continue;
            }
        };
        match subs.last_mut() {
            Some(sub) if !sub.closed => sub.ops.push(op),
            // a segment after a Close with no MoveTo starts a new subpath at the closed one's first point
            _ => {
                let first = subs.last().and_then(|s| s.ops.first()).map_or([0.0; 2], FitOp::end);
                subs.push(FitSub { ops: vec![FitOp { tag: b'M', p: [first, [0.0; 2], [0.0; 2]], n: 1 }, op], closed: false });
            }
        }
    }
    // 1. the long axis-aligned segments' places
    let mut maps: [Vec<(f64, f64)>; 2] = [vec![], vec![]];
    let mut own = vec![false; subs.len()];
    for (si, sub) in subs.iter().enumerate() {
        let ends: Vec<[f64; 2]> = sub.ops.iter().map(FitOp::end).collect();
        let n = ends.len();
        let mut segs: Vec<(usize, usize)> = (1..n).filter(|&i| sub.ops[i].tag == b'L').map(|i| (i - 1, i)).collect();
        if sub.closed && n > 2 && (ends[0][0] - ends[n - 1][0]).hypot(ends[0][1] - ends[n - 1][1]) > 1e-6 {
            segs.push((n - 1, 0));
        }
        for (a, b) in segs {
            let (p, q) = (ends[a], ends[b]);
            for axis in 0..2 {
                if (p[axis] - q[axis]).abs() < share / 2.0 && (p[1 - axis] - q[1 - axis]).abs() >= long - 1e-4 {
                    maps[axis].push((p[axis], fit_snap(p[axis], w, centre[axis])));
                    own[si] = true;
                }
            }
        }
    }
    let look = |axis: usize, v: f64| maps[axis].iter().find(|(k, _)| (k - v).abs() < share).map(|(_, nv)| nv - v);
    for (si, sub) in subs.iter_mut().enumerate() {
        let deltas: Vec<[f64; 2]> = sub.ops.iter().map(|op| [look(0, op.end()[0]).unwrap_or(0.0), look(1, op.end()[1]).unwrap_or(0.0)]).collect();
        if !own[si] {
            if let Some(d) = deltas.iter().find(|d| d[0].abs() > 1e-9 || d[1].abs() > 1e-9).copied() {
                for op in &mut sub.ops {
                    let n = op.n;
                    for p in &mut op.p[..n] {
                        p[0] += d[0];
                        p[1] += d[1];
                    }
                }
            }
            continue;
        }
        for i in 0..sub.ops.len() {
            let d = deltas[i];
            let op = &mut sub.ops[i];
            if op.tag == b'C' {
                op.p[1][0] += d[0];
                op.p[1][1] += d[1];
            }
            let last = op.n - 1;
            op.p[last][0] += d[0];
            op.p[last][1] += d[1];
            if i + 1 < sub.ops.len() && sub.ops[i + 1].tag == b'C' {
                sub.ops[i + 1].p[0][0] += d[0];
                sub.ops[i + 1].p[0][1] += d[1];
            }
        }
    }
    // 2. the square corners, and the commands again
    const K: f64 = 0.5523;
    let v = |p: [f64; 2]| Vector::new(p[0] as f32, p[1] as f32);
    let mut out = Vec::with_capacity(cmds.len() + 8);
    for sub in &subs {
        let straight = sub.ops.iter().all(|op| op.tag == b'M' || op.tag == b'L');
        if !(stroked && straight) {
            for op in &sub.ops {
                out.push(match op.tag {
                    b'M' => Command::MoveTo(v(op.p[0])),
                    b'L' => Command::LineTo(v(op.p[0])),
                    b'Q' => Command::QuadTo(v(op.p[0]), v(op.p[1])),
                    _ => Command::CurveTo(v(op.p[0]), v(op.p[1]), v(op.p[2])),
                });
            }
            if sub.closed {
                out.push(Command::Close);
            }
            continue;
        }
        let mut pts: Vec<[f64; 2]> = sub.ops.iter().map(FitOp::end).collect();
        if sub.closed && pts.len() > 1 && (pts[0][0] - pts[pts.len() - 1][0]).hypot(pts[0][1] - pts[pts.len() - 1][1]) < 1e-6 {
            pts.pop();
        }
        let n = pts.len();
        let axis = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).abs() < 1e-3 || (p[1] - q[1]).abs() < 1e-3;
        let mut started = false;
        for i in 0..n {
            let p = pts[i];
            let mut round = None;
            if sub.closed || (i != 0 && i != n - 1) {
                let (a, b) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
                let (u, w2) = ([p[0] - a[0], p[1] - a[1]], [b[0] - p[0], b[1] - p[1]]);
                let (lu, lv) = (u[0].hypot(u[1]), w2[0].hypot(w2[1]));
                if lu >= 1e-6 && lv >= 1e-6 && axis(a, p) && axis(p, b) && (u[0] * w2[0] + u[1] * w2[1]).abs() <= 1e-3 * lu * lv {
                    let r = corner.min(0.45 * lu).min(0.45 * lv);
                    let (u, w2) = ([u[0] / lu, u[1] / lu], [w2[0] / lv, w2[1] / lv]);
                    let (ra, rb) = ([p[0] - u[0] * r, p[1] - u[1] * r], [p[0] + w2[0] * r, p[1] + w2[1] * r]);
                    round = Some((ra, [ra[0] + u[0] * K * r, ra[1] + u[1] * K * r], [rb[0] - w2[0] * K * r, rb[1] - w2[1] * K * r], rb));
                }
            }
            let start = round.map_or(p, |r| r.0);
            if started {
                out.push(Command::LineTo(v(start)));
            } else {
                started = true;
                out.push(Command::MoveTo(v(start)));
            }
            if let Some((_, c1, c2, rb)) = round {
                out.push(Command::CurveTo(v(c1), v(c2), v(rb)));
            }
        }
        if sub.closed {
            out.push(Command::Close);
        }
    }
    out
}

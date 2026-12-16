//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-no-rim.md`; the owner: "I did not ask
//! for a rim, so removed it"): the Library's four seg sliders have no line on or inside their tracks, measured on the
//! drawn pixels (`FALCON_LOOK_RIM=<folder>`). The title bar's Photo | Library switch ALONE (`ViewSwitch`, at 8, 8 px on
//! the window's ground, as `stage_look_switch.rs` draws it) and the Library's bottom bar ALONE (`LibraryBottomBar` at
//! 16, 48 px, as `stage_look_ftgap.rs` draws it: its Folder | Timeline switch, its levels and its size switch), drawn
//! offscreen by the patched renderer at 100, 125, 150, 175 and 200 %, in the new glass and in legacy blur, each with
//! the pointer on a cell that is not chosen, so two cells show (the chosen cell and the hover wash):
//! - `view`: Library chosen, the pointer on Photo; `folder-timeline`: Folder chosen, the pointer on Timeline;
//! - `levels-left`: Years chosen (every level made ready), the pointer on Months; `levels-right`: All photos chosen,
//!   the pointer on Days; `size-left`: Small chosen, the pointer on Medium; `size-right`: Large chosen, the pointer on
//!   Medium (a three- or four-cell slider shows its two outer distances in two frames).
//!
//! THE CHECK, by run length in the pictures (the markup only says where the pointer goes): from the pixel under the
//! pointer (inside the hovered cell) the walk goes outward across the slider's middle row, to the left and to the
//! right, and up and down its column. Each walk crosses the cell it is in, counts the pixels of the track's own fill
//! (the look's track colour over the ground the lane samples beside the track, to 3 levels a channel) to the next
//! cell, crosses that cell when the walk goes on past it, and at the end counts the pixels that are neither the fill
//! nor the ground before the ground starts (`extra`: a line on or inside the track, or the track's own edge pixel half
//! covered). Every slider stands on whole real pixels at every scale (the main session for the owner, 19 November 2026:
//! "ONE distance, the same whole number of real pixels on all five sides"; the bar's padding is whole real pixels), so
//! at every scale and in both looks: no walk may meet an extra pixel; every cell edge the walks cross is sharp (the
//! cell's first and last pixel the colour of the cell two pixels further in, to 2 levels: no half-covered row or column
//! at a cell's edge); and every run of the slider (its left edge, between the two cells, its right edge, above the cell
//! and below it) is the SAME number of real pixels.
//!
//! FALSIFIERS (library_bar.slint): give any of the four tracks its line back (`border-width: 1px; border-color:
//! Theme.dark-glass-rim;`): a white 10 % pixel at each end of every walk, the edge runs one shorter than the middle;
//! `y: 3px; height: root.height - 6px;` on `FolderTimelineSwitch`'s `side` and `wash` (at 150 % 4.5 real pixels down
//! against 5 across); `padding: 6px;` in `LibraryBottomBar`'s row (at 125 % every edge on half a real pixel).
//!
//! It also writes each frame's slider, cropped, to the folder as raw RGBA (`<slider>-<look>-<pct>.rgba`, with `.size`:
//! the crop's width and height) for the main session to look at. Generated pictures only, nothing of a photo.

use super::*;

mod fx {
    slint::slint! {
        import "../assets/fonts/Inter-Regular.ttf";
        import "../assets/fonts/Inter-Medium.ttf";
        import "../assets/fonts/Inter-SemiBold.ttf";
        import "../assets/fonts/Inter-Bold.ttf";
        import { Theme } from "../ui/theme.slint";
        import { ViewSwitch, LibraryBottomBar } from "../ui/library_bar.slint";
        export { Theme }
        export component Oracle inherits Window {
            background: #1c1c1c;
            default-font-family: "Inter";
            in property <bool> glass: false;
            in property <bool> timeline: false;
            in property <int> level: 0;
            in property <length> tile: 154px;
            out property <length> cell: sw.cell;
            out property <length> gap: sw.gap;
            out property <length> track-w: sw.width;
            out property <length> track-h: sw.height;
            out property <length> bar-x: bar.x;
            out property <length> bar-y: bar.y;
            out property <length> bar-w: bar.width;
            out property <length> bar-h: bar.height;
            sw := ViewSwitch { x: 8px; y: 8px; library: true; glass: root.glass; cell-width: 34px; }
            bar := LibraryBottomBar {
                x: 16px; y: 48px; new-glass: root.glass;
                timeline: root.timeline; level: root.level; levels-ready: 4; tile-w: root.tile;
            }
        }
    }
}

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
/// The window, in app px: the switch at 8, 8 and the bar (up to 644 x 46 in Timeline) at 16, 48.
const WIN: (f32, f32) = (680.0, 100.0);
/// A pixel is the fill when every channel is within `TOL` levels of it, the ground within `TOL_GROUND` (the ground is
/// one flat colour; legacy blur's old line, white 8 % over the well, lands 2 levels from the window's ground).
const TOL: i32 = 2;
const TOL_GROUND: i32 = 1;

type Px = [u8; 3];

struct Frame<'a> {
    px: &'a [u8],
    w: i32,
    h: i32,
}

impl Frame<'_> {
    fn at(&self, x: i32, y: i32) -> Option<Px> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        let i = ((y * self.w + x) * 4) as usize;
        Some([self.px[i], self.px[i + 1], self.px[i + 2]])
    }
}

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

/// One walk: the runs of fill it counted (one per gap it crossed), then the pixels between the last run and the ground.
struct Walk {
    runs: Vec<u32>,
    extra: Vec<Px>,
    /// The cell edges that are not sharp: (the edge pixel, the cell's colour two pixels further in).
    soft: Vec<(Px, Px)>,
}

/// From `start` (inside a cell) one pixel at a time along `d`: cross the cell, count the fill to the next cell, and so
/// `1 + cross` times; then the pixels that are neither fill nor ground, up to the ground.
fn walk(f: &Frame, start: (i32, i32), d: (i32, i32), cross: usize, fill: Px, ground: Px) -> Result<Walk, String> {
    let (mut x, mut y) = start;
    let mut runs = Vec::new();
    let px = |x: &mut i32, y: &mut i32| -> Result<Px, String> {
        f.at(*x, *y).ok_or_else(|| format!("the walk from {start:?} along {d:?} left the frame at {x}, {y}"))
    };
    let mut soft = Vec::new();
    for k in 0..=cross {
        let mut cell = Vec::new();
        loop {
            let p = px(&mut x, &mut y)?;
            if near(p, fill, TOL) {
                break;
            }
            cell.push(p);
            x += d.0;
            y += d.1;
            if cell.len() > 600 {
                return Err(format!("no fill found from {start:?} along {d:?}"));
            }
        }
        let n = cell.len();
        if n < 3 {
            return Err(format!("a cell of {n} pixels from {start:?} along {d:?}"));
        }
        // the edge it entered from the fill (not the first cell: the walk starts inside it) and the edge it leaves by
        if k > 0 && !near(cell[0], cell[2], TOL) {
            soft.push((cell[0], cell[2]));
        }
        if !near(cell[n - 1], cell[n - 3], TOL) {
            soft.push((cell[n - 1], cell[n - 3]));
        }
        let mut r = 0;
        while near(px(&mut x, &mut y)?, fill, TOL) {
            x += d.0;
            y += d.1;
            r += 1;
        }
        runs.push(r);
    }
    let mut extra = Vec::new();
    loop {
        let p = px(&mut x, &mut y)?;
        if near(p, ground, TOL_GROUND) {
            break;
        }
        extra.push(p);
        x += d.0;
        y += d.1;
        if extra.len() > 12 {
            return Err(format!("no ground found from {start:?} along {d:?} (last {p:?})"));
        }
    }
    Ok(Walk { runs, extra, soft })
}

/// A frame of the lane: which slider, and what is chosen (`draw` puts the pointer on the hovered cell by the name).
struct Case {
    slider: &'static str,
    name: &'static str,
    timeline: bool,
    level: i32,
    tile: f32,
}

const CASES: [Case; 6] = [
    Case { slider: "view", name: "view", timeline: false, level: 0, tile: 154.0 },
    Case { slider: "folder-timeline", name: "folder-timeline", timeline: false, level: 0, tile: 154.0 },
    Case { slider: "levels", name: "levels-left", timeline: true, level: 3, tile: 154.0 },
    Case { slider: "levels", name: "levels-right", timeline: true, level: 0, tile: 154.0 },
    Case { slider: "size", name: "size-left", timeline: false, level: 0, tile: 94.0 },
    Case { slider: "size", name: "size-right", timeline: false, level: 0, tile: 260.0 },
];

/// The bar's padding, its switches' widths and the size switch's step and gap in app px, by library_bar.slint's own
/// whole-real-pixel rules (only to put the pointer).
fn pad(s: f32) -> f32 {
    (6.0 * s).round() / s
}
fn size_geo(s: f32) -> (f32, f32) {
    let step = (36.0 * s).round() / s;
    let gap = ((120.0 - 3.0 * step) * s / 4.0).round() / s;
    (step, gap)
}
fn ft_w(s: f32) -> f32 {
    let side = (72.0 * s).round() / s;
    let gap = ((153.0 - 2.0 * side) * s / 3.0).round() / s;
    2.0 * side + 3.0 * gap
}
fn levels_geo(s: f32) -> (f32, f32) {
    let cell = (82.25 * s).round() / s;
    let gap = ((344.0 - 4.0 * cell) * s / 5.0).round() / s;
    (cell, gap)
}

/// What one frame measured: the runs by name, and every extra pixel each walk met.
struct Measured {
    runs: Vec<(&'static str, u32)>,
    extra: Vec<(&'static str, Vec<Px>)>,
    soft: Vec<(&'static str, Vec<(Px, Px)>)>,
    fill: Px,
    ground: Px,
}

fn draw(gpu: &Gpu, scale: f32, glass: bool, case: &Case, folder: &std::path::Path, look: &str) -> Result<Measured, String> {
    let phys = ((WIN.0 * scale) as u32, (WIN.1 * scale) as u32);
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
    let ui = fx::Oracle::new().expect("the switch and the bar alone");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale) });
    let t = ui.global::<fx::Theme>();
    t.set_device_scale(scale);
    ui.set_glass(glass);
    ui.set_timeline(case.timeline);
    ui.set_level(case.level);
    ui.set_tile(case.tile);
    ui.show().expect("shown offscreen");
    // The pointer (app px) on the hovered cell's middle, and the crop of the slider's picture.
    let (bx, by, bw, bh) = (ui.get_bar_x(), ui.get_bar_y(), ui.get_bar_w(), ui.get_bar_h());
    let (pd, h) = (pad(scale), (34.0 * scale).floor() / scale);
    if case.name != "view" {
        println!("BAR {} {look} {:.0}%: {bw} x {bh} px", case.name, scale * 100.0);
    }
    let mid = by + pd + h / 2.0;
    let ftw = ft_w(scale);
    let (lc, lg) = levels_geo(scale);
    let (st, sg) = size_geo(scale);
    let after_ft = bx + pd + ftw + 8.0;
    let (pointer, crop) = match case.name {
        "view" => {
            let (c, g) = (ui.get_cell(), ui.get_gap());
            ((8.0 + g + c / 2.0, 8.0 + ui.get_track_h() / 2.0), (4.0, 4.0, ui.get_track_w() + 8.0, ui.get_track_h() + 8.0))
        }
        "folder-timeline" => ((bx + pd + ftw * 0.75, mid), (bx - 4.0, by - 4.0, bw + 8.0, bh + 8.0)),
        "levels-left" => ((after_ft + 2.0 * lg + 1.5 * lc, mid), (bx - 4.0, by - 4.0, bw + 8.0, bh + 8.0)),
        "levels-right" => ((after_ft + 3.0 * lg + 2.5 * lc, mid), (bx - 4.0, by - 4.0, bw + 8.0, bh + 8.0)),
        // the size switch (after the switch, in Folder): its Medium step's middle
        _ => ((after_ft + 2.0 * sg + 1.5 * st, mid), (bx - 4.0, by - 4.0, bw + 8.0, bh + 8.0)),
    };
    adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(pointer.0, pointer.1) });
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        adapter.renderer.render_to_texture(&target).expect("render");
        px = read_rgba(gpu, &target);
    }
    let (well, dark) = (t.get_well(), t.get_dark_glass());
    ui.hide().ok();
    let f = Frame { px: &px, w: phys.0 as i32, h: phys.1 as i32 };
    // The crop for the main session's eye.
    let c = (
        (crop.0 * scale).floor().max(0.0) as i32,
        (crop.1 * scale).floor().max(0.0) as i32,
        (crop.2 * scale).ceil() as i32,
        (crop.3 * scale).ceil() as i32,
    );
    let (cw, ch) = (c.2.min(f.w - c.0), c.3.min(f.h - c.1));
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in c.1..c.1 + ch {
        let i = ((y * f.w + c.0) * 4) as usize;
        out.extend_from_slice(&px[i..i + (cw * 4) as usize]);
    }
    let name = format!("{}-{look}-{:.0}", case.name, scale * 100.0);
    std::fs::write(folder.join(format!("{name}.rgba")), &out).expect("a picture");
    std::fs::write(folder.join(format!("{name}.size")), format!("{cw} {ch}")).expect("its size");
    // The ground beside the track: the window's for the title bar's switch, the bar's own inside its padding.
    let ground = if case.name == "view" {
        f.at((3.0 * scale) as i32, (20.0 * scale) as i32).expect("the window's ground")
    } else {
        f.at(((bx + 3.0) * scale).floor() as i32, (mid * scale).floor() as i32).expect("the bar's ground")
    };
    let fill = if glass { over(dark, ground) } else { over(well, ground) };
    let start = ((pointer.0 * scale).floor() as i32, (pointer.1 * scale).floor() as i32);
    let w = |d, cross| walk(&f, start, d, cross, fill, ground).map_err(|e| format!("{name}: {e}"));
    let mut m = Measured { runs: vec![], extra: vec![], soft: vec![], fill, ground };
    let (left, right) = match case.name {
        // the hovered cell is the left one: left is the edge; right crosses the chosen cell to the right edge
        "view" => {
            let (l, r) = (w((-1, 0), 0)?, w((1, 0), 1)?);
            m.runs.extend([("left", l.runs[0]), ("between", r.runs[0]), ("right", r.runs[1])]);
            m.soft.extend([("left", l.soft), ("right", r.soft)]);
            (l.extra, r.extra)
        }
        // the hovered cell is the right one
        "folder-timeline" => {
            let (l, r) = (w((-1, 0), 1)?, w((1, 0), 0)?);
            m.runs.extend([("left", l.runs[1]), ("between", l.runs[0]), ("right", r.runs[0])]);
            m.soft.extend([("left", l.soft), ("right", r.soft)]);
            (l.extra, r.extra)
        }
        // the chosen cell is left of the hovered one: the walk left crosses it to the left edge
        "levels-left" | "size-left" => {
            let l = w((-1, 0), 1)?;
            m.runs.extend([("left", l.runs[1]), ("between", l.runs[0])]);
            m.soft.push(("left", l.soft));
            (l.extra, vec![])
        }
        _ => {
            let r = w((1, 0), 1)?;
            m.runs.extend([("between", r.runs[0]), ("right", r.runs[1])]);
            m.soft.push(("right", r.soft));
            (vec![], r.extra)
        }
    };
    let (u, d) = (w((0, -1), 0)?, w((0, 1), 0)?);
    m.runs.extend([("above", u.runs[0]), ("below", d.runs[0])]);
    m.extra.extend([("left", left), ("right", right), ("above", u.extra), ("below", d.extra)]);
    m.soft.extend([("above", u.soft), ("below", d.soft)]);
    m.extra.retain(|(_, e)| !e.is_empty());
    m.soft.retain(|(_, e)| !e.is_empty());
    Ok(m)
}

pub fn run(gpu: &Gpu, folder: &std::path::Path) -> Vec<String> {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let mut failures = Vec::new();
    for glass in [true, false] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        for scale in SCALES {
            let pct = scale * 100.0;
            for slider in ["view", "folder-timeline", "levels", "size"] {
                let mut runs: Vec<(String, u32)> = Vec::new();
                for case in CASES.iter().filter(|c| c.slider == slider) {
                    let m = match draw(gpu, scale, glass, case, folder, look) {
                        Ok(m) => m,
                        Err(e) => {
                            failures.push(e);
                            continue;
                        }
                    };
                    let key = format!("{} {look} {pct:.0}%", case.name);
                    let line: Vec<String> = m.runs.iter().map(|(n, r)| format!("{n} {r}")).collect();
                    let extra: Vec<String> = m.extra.iter().map(|(n, e)| format!("{n} +{} {e:?}", e.len())).collect();
                    let soft: Vec<String> = m.soft.iter().map(|(n, e)| format!("{n} {e:?}")).collect();
                    let none = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
                    println!("RIM {key}: {}; extra: {}; soft cell edges: {}; fill {:?}, ground {:?}", line.join(", "), none(&extra), none(&soft), m.fill, m.ground);
                    runs.extend(m.runs.iter().map(|(n, r)| (format!("{} {n}", case.name), *r)));
                    for (n, e) in &m.extra {
                        failures.push(format!("{key}: {} pixel(s) between the track's outer edge and the cell, {n}: {e:?} (fill {:?}, ground {:?})", e.len(), m.fill, m.ground));
                    }
                    for (n, e) in &m.soft {
                        failures.push(format!("{key}: a half-covered cell edge, {n}: {e:?} (edge pixel, the cell further in)"));
                    }
                }
                let all: Vec<u32> = runs.iter().map(|r| r.1).collect();
                let same = all.windows(2).all(|p| p[0] == p[1]);
                let table: Vec<String> = runs.iter().map(|(n, r)| format!("{n} {r}")).collect();
                println!("RIM SLIDER {slider} {look} {pct:.0}%: {} ({})", table.join(", "), if same { "one distance" } else { "NOT ONE DISTANCE" });
                if !same {
                    failures.push(format!("{slider} {look} {pct:.0}%: the runs are not one distance: {}", table.join(", ")));
                }
            }
        }
    }
    failures
}

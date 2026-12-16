//! A7 batch 2 (16 November 2026): C2, the title bar's soft edge deeper and stronger only over bright pictures, in the
//! real main window offscreen by the app's own wiring (`FALCON_LOOK_EDGE=1`, the extra check "c2"). The rows of
//! `BRIEF-A7-batch2.md` item 1 that need the frames:
//!
//! - over pictures darker than the threshold every frame is bit-equal to the edge as built before C2 (the 13 states
//!   with the edge at the seven sizes; the edge before C2 is `EdgeGpu::c2_off`: no weight, the compose pass without
//!   it, no overlay);
//! - the ladder (five steps of encoded brightness) and the mixed top against a CPU port of the sketch's
//!   `tb_smooth.py` on the same frame: w within 0.02; the title bar's band and the overlay below it within 2 of 255
//!   largest and 0.4 mean; the worst bare icon (`#f7f7f7`) at least 3.0 : 1 over the near-white top;
//! - C2's band, drawn over everything, stops above the stage's controls: over a white picture the A/B Compare bar's
//!   pixels with C2 and only its overlay (drawn under the controls) taken out are the same as without C2.
//!
//! Generated pictures only. Nothing is written but the report.

use super::stage_look_edge::{self as sle, soft_edge_wire, EdgeRun, Pic};
use super::*;
use falcon_gpu::soft_edge::c2::{self as c2gpu, C2Params};
use soft_edge_wire::{rows_for, Band};

fn lin(e: f64) -> f64 {
    if e <= 0.04045 {
        e / 12.92
    } else {
        ((e + 0.055) / 1.055).powf(2.4)
    }
}

fn enc(l: f64) -> f64 {
    let c = l.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn plain_s(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn cube(d: f64, l: f64) -> f64 {
    if d >= l {
        0.0
    } else {
        (1.0 - d / l).powi(3)
    }
}

/// `tb_smooth.weight(p8, "column")` at `s` device px per logical px, written again from the script (a 24 px window,
/// rows 0 to 44, the largest down each column of windows, padded at the edges, `maximum_filter1d` over 48 px either
/// side and `gaussian_filter1d` of sigma 48 px, both `mode="nearest"`, the Gaussian to 4 sigma, then the smoothstep
/// from e0), on the frame copy the title bar's band read.
fn cpu_weight(src: &Pic, w: usize, s: f64) -> Vec<f64> {
    let win = (24.0 * s).round() as usize;
    let rows = (44.0 * s).round() as usize;
    let lum = |x: usize, y: usize| {
        let c = src.at(x as u32, y as u32);
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let mut ii = vec![0.0f64; (rows + 1) * (w + 1)];
    for y in 0..rows {
        for x in 0..w {
            ii[(y + 1) * (w + 1) + x + 1] = lum(x, y) + ii[y * (w + 1) + x + 1] + ii[(y + 1) * (w + 1) + x] - ii[y * (w + 1) + x];
        }
    }
    let n = w - win + 1;
    let at2 = |y: usize, x: usize| ii[y * (w + 1) + x];
    let colmax: Vec<f64> = (0..n)
        .map(|j| (0..=rows - win).map(|i| (at2(i + win, j + win) - at2(i, j + win) - at2(i + win, j) + at2(i, j)) / (win * win) as f64).fold(f64::MIN, f64::max))
        .collect();
    let padded: Vec<f64> = (0..w).map(|x| colmax[x.saturating_sub(win / 2).min(n - 1)]).collect();
    let at = |v: &[f64], i: i64| v[i.clamp(0, w as i64 - 1) as usize];
    let r = (48.0 * s).round() as i64;
    let mf: Vec<f64> = (0..w as i64).map(|x| (-r..=r).map(|k| at(&padded, x + k)).fold(f64::MIN, f64::max)).collect();
    let sg = 48.0 * s;
    let gr = (4.0 * sg + 0.5) as i64;
    let g: Vec<f64> = (-gr..=gr).map(|k| (-0.5 * (k as f64 / sg).powi(2)).exp()).collect();
    let gs: f64 = g.iter().sum();
    let e0 = f64::from(c2gpu::e0());
    (0..w as i64)
        .map(|x| {
            let p: f64 = (-gr..=gr).zip(&g).map(|(k, wt)| wt * at(&mf, x + k)).sum::<f64>() / gs;
            plain_s((enc(p) * 255.0 - e0) / (255.0 - e0))
        })
        .collect()
}

/// The shown w at every frame column, as the passes read it (cells' centres, linear between).
pub(super) fn gpu_weight(gpu: &Gpu, edge: &EdgeRun, l: &soft_edge_wire::Layout) -> Vec<f64> {
    let e = edge.edge.borrow();
    let p = C2Params { scale: l.scale, frame_w: l.frame.0, k: 1.0 };
    let n = p.cells() as usize;
    let (_, _, raw) = sle::read_tex(&gpu.device, &gpu.queue, e.c2_row().shown_texture());
    // `read_tex` reads 4 bytes a texel: one R32Float each.
    let cells: Vec<f64> = raw.chunks_exact(4).take(n).map(|c| f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
    let cp = f64::from(p.cell_px());
    (0..l.frame.0)
        .map(|x| {
            let q = (f64::from(x) + 0.5) / cp - 0.5;
            let c0 = q.floor() as i64;
            let f = q - c0 as f64;
            let c = |i: i64| cells[i.clamp(0, n as i64 - 1) as usize];
            c(c0) * (1.0 - f) + c(c0 + 1) * f
        })
        .collect()
}

/// A picture of the given RGB (0..1) function.
pub(super) fn pic(w: u32, h: u32, f: &dyn Fn(u32, u32) -> [f64; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let c = f(i as u32 % w, i as u32 / w).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        *p = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 };
    }
    Image::from_rgba8(buf)
}

fn noise(x: u32, y: u32, seed: u32) -> f64 {
    let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)).wrapping_mul(2_654_435_761) >> 8;
    f64::from(n & 0xffff) / 32768.0 - 1.0
}

/// The near-white top (a faint texture), the dusk-dark one, and the ladder's darkening in linear light.
pub(super) fn white(x: u32, y: u32) -> [f64; 3] {
    let t = 0.965 + 0.02 * noise(x, y, 1);
    [t, t - 0.01, t + 0.01 * noise(x, y, 2)]
}

pub(super) fn dusk(x: u32, y: u32) -> [f64; 3] {
    [0.16 + 0.05 * noise(x, y, 3), 0.13 + 0.04 * noise(x, y, 4), 0.22 + 0.05 * noise(x, y, 5)]
}

/// The near-white picture (the cost run's bright picture).
pub fn near_white() -> Image {
    pic(1500, 1000, &white)
}

/// The script's ladder: the near-white darkened in linear light until its mean encoded brightness is `target`.
fn ladder(target: f64) -> Image {
    let mean = |t: f64| {
        let (mut s, mut n) = (0.0, 0.0);
        for y in (0..1000).step_by(17) {
            for x in (0..1500).step_by(13) {
                s += enc(lin(white(x, y)[1]) * t) * 255.0;
                n += 1.0;
            }
        }
        s / n
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let t = (lo + hi) / 2.0;
        if mean(t) < target {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) / 2.0;
    pic(1500, 1000, &|x, y| white(x, y).map(|v| enc(lin(v) * t)))
}

/// The script's mixed top: near-white on the left, dusk on the right, the soft blend in the picture's middle.
fn mixed() -> Image {
    pic(1500, 1000, &|x, y| {
        let m = plain_s((f64::from(x) - 600.0) / 300.0);
        let (a, b) = (white(x, y), dusk(x, y));
        [0, 1, 2].map(|k| a[k] * (1.0 - m) + b[k] * m)
    })
}

/// One frame as the app draws it, then the tick's read-back.
fn frame(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Vec<u8> {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    edge.before(&r.ui, true);
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    edge.after();
    let px = read_rgba(gpu, &r.target);
    let _ = edge.edge.borrow_mut().collect(false);
    px
}

/// Frames until the tones and w have settled and nothing is read back (ten quiet frames in a row); the last frame.
pub(super) fn settle(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Vec<u8> {
    let (t0, mut quiet) = (std::time::Instant::now(), 0);
    let mut px = Vec::new();
    while quiet < 10 && t0.elapsed() < Duration::from_secs(8) {
        let before = edge.edge.borrow().reads;
        px = frame(gpu, r, edge);
        let e = edge.edge.borrow();
        quiet = if !e.easing() && e.reads == before { quiet + 1 } else { 0 };
        drop(e);
        std::thread::sleep(Duration::from_millis(4));
    }
    px
}

/// C2 back on after frames without it: its w (left as it was) is read back until it has settled, as after any change
/// under the bar (the proof's toggle is not one the app makes; nothing under the bar changed).
fn on_again(edge: &EdgeRun) {
    let mut e = edge.edge.borrow_mut();
    e.c2_off = false;
    e.c2_resid = 1.0;
}

/// A frame as `frame` draws it with only C2's overlay piece taken out of the window: its slot off after the edge's
/// wiring, as `EdgeRun::before` does for `c2_off`. The title bar's band is drawn with C2 as in any frame.
fn frame_bare(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Vec<u8> {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    edge.before(&r.ui, true);
    r.ui.set_edge_c2(Default::default());
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    edge.after();
    let px = read_rgba(gpu, &r.target);
    let _ = edge.edge.borrow_mut().collect(false);
    px
}

/// `settle` with `frame_bare`.
fn settle_bare(gpu: &Gpu, r: &Rig, edge: &EdgeRun) -> Vec<u8> {
    let (t0, mut quiet) = (std::time::Instant::now(), 0);
    let mut px = Vec::new();
    while quiet < 10 && t0.elapsed() < Duration::from_secs(8) {
        let before = edge.edge.borrow().reads;
        px = frame_bare(gpu, r, edge);
        let e = edge.edge.borrow();
        quiet = if !e.easing() && e.reads == before { quiet + 1 } else { 0 };
        drop(e);
        std::thread::sleep(Duration::from_millis(4));
    }
    px
}

fn diff(a: &[u8], b: &[u8], i: usize) -> u8 {
    (0..3).map(|c| a[i * 4 + c].abs_diff(b[i * 4 + c])).max().unwrap_or(0)
}

fn lum8(c: [f64; 3]) -> f64 {
    0.2126 * lin(c[0] / 255.0) + 0.7152 * lin(c[1] / 255.0) + 0.0722 * lin(c[2] / 255.0)
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, sizes: &[(f32, (u32, u32))]) -> Vec<String> {
    let mut failures = vec![];
    dark(gpu, edge, sizes, &mut failures);
    script(gpu, edge, &mut failures);
    compare_bar(gpu, edge, &mut failures);
    failures
}

/// OVER A PICTURE DARKER THAN THE THRESHOLD, C2 CHANGES NOTHING. Every picture of the rig at half its brightness
/// (nothing under the bar brighter than 127 of 255, below 143.5): each state with the edge at each size drawn with C2
/// and as before C2 (`c2_off`), byte for byte.
fn dark(gpu: &Gpu, edge: &EdgeRun, sizes: &[(f32, (u32, u32))], failures: &mut Vec<String>) {
    DIM.with(|d| d.set(0.5));
    let (mut n, mut same) = (0usize, 0usize);
    for &(scale, phys) in sizes {
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        for s in states().into_iter().filter(|s| !s.immersive && !s.mac_host) {
            let key = format!("{}x{}@{}-{}", phys.0, phys.1, scale, s.name);
            edge.edge.borrow_mut().c2_off = false;
            let on = r.draw_with(gpu, &s, Some((edge, true)));
            let l = edge.edge.borrow().layout().expect("a layout");
            let wmax = gpu_weight(gpu, edge, &l).into_iter().fold(0.0, f64::max);
            edge.edge.borrow_mut().c2_off = true;
            let off = r.draw_with(gpu, &s, Some((edge, true)));
            edge.edge.borrow_mut().c2_off = false;
            n += 1;
            let d = (0..on.len() / 4).filter(|&i| diff(&on, &off, i) > 0).count();
            if d == 0 && wmax == 0.0 {
                same += 1;
            } else {
                failures.push(format!("C2 dark {key}: w up to {wmax}; {d} pixels differ from the edge before C2"));
            }
        }
        r.ui.hide().ok();
    }
    DIM.with(|d| d.set(1.0));
    println!("C2-DARK: {same} of {n} frames over pictures below the threshold identical to the edge before C2 (w exactly 0)");
}

/// THE LADDER AND THE MIXED TOP AGAINST THE SCRIPT, at 100, 150 and 200 %: zoomed so the picture passes the title bar,
/// settled, the frame copy the band read, the band's canvas and the frame.
fn script(gpu: &Gpu, edge: &EdgeRun, failures: &mut Vec<String>) {
    let st = State { name: "c2", zoom: 1.6, film: true, ..BASE };
    let mut pics: Vec<(String, Image)> = [50.0, 100.0, 150.0, 200.0, 250.0].iter().map(|&t| (format!("ladder {t}"), ladder(t))).collect();
    pics.push(("mixed".into(), mixed()));
    let mut worst = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for scale in [1.0f32, 1.5, 2.0] {
        let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        let flat = pic(1500, 1000, &|_, _| [128.0 / 255.0; 3]);
        r.ui.set_photo(flat.clone());
        r.ui.set_region_photo(flat);
        let _ = r.draw_with(gpu, &st, Some((edge, true)));
        edge.edge.borrow_mut().c2_off = true;
        let grey = settle(gpu, &r, edge);
        for (name, img) in &pics {
            r.ui.set_photo(img.clone());
            r.ui.set_region_photo(img.clone());
            let _ = r.draw_with(gpu, &st, Some((edge, true)));
            edge.edge.borrow_mut().c2_off = true;
            let off = settle(gpu, &r, edge);
            on_again(edge);
            let _ = settle(gpu, &r, edge);
            edge.edge.borrow_mut().capture = true;
            let on = frame(gpu, &r, edge);
            edge.edge.borrow_mut().capture = false;
            let e = edge.edge.borrow();
            let l = e.layout().expect("a layout");
            let tone = e.tones[Band::Top as usize].cur;
            let band = l.band(Band::Top, tone).expect("the title bar's band");
            let Some((_, read, buf, row)) = e.captured.iter().find(|c| c.0 == Band::Top) else {
                failures.push(format!("C2 {name} at {scale}: the title bar's band was not captured"));
                continue;
            };
            let src = Pic { rect: *read, stride: read[2], data: sle::map_rows(&gpu.device, buf, *row, read[2], read[3]), bgra: false };
            drop(e);
            let (w, h) = phys;
            let s = f64::from(scale);
            let want_w = cpu_weight(&src, w as usize, s);
            let got_w = gpu_weight(gpu, edge, &l);
            let (dw, at) = want_w.iter().zip(&got_w).enumerate().map(|(x, (a, b))| ((a - b).abs(), x)).fold((0.0, 0), |m, v| if v.0 > m.0 { v } else { m });
            // The band against the script's whole formula (its own w) above the bar's bottom, a0 below.
            let split = rows_for(c2gpu::BAR, scale);
            let alpha = |fx: i64, fy: i64, a0: f64| -> f64 {
                if fy >= i64::from(split) {
                    return a0;
                }
                let d = (fy as f64 + 0.5) / s;
                a0 + (cube(d, 103.0) - a0) * want_w[fx as usize]
            };
            let e = edge.edge.borrow();
            let (cw, _, canvas) = sle::read_tex(&gpu.device, &gpu.queue, e.canvas_texture().expect("canvas"));
            let cy = l.clip(Band::Top).expect("clip")[1] as i64;
            let ry = band.rect[1] as i64;
            let at_c = |fx: i64, fy: i64| -> [f64; 3] {
                let i = (((fy - ry + cy) as u32 * cw + fx as u32) * 4) as usize;
                [canvas[i], canvas[i + 1], canvas[i + 2]].map(|v| f64::from(v) / 255.0)
            };
            let rd = sle::reference_with(&band, phys, &src, &at_c, 2, 3, Some(&alpha));
            drop(e);
            // Below the band to 103 px: the frame before C2 with the tone at (T - a0) / (1 - a0) over it.
            let (end, last) = (band.rect[3], rows_for(c2gpu::L1, scale).min(h));
            let tone8 = tone.map(|v| f64::from(v) * 255.0);
            // The stage's controls are drawn over the overlay, partly see-through: what shows through them is the
            // shaded picture, as through any picture (the Compare bar's row checks a control over the overlay). Their
            // pixels are left out here: those where the frame before C2 over a flat grey picture is not that grey.
            let under_ctl = |x: u32, y: u32| {
                let i = ((y * w + x) * 4) as usize;
                (0..3).any(|k| grey[i + k].abs_diff(128) > 1)
            };
            let (mut omax, mut osum, mut on_n, mut obad, mut left) = (0.0f64, 0.0f64, 0usize, 0usize, 0usize);
            for y in end..last {
                let d = (f64::from(y) + 0.5) / s;
                for x in 0..w {
                    if under_ctl(x, y) {
                        left += 1;
                        continue;
                    }
                    let a0 = 0.75 * cube(d, 55.0);
                    let t = a0 + (cube(d, 103.0) - a0) * want_w[x as usize];
                    let ao = ((t - a0) / (1.0 - a0)).clamp(0.0, 1.0);
                    let i = ((y * w + x) * 4) as usize;
                    for k in 0..3 {
                        let want = f64::from(off[i + k]) * (1.0 - ao) + tone8[k] * ao;
                        let e = (want - f64::from(on[i + k])).abs();
                        omax = omax.max(e);
                        osum += e;
                        on_n += 1;
                        if e > 2.0 {
                            obad += 1;
                        }
                    }
                }
            }
            let omean = osum / on_n.max(1) as f64;
            // The worst bare icon: #f7f7f7 over the mean of every 16 x 16 box at the icons' rows (14 to 30 px) along
            // the bar, on the band as drawn (before the bar's marks).
            let icon = lum8([247.0; 3]);
            let (y0, y1) = ((14.0 * s).round() as i64, (30.0 * s).round() as i64);
            let bw = (16.0 * s).round() as i64;
            let mut ratio = f64::MAX;
            let e = edge.edge.borrow();
            let (cw2, _, canvas2) = sle::read_tex(&gpu.device, &gpu.queue, e.canvas_texture().expect("canvas"));
            drop(e);
            let at_c2 = |fx: i64, fy: i64| -> [f64; 3] {
                let i = (((fy - ry + cy) as u32 * cw2 + fx as u32) * 4) as usize;
                [canvas2[i], canvas2[i + 1], canvas2[i + 2]].map(f64::from)
            };
            let mut x0 = 0i64;
            while x0 + bw <= i64::from(w) {
                let mut m = [0.0; 3];
                for y in y0..y1 {
                    for x in x0..x0 + bw {
                        let c = at_c2(x, y);
                        for k in 0..3 {
                            m[k] += c[k];
                        }
                    }
                }
                let nn = ((y1 - y0) * bw) as f64;
                ratio = ratio.min(contrast(icon, lum8(m.map(|v| v / nn))));
                x0 += (4.0 * s).round() as i64;
            }
            let wmax = want_w.iter().copied().fold(0.0, f64::max);
            println!(
                "C2-SCRIPT {name} at {scale}: w up to {wmax:.3}, GPU vs script largest {dw:.4} (x {at}); band vs script largest {:.2} mean {:.3} of 255 over {} values; below the band to 103 px largest {omax:.2} mean {omean:.3} ({obad} values over 2; {left} pixels under the stage's controls left out); worst bare icon {ratio:.2} : 1",
                rd.max, rd.mean, rd.n
            );
            worst = (worst.0.max(dw), worst.1.max(rd.max.max(omax)), worst.2.max(rd.mean.max(omean)), if name == "ladder 250" { ratio } else { worst.3 }, worst.4.max(wmax));
            if dw > 0.02 {
                failures.push(format!("C2 {name} at {scale}: the GPU's w is {dw:.4} from the script's at x {at}"));
            }
            if rd.max > 2.0 || rd.mean > 0.4 || omax > 2.0 || omean > 0.4 {
                failures.push(format!("C2 {name} at {scale}: against the script band largest {:.2} mean {:.3}, below it largest {omax:.2} mean {omean:.3}", rd.max, rd.mean));
            }
            if name == "ladder 250" && ratio < 3.0 {
                failures.push(format!("C2 {name} at {scale}: the worst bare icon {ratio:.2} : 1 (under 3.0)"));
            }
        }
        r.ui.hide().ok();
    }
    println!("C2-SCRIPT: w within {:.4} of the script's; frames within {:.2} largest, {:.3} mean of 255; worst bare icon over the near-white {:.2} : 1", worst.0, worst.1, worst.2, worst.3);
}

/// C2 LIES UNDER THE STAGE'S CONTROLS: its band, drawn over everything, stops above them, and its overlay is drawn
/// beneath them. The title bar's band is drawn over the frame down to 55 px (`TOP_LEN`); C2 deepens it only above its
/// split, the title bar's bottom at 44 px (`c2gpu::BAR`), and below the split shades the picture through its overlay,
/// which the stage draws under its controls. A/B Compare at Fit over two white pictures (w near 1 at the bar): the
/// Compare bar starts at 52 px, inside the band's 55 px, so a split moved past 52 px would lay C2's shade over the bar's
/// top rows; and the overlay lies under the whole bar.
/// Since 16 November 2026 the bar is a small panel, see-through at rest: its pixels rightly follow the overlay's shade
/// beneath it (measured 17 November: up to 5 of 255 where the overlay darkens the picture beside the bar by 21; under the
/// pointer, solid, none of its pixels changes), so its pixels are not compared whole with C2 and without it. Instead,
/// two statements that hold whatever the bar's material:
/// 1. THE BAND STOPS ABOVE THE BAR. Over every pixel the bar touches, the frame with C2 and only its overlay piece taken
///    out (its slot off, `frame_bare`) equals the frame without C2 byte for byte, 0 differing: the two frames are drawn
///    the same but for C2's band above the split, so any difference in the bar is that band drawn over it.
///    FALSIFIER (run 17 November 2026): the split put back at 55 (`c2gpu::BAR` for 55.0 in `Layout::c2_rect`): the band
///    then shades the bar's top rows, drawn over them: 1476 of 34476 differ (largest 27, rows 78 to 81).
/// 2. THE OVERLAY LIES UNDER THE BAR'S MARKS. The bar draws its marks (its text, `Theme.text` #f7f7f7, and its icons,
///    #e8e8e8 without the glass) over its own material, so with the WHOLE of C2 on they have the same pixels as without
///    C2: 0 differing. The marks are found as the pixels that are the same over a black picture as over the white one
///    (nothing beneath shows through them: drawn opaque by the bar, their anti-aliased rims left out) and at least 200
///    bright: below both marks' colours and far above the bar's dark opaque parts (its solid surface #171717, its
///    switches' wells), over which an overlay of the title bar's dark tone (about 30) would show nothing. The premise,
///    checked: there are such pixels, and under some of them the overlay is strong enough that drawn over them it would
///    darken them by at least 1 of 255, the least change a frame can show (its amount measured on the white picture
///    beside the bar in the bar's rows, scaled by each column's w, times the mark's height over the tone).
///    FALSIFIER (run 17 November 2026): the stage's C2 overlay drawn again after the bar in `main_window.slint` (an
///    `Image` of `edge-c2-canvas` as the one under the stage's single picture, placed after `ctlbar`): 558 of the 626
///    marks differ (largest 11).
///    How many of the bar's pixels show the overlay beneath is printed, not checked (it is the bar's material).
fn compare_bar(gpu: &Gpu, edge: &EdgeRun, failures: &mut Vec<String>) {
    let (scale, phys) = (1.5f32, (1800u32, 1200u32));
    let r = rig(gpu, scale, phys);
    edge.attach(&r.ui);
    let st = State { name: "c2-compare", compare: true, zoom: 2.0, ..BASE };
    let show = |p: Image| {
        r.ui.set_photo_a(p.clone());
        r.ui.set_photo_b(p.clone());
        r.ui.set_region_photo_a(p.clone());
        r.ui.set_region_photo_b(p);
    };
    // Over black pictures first, without C2 (its w eases in real time from the last check's pictures, so it is off here
    // rather than trusted to be 0), for statement 2's marks.
    edge.edge.borrow_mut().c2_off = true;
    show(pic(1500, 1000, &|_, _| [0.0; 3]));
    let black = r.draw_with(gpu, &st, Some((edge, true)));
    show(pic(1500, 1000, &|_, _| [1.0; 3]));
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    edge.edge.borrow_mut().c2_off = true;
    let off = settle(gpu, &r, edge);
    on_again(edge);
    let on = settle(gpu, &r, edge);
    let bare = settle_bare(gpu, &r, edge);
    let l = edge.edge.borrow().layout().expect("a layout");
    let wmax = gpu_weight(gpu, edge, &l).into_iter().fold(0.0, f64::max);
    let (split, band_end) = (l.c2_rect().map_or(0, |c| c[1]), l.rect(Band::Top).map_or(0, |b| b[3]));
    let g = glass_registry::report(&r.ui, glass_registry::GlassId::CompareBar).rect;
    let s = f64::from(scale);
    // Every device pixel the bar touches, its anti-aliased edge and corners included: with the overlay taken out,
    // nothing beneath them differs between the two frames either.
    let (x0, y0) = ((f64::from(g.x) * s).floor() as u32, (f64::from(g.y) * s).floor() as u32);
    let (x1, y1) = ((f64::from(g.x + g.w) * s).ceil() as u32, (f64::from(g.y + g.h) * s).ceil() as u32);
    let (mut n, mut d, mut mx, mut ys, mut seen) = (0usize, 0usize, 0u8, (u32::MAX, 0u32), 0usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * phys.0 + x) as usize;
            n += 1;
            let v = diff(&bare, &off, i);
            if v > 0 {
                d += 1;
                mx = mx.max(v);
                ys = (ys.0.min(y), ys.1.max(y));
            }
            seen += usize::from(diff(&on, &off, i) > 0);
        }
    }
    println!("C2-COMPARE-BAR: the bar {x0}..{x1} x {y0}..{y1} (device; C2's split at row {split}, the band to row {band_end}), w up to {wmax:.3}: with C2 and its overlay taken out, {d} of {n} pixels differ from the frame without C2 (largest {mx}, rows {ys:?}); with the overlay beneath, {seen} show its shade (not checked)");
    // The premise: C2 at work over the bar (w past half), and the bar's top inside the band's rows (else the band could
    // not reach it whatever the split, and the check would prove nothing).
    if n == 0 || wmax < 0.5 || y0 >= band_end {
        failures.push(format!("C2 Compare bar: premise ({n} pixels, w up to {wmax:.3}, the bar's top at row {y0}, the band to row {band_end})"));
    }
    if d > 0 {
        failures.push(format!("C2 Compare bar: with C2 and its overlay taken out, {d} of {n} pixels differ from the frame without C2 (largest {mx}, rows {ys:?})"));
    }
    // Statement 2. The overlay's amount in each of the bar's rows, from the column of the white picture nearest the bar
    // that is 255 in every one of them without C2 (no shadow or control there).
    let green = |f: &[u8], x: u32, y: u32| f64::from(f[((y * phys.0 + x) * 4 + 1) as usize]);
    let tone = f64::from(edge.edge.borrow().tones[Band::Top as usize].cur[1]) * 255.0;
    let beside = (0..phys.0)
        .filter(|&x| x < x0 || x >= x1)
        .filter(|&x| (y0..y1).all(|y| green(&off, x, y) == 255.0))
        .min_by_key(|&x| if x < x0 { x0 - x } else { x - x1 });
    // Below the split the overlay's amount is proportional to w (`(t - a0) / (1 - a0)` with t = a0 + (c - a0) w), and w
    // is the column's own: where the picture under the title bar is dark (this rig's right half) it is near 0. So the
    // amount at a mark is the one read beside the bar times w there over w beside.
    let wcol = gpu_weight(gpu, edge, &l);
    let (mut m, mut md, mut mmx, mut strong, mut over) = (0usize, 0usize, 0u8, 0usize, (f64::MAX, 0.0f64));
    if let Some(bx) = beside.filter(|&bx| wcol[bx as usize] > 0.0) {
        for y in y0..y1 {
            let a = (255.0 - green(&on, bx, y)) / (255.0 - tone) / wcol[bx as usize];
            for x in x0..x1 {
                let i = (y * phys.0 + x) as usize;
                if diff(&black, &off, i) > 0 || green(&off, x, y) < 200.0 {
                    continue;
                }
                m += 1;
                let v = diff(&on, &off, i);
                if v > 0 {
                    md += 1;
                    mmx = mmx.max(v);
                }
                let p = a * wcol[x as usize] * (green(&off, x, y) - tone);
                if p >= 1.0 {
                    strong += 1;
                    over = (over.0.min(p), over.1.max(p));
                }
            }
        }
    }
    println!("C2-COMPARE-BAR-MARKS: {m} pixels of the bar's bright marks (the same over black as over white, at least 200): with the whole of C2, {md} differ from the frame without C2 (largest {mmx}); under {strong} of them the overlay is strong enough that drawn over them it would darken them by {:.2} to {:.2} (its amount read at column {beside:?})", over.0, over.1);
    if m == 0 || strong == 0 {
        failures.push(format!("C2 Compare bar's marks: premise ({m} pixels, {strong} with the overlay strong enough beneath, column {beside:?})"));
    }
    if md > 0 {
        failures.push(format!("C2 Compare bar's marks: {md} of {m} pixels differ with C2 (largest {mmx})"));
    }
    r.ui.hide().ok();
}

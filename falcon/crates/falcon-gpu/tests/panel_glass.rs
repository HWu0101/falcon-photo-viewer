//! A7 batch 2 (16 November 2026): the big panels' glass (Q7-G) and their blocks (K2b) on a real GPU on the app's
//! device limits (`falcon_gpu::panel_glass` with the glass's `encode_backdrop_given`), against a CPU port of the
//! sketch's `tb_panels3.py` / `tb_blocks.py` (written again here from the scripts, not from the passes). Generated
//! pictures only; offscreen; each row in its own process under the time limit (`hw_child`), skipping, saying so,
//! with no GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::glass::{self, Frost, GlassKit, GlassParams, GlassRenderer, GlassShape, Strength, Tint};
use falcon_gpu::panel_glass::{self, PanelBlocks, PanelGlass};

fn device() -> Option<(wgpu::Device, wgpu::Queue, bool)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let ts = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        required_features: if ts { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() },
        ..Default::default()
    }))
    .ok()?;
    Some((d, q, ts))
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, bpp: u32) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * bpp).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * h), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    (0..h).flat_map(|y| data[(y * row) as usize..(y * row + w * bpp) as usize].to_vec()).collect()
}

/// A half float's value (little-endian bytes).
fn f16(b: [u8; 2]) -> f32 {
    let h = u16::from_le_bytes(b);
    let (sign, exp, man) = ((h >> 15) as i32, ((h >> 10) & 0x1f) as i32, f32::from(h & 0x3ff));
    let v = if exp == 0 { man / 1024.0 * 2f32.powi(-14) } else { (1.0 + man / 1024.0) * 2f32.powi(exp - 15) };
    if sign == 1 { -v } else { v }
}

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
fn lum(c: [f64; 3]) -> f64 {
    0.2126 * lin(c[0] / 255.0) + 0.7152 * lin(c[1] / 255.0) + 0.0722 * lin(c[2] / 255.0)
}
fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A picture as f64 RGB 0..255, `w` x `h`.
struct Img {
    w: usize,
    h: usize,
    px: Vec<[f64; 3]>,
}

impl Img {
    fn at(&self, x: i64, y: i64) -> [f64; 3] {
        self.px[(y.clamp(0, self.h as i64 - 1) as usize) * self.w + x.clamp(0, self.w as i64 - 1) as usize]
    }
}

/// The soft edge's mirror about the edge pixel's centre (`c b | a b c`).
fn mirror(i: i64, n: i64) -> i64 {
    if n <= 1 {
        return 0;
    }
    let p = 2 * (n - 1);
    let m = i.abs() % p;
    if m >= n {
        p - m
    } else {
        m
    }
}

/// A Gaussian of `sigma` device px (discrete, whole-pixel offsets, normalised, to 4 sigma), across then down, the
/// picture mirrored past its edges.
fn gauss(img: &Img, sigma: f64) -> Img {
    let r = (4.0 * sigma).ceil() as i64;
    let k: Vec<f64> = (-r..=r).map(|t| (-0.5 * (t as f64 / sigma).powi(2)).exp()).collect();
    let ks: f64 = k.iter().sum();
    let (w, h) = (img.w as i64, img.h as i64);
    let pass = |src: &Img, dx: i64, dy: i64| -> Img {
        let mut out = vec![[0.0; 3]; img.w * img.h];
        for y in 0..h {
            for x in 0..w {
                let mut a = [0.0; 3];
                for (t, kv) in (-r..=r).zip(&k) {
                    let p = src.px[(mirror(y + t * dy, h) * w + mirror(x + t * dx, w)) as usize];
                    for c in 0..3 {
                        a[c] += kv * p[c];
                    }
                }
                out[(y * w + x) as usize] = a.map(|v| v / ks);
            }
        }
        Img { w: img.w, h: img.h, px: out }
    };
    pass(&pass(img, 1, 0), 0, 1)
}

/// The largest mean of the luminance over a `win` window inside `rect` (whole px x0, y0, x1, y1), the window shrunk
/// to a smaller rectangle (`glass::brightest_part`, the scripts' `brightest`).
fn brightest(img: &Img, rect: [i64; 4], win: usize) -> f64 {
    let (w, h) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
    let l: Vec<f64> = (0..h).flat_map(|j| (0..w).map(move |i| (i, j))).map(|(i, j)| lum(img.at(rect[0] + i as i64, rect[1] + j as i64))).collect();
    glass::brightest_part(&l, w, [0, 0, w, h], win)
}

fn darken(c: [f64; 3], t: f64) -> [f64; 3] {
    c.map(|v| enc(lin(v / 255.0) * t) * 255.0)
}

fn noise(x: u32, y: u32, seed: u32) -> f64 {
    let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)).wrapping_mul(2_654_435_761) >> 8;
    f64::from(n & 0xffff) / 32768.0 - 1.0
}

/// The test pictures at `s`: near-white, busy (bright and dark squares of 40 px with fine noise), mixed (near-white
/// on the left, dusk on the right, the blend crossing the panel), dark.
fn picture(name: &str, w: u32, h: u32, s: f64) -> Img {
    let px = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let (lx, ly) = (f64::from(x) / s, f64::from(y) / s);
            let white = |x: u32, y: u32| {
                let t = 0.965 + 0.02 * noise(x, y, 1);
                [t, t - 0.01, t + 0.01 * noise(x, y, 2)]
            };
            let dusk = |x: u32, y: u32| [0.16 + 0.05 * noise(x, y, 3), 0.13 + 0.04 * noise(x, y, 4), 0.22 + 0.05 * noise(x, y, 5)];
            let c = match name {
                "white" => white(x, y),
                "busy" => {
                    let on = ((lx / 40.0).floor() as i64 + (ly / 40.0).floor() as i64) % 2 == 0;
                    let b = if on { 0.95 } else { 0.08 };
                    [b + 0.04 * noise(x, y, 6), b * 0.9 + 0.04 * noise(x, y, 7), b * 0.8 + 0.04 * noise(x, y, 8)]
                }
                "mixed" => {
                    let m = {
                        let t = ((lx - 260.0) / 200.0).clamp(0.0, 1.0);
                        t * t * (3.0 - 2.0 * t)
                    };
                    let (a, b) = (white(x, y), dusk(x, y));
                    [0, 1, 2].map(|k| a[k] * (1.0 - m) + b[k] * m)
                }
                _ => dusk(x, y),
            };
            c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round())
        })
        .collect();
    Img { w: w as usize, h: h as usize, px }
}

/// THE PANEL AND ITS BLOCKS ARE THE SKETCH'S. A window of 800 x 700 logical px at 150 % with a panel (360 x 600) and
/// six blocks (the Settings panel's first six, x 20 to 340; the list's view from 64 px under the panel's top to 20 px
/// above its bottom, the first block partly under it), over the near-white, busy, mixed and dark pictures:
/// - the panel's T is `min(1, Yc(3) / P)` with P the brightest 24 px of the 12 px frost inside the panel, within 1 %
///   of the CPU's; its glass inside the rim (12 px in) is the frost darkened at T: largest 3, mean 0.5 of 255;
/// - each block's T is `min(1, Y_cc / P)` with P the brightest 24 px of the 24 px frost of the window with the panel
///   drawn, inside the block cut to the view, within 1 %; its glass inside its line is that frost darkened at T: largest
///   3, mean 0.5 of 255;
/// - white text on the panel keeps 3 : 1 and `#cccccc` in a block 4.5 : 1 over the brightest 24 px of their ground.
///
/// Then the cost at 4K, 150 % (a 360 x 1400 panel, ten blocks), GPU time of the frost and of the blocks' passes.
///
/// FALSIFIER (run): `let t = min(1.0, u.grid2.z / max(p * 0.9, 1e-4));` in `fs_final`: "white: a block T is 11.56 % from
/// the script's". Measured: the panel within 0.70 / 0.328 of 255, the blocks within 0.70 / 0.360, T within 0.45 %.
#[test]
fn the_panel_and_its_blocks_are_the_sketchs() {
    if !hw_child::run_here(module_path!(), "the_panel_and_its_blocks_are_the_sketchs") {
        return;
    }
    let Some((device, queue, ts)) = device() else {
        eprintln!("panel glass: no GPU adapter - skipping");
        return;
    };
    let s = 1.5f32;
    let sd = f64::from(s);
    let (fw, fh) = ((800.0 * s) as u32, (700.0 * s) as u32);
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("panel-test-frame"),
        size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (px, py, pw, ph) = (120.0f32, 47.0f32, 360.0f32, 600.0f32);
    let shape = GlassShape { x: px * s, y: py * s, w: pw * s, h: ph * s, radius: 12.0 * s };
    let rows_l = [(91.0f32, 181.0f32), (223.0, 267.0), (275.0, 319.0), (327.0, 436.0), (445.0, 561.0), (569.0, 731.0)];
    let blocks = PanelBlocks {
        rects: rows_l.iter().map(|(a, b)| [(px + 20.0) * s, (py + a - 70.0) * s, 320.0 * s, (b - a) * s]).collect(),
        clip: [px * s, ((py + 64.0) * s).floor(), (px + pw) * s, ((py + ph - 20.0) * s).ceil()],
        radius: 0.0,
    };
    let p = GlassParams {
        scale: s,
        depth: 11.0,
        strength: Strength::Gentle,
        frost: Frost::None,
        tint: Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        transmission: glass::PANEL_TRANSMISSION,
        ceiling: glass::E_BRIGHT_3,
        ..Default::default()
    };
    let kit = GlassKit::new(&device);
    let mut gr = GlassRenderer::with_kit(kit, 1024, 1536).expect("glass");
    gr.set_atlas_size(1024, 1536);
    let mut pg = PanelGlass::new(&device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let bend = glass::bend_reach(&p);
    let ycc = panel_glass::y_cc();
    let yc3 = glass::text_floor(3.0);
    let mut worst = [0.0f64; 6];
    for name in ["white", "busy", "mixed", "dark"] {
        let img = picture(name, fw, fh, sd);
        let bytes: Vec<u8> = img.px.iter().flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255]).collect();
        queue.write_texture(frame.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
        let rr = PanelGlass::read_rect(&shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&blocks), (fw, fh)).expect("read").expect("inside");
        let mut e = device.create_command_encoder(&Default::default());
        let lay = {
            let f = pg.frost(&queue, &mut e, &frame, rr, &shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            gr.encode_backdrop_given(&queue, &mut e, &v, t0, sz, valid, &shape, [0, 0], &p, None).expect("glass")
        };
        queue.submit([e.finish()]);
        let panel_canvas = read(&device, &queue, gr.canvas_texture(), 4);
        let mut e = device.create_command_encoder(&Default::default());
        pg.blocks(&queue, &mut e, gr.canvas_texture(), lay.canvas, lay.canvas_org, &shape, &blocks, s).expect("blocks");
        queue.submit([e.finish()]);
        let canvas = read(&device, &queue, gr.canvas_texture(), 4);
        let cw = gr.canvas_texture().width() as i64;
        let tp: Vec<f32> = read(&device, &queue, gr.strength_texture(), 8).chunks_exact(2).map(|c| f16([c[0], c[1]])).collect();
        let tb: Vec<f32> = read(&device, &queue, pg.tval_texture(), 16).chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let at = |cv: &[u8], fx: i64, fy: i64| -> [f64; 3] {
            let (cx, cy) = (fx - i64::from(lay.canvas_org[0]) + i64::from(lay.canvas[0]), fy - i64::from(lay.canvas_org[1]) + i64::from(lay.canvas[1]));
            let i = ((cy * cw + cx) * 4) as usize;
            [f64::from(cv[i]), f64::from(cv[i + 1]), f64::from(cv[i + 2])]
        };
        // The panel: the 12 px frost, its P and T, its glass inside the rim.
        let f = gauss(&img, 12.0 * sd);
        let sp = glass::shape_pixels(&shape);
        let prect = [sp[0], sp[1], sp[0] + sp[2], sp[1] + sp[3]];
        let pp = brightest(&f, prect, (24.0 * sd).round() as usize);
        let tpw = (yc3 / pp.max(1e-4)).min(1.0);
        let dt_p = (f64::from(tp[0]) / tpw - 1.0).abs();
        let inset = (12.0 * sd).ceil() as i64;
        let in_block = |x: i64, y: i64, grow: f64| {
            blocks.rects.iter().any(|r| {
                let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
                x >= f64::from(r[0]) - grow && x < f64::from(r[0] + r[2]) + grow && y >= f64::from(r[1]) - grow && y < f64::from(r[1] + r[3]) + grow
            })
        };
        let (mut pmax, mut psum, mut pn) = (0.0f64, 0.0f64, 0usize);
        let mut pwin = vec![];
        for y in (prect[1] + inset)..(prect[3] - inset) {
            for x in (prect[0] + inset)..(prect[2] - inset) {
                let want = darken(f.at(x, y), tpw);
                let got = at(&panel_canvas, x, y);
                for c in 0..3 {
                    let d = (want[c] - got[c]).abs();
                    pmax = pmax.max(d);
                    psum += d;
                    pn += 1;
                }
                if !in_block(x, y, 2.0 * sd) {
                    pwin.push((x, y));
                }
            }
        }
        // The blocks: the composite (the GPU's panel glass laid over the picture), its 24 px frost, P and T per block.
        let comp = Img {
            w: img.w,
            h: img.h,
            px: (0..img.h as i64)
                .flat_map(|y| (0..img.w as i64).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let base = img.at(x, y);
                    let (cx, cy) = (x - i64::from(lay.canvas_org[0]), y - i64::from(lay.canvas_org[1]));
                    if cx >= 0 && cy >= 0 && cx < i64::from(lay.canvas[2]) && cy < i64::from(lay.canvas[3]) {
                        let i = (((cy + i64::from(lay.canvas[1])) * cw + cx + i64::from(lay.canvas[0])) * 4) as usize;
                        let a = f64::from(panel_canvas[i + 3]) / 255.0;
                        [0, 1, 2].map(|k| base[k] * (1.0 - a) + f64::from(panel_canvas[i + k]) * a)
                    } else {
                        base
                    }
                })
                .collect(),
        };
        let fbk = gauss(&comp, 24.0 * sd);
        let (mut bmax, mut bsum, mut bn, mut dt_b, mut bratio) = (0.0f64, 0.0f64, 0usize, 0.0f64, f64::MAX);
        let shown = &pg.drawn.rects;
        for (k, r) in shown.iter().enumerate() {
            let c = blocks.clip;
            let rr = [
                f64::from(r[0].max(c[0]).max(shape.x)),
                f64::from(r[1].max(c[1]).max(shape.y)),
                f64::from((r[0] + r[2]).min(c[2]).min(shape.x + shape.w)),
                f64::from((r[1] + r[3]).min(c[3]).min(shape.y + shape.h)),
            ];
            let wr = [rr[0].ceil() as i64, rr[1].ceil() as i64, rr[2].floor() as i64, rr[3].floor() as i64];
            let pb = brightest(&fbk, wr, (24.0 * sd).round() as usize);
            let tbw = (ycc / pb.max(1e-4)).min(1.0);
            dt_b = dt_b.max((f64::from(tb[k * 4]) / tbw - 1.0).abs());
            let li = (2.0 * sd).ceil() as i64; // inside the 1 px line and its anti-aliased pixel
            let (mut lmax, mut lsum, mut ln) = (0.0f64, 0.0f64, 0usize);
            let mut ys = vec![];
            for y in (wr[1] + li)..(wr[3] - li) {
                let mut row = vec![];
                for x in (wr[0] + li)..(wr[2] - li) {
                    // Inside the block's rounded corners (8 px) too.
                    let (qx, qy) = ((x as f64 + 0.5 - f64::from(r[0] + r[2] / 2.0)).abs() - (f64::from(r[2]) / 2.0 - 8.0 * sd), (y as f64 + 0.5 - f64::from(r[1] + r[3] / 2.0)).abs() - (f64::from(r[3]) / 2.0 - 8.0 * sd));
                    if qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 8.0 * sd > -(li as f64) {
                        row.push(0.0);
                        continue;
                    }
                    let want = darken(fbk.at(x, y), tbw);
                    let got = at(&canvas, x, y);
                    for cc in 0..3 {
                        let d = (want[cc] - got[cc]).abs();
                        lmax = lmax.max(d);
                        lsum += d;
                        ln += 1;
                    }
                    row.push(lum(got));
                }
                ys.push(row);
            }
            // #cccccc over the brightest 24 px of the block's ground.
            let flat: Vec<f64> = ys.iter().flatten().copied().collect();
            let wv = ys.first().map_or(0, Vec::len);
            if wv > 0 {
                let br = glass::brightest_part(&flat, wv, [0, 0, wv, ys.len()], (24.0 * sd).round() as usize);
                bratio = bratio.min(contrast(lum([204.0; 3]), br));
            }
            bmax = bmax.max(lmax);
            bsum += lsum;
            bn += ln;
        }
        // White text on the panel (outside the blocks) over the brightest 24 px of its ground.
        let pratio = {
            let (x0, y0, x1, y1) = (prect[0] + inset, prect[1] + inset, prect[2] - inset, prect[3] - inset);
            let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
            let l: Vec<f64> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| if in_block(x, y, 2.0 * sd) { 0.0 } else { lum(at(&canvas, x, y)) }).collect();
            contrast(lum([247.0; 3]), glass::brightest_part(&l, w, [0, 0, w, h], (24.0 * sd).round() as usize))
        };
        let (pm, bm) = (psum / pn.max(1) as f64, bsum / bn.max(1) as f64);
        eprintln!(
            "panel glass {name}: panel T {:.3} (CPU {tpw:.3}, {:.2} %), glass vs script largest {pmax:.2} mean {pm:.3}; blocks {} T {:?} (largest T difference {:.2} %), glass vs script largest {bmax:.2} mean {bm:.3}; white on the panel {pratio:.2} : 1, #cccccc in a block {bratio:.2} : 1",
            tp[0],
            100.0 * dt_p,
            shown.len(),
            (0..shown.len()).map(|k| (f64::from(tb[k * 4]) * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
            100.0 * dt_b
        );
        worst = [worst[0].max(pmax), worst[1].max(pm), worst[2].max(bmax), worst[3].max(bm), worst[4].max(dt_p.max(dt_b)), 0.0];
        assert!(dt_p < 0.01, "{name}: the panel's T is {:.2} % from the script's", 100.0 * dt_p);
        assert!(dt_b < 0.01, "{name}: a block T is {:.2} % from the script's", 100.0 * dt_b);
        assert!(pmax <= 3.0 && pm <= 0.5, "{name}: the panel's glass is {pmax:.2} / {pm:.3} from the script's");
        assert!(bmax <= 3.0 && bm <= 0.5, "{name}: the blocks' glass is {bmax:.2} / {bm:.3} from the script's");
        assert!(pratio >= 3.0 - 0.02, "{name}: white text on the panel {pratio:.2} : 1");
        assert!(bratio >= 4.5 - 0.03, "{name}: #cccccc in a block {bratio:.2} : 1");
        assert_eq!(shown.len(), 6, "{name}: every block shows");
    }
    eprintln!("panel glass: worst panel {:.2} / {:.3}, blocks {:.2} / {:.3}, T within {:.2} %", worst[0], worst[1], worst[2], worst[3], 100.0 * worst[4]);

    // The cost at 4K, 150 %: a 360 x 1386 panel at the window's left with ten blocks, the list scrolling (the blocks
    // moving 7 px a frame) and the photo behind changing every frame (two pictures in turn), beside today's (the panel in
    // the menus' material: frost x2, darkened to 7 : 1, the blocks plain).
    let (fw, fh) = (3840u32, 2160u32);
    let mk = |name: &str| {
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("panel-test-4k"),
            size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let img = picture(name, fw, fh, 1.5);
        let bytes: Vec<u8> = img.px.iter().flat_map(|c| [c[2] as u8, c[1] as u8, c[0] as u8, 255]).collect();
        queue.write_texture(t.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
        t
    };
    let frames = [mk("busy"), mk("mixed")];
    let shape = GlassShape { x: 3.0 * s, y: 47.0 * s, w: 360.0 * s, h: 1386.0 * s, radius: 12.0 * s };
    let blocks_at = |i: usize| PanelBlocks {
        rects: (0..10).map(|k| [23.0 * s, (120.0 + 130.0 * k as f32 - (i % 20) as f32 * 7.0) * s, 320.0 * s, 110.0 * s]).collect(),
        clip: [3.0 * s, 110.0 * s, 363.0 * s, 1413.0 * s],
        radius: 0.0,
    };
    let mut gr = GlassRenderer::with_kit(GlassKit::new(&device), 1024, 2304).expect("glass");
    gr.set_atlas_size(1024, 2304);
    let set = ts.then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 6 }));
    pg.set_stamps(set.clone().map(|s| (s, 0)));
    let (mut frost, mut glass_t, mut blk, mut wall, mut cpu) = (vec![], vec![], vec![], vec![], vec![]);
    let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let readb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let period = f64::from(queue.get_timestamp_period());
    for i in 0..41 {
        let frame = &frames[i % 2];
        let blocks = blocks_at(i);
        let t0 = std::time::Instant::now();
        let mut e = device.create_command_encoder(&Default::default());
        let rr = PanelGlass::read_rect(&shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&blocks), (fw, fh)).expect("read").expect("inside");
        let lay = {
            let f = pg.frost(&queue, &mut e, frame, rr, &shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            gr.encode_backdrop_given(&queue, &mut e, &v, t0, sz, valid, &shape, [0, 0], &p, set.as_ref().map(|s| (s, 4))).expect("glass")
        };
        pg.blocks(&queue, &mut e, gr.canvas_texture(), lay.canvas, lay.canvas_org, &shape, &blocks, s).expect("blocks");
        let cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
        if let Some(set) = &set {
            e.resolve_query_set(set, 0..6, &resolve, 0);
            e.copy_buffer_to_buffer(&resolve, 0, &readb, 0, 48);
        }
        queue.submit([e.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        if i == 0 {
            continue;
        }
        wall.push(t0.elapsed().as_secs_f64() * 1e3);
        cpu.push(cpu_ms);
        if set.is_some() {
            readb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let t: Vec<u64> = readb.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
            readb.unmap();
            let ms = |a: u64, b: u64| b.wrapping_sub(a) as f64 * period / 1e6;
            frost.push(ms(t[0], t[1]));
            blk.push(ms(t[2], t[3]));
            glass_t.push(ms(t[4], t[5]));
        }
    }
    let p50 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        if v.is_empty() {
            "-".to_string()
        } else {
            format!("{:.3}/{:.3}", v[v.len() / 2], v[v.len() * 95 / 100])
        }
    };
    eprintln!(
        "panel glass cost at 3840 x 2160, 150 % (360 x 1386 panel, ten blocks, scrolling, the photo changing), GPU ms p50/p95: the panel's 12 px frost {}, its glass {}, the blocks (composite, 24 px frost, measure, draw) {}; recording on the main thread {} ms; all, submit to done {}",
        p50(&mut frost),
        p50(&mut glass_t),
        p50(&mut blk),
        p50(&mut cpu),
        p50(&mut wall)
    );
    // Today's: the same panel in the menus' material (frost x2 of 2.7 px, darkened to 7 : 1), the copy of the frame
    // included, its blocks plain fills (no GPU work).
    let menu = GlassParams { frost: Frost::TwoWay, twoway_sigma: glass::MENU_FROST_SIGMA, contrast: 7.0, transmission: glass::MENU_TRANSMISSION, ceiling: glass::ceiling_for(7.0), ..p };
    gr.prepare(&menu);
    gr.prepare_backdrop(wgpu::TextureFormat::Bgra8Unorm);
    let (mut today, mut wall_t, mut cpu_t) = (vec![], vec![], vec![]);
    for i in 0..41 {
        let t0 = std::time::Instant::now();
        let mut e = device.create_command_encoder(&Default::default());
        gr.encode_backdrop(&queue, &mut e, &frames[i % 2], &shape, [0, 0], &menu, set.as_ref().map(|s| (s, 4))).expect("today's glass");
        let cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
        if let Some(set) = &set {
            e.resolve_query_set(set, 0..6, &resolve, 0);
            e.copy_buffer_to_buffer(&resolve, 0, &readb, 0, 48);
        }
        queue.submit([e.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        if i == 0 {
            continue;
        }
        wall_t.push(t0.elapsed().as_secs_f64() * 1e3);
        cpu_t.push(cpu_ms);
        if set.is_some() {
            readb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let t: Vec<u64> = readb.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
            readb.unmap();
            today.push(t[5].wrapping_sub(t[4]) as f64 * period / 1e6);
        }
    }
    eprintln!(
        "panel glass cost, today's (the menus' material, the same panel): its glass GPU ms p50/p95 {}; recording on the main thread {} ms; submit to done {}",
        p50(&mut today),
        p50(&mut cpu_t),
        p50(&mut wall_t)
    );
}

/// THE BLOCK'S LINE WEIGHS THE SAME WHEREVER ITS EDGE FALLS BETWEEN DEVICE PIXELS (the architect's point 1). A block
/// scrolls, and at 150 % its edge lies on fractions of a device pixel (the offscreen window drew a card at 667.5). Over a
/// flat grey picture, a block's top edge at 0, 0.25, 0.5 and 0.75 of a pixel: the line's summed weight down a column
/// across the edge (the frame with the line less the frame without it) is the same at every place, within 2 levels of
/// about 40. At 100 % on whole pixels the line is the sketch's one row (`tb_blocks.py`: white 14 % over the block's
/// glass on the first row inside, nothing on the second), within a level.
///
/// FALSIFIER (run): the hard step back in `fs_block` (`if (d < 0.0 && -d < u.look.y) { a = u.look.z; }`): "the line weighs
/// [23.0, 40.0, 23.0, 23.0] at the four places". Measured: [34, 34, 35, 34]; at 100 % 110 against the sketch's 110.5.
#[test]
fn the_block_line_weighs_the_same_at_any_sub_pixel_place() {
    if !hw_child::run_here(module_path!(), "the_block_line_weighs_the_same_at_any_sub_pixel_place") {
        return;
    }
    let Some((device, queue, _)) = device() else {
        eprintln!("panel glass: no GPU adapter - skipping");
        return;
    };
    let (fw, fh) = (600u32, 400u32);
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("line-test-frame"),
        size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let grey: Vec<u8> = (0..fw * fh).flat_map(|_| [200u8, 200, 200, 255]).collect();
    queue.write_texture(frame.as_image_copy(), &grey, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
    let mut gr = GlassRenderer::with_kit(GlassKit::new(&device), 1024, 1024).expect("glass");
    gr.set_atlas_size(1024, 1024);
    let mut pg = PanelGlass::new(&device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    // Draws the panel and one block whose top edge is at `y` (device px) at `s`; the canvas's column through the block.
    let mut draw = |s: f32, y: f32, line: f32| -> (Vec<u8>, glass::ShapeLayout) {
        let shape = GlassShape { x: 30.0, y: 30.0, w: 540.0, h: 340.0, radius: 12.0 * s };
        let p = GlassParams { scale: s, depth: 11.0, frost: Frost::None, tint: Tint::Glass, contrast: 3.0, transmission: glass::PANEL_TRANSMISSION, ceiling: glass::E_BRIGHT_3, ..Default::default() };
        let blocks = PanelBlocks { rects: vec![[90.0, y, 420.0, 120.0]], clip: [30.0, 30.0, 570.0, 370.0], radius: 0.0 };
        pg.line_alpha = line;
        let bend = glass::bend_reach(&p);
        let rr = PanelGlass::read_rect(&shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&blocks), (fw, fh)).expect("read").expect("inside");
        let mut e = device.create_command_encoder(&Default::default());
        let lay = {
            let f = pg.frost(&queue, &mut e, &frame, rr, &shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            gr.encode_backdrop_given(&queue, &mut e, &v, t0, sz, valid, &shape, [0, 0], &p, None).expect("glass")
        };
        pg.blocks(&queue, &mut e, gr.canvas_texture(), lay.canvas, lay.canvas_org, &shape, &blocks, s).expect("blocks");
        queue.submit([e.finish()]);
        (read(&device, &queue, gr.canvas_texture(), 4), lay)
    };
    let cw = 1024usize;
    let col = |cv: &[u8], lay: &glass::ShapeLayout, fy: i64| -> f64 {
        let (cx, cy) = (300 - i64::from(lay.canvas_org[0]) + i64::from(lay.canvas[0]), fy - i64::from(lay.canvas_org[1]) + i64::from(lay.canvas[1]));
        f64::from(cv[((cy as usize) * cw + cx as usize) * 4])
    };
    let mut sums = vec![];
    for off in [0.0f32, 0.25, 0.5, 0.75] {
        let y = 120.0 + off;
        let (with, lay) = draw(1.5, y, panel_glass::BLOCK_LINE_A);
        let (without, _) = draw(1.5, y, 0.0);
        let sum: f64 = (116i64..132).map(|fy| col(&with, &lay, fy) - col(&without, &lay, fy)).sum();
        sums.push(sum);
    }
    let (lo, hi) = (sums.iter().copied().fold(f64::MAX, f64::min), sums.iter().copied().fold(f64::MIN, f64::max));
    eprintln!("block line: its summed weight across the top edge at 0, 0.25, 0.5, 0.75 px: {sums:?} (spread {:.2})", hi - lo);
    assert!(hi - lo <= 2.0, "the line weighs {sums:?} at the four places");
    // At 100 % on whole pixels: the sketch's one row.
    let (with, lay) = draw(1.0, 120.0, panel_glass::BLOCK_LINE_A);
    let (without, _) = draw(1.0, 120.0, 0.0);
    let (g0, g1, w0, w1) = (col(&without, &lay, 120), col(&without, &lay, 121), col(&with, &lay, 120), col(&with, &lay, 121));
    let want = g0 * (1.0 - 0.14) + 255.0 * 0.14;
    eprintln!("block line at 100 %: first row {w0} (the sketch's {want:.1}), second row {w1} (the glass's {g1})");
    assert!((w0 - want).abs() <= 1.0 && (w1 - g1).abs() <= 1.0, "at 100 % the line is the sketch's one row");
}

/// A8 (16 November 2026; the architect's ruling 8): THE COST OF A DIALOG ON THE BIG PANELS' GLASS, measured. At 3840 x
/// 2160, 150 %, the export sheet's editor (720 x 662, its three blocks) open over the Review panel (500 x 1386, its one
/// block) over a bright busy picture under the dim: GPU ms of each surface's 12 px frost, glass and blocks, beside
/// today's (the Review panel alone on its glass: the sheet is a solid fill, no GPU work); and the main thread's
/// recording of both surfaces' passes. A measurement (it prints; it asserts only that each pass was drawn).
#[test]
fn a_dialog_on_the_big_panels_glass_costs() {
    if !hw_child::run_here(module_path!(), "a_dialog_on_the_big_panels_glass_costs") {
        return;
    }
    let Some((device, queue, ts)) = device() else {
        eprintln!("dialog glass cost: no GPU adapter - skipping");
        return;
    };
    let s = 1.5f32;
    let (fw, fh) = (3840u32, 2160u32);
    let p = GlassParams { scale: s, depth: 11.0, strength: Strength::Gentle, frost: Frost::None, tint: Tint::Glass, contrast: glass::PANEL_RATIO as f32, transmission: glass::PANEL_TRANSMISSION, ceiling: glass::E_BRIGHT_3, ..Default::default() };
    let bend = glass::bend_reach(&p);
    // The frame the glass reads: the busy picture under the dim's full 67 % (#0a0a0a at 0xaa).
    let a = 170.0 / 255.0;
    let img = picture("busy", fw, fh, f64::from(s));
    let bytes: Vec<u8> = img.px.iter().flat_map(|c| { let d = |v: f64| (v * (1.0 - a) + 10.0 * a).round() as u8; [d(c[2]), d(c[1]), d(c[0]), 255] }).collect();
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dialog-cost-4k"),
        size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(frame.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
    // Logical window 2560 x 1440: the Review panel at the left, the sheet centred.
    let review = GlassShape { x: 3.0 * s, y: 47.0 * s, w: 500.0 * s, h: 1386.0 * s, radius: 12.0 * s };
    let review_blocks = PanelBlocks { rects: vec![[23.0 * s, 150.0 * s, 300.0 * s, 32.0 * s]], clip: [3.0 * s, 100.0 * s, 503.0 * s, 1400.0 * s], radius: 0.0 };
    let (sx, sy) = (920.0f32, 433.0f32);
    let sheet = GlassShape { x: sx * s, y: sy * s, w: 720.0 * s, h: 662.0 * s, radius: 12.0 * s };
    let sheet_blocks = PanelBlocks {
        rects: [[20.0, 285.0, 292.0, 170.0], [328.0, 82.0, 372.0, 238.0], [328.0, 362.0, 372.0, 221.0]].iter().map(|r| [(sx + r[0]) * s, (sy + r[1]) * s, r[2] * s, r[3] * s]).collect(),
        clip: [sx * s, (sy + 60.0) * s, (sx + 720.0) * s, (sy + 600.0) * s],
        radius: 0.0,
    };
    let mut gr = GlassRenderer::with_kit(GlassKit::new(&device), 2048, 2304).expect("glass");
    gr.set_atlas_size(2048, 2304);
    let mut pg = PanelGlass::new(&device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let set = ts.then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 6 }));
    let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let readb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 48, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let period = f64::from(queue.get_timestamp_period());
    pg.set_stamps(set.clone().map(|s| (s, 0)));
    let p50 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        if v.is_empty() { "-".to_string() } else { format!("{:.3}/{:.3}", v[v.len() / 2], v[v.len() * 95 / 100]) }
    };
    // The contrast under the dim (ruling 7): the sheet's glass and its blocks over the near-white, busy and mixed
    // pictures, each dimmed at 67 %: white text against the brightest 24 px of the sheet's glass beside its blocks, and
    // `#cccccc` against the brightest 24 px inside each block.
    let lum8 = |c: [f64; 3]| 0.2126 * lin(c[0] / 255.0) + 0.7152 * lin(c[1] / 255.0) + 0.0722 * lin(c[2] / 255.0);
    for name in ["white", "busy", "mixed"] {
        let img = picture(name, fw, fh, f64::from(s));
        let bytes: Vec<u8> = img.px.iter().flat_map(|c| { let d = |v: f64| (v * (1.0 - a) + 10.0 * a).round() as u8; [d(c[2]), d(c[1]), d(c[0]), 255] }).collect();
        queue.write_texture(frame.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
        let mut e = device.create_command_encoder(&Default::default());
        let rr = PanelGlass::read_rect(&sheet, s, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(&sheet_blocks), (fw, fh)).expect("read").expect("inside");
        let lay = {
            let f = pg.frost(&queue, &mut e, &frame, rr, &sheet, s, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            gr.encode_backdrop_given(&queue, &mut e, &v, t0, sz, valid, &sheet, [0, 0], &p, None).expect("glass")
        };
        pg.blocks(&queue, &mut e, gr.canvas_texture(), lay.canvas, lay.canvas_org, &sheet, &sheet_blocks, s).expect("blocks");
        queue.submit([e.finish()]);
        let cv = read(&device, &queue, gr.canvas_texture(), 4);
        let cw = gr.canvas_texture().width() as i64;
        let at = |fx: i64, fy: i64| -> [f64; 3] {
            let (cx, cy) = (fx - i64::from(lay.canvas_org[0]) + i64::from(lay.canvas[0]), fy - i64::from(lay.canvas_org[1]) + i64::from(lay.canvas[1]));
            let i = ((cy * cw + cx) * 4) as usize;
            [f64::from(cv[i]), f64::from(cv[i + 1]), f64::from(cv[i + 2])]
        };
        let win = (24.0 * s) as i64;
        let brightest = |r: [i64; 4]| -> f64 {
            let mut best = 0.0f64;
            let mut y = r[1];
            while y + win <= r[3] {
                let mut x = r[0];
                while x + win <= r[2] {
                    let mut sum = 0.0;
                    for yy in (y..y + win).step_by(3) {
                        for xx in (x..x + win).step_by(3) {
                            sum += lum8(at(xx, yy));
                        }
                    }
                    best = best.max(sum / ((win as f64 / 3.0).ceil().powi(2)));
                    x += win / 2;
                }
                y += win / 2;
            }
            best
        };
        let c = |l: f64, txt: f64| (txt.max(l) + 0.05) / (txt.min(l) + 0.05);
        // The sheet's glass beside its blocks: its left padding and the band between its two columns, inside the rim.
        let g = brightest([((sx + 14.0) * s) as i64, ((sy + 20.0) * s) as i64, ((sx + 19.0) * s + win as f32) as i64, ((sy + 640.0) * s) as i64]);
        let blocks_worst = sheet_blocks.rects.iter().map(|b| brightest([(b[0] + 3.0 * s) as i64, (b[1] + 3.0 * s) as i64, (b[0] + b[2] - 3.0 * s) as i64, (b[1] + b[3] - 3.0 * s) as i64])).fold(0.0f64, f64::max);
        let (white, ccc) = (lum8([247.0; 3]), lum8([204.0; 3]));
        eprintln!("dialog glass under the dim, {name}: white on the sheet's glass {:.2} : 1, #cccccc in its blocks {:.2} : 1", c(g, white), c(blocks_worst, ccc));
        // This count samples every third pixel of the drawn glass (the pass measures a 3 px grid of its frost): within 0.05.
        assert!(c(g, white) >= 3.0 && c(blocks_worst, ccc) >= 4.45, "{name}: the contrast under the dim");
    }
    // The busy picture again for the cost.
    queue.write_texture(frame.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: Some(fh) }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
    // One surface's passes, its GPU ms (frost, glass, blocks) and the main thread's recording ms.
    let mut one = |shape: &GlassShape, blocks: &PanelBlocks, at: [u32; 2]| -> (f64, [f64; 3]) {
        let t0 = std::time::Instant::now();
        let mut e = device.create_command_encoder(&Default::default());
        let rr = PanelGlass::read_rect(shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend, Some(blocks), (fw, fh)).expect("read").expect("inside");
        let lay = {
            let f = pg.frost(&queue, &mut e, &frame, rr, shape, s, falcon_gpu::panel_glass::PANEL_FROST, bend).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            gr.encode_backdrop_given(&queue, &mut e, &v, t0, sz, valid, shape, at, &p, set.as_ref().map(|s| (s, 4))).expect("glass")
        };
        pg.blocks(&queue, &mut e, gr.canvas_texture(), lay.canvas, lay.canvas_org, shape, blocks, s).expect("blocks");
        let cpu = t0.elapsed().as_secs_f64() * 1e3;
        if let Some(set) = &set {
            e.resolve_query_set(set, 0..6, &resolve, 0);
            e.copy_buffer_to_buffer(&resolve, 0, &readb, 0, 48);
        }
        queue.submit([e.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let mut g = [0.0; 3];
        if set.is_some() {
            readb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let t: Vec<u64> = readb.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
            readb.unmap();
            let ms = |a: u64, b: u64| b.wrapping_sub(a) as f64 * period / 1e6;
            g = [ms(t[0], t[1]), ms(t[4], t[5]), ms(t[2], t[3])];
        }
        (cpu, g)
    };
    let (mut today_gpu, mut today_cpu, mut new_gpu, mut new_cpu, mut sheet_gpu) = (vec![], vec![], vec![], vec![], vec![[0.0f64; 3]; 0]);
    for i in 0..41 {
        let (c0, g0) = one(&review, &review_blocks, [0, 0]);
        let (c1, g1) = one(&sheet, &sheet_blocks, [0, 1100]);
        if i == 0 {
            continue;
        }
        today_gpu.push(g0.iter().sum::<f64>());
        today_cpu.push(c0);
        new_gpu.push(g0.iter().sum::<f64>() + g1.iter().sum::<f64>());
        new_cpu.push(c0 + c1);
        sheet_gpu.push(g1);
    }
    let mut parts: [Vec<f64>; 3] = [vec![], vec![], vec![]];
    for g in &sheet_gpu {
        for k in 0..3 {
            parts[k].push(g[k]);
        }
    }
    eprintln!(
        "dialog glass cost at 3840 x 2160, 150 % (the export editor 720 x 662 with three blocks over the Review panel 500 x 1386 with one, under the dim), GPU ms p50/p95: the sheet's frost {}, glass {}, blocks {}; both surfaces {} against today's (the Review panel alone) {}; recording on the main thread {} ms against today's {} ms",
        p50(&mut parts[0]), p50(&mut parts[1]), p50(&mut parts[2]), p50(&mut new_gpu), p50(&mut today_gpu), p50(&mut new_cpu), p50(&mut today_cpu)
    );
    assert!(pg.drawn.rects.len() == 3, "the sheet's three blocks drawn");
}

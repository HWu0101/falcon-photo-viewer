//! A7 batch 2 (16 November 2026): C2, the title bar's soft edge deeper and stronger only over bright pictures
//! (`falcon_gpu::soft_edge::c2`), on a real GPU on the app's device limits, against a CPU port of the sketch's
//! `tb_smooth.weight` (written again here from the script, not from the passes). Generated pictures only; offscreen;
//! each row in its own process under the time limit (`hw_child`), skipping, saying so, with no GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::soft_edge::c2::{self, C2Overlay, C2Params, C2Row};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

fn texture(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("c2-test"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, w: u32, h: u32, bpp: u32) -> Vec<u8> {
    let row = (tex.width() * bpp).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * h), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: tex.width(), height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    (0..h).flat_map(|y| data[(y * row) as usize..(y * row + w * bpp) as usize].to_vec()).collect()
}

fn floats(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, n: u32) -> Vec<f32> {
    read(device, queue, tex, n, 1, 4).chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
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

fn plain_s(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `tb_smooth.weight(p8, "column")` at `s` device px per logical px (the script's numbers are at 2x: a 24 px window,
/// rows 0 to 44, `maximum_filter1d` of size 193 and `gaussian_filter1d` of sigma 96, both `mode="nearest"`, the
/// Gaussian truncated at 4 sigma as scipy's), on an RGBA picture `w` px wide.
fn cpu_weight(px: &[u8], w: usize, s: f64) -> Vec<f64> {
    let win = (24.0 * s).round() as usize;
    let rows = (44.0 * s).round() as usize;
    let lum = |x: usize, y: usize| {
        let p = &px[(y * w + x) * 4..];
        0.2126 * lin(f64::from(p[0]) / 255.0) + 0.7152 * lin(f64::from(p[1]) / 255.0) + 0.0722 * lin(f64::from(p[2]) / 255.0)
    };
    // The window means (a summed-area table), the largest down each column of windows.
    let mut ii = vec![0.0f64; (rows + 1) * (w + 1)];
    for y in 0..rows {
        for x in 0..w {
            ii[(y + 1) * (w + 1) + x + 1] = lum(x, y) + ii[y * (w + 1) + x + 1] + ii[(y + 1) * (w + 1) + x] - ii[y * (w + 1) + x];
        }
    }
    let n = w - win + 1;
    let colmax: Vec<f64> = (0..n)
        .map(|j| {
            (0..=rows - win)
                .map(|i| {
                    let at = |y: usize, x: usize| ii[y * (w + 1) + x];
                    (at(i + win, j + win) - at(i, j + win) - at(i + win, j) + at(i, j)) / (win * win) as f64
                })
                .fold(f64::MIN, f64::max)
        })
        .collect();
    // np.pad(colmax, (win // 2, rest), mode="edge")
    let padded: Vec<f64> = (0..w).map(|x| colmax[x.saturating_sub(win / 2).min(n - 1)]).collect();
    let r = (48.0 * s).round() as i64;
    let at = |v: &[f64], i: i64| v[i.clamp(0, w as i64 - 1) as usize];
    let mf: Vec<f64> = (0..w as i64).map(|x| (-r..=r).map(|k| at(&padded, x + k)).fold(f64::MIN, f64::max)).collect();
    let sg = 48.0 * s;
    let gr = (4.0 * sg + 0.5) as i64;
    let g: Vec<f64> = (-gr..=gr).map(|k| (-0.5 * (k as f64 / sg).powi(2)).exp()).collect();
    let gs: f64 = g.iter().sum();
    let e0 = f64::from(c2::e0());
    (0..w as i64)
        .map(|x| {
            let p: f64 = (-gr..=gr).zip(&g).map(|(k, wt)| wt * at(&mf, x + k)).sum::<f64>() / gs;
            plain_s((enc(p) * 255.0 - e0) / (255.0 - e0))
        })
        .collect()
}

/// The shown w at frame column x, as the passes read it (cells' centres, linear between).
fn w_at(cells: &[f32], n: usize, cell_px: f64, x: usize) -> f64 {
    let q = (x as f64 + 0.5) / cell_px - 0.5;
    let c0 = q.floor() as i64;
    let f = q - c0 as f64;
    let c = |i: i64| f64::from(cells[i.clamp(0, n as i64 - 1) as usize]);
    c(c0) * (1.0 - f) + c(c0 + 1) * f
}

/// A deterministic noise in -1..1.
fn noise(x: u32, y: u32, seed: u32) -> f64 {
    let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)).wrapping_mul(2_654_435_761) >> 8;
    f64::from(n & 0xffff) / 32768.0 - 1.0
}

/// The test pictures, `w` x `h` at `s`: the ladder (the near-white top darkened in linear light to five even encoded
/// steps), the mixed top (near-white on the left, dusk-dark on the right, the script's soft 320 px blend about
/// 760 px), and a narrow bright patch on a dark top (the max filter's and the Gaussian's reach).
fn pictures(w: u32, h: u32, s: f64) -> Vec<(String, Vec<u8>)> {
    let white = |x: u32, y: u32| -> [f64; 3] {
        let t = 0.965 + 0.02 * noise(x, y, 1);
        [t, t - 0.01, t + 0.01 * noise(x, y, 2)]
    };
    let dark = |x: u32, y: u32| -> [f64; 3] { [0.16 + 0.05 * noise(x, y, 3), 0.13 + 0.04 * noise(x, y, 4), 0.22 + 0.05 * noise(x, y, 5)] };
    let pack = |f: &dyn Fn(u32, u32) -> [f64; 3]| -> Vec<u8> {
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| {
            let c = f(x, y);
            [c[0], c[1], c[2]].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).into_iter().chain([255u8])
        }).collect()
    };
    let mut out = vec![];
    for target in [50.0f64, 100.0, 150.0, 200.0, 250.0] {
        // The darkening in linear light that brings the top's mean encoded brightness to `target` (bisection).
        let mean = |t: f64| {
            let (mut sum, mut n) = (0.0, 0.0);
            for y in (0..h).step_by(7) {
                for x in (0..w).step_by(13) {
                    sum += enc(lin(white(x, y)[1]) * t) * 255.0;
                    n += 1.0;
                }
            }
            sum / n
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
        out.push((format!("ladder {target}"), pack(&|x, y| white(x, y).map(|v| enc(lin(v) * t)))));
    }
    out.push((
        "mixed".into(),
        pack(&|x, y| {
            let m = plain_s(((f64::from(x) + 0.5) / s - 600.0) / 320.0);
            let (a, b) = (white(x, y), dark(x, y));
            [0, 1, 2].map(|k| a[k] * (1.0 - m) + b[k] * m)
        }),
    ));
    out.push((
        "patch".into(),
        pack(&|x, y| {
            let (lx, ly) = ((f64::from(x) + 0.5) / s, (f64::from(y) + 0.5) / s);
            if (700.0..730.0).contains(&lx) && (8.0..34.0).contains(&ly) {
                [0.98; 3]
            } else {
                dark(x, y)
            }
        }),
    ));
    out
}

/// THE BAR'S WEIGHT IS THE SCRIPT'S. For the ladder (five steps of encoded brightness), the mixed top and a narrow
/// bright patch, at 100, 150 and 200 %, a 1440 px wide window: the GPU's w (k = 1, so the shown w is the target) at
/// every frame column is within 0.02 of `tb_smooth.weight`'s, and a top darker than 143.5 everywhere gives w exactly 0.
/// Then the cost of the six passes at 3840 px (4K at 150 %), GPU wall time, 60 runs.
///
/// FALSIFIER (run): `let r = 0;` for `let r = i32(u.par.y);` in `fs_maxf` (no maximum within 48 px): "mixed at 1: the
/// GPU's w is 0.4348 from the script's". Measured: within 0.0105 (the patch at 100 %), the ladder within 0.0005.
#[test]
fn the_bar_weight_is_the_scripts() {
    if !hw_child::run_here(module_path!(), "the_bar_weight_is_the_scripts") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("c2: no GPU adapter - skipping");
        return;
    };
    let mut row = C2Row::new(&device);
    let mut worst = 0.0f64;
    for s in [1.0f64, 1.5, 2.0] {
        let (w, h) = ((1440.0 * s) as u32, (110.0 * s) as u32);
        let tex = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
        let view = tex.create_view(&Default::default());
        let p = C2Params { scale: s as f32, frame_w: w, k: 1.0 };
        let n = p.cells() as usize;
        for (name, px) in pictures(w, h, s) {
            queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            row.reset(&queue, 0.0);
            let mut e = device.create_command_encoder(&Default::default());
            row.encode(&queue, &mut e, &view, [0, 0, w as i32, h as i32], &p).expect("the weight");
            queue.submit([e.finish()]);
            let shown = floats(&device, &queue, row.shown_texture(), n as u32);
            let want = cpu_weight(&px, w as usize, s);
            let (mut mx, mut at) = (0.0f64, 0usize);
            for (x, wv) in want.iter().enumerate() {
                let d = (w_at(&shown, n, f64::from(p.cell_px()), x) - wv).abs();
                if d > mx {
                    mx = d;
                    at = x;
                }
            }
            let wmax = want.iter().copied().fold(0.0, f64::max);
            eprintln!("c2 {name} at {s}: w up to {wmax:.3} (script); GPU vs script largest {mx:.4} at x {at}");
            worst = worst.max(mx);
            assert!(mx <= 0.02, "{name} at {s}: the GPU's w is {mx:.4} from the script's at x {at}");
            if wmax == 0.0 {
                assert!(shown[..n].iter().all(|&v| v == 0.0), "{name} at {s}: a top darker than the threshold gives w exactly 0");
            }
        }
    }
    eprintln!("c2: the GPU's w within {worst:.4} of the script's everywhere");

    // The cost at 4K, 150 %: the six passes over a 3840 px bar, GPU wall time.
    let (w, h) = (3840u32, 165u32);
    let tex = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
    let view = tex.create_view(&Default::default());
    let p = C2Params { scale: 1.5, frame_w: w, k: 0.2 };
    let mut times = vec![];
    for i in 0..61 {
        let t0 = std::time::Instant::now();
        let mut e = device.create_command_encoder(&Default::default());
        row.encode(&queue, &mut e, &view, [0, 0, w as i32, h as i32], &p).expect("the weight");
        queue.submit([e.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        if i > 0 {
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    times.sort_by(f64::total_cmp);
    eprintln!("c2 cost at 3840 px (4K, 150 %): the six passes, submit to done, p50 {:.3} ms, p95 {:.3} ms", times[30], times[57]);
}

/// SOFTEDGE (5 December 2026): A PERSON WHO PICKS "EFFICIENT" in Settings > Display > Look > Glass quality keeps the
/// title bar's deeper shade over bright pictures where it was: the bar's weight measured on a half-size picture (each
/// point one bilinear read of a 2 x 2 block, the box and the bar's rows half as many; `C2Row::set_half`) is, on the
/// ladder, the mixed top and the narrow bright patch at 100, 150 and 200 %, within 0.05 of the script's full-size
/// weight at every frame column, and a top darker than 143.5 everywhere still gives w exactly 0. The worst is printed
/// (`c2 half |`).
///
/// FALSIFIER (run): the half-size pass's box as wide as the full one in points (`half_box` returning `box_px`): every
/// box twice as wide, the narrow patch's weight falls.
#[test]
fn the_bar_weight_on_a_half_size_picture_stays_the_scripts() {
    if !hw_child::run_here(module_path!(), "the_bar_weight_on_a_half_size_picture_stays_the_scripts") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("c2: no GPU adapter - skipping");
        return;
    };
    let mut row = C2Row::new(&device);
    row.set_half(true);
    let mut worst = 0.0f64;
    for s in [1.0f64, 1.5, 2.0] {
        let (w, h) = ((1440.0 * s) as u32, (110.0 * s) as u32);
        let tex = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
        let view = tex.create_view(&Default::default());
        let p = C2Params { scale: s as f32, frame_w: w, k: 1.0 };
        let n = p.cells() as usize;
        for (name, px) in pictures(w, h, s) {
            queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            row.reset(&queue, 0.0);
            let mut e = device.create_command_encoder(&Default::default());
            row.encode(&queue, &mut e, &view, [0, 0, w as i32, h as i32], &p).expect("the weight");
            queue.submit([e.finish()]);
            let shown = floats(&device, &queue, row.shown_texture(), n as u32);
            let want = cpu_weight(&px, w as usize, s);
            let mx = want.iter().enumerate().map(|(x, wv)| (w_at(&shown, n, f64::from(p.cell_px()), x) - wv).abs()).fold(0.0, f64::max);
            eprintln!("c2 half | {name} at {s}: largest {mx:.4} from the script's full-size weight");
            worst = worst.max(mx);
            assert!(mx <= 0.05, "{name} at {s}: the half-size w is {mx:.4} from the script's");
            if want.iter().all(|v| *v == 0.0) {
                assert!(shown[..n].iter().all(|&v| v == 0.0), "{name} at {s}: a dark top still gives w exactly 0");
            }
        }
    }
    eprintln!("c2 half | worst {worst:.4}");
}

/// W EASES WITH THE TONE'S STEP AND SNAPS. From a shown w of 0 towards a bright top's target: one step of k = 0.3 is
/// 0.3 of the way at every cell; the residual texel is the largest |target - next|; within 1/1024 the next w is the
/// target exactly, so the ease ends; and the overlay below the bar is the tone with alpha (T - a0) / (1 - a0) of the
/// shown w (T = a0 + (a1 - a0) w, a0 = 0.75 (1 - d/55)^3, a1 = (1 - d/103)^3), within one level.
///
/// FALSIFIER (run): `if (abs(t - n) < 0.0) { n = t; }` in `fs_ease` (no snap): "the ease ends (residual 0.0000000596
/// after 60 steps)". Measured: 20 steps of 0.3, the overlay within 0.56 of a level.
#[test]
fn w_eases_snaps_and_draws_the_overlay() {
    if !hw_child::run_here(module_path!(), "w_eases_snaps_and_draws_the_overlay") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("c2: no GPU adapter - skipping");
        return;
    };
    let s = 1.5f64;
    let (w, h) = ((1440.0 * s) as u32, (110.0 * s) as u32);
    let tex = texture(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);
    let view = tex.create_view(&Default::default());
    let px = pictures(w, h, s).into_iter().find(|(n, _)| n == "mixed").expect("mixed").1;
    queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    let mut row = C2Row::new(&device);
    let p = C2Params { scale: s as f32, frame_w: w, k: 0.3 };
    let n = p.cells();
    row.reset(&queue, 0.0);
    let step = |row: &mut C2Row, k: f32| {
        let mut e = device.create_command_encoder(&Default::default());
        row.encode(&queue, &mut e, &view, [0, 0, w as i32, h as i32], &C2Params { k, ..p }).expect("the weight");
        queue.submit([e.finish()]);
    };
    step(&mut row, 0.3);
    let target = floats(&device, &queue, row.target_texture(), n);
    let next = floats(&device, &queue, row.shown_texture(), n);
    let resid = floats(&device, &queue, row.resid_texture(), 1)[0];
    let mut want_resid = 0.0f32;
    for c in 0..n as usize {
        assert!((next[c] - 0.3 * target[c]).abs() < 1e-5 || (target[c] - next[c]).abs() < c2::SNAP, "cell {c}: one step is 0.3 of the way ({} of {})", next[c], target[c]);
        want_resid = want_resid.max((target[c] - next[c]).abs());
    }
    assert!((resid - want_resid).abs() < 1e-6, "the residual texel {resid} is the largest |target - next| {want_resid}");
    assert!(resid > 0.3, "premise: the mixed top's bright side has a high target ({resid})");
    let mut steps = 1;
    loop {
        step(&mut row, 0.3);
        steps += 1;
        let r = floats(&device, &queue, row.resid_texture(), 1)[0];
        if r == 0.0 {
            break;
        }
        assert!(steps < 60, "the ease ends (residual {r} after {steps} steps)");
    }
    let shown = floats(&device, &queue, row.shown_texture(), n);
    assert_eq!(shown, target, "snapped: the shown w is the target exactly");
    eprintln!("c2: eased from 0 to the target in {steps} steps of 0.3, then exactly the target");

    // The overlay from the title bar's bottom (row 66 at 150 %) to 103 px (row 155), drawn from that w.
    let (first, rows) = (66u32, 155u32 - 66);
    let tone = [0.1f32, 0.12, 0.2];
    let o = texture(&device, w, rows, wgpu::TextureFormat::Rgba8Unorm);
    let mut e = device.create_command_encoder(&Default::default());
    row.encode_overlay(&queue, &mut e, &o, &p, &C2Overlay { first_row: first, rows, shade_edge: 0.75, length: 55.0, tone }).expect("the overlay");
    queue.submit([e.finish()]);
    let got = read(&device, &queue, &o, w, rows, 4);
    let cube = |d: f64, l: f64| if d >= l { 0.0 } else { (1.0 - d / l).powi(3) };
    let mut worst = 0.0f64;
    for y in 0..rows {
        let d = (f64::from(first + y) + 0.5) / s;
        for x in (0..w).step_by(5) {
            let wv = w_at(&shown, n as usize, f64::from(p.cell_px()), x as usize);
            let (a0, a1) = (0.75 * cube(d, 55.0), cube(d, 103.0));
            let t = a0 + (a1 - a0) * wv;
            let ao = ((t - a0) / (1.0 - a0)).clamp(0.0, 1.0);
            let i = ((y * w + x) * 4) as usize;
            let a = (f64::from(got[i + 3]) - ao * 255.0).abs();
            worst = worst.max(a);
            for k in 0..3 {
                assert!((f64::from(got[i + k]) - f64::from(tone[k]) * 255.0).abs() <= 1.0, "({x}, {y}): the overlay's colour is the tone");
            }
        }
    }
    eprintln!("c2: the overlay's alpha within {worst:.2} of a level of (T - a0) / (1 - a0)");
    assert!(worst <= 1.0, "the overlay's alpha is {worst:.2} levels from (T - a0) / (1 - a0)");
}

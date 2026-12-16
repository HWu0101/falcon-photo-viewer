//! The soft edge's proof on a real GPU (step A3a of the big round, 15 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-A3a-engine.md`, "The finish line"). Every row
//! draws offscreen into a texture and reads it back; no window. Generated pictures only. Each row that
//! reaches the driver runs in its own process under the time limit (`hw_child`), and skips, saying so,
//! when the machine has no GPU.
//!
//! The CPU reference (`reference`) computes the DEFINITION directly and shares no code with the pass:
//! for each changed row, the discrete Gaussian with that row's sigma (sampled at whole pixel offsets,
//! normalised, out to 6 sigma) down the picture, then across, the picture mirrored about the frame's edge
//! pixels, then the shade; past the fade, the picture itself.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::soft_edge::{self, Curve, EdgeBand, EdgePart, EdgeSide, EdgeSource, EdgeTarget, SoftEdgeRenderer, Work};

const T2: f32 = 85.0366;
/// The tone the definition rows use (the pale sample's, #111D2C).
const TONE: [f32; 3] = [17.0 / 255.0, 29.0 / 255.0, 44.0 / 255.0];

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

// ───────────────────────────── generated pictures ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Noise,
    Checker,
    Gradient,
    Spots,
    /// Flat, with one sharp edge parallel to the band's edge at local row `e` (colour A before, B after).
    Edge(i64),
}

impl Kind {
    fn name(self) -> String {
        match self {
            Kind::Noise => "noise".into(),
            Kind::Checker => "checker".into(),
            Kind::Gradient => "gradient".into(),
            Kind::Spots => "spots".into(),
            Kind::Edge(e) => format!("edge@{e}"),
        }
    }
}

const PICTURES: [Kind; 4] = [Kind::Noise, Kind::Checker, Kind::Gradient, Kind::Spots];

#[derive(Clone)]
struct Pic {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

impl Pic {
    fn at(&self, x: i64, y: i64) -> [u8; 4] {
        let i = ((y as usize) * self.w as usize + x as usize) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 >> 8
    }
}

fn picture(kind: Kind, w: u32, h: u32, band: &EdgeBand) -> Pic {
    let mut rng = Lcg(0x5eed ^ w ^ (h << 12));
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    let (o, di, _) = band.local_map();
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
            let px: [u8; 3] = match kind {
                Kind::Noise => [rng.next() as u8, rng.next() as u8, rng.next() as u8],
                Kind::Checker => {
                    if ((x / 4) + (y / 4)) % 2 == 0 {
                        [30, 200, 90]
                    } else {
                        [220, 40, 160]
                    }
                }
                Kind::Gradient => [
                    (40.0 + 170.0 * fx).round() as u8,
                    (60.0 + 150.0 * fy).round() as u8,
                    (128.0 + 70.0 * (fx * 5.0 + fy * 3.0).sin()).round() as u8,
                ],
                Kind::Spots => {
                    if rng.next().is_multiple_of(260) {
                        [250, 246, 236]
                    } else {
                        [12, 14, 19]
                    }
                }
                Kind::Edge(e) => {
                    // local row of this frame pixel along the depth axis
                    let li = (x as i64 - o[0]) * di[0] + (y as i64 - o[1]) * di[1];
                    if li < e {
                        [40, 60, 90]
                    } else {
                        [200, 190, 170]
                    }
                }
            };
            rgba[i..i + 3].copy_from_slice(&px);
        }
    }
    // A few bright 2-px spots next to each other, so a spot can smear into a streak if anything is off.
    if kind == Kind::Spots {
        for _ in 0..(w * h / 900) {
            let (x, y) = ((rng.next() % w) as usize, (rng.next() % h) as usize);
            for (dx, dy) in [(0usize, 0usize), (1, 0), (0, 1)] {
                let (xx, yy) = ((x + dx).min(w as usize - 1), (y + dy).min(h as usize - 1));
                let i = (yy * w as usize + xx) * 4;
                rgba[i..i + 3].copy_from_slice(&[255, 255, 250]);
            }
        }
    }
    Pic { w, h, rgba }
}

// ───────────────────────────── the bands ─────────────────────────────

/// The four bands of the brief, laid out in a generated frame at `scale`: each band's rectangle spans
/// its frame's whole width across (so the across mirror is exercised at both ends) and starts at the
/// frame's edge (the depth mirror), with 6 rows past the fade's end, and the frame reaches 4 sigmas past
/// the fade. The show handle's edge is drawn from the right here, so the four rows cover all four sides.
fn case(name: &str, scale: f32) -> (EdgeBand, (u32, u32)) {
    let across = 160u32;
    let (length, sigma, blur, shade_edge, shade, from) = match name {
        "top" => (55.0, 40.0, Curve::Cubic, 0.75, Curve::Cubic, EdgeSide::Top),
        "bottom" => (108.0, 40.0, Curve::Plateau { t: T2, p: 2.5 }, 0.75, Curve::Plateau { t: T2, p: 2.5 }, EdgeSide::Bottom),
        // The dock for three columns (392) + 16.
        "side" => (408.0, 40.0, Curve::Plateau { t: T2, p: 2.5 }, 0.75, Curve::Smoothstep, EdgeSide::Left),
        "handle" => (170.0, 13.0, Curve::Cubic, 0.50, Curve::Cubic, EdgeSide::Right),
        _ => panic!("no band {name}"),
    };
    let depth = (length * scale).ceil() as u32 + 6;
    let frame_depth = depth + (4.0 * sigma * scale).ceil() as u32 + 16;
    let (rect, frame) = match from {
        EdgeSide::Top => ([0, 0, across, depth], (across, frame_depth)),
        EdgeSide::Bottom => ([0, frame_depth - depth, across, depth], (across, frame_depth)),
        EdgeSide::Left => ([0, 0, depth, across], (frame_depth, across)),
        EdgeSide::Right => ([frame_depth - depth, 0, depth, across], (frame_depth, across)),
    };
    (EdgeBand { rect, from, length, scale, sigma_edge: sigma, blur, shade_edge, shade, tone: TONE }, frame)
}

// ───────────────────────────── the reference ─────────────────────────────

/// The curves, written again from the definition (not the crate's).
fn curve(c: Curve, d: f64, l: f64) -> f64 {
    if d >= l {
        return 0.0;
    }
    let u = 1.0 - d / l;
    match c {
        Curve::Cubic => u * u * u,
        Curve::Smoothstep => u * u * (3.0 - 2.0 * u),
        Curve::Plateau { t, p } => {
            let (t, p) = (t as f64, p as f64);
            let x = ((l - d) / t).min(1.0);
            x.powf(p) * (1.0 + p - p * x)
        }
    }
}

fn mirror(i: i64, n: i64) -> i64 {
    if n <= 1 {
        return 0;
    }
    let p = 2 * (n - 1);
    let m = i.rem_euclid(p);
    if m >= n {
        p - m
    } else {
        m
    }
}

/// How the reference treats the frame's edges: the definition (mirror), or a clamp (to show the
/// mirror test has teeth).
#[derive(Clone, Copy, PartialEq)]
enum Border {
    Mirror,
    Clamp,
}

/// The definition, per pixel of the band's rectangle (row-major in frame order), RGBA 0..1. With
/// `blur: false` the rows are not blurred, with `shade: false` not shaded.
fn reference(pic: &Pic, band: &EdgeBand, border: Border, blur: bool, shade: bool) -> Vec<[f64; 4]> {
    let (o, di, da) = band.local_map();
    let (rows, cols) = band.local_size();
    let l = band.length as f64;
    let sc = band.scale as f64;
    let d = |i: i64| (i as f64 + 0.5) / sc;
    let changed = (0..rows).take_while(|&i| d(i) < l).count() as i64;
    let sig: Vec<f64> = (0..changed)
        .map(|i| if blur { band.sigma_edge as f64 * sc * curve(band.blur, d(i), l) } else { 0.0 })
        .collect();
    let alpha: Vec<f64> = (0..changed).map(|i| if shade { band.shade_edge as f64 * curve(band.shade, d(i), l) } else { 0.0 }).collect();
    let rad = |s: f64| if s < 1e-6 { 0 } else { (6.0 * s).ceil() as i64 + 1 };
    let m = sig.iter().map(|&s| rad(s)).max().unwrap_or(0) + 1;
    // The band-local picture with margins, the frame's border rule applied (RGB, f64).
    let (er, ec) = (rows + 2 * m, cols + 2 * m);
    let mut ext = vec![0.0f64; (er * ec * 3) as usize];
    for li in -m..rows + m {
        for la in -m..cols + m {
            let fx = o[0] + li * di[0] + la * da[0];
            let fy = o[1] + li * di[1] + la * da[1];
            let (x, y) = match border {
                Border::Mirror => (mirror(fx, pic.w as i64), mirror(fy, pic.h as i64)),
                Border::Clamp => (fx.clamp(0, pic.w as i64 - 1), fy.clamp(0, pic.h as i64 - 1)),
            };
            let p = pic.at(x, y);
            let at = (((li + m) * ec + la + m) * 3) as usize;
            for c in 0..3 {
                ext[at + c] = p[c] as f64 / 255.0;
            }
        }
    }
    let tone = band.tone.map(|v| v as f64);
    let stride = (ec * 3) as usize;
    let rows_out: Vec<Vec<[f64; 3]>> = {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let chunk = ((rows as usize).div_ceil(threads)).max(1);
        let ext = &ext;
        let sig = &sig;
        let alpha = &alpha;
        std::thread::scope(|sc| {
            let hs: Vec<_> = (0..rows)
                .collect::<Vec<i64>>()
                .chunks(chunk)
                .map(|part| {
                    let part = part.to_vec();
                    sc.spawn(move || {
                        let mut out = Vec::with_capacity(part.len());
                        let mut v = vec![0.0f64; stride];
                        for i in part {
                            let mut row = vec![[0.0f64; 3]; cols as usize];
                            if i >= changed || sig[i as usize] <= 0.0 {
                                let base = ((i + m) * ec + m) as usize * 3;
                                for a in 0..cols as usize {
                                    for c in 0..3 {
                                        row[a][c] = ext[base + a * 3 + c];
                                    }
                                }
                            } else {
                                let s = sig[i as usize];
                                let r = rad(s);
                                let w: Vec<f64> = (-r..=r).map(|t| (-0.5 * (t as f64 / s).powi(2)).exp()).collect();
                                let ws: f64 = w.iter().sum();
                                v.iter_mut().for_each(|x| *x = 0.0);
                                for (t, &wt) in (-r..=r).zip(&w) {
                                    let src = &ext[((i + m + t) as usize) * stride..((i + m + t) as usize + 1) * stride];
                                    for (acc, x) in v.iter_mut().zip(src) {
                                        *acc += wt * x;
                                    }
                                }
                                for a in 0..cols {
                                    for c in 0..3 {
                                        let mut acc = 0.0;
                                        for (t, &wt) in (-r..=r).zip(&w) {
                                            acc += wt * v[((a + m + t) * 3) as usize + c];
                                        }
                                        row[a as usize][c] = acc / (ws * ws);
                                    }
                                }
                            }
                            if i < changed {
                                let al = alpha[i as usize];
                                for px in row.iter_mut() {
                                    for c in 0..3 {
                                        px[c] = px[c] * (1.0 - al) + tone[c] * al;
                                    }
                                }
                            }
                            out.push((i, row));
                        }
                        out
                    })
                })
                .collect();
            let mut all = vec![Vec::new(); rows as usize];
            for h in hs {
                for (i, row) in h.join().expect("reference thread") {
                    all[i as usize] = row;
                }
            }
            all
        })
    };
    // Into the rectangle's frame order.
    let [rx, ry, rw, rh] = band.rect.map(|v| v as i64);
    let mut out = vec![[0.0; 4]; (rw * rh) as usize];
    for y in 0..rh {
        for x in 0..rw {
            let rel = [rx + x - o[0], ry + y - o[1]];
            let i = rel[0] * di[0] + rel[1] * di[1];
            let a = rel[0] * da[0] + rel[1] * da[1];
            let p = rows_out[i as usize][a as usize];
            out[(y * rw + x) as usize] = [p[0], p[1], p[2], 1.0];
        }
    }
    out
}

// ───────────────────────────── the GPU side ─────────────────────────────

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, pic: &Pic, format: wgpu::TextureFormat) -> wgpu::Texture {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("soft-edge-test-frame"),
        size: wgpu::Extent3d { width: pic.w, height: pic.h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let bytes: Vec<u8> = if format == wgpu::TextureFormat::Bgra8Unorm {
        pic.rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    } else {
        pic.rgba.clone()
    };
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pic.w * 4), rows_per_image: Some(pic.h) },
        wgpu::Extent3d { width: pic.w, height: pic.h, depth_or_array_layers: 1 },
    );
    tex
}

fn blank(device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("soft-edge-test-target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn f16_to_f32(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((h >> 10) & 0x1f) as i32;
    let m = (h & 0x3ff) as f32;
    s * match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

/// The raw bytes of a texture (rows tightly packed).
fn read_bytes(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let bpp = tex.format().block_copy_size(None).expect("a plain colour format");
    let row = (w * bpp).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((w * h * bpp) as usize);
    for y in 0..h {
        out.extend_from_slice(&data[(y * row) as usize..(y * row + w * bpp) as usize]);
    }
    out
}

/// A texture as RGBA 0..1 per pixel.
fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<[f32; 4]> {
    let b = read_bytes(device, queue, tex);
    match tex.format() {
        wgpu::TextureFormat::Rgba8Unorm => b.chunks_exact(4).map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, p[3] as f32 / 255.0]).collect(),
        wgpu::TextureFormat::Bgra8Unorm => {
            b.chunks_exact(4).map(|p| [p[2] as f32 / 255.0, p[1] as f32 / 255.0, p[0] as f32 / 255.0, p[3] as f32 / 255.0]).collect()
        }
        wgpu::TextureFormat::Rgba16Float => b
            .chunks_exact(8)
            .map(|p| {
                let h = |i: usize| f16_to_f32(u16::from_le_bytes([p[2 * i], p[2 * i + 1]]));
                [h(0), h(1), h(2), h(3)]
            })
            .collect(),
        wgpu::TextureFormat::Rgba32Float => b
            .chunks_exact(16)
            .map(|p| {
                let f = |i: usize| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]);
                [f(0), f(1), f(2), f(3)]
            })
            .collect(),
        f => panic!("no reader for {f:?}"),
    }
}

/// The band's rectangle out of a frame-sized readback.
fn rect_of<T: Copy>(px: &[T], frame_w: u32, r: [u32; 4]) -> Vec<T> {
    let mut out = Vec::with_capacity((r[2] * r[3]) as usize);
    for y in r[1]..r[1] + r[3] {
        let at = (y * frame_w + r[0]) as usize;
        out.extend_from_slice(&px[at..at + r[2] as usize]);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Src {
    /// The whole frame is the source.
    Whole,
    /// Only the band's read rectangle is copied out of the frame (as the wiring will do).
    ReadRect,
}

/// Draws `bands` from a frame holding `pic` into a frame-sized target of `target_format` (cleared, or
/// filled with `fill`). Returns the target texture.
fn draw(
    r: &mut SoftEdgeRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pic: &Pic,
    frame_format: wgpu::TextureFormat,
    bands: &[EdgeBand],
    target_format: wgpu::TextureFormat,
    src: Src,
    fill: Option<&Pic>,
) -> wgpu::Texture {
    let frame = upload(device, queue, pic, frame_format);
    let target = match fill {
        Some(f) => upload(device, queue, f, target_format),
        None => blank(device, (pic.w, pic.h), target_format),
    };
    let mut enc = device.create_command_encoder(&Default::default());
    let (src_tex, frame_rect) = match src {
        Src::Whole => (frame.clone(), [0, 0, pic.w, pic.h]),
        Src::ReadRect => {
            let mut u: Option<[u32; 4]> = None;
            for b in bands {
                if let Some(rr) = soft_edge::band_read_rect(b, (pic.w, pic.h)).unwrap() {
                    u = Some(match u {
                        None => rr,
                        Some(a) => {
                            let x0 = a[0].min(rr[0]);
                            let y0 = a[1].min(rr[1]);
                            let x1 = (a[0] + a[2]).max(rr[0] + rr[2]);
                            let y1 = (a[1] + a[3]).max(rr[1] + rr[3]);
                            [x0, y0, x1 - x0, y1 - y0]
                        }
                    });
                }
            }
            let rr = u.unwrap_or([0, 0, 1, 1]);
            let t = blank(device, (rr[2] + 7, rr[3] + 3), frame_format);
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &frame, mip_level: 0, origin: wgpu::Origin3d { x: rr[0], y: rr[1], z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: rr[2], height: rr[3], depth_or_array_layers: 1 },
            );
            (t, rr)
        }
    };
    let sview = src_tex.create_view(&Default::default());
    let tview = target.create_view(&Default::default());
    let source = EdgeSource { view: &sview, size: (src_tex.width(), src_tex.height()), frame_rect };
    let tgt = EdgeTarget { view: &tview, format: target_format, size: (pic.w, pic.h), origin: [0, 0] };
    r.encode(queue, &mut enc, &source, bands, &tgt, None).expect("encode");
    queue.submit([enc.finish()]);
    target
}

/// Largest and mean absolute difference over the changed rows' RGB, in 1/255. With the environment
/// variable `SOFT_EDGE_WHERE` set, it also prints where the largest one is (local row and column).
fn diff(got: &[[f32; 4]], want: &[[f64; 4]], band: &EdgeBand) -> (f64, f64) {
    let changed = band.changed_rows();
    let (o, di, da) = band.local_map();
    let [rx, ry, rw, _] = band.rect.map(|v| v as i64);
    let (mut max, mut sum, mut n) = (0.0f64, 0.0f64, 0usize);
    let mut at = (0i64, 0i64);
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        let (x, y) = (rx + k as i64 % rw, ry + k as i64 / rw);
        let i = (x - o[0]) * di[0] + (y - o[1]) * di[1];
        if i >= changed {
            continue;
        }
        for c in 0..3 {
            let d = (g[c] as f64 - w[c]).abs() * 255.0;
            if d > max {
                at = (i, (x - o[0]) * da[0] + (y - o[1]) * da[1]);
            }
            max = max.max(d);
            sum += d;
            n += 1;
        }
    }
    if std::env::var_os("SOFT_EDGE_WHERE").is_some() {
        eprintln!("    largest difference at local row {}, column {}", at.0, at.1);
    }
    (max, sum / n.max(1) as f64)
}

// ───────────────────────────── the rows ─────────────────────────────

/// Every pipeline compiles (the shader-compile check for `soft_edge.wgsl`: naga validates it at module and
/// pipeline creation), for the window's two formats and the half-float target. FALSIFIER: any WGSL
/// error, a binding the layout lacks, or an entry point renamed.
#[test]
fn soft_edge_pipelines_build() {
    if !hw_child::run_here(module_path!(), "soft_edge_pipelines_build") {
        return;
    }
    let Some((device, _queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    for f in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba16Float] {
        r.prepare(f);
    }
    assert_eq!(r.pipeline_count(), 7 + 3, "seven work pipelines and one compose pipeline per target format");
}

/// TEST 1, AGAINST THE DEFINITION, for one band at the three scales and the four pictures: the largest
/// and the mean absolute difference from the CPU reference, in the window's format (8-bit) and, to show
/// the pass's own error without the output's rounding, in a half-float target. Bound: 8-bit largest at
/// most 2 of 255 and mean under 0.5; half-float largest at most 1 of 255 (the output's own rounding is
/// up to 0.5 of the 8-bit number; one step of an 8-bit display is invisible across a soft gradient).
fn against_the_definition(name: &str) {
    against_the_definition_at(name, Work::FULL, (2.0, 1.0));
}

/// [`against_the_definition`] with the renderer at `work`; `bound`: the 8-bit and the half-float largest differences
/// allowed (the 8-bit mean stays under 0.5). Returns the worst (8-bit largest, 8-bit mean, half-float largest).
fn against_the_definition_at(name: &str, work: Work, bound: (f64, f64)) -> (f64, f64, f64) {
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return (0.0, 0.0, 0.0);
    };
    let mut r = SoftEdgeRenderer::new(&device);
    r.set_work(work);
    let mut worst = (0.0f64, 0.0f64, 0.0f64);
    for scale in [1.0f32, 1.5, 2.0] {
        let (band, frame) = case(name, scale);
        for kind in PICTURES {
            let pic = picture(kind, frame.0, frame.1, &band);
            let want = reference(&pic, &band, Border::Mirror, true, true);
            let t8 = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm, &[band], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
            let g8 = rect_of(&read_rgba(&device, &queue, &t8), frame.0, band.rect);
            let t16 = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm, &[band], wgpu::TextureFormat::Rgba16Float, Src::ReadRect, None);
            let g16 = rect_of(&read_rgba(&device, &queue, &t16), frame.0, band.rect);
            let (m8, a8) = diff(&g8, &want, &band);
            let (m16, a16) = diff(&g16, &want, &band);
            eprintln!("TEST1 | {name:6} | {scale:.1} | {:8} | 8-bit max {m8:.3} mean {a8:.3} | half max {m16:.3} mean {a16:.3}", kind.name());
            worst = (worst.0.max(m8), worst.1.max(a8), worst.2.max(m16));
            assert!(m8 <= bound.0 && a8 < 0.5, "{name} x{scale} {}: 8-bit max {m8:.3}, mean {a8:.3}", kind.name());
            assert!(m16 <= bound.1, "{name} x{scale} {}: half-float max {m16:.3}", kind.name());
        }
    }
    eprintln!("TEST1 | {name:6} | worst 8-bit max {:.3}, mean {:.3}; half max {:.3}", worst.0, worst.1, worst.2);
    worst
}

// FALSIFIERS for the four rows below, each run (`agent_scratch/library_build/a3a/falsify.sh`) and seen to
// redden all four: drop the pyramid's pre-blur from sigma_v; leave the B-spline's variance in sigma_h;
// mirror with the edge pixel repeated (`... b a | a b ...`); evaluate a level's vertical kernel at the
// level's texel centre instead of the row's own position; leave out the shade; let a level's pyramid
// stop at the band's own columns; read every band's mix table from offset 0. Upsampling a reduced
// level bilinearly instead of with the B-spline reddens the top, bottom and side rows (the show
// handle's sigma 13 stays under the bound).
#[test]
fn definition_top_band() {
    if !hw_child::run_here(module_path!(), "definition_top_band") {
        return;
    }
    against_the_definition("top");
}

#[test]
fn definition_bottom_band() {
    if !hw_child::run_here(module_path!(), "definition_bottom_band") {
        return;
    }
    against_the_definition("bottom");
}

#[test]
fn definition_side_band() {
    if !hw_child::run_here(module_path!(), "definition_side_band") {
        return;
    }
    against_the_definition("side");
}

#[test]
fn definition_handle_band() {
    if !hw_child::run_here(module_path!(), "definition_handle_band") {
        return;
    }
    against_the_definition("handle");
}

/// SOFTEDGE (5 December 2026): A PERSON WHO PICKS "EFFICIENT" in Settings > Display > Look > Glass quality sees the same
/// soft edge: every band, at the three scales and
/// on the four pictures, drawn at [`Work::EFFICIENT`] (the coarser levels a little earlier, `SMIN` 0.7; kernels to 3.0
/// sigmas; the B-spline as two bilinear reads) stays within the Full rows' bound of the definition in the window's 8-bit
/// format (largest at most 2 of 255, mean under 0.5), and within 1.5 of 255 in a half-float target (Full's 1.0 plus
/// the two precision changes, priced at about one level). The worst figures are printed (`EFFICIENT |`).
///
/// FALSIFIER (run): the bilinear B-spline's reads without the texel centre's `+ 0.5` (`level_at` in `soft_edge.wgsl`):
/// every reduced level read half a texel off.
#[test]
fn definition_at_efficient() {
    if !hw_child::run_here(module_path!(), "definition_at_efficient") {
        return;
    }
    let mut worst = (0.0f64, 0.0f64, 0.0f64);
    for name in ["top", "bottom", "side", "handle"] {
        let w = against_the_definition_at(name, Work::EFFICIENT, (2.0, 1.5));
        worst = (worst.0.max(w.0), worst.1.max(w.1), worst.2.max(w.2));
    }
    eprintln!("EFFICIENT | worst over the four bands: 8-bit max {:.3}, mean {:.3}; half max {:.3}", worst.0, worst.1, worst.2);
}

/// SOFTEDGE: AT EFFICIENT THE TITLE BAR'S AND THE FILMSTRIP'S EDGES COME FROM ONE HAND-OVER. Both bands' parts of the
/// frame copied one under the other into ONE source and drawn in ONE encode (`encode_parts`) give what each band drawn
/// alone from its own copy gives: at Full byte for byte; at Efficient within one level of 255 (its B-spline's bilinear
/// reads are rounded by the chip's filter at the level's place in its atlas, which differs between one encode and two;
/// measured 17 bytes of the title bar's band differing, by one level). And the one encode records the passes of one band
/// (`passes_for` of both: the pyramid's levels, the two blurs, the compose and the mean's two), where the two encodes
/// record two bands' worth.
///
/// FALSIFIER (run): `src_at` without the part's place in the source (`t + D.opts.xy` written `t`): the filmstrip's band
/// reads the title bar's part.
#[test]
fn both_bars_in_one_encode_draw_what_each_draws_alone() {
    if !hw_child::run_here(module_path!(), "both_bars_in_one_encode_draw_what_each_draws_alone") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let scale = 1.5f32;
    let (w, h) = (420u32, 640u32);
    let top_rows = (55.0 * scale - 0.5).ceil() as u32;
    let film_rows = (108.0 * scale - 0.5).ceil() as u32;
    let top = EdgeBand { rect: [0, 0, w, top_rows], from: EdgeSide::Top, length: 55.0, scale, sigma_edge: 40.0, blur: Curve::Cubic, shade_edge: 0.75, shade: Curve::Cubic, tone: TONE };
    let film = EdgeBand { rect: [0, h - film_rows, w, film_rows], from: EdgeSide::Bottom, length: 108.0, scale, sigma_edge: 40.0, blur: Curve::Cubic, shade_edge: 0.75, shade: Curve::Cubic, tone: [0.2, 0.1, 0.05] };
    let pic = picture(Kind::Noise, w, h, &top);
    let frame = upload(&device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm);
    for work in [Work::FULL, Work::EFFICIENT] {
        let mut r = SoftEdgeRenderer::new(&device);
        r.set_work(work);
        let reads: Vec<[u32; 4]> = [top, film].iter().map(|b| soft_edge::band_read_rect_with(b, (w, h), &work).unwrap().expect("reads")).collect();
        // Each alone, from its own copy, into its own target.
        let mut alone = Vec::new();
        let mut alone_passes = 0;
        for (b, rr) in [top, film].iter().zip(&reads) {
            let src = blank(&device, (rr[2], rr[3]), wgpu::TextureFormat::Bgra8Unorm);
            let tgt = blank(&device, (w, h), wgpu::TextureFormat::Rgba8Unorm);
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &frame, mip_level: 0, origin: wgpu::Origin3d { x: rr[0], y: rr[1], z: 0 }, aspect: wgpu::TextureAspect::All },
                src.as_image_copy(),
                wgpu::Extent3d { width: rr[2], height: rr[3], depth_or_array_layers: 1 },
            );
            let (sv, tv) = (src.create_view(&Default::default()), tgt.create_view(&Default::default()));
            let info = r
                .encode(&queue, &mut enc, &EdgeSource { view: &sv, size: (rr[2], rr[3]), frame_rect: *rr }, &[*b], &EdgeTarget { view: &tv, format: wgpu::TextureFormat::Rgba8Unorm, size: (w, h), origin: [0, 0] }, None)
                .expect("one band");
            queue.submit([enc.finish()]);
            assert_eq!(info.passes, soft_edge::passes_for(&[*b], &work).unwrap(), "one band's passes");
            alone_passes += info.passes;
            alone.push(rect_of(&read_rgba(&device, &queue, &tgt), w, b.rect));
        }
        // Both from ONE copy (the title bar's part at texel (0, 0), the filmstrip's under it), in ONE encode.
        let both_src = blank(&device, (reads[0][2].max(reads[1][2]), reads[0][3] + reads[1][3]), wgpu::TextureFormat::Bgra8Unorm);
        let tgt = blank(&device, (w, h), wgpu::TextureFormat::Rgba8Unorm);
        let mut enc = device.create_command_encoder(&Default::default());
        let places = [0u32, reads[0][3]];
        for (rr, y) in reads.iter().zip(places) {
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &frame, mip_level: 0, origin: wgpu::Origin3d { x: rr[0], y: rr[1], z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &both_src, mip_level: 0, origin: wgpu::Origin3d { x: 0, y, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: rr[2], height: rr[3], depth_or_array_layers: 1 },
            );
        }
        let parts = [
            EdgePart { band: top, frame_rect: reads[0], texel: [0, 0], origin: [0, 0] },
            EdgePart { band: film, frame_rect: reads[1], texel: [0, places[1]], origin: [0, 0] },
        ];
        let (sv, tv) = (both_src.create_view(&Default::default()), tgt.create_view(&Default::default()));
        let info = r
            .encode_parts(&queue, &mut enc, &sv, (both_src.width(), both_src.height()), &parts, &EdgeTarget { view: &tv, format: wgpu::TextureFormat::Rgba8Unorm, size: (w, h), origin: [0, 0] }, None)
            .expect("both bands");
        queue.submit([enc.finish()]);
        let px = read_rgba(&device, &queue, &tgt);
        let bound = if work.bspline_bilinear { 1.0 } else { 0.0 };
        for (b, want) in [top, film].iter().zip(&alone) {
            let got = rect_of(&px, w, b.rect);
            let worst = got.iter().zip(want).flat_map(|(a, b)| (0..4).map(move |c| ((a[c] - b[c]).abs() * 255.0).round() as f64)).fold(0.0, f64::max);
            let n = got.iter().zip(want).filter(|(a, b)| a != b).count();
            eprintln!("ONE HAND-OVER | {work:?}: the band at {:?}: {n} pixels differ from it drawn alone, largest {worst} of 255", b.rect);
            assert!(worst <= bound, "{work:?}: the band at {:?} drawn with the other differs from it drawn alone by {worst} of 255 ({n} pixels)", b.rect);
        }
        let both = soft_edge::passes_for(&[top, film], &work).unwrap();
        eprintln!("ONE HAND-OVER | {work:?}: alone {alone_passes} passes in two encodes; together {} passes in one", info.passes);
        assert_eq!(info.passes, both, "the one encode's passes");
        assert!(both < alone_passes, "together the two bands share their passes");
    }
}

/// TEST 2, NO LINE WHERE THE BLUR ENDS: rows at and past the fade's end are bit-identical to the source
/// (8-bit frame into an 8-bit target, both orders of channels), and the last changed row differs from the
/// source by less than 1 of 255 (measured in a half-float target, so the bound is not hidden by the
/// 8-bit rounding). FALSIFIERS (run): the compose pass's `i >= changed` written `i > changed` (the
/// first row past the fade then takes a table entry); rows with no blur sent through the half-float
/// levels instead of reading the source.
#[test]
fn no_line_where_the_blur_ends() {
    if !hw_child::run_here(module_path!(), "no_line_where_the_blur_ends") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    for name in ["top", "bottom", "side", "handle"] {
        for scale in [1.0f32, 1.5, 2.0] {
            let (band, frame) = case(name, scale);
            let changed = band.changed_rows();
            let (o, di, _) = band.local_map();
            let mut worst_last = 0.0f64;
            for kind in PICTURES {
                let pic = picture(kind, frame.0, frame.1, &band);
                for fmt in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm] {
                    let t = draw(&mut r, &device, &queue, &pic, fmt, &[band], fmt, Src::ReadRect, None);
                    let got = read_bytes(&device, &queue, &t);
                    let frame_bytes = read_bytes(&device, &queue, &upload(&device, &queue, &pic, fmt));
                    let [rx, ry, rw, rh] = band.rect;
                    let mut past = 0usize;
                    for y in ry..ry + rh {
                        for x in rx..rx + rw {
                            let i = (x as i64 - o[0]) * di[0] + (y as i64 - o[1]) * di[1];
                            if i >= changed {
                                let at = ((y * frame.0 + x) * 4) as usize;
                                assert_eq!(got[at..at + 4], frame_bytes[at..at + 4], "{name} x{scale} {} {fmt:?}: row {i} past the fade at ({x}, {y})", kind.name());
                                past += 1;
                            }
                        }
                    }
                    assert!(past >= 6 * band.local_size().1 as usize, "the rectangle holds rows past the fade");
                }
                let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[band], wgpu::TextureFormat::Rgba16Float, Src::ReadRect, None);
                let got = read_rgba(&device, &queue, &t);
                let [rx, ry, rw, rh] = band.rect;
                for y in ry..ry + rh {
                    for x in rx..rx + rw {
                        let i = (x as i64 - o[0]) * di[0] + (y as i64 - o[1]) * di[1];
                        if i == changed - 1 {
                            let g = got[(y * frame.0 + x) as usize];
                            let s = pic.at(x as i64, y as i64);
                            for c in 0..3 {
                                worst_last = worst_last.max((g[c] as f64 - s[c] as f64 / 255.0).abs() * 255.0);
                            }
                        }
                    }
                }
            }
            eprintln!("TEST2 | {name:6} | {scale:.1} | rows from {changed} on bit-identical | last changed row (#{}) differs by at most {worst_last:.4} of 255", changed - 1);
            assert!(worst_last < 1.0, "{name} x{scale}: the last changed row differs by {worst_last:.4}");
        }
    }
}

/// The rows (local) where a band's rows cross-fade between two levels, the middle of each run.
fn crossfade_rows(band: &EdgeBand) -> Vec<(i64, usize)> {
    let mut out = Vec::new();
    let mut run: Option<(i64, i64, usize)> = None;
    for i in 0..band.changed_rows() {
        let (k, _, w1) = soft_edge::level_mix(band.sigma_device(i));
        if w1 > 0.0 {
            run = Some(match run {
                Some((a, _, kk)) if kk == k => (a, i, k),
                Some((a, b, kk)) => {
                    out.push(((a + b) / 2, kk));
                    (i, i, k)
                }
                None => (i, i, k),
            });
        } else if let Some((a, b, kk)) = run.take() {
            out.push(((a + b) / 2, kk));
        }
    }
    if let Some((a, b, kk)) = run {
        out.push(((a + b) / 2, kk));
    }
    out
}

/// TEST 3, NO BAND ACROSS THE FADE: on the smooth gradient, and on flat pictures with one sharp edge
/// parallel to the band's edge placed inside the fade, at the middle of each cross-fade between two
/// pyramid levels, the output's change from one row to the next never exceeds the reference's own by
/// more than 0.5 of 255 (measured in a half-float target; its rounding alone gives about 0.25).
/// FALSIFIERS (run): drop the pyramid's pre-blur (each level then blurs by a different amount, which
/// steps where the levels hand over); evaluate a level's vertical kernel at the level's texel centre
/// (rows inside one texel then share a value). Not caught, measured: a HARD switch between levels
/// instead of the cross-fade gives at most 0.35 of 255 here (0.33 with it), because both levels are
/// accurate where they hand over; the cross-fade is kept as the design's guarantee, not because a
/// seam was measured.
#[test]
fn no_band_across_the_fade() {
    if !hw_child::run_here(module_path!(), "no_band_across_the_fade") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    let runs: [(&str, f32); 6] = [("top", 1.0), ("top", 1.5), ("top", 2.0), ("bottom", 1.5), ("side", 1.5), ("handle", 1.5)];
    for (name, scale) in runs {
        let (band, frame) = case(name, scale);
        let mut kinds = vec![Kind::Gradient];
        let xf = crossfade_rows(&band);
        kinds.extend(xf.iter().map(|&(i, _)| Kind::Edge(i)));
        kinds.push(Kind::Edge(band.changed_rows() / 2));
        let (rows, cols) = band.local_size();
        let changed = band.changed_rows();
        let (o, di, da) = band.local_map();
        for kind in kinds {
            let pic = picture(kind, frame.0, frame.1, &band);
            let want = reference(&pic, &band, Border::Mirror, true, true);
            let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[band], wgpu::TextureFormat::Rgba16Float, Src::ReadRect, None);
            let got = rect_of(&read_rgba(&device, &queue, &t), frame.0, band.rect);
            // Local access to both.
            let [rx, ry, rw, _] = band.rect.map(|v| v as i64);
            let idx = |i: i64, a: i64| {
                let x = o[0] + i * di[0] + a * da[0] - rx;
                let y = o[1] + i * di[1] + a * da[1] - ry;
                (y * rw + x) as usize
            };
            let mut excess = 0.0f64;
            let mut at = (0, 0);
            for i in 0..changed.min(rows - 1) {
                for a in 0..cols {
                    for c in 0..3 {
                        let dg = (got[idx(i + 1, a)][c] - got[idx(i, a)][c]) as f64;
                        let dw = want[idx(i + 1, a)][c] - want[idx(i, a)][c];
                        let e = (dg.abs() - dw.abs()) * 255.0;
                        if e > excess {
                            excess = e;
                            at = (i, a);
                        }
                    }
                }
            }
            eprintln!(
                "TEST3 | {name:6} | {scale:.1} | {:9} | row-to-row change beyond the reference's: at most {excess:.3} of 255 (row {}, col {}){}",
                kind.name(),
                at.0,
                at.1,
                if let Kind::Edge(e) = kind {
                    xf.iter().find(|x| x.0 == e).map_or(String::new(), |x| format!(" [cross-fade {} -> {}]", x.1, x.1 + 1))
                } else {
                    String::new()
                }
            );
            assert!(excess <= 0.5, "{name} x{scale} {}: a row-to-row step {excess:.3} of 255 beyond the reference", kind.name());
        }
    }
}

/// TEST 4a, THE MIRROR AND THE READ RECTANGLE. (1) A band at the frame's corner, against the reference
/// that mirrors (within test 1's bound) and the one that clamps (far off), so the mirror is really what
/// is drawn. (2) The band drawn from only its read rectangle (as the wiring copies it) is bit-identical
/// to the band drawn from the whole frame, at the frame's edges and away from them. FALSIFIERS (run):
/// clamp instead of mirroring; mirror with the edge pixel repeated; leave the pyramid's footprint out
/// of `band_read_rect`.
#[test]
fn mirror_and_read_rect() {
    if !hw_child::run_here(module_path!(), "mirror_and_read_rect") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    let (band, frame) = case("top", 2.0);
    let pic = picture(Kind::Noise, frame.0, frame.1, &band);
    let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[band], wgpu::TextureFormat::Rgba16Float, Src::Whole, None);
    let got = rect_of(&read_rgba(&device, &queue, &t), frame.0, band.rect);
    let (mm, _) = diff(&got, &reference(&pic, &band, Border::Mirror, true, true), &band);
    let (mc, _) = diff(&got, &reference(&pic, &band, Border::Clamp, true, true), &band);
    eprintln!("TEST4 | mirror | against the mirrored reference {mm:.3}, the clamped one {mc:.3} (of 255)");
    assert!(mm <= 1.0 && mc > 5.0, "mirror {mm:.3}, clamp {mc:.3}");

    // Bands in a larger frame, at its edges and inside it, from the read rectangle vs the whole frame.
    let big = (900u32, 700u32);
    let mk = |rect: [u32; 4], from: EdgeSide| EdgeBand { rect, from, ..case("top", 1.5).0 };
    let bands = [
        mk([0, 0, 900, 90], EdgeSide::Top),
        mk([100, 300, 500, 90], EdgeSide::Top),
        mk([200, 610, 700, 90], EdgeSide::Bottom),
        mk([0, 100, 90, 400], EdgeSide::Left),
        mk([500, 100, 90, 300], EdgeSide::Right),
    ];
    let probe = EdgeBand { rect: [0, 0, big.0, big.1], ..bands[0] };
    let pic = picture(Kind::Spots, big.0, big.1, &probe);
    for b in bands {
        let a = read_bytes(&device, &queue, &draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm, &[b], wgpu::TextureFormat::Rgba8Unorm, Src::Whole, None));
        let c = read_bytes(&device, &queue, &draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm, &[b], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None));
        let rr = soft_edge::band_read_rect(&b, big).unwrap().unwrap();
        eprintln!("TEST4 | read rect | band {:?} {:?} reads {rr:?}", b.rect, b.from);
        assert!(a == c, "band {:?}: the read rectangle's source gives other pixels than the whole frame", b.rect);
    }
}

/// TEST 4b, SMALL AND NARROW: a band narrower than its reach (12 px across in a 400 px frame, sigma 80
/// device px), and a source smaller than the pyramid's smallest level (a 7 x 5 frame under a band whose
/// top level has texels of 64 px), each against the reference. FALSIFIERS (run): pyramid domains that
/// stop at the band's own columns (the narrow band then reads unbuilt texels); clamp instead of
/// mirroring; leave the pyramid's footprint out of `band_read_rect`.
#[test]
fn narrow_and_tiny() {
    if !hw_child::run_here(module_path!(), "narrow_and_tiny") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    let (b0, _) = case("top", 2.0);
    let narrow = EdgeBand { rect: [194, 0, 12, 120], ..b0 };
    let tiny = EdgeBand { rect: [0, 0, 7, 5], ..b0 };
    let tiny_side = EdgeBand { rect: [0, 0, 7, 5], from: EdgeSide::Right, ..case("side", 2.0).0 };
    for (what, band, frame) in [("narrow", narrow, (400u32, 500u32)), ("tiny", tiny, (7, 5)), ("tiny side", tiny_side, (7, 5))] {
        for kind in [Kind::Noise, Kind::Gradient] {
            let pic = picture(kind, frame.0, frame.1, &band);
            let want = reference(&pic, &band, Border::Mirror, true, true);
            let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[band], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
            let got = rect_of(&read_rgba(&device, &queue, &t), frame.0, band.rect);
            let (m, a) = diff(&got, &want, &band);
            let top = soft_edge::plan(&band).unwrap().unwrap().top;
            eprintln!("TEST4 | {what:9} | {:8} | top level {top} | 8-bit max {m:.3} mean {a:.3}", kind.name());
            assert!(m <= 2.0 && a < 0.5, "{what} {}: max {m:.3} mean {a:.3}", kind.name());
        }
    }
}

/// TEST 4c, ZERO AND OFF: a zero-length band draws nothing (the target keeps every byte it had);
/// `shade_edge` 0 is the blur alone; `sigma_edge` 0 is the shade alone (exactly the formula, within the
/// 8-bit conversion); both 0 give the source bit for bit. FALSIFIERS (run): leave out the shade; rows
/// with no blur sent through the half-float levels (measured before the bypass existed: 0.65 of 255
/// against the shade formula).
#[test]
fn zero_and_off() {
    if !hw_child::run_here(module_path!(), "zero_and_off") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    let (band, frame) = case("top", 1.5);
    let pic = picture(Kind::Noise, frame.0, frame.1, &band);
    // Zero length: nothing drawn.
    let zero = EdgeBand { length: 0.0, ..band };
    let fill = picture(Kind::Checker, frame.0, frame.1, &band);
    let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[zero], wgpu::TextureFormat::Rgba8Unorm, Src::Whole, Some(&fill));
    assert_eq!(read_bytes(&device, &queue, &t), fill.rgba, "a zero-length band leaves the target as it was");
    assert!(soft_edge::band_read_rect(&zero, frame).unwrap().is_none());
    // No shade: the blur alone.
    let noshade = EdgeBand { shade_edge: 0.0, ..band };
    let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[noshade], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
    let got = rect_of(&read_rgba(&device, &queue, &t), frame.0, band.rect);
    let (m, a) = diff(&got, &reference(&pic, &band, Border::Mirror, true, false), &band);
    eprintln!("TEST4 | shade 0 | against the blur alone: max {m:.3} mean {a:.3}");
    assert!(m <= 2.0 && a < 0.5);
    // No blur: the shade alone, exactly.
    let noblur = EdgeBand { sigma_edge: 0.0, ..band };
    let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[noblur], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
    let got = rect_of(&read_rgba(&device, &queue, &t), frame.0, band.rect);
    let (m, _) = diff(&got, &reference(&pic, &band, Border::Mirror, false, true), &band);
    eprintln!("TEST4 | sigma 0 | against the shade alone: max {m:.3}");
    // Only the conversion to 8 bits may differ: Direct3D lets a float-to-unorm conversion be off by up to
    // 0.6 of a step (its conversion rules), and 0.56 was measured here.
    assert!(m <= 0.6, "sigma 0: {m:.3} from the shade formula (only the 8-bit conversion may differ)");
    // Both off: the source.
    let off = EdgeBand { sigma_edge: 0.0, shade_edge: 0.0, ..band };
    let t = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[off], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
    let got = read_bytes(&device, &queue, &t);
    let want = read_bytes(&device, &queue, &upload(&device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm));
    assert_eq!(rect_of(&got, frame.0 * 4, [band.rect[0] * 4, band.rect[1], band.rect[2] * 4, band.rect[3]]), rect_of(&want, frame.0 * 4, [band.rect[0] * 4, band.rect[1], band.rect[2] * 4, band.rect[3]]), "sigma 0 and shade 0 give the source");
}

/// TEST 4d, SEVERAL BANDS IN ONE CALL AND THE CHANNEL ORDER: the top and the bottom band drawn in one call
/// (one source) give exactly what each gives alone, and a `Bgra8Unorm` frame and target give the same
/// colours as `Rgba8Unorm`. FALSIFIERS (run): read every band's mix table from offset 0; let a level's
/// pyramid stop at the band's own columns; leave the pyramid's footprint out of the read rectangle.
#[test]
fn several_bands_and_channel_order() {
    if !hw_child::run_here(module_path!(), "several_bands_and_channel_order") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    let size = (640u32, 600u32);
    let base = case("top", 1.5).0;
    let top = EdgeBand { rect: [0, 0, size.0, 90], ..base };
    let bottom = EdgeBand { rect: [0, size.1 - 170, size.0, 170], from: EdgeSide::Bottom, ..case("bottom", 1.5).0 };
    let pic = picture(Kind::Gradient, size.0, size.1, &top);
    let rgba = wgpu::TextureFormat::Rgba8Unorm;
    let both = read_bytes(&device, &queue, &draw(&mut r, &device, &queue, &pic, rgba, &[top, bottom], rgba, Src::ReadRect, None));
    let a = read_bytes(&device, &queue, &draw(&mut r, &device, &queue, &pic, rgba, &[top], rgba, Src::ReadRect, None));
    let b = read_bytes(&device, &queue, &draw(&mut r, &device, &queue, &pic, rgba, &[bottom], rgba, Src::ReadRect, None));
    let w4 = size.0 * 4;
    let tr = [0, 0, w4, 90];
    let br = [0, size.1 - 170, w4, 170];
    assert!(rect_of(&both, w4, tr) == rect_of(&a, w4, tr), "the top band in one call with the bottom band");
    assert!(rect_of(&both, w4, br) == rect_of(&b, w4, br), "the bottom band in one call with the top band");
    let bgra = wgpu::TextureFormat::Bgra8Unorm;
    let t = draw(&mut r, &device, &queue, &pic, bgra, &[top, bottom], bgra, Src::ReadRect, None);
    let c = read_rgba(&device, &queue, &t);
    let t2 = draw(&mut r, &device, &queue, &pic, rgba, &[top, bottom], rgba, Src::ReadRect, None);
    let d = read_rgba(&device, &queue, &t2);
    assert!(c == d, "Bgra8 and Rgba8 give the same colours");
}

/// TEST 5, THE TONE. `tone_of_mean` on the means `a3_tone.py` measures (the top 55 px of the two
/// generated samples, means printed by `agent_scratch/library_build/a3a/means.py`) gives the sketches' hex
/// tones (`RECON-A3.md` 1.1) within 1 of 255, and keeps HSL lightness at 12 % with hue and saturation
/// held, for a grey, a saturated and a near-black mean. FALSIFIER: HSV value instead of HSL lightness,
/// or a lightness of 12 / 255.
#[test]
fn tone_of_mean_matches_the_sketches() {
    let cases: [(&str, [f64; 3], &str); 3] = [
        ("pale", [225.6741, 233.6093, 243.796], "#101D2D"),
        ("dark", [44.3935, 59.376, 98.8174], "#12192B"),
        ("busy", [160.8034, 171.9621, 173.0595], "#1D2121"),
    ];
    for (name, mean, hex) in cases {
        let t = soft_edge::tone_of_mean(mean.map(|v| (v / 255.0) as f32));
        let want: Vec<f64> = (0..3).map(|i| u8::from_str_radix(&hex[1 + 2 * i..3 + 2 * i], 16).unwrap() as f64).collect();
        for c in 0..3 {
            let d = (t[c] as f64 * 255.0 - want[c]).abs();
            eprintln!("TEST5 | {name} | channel {c}: {:.2} vs {} ({d:.2})", t[c] * 255.0, want[c]);
            assert!(d <= 1.0, "{name} channel {c}: {:.2} vs {}", t[c] * 255.0, want[c]);
        }
    }
    let hsl = |c: [f32; 3]| {
        let (mx, mn) = (c[0].max(c[1]).max(c[2]) as f64, c[0].min(c[1]).min(c[2]) as f64);
        let l = (mx + mn) / 2.0;
        let s = if mx == mn { 0.0 } else if l <= 0.5 { (mx - mn) / (mx + mn) } else { (mx - mn) / (2.0 - mx - mn) };
        (l, s)
    };
    for (name, mean) in [("grey", [0.5f32, 0.5, 0.5]), ("saturated", [0.9, 0.2, 0.1]), ("near-black", [0.03, 0.02, 0.05])] {
        let t = soft_edge::tone_of_mean(mean);
        let (l, s) = hsl(t);
        let (_, s0) = hsl(mean);
        eprintln!("TEST5 | {name} | tone {:?} lightness {l:.5} saturation {s:.4} (mean's {s0:.4})", t.map(|v| (v * 255.0 * 100.0).round() / 100.0));
        assert!((l - 0.12).abs() < 1e-6, "{name}: lightness {l}");
        assert!((s - s0).abs() < 1e-5, "{name}: saturation {s} vs {s0}");
        // Hue: the order and spacing of the channels are kept.
        if s0 > 0.0 {
            let h = |c: [f32; 3]| {
                let mx = c[0].max(c[1]).max(c[2]);
                let mn = c[0].min(c[1]).min(c[2]);
                c.map(|v| (v - mn) / (mx - mn))
            };
            let (a, b) = (h(t), h(mean));
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-4, "{name}: hue moved");
            }
        }
    }
}

/// TEST 5 (the GPU half): the mean the pass leaves for the tone is the band's mean colour over its
/// changed area, read from its smallest pyramid level, within 2 of 255 of the CPU mean of those source
/// pixels, for the gradient and the noise. FALSIFIER (run): weight every texel of the footprint fully
/// instead of by its cell's overlap with the area (3.4 of 255 off on the top band's gradient).
#[test]
fn band_mean_from_the_smallest_level() {
    if !hw_child::run_here(module_path!(), "band_mean_from_the_smallest_level") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let mut r = SoftEdgeRenderer::new(&device);
    for name in ["top", "bottom", "side", "handle"] {
        let (band, frame) = case(name, 1.5);
        for kind in [Kind::Gradient, Kind::Noise] {
            let pic = picture(kind, frame.0, frame.1, &band);
            let _ = draw(&mut r, &device, &queue, &pic, wgpu::TextureFormat::Rgba8Unorm, &[band], wgpu::TextureFormat::Rgba8Unorm, Src::ReadRect, None);
            let m = read_rgba(&device, &queue, r.means_texture())[0];
            let (o, di, da) = band.local_map();
            let (mut acc, mut n) = ([0.0f64; 3], 0.0);
            for i in 0..band.changed_rows() {
                for a in 0..band.local_size().1 {
                    let p = pic.at(o[0] + i * di[0] + a * da[0], o[1] + i * di[1] + a * da[1]);
                    for c in 0..3 {
                        acc[c] += p[c] as f64 / 255.0;
                    }
                    n += 1.0;
                }
            }
            let d = (0..3).map(|c| (m[c] as f64 - acc[c] / n).abs() * 255.0).fold(0.0, f64::max);
            let top = soft_edge::plan(&band).unwrap().unwrap().top;
            eprintln!("TEST5 | mean | {name:6} | {:8} | level {top} | differs from the area's mean by {d:.3} of 255", kind.name());
            assert!(d <= 2.0, "{name} {}: mean off by {d:.3}", kind.name());
        }
    }
}

/// TEST 6, THE COST, measured and reported (not asserted): a 3840 x 2160 frame at 150 %. Texture samples
/// per frame per band from the plan's tap counts and level sizes, and the GPU time between the first
/// pass's start and the last pass's end by timestamps (as the glass suites time their passes), median and
/// 95th percentile of 100 frames after 20 untimed, on the high-performance adapter.
#[test]
fn cost_at_4k_150() {
    if !hw_child::run_here(module_path!(), "cost_at_4k_150") {
        return;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    })) else {
        eprintln!("soft edge: no GPU adapter - skipping");
        return;
    };
    let ts = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: if ts { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() },
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()), // the app's own device limits
        ..Default::default()
    }))
    .expect("device");
    eprintln!("TEST6 | adapter {} ({:?}), timestamps {ts}", info.name, info.backend);
    let frame = (3840u32, 2160u32);
    let s = 1.5f32;
    let probe = EdgeBand { rect: [0, 0, frame.0, frame.1], ..case("top", s).0 };
    let pic = picture(Kind::Noise, frame.0, frame.1, &probe);
    let tex = upload(&device, &queue, &pic, wgpu::TextureFormat::Bgra8Unorm);
    let view = tex.create_view(&Default::default());
    let target = blank(&device, frame, wgpu::TextureFormat::Rgba8Unorm);
    let tview = target.create_view(&Default::default());
    let mut r = SoftEdgeRenderer::new(&device);
    r.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let top = EdgeBand { rect: [0, 0, frame.0, (55.0 * s).ceil() as u32], ..case("top", s).0 };
    let bh = (108.0 * s).ceil() as u32;
    let bottom = EdgeBand { rect: [0, frame.1 - bh, frame.0, bh], from: EdgeSide::Bottom, ..case("bottom", s).0 };
    // The side band between the bars (title bar 44, filmstrip 102 logical), dock = 8 + 128 x columns.
    let side = |cols: u32| {
        let l = (8 + 128 * cols + 16) as f32;
        let (y0, y1) = ((44.0 * s) as u32, frame.1 - (102.0 * s) as u32);
        EdgeBand { rect: [0, y0, (l * s).ceil() as u32, y1 - y0], length: l, ..case("side", s).0 }
    };
    let runs: Vec<(String, Vec<EdgeBand>)> = vec![
        ("top (55)".into(), vec![top]),
        ("bottom (108)".into(), vec![bottom]),
        ("top + bottom, one call".into(), vec![top, bottom]),
        ("side, 2 columns (L 280)".into(), vec![side(2)]),
        ("side, 3 columns (L 408)".into(), vec![side(3)]),
        ("side, 6 columns (L 792)".into(), vec![side(6)]),
    ];
    let set = ts.then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 }));
    let resolve = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let period = queue.get_timestamp_period() as f64;
    for (name, bands) in runs {
        let mut samples = soft_edge::Samples::default();
        for b in &bands {
            let x = soft_edge::samples(b, frame).unwrap();
            samples.reduce += x.reduce;
            samples.vertical += x.vertical;
            samples.horizontal += x.horizontal;
            samples.compose += x.compose;
            samples.mean += x.mean;
        }
        let source = EdgeSource { view: &view, size: frame, frame_rect: [0, 0, frame.0, frame.1] };
        let tgt = EdgeTarget { view: &tview, format: wgpu::TextureFormat::Rgba8Unorm, size: frame, origin: [0, 0] };
        let mut times = Vec::new();
        for n in 0..120 {
            let mut enc = device.create_command_encoder(&Default::default());
            let t0 = std::time::Instant::now();
            r.encode(&queue, &mut enc, &source, &bands, &tgt, set.as_ref().map(|s| (s, 0))).expect("encode");
            if let Some(s) = &set {
                enc.resolve_query_set(s, 0..2, &resolve, 0);
                enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, 16);
            }
            queue.submit([enc.finish()]);
            if set.is_some() {
                read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            }
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let wall = t0.elapsed().as_secs_f64() * 1e3;
            let ms = if set.is_some() {
                let v: Vec<u64> = bytemuck_cast(&read.slice(..).get_mapped_range());
                read.unmap();
                v[1].wrapping_sub(v[0]) as f64 * period / 1e6
            } else {
                wall
            };
            if n >= 20 {
                times.push(ms);
            }
        }
        times.sort_by(|a, b| a.total_cmp(b));
        let p50 = times[times.len() / 2];
        let p95 = times[(times.len() * 95).div_ceil(100) - 1];
        eprintln!(
            "TEST6 | {name:26} | samples {:>10} (reduce {}, vertical {}, horizontal {}, compose {}, mean {}) | GPU {} p50 {p50:.4} ms, p95 {p95:.4} ms",
            samples.total(),
            samples.reduce,
            samples.vertical,
            samples.horizontal,
            samples.compose,
            samples.mean,
            if set.is_some() { "timestamps" } else { "wall clock" },
        );
    }
}

fn bytemuck_cast(b: &[u8]) -> Vec<u64> {
    b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect()
}

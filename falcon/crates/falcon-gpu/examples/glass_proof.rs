//! The glass trial's offscreen proof (no window): renders the worst-case set of glass shapes at scale 1.5
//! over a source picture on this machine's real GPU, writes PNGs and a measured timing table.
//!
//! Usage: cargo run -p falcon-gpu --example glass_proof
//! Environment:
//!   FALCON_GLASS_OUT        output folder (default: <temp>/falcon_glass_proof)
//!   FALCON_GLASS_SAMPLE     a .jpg/.png to draw on instead of the generated picture; resized (Lanczos) to
//!                           fit the 1131 x 754 logical stage, letterboxed in the stage colour if needed
//!   FALCON_GLASS_TAG        an extra word for the output names (for example the backend)
//!   FALCON_GLASS_WALLCLOCK  1 = time with the wall clock even where GPU timestamps exist
//!   FALCON_GLASS_UPDATES    timed updates per case (default 300; at least 200 is the brief's floor)
//!   WGPU_BACKEND            wgpu's own backend choice (vulkan, dx12, ...)
use anyhow::{bail, Context, Result};
use falcon_gpu::glass::{
    self, timing, CurveShape, Frost, FrostCurve, GlassParams, GlassRenderer, GlassShape, GlassSource, GlassTile,
    Softness,
};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const S: f32 = 1.5;
const STAGE_W: f32 = 1131.0; // logical: the previews' 3:2 stage ("B_overphoto")
const STAGE_H: f32 = 754.0;
const STAGE_RGB: [u8; 3] = [10, 10, 10]; // Theme.stage #0a0a0a
const INSET: f32 = 18.0;
const RADIUS: f32 = 12.0;

fn snap(v: f32) -> f32 {
    (v * S + 0.5).floor()
}

struct Picture {
    rgb: Vec<u8>,
    w: u32,
    h: u32,
}

/// The default source: a colour gradient with hard-edged blocks, thin lines and fine black-and-white
/// speckle, so grain and bending both show. Deterministic.
fn generated(w: u32, h: u32) -> Picture {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            // gradient: hue across, brightness down
            let mut c = [
                0.15 + 0.8 * (1.0 - u) * (0.4 + 0.6 * v),
                0.10 + 0.7 * (0.5 + 0.5 * (u * 6.0).sin()) * (0.3 + 0.7 * v),
                0.20 + 0.75 * u * (1.0 - 0.5 * v),
            ];
            // hard edges: a white block, a black block, diagonal bands, thin lines
            let (xf, yf) = (x as f32, y as f32);
            if (xf - 0.62 * w as f32).abs() < 70.0 && (yf - 0.80 * h as f32).abs() < 90.0 {
                c = [1.0, 1.0, 1.0];
            }
            if (xf - 0.86 * w as f32).abs() < 50.0 && (yf - 0.70 * h as f32).abs() < 160.0 {
                c = [0.0, 0.0, 0.0];
            }
            if ((xf + yf) as u32 / 23).is_multiple_of(7) && u > 0.5 {
                c = [0.95, 0.85, 0.2];
            }
            if x % 97 == 0 || y % 89 == 0 {
                c = [1.0 - c[0], 1.0 - c[1], 1.0 - c[2]];
            }
            // fine speckle: denser toward the right and the bottom
            let r = rnd();
            let dens = 0.04 + 0.30 * u * v;
            if r < dens * 0.5 {
                c = [0.0, 0.0, 0.0];
            } else if r < dens {
                c = [1.0, 1.0, 1.0];
            }
            let i = ((y * w + x) * 3) as usize;
            for k in 0..3 {
                rgb[i + k] = (c[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    }
    Picture { rgb, w, h }
}

fn load_sample(path: &Path) -> Result<Picture> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let mut dec = jpeg_decoder::Decoder::new(std::io::BufReader::new(file));
            let px = dec.decode().context("jpeg decode")?;
            let info = dec.info().context("jpeg info")?;
            if info.pixel_format != jpeg_decoder::PixelFormat::RGB24 {
                bail!("only RGB JPEGs are supported here ({:?})", info.pixel_format);
            }
            Ok(Picture { rgb: px, w: info.width as u32, h: info.height as u32 })
        }
        "png" => {
            let mut dec = png::Decoder::new(std::io::BufReader::new(file));
            dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            let mut reader = dec.read_info().context("png header")?;
            let mut buf = vec![0; reader.output_buffer_size()];
            let info = reader.next_frame(&mut buf).context("png decode")?;
            let (w, h) = (info.width, info.height);
            let rgb = match info.color_type {
                png::ColorType::Rgb => buf[..(w * h * 3) as usize].to_vec(),
                png::ColorType::Rgba => buf[..(w * h * 4) as usize].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
                png::ColorType::Grayscale => buf[..(w * h) as usize].iter().flat_map(|&g| [g, g, g]).collect(),
                other => bail!("unsupported PNG colour type {other:?}"),
            };
            Ok(Picture { rgb, w, h })
        }
        _ => bail!("FALCON_GLASS_SAMPLE must be a .jpg or .png"),
    }
}

/// The stage as Slint would show it: the picture fitted (contain), centred at whole device pixels, on
/// the stage colour.
fn stage_from(pic: Picture, sw: u32, sh: u32) -> Picture {
    let (pic_rgb, pw, ph) = if pic.w == sw && pic.h == sh {
        (pic.rgb, pic.w, pic.h)
    } else {
        let long = if pic.w as u64 * sh as u64 >= pic.h as u64 * sw as u64 {
            if pic.w >= pic.h { sw } else { (sw as u64 * pic.h as u64 / pic.w as u64) as u32 }
        } else if pic.h >= pic.w {
            sh
        } else {
            (sh as u64 * pic.w as u64 / pic.h as u64) as u32
        };
        falcon_decode::downscale_rgb(pic.rgb, pic.w, pic.h, long)
    };
    let mut rgb = STAGE_RGB.repeat((sw * sh) as usize);
    let (ox, oy) = ((sw.saturating_sub(pw)) / 2, (sh.saturating_sub(ph)) / 2);
    for y in 0..ph.min(sh) {
        for x in 0..pw.min(sw) {
            let s = ((y * pw + x) * 3) as usize;
            let d = (((y + oy) * sw + x + ox) * 3) as usize;
            rgb[d..d + 3].copy_from_slice(&pic_rgb[s..s + 3]);
        }
    }
    Picture { rgb, w: sw, h: sh }
}

fn write_png(path: &Path, rgb: &[u8], w: u32, h: u32) -> Result<()> {
    let f = std::fs::File::create(path).with_context(|| format!("create {}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgb)?;
    Ok(())
}

fn read_canvas(device: &wgpu::Device, queue: &wgpu::Queue, r: &GlassRenderer) -> Result<Vec<u8>> {
    let (w, h) = r.canvas_size();
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("glass-proof-readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: r.canvas_texture(), mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).context("poll")?;
    rx.recv()?.context("map")?;
    let data = buf.slice(..).get_mapped_range();
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        out[(y * w * 4) as usize..((y + 1) * w * 4) as usize]
            .copy_from_slice(&data[(y * row) as usize..(y * row + w * 4) as usize]);
    }
    Ok(out)
}

/// Draws each tile over the stage as FemtoVG does with an imported (straight-alpha) texture at 1:1:
/// premultiply, then source-over, rounded to 8 bits.
fn composite(stage: &Picture, canvas: &[u8], cw: u32, tiles: &[GlassTile]) -> Vec<u8> {
    let mut out = stage.rgb.clone();
    for t in tiles {
        for y in 0..t.canvas[3] {
            for x in 0..t.canvas[2] {
                let (sx, sy) = (t.stage_origin[0] + x as i32, t.stage_origin[1] + y as i32);
                if sx < 0 || sy < 0 || sx >= stage.w as i32 || sy >= stage.h as i32 {
                    continue;
                }
                let ci = (((t.canvas[1] + y) * cw + t.canvas[0] + x) * 4) as usize;
                let a = canvas[ci + 3] as f32 / 255.0;
                let si = ((sy as u32 * stage.w + sx as u32) * 3) as usize;
                for k in 0..3 {
                    let c = canvas[ci + k] as f32 / 255.0 * a + out[si + k] as f32 / 255.0 * (1.0 - a);
                    out[si + k] = (c * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

struct Case {
    name: String,
    p: GlassParams,
}

fn case(name: &str, f: impl FnOnce(&mut GlassParams)) -> Case {
    let mut p = GlassParams { scale: S, depth: 11.0, ..Default::default() };
    f(&mut p);
    Case { name: name.to_string(), p }
}

fn curve(floor: f32, width: f32) -> FrostCurve {
    FrostCurve { floor, width, shape: CurveShape::Smooth }
}

/// HALF SOFT, width 2, EARLY, at a floor, with the lit edge's strength and the sheen.
fn wide_early(floor: f32, light: f32, sheen: bool) -> impl FnOnce(&mut GlassParams) {
    move |p: &mut GlassParams| {
        p.softness = Softness::Soft;
        p.curve = FrostCurve { floor, width: 2.0, shape: CurveShape::Early };
        p.light = light;
        p.sheen = sheen;
    }
}

fn main() -> Result<()> {
    let out_dir = std::env::var_os("FALCON_GLASS_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("falcon_glass_proof"));
    std::fs::create_dir_all(&out_dir)?;
    let sample = std::env::var_os("FALCON_GLASS_SAMPLE").map(PathBuf::from);
    let tag = std::env::var("FALCON_GLASS_TAG").ok().filter(|t| !t.is_empty());
    let force_wall = std::env::var("FALCON_GLASS_WALLCLOCK").is_ok_and(|v| v == "1");
    let updates: usize = std::env::var("FALCON_GLASS_UPDATES").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let mut prefix = String::new();
    if let Some(s) = &sample {
        prefix.push_str(&s.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        prefix.push('-');
    }
    if let Some(t) = &tag {
        prefix.push_str(t);
        prefix.push('-');
    }

    // The real adapter of this machine, as the app asks for it (high performance).
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .context("no GPU adapter on this machine")?;
    let info = adapter.get_info();
    let ts = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: if ts { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() },
        ..Default::default()
    }))
    .context("device")?;

    // The stage and its picture.
    let (sw, sh) = (snap(STAGE_W) as u32, snap(STAGE_H) as u32);
    let (src_name, stage) = match &sample {
        Some(p) => (p.display().to_string(), stage_from(load_sample(p)?, sw, sh)),
        None => ("generated (gradient, hard edges, fine speckle)".to_string(), generated(sw, sh)),
    };
    write_png(&out_dir.join(format!("{prefix}stage.png")), &stage.rgb, sw, sh)?;
    let rgba = falcon_decode::rgb_to_rgba(&stage.rgb);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glass-proof-photo"),
        size: wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(sw * 4), rows_per_image: Some(sh) },
        wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
    );
    let view = tex.create_view(&Default::default());
    let src = GlassSource {
        photo: &view,
        photo_rect: [0.0, 0.0, sw as f32, sh as f32],
        region: None,
        outside: [STAGE_RGB[0] as f32 / 255.0, STAGE_RGB[1] as f32 / 255.0, STAGE_RGB[2] as f32 / 255.0],
        scrim: [0.0; 4],
    };

    // The worst case: the panel at the bottom-right (where the previews put it), the long pill at the
    // bottom-left, the short pill at the top-left; 18 logical px insets, snapped as the previews snap.
    let r = RADIUS * S;
    let shapes = [
        GlassShape { x: sw as f32 - snap(323.0 + INSET), y: sh as f32 - snap(243.0 + INSET), w: snap(323.0), h: snap(243.0), radius: r },
        GlassShape { x: snap(INSET), y: sh as f32 - snap(34.0 + INSET), w: snap(587.0), h: snap(34.0), radius: r },
        GlassShape { x: snap(INSET), y: snap(INSET), w: snap(161.0), h: snap(34.0), radius: r },
    ];
    let cs = glass::canvas_size_for(&shapes, S, 1400);
    let mut renderer = GlassRenderer::new(&device, cs.0, cs.1)?;
    let glass_px = glass::glass_pixels(&shapes);
    let tiles_px: u64 = glass::layout(&shapes, S, [0.0, 0.0], cs, 0)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .iter()
        .map(|l| l.canvas[2] as u64 * l.canvas[3] as u64)
        .sum();

    // PNGs: rim 11 STRONG, DIMMER, uniform frost unless the name says otherwise.
    let soft = |p: &mut GlassParams| p.softness = Softness::Soft;
    let images = vec![
        case("HALF-rim11-strong", |_| {}),
        case("TWOWAY-s1.00-rim11-strong", |p| p.frost = Frost::TwoWay),
        case("FIVE-rim11-strong", |p| p.frost = Frost::Five),
        case("NONE-rim11-strong", |p| p.frost = Frost::None),
        case("HALF-rim8-strong", |p| p.depth = 8.0),
        case("HALF-rim13-strong", |p| p.depth = 13.0),
        case("HALF-PRISM-rim11-strong", |p| p.prism = true),
        case("HALF-SOFT-rim11-strong", soft),
        case("TWOWAY-s1.33-rim11-strong", |p| {
            p.frost = Frost::TwoWay;
            p.twoway_sigma = 4.0 / 3.0
        }),
        case("HALF-SOFT-curve-f0.30-w1-SMOOTH-rim11-strong", |p| {
            soft(p);
            p.curve = curve(0.30, 1.0)
        }),
        case("HALF-SOFT-curve-f0.30-w2-SMOOTH-rim11-strong", |p| {
            soft(p);
            p.curve = curve(0.30, 2.0)
        }),
        case("HALF-SOFT-curve-f0.15-w1-SMOOTH-rim11-strong", |p| {
            soft(p);
            p.curve = curve(0.15, 1.0)
        }),
        case("HALF-SOFT-curve-f0.00-w1-SMOOTH-rim11-strong", |p| {
            soft(p);
            p.curve = curve(0.0, 1.0)
        }),
        case("HALF-SOFT-curve-f0.30-w2-EARLY-light1.0-sheen-rim11-strong", wide_early(0.30, 1.0, true)),
        case("HALF-SOFT-curve-f0.10-w2-EARLY-light1.0-sheen-rim11-strong", wide_early(0.10, 1.0, true)),
        case("HALF-SOFT-curve-f0.30-w2-EARLY-light0.5-nosheen-rim11-strong", wide_early(0.30, 0.5, false)),
        case("HALF-SOFT-curve-f0.10-w2-EARLY-light0.5-nosheen-rim11-strong", wide_early(0.10, 0.5, false)),
    ];
    let mut written = Vec::new();
    for c in &images {
        let tiles = renderer.render(&queue, &src, &shapes, &c.p)?;
        let canvas = read_canvas(&device, &queue, &renderer)?;
        let img = composite(&stage, &canvas, cs.0, &tiles);
        let path = out_dir.join(format!("{prefix}glass-{}.png", c.name));
        write_png(&path, &img, sw, sh)?;
        written.push(path);
    }

    // Timing: every frost variant that costs differently (rim depth does not change the work).
    let timed = vec![
        case("HALF", |_| {}),
        case("HALF-SOFT", soft),
        case("TWOWAY-s1.00", |p| p.frost = Frost::TwoWay),
        case("TWOWAY-s1.33", |p| {
            p.frost = Frost::TwoWay;
            p.twoway_sigma = 4.0 / 3.0
        }),
        case("TWOWAY-s1.67", |p| {
            p.frost = Frost::TwoWay;
            p.twoway_sigma = 5.0 / 3.0
        }),
        case("FIVE", |p| p.frost = Frost::Five),
        case("NONE", |p| p.frost = Frost::None),
        case("HALF-PRISM", |p| p.prism = true),
        case("HALF-SOFT-f0.30-w1", |p| {
            soft(p);
            p.curve = curve(0.30, 1.0)
        }),
        case("HALF-SOFT-f0.30-w2", |p| {
            soft(p);
            p.curve = curve(0.30, 2.0)
        }),
        case("HALF-SOFT-f0.15-w1", |p| {
            soft(p);
            p.curve = curve(0.15, 1.0)
        }),
        case("HALF-SOFT-f0.00-w1", |p| {
            soft(p);
            p.curve = curve(0.0, 1.0)
        }),
        case("HS-E2-f0.30-L1.0-sh", wide_early(0.30, 1.0, true)),
        case("HS-E2-f0.10-L1.0-sh", wide_early(0.10, 1.0, true)),
        case("HS-E2-f0.30-L0.5", wide_early(0.30, 0.5, false)),
        case("HS-E2-f0.10-L0.5", wide_early(0.10, 0.5, false)),
    ];
    let mut txt = String::new();
    writeln!(txt, "Falcon glass trial: offscreen proof (no window), falcon-gpu/examples/glass_proof.rs")?;
    writeln!(txt, "adapter: '{}'  type={:?}  vendor=0x{:04x}  device=0x{:04x}  backend={:?}", info.name, info.device_type, info.vendor, info.device, info.backend)?;
    writeln!(txt, "driver: '{}'  driver_info: '{}'", info.driver, info.driver_info)?;
    writeln!(txt, "timestamps: {}  timestamp period: {} ns", if ts && !force_wall { "yes" } else { "no (wall clock)" }, queue.get_timestamp_period())?;
    writeln!(txt, "surface (stage): {sw} x {sh} device px = {STAGE_W} x {STAGE_H} logical at scale {S}; source: {src_name}")?;
    writeln!(
        txt,
        "shapes: panel 323x243, pill 587x34, pill 161x34 logical, radius 12 -> {} glass px; canvas {} x {}, tiles {} px (shapes + 33 px shadow margin)",
        glass_px, cs.0, cs.1, tiles_px
    )?;
    writeln!(txt, "look: rim 11 STRONG, DIMMER, shadow on, lit edge as previewed, uniform frost unless the case names a curve (fN = floor, wN = width in rim depths, SMOOTH)")?;
    writeln!(txt, "HS-E2 cases: HALF SOFT, curve width 2 EARLY at floor fN; L = lit-edge strength (light), sh = sheen on (absent = off)")?;
    writeln!(
        txt,
        "repeat N: the passes are drawn N times per update to stand in for a weaker card. Weaknesses: this GPU's large cache keeps the repeats in cache (understates memory cost), the fixed cost per pass is multiplied too (overstates), and only the glass is scaled, not the photo draw."
    )?;
    writeln!(txt, "each update is submitted and waited for alone; {updates} timed updates after 50 untimed. ms = milliseconds of GPU time per update (all repeats).")?;
    writeln!(txt, "total = start of the first pass to the end of the last; pre / glass = the prepasses' and glass passes' own durations, summed; medians.")?;
    writeln!(txt)?;
    writeln!(
        txt,
        "{:<20} {:>6} {:>7} {:>5} {:<15} {:>10} {:>10} {:>10} {:>10} {:>10} {:>9} {:>9}",
        "case", "repeat", "updates", "pass", "clock", "total_p50", "total_p95", "total_max", "pre_p50", "glass_p50", "glass_px", "tile_px"
    )?;
    for c in &timed {
        for rep in [1u32, 16, 56] {
            let mut p = c.p;
            p.repeat = rep;
            let t = timing::time_updates(&mut renderer, &device, &queue, &src, &shapes, &p, 50, updates, force_wall)?;
            let tot: Vec<f64> = t.updates.iter().map(|u| u.total_ms).collect();
            let st = timing::stats(&tot);
            let med = |f: fn(&timing::UpdateTime) -> Option<f64>| -> String {
                let v: Vec<f64> = t.updates.iter().filter_map(f).collect();
                if v.is_empty() { "-".to_string() } else { format!("{:.4}", timing::stats(&v).p50) }
            };
            let line = format!(
                "{:<20} {:>6} {:>7} {:>5} {:<15} {:>10.4} {:>10.4} {:>10.4} {:>10} {:>10} {:>9} {:>9}",
                c.name,
                rep,
                t.updates.len(),
                p.passes(),
                t.clock.name(),
                st.p50,
                st.p95,
                st.max,
                med(|u| u.prepass_ms),
                med(|u| u.glass_ms),
                glass_px,
                tiles_px
            );
            println!("{line}");
            writeln!(txt, "{line}")?;
            if let Some(b) = t.baseline_ms {
                writeln!(txt, "{:<20} (empty submit + wait baseline subtracted: {:.4} ms)", "", b)?;
            }
        }
    }
    writeln!(txt)?;
    writeln!(txt, "PNGs (the stage with the glass drawn over it, as FemtoVG would at 1:1):")?;
    for p in &written {
        writeln!(txt, "  {}", p.display())?;
    }
    let perf = out_dir.join(format!("{prefix}glass-perf.txt"));
    std::fs::write(&perf, &txt)?;
    println!("wrote {}", perf.display());
    Ok(())
}

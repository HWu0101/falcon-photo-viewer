//! Job 5 of the laptop work (18 November 2026): A BIG PANEL'S GLASS IS KEPT WHILE NOTHING BENEATH IT CHANGES. The
//! sequence row: the real backdrop and hook, driven headless as the renderer drives them, over a frame written with
//! `queue.write_texture`.

use super::*;
use crate::glass_trial::{materials_for, TrialValues};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()
}

/// A texture's rectangle, read back (tight rows, 4 bytes a texel).
pub(super) fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, r: [u32; 4]) -> Vec<u8> {
    let row = (r[2] * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kept-row-read"),
        size: u64::from(row * r[3]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(r[3]) } },
        wgpu::Extent3d { width: r[2], height: r[3], depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((r[2] * r[3] * 4) as usize);
    for y in 0..r[3] as usize {
        out.extend_from_slice(&data[y * row as usize..y * row as usize + r[2] as usize * 4]);
    }
    out
}

/// The picture beneath: smooth colour ramps with a fine pattern (so both frosts and the measure have work), `seed`
/// shifting it.
fn picture(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).rotate_left(7) % 61;
            px[i] = ((x * 255 / w) as u8).wrapping_add(n as u8);
            px[i + 1] = ((y * 255 / h) as u8) / 2 + 90 + (n as u8 / 3);
            px[i + 2] = (((x + y) * 255 / (w + h)) as u8) / 3 + 150;
            px[i + 3] = 255;
        }
    }
    px
}

fn write(queue: &wgpu::Queue, frame: &wgpu::Texture, px: &[u8]) {
    let (w, h) = (frame.width(), frame.height());
    queue.write_texture(
        frame.as_image_copy(),
        px,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
}

/// What one surface's marker gave in a frame: its canvas tile and (Settings) its fade's rows, read back.
#[derive(Debug, Clone, PartialEq)]
struct Out {
    surf: Surface,
    tile: Vec<u8>,
    fade: Vec<u8>,
    /// Keeping on: the flag after its encoder (1 = the full path ran), read back here only, and whether the CPU key
    /// forced it.
    flag: Option<(u8, bool)>,
}

/// The flag's one texel.
fn read_flag(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> u8 {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kept-row-flag"),
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: None, rows_per_image: None } },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let v = buf.slice(..).get_mapped_range()[0];
    v
}

/// One frame's surfaces: (surface, rectangle in window logical px).
type Frame = Vec<(Surface, [f32; 4])>;

const SCALE: f32 = 1.5;
const W: u32 = 2160;
const H: u32 = 1350;

fn settings_at(dx: f32) -> [f32; 4] {
    [1068.0 + dx, 56.0, 360.0, 832.0]
}
const SECTIONS: [f32; 4] = [900.0, 56.0, 160.0, 600.0];

fn fade_of(p: [f32; 4]) -> [f32; 4] {
    [p[0] + 16.0, p[1] + p[3] - 72.0, p[2] - 32.0, 56.0]
}

fn view_of(p: [f32; 4]) -> [f32; 4] {
    [p[0] + 16.0, p[1] + 60.0, p[2] - 32.0, p[3] - 140.0]
}

fn blocks_of(p: [f32; 4], scroll: f32) -> Vec<[f32; 4]> {
    (0..7).map(|i| [p[0] + 24.0, p[1] + 80.0 + i as f32 * 140.0 - scroll, p[2] - 48.0, 120.0]).collect()
}

/// One frame through a backdrop as the app draws it: the plan, the fades and blocks, `begin_frame`, each surface's
/// marker in paint order (submitted at once, as the renderer's one submit per marker), `end_frame`.
fn frame(device: &wgpu::Device, queue: &wgpu::Queue, b: &mut Backdrop, target: &wgpu::Texture, f: &Frame, scroll: f32) -> Vec<Out> {
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let surfaces: Vec<DSurface> = f.iter().map(|(s, r)| DSurface { surf: *s, rect: *r, radius: 16.0, hover: 0.0, backing: None, hole: None, light: None }).collect();
    let tiles = plan(&surfaces, SCALE, &m, b.canvas_size()).expect("planned");
    let fades: Vec<(Surface, [f32; 4])> = f.iter().filter(|(s, _)| *s == Surface::Settings).map(|(s, r)| (*s, fade_of(*r))).collect();
    let _ = b.set_fades(&fades, SCALE);
    let blocks: Vec<BigBlocks> =
        f.iter().filter(|(s, _)| *s == Surface::Settings).map(|(s, r)| BigBlocks { surf: *s, rects: blocks_of(*r, scroll), view: view_of(*r), radius: 8.0 }).collect();
    b.set_blocks(&blocks, SCALE);
    b.begin_frame(tiles.clone(), None, None);
    let mut out = Vec::new();
    for t in &tiles {
        let canvas = b.canvas_texture();
        let req = i_slint_renderer_femtovg::backdrop::BackdropRequest {
            device,
            queue,
            target,
            marker: &canvas,
            rect: [t.org[0] as f32, t.org[1] as f32, t.canvas[2] as f32, t.canvas[3] as f32],
            clip: [0.0, 0.0, W as f32, H as f32],
            window_origin: [t.org[0] as f32, t.org[1] as f32],
            source_clip: t.canvas.map(|v| v as i32),
            in_layer: false,
            alpha: 1.0,
        };
        let cb = b.drive_marker(&req).expect("the big panel's commands");
        queue.submit([cb]);
        let tile = read(device, queue, &canvas, t.canvas);
        let fade = match (t.surf == Surface::Settings, b.fade_texture()) {
            (true, Some(ft)) => {
                let fr = fade_of(f.iter().find(|(s, _)| *s == t.surf).expect("drawn").1);
                read(device, queue, &ft, [0, 0, (fr[2] * SCALE).round() as u32, (fr[3] * SCALE).round() as u32])
            }
            _ => Vec::new(),
        };
        let flag = b.panel_flag().map(|f| (read_flag(device, queue, &f), b.kept_of(t.surf).is_some_and(|k| k.0)));
        out.push(Out { surf: t.surf, tile, fade, flag });
    }
    let rep = b.end_frame(Instant::now());
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    out
}

/// The frame rectangle Settings reads at `dx` (its frost's reach and its blocks').
fn read_of(dx: f32, scroll: f32) -> [u32; 4] {
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let p = settings_at(dx);
    let t = plan(&[DSurface { surf: Surface::Settings, rect: p, radius: 16.0, hover: 0.0, backing: None, hole: None, light: None }], SCALE, &m, (4096, 4096)).expect("planned");
    let d = |r: [f32; 4]| r.map(|v| v * SCALE);
    let v = view_of(p);
    let blocks = PanelBlocks { rects: blocks_of(p, scroll).into_iter().map(d).collect(), clip: [v[0] * SCALE, v[1] * SCALE, (v[0] + v[2]) * SCALE, (v[1] + v[3]) * SCALE], radius: 8.0 * SCALE };
    PanelGlass::read_rect(&t[0].shape, SCALE, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(&t[0].params), Some(&blocks), (W, H)).expect("read").expect("inside")
}

/// What the sequence does to a backdrop in each step (the job's brief, "The sequence row").
enum Step {
    /// Draw these surfaces with the list scrolled by this much (logical px).
    Draw(Frame, f32),
    /// The frame beneath becomes B: one texel changed at the far corner of Settings' read.
    PictureB,
    /// One texel changed outside every read: nothing drawn may take it for a change.
    Outside,
    /// The canvas grows (`Backdrop::grow`).
    Grow,
}

fn sequence() -> Vec<(usize, Step)> {
    let s = |dx: f32| vec![(Surface::Settings, settings_at(dx))];
    let px = 1.0 / SCALE;
    let both = vec![(Surface::Settings, settings_at(px)), (Surface::Sections, SECTIONS)];
    vec![
        (1, Step::Draw(s(0.0), 0.0)),
        (2, Step::Draw(s(0.0), 20.0)),
        (3, Step::Draw(s(0.0), 40.0)),
        (4, Step::PictureB),
        (4, Step::Draw(s(0.0), 60.0)),
        (5, Step::Draw(s(0.0), 80.0)),
        (6, Step::Draw(s(0.0), 100.0)),
        (7, Step::Outside),
        (7, Step::Draw(s(0.0), 120.0)),
        (8, Step::Draw(s(px), 120.0)),
        (9, Step::Draw(s(px), 140.0)),
        (10, Step::Draw(both.clone(), 160.0)),
        (11, Step::Draw(both, 180.0)),
        (12, Step::Grow),
        (12, Step::Draw(s(px), 200.0)),
        (13, Step::Draw(s(px), 220.0)),
        (14, Step::Draw(vec![(Surface::Sections, SECTIONS)], 220.0)),
        (15, Step::Draw(s(px), 240.0)),
        (16, Step::Draw(s(px), 260.0)),
    ]
}

/// A backdrop on `device` for the sequence (canvas and frost targets for the window's size, as the app makes them).
fn backdrop(device: &wgpu::Device, kit: Rc<GlassKit>, keep: bool) -> Backdrop {
    let _ = device;
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (dc, da) = sizes_for((W as f32 / SCALE, H as f32 / SCALE), SCALE, rows);
    Backdrop::new_with(kit, dc, da, &m, keep).expect("the backdrop")
}

/// Runs the sequence through `b`, calling `each(frame number, outs)` for every drawn frame.
fn run_sequence(device: &wgpu::Device, queue: &wgpu::Queue, b: &mut Backdrop, mut each: impl FnMut(usize, Vec<Out>)) {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("the frame"),
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let mut px = picture(W, H);
    write(queue, &target, &px);
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    for (n, step) in sequence() {
        match step {
            Step::Draw(f, scroll) => each(n, frame(device, queue, b, &target, &f, scroll)),
            Step::PictureB => {
                let r = read_of(0.0, 60.0);
                let (x, y) = (r[0] + r[2] - 1, r[1] + r[3] - 1);
                px[((y * W + x) * 4) as usize] ^= 0x01;
                write(queue, &target, &px);
            }
            Step::Outside => {
                assert!(read_of(0.0, 120.0)[0] > 4, "premise: the texel lies outside Settings' read");
                px[((4 * W + 4) * 4) as usize] ^= 0x01;
                write(queue, &target, &px);
            }
            Step::Grow => {
                let (cw, ch) = b.canvas_size();
                let (_, da) = sizes_for((W as f32 / SCALE, H as f32 / SCALE), SCALE, rows);
                let _ = b.grow((cw + 256, ch + 256), da, &m).expect("grown");
            }
        }
    }
}


/// THE KEEPING SWITCH (job 5, ruling 5: in the form of `FALCON_FRAME_LATENCY`). Unset: kept, no boot line; `0`: made
/// whole in every frame, with its line; any other value: kept, and its line says so.
/// FALSIFIERS: accept any value (`1` turns keeping off); drop the boot line of an unknown value; read the value as a
/// number (`00` turns it off).
#[test]
fn the_keep_switch_turns_keeping_off_only_when_set_to_0() {
    assert_eq!((keep_switch_of(None), keep_boot_line(None)), (true, None), "unset: kept, no line");
    assert!(!keep_switch_of(Some("0")), "0: made whole in every frame");
    assert_eq!(
        keep_boot_line(Some("0")).as_deref(),
        Some("boot: FALCON_PANEL_KEEP=0 — a big panel's glass is made whole in every frame, nothing kept (a test switch)")
    );
    for v in ["1", "00", "no", ""] {
        assert!(keep_switch_of(Some(v)), "{v:?}: kept");
        assert_eq!(
            keep_boot_line(Some(v)),
            Some(format!("boot: FALCON_PANEL_KEEP={v:?} is not a value this switch knows (only \"0\"); a big panel's glass is kept while nothing beneath it changes"))
        );
    }
}

/// A KEPT BIG PANEL IS TODAY'S GLASS IN EVERY FRAME (job 5 of the laptop work, 18 November 2026). Two backdrops on one
/// device, one keeping each big panel's glass while nothing beneath it changes and one with keeping off (today's path,
/// `FALCON_PANEL_KEEP=0`), run through the same frames: 1 to 3 over picture A with the list scrolling (only the blocks
/// move); 4 over picture B (one texel changed at the far corner of Settings' read) and 5 to 7 over B (7 with a texel
/// outside the read changed too); 8 with Settings moved by one device pixel, 9 as 8; 10 and 11 with Sections drawn after Settings; 12 after the
/// canvas grew, 13 as 12; 14 without Settings (it gives back what it kept), 15 and 16 with it again. In every frame
/// each drawn surface's canvas tile and Settings' fade rows are the same bytes on both, and the flag (read back here
/// only) says the kept path ran exactly where nothing beneath changed and the CPU key did not change.
/// FALSIFIERS: see the job's report (each step's red run).
#[test]
fn a_kept_big_panel_is_todays_glass_in_every_frame() {
    let Some((device, queue)) = device() else {
        eprintln!("skip: no adapter");
        return;
    };
    let kit = GlassKit::new(&device);
    let mut runs: Vec<Vec<(usize, Vec<Out>)>> = Vec::new();
    for keep in [false, true] {
        let mut b = backdrop(&device, kit.clone(), keep);
        let mut frames = Vec::new();
        run_sequence(&device, &queue, &mut b, |n, outs| frames.push((n, outs)));
        if keep {
            // For the report: what Settings keeps at 150 % on a 2160 x 1350 surface.
            eprintln!("KEPT-SIZES settings {:?}", b.kept_of(Surface::Settings));
            // For the report: the two frosts' pyramid tops at this size (each frost records top + 5 passes).
            let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
            let p = settings_at(1.0 / SCALE);
            let t = plan(&[DSurface { surf: Surface::Settings, rect: p, radius: 16.0, hover: 0.0, backing: None, hole: None, light: None }], SCALE, &m, (4096, 4096)).expect("planned");
            let (s, bend) = (t[0].shape, glass::bend_reach(&t[0].params) as f32 + 2.0);
            let bp = [(s.x - bend).floor().max(0.0), (s.y - bend).floor().max(0.0), (s.x + s.w + bend).ceil().min(W as f32), (s.y + s.h + bend).ceil().min(H as f32)];
            let v = view_of(p).map(|x| x * SCALE);
            let c = [v[0].max(s.x), v[1].max(s.y), (v[0] + v[2]).min(s.x + s.w), (v[1] + v[3]).min(s.y + s.h)];
            let bb = [c[0].floor() - 1.0, c[1].floor() - 1.0, c[2].ceil() + 1.0, c[3].ceil() + 1.0];
            let top = |r: [f32; 4], sigma: f32| {
                let rect = [r[0] as u32, r[1] as u32, (r[2] - r[0]) as u32, (r[3] - r[1]) as u32];
                let band = falcon_gpu::soft_edge::EdgeBand {
                    rect,
                    from: falcon_gpu::soft_edge::EdgeSide::Top,
                    length: rect[3] as f32 / SCALE + 1.0,
                    scale: SCALE,
                    sigma_edge: sigma,
                    blur: falcon_gpu::soft_edge::Curve::Plateau { t: 0.5, p: 1.0 },
                    shade_edge: 0.0,
                    shade: falcon_gpu::soft_edge::Curve::Cubic,
                    tone: [0.0; 3],
                };
                (rect, falcon_gpu::soft_edge::plan(&band).expect("plan").map(|p| p.top))
            };
            eprintln!("KEPT-PASSES panel frost {:?}, blocks' frost {:?}", top(bp, 12.0), top(bb, 24.0));
        }
        runs.push(frames);
    }
    let (off, on) = (&runs[0], &runs[1]);
    assert_eq!(off.len(), on.len());
    // Where the kept path must run (0) and where the full path must (255): the first frame, a change under the read, a
    // move, a new canvas, and a surface back after a frame without it. (Settings in frame 10: either; Sections joins
    // and the plan may move Settings' tile.)
    let want = |n: usize, s: Surface| -> Option<u8> {
        match (n, s) {
            (10, Surface::Settings) => None,
            (1 | 4 | 8 | 10 | 12 | 14 | 15, _) => Some(255),
            _ => Some(0),
        }
    };
    let mut flags = Vec::new();
    for (n, outs) in on {
        for o in outs {
            let (flag, forced) = o.flag.expect("keeping on: a flag");
            flags.push(format!("{n} {}: {flag}{}", o.surf.name(), if forced { " (key)" } else { "" }));
            if let Some(w) = want(*n, o.surf) {
                assert_eq!(flag, w, "frame {n} {}: the flag (255 = the full path ran); the flags so far: {flags:?}", o.surf.name());
            }
        }
    }
    eprintln!("KEPT-FLAGS {}", flags.join(", "));
    for ((n, a), (_, b)) in off.iter().zip(on) {
        assert_eq!(a.len(), b.len(), "frame {n}: the same surfaces drawn");
        for (a, b) in a.iter().zip(b) {
            assert!(a.tile == b.tile, "frame {n} {}: the kept panel's canvas tile differs from today's", a.surf.name());
            assert!(a.fade == b.fade, "frame {n} {}: the kept panel's fade rows differ from today's", a.surf.name());
        }
    }
}

/// THE FLAG LOG AFTER A LOST DEVICE (the review of the second laptop build, panel-kept F1). The glass log's detail reads
/// each kept panel's flag from a pool of mapped buffers. A device that is lost has its buffers destroyed by wgpu-core,
/// and reading one whose map had already succeeded panics; so once the app's latch says lost, the pool is dropped
/// unread and nothing more is copied. Here: a flag read back as before (1 kept of 1); then a second flag's buffer
/// mapped, the device destroyed and polled, and the frame's end told the device is lost: nothing read (0 of 0), the
/// pool empty, and the next copy refused, also in a later frame told nothing.
/// FALSIFIERS: drop the `lost` test in `FlagLog::end_frame` (the mapped buffer is read: 1 of 1, or a panic); drop the
/// latch in `FlagLog::copy` (a copy is recorded after the loss).
#[test]
fn the_flag_log_reads_nothing_once_the_device_is_lost() {
    let Some((device, queue)) = device() else {
        eprintln!("skip: no adapter");
        return;
    };
    let flag = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kept-row-flag"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(flag.as_image_copy(), &[0, 0, 0, 0], wgpu::TexelCopyBufferLayout::default(), wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 });
    let mut log = FlagLog::default();
    let frame = |log: &mut FlagLog| {
        let mut enc = device.create_command_encoder(&Default::default());
        let copied = log.copy(&device, &mut enc, &flag);
        queue.submit([enc.finish()]);
        if copied {
            log.copied();
        }
        copied
    };
    // Before the loss: the flag is copied, mapped at the frame's end, and read at the next one.
    assert!(frame(&mut log), "a copy before the loss");
    assert_eq!(log.end_frame(false), (0, 0), "nothing has come back yet");
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(log.end_frame(false), (1, 1), "the flag read back: the kept path (0)");
    // A second flag mapped, then the device lost.
    assert!(frame(&mut log), "a copy before the loss");
    assert_eq!(log.end_frame(false), (0, 0));
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(log.pool.iter().any(|b| b.state.load(Ordering::Acquire) == 2), "a buffer mapped, waiting to be read");
    // The encoder of the frame after the loss is made before it: a lost device is asked nothing here.
    let mut after = device.create_command_encoder(&Default::default());
    device.destroy();
    let _ = device.poll(wgpu::PollType::Poll);
    assert_eq!(log.end_frame(true), (0, 0), "lost: the mapped buffer is not read");
    assert!(log.pool.is_empty() && log.cur.is_none(), "lost: the pool is dropped");
    assert!(!log.copy(&device, &mut after, &flag), "lost: nothing more is copied");
    assert_eq!(log.end_frame(false), (0, 0), "a later frame: still nothing");
    assert!(log.pool.is_empty(), "and no buffer made again");
    drop(after);
}

/// AFTER A GROWTH NOTHING OF THE BIG PANELS' GLASS HOLDS THE OLD CANVAS (the review of the second laptop build,
/// panel-kept F3). `PanelGlass` keeps the canvas's view and bind groups over it (the comparison's, the clean tile's save
/// and restore), so the old canvas stayed allocated after `Backdrop::grow` until a big panel drew again. Here: Settings
/// drawn kept for two frames (the view and its set's bind groups held), the canvas grown, and then the view gone and no
/// bind group kept, in the window's own set or in Settings' kept set; the next frame draws on the new canvas.
/// FALSIFIER: drop the `forget_canvas` call in `Backdrop::grow` (the view and the bind groups are still held).
#[test]
fn after_a_growth_the_panel_glass_holds_nothing_of_the_old_canvas() {
    let Some((device, queue)) = device() else {
        eprintln!("skip: no adapter");
        return;
    };
    let mut b = backdrop(&device, GlassKit::new(&device), true);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("the frame"),
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    write(&queue, &target, &picture(W, H));
    let s = vec![(Surface::Settings, settings_at(0.0))];
    let held = |b: &Backdrop| {
        let st = b.st.borrow();
        let kept: usize = st.kept.iter().map(|(_, k)| k.bind_groups()).sum();
        (st.panel.holds_canvas_view(), st.panel.shared_bind_groups(), kept)
    };
    let _ = frame(&device, &queue, &mut b, &target, &s, 0.0);
    let _ = frame(&device, &queue, &mut b, &target, &s, 20.0);
    let before = held(&b);
    assert!(before.0 && before.2 > 0, "premise: the view and Settings' bind groups are held: {before:?}");
    let old = b.canvas_texture();
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (cw, ch) = b.canvas_size();
    let (_, da) = sizes_for((W as f32 / SCALE, H as f32 / SCALE), SCALE, rows);
    let _ = b.grow((cw + 256, ch + 256), da, &m).expect("grown");
    assert!(b.canvas_texture() != old, "premise: a new canvas");
    assert_eq!(held(&b), (false, 0, 0), "after the growth: no view, no bind group of the old canvas");
    let _ = frame(&device, &queue, &mut b, &target, &s, 40.0);
    assert!(held(&b).0, "the next frame draws on the new canvas");
}

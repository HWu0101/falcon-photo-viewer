//! Generated, headless marker-to-pixel proof. A window adapter with no native window draws the production
//! BackdropGlass image(s) over a generated band. Both comparison arms use the same adapter, target and device.
use super::*;
use crate::glass_trial::{materials_for, TrialValues};
use i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer;
use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, Model, SharedPixelBuffer};

mod fixture {
    slint::slint! {
        import { BackdropGlass } from "../../ui/panels.slint";
        import { GlassRect, GlassSlot } from "../../ui/structs.slint";
        import { GlassPiece, GlassRow, GroupedBackdropGlass } from "../../ui/glass_group.slint";
        export { GlassRect, GlassSlot, GlassPiece, GlassRow }
        export component Markers inherits Window {
            in property <image> ground;
            in property <image> canvas;
            in property <[GlassSlot]> slots;
            in property <[GlassPiece]> pieces;
            in property <bool> sliding;
            in property <length> slide-target;
            out property <length> slide-position: slide.x;
            out property <bool> group-ready: group.ready;
            slide := Rectangle {
                width: 0px; height: 0px; x: root.slide-target;
                animate x { duration: 140ms; easing: linear; }
            }
            pure function at-x(p: GlassPiece, x: length) -> GlassPiece {
                return {
                    rect: { x: x, y: p.rect.y, w: p.rect.w, h: p.rect.h },
                    radius: p.radius, hover: p.hover, fade: p.fade, measure-width: p.measure-width,
                    measure-height: p.measure-height, measure-center-y: p.measure-center-y, tint: p.tint
                };
            }
            Image { width: 100%; height: 100%; source: root.ground; image-fit: fill; image-rendering: pixelated; }
            group := GroupedBackdropGlass {
                source: root.canvas;
                pieces: root.sliding && root.pieces.length == 7
                    ? [root.pieces[0], root.pieces[1], root.pieces[2], root.at-x(root.pieces[3], root.pieces[3].rect.x + slide.x),
                       root.pieces[4], root.pieces[5], root.pieces[6]] : root.pieces;
            }
            for i in [0,1,2,3,4,5,6]: BackdropGlass {
                slot: root.slots[i]; opacity: self.slot.on ? 1 : 0; source: root.canvas;
            }
        }
    }
}

const W: u32 = 760;
const H: u32 = 80;
const Y: f32 = 26.0;
// The title bar's accent-soft at rest (#3f8cff29).
const TINT: [u8; 4] = [0x3f, 0x8c, 0xff, 0x29];

struct Offscreen {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    size: slint::PhysicalSize,
    clock: std::cell::Cell<Duration>,
}

impl WindowAdapter for Offscreen {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size
    }
}

struct OffscreenPlatform(Rc<Offscreen>);
impl Platform for OffscreenPlatform {
    fn duration_since_start(&self) -> Duration {
        self.0.clock.get()
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[derive(Clone, Copy)]
struct Piece {
    rect: [f32; 4],
    radius: f32,
    hover: f32,
    fade: f32,
    window: Option<(f32, f32, f32)>,
    tint: Option<[u8; 4]>,
}

fn pieces() -> Vec<Piece> {
    (0..7)
        .map(|i| Piece {
            rect: [
                26.0 + 104.0 * i as f32,
                Y,
                56.0 + 4.0 * (i % 3) as f32,
                26.0,
            ],
            radius: 4.0 + (i % 3) as f32 * 2.0,
            hover: 0.0,
            fade: 1.0,
            window: None,
            tint: None,
        })
        .collect()
}

fn single(p: Piece) -> DSurface {
    DSurface {
        surf: Surface::CompareA,
        rect: p.rect,
        radius: p.radius,
        hover: p.hover,
        backing: None,
        hole: None,
        light: None,
    }
}

fn declared(p: Piece) -> fixture::GlassPiece {
    let [x, y, w, h] = p.rect;
    let (width, height, center) = p.window.unwrap_or_default();
    fixture::GlassPiece {
        rect: fixture::GlassRect { x, y, w, h },
        radius: p.radius,
        hover: p.hover,
        fade: p.fade,
        measure_width: width,
        measure_height: height,
        measure_center_y: center,
        tint: p.tint.map_or_else(slint::Color::default, |[r, g, b, a]| {
            slint::Color::from_argb_u8(a, r, g, b)
        }),
    }
}

// Slint gives each compiled component module its own Rust types. The fixture imports the real
// GroupedBackdropGlass and reads the model it actually publishes, then hands its fields to the app planner.
fn published(p: fixture::GlassPiece) -> crate::ui::GlassPiece {
    crate::ui::GlassPiece {
        rect: crate::ui::GlassRect {
            x: p.rect.x,
            y: p.rect.y,
            w: p.rect.w,
            h: p.rect.h,
        },
        radius: p.radius,
        hover: p.hover,
        fade: p.fade,
        measure_width: p.measure_width,
        measure_height: p.measure_height,
        measure_center_y: p.measure_center_y,
        tint: p.tint,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Passes {
    ui: u64,
    glass: u64,
    markers: usize,
}

fn slot(t: &Tile, scale: f32, gen: i32) -> fixture::GlassSlot {
    fixture::GlassSlot {
        on: true,
        gen,
        x: t.org[0] as f32 / scale,
        y: t.org[1] as f32 / scale,
        w: t.canvas[2] as f32 / scale,
        h: t.canvas[3] as f32 / scale,
        clip_x: t.canvas[0] as i32,
        clip_y: t.canvas[1] as i32,
        clip_w: t.canvas[2] as i32,
        clip_h: t.canvas[3] as i32,
        ..Default::default()
    }
}

struct Paint {
    backdrop: Backdrop,
    material: Materials,
    scale: f32,
    singles: Option<Vec<Tile>>,
    old_revision: i32,
    published_x: Option<f32>,
    encoded: Option<(u64, usize)>,
    complete: Option<(u64, usize)>,
}

impl Paint {
    fn before(&mut self, ui: &fixture::Markers) {
        let grouped = self.singles.is_none();
        let global = ui.global::<fixture::GlassRow>();
        if grouped && self.old_revision != global.get_revision() {
            assert!(
                !ui.get_group_ready(),
                "a newly published layout must hide a stale slot"
            );
        }
        let row = ShapeRow::from_pieces(global.get_pieces().iter().map(published));
        self.published_x = global.get_pieces().row_data(3).map(|p| p.rect.x);
        let tiles = match self.singles.take() {
            Some(tiles) => tiles,
            None => {
                let surfaces: Vec<_> = row.as_ref().map(ShapeRow::surface).into_iter().collect();
                let mut tiles = plan(
                    &surfaces,
                    self.scale,
                    &self.material,
                    self.backdrop.canvas_size(),
                )
                .expect("planned row");
                if let Some(row) = &row {
                    row.apply(&mut tiles[0], self.scale, &self.material);
                }
                tiles
            }
        };
        let glass_passes = tiles
            .iter()
            .map(|t| u64::from(t.params.passes() * t.params.repeat))
            .sum();
        let markers = tiles.len();
        global.set_slot(if grouped {
            tiles
                .first()
                .map(|t| slot(t, self.scale, global.get_revision()))
                .unwrap_or_default()
        } else {
            Default::default()
        });
        assert_eq!(
            ui.get_group_ready(),
            grouped && row.is_some(),
            "marker readiness before this frame"
        );
        self.backdrop.begin_frame(tiles, None, None);
        self.encoded = Some((glass_passes, markers));
    }

    fn after(&mut self) {
        let counts = self.encoded.take().expect("BeforeRendering ran");
        let report = self.backdrop.end_frame(Instant::now());
        if !report.failed.is_empty() || report.drawn.len() != counts.1 {
            println!(
                "ROW marker @{0}: planned {1}, drawn {2}, failed {3:?}",
                self.scale,
                counts.1,
                report.drawn.len(),
                report.failed
            );
        }
        assert!(
            report.failed.is_empty(),
            "marker failures: {:?}",
            report.failed
        );
        assert_eq!(report.drawn.len(), counts.1, "every planned marker ran");
        self.complete = Some(counts);
    }
}

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    adapter: Rc<Offscreen>,
    ui: fixture::Markers,
    paint: Rc<RefCell<Paint>>,
    scale: f32,
}

impl Rig {
    fn new(scale: f32) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("this proof needs a GPU");
        let (device, queue) = pollster::block_on(gpu.request_device(&wgpu::DeviceDescriptor {
            required_limits: falcon_gpu::app_device_limits(&gpu.limits()),
            ..Default::default()
        }))
        .expect("device");
        let renderer = FemtoVGWGPURenderer::new(instance, device.clone(), queue.clone())
            .expect("offscreen renderer");
        let size = slint::PhysicalSize::new((W as f32 * scale) as u32, (H as f32 * scale) as u32);
        let adapter = Rc::new_cyclic(|weak: &std::rc::Weak<Offscreen>| {
            let weak: std::rc::Weak<dyn WindowAdapter> = weak.clone();
            Offscreen {
                window: slint::Window::new(weak),
                renderer,
                size,
                clock: std::cell::Cell::new(Duration::ZERO),
            }
        });
        slint::platform::set_platform(Box::new(OffscreenPlatform(adapter.clone())))
            .expect("headless platform");
        let ui = fixture::Markers::new().expect("fixture");
        ui.show().expect("headless adapter");
        adapter
            .window
            .dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        adapter.window.dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(W as f32, H as f32),
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("generated row"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let material = materials_for(&TrialValues::default(), scale, [16.0 / 255.0; 3]);
        let backdrop = Backdrop::new_with(
            GlassKit::new(&device),
            (size.width + 256, size.height + 256),
            (size.width + 256, size.height + 256),
            &material,
            false,
        )
        .expect("backdrop");
        ui.set_canvas(backdrop.image());
        let paint = Rc::new(RefCell::new(Paint {
            backdrop,
            material,
            scale,
            singles: Some(Vec::new()),
            old_revision: 0,
            published_x: None,
            encoded: None,
            complete: None,
        }));
        let notify = paint.clone();
        let weak_ui = ui.as_weak();
        ui.window()
            .set_rendering_notifier(move |state, _| match state {
                slint::RenderingState::BeforeRendering => {
                    notify.borrow_mut().before(&weak_ui.upgrade().unwrap())
                }
                slint::RenderingState::AfterRendering => notify.borrow_mut().after(),
                _ => {}
            })
            .expect("headless rendering notifier");
        Self {
            device,
            queue,
            target,
            adapter,
            ui,
            paint,
            scale,
        }
    }

    fn ground(&self, gray: impl Fn(u32, u32) -> u8) {
        let w = self.target.width();
        let h = self.target.height();
        let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
        for (i, px) in buf.make_mut_bytes().chunks_exact_mut(4).enumerate() {
            let v = gray(i as u32 % w, i as u32 / w);
            px.copy_from_slice(&[v, v, v, 255]);
        }
        self.ui.set_ground(Image::from_rgba8(buf));
    }

    fn frame(&mut self, pieces: &[Piece], grouped: bool) -> (Passes, f64) {
        let input: Vec<_> = if grouped {
            pieces.iter().copied().map(declared).collect()
        } else {
            Vec::new()
        };
        let old_revision = self.ui.global::<fixture::GlassRow>().get_revision();
        if !self.ui.get_pieces().iter().eq(input.iter().cloned()) {
            self.ui
                .set_pieces(Rc::new(slint::VecModel::from(input)).into());
        }
        let start = Instant::now();
        {
            let mut paint = self.paint.borrow_mut();
            let mut slots = Vec::new();
            paint.singles = (!grouped).then(|| {
                let surfaces: Vec<_> = pieces.iter().copied().map(single).collect();
                let tiles = plan(
                    &surfaces,
                    self.scale,
                    &paint.material,
                    paint.backdrop.canvas_size(),
                )
                .expect("planned singles");
                slots.extend(tiles.iter().map(|t| slot(t, self.scale, 0)));
                tiles
            });
            slots.resize(7, Default::default());
            if !self.ui.get_slots().iter().eq(slots.iter().cloned()) {
                self.ui
                    .set_slots(Rc::new(slint::VecModel::from(slots)).into());
            }
            paint.old_revision = old_revision;
            paint.complete = None;
        }
        // The real winit event loop advances the same Slint timers/animations before painting.
        slint::platform::update_timers_and_animations();
        let before = WGPURenderer::render_counts();
        self.adapter
            .renderer
            .render_to_texture(&self.target)
            .expect("render");
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("completed frame");
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let after = WGPURenderer::render_counts();
        let (glass, markers) = self
            .paint
            .borrow_mut()
            .complete
            .take()
            .expect("AfterRendering ran");
        if grouped {
            let live = pieces
                .iter()
                .filter(|p| p.fade > 0.0 && p.rect[2] > 0.0 && p.rect[3] > 0.0)
                .count();
            assert_eq!(
                markers,
                usize::from((1..=glass::MAX_SHAPES).contains(&live)),
                "grouped marker in this very frame"
            );
        }
        (
            Passes {
                ui: after.passes - before.passes,
                glass,
                markers,
            },
            ms,
        )
    }

    fn pixels(&mut self, pieces: &[Piece], grouped: bool) -> Vec<u8> {
        self.frame(pieces, grouped);
        super::kept_tests::read(
            &self.device,
            &self.queue,
            &self.target,
            [0, 0, self.target.width(), self.target.height()],
        )
    }

    fn rgb(&self, frame: &[u8], x: f32, y: f32) -> [u8; 3] {
        let i = (((y * self.scale) as u32 * self.target.width() + (x * self.scale) as u32) * 4)
            as usize;
        frame[i..i + 3].try_into().unwrap()
    }
}

fn luma(rgb: [u8; 3]) -> f64 {
    glass::luminance(rgb.map(|c| f64::from(c) / 255.0))
}

fn centered(p: Piece) -> (f32, f32) {
    (p.rect[0] + p.rect[2] / 2.0, p.rect[1] + p.rect[3] / 2.0)
}

fn check_row(scale: f32) -> Vec<String> {
    let mut rig = Rig::new(scale);
    let mut problems = Vec::new();
    let row = pieces();
    let check = |ok: bool, message: &str, problems: &mut Vec<String>| {
        if !ok {
            problems.push(message.to_string());
        }
    };
    rig.ground(|x, _| {
        if ((x as f32 / scale) as u32 / 104).is_multiple_of(2) {
            244
        } else {
            62
        }
    });
    let singles = rig.pixels(&row, false);
    let group = rig.pixels(&row, true);
    let mut diff = 0;
    let mut max_diff = 0u8;
    for (a, b) in group.chunks_exact(4).zip(singles.chunks_exact(4)) {
        if a != b {
            diff += 1;
        }
        max_diff = max_diff.max(a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap());
    }
    println!(
        "ROW paired pixels @{scale}: {diff} different of {}, largest channel difference {max_diff}",
        group.len() / 4
    );
    check(
        diff == 0,
        "seven separate pills and one grouped row differ",
        &mut problems,
    );
    for (i, p) in row.iter().enumerate() {
        let (x, y) = centered(*p);
        let rgb = rig.rgb(&group, x, y);
        let single = rig.rgb(&singles, x, y);
        println!(
            "ROW strength @{scale} slot {i}: {:?} grouped, {:?} single",
            rgb, single
        );
        check(
            rgb == single
                && if i.is_multiple_of(2) {
                    rgb[0] < 175
                } else {
                    (60..=64).contains(&rgb[0])
                },
            "bright/dark slots need independent transmission",
            &mut problems,
        );
    }
    let mut changed = row.clone();
    changed[1].hover = 1.0;
    changed[2].fade = 0.5;
    changed[4].fade = 0.0;
    let fx = rig.pixels(&changed, true);
    let (hover_x, cy) = centered(row[1]);
    let (half_x, _) = centered(row[2]);
    let (gone_x, _) = centered(row[4]);
    let midpoint = (u16::from(rig.rgb(&group, half_x, cy)[0]) + 244).div_ceil(2) as u8;
    let hovered = rig.rgb(&fx, hover_x, cy)[0];
    let half = rig.rgb(&fx, half_x, cy)[0];
    let gone = rig.rgb(&fx, gone_x, cy)[0];
    println!("ROW hover/fade @{scale}: hover {} -> {hovered}, half {half} expected {midpoint}, zero {gone} expected 244",
        rig.rgb(&group,hover_x,cy)[0]);
    check(
        hovered < rig.rgb(&group, hover_x, cy)[0] && half.abs_diff(midpoint) <= 1 && gone == 244,
        "per-slot hover and half/zero fade",
        &mut problems,
    );
    for i in [0usize, 3, 5, 6] {
        let (x, y) = centered(row[i]);
        check(
            rig.rgb(&fx, x, y) == rig.rgb(&group, x, y),
            "a sibling inherited hover/fade",
            &mut problems,
        );
    }
    // Tint is compared with the same frame without tint, so transmission and frost are identical on both sides.
    rig.ground(|_, _| 102);
    let neutral = rig.pixels(&row, true);
    let mut colored = row.clone();
    let generated_tint = [73, 153, 255, 41]; // same requested colour as the red proof
    colored[3].tint = Some(TINT);
    colored[5].tint = Some(generated_tint);
    let result = rig.pixels(&colored, true);
    let (x, y) = centered(row[3]);
    let base = rig.rgb(&neutral, x, y);
    let actual = rig.rgb(&result, x, y);
    let expected: [u8; 3] = std::array::from_fn(|i| {
        ((u32::from(base[i]) * (255 - u32::from(TINT[3]))
            + u32::from(TINT[i]) * u32::from(TINT[3])
            + 127)
            / 255) as u8
    });
    println!("ROW tint @{scale}: ground {base:?}, expected {expected:?}, got {actual:?}");
    check(
        expected.iter().zip(actual).all(|(a, b)| a.abs_diff(b) <= 1),
        "rest tint arithmetic",
        &mut problems,
    );
    let (x, y) = centered(row[5]);
    let original_tint = rig.rgb(&result, x, y);
    println!("ROW generated tint @{scale}: expected [97, 110, 127], got {original_tint:?}");
    check(
        original_tint == [97, 110, 127],
        "two independently coloured pieces at rest",
        &mut problems,
    );
    let (x, y) = centered(row[2]);
    check(
        rig.rgb(&result, x, y) == rig.rgb(&neutral, x, y),
        "tint escaped to a sibling",
        &mut problems,
    );
    // Slide the middle piece in the broad gap. Each frame is compared with independent one-piece draws for the
    // SAME frame's layout, including fractional logical positions at high DPI.
    rig.ground(|_, _| 224);
    let mut sliding = row.clone();
    for i in [1, 2, 4, 5] {
        sliding[i].fade = 0.0;
    }
    rig.ui.set_sliding(true);
    rig.frame(&sliding, true);
    rig.ui.set_slide_target(14.0);
    let mut snapshots = Vec::new();
    for ms in [0u64, 35, 70, 105, 140] {
        rig.adapter.clock.set(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        let pixels = rig.pixels(&sliding, true); // two distant anchors; no Rust layout/model change while Slint animates
        let delta = rig.ui.get_slide_position();
        let pushed = rig.paint.borrow().published_x.unwrap() - sliding[3].rect[0];
        check(
            (pushed - delta).abs() < 0.02,
            &format!("at {ms}ms Slint x offset {delta} but BeforeRendering received {pushed}"),
            &mut problems,
        );
        check(
            (delta - ms as f32 * 0.1).abs() <= 0.02,
            "the real layout advances on the 140ms clock",
            &mut problems,
        );
        snapshots.push((delta, pixels));
    }
    rig.ui.set_sliding(false);
    println!(
        "ROW motion @{scale}: Slint offsets at 0/35/70/105/140 ms: {:?}",
        snapshots
            .iter()
            .map(|(delta, _)| *delta)
            .collect::<Vec<_>>()
    );
    for (delta, a) in snapshots {
        let mut moving = [row[0], row[3], row[6]];
        moving[1].rect[0] += delta;
        let b = rig.pixels(&moving, false);
        check(
            a == b,
            &format!("moving piece at offset {delta}"),
            &mut problems,
        );
    }
    let ground = rig.pixels(&[], false);
    let too_many = vec![row[0]; glass::MAX_SHAPES + 1];
    check(
        rig.pixels(&too_many, true) == ground && rig.pixels(&[], true) == ground,
        "empty and over-limit grouped markers must leave the ground untouched",
        &mut problems,
    );
    // Linear-light slope under a 26px tall pill; its last text row is brighter than its 24px mean.
    // The central 24px of each row avoid the rounded ends; all the declared 14 text rows are measured.
    rig.ground(|_, y| {
        let light = (0.10 + (y as f64 / f64::from(scale) - f64::from(Y)) * 0.012).clamp(0.04, 0.64);
        ((1.055 * light.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8
    });
    let mut text = [row[0]];
    let legacy = rig.pixels(&text, false);
    text[0].window = Some((24.0, 14.0, 13.0));
    let measured = rig.pixels(&text, true);
    let light = rig.paint.borrow().material.pills.light;
    rig.paint.borrow_mut().material.pills.light = 0.0;
    let unlit = rig.pixels(&text, true);
    rig.paint.borrow_mut().material.pills.light = light;
    // Pixel centres inside the half-open logical rectangle (including the fractional display scales).
    let range = |a: f32, b: f32| (a * scale - 0.5).ceil() as u32..(b * scale - 0.5).ceil() as u32;
    let (x, _) = centered(text[0]);
    let row_max = |frame: &[u8]| {
        range(Y + 6.0, Y + 20.0)
            .map(|y| {
                let samples = range(x - 12.0, x + 12.0);
                let n = samples.len();
                samples
                    .map(|x| {
                        let i = ((y * rig.target.width() + x) * 4) as usize;
                        luma(frame[i..i + 3].try_into().unwrap())
                    })
                    .sum::<f64>()
                    / n as f64
            })
            .fold(0.0, f64::max)
    };
    let old = row_max(&legacy);
    let new = row_max(&measured);
    let ceiling = glass::luminance([f64::from(glass::ceiling_for(glass::PANEL_RATIO)); 3]);
    let ink = luma([247; 3]);
    let contrast = |l: f64| (ink + 0.05) / (l + 0.05);
    let mut max_added_light = 0.0f64;
    for y in range(Y + 6.0, Y + 20.0) {
        for x in range(x - 12.0, x + 12.0) {
            let i = ((y * rig.target.width() + x) * 4) as usize;
            let c = |frame: &[u8]| contrast(luma(frame[i..i + 3].try_into().unwrap()));
            max_added_light = max_added_light.max(c(&unlit) - c(&measured));
        }
    }
    println!("ROW own light @{scale}: largest contrast loss in text band {max_added_light:.4}");
    println!("ROW text @{scale}: brightest old {old:.5} ({:.3}:1), new {new:.5} ({:.3}:1), ceiling {ceiling:.5}",
        (ink+0.05)/(old+0.05), (ink+0.05)/(new+0.05));
    check(
        old > ceiling + 0.02 && new <= ceiling && contrast(new) >= glass::PANEL_RATIO,
        "text rows must meet the ceiling; original window must breach it",
        &mut problems,
    );

    // Six-pixel gaps put adjacent pill shadows on each other's edges. Separate markers also read
    // those earlier shadows from the frame. Quantify that difference on the actual composited frame.
    let mut close = row.clone();
    let mut next_x = 26.0;
    for p in &mut close {
        p.rect[0] = next_x;
        next_x += p.rect[2] + 6.0;
    }
    rig.ground(|_, _| 184);
    let separate = rig.pixels(&close, false);
    let together = rig.pixels(&close, true);
    let mut edge_count = 0usize;
    let mut edge_peak = 0u8;
    let mut max_depth = 0.0f32;
    let mut outside_overlap = 0usize;
    let mut text_diffs = 0usize;
    let p = rig.paint.borrow().material.pills;
    let reach = (glass::shadow_margin(scale) as f32
        + glass::backdrop_reach(&p)
        + glass::bend_reach(&p) as f32)
        / scale;
    for (i, (a, b)) in together
        .chunks_exact(4)
        .zip(separate.chunks_exact(4))
        .enumerate()
    {
        if a == b {
            continue;
        }
        let x = ((i as u32 % rig.target.width()) as f32 + 0.5) / scale;
        let y = ((i as u32 / rig.target.width()) as f32 + 0.5) / scale;
        let mut supports = 0;
        for p in &close {
            let [left, top, w, h] = p.rect;
            let depth = (x - left).min(left + w - x).min(y - top).min(top + h - y);
            max_depth = max_depth.max(depth);
            supports += usize::from(depth >= -reach);
            let (cx, cy) = centered(*p);
            text_diffs +=
                usize::from((-12.0..12.0).contains(&(x - cx)) && (-7.0..7.0).contains(&(y - cy)));
        }
        outside_overlap += usize::from(supports < 2);
        edge_count += 1;
        edge_peak = edge_peak.max(a.iter().zip(b).map(|(u, v)| u.abs_diff(*v)).max().unwrap());
    }
    println!("ROW six-pixel gaps @{scale}: {edge_count} different of {}, peak {edge_peak}/255, deepest differing body pixel {max_depth:.2} logical px", together.len()/4);
    rig.paint.borrow_mut().material.pills.shadow = false;
    let unshadowed_single = rig.pixels(&close, false);
    let unshadowed_group = rig.pixels(&close, true);
    rig.paint.borrow_mut().material.pills.shadow = p.shadow;
    let unshadowed_diff = unshadowed_group
        .chunks_exact(4)
        .zip(unshadowed_single.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    println!("ROW compact control @{scale}: {unshadowed_diff} pixels differ with shadow disabled; with shadow {outside_overlap} outside overlapping {reach:.1}px effect footprints, {text_diffs} in seven central text grounds");
    check(unshadowed_diff == 0 && outside_overlap == 0 && text_diffs == 0, "compact differences must require shadow and share two effect footprints; central text grounds must match", &mut problems);

    // Adjacent pairs alternate order to balance drift. Two warm-up pairs are discarded. No readback is timed.
    let mut times = [Vec::new(), Vec::new()];
    let mut cost = [None, None];
    for pair in 0usize..18 {
        for grouped in if pair.is_multiple_of(2) {
            [false, true]
        } else {
            [true, false]
        } {
            rig.frame(&close, grouped); // settle the chosen fixture arm before its timed steady frame
            let (passes, ms) = rig.frame(&close, grouped);
            if pair >= 2 {
                let arm = grouped as usize;
                if let Some(p) = cost[arm] {
                    assert_eq!(p, passes, "steady pass count");
                }
                cost[arm] = Some(passes);
                times[arm].push(ms);
            }
        }
    }
    let mut saved: Vec<_> = times[0]
        .iter()
        .zip(&times[1])
        .map(|(single, group)| single - group)
        .collect();
    saved.sort_by(f64::total_cmp);
    let n = saved.len();
    println!("ROW paired time @{scale}: seven singles minus group, median {:.3} ms; group faster in {}/{n} pairs",
        (saved[n/2-1] + saved[n/2]) / 2.0, saved.iter().filter(|s| **s > 0.0).count());
    for t in &mut times {
        t.sort_by(f64::total_cmp);
    }
    for (i, label) in ["seven singles", "one group"].into_iter().enumerate() {
        let n = times[i].len();
        println!(
            "ROW timing @{scale} {label}: {:?}, median {:.3} ms, middle half {:.3} to {:.3} ms over {n} pairs",
            cost[i].unwrap(),
            (times[i][n / 2 - 1] + times[i][n / 2]) / 2.0,
            (times[i][n / 4 - 1] + times[i][n / 4]) / 2.0,
            (times[i][3 * n / 4 - 1] + times[i][3 * n / 4]) / 2.0
        );
    }
    let (a, b) = (cost[0].unwrap(), cost[1].unwrap());
    check(
        a.markers == 7
            && b.markers == 1
            && a.glass == 7 * b.glass
            && b.glass > 0
            && a.ui + a.glass > b.ui + b.glass,
        "one set of glass passes for the row",
        &mut problems,
    );
    for problem in &problems {
        println!("ROW failure @{scale}: {problem}");
    }
    problems
}

#[test]
#[ignore = "explicit paired headless GPU measurement"]
fn shape_row_pixels_and_cost() {
    let mut all = Vec::new();
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        // Each scale gets a clean thread-local Slint platform and hook, like a fresh window.
        match std::thread::spawn(move || check_row(scale)).join() {
            Ok(problems) => all.extend(problems.into_iter().map(|p| format!("@{scale} {p}"))),
            Err(_) => all.push(format!("@{scale} frame setup or rendering failed")),
        }
    }
    assert!(all.is_empty(), "{}", all.join(" | "));
}

//! The roll's marks against the app's Slint drawings, with generated cells only.
//! `FALCON_LOOK_BADGES=<folder>` runs this lane and writes its raw frame evidence.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{GlyphPage, PageStore};

#[path = "../src/roll_badges.rs"]
mod production;
use std::path::Path;

mod fx {
    slint::slint! {
        import "../assets/fonts/Inter-Regular.ttf";
        import "../assets/fonts/Inter-Medium.ttf";
        import "../assets/fonts/Inter-SemiBold.ttf";
        import "../assets/fonts/Inter-Bold.ttf";
        import { Theme } from "../ui/theme.slint";
        import { CullBadge } from "../ui/filmstrip.slint";
        import { Chip, ChipRole } from "../ui/widgets.slint";
        export { Theme }
        export component Oracle inherits Window {
            background: root.ground;
            default-font-family: "Inter";
            in property <color> ground: transparent;
            in property <int> mark;
            in property <length> bx: 8px;
            in property <length> by: 8px;
            in property <image> picture;
            in property <bool> show-picture: false;
            if root.show-picture : Image { source: root.picture; width: 100%; height: 100%; }
            if !root.show-picture && root.mark < 2 : CullBadge {
                x: root.bx; y: root.by; flag: root.mark == 0; reject: root.mark == 1;
            }
            if !root.show-picture && root.mark >= 2 : Chip {
                x: root.bx; y: root.by; role: ChipRole.badge; text: root.mark - 1;
            }
        }
    }
}

fn surface(gpu: &Gpu, size: [u32; 2]) -> (Rc<Headless>, wgpu::Texture) {
    let renderer =
        FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone())
            .expect("badge renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless {
            window: slint::Window::new(weak),
            renderer,
            size: Cell::new(slint::PhysicalSize::new(size[0], size[1])),
        }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("badge reference"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    (adapter, target)
}

fn frame(gpu: &Gpu, adapter: &Headless, target: &wgpu::Texture) -> Vec<u8> {
    let mut pixels = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        adapter
            .renderer
            .render_to_texture(target)
            .expect("badge frame");
        pixels = read_rgba(gpu, target);
    }
    pixels
}

fn oracle(
    gpu: &Gpu,
    scale: f32,
    mark: i32,
    size: [u32; 2],
    at: [u32; 2],
    ground: slint::Color,
) -> Vec<u8> {
    let (adapter, target) = surface(gpu, size);
    let ui = fx::Oracle::new().expect("badge oracle");
    adapter
        .window
        .dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    adapter.window.dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(size[0] as f32 / scale, size[1] as f32 / scale),
    });
    ui.global::<fx::Theme>().set_device_scale(scale);
    ui.set_mark(mark);
    ui.set_bx(at[0] as f32 / scale);
    ui.set_by(at[1] as f32 / scale);
    ui.set_ground(ground);
    ui.show().expect("badge oracle shown offscreen");
    let pixels = frame(gpu, &adapter, &target);
    ui.hide().ok();
    pixels
}

fn crop(pixels: &[u8], width: u32, at: [u32; 2], size: [u32; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    for y in at[1]..at[1] + size[1] {
        let start = ((y * width + at[0]) * 4) as usize;
        out.extend_from_slice(&pixels[start..start + size[0] as usize * 4]);
    }
    out
}

/// A generated cell, with or without its picture, through the production pass.
fn tile(
    gpu: &Gpu,
    scale: f32,
    size: [u32; 2],
    cell: [f32; 4],
    marks: u32,
    glyphs: &GlyphPage,
    picture: bool,
) -> Vec<u8> {
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 1).expect("badge pages");
    let mut uv = [0.0; 4];
    let mut layer = 0;
    if picture {
        let key = falcon_gpu::roll_pages::PhotoKey { folder: 0, row: 0 };
        store.slots.set_view(&[(key, 0)]);
        let slot = store.slots.reserve(key, 0).expect("generated picture slot");
        let photo = super::picture(128, 85, 71)
            .to_rgba8()
            .expect("generated picture");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: store.texture(),
                mip_level: 0,
                origin: store.spec.origin(slot.index),
                aspect: wgpu::TextureAspect::All,
            },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(128 * 4),
                rows_per_image: Some(85),
            },
            wgpu::Extent3d {
                width: 128,
                height: 85,
                depth_or_array_layers: 1,
            },
        );
        uv = store
            .image_uv(slot, [128, 85])
            .expect("generated picture UV");
        layer = store.spec.origin(slot.index).z;
    }
    let pages = pass.bind_pages_with_glyphs(store.view(), glyphs);
    // Empty cells use an opaque colour, so the oracle can compare the mark over exactly the same ground.
    let instance = Instance {
        cell,
        photo: [0.0, 0.0, cell[2], cell[3]],
        marks,
        uv,
        layer,
        state: if picture { 2 } else { 0 },
        tier: Tier::Medium as u32,
        ..Default::default()
    };
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let target = pass
        .encode(
            &gpu.queue,
            &mut enc,
            size,
            Style {
                scale,
                cell_fill: [38.0 / 255.0, 56.0 / 255.0, 74.0 / 255.0, 1.0],
                ..Style::default()
            },
            &[instance],
            [None, Some(&pages), None, None],
        )
        .expect("badge tile")
        .clone();
    gpu.queue.submit([enc.finish()]);
    read_rgba(gpu, &target)
}

fn compare(a: &[u8], b: &[u8]) -> (usize, u8) {
    let max = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| x.abs_diff(y))
        .max()
        .unwrap_or(0);
    let different = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count();
    (different, max)
}

/// The real Library window with nine generated photos and every mark combination.
fn picture_sheet(gpu: &Gpu, scale: f32, glass: bool, glyphs: &GlyphPage, out: &Path) {
    use falcon_gpu::roll_pages::PhotoKey;
    use i_slint_backend_testing::ElementHandle as E;
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(true);
    let state = State {
        name: "marks",
        film: false,
        ..BASE
    };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage")
        .next()
        .expect("Library picture");
    let rect = (image.absolute_position(), image.size());
    let size = [
        (rect.1.width * scale).round() as u32,
        (rect.1.height * scale).round() as u32,
    ];
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 9).expect("picture pages");
    let keys: Vec<_> = (0..9)
        .map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n)))
        .collect();
    store.slots.set_view(&keys);
    let mut instances = Vec::new();
    for (n, marks) in [8, 16, 1, 2, 3, 4, 5, 8 | 5, 16 | 4]
        .into_iter()
        .enumerate()
    {
        let reservation = store
            .slots
            .reserve(keys[n].0, keys[n].1)
            .expect("picture slot");
        let photo = super::picture(128, 85, n as u32 + 50)
            .to_rgba8()
            .expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: store.texture(),
                mip_level: 0,
                origin: store.spec.origin(reservation.index),
                aspect: wgpu::TextureAspect::All,
            },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(128 * 4),
                rows_per_image: Some(85),
            },
            wgpu::Extent3d {
                width: 128,
                height: 85,
                depth_or_array_layers: 1,
            },
        );
        let x = 24.0 + (n % 3) as f32 * 280.0;
        let y = 30.0 + (n / 3) as f32 * 190.0;
        instances.push(Instance {
            cell: [x * scale, y * scale, 260.0 * scale, 174.0 * scale],
            photo: [0.0, 0.0, 260.0 * scale, 174.0 * scale],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            marks,
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let pages = pass.bind_pages_with_glyphs(store.view(), glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let target = pass
        .encode(
            &gpu.queue,
            &mut enc,
            size,
            Style {
                scale,
                cell_fill: if glass {
                    [0.0, 0.0, 0.0, 0.32]
                } else {
                    [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0]
                },
                ..Style::default()
            },
            &instances,
            [None, Some(&pages), None, None],
        )
        .expect("picture roll")
        .clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("Library texture"));
    let pixels = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let name = format!(
        "roll-{}-{}",
        if glass { "glass" } else { "legacy" },
        (scale * 100.0) as u32
    );
    std::fs::write(out.join(format!("{name}.rgba")), &pixels).expect("picture pixels");
    std::fs::write(
        out.join(format!("{name}.size")),
        format!("{} {}", phys.0, phys.1),
    )
    .expect("picture size");
    // The last tile has a reject and a rating; the crop has the cell's top and right edge for context.
    let x = ((24.0 + 2.0 * 280.0 + 260.0 - 52.0 + rect.0.x) * scale).round() as u32;
    let y = ((30.0 + 2.0 * 190.0 + rect.0.y) * scale).round() as u32;
    let crop_size = [(52.0 * scale).round() as u32, (28.0 * scale).round() as u32];
    std::fs::write(
        out.join(format!("{name}-corner.rgba")),
        crop(&pixels, phys.0, [x, y], crop_size),
    )
    .expect("corner pixels");
    std::fs::write(
        out.join(format!("{name}-corner.size")),
        format!("{} {}", crop_size[0], crop_size[1]),
    )
    .expect("corner size");
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
pub fn run(gpu: &Gpu, out: &Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("badge output");
    let mut failures = Vec::new();
    let ground = slint::Color::from_rgb_u8(38, 56, 74);
    for glass in [false, true] {
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let side = (18.0 * scale).ceil() as u32;
            // This independent oracle imports the app's CullBadge and grid rating chip.
            // It also registers the app's bundled font faces before the production atlas is made.
            let references: [Vec<u8>; 7] = std::array::from_fn(|mark| {
                let size = [(40.0 * scale).round() as u32; 2];
                let at = [(8.0 * scale).round() as u32; 2];
                let badge = crop(
                    &oracle(gpu, scale, mark as i32, size, at, ground),
                    size[0],
                    at,
                    [side; 2],
                );
                std::fs::write(
                    out.join(format!("oracle-{glass}-{scale}-{mark}.rgba")),
                    &badge,
                )
                .expect("oracle bytes");
                badge
            });
            let source = rig(
                gpu,
                scale,
                ((1200.0 * scale) as u32, (800.0 * scale) as u32),
            );
            source.ui.set_glass_on(glass);
            let palette = production::Palette::theme(&source.ui);
            let glyphs = production::make(&source.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, palette)
                .expect("production badge page");
            if (glass && (scale == 1.0 || scale == 1.5)) || (!glass && scale == 1.0) {
                picture_sheet(gpu, scale, glass, &glyphs, out);
            }
            for (preset, cw, ch) in [
                ("small", 94.0, 62.0),
                ("medium", 154.0, 102.0),
                ("large", 260.0, 174.0),
            ] {
                let size = [
                    ((cw + 16.0) * scale).ceil() as u32,
                    ((ch + 16.0) * scale).ceil() as u32,
                ];
                // The real caller snaps each cell edge before building its instance.
                let left = (8.25 * scale).round();
                let top = (8.25 * scale).round();
                let cell = [
                    left,
                    top,
                    ((8.25 + cw) * scale).round() - left,
                    ((8.25 + ch) * scale).round() - top,
                ];
                let x = (cell[0] + cell[2]) as u32 - (22.0 * scale).round() as u32;
                let y = cell[1] as u32 + (4.0 * scale).round() as u32;
                let plain = tile(gpu, scale, size, cell, 0, &glyphs, false);
                for (mark, bits) in [(0, 8), (1, 16), (2, 1), (3, 2), (4, 3), (5, 4), (6, 5)] {
                    let rendered = tile(gpu, scale, size, cell, bits, &glyphs, false);
                    let got = crop(&rendered, size[0], [x, y], [side; 2]);
                    let want = &references[mark as usize];
                    let (count, max) = compare(&got, want);
                    println!("badge {glass} {scale} {preset} {mark}: {count} differing pixels, max {max}");
                    if max > 2 {
                        failures.push(format!(
                            "badge {glass} {scale} {preset} {mark}: max channel error {max} > 2"
                        ));
                    }
                    // Marking a reject changes only its badge rectangle, including on a cell with no picture.
                    if mark == 1 {
                        for (n, (a, b)) in plain
                            .chunks_exact(4)
                            .zip(rendered.chunks_exact(4))
                            .enumerate()
                        {
                            let (px, py) = (n as u32 % size[0], n as u32 / size[0]);
                            if (px < x || px >= x + side || py < y || py >= y + side) && a != b {
                                failures.push(format!("reject {glass} {scale} {preset}: pixel outside badge at {px},{py}"));
                                break;
                            }
                        }
                    }
                    std::fs::write(
                        out.join(format!("tile-{glass}-{scale}-{preset}-{mark}.rgba")),
                        rendered,
                    )
                    .expect("tile bytes");
                }
                let photo_plain = tile(gpu, scale, size, cell, 0, &glyphs, true);
                let photo_reject = tile(gpu, scale, size, cell, 16, &glyphs, true);
                for (n, (a, b)) in photo_plain
                    .chunks_exact(4)
                    .zip(photo_reject.chunks_exact(4))
                    .enumerate()
                {
                    let (px, py) = (n as u32 % size[0], n as u32 / size[0]);
                    if (px < x || px >= x + side || py < y || py >= y + side) && a != b {
                        failures.push(format!("reject-picture {glass} {scale} {preset}: pixel outside badge at {px},{py}"));
                        break;
                    }
                }
                for bits in [8 | 5, 16 | 4] {
                    let rendered = tile(gpu, scale, size, cell, bits, &glyphs, false);
                    let left = (cell[0] + cell[2]) as u32 - (44.0 * scale).round() as u32;
                    let (_, max) = compare(
                        &crop(&rendered, size[0], [left, y], [side; 2]),
                        &references[(bits & 7) as usize + 1],
                    );
                    if max > 2 {
                        failures.push(format!(
                            "pair {glass} {scale} {preset} {bits}: rating's left slot max {max}"
                        ));
                    }
                    let (_, max) = compare(
                        &crop(&rendered, size[0], [x, y], [side; 2]),
                        &references[if bits & 16 != 0 { 1 } else { 0 }],
                    );
                    if max > 2 {
                        failures.push(format!(
                            "pair {glass} {scale} {preset} {bits}: corner slot max {max}"
                        ));
                    }
                }
            }
            source.ui.hide().ok();
        }
    }
    failures
}

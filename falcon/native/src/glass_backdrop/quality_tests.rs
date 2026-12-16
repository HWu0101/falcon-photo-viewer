//! The real backdrop hook at Full and Efficient, with one frame of each material.

use super::*;
use crate::glass_step::GlassStep;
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

const SCALE: f32 = 1.5;
const W: u32 = 2160;
const H: u32 = 1350;

/// One surface of each kind the brief names, its rectangle (window logical px), and the glass passes it records per
/// frame at Full and Efficient today (`quality_tests`' first row: the measures, the frost's passes, the glass; the
/// Library's piece eases its darkness, one pass more). The same on every platform (7 December 2026).
const KINDS: [(&str, Surface, [f32; 4], u64, u64); 6] = [
    ("a pill (A/B Compare's bar, the pills' glass)", Surface::CompareBar, [600.0, 820.0, 240.0, 34.0], 8, 7),
    ("a panel (the info panel's glass)", Surface::Info, [1080.0, 600.0, 323.0, 243.0], 8, 7),
    ("a tooltip", Surface::Tip, [300.0, 300.0, 180.0, 28.0], 8, 7),
    ("a menu (the menus' frosted glass, the default)", Surface::PhotoMenu, [700.0, 100.0, 224.0, 300.0], 6, 6),
    ("a big panel (Settings, with its blocks)", Surface::Settings, [1068.0, 56.0, 360.0, 832.0], 6, 6),
    ("a Library piece (the bottom bar, eased)", Surface::LibraryBar, [420.0, 840.0, 600.0, 44.0], 9, 8),
];

/// What one surface's marker recorded in a frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Count {
    /// The glass's own passes (the measures, its frost, the glass, an ease).
    glass: u64,
    /// The big panels' passes besides (their frost made first, its comparison, the clean tile, the blocks).
    panel: u64,
    /// Copies of the frame.
    copies: u64,
    /// The part of the frame the hook said it reads (the renderer flushes for a read of any size; none for no size).
    read_px: u64,
}

fn settings_blocks(r: [f32; 4]) -> BigBlocks {
    BigBlocks {
        surf: Surface::Settings,
        rects: (0..5).map(|i| [r[0] + 24.0, r[1] + 80.0 + i as f32 * 140.0, r[2] - 48.0, 120.0]).collect(),
        view: [r[0] + 16.0, r[1] + 60.0, r[2] - 32.0, r[3] - 140.0],
        radius: 8.0,
    }
}

/// One frame of `surf` at the drawing step: the plan, the blocks, the marker's reads and encode, and what it recorded.
fn one_frame(device: &wgpu::Device, queue: &wgpu::Queue, b: &mut Backdrop, target: &wgpu::Texture, surf: Surface, rect: [f32; 4], step: GlassStep) -> Count {
    let v = TrialValues { step, ..Default::default() };
    let m = materials_for(&v, SCALE, [16.0 / 255.0; 3]).with_menus(MenuGlass::MenuFrost);
    let s = DSurface { surf, rect, radius: 12.0, hover: 0.0, backing: None, hole: None, light: None };
    let tiles = plan(&[s], SCALE, &m, b.canvas_size()).expect("planned");
    b.set_blocks(&if surf == Surface::Settings { vec![settings_blocks(rect)] } else { Vec::new() }, SCALE);
    b.begin_frame(tiles.clone(), None, None);
    let t = &tiles[0];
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
    let (g0, p0) = b.recorded();
    let mut hook = Hook { st: b.st.clone() };
    let read = hook.reads(&req).expect("the surface is drawn");
    let cb = hook.encode(&req).expect("its commands");
    queue.submit([cb]);
    let (g1, p1) = b.recorded();
    let rep = b.end_frame(Instant::now());
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    Count {
        glass: g1.passes - g0.passes,
        panel: p1.passes - p0.passes,
        copies: (g1.copies - g0.copies) + (p1.copies - p0.copies),
        read_px: (read[2] * read[3]).round() as u64,
    }
}

/// For one surface of each kind, count what one frame through the real hook records at each step:
/// - at Full and Efficient each copies the frame (one copy; a big panel or a menu on the frosted glass copies it for its
///   frost made first), the renderer is asked to flush for that read, and the glass records today's passes
///   (`quality_tests`' first row: 8 and 7 for the pills, the panels and the tooltips, 6 for the menus' frosted glass and
///   the big panels, one more for the Library's eased darkness); a big panel and a menu also run their frost made first
///   and its comparison;
#[test]
fn full_and_efficient_record_the_expected_passes() {
    let Some((device, queue)) = device() else {
        eprintln!("skip: no adapter");
        return;
    };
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
    let kit = GlassKit::new(&device);
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (dc, da) = sizes_for((W as f32 / SCALE, H as f32 / SCALE), SCALE, rows);
    let mut b = Backdrop::new_with(kit, dc, da, &m, true).expect("the backdrop");
    for (what, surf, rect, full, efficient) in KINDS {
        let big = surf.material_with(MenuGlass::MenuFrost).frost_first().is_some();
        let full_c = one_frame(&device, &queue, &mut b, &target, surf, rect, GlassStep::Full);
        let eff_c = one_frame(&device, &queue, &mut b, &target, surf, rect, GlassStep::Efficient);
        eprintln!("{what}: Full {full_c:?}; Efficient {eff_c:?}");
        for (step, c, glass_passes) in [("Full", full_c, full), ("Efficient", eff_c, efficient)] {
            assert_eq!(c.copies, 1, "{what}, {step}: one copy of the frame");
            assert!(c.read_px > 0, "{what}, {step}: the renderer flushes for the read");
            assert_eq!(c.glass, glass_passes, "{what}, {step}: today's glass passes");
            if big {
                assert!(c.panel >= 3, "{what}, {step}: its frost made first and its comparison ({} passes)", c.panel);
            }
        }
    }
}

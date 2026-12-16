//! A2c (15 November 2026): THE SHEET OF THE BUILT ICONS FOR THE OWNER, a test-only harness. The filmstrip and grid view
//! icons as built (the owner's drawings C and B at 150 %, in hosts an even number of real pixels: "for the icon fix the
//! #3 1px wider/taller versions are fine they are sharper") in their REAL hosts: the title bar's `SectionChip` (at rest
//! on the dark bar, lit, at rest on a light bar) and the two show handles (`EdgePillBottom`, `EdgePillLeft`), with the
//! handles' hide arrows; and, for the one item the step stopped on, the hide arrow in the grown handles three ways
//! (A as built: its box exactly centred; B: its ink exactly centred, which at 150 % is also the sharp phase; C: where it
//! sat before the handle grew), drawn in copies of the handles that differ only in the arrow's place. Drawn offscreen
//! by Falcon's patched FemtoVG renderer at 150 % (the owner's display). Runs only with
//! `FALCON_ICON_VARIANTS_OUT=<folder>` (it writes `variants_150.ppm` and `variants_cells.tsv` there;
//! `agent_scratch/library_build/a2c/compose_sheet.py` makes the PNG with each cell at 1:1 and magnified 8 times and its
//! numbers); otherwise it prints a skip. (A2b's three-variant sheet, `A2b-icon-variants-150.png`, is this file's history.)

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

slint::slint! {
    import { Theme } from "../ui/theme.slint";
    import { ChevronGlyph } from "../ui/glyphs.slint";
    import { SectionChip } from "../ui/hud.slint";
    import { EdgePillBottom, EdgePillLeft } from "../ui/edges.slint";
    export { Theme }
    // a show handle as it looks (edges.slint, its size by `Theme.even-px`) with its hide arrow at a given place
    component VHandle inherits Rectangle {
        in property <bool> bottom;
        in property <length> ax;
        in property <length> ay;
        width: root.bottom ? Theme.even-px(86px) : Theme.even-px(30px);
        height: root.bottom ? Theme.even-px(28px) : Theme.even-px(84px);
        border-radius: Theme.radius-ctrl;
        background: Theme.base;
        border-width: 1px; border-color: Theme.border-strong;
        ChevronGlyph { points-down: root.bottom; left: !root.bottom; tint: Theme.icon; x: root.ax; y: root.ay; }
    }
    export component VariantSheet inherits Window {
        background: #000000;
        width: 560px; height: 670px;
        // the built hosts
        Rectangle { x: 10px; y: 10px; width: 60px; height: 44px; background: Theme.base; }
        SectionChip { x: 22px; y: 20px; icon: 1; on: false; }
        Rectangle { x: 10px; y: 64px; width: 60px; height: 44px; background: Theme.base; }
        SectionChip { x: 22px; y: 74px; icon: 1; on: true; }
        Rectangle { x: 10px; y: 118px; width: 60px; height: 44px; background: #e6e6e6; }
        SectionChip { x: 22px; y: 128px; icon: 1; on: false; }
        Rectangle { x: 10px; y: 172px; width: 60px; height: 44px; background: Theme.base; }
        SectionChip { x: 22px; y: 182px; icon: 2; on: false; }
        Rectangle { x: 10px; y: 226px; width: 60px; height: 44px; background: Theme.base; }
        SectionChip { x: 22px; y: 236px; icon: 2; on: true; }
        Rectangle { x: 10px; y: 280px; width: 60px; height: 44px; background: #e6e6e6; }
        SectionChip { x: 22px; y: 290px; icon: 2; on: false; }
        Rectangle { x: 10px; y: 334px; width: 100px; height: 44px; background: #101010; }
        EdgePillBottom { x: 16px; y: 342px; }
        Rectangle { x: 10px; y: 388px; width: 44px; height: 100px; background: #101010; }
        EdgePillLeft { x: 16px; y: 396px; }
        // the hide arrows: A = the built handles; B and C = copies with the arrow placed otherwise (at 150 %: B a third
        // of a pixel up / right of A, its ink centred; C a third of a pixel left / up of A, where it sat in the 129 / 45
        // real pixel handles)
        // (A3d: the built handles carry no hide arrow any more, the hide handles being gone; A's two cells went with
        // it. B and C stay as the record of the question A2c stopped on.)
        Rectangle { x: 150px; y: 500px; width: 100px; height: 44px; background: #101010; }
        VHandle { x: 156px; y: 508px; bottom: true; ax: (86.6667px - 14px) / 2; ay: 6.6667px; }
        Rectangle { x: 150px; y: 554px; width: 44px; height: 100px; background: #101010; }
        VHandle { x: 156px; y: 562px; bottom: false; ax: 8.6667px; ay: (84px - 14px) / 2; }
        Rectangle { x: 290px; y: 500px; width: 100px; height: 44px; background: #101010; }
        VHandle { x: 296px; y: 508px; bottom: true; ax: 36px; ay: 7px; }
        Rectangle { x: 290px; y: 554px; width: 44px; height: 100px; background: #101010; }
        VHandle { x: 296px; y: 562px; bottom: false; ax: 8px; ay: 35px; }
    }
}

const LOGICAL: (u32, u32) = (560, 670);
/// (column, row, the cell x, y, width, height, the icon's box x, y and size, its host's centre x and y, its ink: 0 the
/// icon grey, 1 the accent), app
/// px. The boxes are where the hosts put them at 150 % (the chip 34.67 x 26.67 px, the handles 86.67 x 28 and 30.67 x
/// 84 px).
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const CELLS: &[(&str, &str, u32, u32, u32, u32, f32, f32, f32, f32, f32, u8)] = &[
    ("As built", "filmstrip icon, chip at rest, dark bar", 10, 10, 60, 44, 22.0 + 9.3333, 20.0 + 5.3333, 16.0, 22.0 + 17.3333, 20.0 + 13.3333, 0),
    ("As built", "filmstrip icon, chip lit", 10, 64, 60, 44, 22.0 + 9.3333, 74.0 + 5.3333, 16.0, 22.0 + 17.3333, 74.0 + 13.3333, 1),
    ("As built", "filmstrip icon, chip at rest, light bar", 10, 118, 60, 44, 22.0 + 9.3333, 128.0 + 5.3333, 16.0, 22.0 + 17.3333, 128.0 + 13.3333, 0),
    ("As built", "grid icon, chip at rest, dark bar", 10, 172, 60, 44, 22.0 + 9.3333, 182.0 + 5.3333, 16.0, 22.0 + 17.3333, 182.0 + 13.3333, 0),
    ("As built", "grid icon, chip lit", 10, 226, 60, 44, 22.0 + 9.3333, 236.0 + 5.3333, 16.0, 22.0 + 17.3333, 236.0 + 13.3333, 1),
    ("As built", "grid icon, chip at rest, light bar", 10, 280, 60, 44, 22.0 + 9.3333, 290.0 + 5.3333, 16.0, 22.0 + 17.3333, 290.0 + 13.3333, 0),
    ("As built", "filmstrip icon, bottom handle", 10, 334, 100, 44, 16.0 + 35.3333, 342.0 + 6.0, 16.0, 16.0 + 43.3333, 342.0 + 14.0, 0),
    ("As built", "grid icon, left handle", 10, 388, 44, 100, 16.0 + 7.3333, 396.0 + 34.0, 16.0, 16.0 + 15.3333, 396.0 + 42.0, 0),
    // A3d: ("A. As built ...", "hide arrow, bottom handle", 10, 500, 100, 44, 16.0 + 36.3333, 508.0 + 7.0, 14.0, 16.0 + 43.3333, 508.0 + 14.0, 0),
    // A3d: ("A. As built ...", "hide arrow, left handle", 10, 554, 44, 100, 16.0 + 8.3333, 562.0 + 35.0, 14.0, 16.0 + 15.3333, 562.0 + 42.0, 0),
    ("B. The arrow's ink exactly centred", "hide arrow, bottom handle", 150, 500, 100, 44, 156.0 + 36.3333, 508.0 + 6.6667, 14.0, 156.0 + 43.3333, 508.0 + 14.0, 0),
    ("B. The arrow's ink exactly centred", "hide arrow, left handle", 150, 554, 44, 100, 156.0 + 8.6667, 562.0 + 35.0, 14.0, 156.0 + 15.3333, 562.0 + 42.0, 0),
    ("C. Where the arrow sat before the handle grew", "hide arrow, bottom handle", 290, 500, 100, 44, 296.0 + 36.0, 508.0 + 7.0, 14.0, 296.0 + 43.3333, 508.0 + 14.0, 0),
    ("C. Where the arrow sat before the handle grew", "hide arrow, left handle", 290, 554, 44, 100, 296.0 + 8.0, 562.0 + 35.0, 14.0, 296.0 + 15.3333, 562.0 + 42.0, 0),
];

struct Gpu {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()), // the app's own device limits (the review's fix 0)
        ..Default::default()
    }))
    .ok()?;
    Some(Gpu { instance, device, queue })
}

fn read_rgba(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h as usize {
        let at = r * row as usize;
        out.extend_from_slice(&mapped[at..at + (w * 4) as usize]);
    }
    out
}

struct Headless {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    size: Cell<slint::PhysicalSize>,
}

impl WindowAdapter for Headless {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
}

thread_local! {
    static NEXT: RefCell<Option<Rc<Headless>>> = const { RefCell::new(None) };
}

struct HeadlessPlatform;
impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(NEXT.with(|n| n.borrow_mut().take()).expect("a prepared window adapter"))
    }
}

fn main() {
    let Some(out) = std::env::var_os("FALCON_ICON_VARIANTS_OUT").map(std::path::PathBuf::from) else {
        println!("icon_variants: SKIP (set FALCON_ICON_VARIANTS_OUT to draw the sheet)");
        return;
    };
    let Some(gpu) = gpu() else {
        println!("icon_variants: SKIP (no GPU adapter)");
        return;
    };
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    let scale = 1.5f32;
    let (w, h) = ((LOGICAL.0 as f32 * scale).round() as u32, (LOGICAL.1 as f32 * scale).round() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(w, h)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = VariantSheet::new().expect("sheet");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(LOGICAL.0 as f32, LOGICAL.1 as f32) });
    ui.global::<Theme>().set_device_scale(scale);
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    slint::platform::update_timers_and_animations();
    adapter.renderer.render_to_texture(&target).expect("render");
    let rgba = read_rgba(&gpu, &target);
    let c = |c: slint::Color| format!("{},{},{}", c.red(), c.green(), c.blue());
    let inks = [c(ui.global::<Theme>().get_icon()), c(ui.global::<Theme>().get_accent())];
    ui.hide().ok();
    std::fs::create_dir_all(&out).expect("the output folder");
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend(rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
    std::fs::write(out.join("variants_150.ppm"), ppm).expect("the picture");
    let mut csv = String::from("variant\trow\tx\ty\twidth\theight\tbox_x\tbox_y\tbox\thost_cx\thost_cy\tink\n");
    for (v, r, x, y, cw, ch, bx, by, b, hx, hy, ink) in CELLS {
        csv += &format!("{v}\t{r}\t{x}\t{y}\t{cw}\t{ch}\t{bx}\t{by}\t{b}\t{hx}\t{hy}\t{}\n", inks[usize::from(*ink)]);
    }
    std::fs::write(out.join("variants_cells.tsv"), csv).expect("the cells");
    println!("icon_variants: {} cells drawn at 150 % into {}", CELLS.len(), out.display());
}

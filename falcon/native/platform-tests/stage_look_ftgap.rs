//! B3 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-folder-timeline-gap.md`): the Library's
//! bottom bar with its Folder | Timeline switch, pictures only (`FALCON_LOOK_FTGAP=<folder>`). The bar ALONE
//! (`LibraryBottomBar`, library_bar.slint, mounted in a small window of its own on a whole real pixel), drawn offscreen
//! by the patched renderer: Folder chosen (`rest`), and the pointer resting on Timeline's side (`hover`), which brings
//! the hover wash there (Timeline can be chosen since 19 November 2026; the bar in Timeline is `stage_look_timeline.rs`'s). The
//! new glass at 100 % and 150 %, legacy blur at 100 %; and at rest in the new glass at 125 % and 175 % (item 7 of
//! `BRIEF-B3-kind-fixes.md`, 19 November 2026: the size switch's icons there). The bar's surface is opaque (`SolidPanel`), so the bar is drawn
//! as in the window; only the ground round it is this window's own.
//! "Interface motion" has no say here: the clock moves a minute between draws, so each frame is an end state. Each frame
//! is written to the folder as raw RGBA (`<name>.rgba`, with `<name>.size`: the device width and height, then the
//! switch's box in device pixels: x, y, w, h) for the main session to look at; it checks nothing. Nothing of a photo.

use super::*;

mod fx {
    slint::slint! {
        import "../assets/fonts/Inter-Regular.ttf";
        import "../assets/fonts/Inter-Medium.ttf";
        import "../assets/fonts/Inter-SemiBold.ttf";
        import "../assets/fonts/Inter-Bold.ttf";
        import { Theme } from "../ui/theme.slint";
        import { LibraryBottomBar } from "../ui/library_bar.slint";
        export { Theme }
        export component Oracle inherits Window {
            background: #1c1c1c;
            default-font-family: "Inter";
            in property <bool> glass: false;
            out property <length> bar-x: bar.x;
            out property <length> bar-y: bar.y;
            out property <length> bar-w: bar.width;
            out property <length> bar-h: bar.height;
            bar := LibraryBottomBar { x: 16px; y: 16px; new-glass: root.glass; }
        }
    }
}

/// The switch's box in the bar: at the bar's 6 px padding, 34 px high; its width is the bar's less its padding, the
/// 8 px between the controls and the size switch's 120 px.
fn switch_box(ui: &fx::Oracle, scale: f32) -> [f32; 4] {
    let (x, y, w) = (ui.get_bar_x() + 6.0, ui.get_bar_y() + 6.0, ui.get_bar_w() - 6.0 - 8.0 - 120.0 - 6.0);
    [x * scale, y * scale, w * scale, 34.0 * scale]
}

fn frame(gpu: &Gpu, folder: &std::path::Path, look: &str, scale: f32, glass: bool, hover: bool) {
    let phys = ((340.0 * scale) as u32, (80.0 * scale) as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let ui = fx::Oracle::new().expect("the bar alone");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale) });
    ui.global::<fx::Theme>().set_device_scale(scale);
    ui.set_glass(glass);
    ui.show().expect("shown offscreen");
    let sw = switch_box(&ui, scale);
    if hover {
        // The middle of the right half of the switch: Timeline's side.
        let (x, y) = ((sw[0] + sw[2] * 0.75) / scale, (sw[1] + sw[3] / 2.0) / scale);
        adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    }
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        adapter.renderer.render_to_texture(&target).expect("render");
        px = read_rgba(gpu, &target);
    }
    ui.hide().ok();
    let name = format!("{}-{look}", if hover { "hover" } else { "rest" });
    std::fs::write(folder.join(format!("{name}.rgba")), &px).expect("a frame");
    std::fs::write(folder.join(format!("{name}.size")), format!("{} {} {} {} {} {}", phys.0, phys.1, sw[0], sw[1], sw[2], sw[3]))
        .expect("its size");
    println!("FTGAP {name}: bar {} x {} px, switch {sw:?} device px", ui.get_bar_w(), ui.get_bar_h());
}

pub fn run(gpu: &Gpu, folder: &std::path::Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, scale, glass) in [("new-glass-100", 1.0f32, true), ("new-glass-150", 1.5, true), ("legacy-blur-100", 1.0, false)] {
        for hover in [false, true] {
            frame(gpu, folder, look, scale, glass, hover);
        }
    }
    for (look, scale) in [("new-glass-125", 1.25f32), ("new-glass-175", 1.75)] {
        frame(gpu, folder, look, scale, true, false);
    }
}

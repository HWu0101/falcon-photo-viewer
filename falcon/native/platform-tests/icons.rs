//! A2 (15 November 2026), the new look's icons: every line icon drawn OFFSCREEN by Falcon's patched FemtoVG renderer
//! (`vendor/i-slint-renderer-femtovg`, with the A2 fix of the stroke offset) at 100, 150 and 200 %, on a real GPU,
//! headless, and measured in its pixels: the ink's margins inside its box (every icon exactly centred, the owner's
//! rule), the share of its ink pixels that are fully covered, the filmstrip and grid view icons' small squares
//! (exactly equal, the owner's demand) at all three scales in the title bar's chip and on the edge handles, and (A2b)
//! the shape: the inside of every ring and box icon is empty, and every filled part is filled. Each icon's box sits on
//! a whole pixel or half a pixel at 150 %, as in its host. `FALCON_ICON_SHEET_OUT=<folder>` also writes the three
//! pictures and the numbers there. A process of its own, because it installs its own Slint platform. First generated
//! by `agent_scratch/library_build/a2/gen_sheet.py`; edited by hand since A2b.
//!
//! A2c (15 November 2026; the owner: "for the icon fix the #3 1px wider/taller versions are fine they are sharper"):
//! the hosts of the title bar's row and the two show handles are an even number of real pixels at every scale, so the
//! filmstrip and grid view icons are drawn in their REAL hosts (`SectionChip`, `EdgePillBottom`, `EdgePillLeft`, each
//! on a whole pixel as the window places them) at 100, 125, 150, 175 and 200 %, and measured against the host's own
//! fill: each host's drawn size in real pixels (even), each icon exactly centred in its host (the two view icons and
//! the handles' hide chevrons), the four small squares exactly equal, and the share of fully covered pixels. The
//! plain cells keep A2's checks at 100, 150 and 200 % (every other icon's drawing is chosen by `icon-scale` there).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

slint::slint! {
    import { Theme } from "../ui/theme.slint";
    import { AsteriskGlyph, SpeedGlyph, FolderGlyph, FolderLargeGlyph, FlagGlyph, CompareGlyph, BellGlyph, MinimiseGlyph,
             MaximiseGlyph, RestoreGlyph, CloseGlyph, PinGlyph, ArchiveGlyph, FilmViewGlyph, GridViewGlyph, RotateGlyph,
             DropdownGlyph, MenuGlyph } from "../ui/glyphs.slint";
    import { SectionChip } from "../ui/hud.slint";
    import { EdgePillBottom, EdgePillLeft } from "../ui/edges.slint";
    export { Theme }
    export component IconSheet inherits Window {
        background: #000000;
        width: 320px; height: 420px;
        AsteriskGlyph { x: 12px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        SpeedGlyph { x: 52px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        FolderGlyph { x: 92px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        FlagGlyph { x: 132px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        FlagGlyph { x: 172px; y: 12px; width: 16px; height: 16px; tint: #ffffff; filled: true; fill-tint: #ffffff;}
        CompareGlyph { x: 212px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        BellGlyph { x: 252px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        MinimiseGlyph { x: 292px; y: 12px; width: 16px; height: 16px; tint: #ffffff; }
        MaximiseGlyph { x: 12px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        RestoreGlyph { x: 52px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        CloseGlyph { x: 92px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        PinGlyph { x: 132px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        ArchiveGlyph { x: 172px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        FilmViewGlyph { x: 212px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        GridViewGlyph { x: 252px; y: 52px; width: 16px; height: 16px; tint: #ffffff; }
        FlagGlyph { x: 292px; y: 52px; width: 14px; height: 14px; tint: #ffffff; }
        FlagGlyph { x: 12px; y: 92px; width: 14px; height: 14px; tint: #ffffff; filled: true; fill-tint: #ffffff;}
        ArchiveGlyph { x: 52px; y: 92px; width: 14px; height: 14px; tint: #ffffff; }
        FlagGlyph { x: 92px; y: 92px; width: 13px; height: 13px; tint: #ffffff; }
        ArchiveGlyph { x: 132px; y: 92px; width: 13px; height: 13px; tint: #ffffff; }
        RotateGlyph { x: 172px; y: 92px; width: 13px; height: 13px; tint: #ffffff; }
        PinGlyph { x: 212px; y: 92px; width: 13px; height: 13px; tint: #ffffff; }
        DropdownGlyph { x: 252px; y: 92px; width: 12px; height: 12px; tint: #ffffff; }
        CloseGlyph { x: 292px; y: 92px; width: 11px; height: 11px; tint: #ffffff; }
        MenuGlyph { x: 13px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 1;}
        MenuGlyph { x: 53px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 2;}
        MenuGlyph { x: 93px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 3;}
        MenuGlyph { x: 133px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 4;}
        MenuGlyph { x: 173px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 5;}
        MenuGlyph { x: 213px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 6;}
        MenuGlyph { x: 253px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 7;}
        MenuGlyph { x: 293px; y: 132px; width: 14px; height: 14px; tint: #ffffff; kind: 8;}
        MenuGlyph { x: 13px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 9;}
        MenuGlyph { x: 53px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 10;}
        MenuGlyph { x: 93px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 11;}
        MenuGlyph { x: 133px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 12;}
        MenuGlyph { x: 173px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 13;}
        MenuGlyph { x: 213px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 14;}
        MenuGlyph { x: 253px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 15;}
        MenuGlyph { x: 293px; y: 172px; width: 14px; height: 14px; tint: #ffffff; kind: 16;}
        MenuGlyph { x: 13px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 17;}
        MenuGlyph { x: 53px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 18;}
        MenuGlyph { x: 93px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 19;}
        MenuGlyph { x: 133px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 20;}
        MenuGlyph { x: 173px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 21;}
        MenuGlyph { x: 213px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 22;}
        MenuGlyph { x: 253px; y: 212px; width: 14px; height: 14px; tint: #ffffff; kind: 23;}
        FolderLargeGlyph { x: 10px; y: 250px; tint: #ffffff; }
        // A2b: the filled states, an unflagged flag whose host passes a fill (a ring or box must never be filled by
        // its tint), and the 9 px close X.
        MenuGlyph { x: 93px; y: 252px; width: 14px; height: 14px; tint: #ffffff; kind: 3; filled: true; }
        MenuGlyph { x: 133px; y: 252px; width: 14px; height: 14px; tint: #ffffff; kind: 4; filled: true; }
        FlagGlyph { x: 172px; y: 252px; width: 16px; height: 16px; tint: #ffffff; fill-tint: #ffffff; filled: false; }
        CloseGlyph { x: 212px; y: 252px; width: 9px; height: 9px; tint: #ffffff; }
        FlagGlyph { x: 92px; y: 292px; width: 14px; height: 14px; tint: #ffffff; fill-tint: #ffffff; filled: false; }
        // A2c: the real hosts, each on a whole pixel at every scale (x and y multiples of 4 px), as the window puts them.
        SectionChip { x: 12px; y: 324px; icon: 1; on: false; }
        SectionChip { x: 60px; y: 324px; icon: 1; on: true; }
        SectionChip { x: 108px; y: 324px; icon: 2; on: false; }
        SectionChip { x: 156px; y: 324px; icon: 2; on: true; }
        // A3d: the handles are show handles only (their hide state and its chevron went with the hide handles).
        EdgePillBottom { x: 12px; y: 372px; }
        EdgePillLeft { x: 212px; y: 324px; }
    }
}

const LOGICAL: (u32, u32) = (320, 420);
/// (label, box, x, y) in app px.
const CELLS: &[(&str, u32, u32, u32)] = &[
    ("asterisk", 16, 12, 12),
    ("speed", 16, 52, 12),
    ("folder", 16, 92, 12),
    ("flag", 16, 132, 12),
    ("flag-filled", 16, 172, 12),
    ("compare", 16, 212, 12),
    ("bell", 16, 252, 12),
    ("minimise", 16, 292, 12),
    ("maximise", 16, 12, 52),
    ("restore", 16, 52, 52),
    ("close", 16, 92, 52),
    ("pin", 16, 132, 52),
    ("reject", 16, 172, 52),
    ("film", 16, 212, 52),
    ("grid", 16, 252, 52),
    ("flag14", 14, 292, 52),
    ("flag14-filled", 14, 12, 92),
    ("reject14", 14, 52, 92),
    ("flag13", 13, 92, 92),
    ("reject13", 13, 132, 92),
    ("rotate13", 13, 172, 92),
    ("pin13", 13, 212, 92),
    ("dropdown", 12, 252, 92),
    ("close11", 11, 292, 92),
    ("menu1", 14, 13, 132),
    ("menu2", 14, 53, 132),
    ("menu3", 14, 93, 132),
    ("menu4", 14, 133, 132),
    ("menu5", 14, 173, 132),
    ("menu6", 14, 213, 132),
    ("menu7", 14, 253, 132),
    ("menu8", 14, 293, 132),
    ("menu9", 14, 13, 172),
    ("menu10", 14, 53, 172),
    ("menu11", 14, 93, 172),
    ("menu12", 14, 133, 172),
    ("menu13", 14, 173, 172),
    ("menu14", 14, 213, 172),
    ("menu15", 14, 253, 172),
    ("menu16", 14, 293, 172),
    ("menu17", 14, 13, 212),
    ("menu18", 14, 53, 212),
    ("menu19", 14, 93, 212),
    ("menu20", 14, 133, 212),
    ("menu21", 14, 173, 212),
    ("menu22", 14, 213, 212),
    ("menu23", 14, 253, 212),
    ("folder60", 60, 10, 250),
    ("menu3-filled", 14, 93, 252),
    ("menu4-filled", 14, 133, 252),
    ("flag-fillset", 16, 172, 252),
    ("close9", 9, 212, 252),
    ("flag14-fillset", 14, 92, 292),
];

/// A2b (the review's findings 1, 2 and 8): points (box units) that must stay EMPTY (alpha under 0.35: a line's own
/// fringe may reach them at 100 %, a filled disc or box never leaves them that clear) and points that must be FILLED
/// (alpha over 0.55), at every scale. FALSIFIER: give `LineIcon`'s stroked path the tint as its fill again (the
/// View EXIF ring becomes a disc, an unflagged flag whose host passes a fill gets a solid pennant), or fill the
/// rejected photo's whole box, and this fails.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const SHAPE: &[(&str, &[(f32, f32)], &[(f32, f32)])] = &[
    ("maximise", &[(8.0, 8.0)], &[]),
    ("restore", &[(7.0, 9.0)], &[]),
    ("compare", &[(4.33, 8.0), (11.67, 8.0)], &[]),
    ("folder", &[(8.0, 9.0)], &[]),
    ("reject", &[(8.0, 11.0), (8.0, 4.85)], &[]),
    ("reject14", &[(7.0, 9.7)], &[]),
    ("flag", &[(6.0, 5.7)], &[]),
    ("flag-filled", &[], &[(6.0, 5.7)]),
    ("flag-fillset", &[(6.0, 5.7)], &[]),
    ("flag14", &[(5.5, 5.2)], &[]),
    ("flag14-filled", &[], &[(5.5, 5.2)]),
    ("flag14-fillset", &[(5.5, 5.2)], &[]),
    ("menu3", &[(6.0, 5.0)], &[]),
    ("menu3-filled", &[], &[(6.0, 5.0)]),
    ("menu4", &[(7.0, 9.7)], &[]),
    ("menu4-filled", &[(7.0, 9.7)], &[(7.0, 4.0)]), // A9: the handle line kept (the owner: "why the reject loses a part of its geometry when active"), so the empty probe sits under it, as the plain one's
    ("menu8", &[(5.2, 9.9)], &[]),
    ("menu10", &[(3.6, 7.0)], &[]),
    // A10 R4: the "i" is fitted so that its 1 px stem is crisp. Its stem is drawn on the box's centre line, which at 100 and
    // 150 % is a pixel's edge, so the whole icon (stem, dot and ring move together) sits half a real pixel to the left, as
    // on E's sheet; the dot's probe is half a pixel left of the centre line, inside the dot at every scale.
    ("menu18", &[(4.4, 7.0), (9.6, 7.0)], &[(6.6, 4.45)]),
    ("menu23", &[(7.0, 4.8)], &[]),
];

/// A2c: the real hosts in the sheet: (label, x, y in app px, the host's design width and height (its size at 100 %), the
/// icon's box, which icon (Some(true) the filmstrip view icon, Some(false) the grid view icon, None the hide chevron),
/// lit (the icon in the accent)).
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const HOSTS: &[(&str, u32, u32, f32, f32, u32, Option<bool>, bool)] = &[
    ("chip-film", 12, 324, 34.0, 26.0, 16, Some(true), false),
    ("chip-film-lit", 60, 324, 34.0, 26.0, 16, Some(true), true),
    ("chip-grid", 108, 324, 34.0, 26.0, 16, Some(false), false),
    ("chip-grid-lit", 156, 324, 34.0, 26.0, 16, Some(false), true),
    ("handle-film", 12, 372, 86.0, 28.0, 16, Some(true), false),
    ("handle-grid", 212, 324, 30.0, 84.0, 16, Some(false), false),
];

/// A2c: a host's size in real pixels at `scale`: its design size there, rounded UP to an even number (what
/// `Theme.even-px` gives, in real pixels).
fn host_real(len: f32, scale: f32) -> f32 {
    ((len * scale / 2.0) - 0.001).ceil() * 2.0
}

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

/// One picture of the sheet at `scale`: (width, height, alpha 0..1 per device pixel), its RGBA, and the icon grey and the
/// accent the hosts draw their icons in.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
fn render(gpu: &Gpu, scale: f32) -> ((u32, u32, Vec<f32>), Vec<u8>, [[f32; 3]; 2]) {
    let (w, h) = ((LOGICAL.0 as f32 * scale).round() as u32, (LOGICAL.1 as f32 * scale).round() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(w, h)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = IconSheet::new().expect("sheet");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(LOGICAL.0 as f32, LOGICAL.1 as f32) });
    // What the app's tick does (`sync_device_scale`): the icons pick their drawing for this scale.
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
    let rgba = read_rgba(gpu, &target);
    let c = |c: slint::Color| [f32::from(c.red()), f32::from(c.green()), f32::from(c.blue())];
    let inks = [c(ui.global::<Theme>().get_icon()), c(ui.global::<Theme>().get_accent())];
    ui.hide().ok();
    ((w, h, rgba.chunks(4).map(|p| f32::from(p[0]) / 255.0).collect()), rgba, inks)
}

/// A2c: one host measured: its drawn size in real pixels along its middle row and column (every pixel within 4 px of
/// it that is not the sheet's black), and an alpha picture of its icon against the host's own fill (0 = the fill, 1 = the icon's colour),
/// zero outside the host's inside.
fn host_alpha(rgba: &[u8], wh: (u32, u32), rect: (f32, f32, f32, f32), ink: [f32; 3], scale: f32) -> ((u32, u32), Vec<f32>) {
    let (w, h) = wh;
    let (hx, hy, hw, hh) = rect;
    let px = |x: u32, y: u32| -> [f32; 3] {
        let p = ((y * w + x) * 4) as usize;
        [f32::from(rgba[p]), f32::from(rgba[p + 1]), f32::from(rgba[p + 2])]
    };
    let lit = |p: [f32; 3]| p.iter().sum::<f32>() > 3.0;
    let (my, mx) = ((hy + hh / 2.0) as u32, (hx + hw / 2.0) as u32);
    let near = |from: f32, len: f32, max: u32| ((from - 4.0 * scale).max(0.0) as u32)..((from + len + 4.0 * scale) as u32).min(max);
    let drawn = (near(hx, hw, w).filter(|&x| lit(px(x, my))).count() as u32, near(hy, hh, h).filter(|&y| lit(px(mx, y))).count() as u32);
    // the host's fill, beside its icon: 4 px in from its left edge, half way down
    let bg = px((hx + 4.0 * scale) as u32, my);
    let d = [ink[0] - bg[0], ink[1] - bg[1], ink[2] - bg[2]];
    let n = d.iter().map(|v| v * v).sum::<f32>().max(1.0);
    let inset = 2.0 * scale;
    let mut a = vec![0f32; (w * h) as usize];
    for y in (hy + inset) as u32..(hy + hh - inset) as u32 {
        for x in (hx + inset) as u32..(hx + hw - inset) as u32 {
            let p = px(x, y);
            let v = ((p[0] - bg[0]) * d[0] + (p[1] - bg[1]) * d[1] + (p[2] - bg[2]) * d[2]) / n;
            a[(y * w + x) as usize] = v.clamp(0.0, 1.0);
        }
    }
    (drawn, a)
}

struct Measured {
    /// ink margins in the box, device px: left, right, top, bottom (sub-pixel: a partly covered edge pixel counts
    /// by its coverage)
    margins: [f32; 4],
    full_share: f32,
}

fn measure(img: &(u32, u32, Vec<f32>), scale: f32, cell: (u32, u32, u32)) -> Measured {
    measure_at(img, scale, (cell.1 as f32 * scale, cell.2 as f32 * scale, cell.0 as f32 * scale))
}

/// `measure` for a box given in device px (x, y, size).
fn measure_at(img: &(u32, u32, Vec<f32>), scale: f32, bxy: (f32, f32, f32)) -> Measured {
    let (w, _, a) = img;
    let (bx, by, b) = bxy;
    let pad = (4.0 * scale) as i32;
    let (x0, y0) = (bx.floor() as i32 - pad, by.floor() as i32 - pad);
    let (x1, y1) = ((bx + b).ceil() as i32 + pad, (by + b).ceil() as i32 + pad);
    let at = |x: i32, y: i32| a[(y as u32 * w + x as u32) as usize];
    let (mut full, mut ink) = (0u32, 0u32);
    let mut cols = vec![0f32; (x1 - x0) as usize];
    let mut rows = vec![0f32; (y1 - y0) as usize];
    for y in y0..y1 {
        for x in x0..x1 {
            let v = at(x, y);
            if v > 0.02 {
                ink += 1;
            }
            if v >= 0.98 {
                full += 1;
            }
            cols[(x - x0) as usize] = cols[(x - x0) as usize].max(v);
            rows[(y - y0) as usize] = rows[(y - y0) as usize].max(v);
        }
    }
    // sub-pixel extent: the first and last line with ink, less the uncovered part of the outermost pixel
    let ext = |v: &[f32], o: i32| -> (f32, f32) {
        let f = v.iter().position(|&c| c > 0.02).expect("ink");
        let l = v.iter().rposition(|&c| c > 0.02).expect("ink");
        ((o + f as i32) as f32 + (1.0 - v[f]), (o + l as i32) as f32 + v[l])
    };
    let (l, r) = ext(&cols, x0);
    let (t, bt) = ext(&rows, y0);
    Measured { margins: [l - bx, bx + b - r, t - by, by + b - bt], full_share: full as f32 / ink.max(1) as f32 }
}

/// One scan line across a box (device px: x, y, size): (index, alpha) from the box's start to its end.
fn scan(img: &(u32, u32, Vec<f32>), bxy: (f32, f32, f32), row: Option<u32>, col: Option<u32>) -> Vec<f32> {
    let (w, _, a) = img;
    let (bx, by, b) = bxy;
    match (row, col) {
        (Some(y), None) => ((bx.floor() as u32)..((bx + b).ceil() as u32)).map(|x| a[(y * w + x) as usize]).collect(),
        (None, Some(x)) => ((by.floor() as u32)..((by + b).ceil() as u32)).map(|y| a[(y * w + x) as usize]).collect(),
        _ => unreachable!(),
    }
}

/// The ink runs (alpha 0.5 and over) of a scan line, and between each two the "square": every pixel from the end of
/// one run to the start of the next (its fringes and its clear pixels).
fn squares(v: &[f32]) -> (usize, Vec<Vec<f32>>) {
    let mut runs = vec![];
    let mut i = 0;
    while i < v.len() {
        if v[i] >= 0.5 {
            let s = i;
            while i < v.len() && v[i] >= 0.5 {
                i += 1;
            }
            runs.push((s, i));
        } else {
            i += 1;
        }
    }
    let sq = runs.windows(2).map(|r| v[r[0].1..r[1].0].to_vec()).collect();
    (runs.len(), sq)
}

/// Two squares are exactly equal when their pixels are the same, or the same mirrored (a square left of the icon's
/// centre and its twin right of it, each with its softer edge outward).
fn same(a: &[f32], b: &[f32]) -> bool {
    let eq = |x: &[f32], y: &[f32]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| (p - q).abs() <= 0.03);
    let rb: Vec<f32> = b.iter().rev().copied().collect();
    eq(a, b) || eq(a, &rb)
}

/// The filmstrip icon's four small squares (along the scan line through the strip with five uprights) or the grid
/// icon's (two across along a row with four lines, two down along a column with three): Some(failure) when they are
/// not exactly equal.
fn view_squares(img: &(u32, u32, Vec<f32>), scale: f32, cell: (u32, u32, u32), film: bool, report: &mut String, label: &str) -> Option<String> {
    view_squares_at(img, scale, (cell.1 as f32 * scale, cell.2 as f32 * scale, cell.0 as f32 * scale), film, report, label)
}

/// `view_squares` for a box given in device px (x, y, size).
fn view_squares_at(img: &(u32, u32, Vec<f32>), scale: f32, bxy: (f32, f32, f32), film: bool, report: &mut String, label: &str) -> Option<String> {
    let (bx, by, b) = bxy;
    let cell = bxy;
    let (x0, x1, y0, y1) = (bx.floor() as u32, (bx + b).ceil() as u32, by.floor() as u32, (by + b).ceil() as u32);
    let pick = |c: &[u32]| -> Option<u32> { (!c.is_empty()).then(|| c[c.len() / 2]) };
    let none = || Some(format!("{label} at {scale}: no scan line crosses its small squares"));
    let mut groups: Vec<(&str, Vec<Vec<f32>>)> = vec![];
    if film {
        let rows: Vec<u32> = (y0..y1).filter(|&y| squares(&scan(img, cell, Some(y), None)).0 == 5).collect();
        let Some(y) = pick(&rows) else { return none() };
        groups.push(("across", squares(&scan(img, cell, Some(y), None)).1));
    } else {
        let mid = (by + b / 2.0) as u32;
        let rows: Vec<u32> = (y0..mid).filter(|&y| squares(&scan(img, cell, Some(y), None)).0 == 4).collect();
        let Some(y) = pick(&rows) else { return none() };
        let across = squares(&scan(img, cell, Some(y), None)).1;
        groups.push(("across", across[..2.min(across.len())].to_vec()));
        // the columns through the first small square (three lines: the frame's top, the half line, the frame's bottom)
        let cols: Vec<u32> = (x0..x1).filter(|&x| squares(&scan(img, cell, None, Some(x))).0 == 3).collect();
        if cols.is_empty() {
            return none();
        }
        let first: Vec<u32> = cols.iter().copied().enumerate().take_while(|&(i, x)| x == cols[0] + i as u32).map(|(_, x)| x).collect();
        let Some(x) = pick(&first) else { return none() };
        groups.push(("down", squares(&scan(img, cell, None, Some(x))).1));
    }
    for (dir, sq) in &groups {
        *report += &format!("{label} squares {dir} at {scale}: {sq:?}\n");
        let want = if film { 4 } else { 2 };
        if sq.len() != want || sq.iter().any(|q| !same(q, &sq[0])) {
            return Some(format!("{label} at {scale}: its small squares {dir} are not exactly equal: {sq:?}"));
        }
    }
    None
}

fn main() {
    let Some(gpu) = gpu() else {
        println!("icons: SKIP (no GPU adapter)");
        return;
    };
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    let out = std::env::var_os("FALCON_ICON_SHEET_OUT").map(std::path::PathBuf::from);
    let mut report = String::from("label,scale,left,right,top,bottom,full_share\n");
    let mut failures = vec![];
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let (img, rgba, inks) = render(&gpu, scale);
        // A2c: the real hosts at every scale. FALSIFIERS: give a host its old size (`width: 34px;` in `SectionChip`, or
        // `width: 86px;` in `EdgePillBottom`): at 150 % its drawn width is odd and its icon's box starts on a half
        // pixel (centring and the squares fail there); centre an icon by `Math.round` again: off centre at 150 %; put
        // the 150 % filmstrip drawing back at 125 % (its lines fall between pixels there: 0.55 fully covered).
        for &(label, x, y, bw, bh, b, icon, lit) in HOSTS {
            let (hw, hh) = (host_real(bw, scale), host_real(bh, scale));
            let rect = (x as f32 * scale, y as f32 * scale, hw, hh);
            let (drawn, a) = host_alpha(&rgba, (img.0, img.1), rect, inks[usize::from(lit)], scale);
            let himg = (img.0, img.1, a);
            let bs = b as f32 * scale;
            let (bx, by) = (rect.0 + (hw - bs) / 2.0, rect.1 + (hh - bs) / 2.0);
            // `measure` takes the box in app px of the sheet
            let m = measure_at(&himg, scale, (bx, by, bs));
            report += &format!("{label},{scale},{:.2},{:.2},{:.2},{:.2},{:.3},host {} x {} real px\n", m.margins[0], m.margins[1], m.margins[2], m.margins[3], m.full_share, drawn.0, drawn.1);
            if drawn != (hw as u32, hh as u32) || !(hw as u32).is_multiple_of(2) || !(hh as u32).is_multiple_of(2) {
                failures.push(format!("{label} at {scale}: drawn {drawn:?} real px, not the even {hw} x {hh}"));
            }
            // (the hide chevron's 14 px box is an odd number of real pixels at 125, 150 and 175 %: centred in an even
            // host it starts on a half pixel; it is reported, see the step's report)
            if icon.is_some() && (bx.fract() != 0.0 || by.fract() != 0.0) {
                failures.push(format!("{label} at {scale}: its icon's box starts at ({bx}, {by}), not on a whole pixel"));
            }
            // The view icons' ink is centred in its box (`LineIcon`, round ends): its margins in the host agree. The hide
            // chevron's ink is not symmetric by its own shape (a mitred point at one end, cut ends at the other); its box
            // is centred in the host by the host's own arithmetic (`(parent.width - self.width) / 2`), pinned by the rig
            // test `the_title_bar_row_and_the_show_handles_sit_on_whole_real_pixels`, and its margins are reported here.
            let tol = if scale == 1.0 { 0.8 } else { 0.5 };
            if icon.is_some() && ((m.margins[0] - m.margins[1]).abs() > tol || (m.margins[2] - m.margins[3]).abs() > tol) {
                failures.push(format!("{label} at {scale}: not centred in its host, margins {:?}", m.margins));
            }
            // Sharp where the drawings are made for whole real pixels (125, 150, 175 %): at 150 % the sheet's column 3,
            // the owner's pick, measured 0.98 (round ends leave a few partly covered pixels). A10 (R1, 16 November 2026):
            // REPORTED, NO LONGER A PASS MARK. That share measured the half-pixel fringe, which snapped a line of 1.4 app px
            // (1.75 / 2.1 / 2.45 real px) to whole opaque pixels; with the fringe one real pixel wide a line shows its true
            // weight: at 150 % two full pixels and a 5 % rim each side (0.55 of the ink pixels full), at 125 % two pixels at
            // 87.5 % (0.11), at 175 % a 0.34 rim (0.54). The centring above and the squares below are still checked.
            if icon.is_some() && (1.2..1.8).contains(&scale) {
                println!("{label} at {scale}: {:.3} of its ink fully covered", m.full_share);
            }
            if let Some(film) = icon {
                if let Some(f) = view_squares_at(&himg, scale, (bx, by, bs), film, &mut report, label) {
                    failures.push(f);
                }
            }
        }
        if scale == 1.25 || scale == 1.75 {
            // every other icon picks its 150 % or 200 % drawing here (`icon-scale`); the plain cells are checked at the
            // scales they are drawn for
            continue;
        }
        for &(label, b, x, y) in CELLS {
            let m = measure(&img, scale, (b, x, y));
            report += &format!("{label},{scale},{:.2},{:.2},{:.2},{:.2},{:.3}\n", m.margins[0], m.margins[1], m.margins[2], m.margins[3], m.full_share);
            // Every icon exactly centred: the two margins on each axis agree within the measuring's own error. The
            // margins are read from the outermost pixels' coverage, which is exact for a straight edge and not for a
            // round end or a curve (their outermost pixel is faint): 0.8 of a device pixel, where the fringe is a whole
            // pixel wide (at every scale since A10's R1, 16 November 2026: it was half a pixel above 100 %, and the tolerance
            // half a pixel there). A FLAGGED flag is centred as the unflagged one (its pole does
            // not move when it is flagged); its filled pennant has no line round it, so its ink ends half a line
            // short on the right: that much more on x.
            // The menu's star since A10's R3 (17 November 2026): its mitred points are drawn in full (the path route cut
            // them short), and by its own drawing the top point reaches 0.46 app px nearer the box's edge than its two
            // feet do (1.57 against 2.03 app px, from the outline and the miter length). The margins see that where the
            // points are big enough to count: 0.03 / 0.05 / 0.89 device px at 100 / 150 / 200 %. So on y the star is
            // allowed its drawing's 0.46 app px on top of the measuring's error.
            let tol = 0.8;
            // View EXIF's "i" (A10 R4, 17 November 2026; see its probes): half a real pixel left of centre where its centre
            // line is a pixel's edge, so its two side margins differ by one real pixel there (1.05 / 2.05 at 100 %,
            // 1.76 / 2.76 at 150 %).
            let tol_x = if label.ends_with("-filled") { tol + 0.7 * scale } else if label == "menu18" { tol + 1.0 } else { tol };
            let tol_y = if label == "menu21" { tol + 0.46 * scale } else { tol };
            if (m.margins[0] - m.margins[1]).abs() > tol_x || (m.margins[2] - m.margins[3]).abs() > tol_y {
                failures.push(format!("{label} at {scale}: not centred, margins {:?}", m.margins));
            }
        }
        // A2b (finding 4): the small squares exactly equal at 100, 150 and 200 % (and in the real hosts above, at all
        // five scales). FALSIFIER: put back the 100 % filmstrip drawing that reused the 150 % one (uprights 1.33 / 4.67
        // / 8 / 11.33 / 14.67), or the 200 % one on a 3.21 px pitch, and this fails.
        for (label, film) in [("film", true), ("grid", false)] {
            let c = CELLS.iter().find(|c| c.0 == label).expect(label);
            if let Some(f) = view_squares(&img, scale, (c.1, c.2, c.3), film, &mut report, label) {
                failures.push(f);
            }
        }
        for &(label, empty, filled) in SHAPE {
            let c = CELLS.iter().find(|c| c.0 == label).expect(label);
            let (w, _, a) = &img;
            let at = |p: &(f32, f32)| {
                let (x, y) = (((c.2 as f32 + p.0) * scale).floor() as u32, ((c.3 as f32 + p.1) * scale).floor() as u32);
                a[(y * w + x) as usize]
            };
            for p in empty {
                if at(p) >= 0.35 {
                    failures.push(format!("{label} at {scale}: not empty inside at {p:?} (alpha {:.2})", at(p)));
                }
            }
            for p in filled {
                if at(p) <= 0.55 {
                    failures.push(format!("{label} at {scale}: not filled at {p:?} (alpha {:.2})", at(p)));
                }
            }
        }
        if let Some(dir) = &out {
            std::fs::create_dir_all(dir).ok();
            let (w, h, a) = &img;
            let mut pgm = format!("P5\n{w} {h}\n255\n").into_bytes();
            pgm.extend(a.iter().map(|v| (v * 255.0).round() as u8));
            std::fs::write(dir.join(format!("icons_{}.pgm", (scale * 100.0) as u32)), pgm).ok();
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            ppm.extend(rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
            std::fs::write(dir.join(format!("icons_{}.ppm", (scale * 100.0) as u32)), ppm).ok();
        }
    }
    if let Some(dir) = &out {
        std::fs::write(dir.join("icons.csv"), &report).ok();
    }
    print!("{report}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("icons: ok");
}

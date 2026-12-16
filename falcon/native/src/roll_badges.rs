//! The roll's badge page is one offscreen drawing of the app's nine Slint marks.

use falcon_gpu::roll_pages::{GlyphPage, RenderedGlyph};
use falcon_ui::{badge_art, MainWindow, Theme};
use slint::platform::{femtovg_renderer::FemtoVGWGPURenderer, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::{Rc, Weak};

/// Already-converted interface ink. The offscreen sheet has its own Theme instance;
/// both its pixels and its cache key must follow the window's live palette.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Palette {
    pub(super) accent: slint::Color,
    danger: slint::Color,
    text: slint::Color,
    star: slint::Color,
    photo_badge: slint::Color,
    icon: slint::Color,
}
impl Palette {
    pub(super) fn theme(app: &MainWindow) -> Self {
        let theme = app.global::<Theme>();
        Self {
            accent: theme.get_accent(),
            danger: theme.get_danger(),
            text: theme.get_text(),
            star: theme.get_star(),
            photo_badge: theme.get_photo_badge(),
            icon: theme.get_icon(),
        }
    }
    fn apply(self, ink: badge_art::Theme<'_>) {
        ink.set_accent(self.accent);
        ink.set_danger(self.danger);
        ink.set_text(self.text);
        ink.set_star(self.star);
        ink.set_photo_badge(self.photo_badge);
        ink.set_icon(self.icon);
    }
}

struct Surface {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    size: Cell<slint::PhysicalSize>,
}

impl WindowAdapter for Surface {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }
}

pub(super) fn make(
    app: &MainWindow,
    instance: &wgpu::Instance,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scale: f32,
    palette: Palette,
) -> Result<GlyphPage, slint::PlatformError> {
    let theme = app.global::<Theme>();
    let side = (18.0 * scale).ceil() as u32;
    let badge_stride = side + 2;
    // Keep the drawings inside the renderer's window-corner erase and on whole pixels.
    let inset = (theme.get_radius_window() * scale).ceil() as u32 + 2;
    // The file-date label uses its existing component's measured width, not a square slot.
    let size = slint::PhysicalSize::new(2 * inset + 7 * badge_stride + side, 2 * inset + (22. * scale).ceil() as u32);
    let renderer = FemtoVGWGPURenderer::new(instance.clone(), device.clone(), queue.clone())?;
    let surface = Rc::new_cyclic(|weak: &Weak<Surface>| {
        let adapter: Weak<dyn WindowAdapter> = weak.clone();
        Surface {
            window: slint::Window::new(adapter),
            renderer,
            size: Cell::new(size),
        }
    });
    let sheet = badge_art::Sheet::new_with_existing_window(&surface.window)?;
    surface
        .window
        .dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    surface.window.dispatch_event(WindowEvent::Resized {
        size: size.to_logical(scale),
    });
    sheet.set_inset(inset as f32 / scale);
    sheet.set_pitch(badge_stride as f32 / scale);
    let ink = sheet.global::<badge_art::Theme>();
    ink.set_device_scale(scale);
    palette.apply(ink);
    let file_width = sheet.get_file_date_width();
    let file_side = [(file_width * scale).ceil() as u32, (16. * scale).ceil() as u32];
    let file_x = inset + 7 * badge_stride;
    let cloud_x = file_x + file_side[0] + 2;
    let cloud_side = (22. * scale).ceil() as u32;
    sheet.set_cloud_x(cloud_x as f32 / scale);
    let size = slint::PhysicalSize::new(cloud_x + cloud_side + inset, size.height);
    surface.size.set(size);
    surface.window.dispatch_event(WindowEvent::Resized { size: size.to_logical(scale) });
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Library badge sheet"),
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    surface.renderer.render_to_texture(&texture)?;
    Ok(GlyphPage::from_rendered(
        device,
        &texture,
        std::array::from_fn(|i| match i {
            7 => RenderedGlyph { origin: [file_x, inset], size: file_side, logical_size: [file_width, 16.] },
            8 => RenderedGlyph { origin: [cloud_x, inset], size: [cloud_side; 2], logical_size: [22.; 2] },
            _ => RenderedGlyph { origin: [inset + badge_stride * i as u32, inset], size: [side; 2], logical_size: [18.; 2] },
        }),
    ))
}

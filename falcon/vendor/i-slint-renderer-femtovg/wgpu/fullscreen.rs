// Falcon patch (18 December 2026, see FALCON-CHANGES.md).
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Some Windows Vulkan drivers stop offering premultiplied alpha on a window once an
//! opaque swapchain has been presented there, even after destroying that surface.
//! Keep the original HWND translucent. Only the temporary child ever uses Opaque.

use super::{wgpu, FemtoVGRenderer, WGPUBackend};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use wgpu::CompositeAlphaMode::{self, Opaque, PostMultiplied, PreMultiplied};

/// Only a Vulkan window using per-pixel transparency needs a different fullscreen target.
#[doc(hidden)]
pub fn falcon_fullscreen_mode(
    backend: wgpu::Backend,
    normal: CompositeAlphaMode,
) -> Option<CompositeAlphaMode> {
    match (backend, normal) {
        (wgpu::Backend::Vulkan, PreMultiplied | PostMultiplied) => Some(Opaque),
        _ => None,
    }
}

/// The platform backend owns the native window operations.
#[doc(hidden)]
pub trait FalconFullscreenWindow: wgpu::DisplayAndWindowHandle {
    fn parent(&self) -> Box<dyn wgpu::DisplayAndWindowHandle>;
    fn resize(&self, width: u32, height: u32) -> bool;
    fn show(&self) -> bool;
    fn request_redraw(&self);
}

struct Child {
    window: Arc<dyn FalconFullscreenWindow>,
    normal_alpha: CompositeAlphaMode,
    log: fn(&str),
}

#[derive(Default)]
pub(super) struct Presentation {
    adapter: RefCell<Option<wgpu::Adapter>>,
    // Only while changing target. Keep the displayed surface alive until the next
    // present, or reuse it if the user reverses the switch before that present.
    pub(super) previous: Cell<Option<Box<wgpu::Surface<'static>>>>,
    child: RefCell<Option<Child>>,
}

impl Presentation {
    pub(super) fn reset(&self, adapter: Option<wgpu::Adapter>) {
        self.previous.take();
        self.child.borrow_mut().take();
        *self.adapter.borrow_mut() = adapter;
    }
}

impl FemtoVGRenderer<WGPUBackend> {
    /// Change only the target of the next draw. This same renderer and its picture
    /// caches continue to serve the Slint window.
    #[doc(hidden)]
    pub fn falcon_fullscreen(
        &self,
        enter: bool,
        log: fn(&str),
        create: impl FnOnce(u32, u32) -> Option<Arc<dyn FalconFullscreenWindow>>,
    ) {
        let backend = &self.graphics_backend;
        let state = &backend.fullscreen;
        let Some(config) = backend.surface_config.borrow().clone() else { return };
        let drawing_to_child = state.child.borrow().is_some() && config.alpha_mode == Opaque;
        if drawing_to_child == enter {
            return;
        }

        if let Some(previous) = state.previous.take() {
            // The displayed target is the one we now want. Its dimensions may have
            // changed during the attempted switch. Never present the cancelled frame.
            let Some(child) = state.child.borrow_mut().take() else { return };
            child.window.request_redraw();
            if enter {
                if child.window.resize(config.width, config.height) {
                    backend.swap_surface(*previous, Opaque);
                    *state.child.borrow_mut() = Some(child);
                }
            } else {
                backend.swap_surface(*previous, child.normal_alpha);
            }
            return;
        }

        if !enter {
            backend.restore_parent();
            return;
        }
        let adapter = state.adapter.borrow();
        let Some(adapter) = adapter.as_ref() else { return };
        let Some(mode) = falcon_fullscreen_mode(adapter.get_info().backend, config.alpha_mode) else {
            return;
        };
        let Some(window) = create(config.width, config.height) else {
            log("fullscreen surface: child unavailable, keeping the window");
            return;
        };
        let Some(surface) = backend.new_target(Box::new(window.clone()), mode) else {
            log("fullscreen surface: incompatible child, keeping the window");
            return;
        };
        let previous = backend.swap_surface(surface, mode);
        window.request_redraw();
        *state.child.borrow_mut() = Some(Child { window, normal_alpha: config.alpha_mode, log });
        state.previous.set(Some(Box::new(previous)));
    }
}

impl WGPUBackend {
    fn new_target(
        &self,
        target: Box<dyn wgpu::DisplayAndWindowHandle>,
        alpha: CompositeAlphaMode,
    ) -> Option<wgpu::Surface<'static>> {
        let instance = self.instance.borrow();
        let surface = instance.as_ref()?.create_surface(target).ok()?;
        let adapter = self.fullscreen.adapter.borrow();
        let caps = surface.get_capabilities(adapter.as_ref()?);
        let config = self.surface_config.borrow();
        let config = config.as_ref()?;
        let mut usage = config.usage;
        // Later glass draws can enable COPY_SRC without consulting the surface again.
        #[cfg(feature = "unstable-wgpu-29")]
        usage.set(wgpu::TextureUsages::COPY_SRC, self.copy_src_offered.get());
        (caps.alpha_modes.contains(&alpha)
            && caps.formats.contains(&config.format)
            && caps.usages.contains(usage)
            && (config.present_mode == wgpu::PresentMode::AutoVsync
                || caps.present_modes.contains(&config.present_mode)))
            .then_some(surface)
    }

    fn swap_surface(
        &self,
        target: wgpu::Surface<'static>,
        alpha: CompositeAlphaMode,
    ) -> wgpu::Surface<'static> {
        // As for resize, an acquired retry image belongs only to its original configuration.
        self.retry_frame.borrow_mut().take();
        let mut config = self.surface_config.borrow_mut();
        let config = config.as_mut().unwrap();
        config.alpha_mode = alpha;
        target.configure(self.device.borrow().as_ref().unwrap(), config);
        self.surface.replace(Some(target)).unwrap()
    }

    fn restore_parent(&self) {
        let child = self.fullscreen.child.borrow();
        let Some(child) = child.as_ref() else { return };
        let Some(parent) = self.new_target(child.window.parent(), child.normal_alpha) else {
            (child.log)("fullscreen surface: window unavailable, continuing on child");
            return;
        };
        let previous = self.swap_surface(parent, child.normal_alpha);
        self.fullscreen.previous.set(Some(Box::new(previous)));
        child.window.request_redraw();
    }

    pub(super) fn resize_child(&self, width: u32, height: u32) {
        let failed = self.surface_config.borrow().as_ref().is_some_and(|c| c.alpha_mode == Opaque)
            && self.fullscreen.child.borrow().as_ref()
                .is_some_and(|child| !child.window.resize(width, height));
        if failed {
            if let Some(parent) = self.fullscreen.previous.take() {
                self.cancel_entry(*parent);
            } else {
                self.restore_parent();
            }
        }
    }

    fn cancel_entry(&self, parent: wgpu::Surface<'static>) {
        let child = self.fullscreen.child.borrow_mut().take().unwrap();
        self.swap_surface(parent, child.normal_alpha);
        child.window.request_redraw();
        (child.log)("fullscreen surface: child unavailable, restored the window");
    }

    pub(super) fn finish_switch(&self, previous: wgpu::Surface<'static>) {
        if self.surface_config.borrow().as_ref().unwrap().alpha_mode == Opaque {
            let shown = self.fullscreen.child.borrow().as_ref().unwrap().window.show();
            if !shown {
                self.cancel_entry(previous);
                return;
            }
            // The parent's translucent swapchain can cover even a visible child.
            drop(previous);
            let child = self.fullscreen.child.borrow();
            let child = child.as_ref().unwrap();
            // Vulkan's clipped swapchains can discard pixels while the target is hidden.
            // Request one frame with the new target visible, even on a completely idle photo.
            child.window.request_redraw();
            (child.log)("fullscreen surface: Vulkan opaque child presented");
        } else {
            drop(previous);
            let child = self.fullscreen.child.borrow_mut().take().unwrap();
            let log = child.log;
            // The restored window's first frame was also drawn under another surface.
            // The parent's redraw is queued for after the child has gone.
            child.window.request_redraw();
            drop(child);
            log("fullscreen surface: window restored");
        }
    }
}

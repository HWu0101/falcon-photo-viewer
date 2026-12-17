// Falcon patch (18 December 2026, see FALCON-CHANGES.md).
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! The real window keeps its normal translucent Vulkan presentation mode. A disabled child
//! covers its client area for opaque presentation. Input, activation, position, minimisation
//! and virtual desktop membership all stay with the original window.

use crate::{renderer::femtovg::WGPUFemtoVGRenderer, WinitWindowAdapter};
use i_slint_core::graphics::wgpu_29::wgpu::DisplayAndWindowHandle;
use i_slint_core::window::WindowInner;
use i_slint_renderer_femtovg::wgpu::FalconFullscreenWindow;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use std::num::NonZeroIsize;
use std::sync::{Arc, OnceLock};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use winit::window::Window;

/// Request opaque fullscreen on this window's renderer only.
#[doc(hidden)]
pub fn falcon_fullscreen(window: &i_slint_core::api::Window, enter: bool, log: fn(&str)) {
    let adapter = WindowInner::from_pub(window).window_adapter();
    let Some(adapter) = adapter.internal(i_slint_core::InternalToken)
        .and_then(|a| (a as &dyn std::any::Any).downcast_ref::<WinitWindowAdapter>())
    else { return };
    let Some(renderer) = (adapter.renderer() as &dyn std::any::Any)
        .downcast_ref::<WGPUFemtoVGRenderer>()
    else { return };
    let Some(parent) = adapter.winit_window() else { return };
    renderer.renderer.falcon_fullscreen(enter, log, move |width, height| {
        Child::new(parent, width, height).map(|child| Arc::new(child) as Arc<dyn FalconFullscreenWindow>)
    });
}

struct Child {
    handle: Win32WindowHandle,
    parent: Arc<Window>,
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => LRESULT(0), // only drop destroys the child, after its surface is gone
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl Child {
    fn new(parent: Arc<Window>, width: u32, height: u32) -> Option<Self> {
        let RawWindowHandle::Win32(owner) = parent.window_handle().ok()?.as_raw() else {
            return None;
        };
        let instance = HINSTANCE(owner.hinstance?.get() as _);
        let class = w!("FalconFullscreenSurface");
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        if !*REGISTERED.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(wndproc),
                lpszClassName: class,
                ..Default::default()
            }) != 0
        }) {
            return None;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE, class, w!(""), WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS,
                0, 0, width as i32, height as i32, Some(HWND(owner.hwnd.get() as _)),
                None, Some(instance), None,
            ).ok()?
        };
        let mut handle = Win32WindowHandle::new(NonZeroIsize::new(hwnd.0 as isize)?);
        handle.hinstance = owner.hinstance;
        Some(Self { handle, parent })
    }

    fn hwnd(&self) -> HWND {
        HWND(self.handle.hwnd.get() as _)
    }
}

impl HasWindowHandle for Child {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: wgpu holds the child and it holds the parent. Match winit's UI-thread check.
        self.parent.window_handle()?;
        Ok(unsafe { WindowHandle::borrow_raw(self.handle.into()) })
    }
}

impl HasDisplayHandle for Child {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.parent.display_handle()
    }
}

impl FalconFullscreenWindow for Child {
    fn parent(&self) -> Box<dyn DisplayAndWindowHandle> {
        Box::new(self.parent.clone())
    }

    fn resize(&self, width: u32, height: u32) -> bool {
        unsafe {
            SetWindowPos(
                self.hwnd(), None, 0, 0, width as i32, height as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ).is_ok()
        }
    }

    fn show(&self) -> bool {
        unsafe {
            SetWindowPos(
                self.hwnd(), Some(HWND_TOP), 0, 0, 0, 0,
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            ).is_ok()
        }
    }

    fn request_redraw(&self) {
        self.parent.request_redraw();
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // The window renderer releases both its surface and the last Arc on the UI thread.
        unsafe { let _ = DestroyWindow(self.hwnd()); }
    }
}

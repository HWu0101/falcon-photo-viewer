//! Compile the real vendored wheel module's rows in Falcon's normal Windows test target.
//! Its carrier types come from the same winit dependency used by the application.
mod falcon_pump {
    pub use i_slint_backend_winit::winit::falcon_pump::*;
}
mod event {
    pub use i_slint_backend_winit::winit::event::TouchPhase;
}
mod window {
    pub use i_slint_backend_winit::winit::window::WindowId;
}
#[expect(dead_code, clippy::type_complexity, reason = "the vendored winit file, compiled here only to test it: its unused items and its style are winit's")]
#[path = "../../vendor/winit/src/falcon_scroll.rs"]
mod implementation;

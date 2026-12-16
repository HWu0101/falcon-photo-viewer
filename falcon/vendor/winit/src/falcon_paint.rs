//! Falcon patch: whether this Windows paint follows a native redraw request.
use crate::window::WindowId;
use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};
static ENABLED: AtomicBool = AtomicBool::new(false);
thread_local! { static PAINT: Cell<Option<(WindowId, bool)>> = const { Cell::new(None) }; }
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}
pub struct Delivery(Option<Option<(WindowId, bool)>>);
pub(crate) fn delivery(window: WindowId, requested: impl FnOnce() -> bool) -> Delivery {
    if !ENABLED.load(Ordering::Relaxed) {
        return Delivery(None);
    }
    Delivery(Some(PAINT.with(|p| p.replace(Some((window, requested()))))))
}
impl Drop for Delivery {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            PAINT.with(|p| p.set(previous));
        }
    }
}
pub fn requested(window: WindowId) -> Option<bool> {
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    PAINT.with(|p| p.get().filter(|(w, _)| *w == window).map(|(_, r)| r))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Falsifier: erase the actual requested flag, leak a nested paint, or inspect it while disabled.
    #[test]
    fn native_paint_delivery_keeps_pending_and_window_identity() {
        let a = WindowId::from(17);
        let b = WindowId::from(18);
        set_enabled(false);
        {
            let _paint = delivery(a, || panic!("disabled paint does not lock window state"));
        }
        assert_eq!(requested(a), None);
        set_enabled(true);
        {
            let _paint = delivery(a, || false);
            assert_eq!(requested(a), Some(false));
            assert_eq!(requested(b), None);
            {
                let _nested = delivery(b, || true);
                assert_eq!(requested(b), Some(true));
                assert_eq!(requested(a), None);
            }
            assert_eq!(requested(a), Some(false));
        }
        assert_eq!(requested(a), None);
        set_enabled(false);
    }
}

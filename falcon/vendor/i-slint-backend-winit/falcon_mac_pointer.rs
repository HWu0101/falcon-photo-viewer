// Falcon patch (FALCON-CHANGES.md, 8 December 2026, MACTOP): the Mac's two pointer rules, decided here and applied by
// the event loop's Mac lines (`event_loop.rs`), so no component of the app needs a rule of its own.
//
// 1. A Control-click is a right click. Holding Control while clicking is the Mac's secondary click and opens the
//    shortcut menu. winit reports it as a LEFT press with Control held (and this backend hands physical Control to
//    Slint as "meta"), so Falcon's menus, which open on a right press, never heard it: on a Library tile it opened the
//    photo. `FalconSecondaryClick` turns such a press into a right press, and its release into a right release
//    whether or not Control is still held then, so nothing is left half-pressed. A press with Command and not
//    Control (selection in the Library) is untouched; with Control held the press is a right press whatever else is
//    held; a real right button, and a left press without Control, are untouched. The rule is applied where the
//    event loop turns winit's press into Slint's, so it acts on Slint's pointer route only: the raw handlers (a
//    custom application handler, the window's event filter) still hear winit's left press and release, and AppKit's
//    own views are not touched.
//
// 2. A window drag that ends with no release. Falcon's title bar asks the system to move the window
//    (`drag_window`, AppKit's `performWindowDragWithEvent:`), after which AppKit may never send the mouse-up: the
//    bar's drag area kept the press and the pointer grab, so the next click went to it (and, soon after the first
//    press, counted as a double-click, which zooms the window), and the app's own raw event filter went on counting
//    the button as held. Falcon tells this backend when it began one (`falcon_window_drag_began`). The drag can only
//    begin while Slint hears a buffered move (the bar's drag area starts it on movement). So, for a window this
//    backend tracks (`window_by_id`; an event of any other window goes only to the custom application handler and
//    skips all of this), the event loop hands the buffered move over before the handlers of each window event (not
//    when the event is itself a cursor move or an axis motion) and then asks `falcon_window_drag_ended`; it asks it
//    also after the flush in `about_to_wait`. When it answers, the loop ends the drag in ONE reset
//    (`falcon_end_window_drag` in `event_loop.rs`), in this order: it drops its own pressed flag and Control-click
//    latch; Slint gets an Exit (`falcon_end_pointer`: it lets go of the press and the grab, and the bar's drag area of
//    its `dragging`; the hover ends, so the click count starts again); then the raw handlers are handed the drag's
//    missing left release (the app's raw event filter: its held count). The reset reaches Slint, this loop and those
//    raw handlers, never AppKit's own views. Only the drag's own release (a left release of that window) arriving as
//    the very event the loop is about to handle skips the reset; a release that comes in any other order comes after
//    the reset, so the raw handlers hear two releases, the reset's and the real one. Whether
//    `performWindowDragWithEvent:` returns before or after the drag ends is not known here: if before, the reset comes
//    while AppKit still moves the window, which touches nothing of AppKit's; a release that comes later is then an
//    ordinary release, with nothing held in Slint or this loop unless another button was pressed in the meantime.
use crate::winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};
use crate::winit::keyboard::ModifiersState;
use crate::winit::window::WindowId;
use i_slint_core as corelib;
use corelib::input::MouseEvent;
use corelib::items::PointerEventButton;
use corelib::window::WindowInner;
use std::cell::Cell;

/// The Mac's Control-click rule: which button a press reports, and which its release reports.
#[derive(Clone, Copy, Debug, Default)]
pub struct FalconSecondaryClick {
    /// The last left press was made with Control held and reported as a right press.
    left_is_right: bool,
}

impl FalconSecondaryClick {
    /// The button a press of `button` reports, with `modifiers` held at the press (winit's, physical keys: Control is
    /// Control, Command is Super).
    pub fn press(&mut self, button: PointerEventButton, modifiers: ModifiersState) -> PointerEventButton {
        if button != PointerEventButton::Left {
            return button;
        }
        self.left_is_right = modifiers.control_key();
        if self.left_is_right { PointerEventButton::Right } else { button }
    }

    /// The button a release of `button` reports: a right release for the left press that was reported as a right
    /// press, whatever is held now.
    pub fn release(&mut self, button: PointerEventButton) -> PointerEventButton {
        if button == PointerEventButton::Left && std::mem::take(&mut self.left_is_right) {
            PointerEventButton::Right
        } else {
            button
        }
    }
}

thread_local! {
    /// The window whose drag began and whose pointer state has not been ended since.
    static WINDOW_DRAG: Cell<Option<WindowId>> = const { Cell::new(None) };
}

/// Falcon asked the system to move `window` from a press of its own (its title bar); the release may never come.
pub fn falcon_window_drag_began(window: WindowId) {
    WINDOW_DRAG.with(|d| d.set(Some(window)));
}

/// Whether a window drag has to be ended now, and of which window: asked right after the buffered move was handed to
/// Slint, with `next` the window event about to be handed to the app (its window and the event) or `None` when no event
/// follows (the loop is about to wait). A drag that began and was not ended yet answers its window, once; the drag's
/// own release (a left release of that window) as `next` ends it instead, and nothing is answered.
pub fn falcon_window_drag_ended(next: Option<(WindowId, &WindowEvent)>) -> Option<WindowId> {
    let window = WINDOW_DRAG.with(|d| d.take())?;
    let its_release = next.is_some_and(|(id, event)| {
        id == window
            && matches!(
                event,
                WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. }
            )
    });
    (!its_release).then_some(window)
}

/// The reset of a window drag that `falcon_window_drag_ended` answered: the pointer's state in `runtime_window` (that
/// window's) is ended in Slint (Exit), and the drag's missing release is returned, for the event loop to hand to the
/// raw handlers. The event loop has already dropped its own pressed flag and Control-click latch when it calls this.
pub fn falcon_end_pointer(runtime_window: &WindowInner) -> WindowEvent {
    runtime_window.process_mouse_input(MouseEvent::Exit);
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Released,
        button: MouseButton::Left,
    }
}

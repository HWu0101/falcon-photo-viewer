//! AppKit can consume the releases of a system shortcut while Falcon keeps focus.
//! winit then reports the flags on the next input, but Slint updates its modifiers
//! (including those on pointer events) only from individual key events.

use i_slint_backend_winit::{
    WinitWindowAccessor,
    winit::{
        event::{ElementState, WindowEvent},
        keyboard::{Key as NativeKey, KeyLocation, ModifiersState, NamedKey},
    },
};
use slint::platform::{Key, WindowEvent as Input};

#[derive(Default)]
pub(crate) struct SelectionKeys {
    shift: [bool; 2],
    command: [bool; 2],
}

impl SelectionKeys {
    // Match the backend's logical key and location. Mac Command (Super) goes to
    // Slint as Control. Physical Control goes to Meta and is left alone here.
    fn note(&mut self, key: NamedKey, location: KeyLocation, state: ElementState) {
        let held = match key {
            NamedKey::Shift => &mut self.shift,
            NamedKey::Super => &mut self.command,
            _ => return,
        };
        match location {
            KeyLocation::Left => held[0] = state.is_pressed(),
            KeyLocation::Right => held[1] = state.is_pressed(),
            _ => {}
        }
    }

    pub(crate) fn observe(
        &mut self,
        window: &slint::Window,
        event: &WindowEvent,
        app: &slint::Weak<crate::ui::MainWindow>,
    ) {
        let flags = match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if let NativeKey::Named(key) = event.logical_key {
                    self.note(key, event.location, event.state);
                }
                return;
            }
            WindowEvent::ModifiersChanged(modifiers) => modifiers.state(),
            WindowEvent::Focused(false) => {
                // Match the backend's check for spurious macOS focus events (winit #4371).
                if window.with_winit_window(|w| w.has_focus()) == Some(true) {
                    return;
                }
                // A text field can receive the release instead of the navigation scope.
                if let Some(app) = app.upgrade() {
                    app.set_shift_held(false);
                    app.set_ctrl_held(false);
                }
                ModifiersState::empty()
            }
            _ => return,
        };

        // winit sends ordinary releases first. Only fill gaps for keys this window
        // actually saw pressed, and only when neither side remains down.
        let release = |held: &mut [bool; 2], keys: [Key; 2]| {
            for (down, key) in held.iter_mut().zip(keys) {
                if std::mem::take(down) {
                    window.dispatch_event(Input::KeyReleased { text: key.into() });
                }
            }
        };
        if !flags.shift_key() {
            release(&mut self.shift, [Key::Shift, Key::ShiftR]);
        }
        if !flags.super_key() {
            release(&mut self.command, [Key::Control, Key::ControlR]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_rig as rig, ui};
    use slint::ComponentHandle;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn mac_shortcut_without_key_ups_ends_preview_and_plain_click_navigates() {
        let app = rig::boot_folder(1200.0, 800.0);
        app.set_grid_open(true);
        app.set_grid_cols(3);
        app.set_grid_win_y(8.0);
        // A blank badge would make these invisible tail cells that accept no clicks.
        let tiles: Vec<_> = (0..7).map(|idx| ui::FilmItem {
            idx, badge: "JPG".into(), number: idx.to_string().into(), ..Default::default()
        }).collect();
        app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(tiles)));
        let jump = Rc::new(Cell::new(None));
        let target = jump.clone();
        app.on_grid_photo_clicked(move |idx| target.set(Some(idx)));
        app.on_sel_gesture(|_, _, _| panic!("a plain click must not select"));
        rig::hover(&app, 600.0, 300.0);
        rig::hover(&app, 196.0, 180.0); // second row, second column

        // Native hook first, followed by the Mac backend's translation of each press.
        let mut keys = SelectionKeys::default();
        keys.note(NamedKey::Super, KeyLocation::Left, ElementState::Pressed);
        app.window().dispatch_event(Input::KeyPressed { text: Key::Control.into() });
        keys.note(NamedKey::Shift, KeyLocation::Right, ElementState::Pressed);
        app.window().dispatch_event(Input::KeyPressed { text: Key::ShiftR.into() });
        assert!(app.get_sel_preview() && app.get_sel_ctrl_preview());

        // The system shortcut eats both key-ups without taking focus. Only the next
        // ordinary input's modifier snapshot reaches Falcon ahead of Escape.
        keys.observe(app.window(), &WindowEvent::ModifiersChanged(ModifiersState::empty().into()), &app.as_weak());
        rig::key(&app, Key::Escape);
        assert_eq!(app.get_count_selected(), 0);
        assert!(!app.get_sel_preview() && !app.get_sel_ctrl_preview(), "preview survived Escape");
        crate::frame_control::pointer_pressed(&app);
        rig::click(&app, 196.0, 180.0);
        assert_eq!(jump.get(), Some(4));
    }

    #[test]
    fn held_keys_survive_partial_changes_and_focus_loss_keeps_selection() {
        let app = rig::boot_folder(1200.0, 800.0);
        app.set_count_selected(2);
        app.on_clear_selection(|| panic!("releasing modifiers must not clear a selection"));
        let mut keys = SelectionKeys::default();
        let flags = |keys: &mut SelectionKeys, state: ModifiersState| {
            keys.observe(app.window(), &WindowEvent::ModifiersChanged(state.into()), &app.as_weak());
        };
        for (native, side, slint) in [
            (NamedKey::Shift, KeyLocation::Left, Key::Shift),
            (NamedKey::Shift, KeyLocation::Right, Key::ShiftR),
            (NamedKey::Super, KeyLocation::Left, Key::Control),
            (NamedKey::Super, KeyLocation::Right, Key::ControlR),
        ] {
            keys.note(native, side, ElementState::Pressed);
            app.window().dispatch_event(Input::KeyPressed { text: slint.into() });
        }
        keys.note(NamedKey::Super, KeyLocation::Left, ElementState::Released);
        app.window().dispatch_event(Input::KeyReleased { text: Key::Control.into() });
        flags(&mut keys, ModifiersState::SHIFT | ModifiersState::SUPER);
        assert!(app.get_sel_preview() && app.get_sel_ctrl_preview());
        flags(&mut keys, ModifiersState::SUPER);
        assert!(!app.get_sel_preview() && app.get_sel_ctrl_preview());
        keys.observe(app.window(), &WindowEvent::Focused(false), &app.as_weak());
        assert!(!app.get_sel_preview() && !app.get_sel_ctrl_preview());
        assert_eq!(app.get_count_selected(), 2);
    }
}

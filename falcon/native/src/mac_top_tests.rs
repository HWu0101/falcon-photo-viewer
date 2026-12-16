//! MACTOP and MACTOPFIX (8 December 2026): on a Mac, a Control-click is a right click; after a window drag whose
//! release never came nothing stays held (Slint, the app's raw event filter, the bar's drag area) and the next click is
//! an ordinary click; the window buttons are placed again at each moment macOS lays the title bar out, and from the
//! window's close on no moment runs anything. The decisions live in the vendored winit backend
//! (`falcon_mac_pointer.rs`: `FalconSecondaryClick`, `falcon_window_drag_began`, `falcon_window_drag_ended`,
//! `falcon_end_pointer`) and in `window_chrome.rs` (`MAC_WINDOW_BUTTON_MOMENTS`, `MacWindowMoments`); the lines that
//! call them on a Mac (the backend's event loop, `window_chrome.rs`'s drag, `mac_window.rs`'s observer) compile only
//! there. These rows drive the decisions, and the events they yield through the app's own interface and the app's own
//! raw-event rule (`glass_trial::judge_input_event`). A child module of `roll_menu_tests.rs` (its Library rig).
use super::*;
use i_slint_backend_winit::winit::keyboard::ModifiersState;
use i_slint_backend_winit::winit::dpi::PhysicalPosition;
use i_slint_backend_winit::winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};
use i_slint_backend_winit::winit::window::WindowId;
use i_slint_backend_winit::{
    falcon_end_pointer, falcon_window_drag_began, falcon_window_drag_ended, FalconSecondaryClick,
};
use i_slint_core::input::MouseEvent;
use i_slint_core::lengths::LogicalPoint;
use i_slint_core::window::WindowInner;
use PointerEventButton::{Left, Right};

/// One pointer event to the window, as the backend hands it over, then the flush.
fn send(app: &ui::MainWindow, event: MouseEvent) {
    WindowInner::from_pub(app.window()).process_mouse_input(event);
    flush();
}
fn pressed(at: (f32, f32), button: PointerEventButton) -> MouseEvent {
    MouseEvent::Pressed { position: LogicalPoint::new(at.0, at.1), button, click_count: 0, touch_finger_id: 0 }
}
fn released(at: (f32, f32), button: PointerEventButton) -> MouseEvent {
    MouseEvent::Released { position: LogicalPoint::new(at.0, at.1), button, click_count: 0, touch_finger_id: 0 }
}

/// FAULT 1, THE DECISION: a left press with Control held is a right press, whatever else is held (Command too), and
/// its release is a right release even when Control was let go first; a left press with Command alone, or with
/// nothing, is a left press, and so is its release; a real right press is a right press.
///
/// FALSIFIER (run): `falcon_mac_pointer.rs`, `press`: return `button` (every Control press stays a left press).
#[test]
fn a_left_press_with_control_is_a_right_press_and_its_release_a_right_release() {
    let (none, control, command) = (ModifiersState::empty(), ModifiersState::CONTROL, ModifiersState::SUPER);
    let mut d = FalconSecondaryClick::default();
    assert_eq!(d.press(Left, control), Right, "Control");
    assert_eq!(d.release(Left), Right, "its release, Control let go first (no modifiers are asked at the release)");
    assert_eq!((d.press(Left, none), d.release(Left)), (Left, Left), "neither, after it");
    assert_eq!((d.press(Left, command), d.release(Left)), (Left, Left), "Command alone: selection in the Library");
    assert_eq!((d.press(Left, control | command), d.release(Left)), (Right, Right), "Control and Command");
    let all = control | command | ModifiersState::SHIFT | ModifiersState::ALT;
    assert_eq!((d.press(Left, all), d.release(Left)), (Right, Right), "Control with every other key");
    assert_eq!((d.press(Right, none), d.release(Right)), (Right, Right), "a real right press");
    assert_eq!((d.press(Right, control), d.release(Right)), (Right, Right), "a real right press with Control");
    // A Control press whose release follows a plain press of the right button: each release keeps its own press's
    // button.
    assert_eq!(d.press(Left, control), Right);
    assert_eq!((d.press(Right, none), d.release(Right)), (Right, Right));
    assert_eq!(d.release(Left), Right);
    assert_eq!((d.press(Left, none), d.release(Left)), (Left, Left), "nothing left over");
}

/// FAULT 1, THROUGH THE APP: the events the decision yields for a Control-click on a Library tile (Slint hears physical
/// Control as "meta" on a Mac, the backend's key swap; Control let go before the release) open that tile's photo menu
/// and do not open the photo.
///
/// FALSIFIER (run): `falcon_mac_pointer.rs`, `press`: return `button` (the left press opens the photo).
#[test]
fn a_control_click_on_a_library_tile_opens_its_menu_and_not_the_photo() {
    let rig = menu_rig(&["a"], 4);
    let at = rig.middle(1);
    let mut d = FalconSecondaryClick::default();
    mouse(&rig.app, at.0, at.1, None);
    hold(&rig.app, slint::platform::Key::Meta, true);
    send(&rig.app, pressed(at, d.press(Left, ModifiersState::CONTROL)));
    hold(&rig.app, slint::platform::Key::Meta, false);
    send(&rig.app, released(at, d.release(Left)));
    assert!(rig.app.get_ctx_open() && crate::photo_menu::facts(&rig.app).roll.is_some(), "the tile's photo menu opened");
    assert_eq!(crate::photo_menu::facts(&rig.app).header.as_str(), "p000001", "on that tile");
    assert!(rig.asked.borrow().is_empty(), "the photo did not open");
}

/// The bar's drag area as the rows see it: the window booted, a count of the window drags its empty area asked for and
/// of the zooms its double-click asked for, and an empty spot of it.
struct Bar {
    app: ui::MainWindow,
    drags: Rc<Cell<u32>>,
    zooms: Rc<Cell<u32>>,
    /// The drag area (x, y, width, height).
    rect: crate::test_rig::R,
    spot: (f32, f32),
    /// The raw held-button count of the app's own raw event filter (`frame_control.rs`), fed through its own rule
    /// (`glass_trial::judge_input_event`) with every raw event the backend hands the app.
    held: Cell<u32>,
}

/// The window this row's drags move.
const WINDOW: WindowId = WindowId::dummy();

fn raw_press() -> WindowEvent {
    WindowEvent::MouseInput { device_id: DeviceId::dummy(), state: ElementState::Pressed, button: MouseButton::Left }
}
fn raw_release() -> WindowEvent {
    WindowEvent::MouseInput { device_id: DeviceId::dummy(), state: ElementState::Released, button: MouseButton::Left }
}
fn raw_move(at: (f32, f32)) -> WindowEvent {
    WindowEvent::CursorMoved { device_id: DeviceId::dummy(), position: PhysicalPosition::new(f64::from(at.0), f64::from(at.1)) }
}

impl Bar {
    /// The window, its bar wired as `window_chrome::wire` wires it on a Mac (a drag of the window asked for: the
    /// backend is told the drag began), and an empty spot of the bar: the first, from its middle outward in steps of
    /// 24 px, where a press moved 12 px begins a window drag (each probe released at once; then the pointer leaves the
    /// window, so the probes' clicks are not counted on).
    fn new() -> Bar {
        let app = crate::test_rig::boot(1280.0, 800.0);
        let (drags, zooms) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let d = drags.clone();
        app.on_titlebar_pressed(move || {
            d.set(d.get() + 1);
            falcon_window_drag_began(WINDOW);
        });
        let z = zooms.clone();
        app.on_maximize_requested(move || z.set(z.get() + 1));
        let bar = crate::test_rig::by_id(&app, "MainToolbar::drag");
        let y = bar.1 + bar.3 / 2.0;
        let probes =
            (0..(bar.2 / 48.0) as i32).flat_map(|i| [bar.0 + bar.2 / 2.0 + 24.0 * i as f32, bar.0 + bar.2 / 2.0 - 24.0 * i as f32]);
        let mut spot = None;
        for x in probes {
            crate::test_rig::hover(&app, x, y);
            send(&app, pressed((x, y), Left));
            crate::test_rig::hover(&app, x + 12.0, y);
            send(&app, released((x + 12.0, y), Left));
            if drags.get() == 1 {
                spot = Some((x, y));
                break;
            }
        }
        let spot = spot.expect("the bar has an empty spot");
        send(&app, MouseEvent::Exit);
        assert_eq!(falcon_window_drag_ended(None), Some(WINDOW), "the probe's drag is answered once");
        assert_eq!(falcon_window_drag_ended(None), None);
        drags.set(0);
        Bar { app, drags, zooms, rect: bar, spot, held: Cell::new(0) }
    }

    /// One raw event to the app's raw event filter: its held count after it, and whether the filter takes it as part
    /// of a drag (a move while a button is held).
    fn raw(&self, event: &WindowEvent) -> bool {
        let held = self.held.get();
        let (next, stamp) = crate::glass_trial::judge_input_event(event, held, false);
        self.held.set(next);
        stamp
    }

    /// A press on the spot, then the buffered move that the backend hands to Slint (here, 12 px on): the bar asks for a
    /// window drag. No release comes. The pointer moved the window with it: it stands on the spot of the window again.
    fn drag_with_no_release(&self) {
        let spot = self.spot;
        crate::test_rig::hover(&self.app, spot.0, spot.1);
        assert!(!self.raw(&raw_move(spot)), "a move with nothing held is not a drag");
        self.raw(&raw_press());
        send(&self.app, pressed(spot, Left));
        assert!(self.raw(&raw_move((spot.0 + 12.0, spot.1))), "the move with the press held is a drag");
        let drags = self.drags.get();
        crate::test_rig::hover(&self.app, spot.0 + 12.0, spot.1);
        assert_eq!(self.drags.get(), drags + 1, "the press on the bar's empty area began a window drag");
        assert!(self.app.get_titlebar_dragging(), "the bar's drag area holds the drag");
        assert_eq!(self.held.get(), 1, "the raw filter counts the press as held");
    }

    /// What the event loop does right after it handed the buffered move to Slint, with `next` the event about to be
    /// handled (`event_loop.rs`, `falcon_end_window_drag`): when the drag is answered, its reset, and the release it
    /// returns to the raw filter. Whether it was answered.
    fn after_the_flush(&self, next: Option<&WindowEvent>) -> bool {
        let Some(window) = falcon_window_drag_ended(next.map(|e| (WINDOW, e))) else { return false };
        assert_eq!(window, WINDOW);
        let release = falcon_end_pointer(WindowInner::from_pub(self.app.window()));
        flush();
        self.raw(&release);
        true
    }

    /// Nothing of the drag is held any more: the raw count at rest, the bar's drag area not dragging.
    fn at_rest(&self, when: &str) {
        assert_eq!(
            (self.held.get(), self.app.get_titlebar_dragging()),
            (0, false),
            "{when}: the raw filter's held count is at rest, and the bar's drag area is not dragging"
        );
    }

    /// A click (raw and to Slint) at `at`, after the pointer came there.
    fn click(&self, at: (f32, f32)) {
        crate::test_rig::hover(&self.app, at.0, at.1);
        self.raw(&raw_move(at));
        self.raw(&raw_press());
        send(&self.app, pressed(at, Left));
        self.raw(&raw_release());
        send(&self.app, released(at, Left));
    }
}

/// FAULT 2, THE RECOVERY, THE DRAG BEGUN WHILE THE LOOP WAITS: a press on the title bar's empty area, and the buffered
/// move handed over before the loop waits begins a window drag whose release never comes. Right after that hand-over
/// the backend ends it, once (`falcon_window_drag_ended` with no event next, then `falcon_end_pointer`): the raw
/// filter's held count is at rest and the bar's drag area no longer drags; a move then reaches the app as a move, not
/// as part of a drag; the first click on the same spot is an ordinary single click: no drag, no zoom, and the click
/// right after it is its double-click, which zooms the window once.
///
/// FALSIFIERS (run together): `falcon_end_pointer`: no Exit (the bar's drag area goes on dragging); it returns a press
/// instead of the release (the raw count stays held).
#[test]
fn after_a_window_drag_with_no_release_nothing_stays_held_and_the_next_click_on_the_bar_is_one_click() {
    let bar = Bar::new();
    bar.drag_with_no_release();
    assert!(bar.after_the_flush(None), "the drag is ended right after the move that began it");
    assert!(!bar.after_the_flush(None), "once per drag");
    bar.at_rest("after the drag");
    // The person moves the pointer: a move, not a drag.
    let near = (bar.spot.0 + 3.0, bar.spot.1);
    assert!(!bar.raw(&raw_move(near)), "the move right after the drag is not part of a drag");
    crate::test_rig::hover(&bar.app, near.0, near.1);
    assert_eq!((bar.drags.get(), bar.zooms.get()), (1, 0), "the move began no drag");
    bar.at_rest("after the move");
    // The first click on the same spot: one click.
    bar.click(bar.spot);
    assert_eq!((bar.drags.get(), bar.zooms.get()), (1, 0), "the first click on the spot: no drag, no zoom");
    bar.at_rest("after the first click");
    bar.click(bar.spot);
    assert_eq!((bar.drags.get(), bar.zooms.get()), (1, 1), "the click after it is its double-click: one zoom");
    bar.at_rest("after the double-click");
}

/// FAULT 2, THE RECOVERY, THE DRAG BEGUN BY THE MOVE HANDED OVER AT THE NEXT EVENT: the buffered move is handed to
/// Slint before the handlers of the next window event that is not itself a cursor move or an axis motion (a press, a
/// release, a scroll, a key), and it begins the drag. The drag is ended right after that hand-over, before the
/// handlers of that same event (unless it is the drag's own release: the next row), so the event reaches the app as
/// itself: a press on a button of the bar is an ordinary click on that button (its leftmost, Settings, opens). The row
/// drives that order itself (`after_the_flush`; the event loop's own lines compile only on a Mac). Its first case gives
/// `after_the_flush` a move, which in the event loop never comes right after a hand-over: it shows only that a move
/// after the reset is a move, not part of a drag.
///
/// FALSIFIERS (run together): `falcon_end_pointer`: no Exit; it returns a press instead of the release (the move after
/// the drag is taken as part of a drag).
#[test]
fn a_drag_begun_by_the_move_handed_over_at_the_next_event_is_ended_before_that_event() {
    let bar = Bar::new();
    let button = crate::test_rig::all(&bar.app, "IconBtn")
        .into_iter()
        .filter(|r| r.1 + r.3 <= bar.rect.1 + bar.rect.3 + 0.5)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("the bar's buttons");
    let mid = crate::test_rig::mid(button);
    // The next event is a move.
    bar.drag_with_no_release();
    let next = raw_move((bar.spot.0 + 3.0, bar.spot.1));
    assert!(bar.after_the_flush(Some(&next)), "the drag is ended before the move is handled");
    assert!(!bar.raw(&next), "the move reaches the app as a move, not as part of a drag");
    crate::test_rig::hover(&bar.app, bar.spot.0 + 3.0, bar.spot.1);
    assert_eq!(bar.drags.get(), 1, "the move began no drag");
    bar.at_rest("after the move");
    // Another drag; the next event is a press on the bar's button.
    bar.drag_with_no_release();
    assert!(bar.after_the_flush(Some(&raw_press())), "the drag is ended before the press is handled");
    bar.at_rest("before the press");
    assert!(!bar.app.get_settings_open());
    bar.click(mid);
    assert!(bar.app.get_settings_open(), "the first click on the bar's button acts on it");
    bar.at_rest("after the click on the button");
    assert_eq!((bar.drags.get(), bar.zooms.get()), (2, 0));
}

/// FAULT 2, A DRAG WHOSE RELEASE CAME: the drag's own release (a left release of that window) arriving as the next
/// event ends it by itself; the backend does not end it a second time, then or later. A release of another window, or
/// any other event, does not count as the drag's release.
///
/// FALSIFIER (run): `falcon_window_drag_ended`: its release not recognised (the drag is ended a second time).
#[test]
fn a_window_drag_whose_release_came_is_left_to_that_release() {
    let bar = Bar::new();
    bar.drag_with_no_release();
    assert!(!bar.after_the_flush(Some(&raw_release())), "the drag's own release ends it");
    assert!(!bar.after_the_flush(None), "and nothing ends it a second time");
    bar.raw(&raw_release());
    send(&bar.app, released((bar.spot.0 + 12.0, bar.spot.1), Left));
    assert_eq!(bar.held.get(), 0, "the release itself let go of the press");
    assert_eq!(bar.zooms.get(), 0);
    // Not the drag's release: a release of another window, a right release, a press.
    let other = WindowId::from(7u64);
    falcon_window_drag_began(WINDOW);
    assert_eq!(falcon_window_drag_ended(Some((other, &raw_release()))), Some(WINDOW), "another window's release");
    let right =
        WindowEvent::MouseInput { device_id: DeviceId::dummy(), state: ElementState::Released, button: MouseButton::Right };
    falcon_window_drag_began(WINDOW);
    assert_eq!(falcon_window_drag_ended(Some((WINDOW, &right))), Some(WINDOW), "a right release");
    falcon_window_drag_began(WINDOW);
    assert_eq!(falcon_window_drag_ended(Some((WINDOW, &raw_press()))), Some(WINDOW), "a press");
}

/// FAULT 3, THE MOMENTS: the full-screen transition's two ends run the whole posture pass, as before MACTOP; the
/// window becoming and ceasing to be the key window and the main window, and its return from the Dock, only place the
/// buttons again; the window's close runs nothing, and from it on no moment runs anything. Each name once, in AppKit's
/// spelling.
///
/// FALSIFIER (run): `window_chrome.rs`: `DidBecomeKey` runs the posture pass.
#[test]
fn the_window_buttons_are_placed_again_at_each_moment_and_the_moments_end_at_the_close() {
    use crate::window_chrome::{MacWindowMoment::*, MacWindowMoments, MAC_WINDOW_BUTTON_MOMENTS};
    let want = [
        ("NSWindowDidEnterFullScreenNotification", Some(Posture)),
        ("NSWindowDidExitFullScreenNotification", Some(Posture)),
        ("NSWindowDidBecomeKeyNotification", Some(Placement)),
        ("NSWindowDidResignKeyNotification", Some(Placement)),
        ("NSWindowDidBecomeMainNotification", Some(Placement)),
        ("NSWindowDidResignMainNotification", Some(Placement)),
        ("NSWindowDidDeminiaturizeNotification", Some(Placement)),
    ];
    let names: std::collections::BTreeSet<&str> = MAC_WINDOW_BUTTON_MOMENTS.iter().map(|(n, _)| *n).collect();
    assert_eq!(names.len(), MAC_WINDOW_BUTTON_MOMENTS.len(), "each name once");
    let mut moments = MacWindowMoments::default();
    for (name, pass) in want {
        assert_eq!(moments.run(name), pass, "{name}");
    }
    assert_eq!(moments.run("NSWindowDidMiniaturizeNotification"), None, "a name not in the list runs nothing");
    assert_eq!(moments.run("NSWindowWillCloseNotification"), None, "the close runs nothing");
    for (name, _) in want {
        assert_eq!(moments.run(name), None, "{name}, after the close began");
    }
    assert_eq!(MAC_WINDOW_BUTTON_MOMENTS.len(), want.len() + 1, "the moments and the close, no other");
}

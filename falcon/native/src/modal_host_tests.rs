//! The clean-up's step 1.4 (c) (23 November 2026): THE DIALOGS' SHARED SHELL AND ROW OF BUTTONS (`ui/modal_host.slint`:
//! `ModalLayer`, `ModalHost`, `DialogButtons`). Rig rows (Slint's testing backend, no window, no GPU); this file is a
//! child module of `picks_a8_tests.rs`. The window's two delete dialogs (forget a display, delete a preset) stand on the
//! shell, so what they use is proved on them in the real window; the options they do not use (a click outside that
//! dismisses, another snap row, every tone, a switched-off button, a child left of the buttons) on a small fixture
//! window (`tests/fixtures/modal_host_probe.slint`). That the two dialogs draw as they did before the move is proved on
//! real frames by the picture lanes (`platform-tests/stage_look_looks.rs`, `stage_look_panel.rs`, `stage_look_dialogs.rs`),
//! compared byte for byte with a build from before it.

use i_slint_core::input::MouseEvent;
use i_slint_core::items::PointerEventButton;
use i_slint_core::lengths::LogicalPoint;
use slint::{ComponentHandle, Model};

use crate::test_rig::{boot, find, flush, frame, rect, whole, R};

slint::slint! {
    import { ModalHostProbe } from "../tests/fixtures/modal_host_probe.slint";
    import { Theme } from "../ui/theme.slint";
    export { ModalHostProbe, Theme }
}

/// The card of the dialog mounted as `mount` (`MainWindow::ddhost`), in the window.
fn card(app: &crate::ui::MainWindow, mount: &str) -> R {
    rect(find(app, &format!("{mount} / ModalHost::card")).first().unwrap_or_else(|| panic!("{mount}: its card is mounted")))
}

/// THE FORGET-DISPLAY DIALOG'S BUTTON ROW LANDS ON A WHOLE DEVICE PIXEL AT 100, 125, 150 AND 175 %: the edge 50 px above
/// its card's bottom (the shell's `snap-row`), on which both buttons stand, at window heights whose centring falls between
/// device pixels (so the snap has work to do, and at least once it moves the card).
///
/// FALSIFIER (run red): the forget-display host hands the shell a fixed scale (`win-sf: 1.0;`): "1.25 x 801: the button
/// row's top".
#[test]
fn the_forget_display_button_row_lands_on_a_device_pixel_at_every_scale() {
    let app = boot(1200.0, 800.0);
    let mut moved = false;
    for sf in [1.0f32, 1.25, 1.5, 1.75] {
        for h in [800.0f32, 801.0, 803.6] {
            app.window().set_size(slint::LogicalSize::new(1200.0, h));
            app.set_win_sf(sf);
            app.set_display_del_confirm(true);
            flush();
            frame(&app);
            let c = card(&app, "MainWindow::ddhost");
            let edge = c.1 + c.3 - 50.0;
            assert!(whole(edge, sf), "{sf} x {h}: the button row's top {edge} is not on a device pixel");
            let buttons = find(&app, "MainWindow::ddhost / DialogButtons::btn");
            assert_eq!(buttons.len(), 2, "{sf} x {h}: the dialog's two buttons");
            for b in &buttons {
                assert!((rect(b).1 - edge).abs() < 2e-3, "{sf} x {h}: a button stands at {} off the row's top {edge}", rect(b).1);
            }
            let top = app.get_content_top();
            let raw = top + (h - top - c.3) / 2.0 + c.3 - 50.0;
            moved |= (raw - edge).abs() > 1e-4;
            app.set_display_del_confirm(false);
            flush();
        }
    }
    assert!(moved, "the snap never moved the card: the plain centring was already whole everywhere, so this row lost its teeth");
}

/// The two delete dialogs: their key and their mount in the window.
const DELETE_DIALOGS: [(&str, &str); 2] = [("ddel", "MainWindow::ddhost"), ("pdel", "MainWindow::pdhost")];

fn open_delete(app: &crate::ui::MainWindow, key: &str, on: bool) {
    match key {
        "ddel" => app.set_display_del_confirm(on),
        _ => app.set_wm_del_confirm(if on { 0 } else { -1 }),
    }
}

/// The rectangle the dialog's host reported to the glass registry (what Rust plans the glass for).
fn pushed(app: &crate::ui::MainWindow, key: &str) -> R {
    use crate::glass_registry::{report, GlassId};
    let g = report(app, if key == "ddel" { GlassId::DisplayDel } else { GlassId::PresetDel }).rect;
    (g.x, g.y, g.w, g.h)
}

fn same(a: R, b: R) -> bool {
    (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4 && (a.2 - b.2).abs() < 1e-4 && (a.3 - b.3).abs() < 1e-4
}

/// THE CARD REPORTS WHEN A DIALOG IS MADE (its spot's `init`, before any change handler runs): the glass registry holds
/// the card's place across and its width. Its height and its place down are not the final ones yet: a `for` inside the
/// card (the row of buttons) is made after the `init`, so then the card is that row shorter (34 px for the delete
/// dialogs); the next row holds the full rectangle. Both delete dialogs.
///
/// FALSIFIER (run red): drop `init => { GlassReg.push(...); }` from `GlassSpot` (panels.slint): "ddel: made".
#[test]
fn the_card_reports_when_a_delete_dialog_is_made() {
    let app = boot(1200.0, 800.0);
    for (key, mount) in DELETE_DIALOGS {
        open_delete(&app, key, true);
        // The element search makes the dialog (as a frame's first step does), and no change handler has run.
        let made = card(&app, mount);
        let p = pushed(&app, key);
        assert!((p.0 - made.0).abs() < 1e-4 && (p.2 - made.2).abs() < 1e-4, "{key}: made: {p:?}, its card {made:?}");
        open_delete(&app, key, false);
        flush();
    }
}

/// THE GLASS REGISTRY HOLDS THE CARD'S FULL RECTANGLE BY THE END OF THE FRAME'S FIRST STEP, in the frame its dialog
/// mounts (Slint makes every `if` and `for` and runs the change handlers, as long as they change something, before
/// `BeforeRendering`, where Rust plans each dialog's glass from it), and again after every move of the card. Pushed from
/// the `init` alone, the glass would be planned for a card a row of buttons short: the solid sheet, not the glass, until
/// something moved the card. Both delete dialogs.
///
/// FALSIFIER (run red): drop `changed geo => { GlassReg.push(...); }` from `GlassSpot` (panels.slint): "ddel: the frame it
/// mounts".
#[test]
fn each_delete_dialog_reports_its_full_card_in_the_frame_it_mounts() {
    let app = boot(1200.0, 800.0);
    for (key, mount) in DELETE_DIALOGS {
        app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
        flush();
        open_delete(&app, key, true);
        frame(&app); // the frame's first step: every `if` and `for` made, the change handlers run
        let first = card(&app, mount);
        assert!(same(pushed(&app, key), first), "{key}: the frame it mounts: {:?}, its card {first:?}", pushed(&app, key));
        app.window().set_size(slint::LogicalSize::new(1100.0, 703.0));
        flush();
        frame(&app);
        let moved = card(&app, mount);
        assert!(!same(moved, first), "{key}: the window's new size moves the card");
        assert!(same(pushed(&app, key), moved), "{key}: a move of the card: {:?}, its card {moved:?}", pushed(&app, key));
        open_delete(&app, key, false);
        flush();
    }
}

/// The fixture window, 1000 x 701 app px.
fn probe() -> ModalHostProbe {
    crate::test_rig::backend();
    let p = ModalHostProbe::new().expect("the fixture window");
    p.window().set_size(slint::LogicalSize::new(1000.0, 701.0));
    flush();
    p
}

/// A left press and release at one spot of the fixture window, then the flush.
fn click_at(p: &ModalHostProbe, x: f32, y: f32) {
    let w = i_slint_core::window::WindowInner::from_pub(p.window());
    let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
    w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
    flush();
}

/// THE SNAP ROW IS A DECLARED OPTION: with `snap-row: 52px` (the welcome panel's padding of 18 over its 34 px buttons)
/// the edge 52 px above the card's bottom lands on a whole device pixel at 100, 125, 150 and 175 %.
///
/// FALSIFIER (run red): the card's `btn-top` with `50px` in place of `root.snap-row`: "1.25 x 701: the edge 52 px up".
#[test]
fn the_snap_row_is_a_declared_option() {
    let p = probe();
    let mut moved = false;
    for sf in [1.0f32, 1.25, 1.5, 1.75] {
        for h in [700.0f32, 701.0, 703.6] {
            p.window().set_size(slint::LogicalSize::new(1000.0, h));
            p.set_win_sf(sf);
            flush();
            let (y, ch) = (p.get_card_y(), p.get_card_h());
            let edge = y + ch - 52.0;
            assert!(whole(edge, sf), "{sf} x {h}: the edge 52 px up, {edge}, is not on a device pixel");
            let raw = 44.0 + (h - 44.0 - ch) / 2.0 + ch - 52.0;
            moved |= (raw - edge).abs() > 1e-4;
        }
    }
    assert!(moved, "the snap never moved the card: this row lost its teeth");
}

/// A CLICK OUTSIDE THE CARD: without `click-away` it changes nothing (the blocker takes it, nothing behind the layer
/// sees it); with `click-away`, `dismissed` fires once, and still nothing behind sees it. Above the layer (where the
/// title bar lies in the window) a click is not the dialog's.
///
/// FALSIFIER (run red): `ModalLayer`'s blocker firing `dismissed` whatever `click-away` says: "without click-away".
#[test]
fn a_click_outside_the_card_dismisses_only_with_click_away() {
    let p = probe();
    for on in [false, true] {
        p.set_click_away(on);
        click_at(&p, 20.0, 120.0);
        let what = if on { "with click-away" } else { "without click-away" };
        assert_eq!(p.get_dismissed_count(), i32::from(on), "{what}: dismissed");
        assert_eq!(p.get_behind_clicks(), 0, "{what}: the click reached what lies behind the layer");
    }
    click_at(&p, 20.0, 20.0);
    assert_eq!((p.get_behind_clicks(), p.get_dismissed_count()), (1, 1), "above the layer the click is not the dialog's");
}

/// `pressed` CARRIES THE PRESSED BUTTON'S INDEX, AND A SWITCHED-OFF BUTTON TAKES NO PRESS. The row's child stands first,
/// then the buttons left to right as listed (the row is 524 px: the child's 64, then five buttons of 84, 8 apart).
///
/// FALSIFIER (run red): `DialogButtons`' `clicked => { root.pressed(0); }`: "the button at 1".
#[test]
fn a_dialog_button_reports_its_index() {
    let p = probe();
    let (cx, cy, ch) = (p.get_card_x(), p.get_card_y(), p.get_card_h());
    assert!((p.get_child_x() - (cx + 18.0)).abs() < 1e-4, "the row's child stands first ({} against the card's {cx})", p.get_child_x());
    let mid_y = cy + ch - 18.0 - 17.0;
    for i in 0..5 {
        let x = cx + 18.0 + 64.0 + 8.0 + i as f32 * 92.0 + 42.0;
        let before = p.get_pressed_count();
        click_at(&p, x, mid_y);
        if i < 4 {
            assert_eq!((p.get_pressed_index(), p.get_pressed_count()), (i, before + 1), "the button at {i}");
        } else {
            assert_eq!(p.get_pressed_count(), before, "the switched-off button took a press");
        }
    }
    assert_eq!((p.get_dismissed_count(), p.get_behind_clicks()), (0, 0), "the presses stayed in the row");
}

/// A BUTTON WITH A BASE WIDTH KEEPS IT, AND UNDER "WIDEN CONTROLS TO FIT TEXT" GROWS BY ITS LABEL'S EXTRA WIDTH OVER THE
/// ENGLISH IT WAS TUNED FOR (the welcome's rule): Skip for now (110 px, its label 30 px wider than its English) and Done
/// (88 px, its label its English), the note beside them taking the rest of the 524 px row (8 px apart). Off: exactly the
/// base widths. On: Skip 30 px wider, Done unchanged (English does not move). Off again: the base widths.
///
/// FALSIFIER (run red): `DialogButtons` without the three width lines (`min-width`, `preferred-width`,
/// `horizontal-stretch`): "off".
#[test]
fn a_button_with_a_base_width_keeps_it_and_grows_only_by_its_labels_extra_width() {
    let p = probe();
    let rest = 524.0 - 8.0 * 2.0;
    let case = |p: &ModalHostProbe, fit: bool, want: f32, what: &str| {
        p.global::<Theme>().set_fit_text(fit); // Settings → Developer → Widen controls to fit text
        flush();
        let note = p.get_note_w();
        assert!((note - want).abs() < 1e-3, "{what}: the note {note} (the buttons {}), not {want}", rest - note);
    };
    assert!(p.get_skip_label() > 30.0 && p.get_done_label() > 0.0, "the labels are measured");
    case(&p, false, rest - 110.0 - 88.0, "off");
    case(&p, true, rest - 140.0 - 88.0, "on");
    case(&p, false, rest - 110.0 - 88.0, "off again");
}

/// THE TONES' ONE MAPPING onto `ActionBtn.variant`: plain 0 (the accent), destructive 1 (the danger), quiet 2 (the ghost
/// of Cancel), warn 3. (The two delete dialogs' quiet and destructive buttons are proved on their frames by the picture
/// lanes.)
///
/// FALSIFIER (run red): `variant-of` giving the quiet tone 0: "the tones".
#[test]
fn each_tone_is_its_buttons_variant() {
    let p = probe();
    let v: Vec<i32> = p.get_variants().iter().collect();
    assert_eq!(v, [0, 1, 2, 3], "the tones");
}

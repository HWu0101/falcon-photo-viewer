//! Step A8 (16 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-A8-dialogs.md`, the owner's pick
//! "A3; S1"): the dim behind a dialog reaches the window's top (A3), every dialog is the big panels' glass (S1). Rig and
//! source rows (Slint's testing backend, no window, no GPU); the pixels are proven offscreen in
//! `platform-tests/stage_look_dialogs.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, boot_big_glass as boot, flush};
use crate::ui;

/// The dialogs' new look on (the new glass, the row "Big panels" on, "Under the pointer" on Snap; the window not under
/// the Mac's separate title bar, as the rig boots it).
fn new_look(app: &ui::MainWindow, on: bool) {
    app.set_glass_on(on);
    app.set_glass_big(true);
    app.set_glass_under(2);
}

/// The ten dialogs by the one condition each one's dim is up on.
fn open_dialog(app: &ui::MainWindow, k: &str, open: bool) {
    match k {
        "cf" if open => ask_confirm(app, ConfirmKind::CopyPicks),
        "cf" => app.set_confirm_kind(0),
        "rot" => app.set_rot_reminder_open(open),
        "exp" => app.set_export_open(open),
        "wel" => app.set_welcome_open(open),
        "asc" => app.set_assoc_prompt_open(open),
        "upd" => app.set_update_prompt_open(open),
        "font" => app.set_wm_font_open(open),
        "pdel" => app.set_wm_del_confirm(if open { 0 } else { -1 }),
        "ddel" => app.set_display_del_confirm(open),
        "abt" => app.set_about_open(open),
        _ => unreachable!(),
    }
}

const DIALOGS: [&str; 10] = ["cf", "rot", "exp", "wel", "asc", "upd", "font", "pdel", "ddel", "abt"];

/// The dims' pieces drawn inside the title bar (`DialogDim`s with the bar's height at the window's top).
fn strips(app: &ui::MainWindow) -> usize {
    let bar = app.get_titlebar_h();
    E::find_by_element_type_name(app, "DialogDim")
        .filter(|e| e.absolute_position().y.abs() < 0.01 && (e.size().height - bar).abs() < 0.01)
        .count()
}

/// A8, RULINGS 1 AND 2 (corrected by the architect): THE DIM OVER THE TITLE BAR IS EACH DIALOG'S OWN DIM. With the new
/// look on, every one of the ten dialogs puts exactly one piece of its dim inside the title bar (under the bar's items)
/// and one below it, in the frame its one condition turns on and gone in the frame it turns off; two dialogs up at once
/// (the delete-preset confirmation or the font picker over the export sheet) put two pieces, one per dim, so the bar
/// shows exactly what the two dims below give; in immersive none (the dims start at the window's top); on the Mac with
/// its title bar inside the window (`is-mac`, not `mac-experiment-host`) the same as on Windows (7 December 2026, the
/// owner: "the mac must have consistent looks to the windows version"); with legacy blur, the row "Big panels" off, or
/// under the Mac's separate title bar (`mac-experiment-host`, whose window has no place for the pieces): none, and
/// today's flat dims.
///
/// FALSIFIERS (run): `dims: false` in pdel's row of `dialog_stack::LAYERS`: "pdel: one dim"; `dlg-d` with its earlier
/// `&& !root.is-mac` (main_window.slint): "the Mac, cf: the new look".
#[test]
fn every_dialogs_dim_reaches_the_window_top_through_one_piece_in_the_title_bar() {
    let app = boot(1400.0, 900.0);
    new_look(&app, true);
    flush();
    assert!(app.get_dlg_d(), "the new look is on");
    assert_eq!(strips(&app), 0, "no dialog, no piece");
    for k in DIALOGS {
        open_dialog(&app, k, true);
        flush();
        assert_eq!(app.get_dlg_dims(), 1, "{k}: one dim");
        assert_eq!(strips(&app), 1, "{k}: one piece in the title bar");
        open_dialog(&app, k, false);
        flush();
        assert_eq!(strips(&app), 0, "{k}: gone with its dim");
    }
    for top in ["pdel", "font"] {
        open_dialog(&app, "exp", true);
        open_dialog(&app, top, true);
        flush();
        assert_eq!(strips(&app), 2, "{top} over the export sheet: two pieces");
        open_dialog(&app, top, false);
        open_dialog(&app, "exp", false);
        flush();
    }
    app.set_immersive(true);
    open_dialog(&app, "cf", true);
    flush();
    assert_eq!(app.get_dlg_dims(), 0, "immersive: the dims start at the window's top themselves");
    open_dialog(&app, "cf", false);
    app.set_immersive(false);
    // The Mac with its title bar inside the window: what Windows gets, each dialog's piece in the bar included.
    app.set_is_mac(true);
    for k in DIALOGS {
        open_dialog(&app, k, true);
        flush();
        assert!(app.get_dlg_d(), "the Mac, {k}: the new look");
        assert_eq!((app.get_dlg_dims(), strips(&app)), (1, 1), "the Mac, {k}: one dim, one piece in the title bar");
        open_dialog(&app, k, false);
        flush();
    }
    // Legacy blur, the row off, the Mac's separate title bar: today's flat dims.
    for (what, set) in [
        ("Blur", &(|a: &ui::MainWindow| a.set_glass_on(false)) as &dyn Fn(&ui::MainWindow)),
        ("Big panels off", &|a: &ui::MainWindow| a.set_glass_big(false)),
        ("the Mac's separate title bar", &|a: &ui::MainWindow| {
            a.set_is_mac(true);
            a.set_mac_experiment_host(true);
        }),
    ] {
        new_look(&app, true);
        app.set_is_mac(false);
        app.set_mac_experiment_host(false);
        set(&app);
        open_dialog(&app, "cf", true);
        flush();
        assert!(!app.get_dlg_d() && app.get_dlg_dims() == 0, "{what}: no new look");
        assert_eq!(E::find_by_element_type_name(&app, "DialogDim").count(), 0, "{what}: no piece anywhere");
        open_dialog(&app, "cf", false);
    }
}

/// A8, RULING 3: THE DIM NEVER TAKES THE TITLE BAR'S INPUT. With a blocking dialog up (the confirmation), a press on
/// every button of the bar and on the path, and a drag on the bar's free area, reach the bar's actions exactly as they
/// do without the new look: minimise, maximise, close, the filmstrip and grid toggles, the path and the drag; the
/// blocked tools stay blocked in both.
///
/// FALSIFIER (run): the confirmation's dim (with its `TouchArea {}`) started at the window's top (`y: 0px`): "new look true: minimize
/// under a dialog". (A `TouchArea` inside `DialogDim` cannot take a click: the piece in the bar is drawn under the bar's own
/// drag area and items.)
#[test]
fn the_title_bar_takes_its_clicks_under_a_dialog_through_the_dim() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton::Left;
    use i_slint_core::lengths::LogicalPoint;
    let mut seen: Vec<Vec<String>> = vec![];
    for on in [false, true] {
        let app = boot(1400.0, 900.0);
        new_look(&app, on);
        ask_confirm(&app, ConfirmKind::CopyPicks);
        flush();
        assert_eq!(app.get_dlg_d(), on);
        let got = Rc::new(RefCell::new(Vec::<String>::new()));
        let g = got.clone();
        app.on_toolbar_action(move |a, _, _| g.borrow_mut().push(a.to_string()));
        let w = i_slint_core::window::WindowInner::from_pub(app.window());
        let press = |x: f32, y: f32, moved: Option<f32>| {
            w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(x, y), button: Left, click_count: 1, touch_finger_id: 0 });
            if let Some(dx) = moved {
                w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x + dx, y), touch_finger_id: 0 });
            }
            w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(x + moved.unwrap_or(0.0), y), button: Left, click_count: 1, touch_finger_id: 0 });
            flush();
        };
        let bar = app.get_titlebar_h();
        let rect = |e: &E| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height);
        let mut items: Vec<(f32, f32, f32, f32)> = E::find_by_element_type_name(&app, "IconBtn").map(|e| rect(&e)).filter(|r| r.1 + r.3 <= bar + 0.5).collect();
        for ty in ["SectionChip", "HudChip", "CacheMeter"] {
            items.extend(E::find_by_element_type_name(&app, ty).map(|e| rect(&e)).filter(|r| r.1 + r.3 <= bar + 0.5));
        }
        let path = E::find_by_element_id(&app, "MainToolbar::pathta").next().map(|e| rect(&e)).expect("the path");
        items.push(path);
        for r in items.clone() {
            press(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, None);
        }
        // A free spot of the bar for the drag: not on any item.
        let free = (0..140).map(|k| 10.0 + k as f32 * 10.0).find(|&x| items.iter().all(|r| x < r.0 - 4.0 || x > r.0 + r.2 + 4.0)).expect("a free spot on the bar");
        press(free, bar / 2.0, Some(12.0));
        let mut v = got.borrow().clone();
        v.sort();
        v.dedup();
        for want in ["minimize", "maximize", "close", "filmstrip", "grid", "copy-path", "drag"] {
            assert!(v.iter().any(|a| a == want), "new look {on}: {want} under a dialog ({v:?})");
        }
        seen.push(v);
    }
    assert_eq!(seen[0], seen[1], "the bar's actions under a dialog, with the new look as without it");
}

/// What Slint does at the start of every frame before `BeforeRendering`: every `if` and `for` made, handlers run.
fn frame(app: &ui::MainWindow) {
    i_slint_core::window::WindowInner::from_pub(app.window()).ensure_tree_instantiated();
    flush();
}

/// `BeforeRendering` as the window does it: this frame's surfaces planned and their slots set.
fn plan_frame(app: &ui::MainWindow) -> Vec<crate::glass_backdrop::Tile> {
    frame(app);
    let d = crate::glass_trial::d_scene(app);
    let m = crate::glass_trial::materials_for(&crate::glass_trial::TrialValues::default(), 1.0, falcon_gpu::glass::GLASS_TINT);
    let tiles = crate::glass_backdrop::plan(&d, 1.0, &m, (4096, 4096)).expect("fits");
    crate::glass_trial::set_d_slots(app, &tiles, &d);
    flush();
    tiles
}

/// The opacity of the one element `id` names (an id, or a part of a named instance: `test_rig::find`).
fn opacity(app: &ui::MainWindow, id: &str) -> Option<f32> {
    crate::test_rig::find(app, id).first().map(|e| e.computed_opacity())
}

/// A8 (S1), THE ARCHITECT'S RULING 4 FOR A8: A DIALOG NEVER SHOWS ITS BODY WITHOUT ITS GLASS. The confirmation and the
/// export sheet, opened with the new look: in the frame they open (no tile planned yet) the sheet is today's solid
/// sheet (its glass image at 0, its own fill drawn: `glass` false), and from the frame its tile is planned the glass
/// image is drawn exactly as strongly as the sheet (the export sheet's own opacity, frame by frame), and only
/// then does the sheet give up its fill; a sheet whose rectangle moved off its tile is today's sheet again in that very
/// frame. Each is a big panel (`Kind::Big`) in the big panels' glass, and each is on the real backdrop only with the new
/// look.
///
/// FALSIFIER (run): the dialog shell's card `glass` without its spot's fit (`root.glass-look && true`, modal_host.slint):
/// "the confirmation: first frame".
#[test]
fn a_dialog_never_shows_its_body_without_its_glass() {
    use crate::glass_backdrop::{Kind, Material, Surface};
    for s in [Surface::Confirm, Surface::RotReminder, Surface::Export, Surface::Welcome, Surface::AssocPrompt, Surface::UpdatePrompt, Surface::FontPicker, Surface::PresetDel, Surface::DisplayDel, Surface::About] {
        assert_eq!(s.kind(), Kind::Big, "{s:?}: a big panel");
        assert_eq!(s.material(), Surface::Settings.material(), "{s:?}: the big panels' glass, by the same arm");
        assert_eq!(s.material(), Material::BigPanel);
    }
    let app = boot(1400.0, 900.0);
    new_look(&app, true);
    app.set_motion_ui(true);
    // The confirmation.
    ask_confirm(&app, ConfirmKind::CopyPicks);
    frame(&app);
    assert_eq!(opacity(&app, "MainWindow::cfhost / ModalLayer::picture"), Some(0.0), "the confirmation: first frame, no glass drawn");
    assert!(!crate::glass_registry::slot(&app, crate::glass_registry::GlassId::Confirm).on, "the confirmation: first frame, its sheet is today's (no slot)");
    let tiles = plan_frame(&app);
    assert!(tiles.iter().any(|t| t.surf == Surface::Confirm), "the confirmation: planned");
    assert_eq!(opacity(&app, "MainWindow::cfhost / ModalLayer::picture"), Some(1.0), "the confirmation: its glass with it");
    app.set_confirm_kind(0);
    flush();
    // The export sheet, through its opening fade (opened once first: Slint animates a property it has read before).
    app.set_export_open(true);
    frame(&app);
    app.set_export_open(false);
    frame(&app);
    app.set_export_open(true);
    frame(&app);
    assert_eq!(opacity(&app, "MainWindow::exov / ModalLayer::picture"), Some(0.0), "the export sheet: first frame, no glass drawn");
    let mut seen = vec![];
    for _ in 0..30 {
        let _ = plan_frame(&app);
        let sheet = opacity(&app, "MainWindow::dlgexp").expect("the sheet");
        let glass = opacity(&app, "MainWindow::exov / ModalLayer::picture").expect("its glass");
        seen.push((sheet, glass));
        assert!((sheet - glass).abs() < 1e-4, "the export sheet: its glass as strong as the sheet in every frame ({sheet} vs {glass})");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(16));
    }
    // (Found and left: the sheet opens at full strength here: its fade's `export-reveal` is read only while the sheet is
    // up, so Slint has no earlier value to animate from. The glass follows the sheet's own opacity whatever it is.)
    assert!(seen.iter().all(|f| f.0 > 0.0), "the sheet is drawn: {seen:?}");
    // A rectangle that moved off its tile: today's sheet in that frame.
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    frame(&app);
    assert_eq!(opacity(&app, "MainWindow::exov / ModalLayer::picture"), Some(0.0), "the export sheet moved: no glass until its next tile");
}

// The dialogs' inks on their glass are `Theme`'s functions of each dialog's own flag since the clean-up's step 1.1 (23
// November 2026): their rows, and the look's own, are in the child module below (on this file's rig helpers).
#[path = "look_one_place_tests.rs"]
mod look_one_place_tests;

// The dialogs' shared shell and row of buttons (`ui/modal_host.slint`, the clean-up's step 1.4 (c)): their rows, in the
// child module below.
#[path = "modal_host_tests.rs"]
mod modal_host_tests;

//! Real pointer events over the Library roll and its controls, using the Slint testing backend.

use std::{cell::Cell, rc::Rc, time::Instant};

use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::input::TouchPhase;
use slint::ComponentHandle;

use super::{boot, by_id, flush, hover, mid, rect, R};
use crate::ui;

#[path = "folders_panel_wheel_tests.rs"]
mod beside_the_folders_panel;

/// One notch of a mouse wheel, in the px Slint reports.
const NOTCH: f32 = 60.0;

/// A window with a folder, the production wheel handler, both looks' switches set, and the Library shown (the roll's
/// stage is made on the first visit of the tree). The roll is 5000 px tall, so it can scroll.
fn library(glass: bool) -> (ui::MainWindow, Rc<crate::inspection::RollSize>) {
    let app = boot(1200.0, 800.0);
    let sizes = Rc::new(crate::inspection::RollSize::default());
    crate::inspection::wire_roll_size(&app, &Rc::new(Cell::new(Instant::now())), sizes.clone(), |_, _, _| {});
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    app.set_library_view(true);
    flush();
    let _ = E::find_by_element_type_name(&app, "Image").count();
    flush();
    app.set_roll_band_h(5000.0);
    flush();
    (app, sizes)
}

fn wheel_as(app: &ui::MainWindow, (x, y): (f32, f32), dy: f32, phase: TouchPhase) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(x, y),
        delta_x: 0.0,
        delta_y: dy,
        phase,
    });
    flush();
}

/// A mouse wheel's step at `at`.
fn wheel(app: &ui::MainWindow, at: (f32, f32), dy: f32) {
    wheel_as(app, at, dy, TouchPhase::Cancelled);
}

fn ctrl(app: &ui::MainWindow, down: bool) {
    use slint::platform::{Key, WindowEvent};
    let text: slint::SharedString = Key::Control.into();
    app.window().dispatch_event(if down { WindowEvent::KeyPressed { text } } else { WindowEvent::KeyReleased { text } });
    flush();
}

/// The switch (or a stored value) sets the width.
fn width(app: &ui::MainWindow, w: f32) {
    app.set_roll_tile_w(w);
    flush();
}

/// The middle of the roll, well above its bottom bar.
fn over_roll(app: &ui::MainWindow) -> (f32, f32) {
    let roll = by_id(app, "MainWindow::rollstage");
    let at = (roll.0 + roll.2 / 2.0, roll.1 + roll.3 / 3.0);
    hover(app, at.0, at.1);
    at
}

/// The chosen step's place in the size switch's track and its opacity, once every glide has landed.
fn lit(app: &ui::MainWindow) -> (f32, f32) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
    flush();
    let track: R = by_id(app, "LibraryBottomBar::sizeswitch");
    let e = E::find_by_element_id(app, "SizeSwitch::step").next().expect("the chosen step's element");
    (rect(&e).0 - track.0, e.computed_opacity())
}

fn snapshot(app: &ui::MainWindow) -> crate::support::Settings {
    crate::support::build_settings(
        app,
        true,
        true,
        &std::collections::HashMap::new(),
        "",
        "",
        &[],
        &[],
        "name.asc",
        &[],
        &[],
        &std::collections::BTreeMap::new(),
        false,
        crate::support::INFO_VIEW_STANDARD,
    )
}

/// Verify the production handler through both window looks, including plain scrolling.
#[test]
fn ctrl_wheel_steps_by_one_column_and_the_roll_stays() {
    for glass in [false, true] {
        let (app, sizes) = library(glass);
        let at = over_roll(&app);
        width(&app, 200.);
        wheel(&app, at, -120.);
        assert_eq!((app.get_roll_band_y(), sizes.target(&app)), (-120., 200.));
        let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
        let start = columns.count(200.);
        ctrl(&app, true);
        for (dy, want) in [(NOTCH, start - 1), (-NOTCH, start), (-NOTCH, start + 1)] {
            wheel(&app, at, dy);
            assert_eq!(columns.count(f64::from(sizes.target(&app))), want);
            assert_eq!(app.get_roll_band_y(), -120.);
        }
        ctrl(&app, false);
        wheel(&app, at, -NOTCH);
        assert_eq!(app.get_roll_band_y(), -180.);
    }
}

#[test]
fn wheel_steps_from_large_to_two_and_back_to_small() {
    let (app, sizes) = library(true);
    let at = over_roll(&app);
    let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
    let [small, large] = [crate::roll_layout::CellSize::SMALL, crate::roll_layout::CellSize::LARGE]
        .map(|cell| columns.count(cell.width));
    width(&app, crate::roll_layout::CellSize::LARGE.width as f32);
    ctrl(&app, true);
    for count in (2..large).rev() {
        wheel(&app, at, NOTCH);
        assert_eq!(columns.count(f64::from(sizes.target(&app))), count);
    }
    let target = sizes.target(&app);
    wheel(&app, at, NOTCH);
    assert_eq!(sizes.target(&app), target);
    let saved = serde_json::to_string(&sizes.remembered_settings(&app, snapshot(&app))).unwrap();
    let loaded = crate::support::normalize_loaded_settings(serde_json::from_str(&saved).unwrap());
    assert_eq!(loaded.roll_tile_w, target);
    let original = crate::inspection::RollSize::viewport(&app);
    let wider = crate::roll_layout::Viewport { width: 1920., ..original };
    assert_eq!(sizes.sync(&app, wider), target);
    assert_eq!(wider.photo_columns().count(f64::from(target)), 4);
    assert_eq!(sizes.sync(&app, original), target);
    for count in 3..=small {
        wheel(&app, at, -NOTCH);
        assert_eq!(columns.count(f64::from(sizes.target(&app))), count);
    }
    let target = sizes.target(&app);
    wheel(&app, at, -NOTCH);
    assert_eq!(sizes.target(&app), target);
}

#[test]
fn wheel_leaves_the_size_switch_unlit_beyond_large() {
    let (app, _) = library(true);
    let at = over_roll(&app);
    width(&app, crate::roll_layout::CellSize::LARGE.width as f32);
    let (step, opacity) = lit(&app);
    assert!((step - 81.).abs() < 0.002 && opacity == 1.);
    ctrl(&app, true);
    wheel(&app, at, NOTCH);
    assert_eq!(lit(&app).1, 0.);
    wheel(&app, at, -NOTCH);
    let (step, opacity) = lit(&app);
    assert!((step - 81.).abs() < 0.002 && opacity == 1.);
}

#[test]
fn wheel_stops_at_small_and_lights_each_matching_preset() {
    let (app, sizes) = library(true);
    let at = over_roll(&app);
    let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
    ctrl(&app, true);
    wheel(&app, at, -40. * NOTCH);
    let target = sizes.target(&app);
    wheel(&app, at, -NOTCH);
    assert_eq!(sizes.target(&app), target);
    for (preset, x) in [(94., 3.), (357., 81.), (190., 42.)] {
        let start = columns.count(f64::from(sizes.target(&app)));
        let end = columns.count(preset);
        wheel(&app, at, (start as f32 - end as f32) * NOTCH);
        assert_eq!(f64::from(app.get_roll_tile_w()), preset);
        let (step, opacity) = lit(&app);
        assert!((step-x).abs() < 0.002 && opacity == 1.);
        let direction = if preset == 94. { NOTCH } else { -NOTCH };
        wheel(&app, at, direction);
        assert_eq!(end.abs_diff(columns.count(f64::from(sizes.target(&app)))), 1);
    }
}

#[test]
fn partial_notches_over_the_bar_accumulate_to_one_column() {
    let (app, sizes) = library(true);
    let at = mid(by_id(&app, "LibraryBottomBar::sizeswitch"));
    hover(&app, at.0, at.1);
    ctrl(&app, true);
    let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
    let start = columns.count(f64::from(sizes.target(&app)));
    for _ in 1..60 {
        wheel_as(&app, at, 1., TouchPhase::Moved);
        assert_eq!(columns.count(f64::from(sizes.target(&app))), start);
    }
    wheel_as(&app, at, 1., TouchPhase::Moved);
    assert_eq!(columns.count(f64::from(sizes.target(&app))), start - 1);
    assert_eq!(app.get_roll_band_y(), 0.);
}

#[test]
fn over_the_bottom_bar_ctrl_wheel_resizes_and_plain_wheel_scrolls() {
    for glass in [false, true] {
        let (app, sizes) = library(glass);
        hover(&app, 100., 300.);
        let bar = by_id(&app, "RollStage::bottombar");
        let switch = mid(by_id(&app, "LibraryBottomBar::sizeswitch"));
        let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
        let before = columns.count(200.);
        let mut band = 0.;
        for at in [(bar.0 + 3., bar.1 + 3.), (bar.0 + 40., bar.1 + 23.), switch] {
            width(&app, 200.);
            hover(&app, at.0, at.1);
            wheel(&app, at, -NOTCH);
            band -= NOTCH;
            assert_eq!((sizes.target(&app), app.get_roll_band_y()), (200., band));
            ctrl(&app, true);
            wheel(&app, at, NOTCH);
            assert_eq!(columns.count(f64::from(sizes.target(&app))), before - 1);
            assert_eq!(app.get_roll_band_y(), band);
            ctrl(&app, false);
        }
    }
}

#[test]
fn a_wheel_targets_the_middle_of_its_band_and_remembers_it_across_resizes() {
    let (app, sizes) = library(true);
    let at = over_roll(&app);
    let columns = crate::inspection::RollSize::viewport(&app).photo_columns();
    let notches = columns.count(190.) - columns.count(357.);
    ctrl(&app, true);
    wheel(&app, at, notches as f32 * NOTCH);
    let target = sizes.target(&app);
    assert_eq!(app.get_roll_tile_w(), 357.);
    assert!(target < 357.);
    let saved = sizes.remembered_settings(&app, snapshot(&app));
    let json = serde_json::to_string(&saved).unwrap();
    let loaded = crate::support::normalize_loaded_settings(serde_json::from_str(&json).unwrap());
    assert_eq!(loaded.roll_tile_w, target);
    for w in [560., 2560., 5120., 1200.] {
        let view = crate::roll_layout::Viewport::at(w, 1.);
        assert_eq!(sizes.sync(&app, view), target);
        assert_eq!(sizes.target(&app), loaded.roll_tile_w);
        assert_eq!(app.get_roll_tile_w(), view.photo_columns().switch_value(f64::from(target)) as f32);
    }
}

/// THE PHOTO VIEW IS AS IT WAS. In the photo view, Ctrl + wheel over the photo asks for the photo's zoom at the pointer with the wheel's step, once a notch, and the tile's width stays.
///
/// FALSIFIERS (main_window.slint): in the stage's `scroll-event`, call `root.roll-size-wheel(…)` beside `root.zoom-at(…)`
/// (the width changes in the photo view); mount `rollstage` with `if true` (the roll's layer lies over the photo: no zoom
/// is asked).
#[test]
fn in_the_photo_view_ctrl_and_the_wheel_zoom_the_photo_and_leave_the_width() {
    let app = boot(1200.0, 800.0);
    crate::inspection::wire_roll_size(&app, &Rc::new(Cell::new(Instant::now())), Rc::default(), |_, _, _| {});
    app.set_photo_ready(true);
    app.set_grid_open(false);
    app.set_film_visible(false);
    app.set_info_open(false);
    app.set_sel_open(false);
    flush();
    let asked: Rc<Cell<(u32, f32)>> = Rc::default();
    let a = asked.clone();
    app.on_zoom_at(move |_, _, d| a.set((a.get().0 + 1, d)));
    let at = mid(by_id(&app, "MainWindow::stage"));
    hover(&app, at.0, at.1);
    ctrl(&app, true);
    wheel(&app, at, NOTCH);
    assert_eq!(asked.get(), (1, NOTCH), "a notch in asks the photo's zoom once, with the wheel's step");
    wheel(&app, at, -NOTCH);
    assert_eq!(asked.get(), (2, -NOTCH), "a notch out too");
    assert_eq!(app.get_roll_tile_w(), 190.0, "the tile's width is not the photo view's");
}

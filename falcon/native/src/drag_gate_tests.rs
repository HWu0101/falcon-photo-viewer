//! The drag-smoothness round (15 November 2026): rig rows. Headless (Slint's testing backend, no window, no
//! GPU), real pointer events through the window. Each test names the edit that makes it fail.
//! Stage 1: the no-click drag switch. Stage 2: the gestures that tell the publish gate. (The row that walks the
//! markup for a pointer arm nobody wired is the rule `every_pointer_arm_tells_the_publish_gate_or_says_why_not` in
//! `slint_rules_tests.rs`.)
//! Brief: `memory_archive/rounds/2026-11-15_drag_smoothness/BRIEF-G.md`.

use std::cell::Cell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::float_drag_probe as probe;
use crate::glass_wire_tests::{compare_app, open_info, panel_rects, panels, review_rows};
use crate::test_rig::{boot, find, flush, frame, rect};
use crate::ui;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.51
}

/// `FALCON_DEBUG_FLOAT_DRAG` drives the panel's REAL drag: its press point is on the header's drag handle,
/// each move of the held pointer moves the panel by as much, and the release publishes the landing through
/// `float-exif-moved`. The row uses the switch's own press / move / release and its own circle, so a switch
/// that pressed beside the handle (and so measured a drag that never happened) fails here.
///
/// FALSIFIER: move `header_point` off the handle (say 300 px into the panel, onto the × button) and the
/// handle assert fails; make `press` skip the button-down and the panel stays where it was.
#[test]
fn the_drag_switch_presses_the_header_and_moves_the_panel() {
    let app = boot(1600.0, 1000.0);
    panels(&app, &[(240.0, 160.0)]);
    let landed = Rc::new(Cell::new(None));
    let l = landed.clone();
    app.on_float_exif_moved(move |i, x, y| l.set(Some((i, x, y))));
    let before = panel_rects(&app)[0];
    assert!(near(before.0, 240.0) && near(before.1, 160.0), "the panel is where its row says: {before:?}");

    let p0 = probe::header_point((240.0, 160.0));
    let handle = rect(find(&app, "FloatingExif::fxhdr / PanelHeader::phlead").first().expect("the header's drag handle (the title row's drag lead)"));
    assert!(
        p0.0 > handle.0 && p0.0 < handle.0 + handle.2 && p0.1 > handle.1 && p0.1 < handle.1 + handle.3,
        "the press point {p0:?} is on the drag handle {handle:?}"
    );

    probe::press(&app, p0);
    flush();
    assert!(near(panel_rects(&app)[0].0, before.0), "a press alone moves nothing");
    // A quarter turn in the switch's own steps: the pointer ends RADIUS right of and RADIUS below the press.
    let quarter = probe::TURN_MS / 4.0;
    let mut ms = 0.0;
    while ms < quarter {
        ms = (ms + probe::MOVE_EVERY_MS as f32).min(quarter);
        probe::move_to(&app, probe::point(p0, ms));
        flush();
    }
    let dragged = panel_rects(&app)[0];
    assert!(
        near(dragged.0, before.0 + probe::RADIUS) && near(dragged.1, before.1 + probe::RADIUS),
        "the panel followed the pointer: {before:?} -> {dragged:?}"
    );
    assert_eq!(landed.get(), None, "nothing is published before the release");
    probe::release(&app, probe::point(p0, quarter));
    flush();
    let (i, x, y) = landed.get().expect("the release publishes the landing");
    assert!(i == 0 && near(x, 240.0 + probe::RADIUS) && near(y, 160.0 + probe::RADIUS), "panel {i} landed at ({x}, {y})");
}

// ── Stage 2: the gestures that tell the publish gate ────────────────────────────────────────────────────
//
// Every row below drives the real markup with real pointer events through the window and reads the clock
// that the PRODUCTION handler stamps (`inspection::wire`, the function `main.rs` calls): the input clock
// (`last_input`), which the publish gate's ladder reads. So a row fails if the markup stops calling
// `Gesture.input()`, if the call moves out of its branch, or if Rust stops answering it.

use slint::platform::{PointerEventButton as Btn, WindowEvent as Ev};

/// The production wiring of the gestures, and the input clock it stamps (5 s old to begin with: quiet).
fn wired(app: &ui::MainWindow) -> Rc<Cell<std::time::Instant>> {
    use crate::*;
    let roi = Rc::new(RoiZoom::new());
    let meta = Rc::new(meta::PerShotMeta::new(1));
    let (tx, _rx) = std::sync::mpsc::channel();
    let input = Rc::new(Cell::new(Instant::now() - Duration::from_secs(5)));
    inspection::wire(
        app,
        &Rc::new(RefCell::new((0., 0.))),
        &input,
        &Rc::new(RefCell::new((1600, 1067))),
        &roi,
        &meta,
        &tx,
        &Arc::new(AtomicU64::new(1)),
        &Rc::new(RefCell::new(0)),
        &Rc::new(RotState::new(true)),
    );
    input
}

/// Did `act` tell the gate? The clock is aged to 5 s first, so any stamp shows.
fn told(clock: &Cell<std::time::Instant>, act: impl FnOnce()) -> bool {
    let old = std::time::Instant::now() - std::time::Duration::from_secs(5);
    clock.set(old);
    act();
    flush();
    clock.get() != old
}

fn at(x: f32, y: f32) -> slint::LogicalPosition {
    slint::LogicalPosition::new(x, y)
}
fn mv(app: &ui::MainWindow, x: f32, y: f32) {
    app.window().dispatch_event(Ev::PointerMoved { position: at(x, y) });
}
fn down(app: &ui::MainWindow, x: f32, y: f32) {
    app.window().dispatch_event(Ev::PointerPressed { position: at(x, y), button: Btn::Left });
}
fn up(app: &ui::MainWindow, x: f32, y: f32) {
    app.window().dispatch_event(Ev::PointerReleased { position: at(x, y), button: Btn::Left });
}
fn wheel(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    app.window().dispatch_event(Ev::PointerScrolled { position: at(x, y), delta_x: 0.0, delta_y: dy });
}

/// What the ladder answers for a browse `motion_ms` old and this input clock (the interaction arm on, no
/// Settings sheet): the row the tick would act on.
fn arm(clock: &Cell<std::time::Instant>, motion_ms: u64) -> crate::support::GateArm {
    crate::support::speculative_publish_arm(false, Some(std::time::Duration::from_millis(motion_ms)), Some(clock.get().elapsed()), true)
}

/// **The owner's report, at the gate.** "the glass panels like the floating exif panel (opened from context
/// menu) may drop frames when dragging right after scrolled past a few photos and stopped" (15 November
/// 2026). The drag lived in the markup and reached Rust once, at its release, so the gate answered "quiet"
/// 200 ms after the browse and the burst of prepared photos ran under the drag. Now the press and every
/// pressed move stamp the input clock, and the ladder parks.
///
/// (The hover legs hold by Slint's own rule as well: it calls a `moved` arm only on the touch area that
/// holds the press. They are here so that a call put somewhere a hover does reach, a `changed mouse-x` or
/// the `pointer-event` arm's move kind, fails.)
///
/// FALSIFIERS (RUN 15 November 2026 on the panel's own drag arms; since the clean-up's step 1.4 (g) they are the title
/// row's drag lead, `PanelHeader`'s `phlead` in ui/panels.slint): delete `Gesture.input();` from its `moved` arm and
/// "every move of the drag" fails; delete it from its press arm and "the press tells" fails; make the press arm call it
/// for every kind of pointer event (drop its down-and-left `if`) and the hover leg fails; delete the `on_input` line in
/// `inspection.rs` and the press leg fails first.
#[test]
fn the_floating_exif_panels_drag_tells_the_gate_from_the_press() {
    use crate::support::{GateArm, PublishGate};
    let app = boot(1600.0, 1000.0);
    panels(&app, &[(240.0, 160.0)]);
    let clock = wired(&app);
    let moved = Rc::new(Cell::new(0));
    let m = moved.clone();
    app.on_float_exif_moved(move |_, _, _| m.set(m.get() + 1));
    let p0 = probe::header_point((240.0, 160.0));

    // A hover over the header, no button down: never a gesture.
    for k in 0..3 {
        assert!(!told(&clock, || mv(&app, p0.0 + k as f32 * 5.0, p0.1)), "a hover over the header must not tell the gate (move {k})");
    }
    assert_eq!(arm(&clock, 600), GateArm::Quiet, "before the drag, 600 ms after a browse: nothing holds the burst (what the owner met)");

    // The press tells it, so the hold leads the first frame of the drag.
    assert!(told(&clock, || down(&app, p0.0, p0.1)), "the press on the header tells the gate");
    // Every move of the drag tells it again.
    for k in 1..=4 {
        let p = probe::point(p0, k as f32 * probe::MOVE_EVERY_MS as f32);
        assert!(told(&clock, || mv(&app, p.0, p.1)), "every move of the drag tells the gate (move {k})");
    }
    // …and the ladder parks: the browse 600 ms old (past its own 200 ms window), the input fresh and newer.
    let a = arm(&clock, 600);
    assert_eq!((a, a.gate()), (GateArm::Gesture, PublishGate::Park), "during the drag the burst is parked");
    // A browse that is still live keeps its own row (paced, never parked): the ladder's order is untouched.
    assert_eq!(arm(&clock, 50), GateArm::Browse);

    // The release publishes the landing and tells nothing more; the hover after it tells nothing.
    let end = probe::point(p0, 4.0 * probe::MOVE_EVERY_MS as f32);
    assert!(!told(&clock, || up(&app, end.0, end.1)), "the release itself is not a move");
    assert_eq!(moved.get(), 1, "the landing was published once");
    assert!(!told(&clock, || mv(&app, end.0 + 3.0, end.1)), "a hover after the release must not tell the gate");
}

fn exif_rows(n: usize) -> Vec<ui::ExifRow> {
    (0..n).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect()
}

/// One floating EXIF panel at (240, 160) with `n` rows: its list's rectangle, and the rows' own model (so a
/// row can change them under the mounted list, as the app does).
fn float_list(app: &ui::MainWindow, n: usize) -> ((f32, f32, f32, f32), Rc<slint::VecModel<ui::ExifRow>>) {
    let rows = Rc::new(slint::VecModel::from(exif_rows(n)));
    let p = ui::FloatExifPanel { name: "IMG_100.JPG".into(), pinned: true, x: 240.0, y: 160.0, rows: rows.clone().into() };
    app.set_float_exif(Rc::new(slint::VecModel::from(vec![p])).into());
    frame(app);
    (the_float_list(app), rows)
}

fn the_float_list(app: &ui::MainWindow) -> (f32, f32, f32, f32) {
    let panel = panel_rects(app)[0];
    let lists: Vec<(f32, f32, f32, f32)> = E::find_by_element_id(app, "ExifRowsView::exflick").map(|e| rect(&e)).collect();
    *lists.iter().find(|l| l.0 >= panel.0 && l.0 + l.2 <= panel.0 + panel.2 && l.1 >= panel.1).expect("the floating panel's list")
}

/// A hand's scroll of the EXIF list tells the gate, in the floating panel and in the docked panel's Full
/// view (one component, `ExifRowsView`): a wheel notch, a drag-scroll, and the scroll bar. Nothing else does:
/// a notch against the list's end, a notch over a list that fits, or the list's rows changing under it. That
/// last one is the app's own write: with fewer rows Slint itself moves the viewport back in bounds, and a
/// stamp there would hold work back with no hand on the app (the kind of self-write that once parked a
/// whole browse: the recentre memo's history in `main.rs`).
///
/// FALSIFIERS (RUN): delete the `flicked` arm from `exflick` (ui/panels.slint) and the wheel leg fails;
/// delete `Gesture.input();` from `MiniVBar`'s press arm (ui/widgets.slint) and the scroll bar's press leg
/// fails, from its `moved` arm and the bar's drag leg fails; add `changed viewport-y => { Gesture.input(); }`
/// to `exflick` and "the app's own write" fails.
#[test]
fn a_hands_scroll_of_the_exif_list_tells_the_gate_in_both_hosts() {
    // Short window: the floating list's budget is max(120, 420 - 44 - 100) = 276 px, 40 rows are far taller.
    let app = boot(1200.0, 420.0);
    app.set_glass_on(true); // the list's scroll bar is shown with the new glass
    let clock = wired(&app);
    let (l, rows) = float_list(&app, 40);
    let (cx, cy) = (l.0 + l.2 / 2.0, l.1 + l.3 / 2.0);
    mv(&app, cx, cy);
    flush();

    // The wheel: against the top nothing moves; down the list moves.
    assert!(!told(&clock, || wheel(&app, cx, cy, 60.0)), "a notch against the list's top moves nothing and tells nothing");
    assert!(told(&clock, || wheel(&app, cx, cy, -60.0)), "a notch that scrolls the list tells the gate");
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400)); // the notch's glide lands
    flush();

    // The app's own write. Scrolled to its end, the mounted list gets fewer rows (a panel that follows the
    // current photo, after a browse): Slint moves the viewport back in bounds by itself. No hand, no stamp.
    for _ in 0..40 {
        wheel(&app, cx, cy, -120.0);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
        flush();
    }
    let last_row_bottom = |label: &str| {
        let e = E::find_by_accessible_label(&app, label).next().unwrap_or_else(|| panic!("the row {label}"));
        e.absolute_position().y + e.size().height
    };
    let list_bottom = the_float_list(&app);
    let list_bottom = list_bottom.1 + list_bottom.3;
    assert!((last_row_bottom("Key 39") - list_bottom).abs() < 2.0, "the list is scrolled to its end");
    assert!(!told(&clock, || { slint::Model::set_row_data(&*rows, 0, ui::ExifRow { k: "Key 0".into(), v: "changed".into() }); }), "a row's value changing tells nothing");
    assert!(
        !told(&clock, || {
            rows.set_vec(exif_rows(16));
            frame(&app);
            flush();
        }),
        "fewer rows under the list are the app's own write: Slint re-clamps the viewport, and that tells nothing"
    );
    let l2 = the_float_list(&app);
    assert!((last_row_bottom("Key 15") - (l2.1 + l2.3)).abs() < 2.0, "…and Slint did move the viewport back in bounds (the write this leg is about)");
    rows.set_vec(exif_rows(40));
    frame(&app);
    flush();

    // A drag-scroll (press on the list, one move past Slint's 8 px threshold).
    assert!(
        told(&clock, || {
            down(&app, cx, cy);
            mv(&app, cx, cy - 30.0);
        }),
        "a drag-scroll of the list tells the gate"
    );
    up(&app, cx, cy - 30.0);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500)); // any flick after the release lands
    flush();

    // The scroll bar (the 8 px band right of the list): its press and its drag.
    let bar = rect(&E::find_by_element_id(&app, "ExifRowsView::exbar").next().expect("the list's scroll bar (Glass, the list overflows)"));
    let (bx, by) = (bar.0 + bar.2 / 2.0, bar.1 + bar.3 * 0.7);
    assert!(!told(&clock, || mv(&app, bx, by)), "a hover over the bar tells nothing");
    assert!(told(&clock, || down(&app, bx, by)), "a press on the scroll bar tells the gate");
    assert!(told(&clock, || mv(&app, bx, by - 20.0)), "a drag of the scroll bar tells the gate");
    assert!(!told(&clock, || up(&app, bx, by - 20.0)));

    // A list that fits has nothing to scroll: no notch tells anything.
    let (short, _) = float_list(&app, 3);
    assert!(!told(&clock, || wheel(&app, short.0 + short.2 / 2.0, short.1 + short.3 / 2.0, -60.0)), "a notch over a list that fits tells nothing");

    // The docked panel's Full view: the same component, the same answer.
    let app = boot(1400.0, 520.0);
    let clock = wired(&app);
    app.set_empty_state(false);
    open_info(&app, 2, 60);
    let d = rect(&E::find_by_element_id(&app, "ExifRowsView::exflick").next().expect("the Full view's list"));
    let (dx, dy) = (d.0 + d.2 / 2.0, d.1 + d.3 / 2.0);
    mv(&app, dx, dy);
    flush();
    assert!(!told(&clock, || wheel(&app, dx, dy, 60.0)), "docked: a notch against the top tells nothing");
    assert!(told(&clock, || wheel(&app, dx, dy, -60.0)), "docked: a notch that scrolls the list tells the gate");
}

fn tiles(n: i32) -> Vec<ui::FilmItem> {
    (0..n).map(|i| ui::FilmItem { idx: i, badge: "JPG".into(), valid: true, ..Default::default() }).collect()
}

/// Presses at (x, y), drags `(dx, dy)` away in three moves, and says how many of the moves told the gate.
fn drag_tells(app: &ui::MainWindow, clock: &Cell<std::time::Instant>, x: f32, y: f32, dx: f32, dy: f32) -> usize {
    mv(app, x, y);
    down(app, x, y);
    flush();
    let n = (1..=3).filter(|k| told(clock, || mv(app, x + dx * *k as f32 / 3.0, y + dy * *k as f32 / 3.0))).count();
    up(app, x + dx, y + dy);
    flush();
    n
}

/// Drag-to-compare (a thumbnail dragged onto the A or B half) tells the gate on every move while the drag is
/// live, from all three places it starts: a grid tile, a Review tile, and a filmstrip thumbnail dragged up.
/// A drag the app refuses (a photo is still opening) shows nothing and tells nothing. The dim layer under a
/// live drag tells it too, for the case where the tile loses the pointer.
///
/// FALSIFIERS (RUN): delete `Gesture.input();` from the grid tile's `drag-move` arm at its mount
/// (ui/main_window.slint) and the grid leg reads 0; from the filmstrip's `gesture == 2` branch and the strip
/// leg reads 1 or less; move the grid arm's call in front of `if (root.sel-dragging)` and the refused leg
/// reads above 0; delete it from the dim layer's `moved` arm and that leg reads 0.
#[test]
fn a_drag_to_compare_tells_the_gate_while_it_is_live() {
    // A grid tile.
    let app = boot(1400.0, 950.0);
    let clock = wired(&app);
    app.set_empty_state(false);
    app.set_grid_open(true);
    app.set_film_visible(true);
    app.set_grid_cols(2);
    app.set_grid_dock_w(264.0);
    app.set_grid_virtual_h(2000.0);
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(tiles(6))));
    frame(&app);
    let t = rect(&E::find_by_element_type_name(&app, "GridThumb").next().expect("a grid tile"));
    let (tx, ty) = (t.0 + t.2 / 2.0, t.1 + t.3 / 2.0);
    assert_eq!(drag_tells(&app, &clock, tx, ty, 300.0, 90.0), 3, "every move of a drag from a grid tile tells the gate");
    assert!(!app.get_sel_dragging(), "the release ended the drag");
    // Refused: a photo is opening. No ghost, no dim layer, no gesture.
    app.set_opening_photo(true);
    assert_eq!(drag_tells(&app, &clock, tx, ty, 300.0, 90.0), 0, "a drag the app refuses tells nothing");
    app.set_opening_photo(false);
    // Under the 6 px slop nothing has started.
    assert_eq!(drag_tells(&app, &clock, tx, ty, 4.0, 0.0), 0, "a press that barely moves is a click, not a drag");

    // The filmstrip: a thumbnail dragged up. The classifier is the app's own (`film_drag_classify`).
    app.on_film_classify(|dx, dy| crate::support::film_drag_classify(dx, dy, crate::support::FILM_DRAG_SLOP, 20.0).as_i32());
    app.set_film(slint::ModelRc::new(slint::VecModel::from(tiles(8))));
    app.set_film_offset_px(0.0);
    frame(&app);
    let strip = rect(&E::find_by_element_id(&app, "MainWindow::ta").next().expect("the filmstrip's touch area"));
    let (sx, sy) = (strip.0 + 128.0 * 3.0 + 60.0, strip.1 + strip.3 * 0.6);
    let n = drag_tells(&app, &clock, sx, sy, 0.0, -240.0);
    assert_eq!(n, 3, "every move of a filmstrip thumbnail dragged up to compare tells the gate");

    // The dim layer under a live drag, when the tile has lost the pointer: a press on the layer and a move
    // (Slint calls a `moved` arm only on the touch area that holds the press) tells the gate, and its
    // release ends the drag.
    app.set_sel_dragging(true);
    frame(&app);
    assert!(!told(&clock, || mv(&app, 700.0, 400.0)), "a hover over the layer tells nothing");
    assert_eq!(drag_tells(&app, &clock, 700.0, 400.0, 60.0, 0.0), 3, "a drag on the dim layer of a live drag tells the gate");
    assert!(!app.get_sel_dragging(), "the layer's release ended the drag");
    frame(&app);
    assert!(!told(&clock, || mv(&app, 720.0, 400.0)), "with no drag there is no layer and a hover tells nothing");

    // A Review tile.
    let app = boot(1400.0, 900.0);
    let clock = wired(&app);
    app.set_empty_state(false);
    app.set_sel_open(true);
    crate::review_rows_tests::show_whole_list(&app, review_rows(6));
    frame(&app);
    let t = rect(&E::find_by_element_type_name(&app, "SelTile").next().expect("a Review tile"));
    let (tx, ty) = (t.0 + t.2 / 2.0, t.1 + t.3 / 2.0);
    assert_eq!(drag_tells(&app, &clock, tx, ty, -300.0, 60.0), 3, "every move of a drag from a Review tile tells the gate");
    app.set_opening_photo(true);
    assert_eq!(drag_tells(&app, &clock, tx, ty, -300.0, 60.0), 0, "a refused drag from a Review tile tells nothing");
}

/// A/B Compare's wheel zoom tells the gate only when the zoom really changes: a notch the clamp swallows
/// (out at 1x, in at 12x) changes nothing on screen and is not a gesture, as in the single view
/// (`support::zoom_notch_target`).
///
/// FALSIFIERS (RUN): delete the `if (… != root.zoom) { Gesture.input(); }` line (ui/main_window.slint) and the
/// two "changes the zoom" legs fail; drop its `if` (call it for every notch) and the two clamped legs fail.
#[test]
fn the_compare_wheel_zoom_tells_the_gate_only_when_the_zoom_changes() {
    let app = compare_app(false);
    let clock = wired(&app);
    app.set_cmp_wheel(1); // the bar's Browse | Zoom choice on Zoom: the plain wheel zooms
    frame(&app);
    let (x, y) = (500.0, 450.0);
    mv(&app, x, y);
    flush();
    app.set_zoom(1.0);
    assert!(!told(&clock, || wheel(&app, x, y, -60.0)), "zooming out at 1x changes nothing and tells nothing");
    assert_eq!(app.get_zoom(), 1.0);
    assert!(told(&clock, || wheel(&app, x, y, 60.0)), "a notch that zooms in tells the gate");
    assert!(app.get_zoom() > 1.1);
    assert!(told(&clock, || wheel(&app, x, y, -60.0)), "a notch that zooms out tells the gate");
    app.set_zoom(12.0);
    assert!(!told(&clock, || wheel(&app, x, y, 60.0)), "zooming in at 12x changes nothing and tells nothing");
    assert_eq!(app.get_zoom(), 12.0);
    // The Compare drag (v0.8.182) tells it through the same entry.
    app.set_zoom(3.0);
    assert_eq!(drag_tells(&app, &clock, x, y, 60.0, 30.0), 3, "every move of the Compare drag tells the gate");
}

/// The grid's width divider tells the gate while it is dragged (each step re-fits the photo beside it), and
/// a hover over it does not.
///
/// FALSIFIER (RUN): delete `Gesture.input();` from the divider's `moved` arm (ui/main_window.slint) and the
/// drag leg reads 0.
#[test]
fn the_grids_divider_tells_the_gate_while_it_is_dragged() {
    let app = boot(1600.0, 900.0);
    let clock = wired(&app);
    app.set_empty_state(false);
    app.set_grid_open(true);
    app.set_grid_cols(2);
    app.set_grid_dock_w(264.0);
    frame(&app);
    let stage = rect(&E::find_by_element_id(&app, "MainWindow::stage").next().expect("the stage"));
    let (x, y) = (stage.0 + 2.0, stage.1 + stage.3 / 2.0);
    assert!(!told(&clock, || mv(&app, x, y)), "a hover over the divider tells nothing");
    assert_eq!(drag_tells(&app, &clock, x, y, 150.0, 0.0), 3, "every move of the divider's drag tells the gate");
    assert!(app.get_grid_dock_w() > 264.0, "…and the drag really widened the grid: {}", app.get_grid_dock_w());
}

/// The notifications panel lies over the photo: a hand's scroll of its list tells the gate, a notch against
/// its end does not.
///
/// FALSIFIER (RUN): delete the `flicked` arm from `notifflick` (ui/main_window.slint) and the scroll leg fails.
#[test]
fn a_scroll_of_the_notifications_list_tells_the_gate() {
    let app = boot(1400.0, 900.0);
    let clock = wired(&app);
    app.set_empty_state(false);
    let rows: Vec<ui::NotifRow> =
        (0..40).map(|i| ui::NotifRow { text: format!("Event number {i}").into(), when: "now".into(), seq: -1, jump_to: -1, ..Default::default() }).collect();
    app.set_notif_model(slint::ModelRc::new(slint::VecModel::from(rows)));
    app.set_notif_open(true);
    frame(&app);
    let l = rect(&E::find_by_element_id(&app, "MainWindow::notifflick").next().expect("the notifications list"));
    let (x, y) = (l.0 + l.2 / 2.0, l.1 + l.3 / 2.0);
    mv(&app, x, y);
    flush();
    assert!(!told(&clock, || wheel(&app, x, y, 60.0)), "a notch against the list's top tells nothing");
    assert!(told(&clock, || wheel(&app, x, y, -60.0)), "a notch that scrolls the notifications tells the gate");
}

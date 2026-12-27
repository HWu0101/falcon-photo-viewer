//! Headless pointer tests through the navigator, MainWindow and the production pan handlers.
use crate::test_rig::{boot_photo, by_id, flush, frame, hover, mid, point_click, press, release};
use crate::{inspection, ui::MainWindow, RoiZoom, RotState};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{atomic::AtomicU64, Arc};
use std::time::{Duration, Instant};

fn photo(app: &MainWindow, w: u32, h: u32) {
    app.set_photo(slint::Image::from_rgb8(slint::SharedPixelBuffer::new(w, h)));
    app.set_img_aspect(w as f32 / h as f32);
    app.set_zoom_aspect(w as f32 / h as f32);
}

fn advance(app: &MainWindow, ms: u64) {
    flush();
    frame(app);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    flush();
    frame(app);
}

fn open(zoom: f32) -> MainWindow {
    open_with_roi(zoom, &Rc::new(RoiZoom::new()))
}

fn open_with_roi(zoom: f32, roi: &Rc<RoiZoom>) -> MainWindow {
    let app = boot_photo(1200., 800.);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_raw_open(true);
    app.set_film_visible(false);
    photo(&app, 300, 200);
    let (tx, _) = std::sync::mpsc::channel();
    inspection::wire(
        &app,
        &Rc::default(),
        &Rc::new(Cell::new(Instant::now())),
        &Rc::default(),
        roi,
        &Rc::new(crate::meta::PerShotMeta::new(2)),
        &tx,
        &Arc::new(AtomicU64::new(1)),
        &Rc::default(),
        &Rc::new(RotState::new(true)),
    );
    app.set_zoom(zoom);
    app.set_zoom_panel_open(true);
    advance(&app, 200);
    app
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.05, "got {actual}, expected {expected}");
}

fn click(app: &MainWindow, id: &str) {
    let (x, y) = mid(by_id(app, id));
    point_click(app, x, y);
}

fn check_navigator_size(app: &MainWindow, width: f32, height: f32) {
    let (x, y, w, h) = by_id(app, "MainWindow::znavpanel");
    let (px, py, pw, ph) = by_id(app, "ZoomNavigator::picture");
    near(w, width + 12.);
    near(h, height + 12.);
    near(px - x, 6.);
    near(py - y, 6.);
    near(pw, width);
    near(ph, height);
    near(pw / ph, app.get_img_w() / app.get_img_h());
    if app.get_zoom_panel_mounted() {
        let popup = by_id(app, "MainWindow::zpopup");
        near(x, popup.0);
        near(y + h + 8., popup.1);
    }
}

#[test]
fn navigator_wraps_the_displayed_photo_at_the_same_area_across_zoom_and_rotation() {
    let app = open(1.);
    click(&app, "ZoomNavigator::pin");
    let popup = by_id(&app, "MainWindow::zpopup");
    for (w, h) in [(300, 200), (320, 180), (200, 200), (180, 320), (600, 100)] {
        photo(&app, w, h);
        let aspect = w as f32 / h as f32;
        let width = (186. * 124. * aspect).sqrt().min(238.);
        for zoom in [1., 3., crate::MAX_ZOOM] {
            app.set_zoom(zoom);
            advance(&app, 20);
            assert!(app.get_navigator_pinned());
            assert_eq!(by_id(&app, "MainWindow::zpopup"), popup);
            check_navigator_size(&app, width, width / aspect);
        }
    }
    // A provisional preview and the registered photo can have different aspects.
    // Follow the displayed rectangle, including a change without a new index.
    app.set_zoom_aspect(2. / 3.);
    advance(&app, 20);
    check_navigator_size(&app, 124., 186.);
}

#[test]
fn navigator_shrinks_tall_photos_above_zoom_and_hides_all_shapes_below_136px() {
    use slint::ComponentHandle;
    let app = open(1.);
    app.set_navigator_pinned(true);
    let available = || by_id(&app, "MainWindow::zpopup").1 - app.get_content_top() - 8.;
    let overhead = 800. - available();
    let resize = |room| {
        app.window().set_size(slint::LogicalSize::new(950., overhead + room));
        advance(&app, 200);
        near(available(), room);
    };
    resize(160.);
    check_navigator_size(&app, 186., 124.);
    photo(&app, 200, 300);
    advance(&app, 20);
    check_navigator_size(&app, 148. * 2. / 3., 148.);
    resize(136.);
    check_navigator_size(&app, 124. * 2. / 3., 124.);
    resize(135.);
    assert!(!app.get_navigator_mounted());
    // A shorter panorama would fit, but every photo has the same cutoff.
    photo(&app, 600, 100);
    advance(&app, 20);
    assert!(!app.get_navigator_mounted());
    resize(136.);
    check_navigator_size(&app, 238., 238. / 6.);
    photo(&app, 200, 300);
    advance(&app, 20);
    check_navigator_size(&app, 124. * 2. / 3., 124.);
    app.set_zoom_panel_open(false);
    advance(&app, 200);
    assert!(app.get_navigator_pinned());
    check_navigator_size(&app, 124., 186.);
}

#[test]
fn the_thinnest_navigators_keep_both_buttons_and_a_draggable_corner() {
    for (w, h) in [(1000, 50), (50, 1000)] {
        let app = open(crate::MAX_ZOOM);
        photo(&app, w, h);
        app.invoke_pan_start();
        app.invoke_pan_move(-1e6, 1e6);
        advance(&app, 20);
        let (x, y, width, height) = by_id(&app, "MainWindow::znavpanel");
        let (px, py, pw, ph) = by_id(&app, "ZoomNavigator::picture");
        near(pw / ph, w as f32 / h as f32);
        near(width.max(height), 250.);
        for id in ["ZoomNavigator::pin", "ZoomNavigator::close"] {
            let (bx, by, bw, bh) = by_id(&app, id);
            assert!(bx >= x && by >= y && bx + bw <= x + width && by + bh <= y + height);
        }
        let (_, top, _, button_h) = by_id(&app, "ZoomNavigator::pin");
        let (gx, gy) = (px + pw - 5., (top + button_h + 5.).max(py + 2.));
        assert!(gy < py + ph);
        let before = (app.get_pan_x(), app.get_pan_y());
        hover(&app, gx, gy);
        press(&app, gx, gy);
        assert_eq!((app.get_pan_x(), app.get_pan_y()), before);
        hover(&app, gx - 15., gy + 15.);
        release(&app, gx - 15., gy + 15.);
        assert!(if w > h { app.get_pan_x() > before.0 } else { app.get_pan_y() < before.1 });
        click(&app, "ZoomNavigator::pin");
        assert!(app.get_navigator_pinned());
        click(&app, "ZoomNavigator::close");
        assert!(!app.get_navigator_mounted());
    }
}

#[test]
fn a_whole_picture_doubles_at_the_clicked_point_up_to_the_native_limit() {
    for fit in [27.35, 100., 338., 1200., 1600., 1900.] {
        let app = open(1.);
        app.set_zoom_fit_pct(fit);
        advance(&app, 20);
        let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
        point_click(&app, x + 0.56 * w, y + 0.42 * h);
        if fit >= 1600. {
            assert!(app.get_at_fit());
            continue;
        }
        near(app.get_zoom_request_pct(), (fit * 2.).min(1600.));
        near(app.get_zoom(), (fit * 2.).min(1600.) / fit);
        near(app.get_img_x() + 0.56 * app.get_img_w(), app.get_stage_w() / 2.);
        near(app.get_img_y() + 0.42 * app.get_img_h(), app.get_stage_h() / 2.);
    }
}

#[test]
fn navigator_keeps_the_clicked_fraction_until_source_dimensions_arrive() {
    let roi = Rc::new(RoiZoom::new());
    let app = open_with_roi(1., &roi);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
    point_click(&app, x + 0.42 * w, y + 0.58 * h);
    near(app.get_zoom(), 2.);
    near(app.get_zoom_request_pct(), 0.);
    app.set_zoom_fit_pct(28.25);
    app.set_zoom_aspect(1.25);
    inspection::reflow(&app, &roi, 0, &RotState::new(true));
    near(app.get_zoom_request_pct(), 56.5);
    near(app.get_img_x() + app.get_img_w() * 0.42, app.get_stage_w() / 2.);
    near(app.get_img_y() + app.get_img_h() * 0.58, app.get_stage_h() / 2.);

    let app = open_with_roi(1., &roi);
    click(&app, "ZoomNavigator::picture");
    near(app.get_zoom(), 2.);
    app.set_zoom_fit_pct(1900.);
    inspection::reflow(&app, &roi, 0, &RotState::new(true));
    assert!(app.get_at_fit());
}

#[test]
fn navigator_below_fit_doubles_until_cropped_then_even_a_grip_click_only_pans() {
    let app = open(1.);
    app.set_zoom_fit_pct(300.);
    app.invoke_choose_zoom(4, 100);
    advance(&app, 20);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
    for expected in [200, 400] {
        point_click(&app, x + w * 0.55, y + h * 0.46);
        assert_eq!(app.get_zoom_pct(), expected);
    }
    point_click(&app, x + w * 0.45, y + h * 0.54);
    assert_eq!(app.get_zoom_pct(), 400);
    near(app.get_pan_x(), app.get_img_w() * 0.05);
    near(app.get_pan_y(), -app.get_img_h() * 0.04);

    photo(&app, 600, 100);
    advance(&app, 20);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
    // At the right edge of a panorama the close button occupies the upper part.
    point_click(&app, x + w * 0.99, y + h * 0.90);
    assert_eq!(app.get_zoom_pct(), 400);
    near(app.get_img_x() + app.get_img_w(), app.get_stage_w());
    near(app.get_pan_y(), 0.);
}

#[test]
fn navigator_ignores_margins_dragging_back_and_a_change_of_photo() {
    let app = open(1.);
    app.set_zoom_fit_pct(30.);
    app.set_navigator_pinned(true);
    advance(&app, 20);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
    point_click(&app, x - 3., y + h / 2.);
    assert!(app.get_at_fit());
    let (x, y) = (x + w * 0.43, y + h * 0.63);
    for change_photo in [false, true] {
        hover(&app, x, y);
        press(&app, x, y);
        if change_photo {
            app.set_cur_idx(1);
            advance(&app, 20);
        } else {
            hover(&app, x + 15., y);
            hover(&app, x, y);
        }
        release(&app, x, y);
        assert!(app.get_at_fit());
    }
    press(&app, x, y);
    hover(&app, x + 1., y + 2.);
    release(&app, x + 1., y + 2.);
    near(app.get_zoom(), 2.);
}

#[test]
fn close_and_the_zoom_switch_share_one_window_setting_and_leave_the_pin_alone() {
    let app = open(2.);
    let switch = "ZoomControls::navigator-switch";
    let pin = "ZoomNavigator::pin";
    let close = "ZoomNavigator::close";
    assert!(app.get_navigator_enabled());
    let (_, y, _, h) = by_id(&app, "ZoomControls::stops");
    let (_, sy, _, sh) = by_id(&app, switch);
    let (_, py, _, ph) = by_id(&app, "MainWindow::zpopup");
    assert!(sy >= y + h && sy + sh <= py + ph);
    let (px, py, pw, _) = by_id(&app, pin);
    let (cx, cy, _, _) = by_id(&app, close);
    assert!(px + pw <= cx && py == cy);
    click(&app, pin);
    app.invoke_pan_reset();
    advance(&app, 20);
    click(&app, close);
    assert!(app.get_at_fit() && app.get_navigator_pinned());
    assert!(!app.get_navigator_enabled() && !app.get_navigator_mounted());
    click(&app, switch);
    assert!(app.get_navigator_enabled() && app.get_navigator_mounted());
    click(&app, pin);
    assert!(app.get_navigator_mounted() && !app.get_navigator_pinned());
    click(&app, switch);
    assert!(!app.get_navigator_mounted());
    click(&app, switch);
    assert!(app.get_at_fit() && app.get_navigator_mounted());
    click(&app, switch);
    app.set_zoom(2.);
    advance(&app, 20);
    assert!(!app.get_navigator_mounted());
    click(&app, switch);
    assert!(app.get_navigator_mounted());
    click(&app, close);
    assert!(!app.get_navigator_enabled());
    assert!(open(2.).get_navigator_enabled());
}

#[test]
fn dragging_off_centre_keeps_the_grab_point_and_reaches_both_photo_edges() {
    for zoom in [3., crate::MAX_ZOOM] {
        let app = open(zoom);
        let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
        let (left, top, fw, fh) = by_id(&app, "ZoomNavigator::frame");
        if zoom == crate::MAX_ZOOM {
            near(fw, 36.);
            near(fh, 24.);
        } else {
            near(fw, w * app.get_stage_w() / app.get_img_w());
            near(fh, h * app.get_stage_h() / app.get_img_h());
        }
        let (gx, gy) = (left + fw * 0.25, top + fh * 0.75);
        hover(&app, gx, gy);
        press(&app, gx, gy);
        near(app.get_pan_x(), 0.);
        near(app.get_pan_y(), 0.);

        // Several moves in one drag. Each displacement is measured from the press,
        // including when the minimum frame shortens the available travel.
        let (dx, dy) = (w - fw, h - fh);
        let (sx, sy) = (app.get_img_w() - app.get_stage_w(), app.get_img_h() - app.get_stage_h());
        for (u, v) in [(0.25, -0.25), (-0.5, -0.5), (0.5, 0.5)] {
            hover(&app, gx + u * dx, gy + v * dy);
            near(app.get_pan_x(), -u * sx);
            near(app.get_pan_y(), -v * sy);
            let grip = by_id(&app, "ZoomNavigator::frame");
            near(grip.0, x + (0.5 + u) * dx);
            near(grip.1, y + (0.5 + v) * dy);
        }
        release(&app, gx + dx / 2., gy + dy / 2.);
        near(app.get_img_x() + app.get_img_w(), app.get_stage_w());
        near(app.get_img_y() + app.get_img_h(), app.get_stage_h());
    }
}

#[test]
fn the_minimum_grip_can_be_pulled_out_from_under_the_corner_buttons() {
    let app = open(crate::MAX_ZOOM);
    app.invoke_pan_start();
    app.invoke_pan_move(-1e6, 1e6);
    advance(&app, 20);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::close");
    let (x, y) = (x + w / 2., y + h + 5.);
    let before = (app.get_pan_x(), app.get_pan_y());
    hover(&app, x, y);
    press(&app, x, y);
    assert_eq!((app.get_pan_x(), app.get_pan_y()), before);
    hover(&app, x - 20., y + 20.);
    assert!(app.get_pan_x() > before.0 && app.get_pan_y() < before.1);
    hover(&app, x, y);
    release(&app, x, y);
    assert_eq!((app.get_pan_x(), app.get_pan_y()), before);
}

#[test]
fn clicking_outside_the_minimum_frame_centres_the_actual_photo_point() {
    let app = open(crate::MAX_ZOOM);
    let (x, y, w, h) = by_id(&app, "ZoomNavigator::picture");
    // A second click starts with nonzero pan and must replace it.
    for (u, v) in [(0.25, 0.75), (0.68, 0.31)] {
        point_click(&app, x + u * w, y + v * h);
        near(app.get_img_x() + u * app.get_img_w(), app.get_stage_w() / 2.);
        near(app.get_img_y() + v * app.get_img_h(), app.get_stage_h() / 2.);
        near(app.get_zoom(), crate::MAX_ZOOM);
    }
}

#[test]
fn the_map_stays_above_the_open_controls_even_at_fit_and_auto_hides_afterwards() {
    let app = open(1.);
    assert!(app.get_zoom_panel_mounted() && app.get_navigator_mounted());
    let controls = by_id(&app, "MainWindow::zcontrols");
    let popup = by_id(&app, "MainWindow::zpopup");
    assert!(popup.1 + popup.3 <= by_id(&app, "MainWindow::glpill").1);

    app.set_zoom(3.);
    advance(&app, 200);
    assert!(app.get_navigator_mounted());
    let map = by_id(&app, "MainWindow::znavpanel");
    near(popup.1 - (map.1 + map.3), 8.);
    assert_eq!(by_id(&app, "MainWindow::zcontrols"), controls);
    assert_eq!(by_id(&app, "MainWindow::zpopup"), popup);

    app.invoke_pan_reset();
    advance(&app, 200);
    assert!(app.get_navigator_mounted());
    assert_eq!(by_id(&app, "MainWindow::zcontrols"), controls);
    app.set_zoom_panel_open(false);
    advance(&app, 200);
    assert!(!app.get_navigator_mounted());

    app.set_zoom_panel_open(true);
    app.set_zoom(3.);
    advance(&app, 200);
    app.set_zoom_panel_open(false);
    advance(&app, 200);
    let lowered = by_id(&app, "MainWindow::znavpanel");
    near(by_id(&app, "MainWindow::glpill").1 - (lowered.1 + lowered.3), 8.);
    let (x, y) = mid(by_id(&app, "ZoomNavigator::picture"));
    hover(&app, x, y);
    let linger = app.get_reveal_linger_sec() as u64 * 1000;
    advance(&app, linger + 200);
    assert!(app.get_navigator_mounted() && !app.get_zoom_panel_mounted());
    hover(&app, 600., 400.);
    advance(&app, linger / 2);
    assert!(app.get_navigator_mounted());
    advance(&app, linger);
    advance(&app, 200);
    assert!(!app.get_navigator_mounted());
}

fn check_preview(app: &MainWindow) {
    use i_slint_core::{
        item_rendering::RenderImage,
        items::{ClippedImage, ImageItem},
    };
    let node = crate::glass_wire_tests::items_with_id(app, "ZoomNavigator::preview")
        .pop()
        .expect("navigator photo");
    let source = |image: std::pin::Pin<&dyn RenderImage>| image.source();
    let shown = if let Some(image) = node.downcast::<ImageItem>() {
        source(image.as_pin_ref())
    } else {
        source(node.downcast::<ClippedImage>().expect("photo image").as_pin_ref())
    };
    assert_eq!(shown, app.get_photo(), "the navigator uses the current stage picture");
}

#[test]
fn the_pin_keeps_the_map_at_fit_and_follows_the_next_photo() {
    let app = open(3.);
    let (x, y) = mid(by_id(&app, "ZoomNavigator::pin"));
    point_click(&app, x, y);
    assert!(app.get_navigator_pinned());
    near(app.get_pan_x(), 0.);
    near(app.get_pan_y(), 0.);
    hover(&app, 600., 400.);
    app.set_zoom_panel_open(false);
    app.invoke_pan_reset();
    advance(&app, app.get_reveal_linger_sec() as u64 * 1000 + 200);
    assert!(app.get_navigator_mounted() && !app.get_zoom_panel_mounted());
    app.set_photo_ready(false);
    advance(&app, 30);
    assert!(app.get_navigator_mounted(), "stay in place during the handover to the next photo");
    app.set_photo_ready(true);
    advance(&app, 30);
    check_preview(&app);

    photo(&app, 200, 300);
    advance(&app, 200);
    check_preview(&app);
    check_navigator_size(&app, 124., 186.);
    let picture = by_id(&app, "ZoomNavigator::picture");
    near(picture.2 / picture.3, 2. / 3.);
    let grip = by_id(&app, "ZoomNavigator::frame");
    near(grip.2, picture.2);
    near(grip.3, picture.3);
    let (x, y) = mid(by_id(&app, "ZoomNavigator::pin"));
    point_click(&app, x, y);
    advance(&app, 200);
    assert!(!app.get_navigator_pinned() && !app.get_navigator_mounted());
}

#[test]
fn short_windows_restore_the_pinned_map_as_soon_as_the_panel_closes() {
    use slint::ComponentHandle;
    let app = open(2.);
    app.set_navigator_pinned(true);
    app.window().set_size(slint::LogicalSize::new(950., 390.));
    advance(&app, 200);
    assert!(app.get_zoom_panel_mounted());
    assert!(!app.get_navigator_mounted(), "leave room for the controls");
    app.set_zoom_panel_open(false);
    advance(&app, 200);
    assert!(app.get_navigator_mounted() && app.get_navigator_pinned());
}

// The native press hook runs before Slint sees the press. Keep a frame between
// press and release so a change of focus cannot silently lose the target.
fn window_click(app: &MainWindow, (x, y): (f32, f32)) {
    hover(app, x, y);
    crate::frame_control::pointer_pressed(app);
    press(app, x, y);
    advance(app, 16);
    release(app, x, y);
    flush();
}

fn edit_zoom() -> MainWindow {
    let app = open(1.);
    app.set_zoom_fit_pct(35.);
    app.set_zoom_pct(35);
    app.set_zoom_pct_valid(true);
    advance(&app, 20);
    window_click(&app, mid(by_id(&app, "ZoomControls::field")));
    assert!(app.get_zoom_typing());
    app
}

#[test]
fn zoom_focus_returns_to_photo_on_a_filmstrip_click_without_applying_the_draft() {
    use crate::test_rig::key;
    use slint::platform::Key;
    let app = edit_zoom();
    let steps = Rc::new(Cell::new(0));
    let s = steps.clone();
    app.on_navigate(move |dir| s.set(s.get() + dir));
    let clicked = Rc::new(Cell::new(false));
    let c = clicked.clone();
    app.on_film_clicked(move |x, y| c.set(matches!(crate::support::film_cell_at(x, y, 0.), crate::support::FilmHit::Thumb(0))));
    app.set_film_visible(true);
    app.set_film(slint::ModelRc::new(slint::VecModel::from(vec![crate::ui::FilmItem {
        idx: 1, badge: "JPG".into(), valid: true, ..Default::default()
    }])));
    app.set_film_offset_px(0.);
    advance(&app, 20);
    key(&app, "6");
    key(&app, "4");
    key(&app, Key::RightArrow);
    assert_eq!(steps.get(), 0, "the editor owns the arrows");
    let (x, y, _, h) = by_id(&app, "MainWindow::ta");
    window_click(&app, (x + 60., y + h / 2.));
    assert!(clicked.get(), "the press still reaches the thumbnail");
    key(&app, Key::RightArrow);
    assert_eq!(steps.get(), 1, "the arrow now steps the photo");
    assert!(!app.get_zoom_typing() && app.get_zoom_panel_mounted());
    assert_eq!(app.get_zoom_pct(), 35);
    window_click(&app, mid(by_id(&app, "ZoomControls::field")));
    key(&app, "\n");
    assert_eq!(app.get_zoom_pct(), 35, "re-entering finds the applied percentage");
}

#[test]
fn zoom_focus_yields_to_the_folders_button_and_one_escape_closes_folders() {
    use crate::test_rig::{key, rect, E};
    use slint::{platform::Key, ComponentHandle};
    let app = edit_zoom();
    key(&app, "6");
    let weak = app.as_weak();
    app.on_escape_pressed(move || { crate::escape_popups_then_ask(&weak.unwrap()); });
    let folder = E::find_by_element_type_name(&app, "FolderGlyph")
        .map(|e| mid(rect(&e))).find(|&(_, y)| y < app.get_content_top()).expect("toolbar folder");
    window_click(&app, folder);
    assert!(app.get_folders_panel_mounted());
    let zoom_open = app.get_zoom_panel_open();
    key(&app, Key::Escape);
    assert!(!app.get_folders_panel_open(), "Escape closes the front panel");
    assert!(!zoom_open, "opening Folders dismissed Zoom");
    assert_eq!(app.get_zoom_pct(), 35);
}

#[test]
fn zoom_focus_keeps_an_edit_on_a_caret_click_and_yields_to_folder_search() {
    use crate::test_rig::key;
    use slint::{platform::{Key, WindowEvent}, ComponentHandle};
    let app = edit_zoom();
    key(&app, "6");
    key(&app, "4");
    hover(&app, 700., 400.);
    window_click(&app, mid(by_id(&app, "ZoomControls::field")));
    key(&app, "\n");
    assert_eq!(app.get_zoom_pct(), 64, "moving away and back did not cancel the draft");
    assert!(app.get_zoom_panel_mounted());

    // Go to folder opens the same panel, with search owning the first Escape.
    app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    key(&app, "g");
    app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    advance(&app, 20);
    key(&app, "p");
    assert_eq!(app.get_folders_find_text().as_str(), "p");
    assert!(!app.get_zoom_panel_open());
    key(&app, Key::Escape);
    assert!(app.get_folders_panel_open() && !app.get_folders_find_typing());
}

#[test]
fn presets_direct_entry_slider_and_fit_share_the_same_zoom() {
    use crate::test_rig::key;
    let app = open(1.);
    app.set_zoom_fit_pct(35.);
    app.set_zoom_pct(35);
    app.set_zoom_pct_valid(true);
    advance(&app, 20);
    let (x, y, w, h) = by_id(&app, "ZoomControls::stops");
    for (i, pct) in [25, 50, 100, 200, 400].into_iter().enumerate() {
        point_click(&app, x + (i as f32 + 0.5) * w / 5., y + h / 2.);
        assert_eq!((app.get_zoom_mode(), app.get_zoom_pct()), (4, pct));
        assert!(app.get_zoom_panel_mounted());
    }
    let (x, y, w, h) = by_id(&app, "ZoomControls::field");
    point_click(&app, x + w / 2., y + h / 2.);
    assert!(app.get_zoom_typing());
    for k in ["6", "4", "\n"] { key(&app, k); }
    assert_eq!(app.get_zoom_pct(), 64);
    assert!(!app.get_zoom_typing());
    let (x, y, w, h) = by_id(&app, "ZoomControls::slider");
    press(&app, x + 13., y + h / 2.);
    assert_eq!(app.get_zoom_pct(), 1);
    hover(&app, x + w - 13., y + h / 2.);
    release(&app, x + w - 13., y + h / 2.);
    assert_eq!(app.get_zoom_pct(), 1600);
    let (x, y, _, h) = by_id(&app, "MainWindow::lpzoom");
    point_click(&app, x + 10., y + h / 2.);
    assert_eq!((app.get_zoom_mode(), app.get_zoom()), (0, 1.));
    assert!(!app.get_zoom_panel_open());
}

#[test]
fn a_small_photo_has_room_for_the_chinese_fit_label_above_one_hundred_percent() {
    let app = open(1.);
    slint::select_bundled_translation("zh-CN").unwrap();
    app.set_zoom_fit_pct(338.);
    advance(&app, 30);
    let (native, _, nw, _) = by_id(&app, "ZoomControls::native");
    let (fit, _, fw, _) = by_id(&app, "ZoomControls::fit-label");
    let (high, _, _, _) = by_id(&app, "ZoomControls::high");
    assert!(native + nw + 3. <= fit && fit + fw + 3. <= high, "100% at {native} + {nw}, Fit at {fit} + {fw}, 1600% at {high}");
    slint::select_bundled_translation("en").unwrap();
}

#[test]
fn zoom_number_is_a_centred_native_toggle_and_only_the_arrow_opens_controls() {
    for fit in [29, 100, 180] {
        let app = open(1.);
        app.set_zoom_panel_open(false);
        app.set_zoom_fit_pct(fit as f32);
        app.set_zoom_pct(fit);
        app.set_zoom_pct_valid(true);
        advance(&app, 150);
        let number = || {
            let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
            point_click(&app, x + (w - 30.) / 2., y + h / 2.);
        };
        for _ in 0..2 {
            number();
            assert_eq!((app.get_zoom_mode(), app.get_zoom_pct()), (4, 100), "from Fit at {fit}%");
            near(app.get_zoom(), 100. / fit as f32);
            assert!(!app.get_zoom_panel_open());
            number();
            assert!(app.get_at_fit() && !app.get_zoom_panel_open());
            assert_eq!(app.get_zoom_pct(), fit);
        }
        let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
        point_click(&app, x + w - 15., y + h / 2.);
        assert!(app.get_zoom_panel_mounted() && app.get_at_fit());
        number();
        assert!(!app.get_zoom_panel_open());
        assert_eq!((app.get_zoom_mode(), app.get_zoom_pct()), (4, 100));
    }
}

#[test]
fn zoom_hover_keeps_the_navigator_across_the_gap_then_fades_after_leaving() {
    for motion in [true, false] {
        let app = open(1.);
        app.set_zoom_panel_open(false);
        app.set_motion_ui(motion);
        if !motion { app.set_reveal_linger_sec(1); }
        advance(&app, 200);
        let linger = app.get_reveal_linger_sec() as u64 * 1000;
        let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
        hover(&app, x - 5., y + h / 2.);
        assert!(!app.get_navigator_mounted());
        hover(&app, x + 8., y + h / 2.);
        assert!(app.get_navigator_mounted(), "hover the number at Fit");
        advance(&app, linger + 200);
        assert!(app.get_navigator_mounted() && !app.get_zoom_panel_open() && app.get_at_fit());
        let (_, top, _, _) = by_id(&app, "MainWindow::glpill");
        hover(&app, x + 8., top - 4.);
        advance(&app, linger / 2);
        let (mx, my) = mid(by_id(&app, "ZoomNavigator::picture"));
        hover(&app, mx, my);
        advance(&app, linger + 200);
        assert!(app.get_navigator_hot() && app.get_navigator_mounted());
        hover(&app, 600., 300.);
        advance(&app, linger - 20);
        assert!(app.get_navigator_mounted());
        // Read the same opacity the renderer samples before the timer expires.
        let alpha = || crate::test_rig::find(&app, "MainWindow::znavpanel").first().unwrap().computed_opacity();
        near(alpha(), 1.);
        advance(&app, 21);
        if motion {
            assert!(app.get_navigator_mounted(), "keep the preview mounted during the fade");
            advance(&app, 50);
            assert!(alpha() > 0. && alpha() < 1., "fading: {}", alpha());
            advance(&app, 100);
        }
        assert!(!app.get_navigator_mounted());
        hover(&app, x + w - 8., y + h / 2.);
        assert!(app.get_navigator_mounted() && !app.get_zoom_panel_open() && app.get_at_fit());
        click(&app, "ZoomNavigator::close");
        hover(&app, x + 8., y + h / 2.);
        assert!(!app.get_navigator_enabled() && !app.get_navigator_mounted());
    }
}

#[test]
fn closing_zoom_at_fit_keeps_only_a_live_hover() {
    use crate::test_rig::key;
    use slint::platform::Key;
    for target in ["escape", "outside", "arrow", "preview"] {
        let app = open(1.);
        app.set_zoom_panel_open(false);
        advance(&app, 200);
        let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
        window_click(&app, (x + w - 8., y + h / 2.));
        assert!(app.get_zoom_panel_mounted() && app.get_navigator_mounted());
        if target == "outside" {
            window_click(&app, (600., 300.));
        } else {
            if target == "preview" {
                let (mx, my) = mid(by_id(&app, "ZoomNavigator::picture"));
                hover(&app, mx, my);
            } else if target == "escape" {
                hover(&app, 600., 300.);
            }
            key(&app, Key::Escape);
        }
        assert!(app.get_at_fit() && !app.get_zoom_panel_mounted(), "{target}");
        assert_eq!(app.get_navigator_mounted(), matches!(target, "arrow" | "preview"), "{target}");
    }
}

#[test]
fn fullscreen_controls_can_time_out_without_moving_or_cutting_short_the_hover_preview() {
    for glass in [true, false] {
        let app = open(1.);
        app.set_zoom_panel_open(false);
        app.set_glass_on(glass);
        app.set_raw_min(false);
        app.set_immersive(true);
        advance(&app, 200);
        app.set_motion_ui(true);
        let (chip, raw, info) = (Cell::new(0), Cell::new(0), Cell::new(0));
        let tick = || crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
        hover(&app, 10., 790.);
        tick();
        advance(&app, 250);
        let (x, y) = mid(by_id(&app, if glass { "MainWindow::fszoom" } else { "MainWindow::fbadge" }));
        hover(&app, x, y);
        tick();
        let map = by_id(&app, "MainWindow::znavpanel");
        let alpha = || crate::test_rig::find(&app, "MainWindow::znavpanel").first().unwrap().computed_opacity();
        near(alpha(), 1.);
        hover(&app, 600., 300.);
        for _ in 0..crate::operation_notices::reveal_arm(&app) { tick(); }
        advance(&app, app.get_reveal_linger_sec() as u64 * 1000 - 20);
        assert!(!app.get_fs_line_shown() && !app.get_raw_revealed());
        assert_eq!(by_id(&app, "MainWindow::znavpanel"), map);
        advance(&app, 21);
        advance(&app, 50);
        assert_eq!(by_id(&app, "MainWindow::znavpanel"), map);
        assert!(alpha() > 0. && alpha() < 1., "fading: {}", alpha());
        advance(&app, 100);
        assert!(!app.get_navigator_mounted());
    }
}

#[test]
fn zoom_hover_follows_the_active_readout_and_forgets_a_removed_one() {
    for id in ["MainWindow::lpzoom", "MainWindow::fbadge", "MainWindow::fszoom"] {
        let app = open(0.5);
        app.set_zoom_panel_open(false);
        app.set_glass_pills(id != "MainWindow::fbadge");
        app.set_raw_min(false);
        app.set_immersive(id == "MainWindow::fszoom");
        app.set_chip_revealed(true);
        advance(&app, 200);
        let (x, y, w, h) = by_id(&app, id);
        hover(&app, x + w - 8., y + h / 2.);
        assert!(app.get_navigator_mounted() && !app.get_zoom_panel_open(), "{id}");
        near(app.get_zoom(), 0.5);
        app.set_compare(true);
        advance(&app, 200);
        assert!(!app.get_navigator_mounted());
        hover(&app, 600., 300.);
        app.set_compare(false);
        advance(&app, 200);
        assert!(!app.get_navigator_mounted(), "stale hover from {id}");
    }
}

#[test]
fn zoom_arrow_and_number_light_their_own_part() {
    let app = open(1.);
    app.set_zoom_panel_open(false);
    advance(&app, 140);
    let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
    let part = |id| crate::test_rig::find(&app, id).into_iter()
        .map(|e| crate::test_rig::rect(&e))
        .find(|r| (r.1 - y).abs() < 0.1 && (r.3 - h).abs() < 0.1);
    for arrow in [false, true, false] {
        hover(&app, if arrow { x + w - 2. } else { x + 8. }, y + h / 2.);
        advance(&app, 125);
        let bright = part("TbPart::bright").expect("bright half");
        let quiet = part("TbPart::quiet").expect("quiet half");
        let (number, chevron) = if arrow { (quiet, bright) } else { (bright, quiet) };
        near(number.0, x);
        near(number.2, w - 30.);
        near(chevron.0, number.0 + number.2);
        near(chevron.2, 30.);
    }
    hover(&app, 600., 300.);
    assert!(part("TbPart::bright").is_none() && part("TbPart::quiet").is_none());
}

#[test]
fn zoom_panel_fades_in_without_moving_and_respects_reduced_motion() {
    for motion in [true, false] {
        let app = open(1.);
        app.set_motion_ui(motion);
        app.set_zoom_panel_open(false);
        advance(&app, 200);
        let (x, y, w, h) = by_id(&app, "MainWindow::lpzoom");
        let alpha = || crate::test_rig::find(&app, "MainWindow::zpopup").first().unwrap().computed_opacity();
        for _ in 0..2 {
            point_click(&app, x + w - 15., y + h / 2.);
            let bounds = by_id(&app, "MainWindow::zpopup");
            let _ = alpha();
            advance(&app, 35);
            if motion {
                assert!(alpha() > 0. && alpha() < 1., "in progress: {}", alpha());
            } else {
                near(alpha(), 1.);
            }
            advance(&app, 85);
            near(alpha(), 1.);
            assert_eq!(bounds, by_id(&app, "MainWindow::zpopup"));
            point_click(&app, x + w - 15., y + h / 2.);
            assert!(!app.get_zoom_panel_mounted());
            advance(&app, 10);
        }
    }
}

#[test]
fn zoom_split_keeps_text_padding_and_equal_arrow_insets() {
    let app = open(1.);
    app.set_zoom_panel_open(false);
    app.set_zoom_pct_valid(true);
    for (mode, zoom, pct, sharp) in [(0, 1., 29, false), (0, 1., 339, false), (4, 1.2, 64, false),
            (4, 3., 100, false), (4, 3., 100, true), (4, 8., 1600, true)] {
        app.set_zoom_mode(mode);
        app.set_zoom(zoom);
        app.set_zoom_pct(pct);
        app.set_detail_live(sharp);
        advance(&app, 150);
        let (x, _, width, _) = by_id(&app, "MainWindow::lpzoom");
        let split = x + width - 30.;
        let (gx, _, gw, _) = by_id(&app, "ZoomReadout::chevron");
        near(gx - split, x + width - gx - gw);
        near(gx - split, 8.);
        let (ux, _, uw, _) = by_id(&app, "FocusBadge::fbunit");
        let space = split - (ux + uw);
        assert!(space >= 7.49, "insufficient space before the arrow at {pct}%: {space}px");
        if mode == 0 || pct == 100 { near(space, 8.); }
        if mode == 4 && pct != 100 {
            near(by_id(&app, "FocusBadge::fbpct").0 - x, 8.);
        }
    }
}

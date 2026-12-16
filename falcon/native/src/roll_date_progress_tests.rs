//! Date-note and view-input rows through the real headless roll controller.
use super::*;
use crate::roll_thumbs::DateWork;

fn in_timeline(app: &ui::MainWindow, view: &mut RollView) -> Arc<RollSnapshot> {
    app.set_roll_timeline(true); view.request_cut(app);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.frame(app, Some(Path::new("R")));
        let snapshot = view.session.as_ref().unwrap().shown.as_ref().unwrap();
        if matches!(snapshot.cut, Cut::Timeline(_)) { return snapshot.clone(); }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

/// Falsifiers: send every tick, use the full tree rather than visible photo ranks,
/// consider a programmatic replacement a gesture, or never send the transition to rest.
#[test]
fn b42_view_reports_visible_ranks_once_then_motion_and_rest_with_supplied_clock() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["shoot".into()], 200, None);
    let mut view = view_over(&app, &tree);
    library(&app, true); until(&app, &mut view, 200, true);
    let folder = view.session.as_ref().unwrap().shown.as_ref().unwrap().clone();
    let snapshot = in_timeline(&app, &mut view);
    let start = Instant::now();
    let mut dates = dates::Dates::new(start);
    let (pos, height) = (100.0, 200.0);
    let rows = snapshot.layout.rows_in(pos..pos + height);
    let ranks = rows.first().unwrap().ranks.start..rows.last().unwrap().ranks.end;
    assert!(ranks.end < 200);
    assert_eq!(dates.view(&snapshot, pos, height, false, start), Some((ranks.clone(), true)));
    assert_eq!(dates.view(&snapshot, pos, height, false, start), None);
    assert_eq!(dates.view(&snapshot, pos, height, true, start), Some((ranks.clone(), false)));
    assert_eq!(dates.view(&snapshot, pos, height, false, start + Duration::from_millis(199)), None);
    assert_eq!(dates.view(&snapshot, pos, height, false, start + Duration::from_millis(200)), Some((ranks, true)));
    assert_eq!(dates.view(&snapshot, pos, height, false, start + Duration::from_millis(500)), None);
    assert_eq!(dates.view(&folder, pos, height, false, start + Duration::from_secs(1)), None);
    assert!(dates.view(&snapshot, pos, height, false, start + Duration::from_secs(1)).is_some(), "Folder clears the last report for re-entry");
}

/// Falsifier: rely on next frame's band-y comparison for a key move; key has already
/// written that value to the session, so the new range would be reported as resting.
#[test]
fn b42_key_scroll_stamps_motion_before_updating_the_sessions_scroll_position() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["shoot".into()], 200, None);
    let mut view = view_over(&app, &tree);
    library(&app, true); until(&app, &mut view, 200, true);
    in_timeline(&app, &mut view);
    let before = Instant::now();
    view.key(&app, roll_keys::Key::End);
    let pos = view.pos(&app) - TOP_PAD;
    let height = f64::from(app.get_roll_view_h()) - BAR_REACH;
    assert!(pos > 0.0, "the key actually scrolls");
    let s = view.session.as_mut().unwrap();
    assert_eq!(s.band_y, app.get_roll_band_y(), "next frame will not see stepped");
    let snapshot = s.shown.as_ref().unwrap().clone();
    let (_, resting) = s.dates.view(&snapshot, pos, height, false, before).unwrap();
    assert!(!resting, "key movement is still moving even without stepped");
    let (_, resting) = s.dates.view(&snapshot, pos, height, false, before + Duration::from_secs(60)).unwrap();
    assert!(resting, "supplied clock settles without waiting");
}

/// Falsifiers: wait for the worker before setting the note, let a superseded request
/// leave it set, use discovery as read activity, or raise it on fully remembered dates.
#[test]
fn b42_window_note_and_reading_line_follow_requested_side_and_real_work() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["shoot".into()], 200, None);
    let mut view = view_over(&app, &tree);
    library(&app, true); until(&app, &mut view, 200, true);
    assert!(!app.get_roll_putting_dates_in_order());
    assert!(!app.get_roll_date_progress_on());
    app.set_roll_timeline(true); view.request_cut(&app);
    assert!(app.get_roll_putting_dates_in_order(), "immediate click-to-publication bridge");
    assert!(!app.get_roll_date_progress_on(), "no activity supplied; discovery is insufficient");
    let start = Instant::now();
    view.session.as_mut().unwrap().dates.accept(DateWork { active: true, reads: 0 }, start);
    view.request_cut(&app);
    assert!(app.get_roll_date_progress_on());
    assert_eq!(app.get_roll_date_progress_text().as_str(), "Reading dates: 0 of 200");
    app.set_roll_timeline(false); view.request_cut(&app);
    assert!(!app.get_roll_putting_dates_in_order());
    assert!(!app.get_roll_date_progress_on());
    assert!(app.get_roll_date_progress_text().is_empty());
    let keys = view.session.as_ref().unwrap().shown.as_ref().unwrap().order.photos.clone();
    view.session.as_ref().unwrap().model.dates(keys.iter().map(|&key| (key, DateSlot::Known(100), 0)).collect());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.frame(&app, Some(Path::new("R")));
        if view.session.as_ref().unwrap().shown.as_ref().unwrap().date_progress.read == 200 { break; }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    app.set_roll_timeline(true); view.request_cut(&app);
    assert!(!app.get_roll_putting_dates_in_order(), "known dates never raise a pending note");
    assert!(!app.get_roll_date_progress_on());
    view.leave(&app);
    assert!(!app.get_roll_putting_dates_in_order() && !app.get_roll_date_progress_on());
    assert!(app.get_roll_date_progress_text().is_empty() && app.get_roll_date_cloud_text().is_empty());
}

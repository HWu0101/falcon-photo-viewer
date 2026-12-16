use super::*;
use crate::support::{self, Settings};
use slint::Model;
use std::cell::RefCell;

fn settings(app: &ui::MainWindow) -> Settings {
    support::build_settings(
        app, true, true, &Default::default(), "", "", &[], &[], "name.asc", &[], &[],
        &Default::default(), false, support::INFO_VIEW_STANDARD,
    )
}

/// The generated tree has a hidden folder with two photos. A second frame sees the same snapshot.
fn walk(app: &ui::MainWindow, root: &str) -> Vec<NotifEntry> {
    let tree = Arc::new(filter::FirstHidden(Tree::new(vec!["hidden".into()], 2, None)));
    let mut view = RollView::with(app, Box::new(move |root, width, size| {
        RollModel::start(tree.clone(), root, app_walk_config(), width, size)
    }), None);
    let mut notices = Vec::new();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        notices.extend(view.frame(app, Some(Path::new(root))));
        if view.session.as_ref().and_then(|s| s.shown.as_ref()).is_some_and(|s| s.progress == Progress::Finished) {
            notices.extend(view.frame(app, Some(Path::new(root))));
            return notices;
        }
        assert!(Instant::now() < end, "the walk completes");
        std::thread::yield_now();
    }
}

#[test]
fn helper_notice_enters_the_log_once_and_reaches_saved_settings() {
    let app = boot(1280.0, 800.0);
    library(&app, true);
    let pending = RefCell::new(walk(&app, "first"));
    assert_eq!(pending.borrow().len(), 1);
    // Handoff 40, row 3: removing `with_open_settings` from `helper_notice_entry` fails here and
    // at the toast and saved-row checks below. Both surfaces use the display-profile notice's
    // existing action; it opens Settings plainly, with no section target.
    assert_eq!(pending.borrow()[0].panel_button, Some(crate::operation_notices::PanelButton::OpenSettings), "the helper notice carries Open Settings");
    let log = RefCell::default();
    let left = Cell::default();
    let model = slint::VecModel::<ui::NotifRow>::default();
    crate::operation_notices::step_notifs(
        &app, Instant::now(), &Default::default(), &Default::default(), &Default::default(),
        &pending, &log, &Default::default(), &left, &Default::default(), &model,
        &Default::default(), &Default::default(), &Default::default(), &Default::default(),
        &Default::default(), &|| None,
    );
    let words = "Showing 1 helper or system folder (2 photos). To leave them out: Settings › Library";
    assert_eq!(log.borrow().len(), 1);
    assert_eq!(log.borrow()[0].text, words);
    assert_eq!(app.get_toast_text().as_str(), words);
    assert!(app.get_toast_settings(), "the hovered toast offers the reference's Open Settings action");
    assert!(model.row_data(0).expect("the saved notification row").open_settings,
        "the notification log keeps the same Open Settings action");
    assert_eq!((app.get_notif_unread(), app.get_toast_kind(), left.get()), (1, 0, 5000));

    static SAVES: support::SettingsSaves = support::SettingsSaves::new();
    let folder = std::env::temp_dir().join(format!("falcon-helper-notice-{}", std::process::id()));
    support::save_settings_with(&SAVES, None, Some(&folder), &settings(&app), &Default::default());
    let file = folder.join("settings.json");
    let saved: Settings = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(folder).unwrap();
    assert!(saved.roll_helper_notice_shown);
    assert!(walk(&app, "second").is_empty());

    let reopened = boot(1280.0, 800.0);
    crate::apply_library_settings(&reopened, &support::normalize_loaded_settings(saved));
    reopened.set_library_view(true);
    flush();
    assert!(walk(&reopened, "third").is_empty());
}

#[test]
fn helper_notice_words_cover_each_count_and_singular() {
    for (folders, photos, expected) in [
        (2, 3, "Showing 2 helper or system folders (3 photos)"),
        (1, 1, "Showing 1 helper or system folder (1 photo)"),
        (2, 0, "Showing 2 helper or system folders"),
        (1, 0, "Showing 1 helper or system folder"),
        (0, 2, "Showing 2 system or hidden photos"),
        (0, 1, "Showing 1 system or hidden photo"),
    ] {
        let words = helper_notice(Progress::Finished, HelperExclusions { folders, photos }, false, false);
        assert_eq!(words.unwrap(), format!("{expected}. To leave them out: Settings › Library"));
    }
}

#[test]
fn helper_notice_mark_defaults_to_false_for_an_older_settings_file() {
    let old = support::normalize_loaded_settings(serde_json::from_str(r#"{"roll_hide_helpers":true}"#).unwrap());
    assert!(old.roll_hide_helpers);
    assert!(!old.roll_helper_notice_shown);
}

fn quiet(progress: Progress, folders: usize, photos: usize, hide: bool, shown: bool) {
    let app = boot(1280.0, 800.0);
    app.set_roll_helper_notice_shown(shown);
    app.set_roll_hide_helpers(hide);
    let entry = helper_notice_entry(&app, progress, HelperExclusions { folders, photos }, app.get_roll_hide_helpers());
    assert!(entry.is_none(), "the snapshot produces no notification");
    assert_eq!(app.get_roll_helper_notice_shown(), shown);
}

#[test]
fn helper_notice_stays_quiet_with_a_saved_mark() {
    quiet(Progress::Finished, 1, 1, false, true);
}

#[test]
fn helper_notice_stays_available_when_the_option_is_on() {
    quiet(Progress::Finished, 1, 1, true, false);
}

#[test]
fn helper_notice_stays_available_for_an_empty_count() {
    quiet(Progress::Finished, 0, 0, false, false);
}

#[test]
fn helper_notice_waits_while_the_walk_runs() {
    quiet(Progress::Walking, 1, 1, false, false);
}

#[test]
fn helper_notice_stays_available_after_a_stopped_walk() {
    quiet(Progress::StoppedNotAnswering, 1, 1, false, false);
}

#[test]
fn helper_notice_stays_available_after_a_cancelled_walk() {
    quiet(Progress::Cancelled, 1, 1, false, false);
}

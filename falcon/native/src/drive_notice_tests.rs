//! The "drive disconnected" notification (`operation_notices.rs`, the owner, 30 November 2026: "nobody pulls out a
//! drive or a card for no reason, unless they have a very bad cable or usb port, and in the latter case a notification
//! should be sufficient to remind the user"): each queued departure becomes one ordinary logged notification, a card
//! and a row in the bell's list, information. A child module of `operation_notices`. Each row names the edit that
//! makes it fail.

use super::*;
use std::path::PathBuf;

/// A drive's root as the platform writes it, and the name the title bar's folder row gives it.
fn a_drive() -> (PathBuf, &'static str) {
    if cfg!(windows) { (PathBuf::from("E:\\"), "E:") } else { (PathBuf::from("/Volumes/CARD"), "CARD") }
}

/// FALSIFIERS: `present` mapping to `NotifEntry::warn` ("information"); `drive_name` returning `root.display()`
/// ("named as the folder row names it"); `present` folding the requests into one entry ("one each").
#[test]
fn each_departure_is_one_information_notification_naming_its_drive() {
    let (root, name) = a_drive();
    let now = Instant::now();
    let entries = present(vec![NoticeRequest::VolumeDeparted(root.clone()), NoticeRequest::VolumeDeparted(root)], now);
    assert_eq!(entries.len(), 2, "one each");
    for e in &entries {
        assert_eq!(e.text, format!("Drive disconnected: {name}"), "named as the folder row names it");
        assert_eq!(e.kind, 0, "information");
        assert!(e.panel_button.is_none() && !e.undoable && e.jump_to < 0 && !e.recover && e.reveal_path.is_empty(), "no button");
    }
    assert!(present(Vec::new(), now).is_empty());
}

/// What the tick does with them: the card (information, the usual 5 s) and the row in the bell's list.
/// FALSIFIER: `present` attaching `.with_open_settings()` ("no pill on the card"); mapping to `NotifEntry::warn` (the
/// card's dot and time: "the grey dot").
#[test]
fn the_tick_shows_it_as_a_card_and_a_row() {
    use slint::Model;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    let app = crate::test_rig::bare();
    let (root, name) = a_drive();
    let now = Instant::now();
    let pending = RefCell::new(present(vec![NoticeRequest::VolumeDeparted(root)], now));
    let log: RefCell<VecDeque<NotifEntry>> = RefCell::new(VecDeque::new());
    let (unread, left, refresh, counted) = (Cell::new(0i32), Cell::new(0i32), Cell::new(0u32), Cell::new(false));
    let model = slint::VecModel::<NotifRow>::default();
    step_notifs(
        &app, now, &RefCell::new(String::new()), &RefCell::new(String::new()),
        &Mutex::<Option<crate::support::OpResult>>::new(None), &pending, &log, &unread, &left, &refresh, &model,
        &std::sync::atomic::AtomicBool::new(false), &RefCell::new(String::new()), &counted, &Cell::new(None),
        &RefCell::new(crate::support::FileHistory::default()), &|| None,
    );
    let words = format!("Drive disconnected: {name}");
    assert!(app.get_toast_show());
    assert_eq!(app.get_toast_text().as_str(), words);
    assert_eq!((app.get_toast_kind(), left.get()), (0, 5_000), "the grey dot, the usual time");
    assert!(!app.get_toast_settings() && !app.get_toast_folders(), "no pill on the card");
    assert_eq!(model.row_count(), 1, "a row in the bell's list");
    let row = model.row_data(0).expect("the row");
    assert_eq!((row.text.as_str(), row.kind), (words.as_str(), 0));
    assert_eq!(unread.get(), 1, "the bell counts it");
}

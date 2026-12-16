//! The end-of-folder notice (`roll_events.rs`, the owner, 18 November 2026: "show the user a notification like this is
//! the end of this folder ... showing max once per session", "add the button too"): a step past the list's last photo
//! raises the app's short card with [`END_WORDS`] and the pill "Open Folders panel", once a run, where it can be seen.
//! A child module of `roll_events`: the real `tick`, its once-per-run cell and the window's real card and pill. Each
//! row names the edit that makes it fail.

use super::*;
use crate::test_rig::{bare, boot, click, flush, mid, rect};
use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;
use std::cell::RefCell;

/// The notification's two cells, as the tick hands them over (`counts_unread` starts as a counted card's would).
fn cells() -> (Cell<bool>, Cell<i32>) {
    (Cell::new(true), Cell::new(123))
}

/// FALSIFIERS: `tick` passing a closure that writes nothing (`|| false`): "the card says the end"; `show_button_toast`
/// without its `set_toast_folders` line in `write_toast_card`: "its pill"; without the `toast_left` line: "its time";
/// without `clear_bulk_ask`: "the question goes"; `tick_with_end_card` without `shown.set(true)`: "once a run".
#[test]
fn a_step_past_the_end_writes_the_card_with_its_pill_once_a_run() {
    let app = bare();
    let (counted, left) = cells();
    app.set_toast_text("an older card".into());
    app.set_toast_settings(true);
    app.set_toast_restore(true);
    app.set_toast_jump(4);
    app.set_toast_bulk_ask(true);
    app.set_toast_mode_ask(1);
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert_eq!(app.get_toast_text().as_str(), END_WORDS, "the card says the end");
    assert!(app.get_toast_show() && app.get_toast_folders(), "its pill");
    assert!(!app.get_toast_settings() && !app.get_toast_restore() && app.get_toast_jump() < 0, "no other pill stays");
    assert_eq!(app.get_toast_kind(), 0, "an information card");
    assert_eq!(left.get(), NOTICE_MS, "its time on screen is the sibling notices'");
    assert!(!counted.get(), "a short card: its × takes nothing off the bell's count");
    assert!(!app.get_toast_bulk_ask() && app.get_toast_mode_ask() == 0, "a pending question goes");

    // Once a run: a later end, also after a visit to the Library, writes nothing.
    app.set_toast_text("a later card".into());
    app.set_toast_folders(false);
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    app.set_library_view(true);
    tick(&app, vec![], &counted, &left);
    app.set_library_view(false);
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert_eq!(app.get_toast_text().as_str(), "a later card", "once a run");
    assert!(!app.get_toast_folders());
}

/// FALSIFIER: `show_button_toast` without its `get_notif_open` return: the card is written under the open panel and
/// the request is spent ("the panel covers the card").
#[test]
fn while_the_bell_s_panel_is_open_the_request_waits_for_a_later_end() {
    let app = bare();
    let (counted, left) = cells();
    app.set_toast_text("an older card".into());
    app.set_notif_open(true);
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert_eq!(app.get_toast_text().as_str(), "an older card", "the panel covers the card: nothing is written");
    assert!(!app.get_toast_folders());
    assert_eq!(left.get(), 123);
    app.set_notif_open(false);
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert_eq!(app.get_toast_text().as_str(), END_WORDS, "the next end, with the panel closed, shows it");
}

/// FALSIFIER: the logged raiser in `step_notifs` without its `set_toast_folders` line ("a later card has no Folders
/// pill"); `show_transient_toast` passing `Some(PanelButton::OpenFolders)` ("a short notice clears it").
#[test]
fn every_later_card_takes_the_folders_pill_away() {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Instant;
    let app = bare();
    let (counted, left) = cells();
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert!(app.get_toast_folders());
    crate::show_transient_toast(&app, &counted, &left, "a short notice", 5_000);
    assert!(!app.get_toast_folders(), "a short notice clears it");

    app.set_toast_folders(true);
    let now = Instant::now();
    let pending = RefCell::new(vec![crate::tick::NotifEntry::info("Moved 3 files", now)]);
    let log: RefCell<VecDeque<crate::tick::NotifEntry>> = RefCell::new(VecDeque::new());
    let (unread, refresh) = (Cell::new(0i32), Cell::new(0u32));
    crate::operation_notices::step_notifs(
        &app, now, &RefCell::new(String::new()), &RefCell::new(String::new()),
        &Mutex::<Option<crate::support::OpResult>>::new(None), &pending, &log, &unread, &left, &refresh,
        &slint::VecModel::<crate::ui::NotifRow>::default(), &std::sync::atomic::AtomicBool::new(false),
        &RefCell::new(String::new()), &counted, &Cell::new(None),
        &RefCell::new(crate::support::FileHistory::default()), &|| None,
    );
    assert_eq!(app.get_toast_text().as_str(), "Moved 3 files");
    assert!(!app.get_toast_folders(), "a later card has no Folders pill");
}

/// The pill on the real card: pressed, the Folders panel opens as the folder menu's row opens it (Settings and the
/// Review panel close) and the card goes; not there in immersive, there in A/B Compare (the panel shows there).
/// FALSIFIERS: the pill's `clicked` without `root.open-folders-panel()` ("the panel opens"); without
/// `root.dismiss-toast()` ("the card goes"); its `if` without `!root.immersive` ("not in immersive"); its `if` with
/// `!root.compare` ("in A/B Compare too").
#[test]
fn the_pill_opens_the_folders_panel_and_dismisses_the_card() {
    let app = boot(1200.0, 800.0);
    let dismissed = std::rc::Rc::new(Cell::new(false));
    {
        let (d, w) = (dismissed.clone(), app.as_weak());
        app.on_dismiss_toast(move || {
            d.set(true);
            if let Some(a) = w.upgrade() {
                a.set_toast_show(false);
            }
        });
    }
    let pill = |app: &crate::ui::MainWindow| {
        E::find_by_element_type_name(app, "PillBtn").find(|e| {
            e.query_descendants().match_type_name("Text").find_first().is_some_and(|t| t.accessible_label().is_some_and(|l| l == "Open Folders panel"))
        })
    };
    let raise = |app: &crate::ui::MainWindow| {
        app.set_toast_text(END_WORDS.into());
        app.set_toast_folders(true);
        app.set_toast_show(true);
        flush();
    };
    raise(&app);
    app.set_immersive(true);
    flush();
    assert!(pill(&app).is_none(), "not in immersive");
    app.set_immersive(false);
    app.set_compare(true);
    flush();
    assert!(pill(&app).is_some(), "in A/B Compare too");
    app.set_compare(false);
    flush();

    app.set_settings_open(true);
    flush();
    raise(&app);
    let e = pill(&app).expect("the pill is on the card");
    let (x, y) = mid(rect(&e));
    click(&app, x, y);
    assert!(app.get_folders_panel_open(), "the panel opens");
    assert!(!app.get_settings_open() && !app.get_sel_open(), "the others close");
    assert!(dismissed.get() && !app.get_toast_show(), "the card goes");
}

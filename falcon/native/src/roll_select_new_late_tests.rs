//! "SELECT NEW / EDITED" WHEN ITS ANSWER COMES LATE (the owner, 13 December 2026, "11A for now": "The answer acts at
//! once when it comes. Its message shows as usual; while another card is on screen, the message goes only into the
//! list of notifications, so that card stays and keeps acting on the photos it was about. If you changed the chosen
//! photos after pressing, they stay as they are, and the message says the answer was not applied because you changed
//! the selection; the same if you have left the Library or it shows another folder or arrangement. A dialog, or a photo
//! that is opening, still holds the answer until it is done."): `roll_select_new.rs` (`select_new_fate`,
//! `select_new_landed`), `roll_choice.rs` (`Choice::touched`, `choose_these`'s quiet way, `note`), `one_selection.rs`
//! (`Selection::touched`, `follow`), `roll_open.rs` (`open_taken`), `operation_notices.rs` (`note_in_list`, the
//! list-only entry in `step_notifs`). A child module of `roll_copy_select_tests.rs` (its rig with real exported records,
//! the real card raisers and the bell's real fold). The rows that pinned the earlier drops, waits and replacements were
//! brought to this behaviour there. Each row names the edit that makes it fail.
use super::*;

/// A CTRL-CLICK THAT ADDS A PHOTO AND ONE THAT REMOVES IT AGAIN after the press: the chosen photos are the same as at the
/// press, but the person changed them: the answer is not applied, the choice stays the person's, and its card says why.
///
/// RED on the unchanged code: the answer compared the SET of chosen photos and replaced the choice. FALSIFIER:
/// `one_selection.rs`, `Selection::edit`: the `touched` step left out.
#[test]
fn an_add_then_remove_ctrl_click_after_the_press_keeps_the_person_s_choice() {
    let (rig, _bell) = late_rig();
    rig.click_with(rig.rank_of("b", 0), true, false);
    press_select_new(&rig, rig.rank_of("a", 1));
    rig.click_with(rig.rank_of("b", 1), true, false);
    rig.click_with(rig.rank_of("b", 1), true, false);
    assert_eq!(rig.chosen(), vec![rig.rank_of("b", 0)], "the same photos as at the press");
    until_answered(&rig);
    assert!(!select_new_awaited(), "ended, not waiting");
    assert_eq!(rig.chosen(), vec![rig.rank_of("b", 0)], "the person's choice stays");
    assert_eq!(rig.last_said(), CHANGED, "its card says why");
}

/// A CLICK ON A PHOTO TAKEN AS AN OPEN just before the answer comes (the engine took it; its list has not landed, so the
/// window does not mark a photo as opening yet): the answer waits, nothing chosen and nothing said; when the open lands
/// the photo view shows, and the answer ends without being applied, its card saying why. It never lands over the click.
///
/// RED on the unchanged code: the answer was applied at once over the click. FALSIFIER: `roll_select_new.rs`,
/// `select_new_fate`: the `open_taken()` term left out.
#[test]
fn a_click_taken_as_an_open_holds_the_answer_which_never_lands_over_it() {
    let (rig, _bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    let said = rig.said.borrow().len();
    rig.click_with(rig.rank_of("b", 2), false, false);
    assert_eq!(rig.asked.borrow().last().copied(), Some(rig.rank_of("b", 2)), "the click is taken as an open");
    assert!(!rig.app.get_opening_photo(), "before the window marks a photo as opening");
    until_answered(&rig);
    rig.frames(3);
    assert!(select_new_answer_waits(), "the answer waits while the photo opens");
    assert!(rig.chosen().is_empty(), "nothing chosen over the click");
    assert_eq!(rig.said.borrow().len(), said, "nothing said");
    crate::roll_open::landed(&rig.app.as_weak(), crate::library_open::Ticket { session: 1, request: 1, moving: false });
    flush();
    assert!(!rig.app.get_library_mounted(), "the opened photo shows in the photo view");
    rig.frame();
    assert!(!select_new_awaited(), "then it ends");
    assert!(rig.chosen().is_empty(), "not applied");
    assert_eq!(rig.last_said(), OTHER, "its card says why");
}

/// A RESTORE CARD on screen at the press (three chosen photos cleared): the answer is applied at once, the Restore card
/// still shows with its words, its words go into the bell's list only, and Restore still brings back the three it saved.
///
/// RED on the unchanged code: the answer waited under the card. FALSIFIER: `roll_choice.rs`, `choose_these`: the
/// `quiet` arm left out (the answer's own card replaces the Restore card).
#[test]
fn a_restore_card_stays_and_keeps_its_own_saved_selection() {
    let (rig, bell) = late_rig();
    let three = vec![rig.rank_of("b", 0), rig.rank_of("b", 1), rig.rank_of("b", 2)];
    for &r in &three { rig.click_with(r, true, false); }
    rig.ctrl("d");
    assert!(rig.app.get_toast_show() && rig.app.get_toast_restore(), "the Restore card");
    let card = rig.app.get_toast_text();
    let said = rig.said.borrow().len();
    press_select_new(&rig, rig.rank_of("a", 1));
    until_answered(&rig);
    assert!(!select_new_awaited(), "applied at once");
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the new photo is chosen");
    bell.fold(&rig.app);
    assert!(rig.app.get_toast_show() && rig.app.get_toast_restore(), "the Restore card still shows");
    assert_eq!(rig.app.get_toast_text(), card, "with its words");
    assert_eq!(rig.said.borrow().len(), said, "no second card");
    assert_eq!(bell.list(), vec!["Selected 1 new".to_owned()], "the answer's words, in the list only");
    assert!(choice::restore_pill(&rig.app, &rig.view), "Restore is still the roll's");
    assert_eq!(rig.chosen(), three, "and brings back the three it saved");
}

/// A NOTICE WITH A BUTTON raised after the press ("Open Settings"): the answer is applied, the notice stays with its
/// words and its button, and the answer's words go into the bell's list only.
///
/// RED on the unchanged code: the answer's words took the notice's place, button and all. FALSIFIER:
/// `roll_select_new.rs`, `select_new_landed`: `quiet` false whatever is on screen.
#[test]
fn a_notice_with_a_button_stays_with_its_button() {
    let (rig, bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    assert!(crate::operation_notices::show_button_toast(&rig.app, &bell.counts_unread, &bell.left, "A notice with a button",
        crate::operation_notices::PanelButton::OpenSettings, 8_000));
    until_answered(&rig);
    assert!(!select_new_awaited());
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the new photo is chosen");
    bell.fold(&rig.app);
    assert_eq!(rig.app.get_toast_text().as_str(), "A notice with a button", "the notice stays");
    assert!(rig.app.get_toast_show() && rig.app.get_toast_settings(), "with its button");
    assert_eq!(bell.list(), vec!["Selected 1 new".to_owned()], "the answer's words, in the list only");
}

/// A DIALOG UP OVER A NOTICE when the answer arrives: the answer waits, its words too; once the dialog has closed it is
/// applied, the notice stays, and the answer's words go into the bell's list only.
///
/// RED on the unchanged code: after the dialog the answer's words took the notice's place. FALSIFIER:
/// `roll_select_new.rs`, `select_new_fate`: `modal_open` not waited for (the answer is lost under the dialog).
#[test]
fn a_dialog_holds_the_answer_and_then_it_acts_under_the_notice() {
    let (rig, bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    crate::show_transient_toast(&rig.app, &bell.counts_unread, &bell.left, "A plain message", 10_000);
    crate::test_rig::ask_confirm(&rig.app, crate::confirm_dialog::ConfirmKind::EmptyRejected);
    flush();
    let said = rig.said.borrow().len();
    until_answered(&rig);
    rig.frames(3);
    assert!(select_new_answer_waits(), "the answer waits while the dialog is up");
    assert!(rig.chosen().is_empty());
    assert_eq!(rig.said.borrow().len(), said, "nothing said under the dialog");
    rig.app.set_confirm_kind(0);
    flush();
    rig.frame();
    assert!(!select_new_awaited(), "the dialog closed: it acts");
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the new photo is chosen");
    bell.fold(&rig.app);
    assert_eq!(rig.app.get_toast_text().as_str(), "A plain message", "the notice stays");
    assert!(rig.app.get_toast_show());
    assert_eq!(bell.list(), vec!["Selected 1 new".to_owned()], "the answer's words, in the list only");
}

/// ANOTHER ARRANGEMENT by the time the answer ends (Months chosen while a photo was opening held it): the answer is not
/// applied and its card says why.
///
/// RED on the unchanged code: the answer was dropped without a word. FALSIFIER: `roll_select_new.rs`,
/// `select_new_fate`: the cut's comparison left out.
#[test]
fn another_arrangement_by_the_end_is_not_applied_and_says_so() {
    let (rig, _bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    rig.app.set_opening_photo(true); // the window marks a photo as opening: the answer is held
    flush();
    rig.app.set_roll_timeline(true);
    rig.app.set_roll_timeline_level(2);
    rig.app.invoke_roll_pick_level(2);
    let end = Instant::now() + Duration::from_secs(60);
    while !(rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) && select_new_answer_waits()) {
        rig.frame();
        assert!(Instant::now() < end, "Months never showed, or the answer never came");
        std::thread::yield_now();
    }
    let said = rig.said.borrow().len();
    rig.app.set_opening_photo(false);
    flush();
    rig.frame();
    assert!(!select_new_awaited(), "it ends");
    assert_eq!(rig.said.borrow().len(), said + 1, "with one card");
    assert_eq!(rig.last_said(), OTHER, "which says why");
    rig.app.set_roll_timeline(false);
}

/// REVIEW 281, C8: FOLDER BY FOLDER TO MERGED (or back) by the time the answer ends is another arrangement too, though
/// the cut is the same: the answer is not applied and its card says why.
///
/// FALSIFIER: `roll_select_new.rs`, `select_new_fate`: the comparison on the cut alone (`s.cut`), as before.
#[test]
fn folder_by_folder_changed_to_merged_by_the_end_is_not_applied_and_says_so() {
    use crate::roll_model::MergeLayer;
    let (rig, _bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    rig.app.set_opening_photo(true); // the window marks a photo as opening: the answer is held
    flush();
    let before = rig.view.borrow().shown_snapshot().expect("the Library shows a listing").merge_layer;
    let other = if before.0.is_none() { MergeLayer(std::num::NonZeroU8::new(1)) } else { MergeLayer(None) };
    let _ = rig.view.borrow_mut().switch_order(&rig.app, other, false);
    let end = Instant::now() + Duration::from_secs(60);
    while !(rig.view.borrow().shown_snapshot().is_some_and(|s| s.merge_layer == other) && select_new_answer_waits()) {
        rig.frame();
        assert!(Instant::now() < end, "the other order never showed, or the answer never came");
        std::thread::yield_now();
    }
    let said = rig.said.borrow().len();
    rig.app.set_opening_photo(false);
    flush();
    rig.frame();
    assert!(!select_new_awaited(), "it ends");
    assert_eq!(rig.said.borrow().len(), said + 1, "with one card");
    assert_eq!(rig.last_said(), OTHER, "which says why");
}

/// FALCON'S OWN KEEPING IN STEP WITH A NEWER LISTING is not the person's change: an edit or a clear moves the count the
/// answer compares, a `follow` (a chosen photo its folder's fresh listing no longer has, `Choice::sync`) moves only the
/// revision.
///
/// FALSIFIER: `one_selection.rs`, `Selection::follow`: `touched` moved there too.
#[test]
fn falcon_s_own_keeping_in_step_is_not_the_person_s_change() {
    let selection = crate::one_selection::Selection::default();
    selection.edit(|_| {});
    assert_eq!((selection.revision.get(), selection.touched.get()), (1, 1), "an edit is the person's");
    selection.follow(|_| {});
    assert_eq!((selection.revision.get(), selection.touched.get()), (2, 1), "keeping in step is not");
    let _ = selection.clear();
    assert_eq!((selection.revision.get(), selection.touched.get()), (3, 2), "a clear is the person's");
}

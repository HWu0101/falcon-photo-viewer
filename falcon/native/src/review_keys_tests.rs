//! The Library's keys and the Review panel's own clears on Months and Years while the panel is open (the owner, 24
//! November 2026, asked whether Ctrl+A, Ctrl+D or Escape, the mark keys on a selection made from the panel, and the
//! panel's × beside "Selected" and a click on its empty space should work there as on Days: "All").
//!
//! With the Review panel open over the Library (shown, not immersive) each does on Months what it does on Days with the
//! panel open, through the same code: Ctrl+A chooses the panel's list; Ctrl+D, the × and the empty space end the
//! selection with "Selection cleared (N)" and its Restore; a mark key acts on the chosen photos by the bulk rules, a
//! rating key asks first and its [Yes] rates; Escape keeps the selection (as on Days with the panel open). With the panel
//! closed nothing changes: `roll_choice_tests::months_and_years_choose_nothing_and_keep_the_selection` pins that.
//!
//! A child module of `roll_review_tests.rs` (its panel rig over real generated folders), beside `review_picks_tests.rs`
//! whose Months steps it reuses. Each row names the edit that makes it fail.
use super::picks::{months, sorted};
use super::*;

/// Four photos rated 2 on Days by the roll's own key, then the roll on Months with the panel open on Reviewed: the
/// panel lists the four. The answer: the listed photos, in the panel's order.
fn over_months(rig: &Rig) -> Vec<(String, String)> {
    let picks = [rig.photo("a", 1), rig.photo("a", 3), rig.photo("b", 0), rig.photo("b", 4)];
    for p in &picks { rig.mark(rig.rank_named(p), "2"); }
    months(rig);
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(0);
    flush();
    rig.timer(3);
    let listed = rig.listed();
    assert_eq!(sorted(listed.clone()), sorted(picks.to_vec()), "the panel on Reviewed lists the four rated photos over Months");
    listed
}

/// The panel's first three tiles chosen by a Ctrl click and a Shift click (the panel tile's own gestures, which work on
/// Months since the owner's 4B).
fn choose_three(rig: &Rig, listed: &[(String, String)]) {
    rig.panel_click_with(0, true, false);
    rig.panel_click_with(2, false, true);
    assert_eq!(sorted(rig.chosen_named()), sorted(listed[..3].to_vec()), "three chosen from the panel on Months");
}

/// CTRL+A AND CTRL+D: on Months with the panel open, Ctrl+A chooses the panel's list (four of the roll's twelve);
/// Ctrl+D ends the selection with "Selection cleared (4)" and the Restore pill, and Restore brings the four back with
/// its sentence (never "That selection belonged to another folder").
///
/// FALSIFIER (run red first): BASE (the keys ask as the roll, which sees nothing on Months).
#[test]
fn on_months_with_the_panel_open_ctrl_a_chooses_the_panel_s_list_and_ctrl_d_clears_with_its_restore() {
    let rig = panel_rig(&["a", "b"], 6);
    let listed = over_months(&rig);
    rig.ctrl("a");
    rig.timer(1);
    assert_eq!(sorted(rig.chosen_named()), sorted(listed.clone()), "Ctrl+A chose the panel's list on Months");
    rig.ctrl("d");
    rig.timer(1);
    assert!(rig.chosen().is_empty(), "Ctrl+D ended the selection on Months");
    assert_eq!(rig.last_said(), crate::support::selection_cleared_toast(4));
    assert!(rig.app.get_toast_restore(), "with the Restore pill");
    assert!(choice::restore_pill(&rig.app, &rig.view), "the pill was the roll's");
    assert_eq!(rig.last_said(), crate::support::selection_restored_toast(4, 4), "Restore brought the four back");
    assert_eq!(sorted(rig.chosen_named()), sorted(listed));
}

/// A MARK KEY ON A SELECTION MADE FROM THE PANEL: on Months with the panel open, P flags the three chosen photos (not
/// the fourth listed one) with the counted sentence, and one Ctrl+Z takes all three back (one action); a rating key asks
/// first ("Rate all 3 photos 4★?") and [Yes] rates the three as one action.
///
/// FALSIFIER (run red first): BASE (the mark key asks as the roll: an empty group on Months).
#[test]
fn on_months_with_the_panel_open_a_mark_key_acts_on_the_selection_and_a_rating_asks_then_yes_rates() {
    let rig = panel_rig(&["a", "b"], 6);
    let listed = over_months(&rig);
    choose_three(&rig, &listed);
    let three: Vec<usize> = listed[..3].iter().map(|p| rig.rank_named(p)).collect();
    let fourth = rig.rank_named(&listed[3]);
    rig.key("p");
    rig.timer(1);
    assert!(three.iter().all(|&r| rig.bits(r) & 8 != 0), "P flagged the three chosen photos on Months");
    assert_eq!(rig.bits(fourth) & 8, 0, "and not the fourth listed photo");
    assert_eq!(rig.last_said(), crate::support::bulk_done_sentence("Flagged", 3));
    rig.ctrl("z");
    rig.timer(1);
    assert!(three.iter().all(|&r| rig.bits(r) & 8 == 0), "one Undo took the three flags back: one action");
    rig.key("4");
    assert_eq!(rig.last_said(), "Rate all 3 photos 4★?", "the rating key asks first on Months");
    assert!(rig.app.get_toast_bulk_ask(), "the question is armed");
    assert!(three.iter().all(|&r| rig.bits(r) & 7 == 2), "nothing rated before Yes");
    let ask = crate::support::take_bulk_ask().expect("the capture");
    choice::ask_yes(&rig.app, &rig.view, &ask, &rig.notices);
    assert!(three.iter().all(|&r| rig.bits(r) & 7 == 4), "Yes rated the three on Months");
    assert_eq!(rig.bits(fourth) & 7, 2, "and not the fourth");
    assert_eq!(rig.last_said(), "Rated 3 photos 4★");
}

/// THE PANEL'S OWN CLEARS: on Months, a real click on the × of the "Selected" chip ends the selection with the
/// reference's sentence and its Restore, which brings the three back; a real click on the panel's empty space (below
/// its tiles) ends it again.
///
/// FALSIFIER (run red first): BASE (`roll-clear-selection` asks as the roll, which sees nothing on Months).
#[test]
fn on_months_the_panel_s_selected_cross_and_its_empty_space_clear_the_selection() {
    let rig = panel_rig(&["a", "b"], 6);
    let listed = over_months(&rig);
    choose_three(&rig, &listed);
    rig.timer(2);
    let cross = E::find_by_element_id(&rig.app, "SelectedChip::selchipx").next().expect("the Selected chip's ×");
    let (p, s) = (cross.absolute_position(), cross.size());
    click(&rig.app, (p.x + s.width / 2.0, p.y + s.height / 2.0));
    rig.timer(1);
    assert!(rig.chosen().is_empty(), "the × ended the selection on Months");
    assert_eq!(rig.last_said(), crate::support::selection_cleared_toast(3));
    assert!(choice::restore_pill(&rig.app, &rig.view), "its Restore was the roll's");
    assert_eq!(rig.last_said(), crate::support::selection_restored_toast(3, 3), "Restore brought the three back");
    rig.timer(2);
    let grid = E::find_by_element_id(&rig.app, "ReviewPanel::selgrid").next().expect("the panel's grid");
    let (p, s) = (grid.absolute_position(), grid.size());
    click(&rig.app, (p.x + s.width / 2.0, p.y + s.height - 24.0));
    rig.timer(1);
    assert!(rig.chosen().is_empty(), "a click on the panel's empty space ended the selection on Months");
    assert_eq!(rig.last_said(), crate::support::selection_cleared_toast(3));
}

/// ESCAPE KEEPS THE SELECTION: on Months with the panel open, a real Escape changes nothing, as on Days with the panel
/// open (`roll_choice::escape`: `esc_clears_selection` with the panel open, as the photo view). It passes at BASE too;
/// it pins that the open panel's asker does not make Escape clear.
///
/// FALSIFIER (two guards stand, so it takes both): `roll_choice.rs`, `escape`: pass `false` for the panel's term of
/// `esc_clears_selection` AND ask `Asker::of_keys(app)` instead of `Asker::Roll` (Escape clears). Either alone leaves the
/// row green (the roll sees nothing on Months; the panel's term returns first).
#[test]
fn on_months_with_the_panel_open_escape_keeps_the_selection() {
    let rig = panel_rig(&["a", "b"], 6);
    let listed = over_months(&rig);
    choose_three(&rig, &listed);
    // The pointer off the panel, so no large preview stands to take the Escape first (`escape`'s first step).
    mouse(&rig.app, 900.0, 300.0, None);
    rig.timer(3);
    assert!(!(rig.app.get_sel_preview_shown() && rig.app.get_lib_hover_preview_live()), "no large preview stands");
    let n = rig.said.borrow().len();
    let esc: slint::SharedString = slint::platform::Key::Escape.into();
    rig.key(&esc);
    rig.timer(1);
    assert_eq!(sorted(rig.chosen_named()), sorted(listed[..3].to_vec()), "Escape kept the selection");
    assert_eq!(rig.said.borrow().len(), n, "and said nothing");
}

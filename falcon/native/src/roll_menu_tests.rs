//! The photo menu on a roll tile (`roll_menu.rs`; stage 5, part 1c): the real right press on the roll, the menu's own
//! rows (a real click on a `MenuItem` found by its words) and `menu-action` (the rows' and the keys' one function), the
//! folders' own review data through the real manager, the badges, the one Undo, the reference's sentences. A child
//! module of `roll_choice_tests.rs` (its rig: real generated folders, every folder holding photos of the same names).
//! The rig's printable-key handler is replaced here by `main.rs`'s order (`invoke_menu_action` first, then the
//! Library's arm). Each row names the edit that makes it fail.
use super::*;
use crate::roll_view::wire_menu;
use i_slint_core::items::PointerEventButton;

thread_local! {
    /// The window's context serial handed to the roll's menu (`main.rs`'s `context_serial`), read by the rows.
    pub(super) static SERIAL: Rc<Cell<u64>> = Rc::default();
}

/// The rig (1280 by 1400) with the roll's menu wired, and `main.rs`'s printable-key order: the open menu first, then the Library's
/// mark keys.
pub(super) fn menu_rig(shoots: &[&str], per: usize) -> Rig {
    // A window tall enough for the whole menu (an 800 px one clips its last rows into its scroller).
    menu_wired(Rig::over(&shoots.iter().map(|s| s.to_string()).collect::<Vec<_>>(), per, 1280.0, 1400.0))
}
/// The roll's menu and `main.rs`'s printable-key order wired on a rig.
fn menu_wired(rig: Rig) -> Rig {
    rig.app.set_reveal_verb(crate::i18n::tr(crate::platform::PLATFORM.reveal_verb).into()); // `main.rs` sets it at boot
    wire_menu(&rig.app, &rig.view, rig.notices.clone(), SERIAL.with(Rc::clone));
    let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
    rig.app.on_key_typed(move |text, repeat| {
        let Some(app) = aw.upgrade() else { return };
        let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
        if crate::support::key_repeat_ignored(action, repeat) { return; }
        if app.invoke_menu_action(action.into(), true) { return; }
        if app.get_library_mounted() {
            if let Some(ask) = MarkAsk::of_action(action) { crate::roll_view::mark_key(&app, &v, ask, &n); }
        }
    });
    rig
}

/// A press and release of the secondary button at a window point (the real pointer).
fn right(app: &ui::MainWindow, at: (f32, f32)) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    mouse(app, at.0, at.1, None);
    let (position, button) = (LogicalPoint::new(at.0, at.1), PointerEventButton::Right);
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
    flush();
}

impl Rig {
    /// A right press on the middle of the tile of `rank`.
    pub(super) fn menu_on(&self, rank: usize) {
        right(&self.app, self.middle(rank));
    }
    /// The open menu's row with these words (a `MenuItem`), or `None`.
    pub(super) fn menu_row(&self, words: &str) -> Option<E> {
        E::find_by_element_type_name(&self.app, "MenuItem").find(|e| e.accessible_label().is_some_and(|l| l == words))
    }
    /// A real click on the open menu's row with these words.
    pub(super) fn press_row(&self, words: &str) {
        self.menu_row(words).unwrap_or_else(|| panic!("the row {words} (rows: {:?})", self.menu_words())).mock_single_click(PointerEventButton::Left);
        flush();
    }
    pub(super) fn row_enabled(&self, words: &str) -> bool {
        self.menu_row(words).unwrap_or_else(|| panic!("the row {words} (rows: {:?})", self.menu_words())).accessible_enabled().unwrap_or(true)
    }
    pub(super) fn menu_words(&self) -> Vec<String> {
        E::find_by_element_type_name(&self.app, "MenuItem").filter_map(|e| e.accessible_label().map(|l| l.to_string())).collect()
    }
    /// The reference's sentence name of the photo at `rank` (`note_offscreen_edit`'s `seq_stem`).
    fn stem(&self, rank: usize) -> String {
        let s = self.shown();
        let key = s.order.photos[rank];
        let node = &s.folders[&key.folder];
        node.record.shot(&node.path, key.row as usize).seq_stem()
    }
}

fn revealed() -> Vec<Vec<PathBuf>> {
    crate::clipboard::REVEALED.with(|r| r.borrow_mut().drain(..).collect())
}

/// THE OPEN: a right press on a roll tile opens the photo menu on THAT tile at the pointer (ctx-x the pointer's window
/// x, ctx-y less the content's top, as the grid tile opens it), its header the photo's name; the selection and the
/// outline do not move and nothing opens; with the new glass the menu's glass is planned over the roll (E5). A right press on the roll's empty space or on a card of Months does
/// nothing (D10). The reference's populate clears the roll's mark (`ctx-roll`).
///
/// FALSIFIER (run, batch a): `roll_menu.rs`, `menu_open`: drop the `cards()` return (a menu on a card of Months).
/// (Dropping roll.slint's `tile-menu` line fails every row of this file at its first right press.)
#[test]
fn a_right_press_on_a_roll_tile_opens_the_photo_menu_on_it_and_moves_nothing() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.outline(0);
    let r = rig.rank_of("b", 2);
    rig.click_with(rig.rank_of("a", 1), true, false);
    let at = rig.middle(r);
    right(&rig.app, at);
    assert!(rig.app.get_ctx_open() && crate::photo_menu::facts(&rig.app).roll.is_some(), "the photo menu opened on the roll tile");
    assert_eq!(crate::photo_menu::facts(&rig.app).header.as_str(), "p000002", "the header names the tile's photo");
    assert!(!crate::photo_menu::facts(&rig.app).plural, "the clicked tile is not chosen: the menu is single");
    assert_eq!((rig.app.get_ctx_x(), rig.app.get_ctx_y()), (at.0, at.1 - rig.app.get_content_top()), "at the pointer");
    assert_eq!(rig.current(), Some(0), "the outline did not move");
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 1)], "the selection did not change");
    assert!(rig.asked.borrow().is_empty(), "nothing opened");
    assert!(rig.menu_row("Flag").is_some() && rig.menu_row("Reject").is_some(), "the reference's rows are there");
    // E5: with the new glass the menu's glass is planned over the roll as over the photo view (the real backdrop's
    // surfaces, `glass_trial::d_scene`, whose canvas is the window's own picture: the roll's included).
    rig.app.set_glass_on(true);
    flush();
    let menu = crate::glass_trial::d_scene(&rig.app).into_iter().find(|s| s.surf == crate::glass_backdrop::Surface::PhotoMenu);
    let r = menu.expect("the photo menu's glass is planned while the roll is shown").rect;
    assert!(r[2] >= 224.0 && r[3] > 300.0, "at the menu's own rectangle: {r:?}");
    rig.app.set_glass_on(false);
    rig.app.set_ctx_open(false);
    flush();
    // The empty space below the last row.
    let last = rig.shown().order.photos.len() - 1;
    let t = rig.shown().layout.tile_rect(last).unwrap();
    right(&rig.app, rig.at(last, t.w / 2.0, t.h + 40.0));
    assert!(!rig.app.get_ctx_open(), "no menu on the roll's empty space");
    // Months: cards, no menu.
    rig.app.set_roll_timeline(true);
    rig.app.set_roll_timeline_level(2);
    rig.app.invoke_roll_pick_level(2);
    let end = Instant::now() + Duration::from_secs(60);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(Instant::now() < end, "Months never showed");
    }
    rig.frame();
    let card = rig.shown().layout.tile_rect(0).expect("a card");
    right(&rig.app, in_window(&rig.app, &rig.view, card.x + card.w / 2.0, card.y + card.h / 2.0));
    assert!(!rig.app.get_ctx_open(), "no menu on a card of Months (D10)");
}

/// THE MARK ROWS ON ONE TILE: Flag, Reject, Unmark and the stars mark THAT photo through the same entry as the keys
/// (its folder's own review data, the badge in the next frame, one Undo record each: Ctrl+Z takes back exactly the last
/// one), and say the reference's "— NAME" sentence because the photo is not the outlined one; the same star again
/// clears ("Rating cleared — NAME", the row's re-press rule); on the OUTLINED photo the rows say nothing, as the
/// reference says nothing for the photo on stage. Unmark on an unmarked photo is dimmed.
///
/// FALSIFIER (run, batch a): `roll_menu.rs`, `act`: drop the `say_offscreen` call (no sentence).
#[test]
fn each_mark_row_on_one_tile_marks_it_with_one_undo_and_the_reference_s_name_sentence() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.outline(0);
    rig.app.set_same_key_clear(false);
    let r = rig.rank_of("b", 1);
    let name = rig.stem(r);
    rig.menu_on(r);
    assert!(!rig.row_enabled("Unmark"), "Unmark is dimmed on an unmarked photo");
    rig.press_row("Flag");
    assert!(!rig.app.get_ctx_open(), "a row closes the menu");
    assert_eq!(rig.bits(r), 8, "flagged, its badge byte");
    assert_eq!(rig.last_said(), crate::support::edit_on_subject("Flagged", &name));
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos["p000001"].flag, "in b's own review data");
    assert!(rig.tree.saved("a").is_none(), "a's same-named photo untouched");
    rig.menu_on(r);
    assert!(crate::photo_menu::facts(&rig.app).flag, "the Flag row is ticked now");
    rig.press_row("Reject");
    assert_eq!(rig.bits(r), 16);
    assert_eq!(rig.last_said(), crate::support::edit_on_subject("Rejected", &name));
    rig.menu_on(r);
    rig.press_row("Unmark");
    assert_eq!(rig.bits(r), 0);
    assert_eq!(rig.last_said(), crate::support::edit_on_subject("Un-rejected", &name));
    rig.menu_on(r);
    assert!(rig.app.invoke_menu_action("rate3".into(), false), "the third star (its row's own call)");
    assert_eq!(rig.bits(r) & 7, 3);
    assert_eq!(rig.last_said(), crate::support::rated_on_subject(3, &name));
    rig.menu_on(r);
    rig.app.invoke_menu_action("rate3".into(), false);
    assert_eq!(rig.bits(r) & 7, 0, "the same star of the row clears, whatever the setting");
    assert_eq!(rig.last_said(), crate::support::edit_on_subject("Rating cleared", &name));
    // One Undo record each: Ctrl+Z takes back the clear only, then the rating.
    rig.ctrl("z");
    assert_eq!(rig.bits(r) & 7, 3, "one Undo: the clear");
    rig.ctrl("z");
    assert_eq!(rig.bits(r), 0, "the next: the rating");
    // On the outlined photo: nothing said.
    rig.outline(r);
    let before = rig.said.borrow().len();
    rig.menu_on(r);
    rig.press_row("Flag");
    assert_eq!(rig.bits(r), 8);
    assert_eq!(rig.said.borrow().len(), before, "silent on the outlined photo");
}

/// THE MARK ROWS ON A SELECTION ACROSS TWO FOLDERS: a right press on a chosen tile (three chosen) opens the plural menu
/// ("3 images", "Flag 3", "Rate 3", the stars showing the group's rating); Flag 3 flags the three in their own folders
/// as ONE action with the counted sentence, the unchosen same-named photo of the other folder untouched; one Ctrl+Z
/// takes all three back; a star asks the reference's question first; a right press on an UNCHOSEN tile beside the
/// selection opens the single menu on that tile, whose Flag marks that tile only ("scope never mixes").
///
/// FALSIFIER (run, batch b): `roll_menu.rs`, `act`: the plural Flag / Reject / Unmark arm calls `single` (only the
/// clicked tile flags).
#[test]
fn the_mark_rows_on_a_selection_act_on_every_chosen_photo_as_one_action() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.outline(0);
    let picks = [rig.rank_of("a", 2), rig.rank_of("b", 0), rig.rank_of("b", 3)];
    for &p in &picks { rig.click_with(p, true, false); }
    rig.menu_on(picks[1]);
    assert!(crate::photo_menu::facts(&rig.app).plural);
    assert_eq!(crate::photo_menu::facts(&rig.app).header.as_str(), "3 images");
    assert_eq!(crate::photo_menu::facts(&rig.app).rate_label.as_str(), "Rate 3");
    rig.press_row("Flag 3");
    assert!(picks.iter().all(|&p| rig.bits(p) == 8), "all three flagged");
    assert_eq!(rig.bits(rig.rank_of("a", 0)), 0, "the same-named photo of a (b's p000000) untouched");
    assert_eq!(rig.last_said(), "Flagged 3 photos");
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000002"].flag && rig.tree.saved("b").unwrap().photos["p000003"].flag);
    rig.menu_on(picks[0]);
    assert!(rig.menu_row("Unflag 3").is_some(), "the group's direction: all flagged, so Unflag");
    rig.app.set_ctx_open(false);
    rig.ctrl("z");
    assert!(picks.iter().all(|&p| rig.bits(p) == 0), "ONE Undo took all three back");
    rig.menu_on(picks[2]);
    rig.app.invoke_menu_action("rate4".into(), false);
    assert_eq!(rig.last_said(), "Rate all 3 photos 4★?");
    let ask = crate::support::take_bulk_ask().expect("the question's capture");
    assert_eq!((ask.dir.as_str(), ask.via), (choice::LIBRARY_ASK, crate::support::BulkArmSource::Actions), "the row's ask");
    choice::ask_yes(&rig.app, &rig.view, &ask, &rig.notices);
    assert!(picks.iter().all(|&p| rig.bits(p) & 7 == 4));
    // An unchosen tile beside the selection: the single menu on it.
    let other = rig.rank_of("a", 3);
    rig.menu_on(other);
    assert!(!crate::photo_menu::facts(&rig.app).plural);
    assert_eq!(crate::photo_menu::facts(&rig.app).header.as_str(), "p000003");
    assert_eq!(crate::photo_menu::facts(&rig.app).clear_sel_label.as_str(), crate::support::clear_selection_label(3), "Clear selection (3)");
    rig.press_row("Flag");
    assert_eq!(rig.bits(other), 8);
    assert!(picks.iter().all(|&p| rig.bits(p) & 24 == 0), "the chosen photos' flags untouched");
}

/// A LISTING PUBLISHED UNDER AN OPEN MENU: the menu opened on a tile, then a sort makes a new snapshot (new ranks) under
/// it; Flag marks the SAME photo (bound to its listing, found by name), never the tile now at the old place. A
/// selection changed under an open menu (Ctrl+A, which the Library's keys still take) makes the menu stale: a row then
/// does nothing and the menu closes (the reference's `context-stale`).
///
/// FALSIFIER (run, batch a): `roll_menu.rs`, `menu_current`: always true (the stale menu acts). The sort half rests
/// on the capture bound to its listing (Codex's handoff 56; `for_mark`).
#[test]
fn a_listing_or_a_selection_changed_under_an_open_menu_marks_the_right_photo_or_nothing() {
    let rig = menu_rig(&["a", "b"], 4);
    let r = rig.rank_of("a", 1);
    rig.menu_on(r);
    rig.app.set_roll_folder_sort_desc(true);
    rig.view.borrow_mut().sort_photos(&rig.app, (crate::support::SortMethod::Name, true), false);
    let end = Instant::now() + Duration::from_secs(30);
    while rig.rank_of("a", 1) == r {
        rig.frame();
        assert!(Instant::now() < end, "the sort never landed");
    }
    assert!(rig.app.get_ctx_open(), "still open");
    rig.press_row("Flag");
    assert_eq!(rig.bits(rig.rank_of("a", 1)), 8, "the menu's photo flagged in the new order");
    assert_eq!(rig.bits(r), 0, "the photo now at the old place untouched");
    // A selection changed under the open menu.
    let s = rig.rank_of("b", 2);
    rig.menu_on(s);
    rig.ctrl("a");
    assert!(rig.app.get_ctx_open());
    rig.press_row("Reject");
    assert!(!rig.app.get_ctx_open(), "the stale menu closed");
    assert_eq!(rig.bits(s), 0, "and marked nothing");
}

/// THE SELECT ROWS AND REVEAL: Select toggles the tile into the roll's selection (a Ctrl-click's rule) and the menu
/// then says Deselect; Select all takes every photo in the roll; "Clear selection (N)" ends it (with the reference's
/// Restore offer for three or more); Reveal on one tile calls the reference's reveal with that photo's file; the
/// plural Reveal on a selection inside ONE folder reveals exactly those files; across TWO folders (one holding a
/// same-named photo) it is lit and asks first (the owner, 7 December 2026: never dimmed; the question's own rows are
/// `roll_menubar_tests.rs`).
///
/// FALSIFIER: `roll_menu.rs`, `RollRows::reveal`: the plural's paths of the photo alone (one file revealed).
#[test]
fn the_select_rows_and_reveal_act_on_the_roll() {
    let rig = menu_rig(&["a", "b"], 3);
    let _ = revealed();
    let r = rig.rank_of("a", 1);
    rig.menu_on(r);
    rig.press_row("Select");
    assert_eq!(rig.chosen(), vec![r], "Select chose the tile");
    rig.menu_on(r);
    assert!(rig.menu_row("Deselect").is_some(), "the row follows the tile");
    rig.press_row("Select all");
    assert_eq!(rig.chosen().len(), 6, "every photo of the roll");
    rig.menu_on(r);
    rig.press_row(&crate::support::clear_selection_label(6));
    assert!(rig.chosen().is_empty(), "Clear selection ended it");
    assert_eq!(rig.last_said(), crate::support::selection_cleared_toast(6));
    // Reveal on one tile.
    rig.menu_on(r);
    rig.press_row(&crate::support::reveal_label(1).replace("Reveal 1", "Reveal"));
    let root = rig.tree.root.clone();
    assert_eq!(revealed(), vec![vec![root.join("a").join("p000001.jpg")]], "the photo's own file");
    // The plural inside one folder.
    for row in [0, 2] { rig.click_with(rig.rank_of("a", row), true, false); }
    rig.menu_on(rig.rank_of("a", 2));
    rig.press_row(&crate::support::reveal_label(2));
    assert_eq!(revealed(), vec![vec![root.join("a").join("p000000.jpg"), root.join("a").join("p000002.jpg")]]);
    // Across two folders: lit, and asked about first.
    rig.click_with(rig.rank_of("b", 0), true, false);
    rig.menu_on(rig.rank_of("b", 0));
    let words = crate::support::reveal_label(3);
    assert!(rig.row_enabled(&words), "lit across two folders");
    rig.press_row(&words);
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32, "the question first");
    assert!(revealed().is_empty(), "nothing before its answer");
    rig.app.set_confirm_kind(0);
}

/// THE MARK KEYS WHILE THE MENU IS OPEN act on the MENU'S photo and close it (`menu-action(.., via-key)`), never on
/// the outlined photo; with the menu single beside a selection, P marks the menu's photo only; with the menu plural,
/// X rejects the whole selection; Ctrl+Z with the menu open is the Library's Undo and closes it (the Library's arm asks
/// the menu first, as the photo view's arm does). With no menu, Ctrl+Z is as at BASE.
///
/// FALSIFIER (run, batch b): main_window.slint, the Library's Ctrl+Z arm without `menu-action` (with the menu open
/// nothing is undone).
#[test]
fn the_mark_keys_while_the_menu_is_open_act_on_its_photo_and_close_it() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.outline(0);
    let r = rig.rank_of("b", 2);
    rig.menu_on(r);
    rig.key("p");
    assert_eq!((rig.bits(r), rig.bits(0)), (8, 0), "P flagged the menu's photo, not the outlined one");
    assert!(!rig.app.get_ctx_open(), "and closed the menu");
    rig.app.set_can_cull_undo(true); // the tick's publish of the Library's history
    rig.menu_on(r);
    rig.ctrl("z");
    assert_eq!(rig.bits(r), 0, "Ctrl+Z with the menu open: the Library's Undo");
    assert!(!rig.app.get_ctx_open(), "and the menu closed");
    // Single menu beside a selection.
    let picks = [rig.rank_of("a", 1), rig.rank_of("a", 2)];
    for &p in &picks { rig.click_with(p, true, false); }
    rig.menu_on(r);
    rig.key("p");
    assert_eq!((rig.bits(r), rig.bits(picks[0]), rig.bits(picks[1])), (8, 0, 0), "the menu's photo only");
    // Plural.
    rig.menu_on(picks[0]);
    rig.key("x");
    assert!(picks.iter().all(|&p| rig.bits(p) == 16), "X rejected the selection");
    assert_eq!(rig.last_said(), "Rejected 2 photos");
    assert!(!rig.app.get_ctx_open());
}

/// The photo view's menu stamp (`main.rs`'s `context_stamp`: the folder's generation, the selection's revision, the
/// target index), which only the photo view's populate sets.
type Stamp = Rc<Cell<Option<(u64, u64, i32)>>>;

/// The rig with `clipboard.rs`'s ONE current-menu check wired as the app wires it (`wire_context_stale`; the photo view's
/// stamp still empty: no photo view menu has been opened, as after a start that goes straight to the Library). The
/// stamp is returned for the rows that play the photo view's populate.
fn timed_rig(shoots: &[&str], per: usize) -> (Rig, Stamp) {
    timed(menu_rig(shoots, per))
}
/// `clipboard.rs`'s ONE current-menu check wired on a rig.
pub(super) fn timed(rig: Rig) -> (Rig, Stamp) {
    let stamp: Stamp = Rc::default();
    crate::clipboard::wire_context_stale(&rig.app, stamp.clone(), Arc::new(std::sync::atomic::AtomicU64::new(0)), Rc::new(Cell::new(0)));
    (rig, stamp)
}

impl Rig {
    /// Ticks of the window's timer: the stale-menu check called by `clipboard::frame`, then the roll's frame.
    pub(super) fn timer(&self, ticks: usize) {
        for _ in 0..ticks {
            crate::clipboard::close_stale_context_menus(&self.app);
            self.frame();
        }
    }
    /// A right press on the tile of `rank`, then the menu LEFT OPEN for six ticks of the window's timer.
    pub(super) fn menu_left_open_on(&self, rank: usize) {
        self.menu_on(rank);
        self.timer(6);
        assert!(self.app.get_ctx_open() && crate::photo_menu::facts(&self.app).roll.is_some(), "the roll's menu is open after six ticks of the timer");
    }
}

/// THE WINDOW'S TIMER KEEPS THE ROLL'S MENU (Codex review 61, C1; the owner on the thirteenth test build: "the context
/// menu flickers for a moment and disappeared in library view so unusable"). With the production check wired and the
/// photo view's menu stamp empty, a right press on a roll tile opens the menu, the timer ticks, and the menu is still
/// open; P then flags the RIGHT-CLICKED photo, not the outlined one. The menu still closes when the roll it was opened
/// on changes under it (the choice's revision: a Ctrl+A), and when the Library leaves (its surface is gone). The photo
/// view's own menu is checked against its stamp exactly as before: closed by the timer when the stamp is not its own,
/// kept while it is.
///
/// Why the earlier rows were green while the app failed: their rig wired no `context-stale` (a Slint callback nobody
/// set answers false, "current") and ran no timer, so the stamp test, which closed every open menu the photo view's
/// populate had not stamped, never ran.
///
/// FALSIFIER (run red before the fix): `clipboard.rs`, `wire_context_stale`: drop the roll arm (the timer closes the menu
/// at its first tick).
#[test]
fn the_window_s_timer_keeps_the_roll_s_menu_open_and_its_keys_on_its_photo() {
    let (rig, stamp) = timed_rig(&["a", "b"], 4);
    rig.outline(0);
    let r = rig.rank_of("b", 2);
    rig.menu_on(r);
    assert!(rig.app.get_ctx_open() && crate::photo_menu::facts(&rig.app).roll.is_some(), "opened");
    rig.timer(6);
    assert!(rig.app.get_ctx_open(), "the menu stays open under the window's timer");
    rig.key("p");
    assert_eq!((rig.bits(r), rig.bits(0)), (8, 0), "P flagged the right-clicked photo, not the outlined one");
    assert!(!rig.app.get_ctx_open(), "and closed the menu");
    // The roll it was opened on changed under it: the timer closes it.
    rig.menu_on(r);
    rig.timer(2);
    assert!(rig.app.get_ctx_open());
    rig.ctrl("a");
    rig.timer(1);
    assert!(!rig.app.get_ctx_open(), "a selection changed under the menu: the timer closes it");
    // The photo view's own menu (its populate cleared `ctx-roll`): the stamp decides, as before.
    rig.app.invoke_roll_clear_selection();
    crate::photo_menu::set_facts(&rig.app, |m| { m.roll = None; m.idx = 3; });
    crate::photo_menu::show(&rig.app, false);
    rig.timer(1);
    assert!(!rig.app.get_ctx_open(), "a photo view menu its populate did not stamp: closed, as before");
    stamp.set(Some((0, 0, 3)));
    crate::photo_menu::show(&rig.app, false);
    rig.timer(3);
    assert!(rig.app.get_ctx_open(), "a photo view menu with its own stamp: kept, as before");
    rig.app.set_ctx_open(false);
    // The roll's menu is not kept by a photo view stamp that happens to match, nor closed by one that does not:
    // it is the roll's own check. The Library left: the timer closes it (its surface is gone).
    rig.menu_on(r);
    rig.timer(1);
    assert!(rig.app.get_ctx_open());
    rig.app.set_library_view(false);
    rig.timer(1);
    assert!(!rig.app.get_ctx_open(), "the Library left: the timer closes it");
}

/// EVERY WORKING ROW WITH THE TIMER RUNNING: the menu is opened on a tile that is NOT the outlined one, left open for
/// six ticks of the window's timer, and then each working row is pressed once with the real pointer: Flag, Reject,
/// Unmark, a star, Undo, Redo, Select, Select all, Clear selection and Reveal each reach the RIGHT-CLICKED photo (or
/// the roll's selection), never the outlined one.
///
/// FALSIFIER (run red before the fix): the same as the row above (`wire_context_stale` without the roll arm: the menu
/// is gone before the first row can be pressed).
#[test]
fn every_working_row_reaches_the_right_clicked_photo_with_the_timer_running() {
    let (rig, _stamp) = timed_rig(&["a", "b"], 4);
    let _ = revealed();
    rig.outline(0);
    rig.app.set_same_key_clear(false);
    let r = rig.rank_of("b", 2);
    rig.menu_left_open_on(r);
    rig.press_row("Flag");
    assert_eq!((rig.bits(r), rig.bits(0)), (8, 0), "Flag: the right-clicked photo");
    rig.menu_left_open_on(r);
    rig.press_row("Reject");
    assert_eq!((rig.bits(r), rig.bits(0)), (16, 0), "Reject");
    rig.menu_left_open_on(r);
    rig.press_row("Unmark");
    assert_eq!((rig.bits(r), rig.bits(0)), (0, 0), "Unmark");
    rig.menu_left_open_on(r);
    crate::test_rig::find(&rig.app, "MainWindow::ctxmenu / PhotoMenuRow::s3").into_iter().next().expect("the menu's third star").mock_single_click(PointerEventButton::Left);
    flush();
    assert_eq!((rig.bits(r) & 7, rig.bits(0)), (3, 0), "the third star");
    assert!(!rig.app.get_ctx_open(), "a star closes the menu");
    assert_eq!(rig.current(), Some(0), "the outline has not moved (no row above moves it)");
    rig.app.set_can_cull_undo(true); // the tick's publish of the Library's history
    rig.menu_left_open_on(r);
    rig.press_row("Undo last change");
    assert_eq!(rig.bits(r) & 7, 0, "Undo took the stars back");
    assert_eq!(rig.current(), Some(r), "(the Library's Undo of one photo's mark takes the outline to that photo, as at BASE)");
    rig.app.set_can_cull_redo(true);
    rig.menu_left_open_on(r);
    rig.press_row("Redo last change");
    assert_eq!(rig.bits(r) & 7, 3, "Redo put them back");
    rig.menu_left_open_on(r);
    rig.press_row("Select");
    assert_eq!(rig.chosen(), vec![r], "Select chose the right-clicked tile");
    rig.menu_left_open_on(r);
    rig.press_row("Select all");
    assert_eq!(rig.chosen().len(), 8, "Select all");
    rig.menu_left_open_on(r);
    rig.press_row(&crate::support::clear_selection_label(8));
    assert!(rig.chosen().is_empty(), "Clear selection");
    rig.menu_left_open_on(r);
    rig.press_row(&crate::support::reveal_label(1).replace("Reveal 1", "Reveal"));
    assert_eq!(revealed(), vec![vec![rig.tree.root.join("b").join("p000002.jpg")]], "Reveal: the right-clicked photo's file");
}

/// EACH OPEN OF THE ROLL'S MENU TAKES A NEW CONTEXT SERIAL (`main.rs`'s `context_serial`, which a queued native
/// command carries: a command queued for an earlier menu is then discarded, as for the photo view's menus). A right
/// press that opens nothing (the roll's empty space) takes none.
///
/// FALSIFIER (run red before the fix): `roll_menu.rs`, `wire`: drop the serial's step in `on_roll_tile_menu`.
#[test]
fn each_open_of_the_roll_s_menu_takes_a_new_context_serial() {
    let (rig, _stamp) = timed_rig(&["a"], 4);
    let serial = SERIAL.with(Rc::clone);
    let before = serial.get();
    rig.menu_on(1);
    assert!(rig.app.get_ctx_open());
    let first = serial.get();
    assert_ne!(first, before, "the open took a new serial");
    rig.app.set_ctx_open(false);
    rig.menu_on(2);
    assert_ne!(serial.get(), first, "and the next open another");
    rig.app.set_ctx_open(false);
    let second = serial.get();
    let last = rig.shown().order.photos.len() - 1;
    let t = rig.shown().layout.tile_rect(last).unwrap();
    right(&rig.app, rig.at(last, t.w / 2.0, t.h + 40.0));
    assert!(!rig.app.get_ctx_open());
    assert_eq!(serial.get(), second, "no menu, no serial");
}

/// What a photo's review data holds: its stars, its flag, its reject.
type Held = (i32, bool, bool);

/// One step on the open menu: a star of its row, one of its rows by its words, or a key.
#[derive(Clone, Copy, Debug)]
enum Press {
    Star(u8),
    Row(&'static str),
    Key(&'static str),
}

/// THE MENU ACTS ON WHAT IT SHOWS, IN EVERY STATE OF THE BADGE DATA (Codex review 61, C2). A right press on a tile that
/// is not chosen opens the single menu with the photo's saved stars, Flag and Reject (read through the saving manager
/// when the tile's badge data is not read yet). Each row and each key then acts FROM THAT VALUE: the shown star again
/// clears the stars, another star sets its own; the ticked Flag or Reject row and the P or X key take the mark off;
/// a digit key follows the person's "press again to clear" setting; 0 clears; Unmark and U clear the mark. Walked in
/// the three states of the tile's badge data, each photo in a folder of its own (a folder's badge data is one page):
/// ABSENT (the folder has no review data), PENDING (its review file holds the marks and the tile's badge data is not
/// read yet: the rig has no thumbnail service, so nothing is ever read) and READ (the same, and the read has landed:
/// `FolderRecord::set_marks`, the call the roll's service makes when a folder's review is read). The menu is left
/// open for six ticks of the window's timer before each step; the rows are pressed with the real pointer.
///
/// FALSIFIER (run red before the fix): `roll_menu.rs`, `act`: the single photo's step from the record's badge byte
/// again (`marks::act`), which is 0 while the badge data is unread: in the PENDING state the shown star sets the same
/// stars again and the ticked Flag row flags again.
#[test]
fn every_row_and_key_acts_from_the_value_the_menu_shows_in_each_state_of_the_badge_data() {
    const FLAGGED: Held = (3, true, false);
    const REJECTED: Held = (3, false, true);
    const NONE: Held = (0, false, false);
    // (what the review data holds, the "press again to clear" setting, the step, what it must hold after)
    let marked: Vec<(Held, bool, Press, Held)> = vec![
        (FLAGGED, false, Press::Star(3), (0, true, false)),
        (FLAGGED, false, Press::Star(4), (4, true, false)),
        (FLAGGED, false, Press::Row("Flag"), (3, false, false)),
        (FLAGGED, false, Press::Row("Reject"), (3, false, true)),
        (FLAGGED, false, Press::Row("Unmark"), (3, false, false)),
        (REJECTED, false, Press::Row("Reject"), (3, false, false)),
        (REJECTED, false, Press::Row("Flag"), (3, true, false)),
        (FLAGGED, true, Press::Key("3"), (0, true, false)),
        (FLAGGED, false, Press::Key("3"), (3, true, false)),
        (FLAGGED, false, Press::Key("4"), (4, true, false)),
        (FLAGGED, false, Press::Key("0"), (0, true, false)),
        (FLAGGED, false, Press::Key("p"), (3, false, false)),
        (FLAGGED, false, Press::Key("x"), (3, false, true)),
        (FLAGGED, false, Press::Key("u"), (3, false, false)),
        (REJECTED, false, Press::Key("x"), (3, false, false)),
        (REJECTED, false, Press::Key("p"), (3, true, false)),
    ];
    let unmarked: Vec<(Held, bool, Press, Held)> = vec![
        (NONE, false, Press::Star(3), (3, false, false)),
        (NONE, false, Press::Row("Flag"), (0, true, false)),
        (NONE, false, Press::Row("Reject"), (0, false, true)),
        (NONE, true, Press::Key("3"), (3, false, false)),
        (NONE, false, Press::Key("p"), (0, true, false)),
        (NONE, false, Press::Key("x"), (0, false, true)),
    ];
    for state in ["absent", "pending", "read"] {
        let cases = if state == "absent" { &unmarked } else { &marked };
        let mut shoots = vec!["a".to_string()];
        shoots.extend((0..cases.len()).map(|i| format!("f{i:02}")));
        let rig = Rig::over(&shoots, 2, 1280.0, 3600.0);
        rig.app.set_reveal_verb(crate::i18n::tr(crate::platform::PLATFORM.reveal_verb).into());
        wire_menu(&rig.app, &rig.view, rig.notices.clone(), SERIAL.with(Rc::clone));
        let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
        rig.app.on_key_typed(move |text, repeat| {
            let Some(app) = aw.upgrade() else { return };
            let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
            if crate::support::key_repeat_ignored(action, repeat) { return; }
            if app.invoke_menu_action(action.into(), true) { return; }
            if app.get_library_mounted() {
                if let Some(ask) = MarkAsk::of_action(action) { crate::roll_view::mark_key(&app, &v, ask, &n); }
            }
        });
        crate::clipboard::wire_context_stale(&rig.app, Rc::default(), Arc::new(std::sync::atomic::AtomicU64::new(0)), Rc::new(Cell::new(0)));
        rig.outline(0);
        if state != "absent" {
            for (i, (held, ..)) in cases.iter().enumerate() {
                let file = format!(r#"{{"photos":{{"p000001":{{"rating":{},"flag":{},"reject":{}}}}}}}"#, held.0, held.1, held.2);
                fs::write(rig.tree.root.join(format!("f{i:02}")).join(crate::support::SELECTION_FILE), file).unwrap();
            }
        }
        for (i, &(held, same_key_clear, press, want)) in cases.iter().enumerate() {
            let folder = format!("f{i:02}");
            let what = format!("{state}, {folder}: {held:?} then {press:?} (press again to clear: {same_key_clear})");
            let r = rig.rank_of(&folder, 1);
            let record = { let s = rig.shown(); s.folders[&s.order.photos[r].folder].record.clone() };
            if state == "read" {
                // The read lands, as the roll's service lands it.
                record.set_marks(1, held.0 as u8 | if held.1 { 8 } else { 0 } | if held.2 { 16 } else { 0 });
                assert_eq!(rig.bits(r), held.0 as u8 | if held.1 { 8 } else { 0 } | if held.2 { 16 } else { 0 }, "{what}: the badge data is read: the tile shows it");
            } else {
                assert_eq!(rig.bits(r), 0, "{what}: the badge data is not read: the tile shows nothing");
            }
            rig.app.set_same_key_clear(same_key_clear);
            rig.menu_left_open_on(r);
            assert_eq!((crate::photo_menu::facts(&rig.app).rating, crate::photo_menu::facts(&rig.app).flag, crate::photo_menu::facts(&rig.app).reject), held, "{what}: the menu shows the saved value");
            match press {
                Press::Star(n) => {
                    crate::test_rig::find(&rig.app, &format!("MainWindow::ctxmenu / PhotoMenuRow::s{n}")).into_iter().next().expect("the menu's star").mock_single_click(PointerEventButton::Left);
                    flush();
                }
                Press::Row(words) => rig.press_row(words),
                Press::Key(text) => rig.key(text),
            }
            assert!(!rig.app.get_ctx_open(), "{what}: the menu closed");
            rig.save();
            let saved = rig.tree.saved(&folder).and_then(|s| s.photos.get("p000001").map(|p| (i32::from(p.rating), p.flag, p.reject)));
            assert_eq!(saved.unwrap_or(NONE), want, "{what}: what the folder's review data holds after");
            if want == held && state == "pending" {
                // Nothing changed (the digit of the stars it has, "press again to clear" off): nothing is written, and
                // the tile's badge data stays as unread as it was.
                assert_eq!(rig.bits(r), 0, "{what}: no change, the badge data still unread: the tile shows nothing");
            } else {
                let bits = rig.bits(r);
                assert_eq!((i32::from(bits & 7), bits & 8 != 0, bits & 16 != 0), want, "{what}: the tile's badges after");
            }
            assert_eq!(rig.bits(0), 0, "{what}: the outlined photo untouched");
        }
    }
}

/// A NATIVE MENU-BAR COMMAND WITH THE MENU ON A LIBRARY TILE OPEN (Codex review 61, C7; the Mac's Photo menu). Flag, a
/// star, Reject and Unmark chosen from the menu bar while the roll's menu is open act on THAT MENU'S tile (never the
/// outlined photo, never the photo parked behind the Library) and close the menu, as the keys do; so does a turn (the
/// menu's Rotate rows, lit over the Library since the brief LTURN); a command queued for an earlier menu (another serial) or with no
/// menu open is discarded and closes the menu; with no menu open and none queued for, the command takes its ordinary
/// arm; a command that is not about a photo target (the grid's row) takes its ordinary arm and leaves the menu alone.
/// This runs the shared routing (`route_native_context_command`), which the macOS pump calls with every queued
/// command; the pump itself and AppKit's menu are macOS-only and are not run here.
///
/// FALSIFIER (run red before the fix): `menubar_model.rs`, `context_action`: only Copy and Undo (Flag takes its
/// ordinary arm, the photo view's `set-flag` on the parked photo).
#[test]
fn a_native_menu_bar_command_goes_to_the_open_roll_menu_s_tile_or_is_discarded() {
    use crate::{frame_control::{route_native_context_command as route, NativeRoute}, menubar_model as mm};
    let (rig, _stamp) = timed_rig(&["a", "b"], 4);
    let serial = SERIAL.with(Rc::clone);
    rig.outline(0);
    let r = rig.rank_of("b", 2);
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_FLAG, Some(serial.get()), serial.get()), NativeRoute::Taken, "Flag: the open menu takes it");
    assert_eq!((rig.bits(r), rig.bits(0)), (8, 0), "the menu's tile is flagged, not the outlined photo");
    assert!(!rig.app.get_ctx_open(), "and the menu closed, as after the P key");
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_RATE1 + 2, Some(serial.get()), serial.get()), NativeRoute::Taken, "3 stars");
    assert_eq!((rig.bits(r), rig.bits(0)), (8 | 3, 0));
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_REJECT, Some(serial.get()), serial.get()), NativeRoute::Taken, "Reject");
    assert_eq!((rig.bits(r), rig.bits(0)), (16 | 3, 0));
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_UNMARK, Some(serial.get()), serial.get()), NativeRoute::Taken, "Unmark");
    assert_eq!((rig.bits(r), rig.bits(0)), (3, 0));
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_RATE0, Some(serial.get()), serial.get()), NativeRoute::Taken, "no stars");
    assert_eq!((rig.bits(r), rig.bits(0)), (0, 0));
    // A turn: the roll menu's Rotate row. Taken, the menu's tile turns (not the outlined photo), the menu closes.
    let turns = |rank: usize| {
        let s = rig.shown();
        let key = s.order.photos[rank];
        let node = &s.folders[&key.folder];
        crate::library_persistence::sessions().unwrap().borrow().turn_of(node.record.folder, node.record.name(key.row as usize)).unwrap_or(0)
    };
    for (tag, want) in [(mm::TAG_ROT_RIGHT, 1), (mm::TAG_ROT_LEFT, 0)] {
        rig.menu_left_open_on(r);
        assert_eq!(route(&rig.app, tag, Some(serial.get()), serial.get()), NativeRoute::Taken, "a turn: the open menu takes it");
        assert_eq!((turns(r), turns(0)), (want, 0), "the menu's tile turned, not the outlined photo");
        assert!(!rig.app.get_ctx_open(), "and the menu closed, as after the R key");
    }
    rig.menu_left_open_on(r);
    // Not about a photo target: its ordinary arm, the menu left alone.
    assert_eq!(route(&rig.app, mm::TAG_GRID, Some(serial.get()), serial.get()), NativeRoute::Ordinary);
    assert!(rig.app.get_ctx_open());
    // Queued for an earlier menu: discarded, the menu closes, nothing is marked.
    assert_eq!(route(&rig.app, mm::TAG_FLAG, Some(serial.get().wrapping_sub(1)), serial.get()), NativeRoute::Discarded);
    assert!(!rig.app.get_ctx_open(), "a command of an earlier menu closes this one");
    assert_eq!((rig.bits(r), rig.bits(0)), (0, 0));
    // Queued with no menu open, a menu open now: discarded.
    rig.menu_left_open_on(r);
    assert_eq!(route(&rig.app, mm::TAG_FLAG, None, serial.get()), NativeRoute::Discarded);
    assert_eq!((rig.bits(r), rig.bits(0), rig.app.get_ctx_open()), (0, 0, false));
    // No menu open, none queued for: the ordinary arm.
    assert_eq!(route(&rig.app, mm::TAG_FLAG, None, serial.get()), NativeRoute::Ordinary);
}

// Stage 5, the interface part 2: the Review panel over the Library, on this rig.
#[path = "roll_review_tests.rs"]
mod review_rows;
// "Copy path" on a roll tile (30 November 2026), on this rig.
#[path = "roll_menu_copy_path_tests.rs"]
mod copy_path;
// MACTOP (8 December 2026): the Mac's Control-click (a Library tile's menu on this rig), the window drag with no
// release, the window buttons' moments.
#[path = "mac_top_tests.rs"]
mod mac_top;
// Copy and "Select new / edited" on the Library's photos (7 December 2026), on this rig.
#[path = "roll_copy_select_tests.rs"]
mod copy_select;

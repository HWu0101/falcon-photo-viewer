//! The Mac's menu bar, a trackpad pinch and a photo opened from Finder while the Library is shown (the owner, 7 December
//! 2026: "fix all 6"; then "do not gray out things when there are potential ways to give users more freedom" and "DO NOT
//! ADD UNNECESSARY RESTRICTIONS!"): `roll_menubar.rs`, `menubar_model::library_route`, `inspection::pinch`,
//! `clipboard::reveal_photos`, `roll_stand::opened`. The macOS handlers that call these decisions (`frame_control.rs`'s
//! menu-bar pump and `PinchGesture` arm, `folder_opening.rs`'s `mac_open_documents`, `transfers::menu_undo_kind`)
//! compile only for the Mac: these rows prove the decisions they call, on this rig (real generated folders, the real
//! manager, the real menus and the window's own input), on every host. A row presses a bar's row as the pump does
//! (the open menu first, `route_native_context_command`, then `menu_bar_command`) and compares what the bar said with
//! what the press did. Each row names the edit that makes it fail.
use super::*;
use super::menu_rows::{menu_rig, timed, SERIAL};
use crate::{
    frame_control::{route_native_context_command as route, NativeRoute},
    inspection::{self, Pinched, RollSize},
    library_file_ops::FileAct,
    menubar_model::{self as mm, MenuSnapshot, UndoKind},
    roll_stand,
    roll_view::{menu_bar_command, menu_bar_target},
    support::UndoArm,
    transfers::{library_top, undo_step, LibraryTop, UndoStep},
};

/// Every command row of the tree, submenus included (separators and the "No Recent Folders" placeholder have no
/// command of their own).
fn tags(s: &MenuSnapshot) -> Vec<i32> {
    fn walk(items: &[mm::ItemDef], out: &mut Vec<i32>) {
        for item in items {
            if item.tag != 0 && !item.separator { out.push(item.tag); }
            if let Some(sub) = &item.submenu { walk(sub, out); }
        }
    }
    let mut out = Vec::new();
    for (_, items) in mm::top_menus(s) { walk(&items, &mut out); }
    walk(&mm::app_menu_inserts(), &mut out);
    out
}

/// A row's title and checkmark.
fn row(s: &MenuSnapshot, tag: i32) -> (String, bool) {
    fn find(items: &[mm::ItemDef], tag: i32) -> Option<(String, bool)> {
        items.iter().find_map(|i| if i.tag == tag { Some((i.title.clone(), i.checked)) } else { i.submenu.as_deref().and_then(|s| find(s, tag)) })
    }
    mm::top_menus(s).iter().find_map(|(_, items)| find(items, tag)).unwrap_or_else(|| panic!("the row of tag {tag}"))
}

/// A photo view with a photo, a selection of twelve and one recent folder: the snapshot the Library's rows must ignore.
fn photo_view() -> MenuSnapshot {
    MenuSnapshot { has_photo: true, count: 5, at_fit: true, sel_count: 12, sel_rating: 4, rating: 5, flagged: true,
        trash_at_once: true, recents: vec!["/r/one".into()], ..Default::default() }
}

/// The bar as the tick builds it now: the app's reading of the Library (`menu_bar_target`), over a photo view that
/// would say otherwise, with Undo's step `undo` (the tick's `transfers::menu_undo_kind`).
fn bar(rig: &Rig, undo: UndoKind) -> MenuSnapshot {
    MenuSnapshot { library: Some(menu_bar_target(&rig.app, &rig.view).expect("the Library is shown")), undo, ..photo_view() }
}

/// Presses the bar's row `tag` as the macOS pump does: an open menu first (the command carries the serial of the menu
/// open when it was queued), then the Library's arm.
fn press(rig: &Rig, tag: i32) {
    let command = mm::library_route(tag, Some(&bar(rig, UndoKind::Other)));
    let serial = SERIAL.with(|s| s.get());
    let queued = (rig.app.get_ctx_open() || rig.app.get_sel_ctx_open()).then_some(serial);
    if route(&rig.app, tag, queued, serial) == NativeRoute::Ordinary {
        menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false);
    }
    flush();
}

/// Queue from the displayed bar, then let the next tick take in saved marks before it drains the command.
fn queued_mark(shown: &MenuSnapshot, tag: i32) -> impl FnOnce(&Rig) {
    assert!(mm::enabled_for(tag, shown), "the displayed row must be pressable");
    let command = mm::library_route(tag, Some(shown));
    move |rig| {
        assert!(menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false));
        flush();
    }
}

/// Recomputing the direction from the saved marks at dispatch reverses all four presses.
fn late_mark(tag: i32, sets: bool) {
    let rig = Rig::new(&["a"], 2);
    let (bit, mark, field, on, off) = if tag == mm::TAG_FLAG {
        (8, crate::MARK_FLAG, "flag", "Flag", "Unflag")
    } else {
        (16, crate::MARK_REJECT, "reject", "Reject", "Un-reject")
    };
    let snapshot = rig.shown();
    let mut photos = serde_json::Map::new();
    for photo in snapshot.file_photos() {
        let record = &photo.node().record;
        let name = record.name(photo.key().row as usize);
        if !sets { record.edit_marks(name, bit); }
        photos.insert(name.to_owned(), serde_json::json!({ (field): sets, "rating": 3 }));
    }
    fs::write(crate::support::review_write_target(&rig.tree.root.join("a")),
        serde_json::to_vec(&serde_json::json!({ "photos": photos })).unwrap()).unwrap();
    rig.ctrl("a");
    let shown = bar(&rig, UndoKind::None);
    assert!(crate::roll_view::reading_awaited());
    assert_eq!(row(&shown, tag), (crate::support::bulk_menubar_mark_title(on, off, 2, sets), !sets));
    let dispatch = queued_mark(&shown, tag);
    assert!(crate::roll_view::wait_for_the_reading(Duration::from_secs(60)));
    assert_eq!(row(&bar(&rig, UndoKind::None), tag), (crate::support::bulk_menubar_mark_title(on, off, 2, !sets), sets));
    let before = library_marks::undo_top();
    dispatch(&rig);
    let group = snapshot.chosen_marks(rig.view.borrow().choice().unwrap());
    assert_eq!(choice::group_values(&group), (vec![if sets { mark } else { 0 }; 2], vec![3; 2]));
    assert_eq!(library_marks::undo_top(), before, "both photos already match the command");
}

#[test]
fn library_bar_flag_survives_late_flags() { late_mark(mm::TAG_FLAG, true); }
#[test]
fn library_bar_unflag_survives_late_absence_of_flags() { late_mark(mm::TAG_FLAG, false); }
#[test]
fn library_bar_reject_survives_late_rejects() { late_mark(mm::TAG_REJECT, true); }
#[test]
fn library_bar_unreject_survives_late_absence_of_rejects() { late_mark(mm::TAG_REJECT, false); }

/// One photo's row always reads Flag or Reject and shows the photo's state by its check. The press does what the
/// displayed row promised: the unchecked row sets the mark, the checked row removes it (as a checked row does in the
/// photo view and in the tile's menu), each from the row as it was shown, not from the tile at the tick.
///
/// FALSIFIER: `menubar_model::library_route`, the one-photo arm always setting (`BarFlag(true)`): the checked row's
/// press keeps the mark and adds no undo step.
#[test]
fn library_bar_single_rows_set_when_unchecked_and_remove_when_checked() {
    let rig = Rig::new(&["a"], 1);
    rig.outline(0);
    for (tag, word, bit) in [(mm::TAG_FLAG, "Flag", 8), (mm::TAG_REJECT, "Reject", 16)] {
        let unchecked = bar(&rig, UndoKind::None);
        assert!(!row(&unchecked, tag).1, "{word}: unchecked at first");
        queued_mark(&unchecked, tag)(&rig);
        assert_eq!(rig.bits(0), bit, "{word}: the unchecked row sets the mark");
        let shown = bar(&rig, UndoKind::Other);
        assert_eq!(row(&shown, tag), (word.into(), true));
        // The row displayed unchecked, pressed again after the mark is there: it promised to set, so the mark stays.
        let before = library_marks::undo_top();
        queued_mark(&unchecked, tag)(&rig);
        assert_eq!(rig.bits(0), bit, "{word}: a press of the row as it was shown unchecked keeps the mark");
        assert_eq!(library_marks::undo_top(), before, "{word}: and adds no undo step");
        // The checked row removes it.
        queued_mark(&shown, tag)(&rig);
        assert_eq!(rig.bits(0), 0, "{word}: the checked row removes the mark");
        assert_ne!(library_marks::undo_top(), before, "{word}: one undo step for the removal");
    }
}

/// Gating either row on the tile's empty byte prevents the first press. The saved values are already writable.
fn late_clear(tag: i32, remaining: u8) {
    let rig = Rig::new(&["a"], 1);
    rig.outline(0);
    fs::write(crate::support::review_write_target(&rig.tree.root.join("a")),
        r#"{"photos":{"p000000":{"rating":4,"flag":true}}}"#).unwrap();
    assert_eq!(rig.bits(0), 0);
    let shown = bar(&rig, UndoKind::None);
    queued_mark(&shown, tag)(&rig);
    assert_eq!(rig.bits(0), remaining, "only the requested part of the saved review is cleared");
    let before = library_marks::undo_top().expect("one edit");
    queued_mark(&bar(&rig, UndoKind::Other), tag)(&rig);
    assert_eq!(library_marks::undo_top(), Some(before));
    assert!(rig.notices.borrow().is_empty() && rig.said.borrow().is_empty());
    rig.ctrl("z");
    assert_eq!(rig.bits(0), 8 | 4);
}

#[test]
fn library_bar_clear_rating_while_the_tile_is_empty() { late_clear(mm::TAG_RATE0, 8); }
#[test]
fn library_bar_unmark_while_the_tile_is_empty() { late_clear(mm::TAG_UNMARK, 4); }

/// The keys' no-change sentences would speak here. Only the menu bar's empty clears are silent.
#[test]
fn library_bar_empty_clears_are_silent_over_chosen_photos() {
    let rig = Rig::new(&["a"], 2);
    rig.ctrl("a");
    let shown = bar(&rig, UndoKind::None);
    let before = (rig.said.borrow().len(), library_marks::undo_top());
    for tag in [mm::TAG_RATE0, mm::TAG_UNMARK] {
        queued_mark(&shown, tag)(&rig);
    }
    assert_eq!((rig.said.borrow().len(), library_marks::undo_top()), before);
    assert!(rig.notices.borrow().is_empty());
}

/// Everything a press of a Library row can change: every photo's marks and turns, the roll's words, the place the roll
/// shows, the Delete key's door and the Undo key's (counted), the reveals, the dialog.
#[derive(Debug, PartialEq)]
struct Seen {
    bits: Vec<u8>,
    turns: Vec<u8>,
    said: usize,
    band: f32,
    deletes: u32,
    /// A delete asked of the Library's delete question (the menu's Delete rows, the key's door's own handler).
    asked_delete: bool,
    undos: u32,
    revealed: usize,
    confirm: i32,
}

/// The two doors a row of this file counts in place of their handlers: the Delete key's (`library-delete-key`) and
/// Ctrl+Z's (`undo`).
#[derive(Default, Clone)]
struct Doors {
    deletes: Rc<Cell<u32>>,
    undos: Rc<Cell<u32>>,
}

fn doors(rig: &Rig) -> Doors {
    let d = Doors::default();
    let c = d.deletes.clone();
    rig.app.on_library_delete_key(move || c.set(c.get() + 1));
    let c = d.undos.clone();
    rig.app.on_undo(move || c.set(c.get() + 1));
    crate::clipboard::wire_reveal(&rig.app);
    d
}

fn seen(rig: &Rig, d: &Doors) -> Seen {
    let s = rig.shown();
    let sessions = crate::library_persistence::sessions().expect("the rig's manager");
    let turns = (0..s.order.photos.len()).map(|rank| {
        let key = s.order.photos[rank];
        let node = &s.folders[&key.folder];
        sessions.borrow().turn_of(node.record.folder, node.record.name(key.row as usize)).unwrap_or(0)
    }).collect();
    Seen {
        bits: (0..s.order.photos.len()).map(|r| rig.bits(r)).collect(),
        turns,
        said: rig.said.borrow().len(),
        band: rig.app.get_roll_band_y(),
        deletes: d.deletes.get(),
        asked_delete: crate::library_file_ops::take_delete_asked(),
        undos: d.undos.get(),
        revealed: crate::clipboard::REVEALED.with(|r| r.borrow().len()),
        confirm: rig.app.get_confirm_kind(),
    }
}

/// For rows whose availability follows whether a press has an effect, compare the two. `said` names the state.
fn lit_exactly_when_it_acts(rig: &Rig, d: &Doors, tag: i32, said: &str) -> bool {
    let lit = mm::enabled_for(tag, &bar(rig, UndoKind::Other));
    let before = seen(rig, d);
    press(rig, tag);
    let after = seen(rig, d);
    assert_eq!(lit, before != after, "{said}: the row of tag {tag} is lit {lit} and its press {}",
        if before == after { "did nothing".to_string() } else { format!("did something: {before:?} -> {after:?}") });
    lit
}

/// THE TABLE: what every row of the bar is while the Library is shown. Marks use the keys' targets with the bar's
/// direction and silent empty clears, Rotate Left and Right its Shift+R and R, Move to Trash its Delete key, Undo its Ctrl+Z,
/// Reveal its reveal of the keys' photos, Sync ratings to XMP the Review panel's switch, the Sort rows its title bar's
/// sort menu; Zoom 1:1, Zoom to Fit, the info panel row, Photo Grid, Filmstrip and Compare A|B open a photo in the
/// photo view and are done there; Copy is its Ctrl+C; Swap, Pin and every other row keep the photo view's own rule. No
/// row is held. The Sort rows are lit with no photo parked behind the Library.
///
/// FALSIFIER (run red): `menubar_model.rs`, `library_route`: the `TAG_COPY` arm left out (Copy falls to the photo view's
/// own rule, `LibraryRoute::Ordinary`).
#[test]
fn every_row_of_the_bar_in_the_library_is_its_key_or_its_own() {
    use mm::*;
    let mut want: Vec<(i32, LibraryRoute)> = vec![
        (TAG_RATE0, LibraryRoute::Mark(MarkAsk::BarClearRating)), (TAG_FLAG, LibraryRoute::Mark(MarkAsk::BarFlag(true))),
        (TAG_REJECT, LibraryRoute::Mark(MarkAsk::BarReject(true))), (TAG_UNMARK, LibraryRoute::Mark(MarkAsk::BarUnmark)),
        (TAG_ROT_LEFT, LibraryRoute::Turn(-1)), (TAG_ROT_RIGHT, LibraryRoute::Turn(1)), (TAG_TRASH, LibraryRoute::Delete),
        (TAG_UNDO, LibraryRoute::Undo), (TAG_REVEAL, LibraryRoute::Reveal), (TAG_XMP, LibraryRoute::Xmp),
        (TAG_SORT_ASC, LibraryRoute::Sort(SORT_ASCENDING)), (TAG_SORT_DESC, LibraryRoute::Sort(SORT_DESCENDING)),
    ];
    for n in 1..=5 {
        want.push((TAG_RATE1 + n - 1, LibraryRoute::Mark(MarkAsk::Rate(n))));
    }
    for m in 0..=6 { want.push((TAG_SORT_M0 + m, LibraryRoute::Sort(m))); }
    want.push((TAG_COPY, LibraryRoute::Copy));
    use crate::view_rows::ViewRow;
    for (t, row) in [(TAG_ZOOM_11, ViewRow::ZoomOne), (TAG_ZOOM_FIT, ViewRow::ZoomFit), (TAG_INFO_PANEL, ViewRow::Info),
        (TAG_GRID, ViewRow::Grid), (TAG_FILM, ViewRow::Film), (TAG_COMPARE, ViewRow::Compare)] {
        want.push((t, LibraryRoute::Open(row)));
    }
    // No photo parked behind the Library; the Library's sort (`ordinary-sort-enabled` off).
    let photo = MenuSnapshot { has_photo: false, library_sort: true, ..photo_view() };
    let lib = MenuSnapshot { library: Some(LibraryBar { target: LibraryTarget::One { bits: 0 }, acts: !0, menu: false, reveal: 1 }), ..photo.clone() };
    let all = tags(&photo);
    for &(t, _) in &want { assert!(all.contains(&t), "tag {t} is a row of the bar"); }
    for &t in &all {
        let route = want.iter().find(|(w, _)| *w == t).map_or(LibraryRoute::Ordinary, |&(_, r)| r);
        assert_eq!(library_route(t, Some(&lib)), route, "tag {t} ({})", row(&lib, t).0);
    }
    for &t in &all {
        if let LibraryRoute::Sort(_) = library_route(t, Some(&lib)) {
            assert!(enabled_for(t, &lib) || t == TAG_SORT_M0 + 7, "tag {t}: Sort is lit with no photo parked");
        }
    }
    assert!(enabled_for(TAG_SORT_PARENT, &lib), "the Sort menu is lit with no photo parked behind the Library");
    // A Library row is lit by its bit alone (`library_bit`), and the bar follows a change of it.
    for &t in &all {
        if let Some(b) = library_bit(t) {
            let off = MenuSnapshot { library: Some(LibraryBar { acts: !b, ..lib.library.unwrap() }), ..lib.clone() };
            assert!(!enabled_for(t, &off), "tag {t} dark without its bit");
            assert_ne!(tick_fingerprint(&off, 0, 0), tick_fingerprint(&lib, 0, 0), "tag {t}: the bar is rebuilt");
        }
    }
    assert_ne!(tick_fingerprint(&lib, 0, 0), tick_fingerprint(&photo, 0, 0), "entering the Library rebuilds the bar");
}

/// SWAP AND PIN ARE ALWAYS USABLE (the owner, 7 December 2026: "why restrict it at all they should always be usable"):
/// with the Library shown they take their own arm, the photo view's Compare, lit by its own rule (a Compare to swap or
/// pin in, no dialog), exactly as with the photo view shown.
///
/// FALSIFIER (run red): `menubar_model.rs`, `enabled_for`: `TAG_SWAP | TAG_PIN` back in the Library's held list.
#[test]
fn swap_and_pin_are_the_photo_view_s_compare_wherever_the_bar_is() {
    use mm::*;
    for compare in [true, false] {
        let photo = MenuSnapshot { compare, ..photo_view() };
        let lib = MenuSnapshot { library: Some(LibraryBar::default()), ..photo.clone() };
        for t in [TAG_SWAP, TAG_PIN] {
            assert_eq!(enabled_for(t, &lib), compare, "tag {t} in the Library: lit with a Compare to act in");
            assert_eq!(library_route(t, Some(&lib)), LibraryRoute::Ordinary, "tag {t} takes its own arm");
            assert_eq!(enabled_for(t, &lib), enabled_for(t, &photo), "tag {t}: the same as in the photo view");
            assert_eq!(row(&lib, t), row(&photo, t), "tag {t}: the same words");
        }
        let modal = MenuSnapshot { modal: true, ..lib.clone() };
        assert!(!enabled_for(TAG_SWAP, &modal), "a dialog stops it, as in the photo view");
    }
    let rig = Rig::new(&["a"], 4);
    for t in [mm::TAG_SWAP, mm::TAG_PIN] {
        let command = library_route(t, Some(&bar(&rig, UndoKind::None)));
        assert!(!menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false), "tag {t}: its own arm runs in the Library");
    }
}

/// ONLY THE OUTLINED PHOTO: Clear Rating and Unmark stay lit even when empty.
/// A star the photo has is dark while a re-press
/// does not clear (the person's setting) and lit when it does; the outlined photo out of view lights every mark row (the
/// first press brings it into view, as the key's); a dialog darkens them all; Move to Trash and Undo are dark while a
/// panel or menu is open (their keys' gate), Reveal is lit and reveals the photo. The words are its own: singular, its
/// stars and flag checked, never the parked photo's.
///
/// FALSIFIERS: gating either clear on the tile's marks, or the Undo arm without `!app.get_popup_open()`.
#[test]
fn with_only_the_outlined_photo_empty_clears_stay_lit_and_other_rows_keep_their_gates() {
    use mm::*;
    let rig = menu_rig(&["a", "b"], 40);
    let d = doors(&rig);
    rig.app.set_same_key_clear(false);
    let r = rig.rank_of("a", 1);
    rig.outline(r);
    let b = menu_bar_target(&rig.app, &rig.view).unwrap();
    assert_eq!((b.target, b.menu, b.reveal), (LibraryTarget::One { bits: 0 }, false, 1));
    let s = bar(&rig, UndoKind::Other);
    assert_eq!(row(&s, TAG_FLAG), ("Flag".into(), false), "the outlined photo's own words, not the parked photo's flag");
    assert_eq!(row(&s, TAG_REVEAL).0, crate::i18n::tr(crate::platform::PLATFORM.reveal_verb), "Reveal for one photo");
    assert!(!row(&s, TAG_RATE5).1, "not the parked photo's five stars");
    for tag in [TAG_RATE0, TAG_UNMARK] {
        let before = seen(&rig, &d);
        assert!(enabled_for(tag, &s));
        press(&rig, tag);
        assert_eq!(seen(&rig, &d), before, "nothing to clear: silent");
    }
    for (tag, state) in [(TAG_FLAG, "unflagged"), (TAG_UNMARK, "flagged"),
        (TAG_RATE1 + 2, "no stars"), (TAG_RATE1 + 2, "three stars, re-press keeps"), (TAG_REJECT, "three stars"),
        (TAG_ROT_RIGHT, "turned none"), (TAG_ROT_LEFT, "turned once")] {
        lit_exactly_when_it_acts(&rig, &d, tag, state);
    }
    assert!(!mm::enabled_for(TAG_RATE1 + 2, &bar(&rig, UndoKind::Other)), "three stars and a re-press keeps them: dark");
    rig.app.set_same_key_clear(true);
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_RATE1 + 2, "three stars, re-press clears"), "lit when it clears");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_TRASH, "no menu open"), "Move to Trash: its key's door");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_UNDO, "no menu open"), "Undo: its key's door");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_REVEAL, "one photo"));
    assert_eq!(crate::clipboard::REVEALED.with(|x| x.borrow_mut().drain(..).collect::<Vec<_>>()),
        vec![vec![rig.tree.root.join("a").join("p000001.jpg")]], "Reveal: the outlined photo's own file, at once");
    // A panel open (the events panel): Move to Trash and Undo are dark, as their keys do nothing; the marks still act.
    rig.app.set_notif_open(true);
    flush();
    assert!(!lit_exactly_when_it_acts(&rig, &d, TAG_TRASH, "the events panel open"));
    assert!(!lit_exactly_when_it_acts(&rig, &d, TAG_UNDO, "the events panel open"));
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_FLAG, "the events panel open"), "a mark key still acts");
    rig.app.set_notif_open(false);
    flush();
    // Out of view: every mark row is lit, and its press brings the photo into view and marks nothing.
    let far = rig.shown().order.photos.len() - 1;
    rig.outline(far);
    for tag in [TAG_UNMARK, TAG_RATE0] {
        let shown = rig.shown();
        rig.view.borrow_mut().moved_to(&rig.app, &shown, 0);
        rig.outline(far);
        assert!(lit_exactly_when_it_acts(&rig, &d, tag, "the outlined photo out of view"), "lit: the press scrolls");
        assert_eq!(rig.bits(far), 0, "and marks nothing");
    }
    // A dialog: every row dark, and no press acts.
    rig.app.set_settings_open(true);
    flush();
    for tag in [TAG_FLAG, TAG_RATE0, TAG_UNMARK, TAG_RATE1, TAG_ROT_RIGHT, TAG_TRASH, TAG_UNDO, TAG_REVEAL] {
        assert!(!lit_exactly_when_it_acts(&rig, &d, tag, "a dialog open"), "a dialog darkens tag {tag}");
    }
    rig.app.set_settings_open(false);
    flush();
    // A text field being typed in: every row dark.
    rig.app.set_folders_find_typing(true);
    assert_eq!(menu_bar_target(&rig.app, &rig.view).unwrap().acts, 0, "typing in the Folders panel's field: every row dark");
    rig.app.set_folders_find_typing(false);
}

/// WITH CHOSEN PHOTOS (three, in two folders, the outlined photo not among them): every row speaks of the three, in the
/// counted words and with the direction a press takes, and is lit exactly when its press acts: Flag flags the three
/// (then the row says Unflag and is checked), a star asks the keys' question, Unmark clears, Rotate turns the three,
/// Reveal asks first (several folders), Move to Trash knocks on the Delete key's door. The outlined photo is never
/// touched.
///
/// FALSIFIER (run red): `menubar_model.rs`, `photo_rows`: the group's `sel_flag_sets` from `reject_sets`.
#[test]
fn with_chosen_photos_each_row_speaks_of_them_and_is_lit_exactly_when_its_press_acts() {
    use mm::*;
    let rig = menu_rig(&["a", "b"], 4);
    let d = doors(&rig);
    rig.outline(rig.rank_of("a", 0));
    let picks = [rig.rank_of("a", 2), rig.rank_of("b", 0), rig.rank_of("b", 3)];
    for &p in &picks { rig.click_with(p, true, false); }
    let s = bar(&rig, UndoKind::Other);
    assert_eq!(s.library.unwrap().target, LibraryTarget::Group { n: 3, flag_sets: true, reject_sets: true, uniform: 0 });
    assert_eq!(row(&s, TAG_FLAG), (crate::support::bulk_menubar_mark_title("Flag", "Unflag", 3, true), false));
    assert_eq!(row(&s, TAG_REVEAL).0, crate::support::reveal_label(3), "Reveal counts the three");
    for (tag, n_words) in [(TAG_UNMARK, "Unmark 3 Photos"), (TAG_ROT_RIGHT, "Rotate 3 Photos Right"), (TAG_TRASH, "Delete 3 Photos…")] {
        assert!(row(&s, tag).0.starts_with(n_words), "tag {tag}: {}", row(&s, tag).0);
    }
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_FLAG, "three unflagged"));
    assert!(picks.iter().all(|&p| rig.bits(p) == 8), "the three flagged");
    assert_eq!(rig.last_said(), "Flagged 3 photos");
    let s = bar(&rig, UndoKind::Other);
    assert_eq!(row(&s, TAG_FLAG), (crate::support::bulk_menubar_mark_title("Flag", "Unflag", 3, false), true), "Unflag 3, checked");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_RATE1 + 3, "three flagged"));
    assert_eq!(rig.last_said(), crate::support::bulk_rate_ask(3, 4), "the keys' question");
    let _ = crate::support::take_bulk_ask();
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_UNMARK, "three flagged"));
    assert!(picks.iter().all(|&p| rig.bits(p) == 0), "Unmark cleared the three");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_ROT_RIGHT, "three unturned"));
    assert_eq!(rig.last_said(), crate::support::bulk_rotate_sentence(3, true, 0, 0, 0), "R turned the three");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_TRASH, "no menu open"));
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_REVEAL, "three photos in two folders"));
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32, "asked first");
    rig.app.invoke_confirm_answer(rig.app.global::<ui::ConfirmVia>().get_escape());
    assert_eq!(rig.bits(rig.rank_of("a", 0)), 0, "the outlined photo untouched");
}

/// WITH A TILE'S RIGHT-CLICK MENU OPEN (rule 1): the rows the menu has speak of the menu's photos and are lit exactly
/// when the menu's own row would act (`photo_menu::command_acts`, the gates and row its press runs): on a tile beside
/// two chosen photos, the tile alone (Unmark dark on it unmarked, as its menu dims it; Flag flags it, not the chosen
/// two); on a chosen tile, the two, in the menu's counted direction. Reveal stays the keys' photos (the two chosen).
///
/// FALSIFIER (run red): `roll_menubar.rs`, `menu_bar_target`: the menu's arm dropped (the rows read the keys' photos
/// with a menu open: the bar says "Flag 2 Photos" over a menu on one tile).
#[test]
fn with_a_tile_s_menu_open_each_row_speaks_of_the_menu_s_photos_and_is_lit_as_its_row() {
    use mm::*;
    let (rig, _stamp) = timed(menu_rig(&["a", "b"], 4));
    let d = doors(&rig);
    rig.outline(0);
    let (c1, c2, r) = (rig.rank_of("a", 1), rig.rank_of("a", 2), rig.rank_of("b", 2));
    for p in [c1, c2] { rig.click_with(p, true, false); }
    rig.menu_left_open_on(r);
    let s = bar(&rig, UndoKind::Other);
    let lib = s.library.unwrap();
    assert_eq!((lib.target, lib.menu, lib.reveal), (LibraryTarget::One { bits: 0 }, true, 2), "the menu's one tile; Reveal the keys' two");
    assert_eq!(row(&s, TAG_FLAG).0, "Flag", "singular: the menu's tile");
    assert!(!lit_exactly_when_it_acts(&rig, &d, TAG_UNMARK, "a menu on an unmarked tile"), "dark, as the menu's Unmark row");
    assert!(rig.app.get_ctx_open(), "its dimmed row takes the command and the menu stays");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_FLAG, "a menu on an unmarked tile"));
    assert_eq!((rig.bits(r), rig.bits(c1), rig.bits(c2)), (8, 0, 0), "the menu's tile flagged, not the chosen two");
    rig.menu_left_open_on(r);
    assert_eq!(bar(&rig, UndoKind::Other).library.unwrap().target, LibraryTarget::One { bits: 8 }, "its check follows");
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_UNMARK, "a menu on a flagged tile"));
    rig.menu_left_open_on(c1);
    let s = bar(&rig, UndoKind::Other);
    assert_eq!(s.library.unwrap().target, LibraryTarget::Group { n: 2, flag_sets: true, reject_sets: true, uniform: 0 });
    assert_eq!(row(&s, TAG_FLAG).0, crate::support::bulk_menubar_mark_title("Flag", "Unflag", 2, true));
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_FLAG, "a menu on a chosen tile"));
    assert_eq!((rig.bits(c1), rig.bits(c2), rig.bits(r)), (8, 8, 0), "the menu's two flagged");
    rig.menu_left_open_on(c1);
    assert!(lit_exactly_when_it_acts(&rig, &d, TAG_TRASH, "a menu on a chosen tile"), "its own counted Delete row");
    rig.app.set_confirm_kind(0);
    rig.menu_left_open_on(r);
    let undo_row = crate::photo_menu::view(crate::photo_menu::Row::Undo, crate::photo_menu::Source::LibraryTile,
        &crate::photo_menu::facts(&rig.app), &rig.app.get_menu_live()).enabled;
    assert_eq!(mm::enabled_for(TAG_UNDO, &bar(&rig, UndoKind::None)), undo_row, "Undo is the menu's Undo row");
}

/// THE CHOSEN PHOTOS' WORD IS THE SAVED VALUES' (rule 4): every photo of two folders is flagged in its folder's review
/// data, no tile has read its badge and no editing session is open: Ctrl+A, and the bar first says "Flag" as the tiles
/// show, while the saved values are read off the window's thread; once that reading is in it says "Unflag", and its
/// press unflags them all. Reading the rows changed nothing in the Library: no editing session opened, the choice's
/// revision is the one it was, and a hundred more readings walk the chosen photos no more.
///
/// FALSIFIER (run red): `roll_menubar.rs`, `work_out`: no ask of the reader (the bar keeps "Flag" over saved flags).
#[test]
fn the_chosen_photos_word_follows_their_saved_marks_read_off_the_window_s_thread() {
    use mm::*;
    let rig = Rig::over(&["a".to_string(), "b".to_string()], 300, 1280.0, 800.0);
    for f in ["a", "b"] {
        let body: Vec<String> = (0..300).map(|i| format!("\"p{i:06}\":{{\"flag\":true}}")).collect();
        fs::write(rig.tree.root.join(f).join(crate::support::SELECTION_FILE), format!("{{\"photos\":{{{}}}}}", body.join(","))).unwrap();
    }
    let far = rig.rank_of("b", 299);
    assert_eq!(rig.bits(far), 0, "b's badges are not read: its tile shows no flag");
    rig.ctrl("a");
    let sessions = || crate::library_persistence::sessions().unwrap().borrow().open_sessions();
    let (open, revision) = (sessions(), rig.view.borrow().choice().unwrap().revision());
    let first = menu_bar_target(&rig.app, &rig.view).unwrap().target;
    assert!(matches!(first, LibraryTarget::Group { n: 600, .. }), "{first:?}");
    assert!(crate::roll_view::reading_awaited(), "the saved values are asked of the reader, off the window's thread");
    assert!(crate::roll_view::wait_for_the_reading(Duration::from_secs(60)), "the saved values were read");
    for _ in 0..100 { let _ = menu_bar_target(&rig.app, &rig.view); }
    let s = bar(&rig, UndoKind::Other);
    assert_eq!(s.library.unwrap().target, LibraryTarget::Group { n: 600, flag_sets: false, reject_sets: true, uniform: 0 });
    assert_eq!(row(&s, TAG_FLAG), (crate::support::bulk_menubar_mark_title("Flag", "Unflag", 600, false), true), "Unflag 600");
    assert_eq!((sessions(), rig.view.borrow().choice().unwrap().revision()), (open, revision), "the reading changed nothing");
    queued_mark(&s, TAG_FLAG)(&rig);
    assert_eq!(rig.last_said(), "Unflagged 600 photos", "the press did what the row said");
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos.values().all(|p| !p.flag), "and unflagged in b's review data");
}

/// THE UNDO ROW (rule 3) says and enables what Ctrl+Z does, from the step the key itself takes (`transfers::undo_step`,
/// the one decision of `undo` and of `menu_undo_kind`): in the Library it is dark exactly when the key does nothing
/// (nothing to take back, or the Library's own delete or move still on its way, which nothing can take back yet), and
/// it never says "Undo Delete": the plain "Undo" (the key there holds a delete of the photo view's and says the held
/// notice; the Library's own delete it brings back, under the same plain word). The photo view's words are as before.
///
/// FALSIFIERS (run red): `menubar_model.rs`, `library_undo_kind`: `UndoKind::Delete` for `HeldInLibrary` (the row
/// promises a delete the press holds); `UndoStep::LibraryFilesOnTheirWay` left out of the dark steps (the row is lit
/// for a press that does nothing, "lit exactly when the key acts").
#[test]
fn the_undo_row_says_and_enables_what_ctrl_z_does_in_the_library() {
    use mm::*;
    let cull = crate::support::UndoEntry::Cull { id: crate::identity::ShotIndex::first(1).id_at(0).expect("an id"), rating: 0, mark: 0 };
    let arms = [None, Some(UndoArm::Stack(4)), Some(UndoArm::Delete(4)), Some(UndoArm::Move(4))];
    // The Library's own newest delete or move: none; an offered delete older than the photo view's act; an offered move
    // and a delete still on its way, both newer than it.
    let files = [
        None,
        Some(FileAct { recover: true, seq: 3, offered: true }),
        Some(FileAct { recover: false, seq: 8, offered: true }),
        Some(FileAct { recover: true, seq: 8, offered: false }),
    ];
    let mut seen_steps = Vec::new();
    for stash in [false, true] {
        for marks in [None, Some(2), Some(9)] {
            for file in files {
                for arm in arms {
                    for several in [false, true] {
                        for top in [None, Some(&cull)] {
                            let step = undo_step(stash, library_top(marks, file, true), arm, None, several, top, true);
                            seen_steps.push(step);
                            let kind = library_undo_kind(step);
                            let s = MenuSnapshot { library: Some(LibraryBar { acts: !0, ..Default::default() }), undo: kind, ..photo_view() };
                            let acts = !matches!(step, UndoStep::NothingInLibrary | UndoStep::LibraryFilesOnTheirWay);
                            assert_eq!(enabled_for(TAG_UNDO, &s), acts, "{step:?}: lit exactly when the key acts");
                            assert_eq!(row(&s, TAG_UNDO).0, "Undo", "{step:?}: never a delete the press does not undo");
                        }
                    }
                }
            }
        }
    }
    for want in [UndoStep::Waits, UndoStep::Library, UndoStep::LibraryFiles { recover: true, seq: 3 }, UndoStep::LibraryFiles { recover: false, seq: 8 },
                 UndoStep::LibraryFilesOnTheirWay, UndoStep::HeldSeveral, UndoStep::PhotoInLibrary, UndoStep::HeldInLibrary, UndoStep::NothingInLibrary] {
        assert!(seen_steps.contains(&want), "the states reach {want:?}");
    }
    let marks = |seq| Some(LibraryTop::Marks(seq));
    assert_eq!(undo_step(false, None, Some(UndoArm::Delete(4)), None, false, None, true), UndoStep::HeldInLibrary);
    assert_eq!(undo_step(false, marks(9), Some(UndoArm::Delete(4)), None, false, None, true), UndoStep::Library, "the newer Library act first");
    assert_eq!(undo_step(false, None, Some(UndoArm::Delete(4)), None, false, None, false), UndoStep::PhotoView);
    assert!(undo_kind_for(Some(UndoArm::Delete(4)), false) == UndoKind::Delete, "the photo view's rule is as before");
    assert!(undo_kind_for(None, true) == UndoKind::Delete);
}

/// THE PHOTO VIEW IS AS BEFORE: with the Library not shown, the bar has no Library reading (its rows are the photo view's
/// own), and every command takes its own arm: nothing is marked in the roll parked behind.
///
/// FALSIFIER (run red): `roll_menubar.rs`, `menu_bar_command`: drop the first line (the Library's arms run in the photo
/// view).
#[test]
fn in_the_photo_view_the_bar_s_rows_are_its_own() {
    let rig = Rig::new(&["a"], 4);
    let d = doors(&rig);
    let r = rig.rank_of("a", 1);
    rig.outline(r);
    library(&rig.app, false);
    assert_eq!(menu_bar_target(&rig.app, &rig.view), None);
    let s = photo_view();
    assert_eq!(row(&s, mm::TAG_REVEAL).0, crate::i18n::tr(crate::platform::PLATFORM.reveal_verb), "its own singular row");
    for t in tags(&s) {
        assert!(!menu_bar_command(&rig.app, &rig.view, &rig.notices, mm::library_route(t, Some(&s)), false), "tag {t}: the photo view's own arm");
    }
    assert_eq!((rig.bits(r), d.deletes.get(), d.undos.get()), (0, 0, 0), "nothing of the Library ran");
    library(&rig.app, true);
}

/// REVEAL (the owner, 7 December 2026: "if one selected multiple photos just send a notification asking if they really
/// want to open x photos in y folders"), from the bar and from a tile's right-click menu alike: one photo is revealed
/// at once; several in one folder at once, selected in that folder's one window; several in more than one folder are
/// asked about first (the dialog's kind 10, its words below), Cancel does nothing, Reveal (or Enter) opens one window for
/// each folder, in the roll's order, its photos selected. The counted right-click row is never dimmed. The photos'
/// files do not exist at all in this rig (nothing could be read, let alone downloaded): the reveal only names them.
///
/// FALSIFIER (run red): `clipboard.rs`, `reveal_photos`: `groups.len() <= 1` made `groups.len() <= 2` (two folders are
/// revealed without the question).
#[test]
fn reveal_asks_before_photos_of_several_folders_and_opens_one_window_a_folder() {
    use mm::*;
    let (rig, _stamp) = timed(menu_rig(&["a", "b"], 4));
    let _d = doors(&rig);
    let root = rig.tree.root.clone();
    let p = |f: &str, n: u32| root.join(f).join(format!("p{n:06}.jpg"));
    let take = || crate::clipboard::REVEALED.with(|x| x.borrow_mut().drain(..).collect::<Vec<_>>());
    let enter = || rig.app.invoke_confirm_answer(rig.app.global::<ui::ConfirmVia>().get_enter());
    let escape = || rig.app.invoke_confirm_answer(rig.app.global::<ui::ConfirmVia>().get_escape());
    assert!(!p("a", 0).exists(), "the rig's photos have no files: nothing can be read or downloaded");
    let _ = take();
    // The bar: two photos of one folder, at once.
    for (f, n) in [("a", 3), ("a", 0)] { rig.click_with(rig.rank_of(f, n), true, false); }
    assert_eq!(row(&bar(&rig, UndoKind::Other), TAG_REVEAL).0, crate::support::reveal_label(2));
    press(&rig, TAG_REVEAL);
    assert_eq!((take(), rig.app.get_confirm_kind()), (vec![vec![p("a", 0), p("a", 3)]], 0), "one window, in the roll's order, no question");
    // The bar: three photos in two folders, asked; Cancel; then Enter answers Reveal.
    rig.click_with(rig.rank_of("b", 1), true, false);
    press(&rig, TAG_REVEAL);
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32);
    let told = crate::test_rig::confirm_state().told().reveal_question;
    let words = crate::clipboard::reveal_words(2, crate::i18n::tr(crate::platform::PLATFORM.file_manager));
    assert_eq!((told.photos, told.title.to_string(), told.body.to_string()), (3, words.0, words.1), "3 photos in 2 folders");
    assert!(take().is_empty(), "nothing before the answer");
    escape();
    assert_eq!((take(), rig.app.get_confirm_kind()), (Vec::<Vec<PathBuf>>::new(), 0), "Cancel: nothing");
    press(&rig, TAG_REVEAL);
    enter();
    assert_eq!(take(), vec![vec![p("a", 0), p("a", 3)], vec![p("b", 1)]], "Enter answers Reveal: a window a folder, the roll's order");
    // The right-click menu's counted row, on a chosen tile: never dimmed; the same question, its Reveal button.
    rig.menu_left_open_on(rig.rank_of("b", 1));
    let words = crate::support::reveal_label(3);
    assert!(rig.row_enabled(&words), "the counted row is lit across two folders");
    rig.press_row(&words);
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32, "asked first");
    let reveal_button = crate::test_rig::confirm_state().published().buttons.iter().position(|b| b.text == "Reveal").expect("a Reveal button");
    rig.app.invoke_confirm_answer(reveal_button as i32);
    assert_eq!(take(), vec![vec![p("a", 0), p("a", 3)], vec![p("b", 1)]]);
    // One photo from its menu: at once.
    rig.ctrl("d");
    rig.menu_left_open_on(rig.rank_of("b", 2));
    rig.press_row(crate::i18n::tr(crate::platform::PLATFORM.reveal_verb));
    assert_eq!(take(), vec![vec![p("b", 2)]]);
    // The grouping itself: by folder, in the order of each folder's first photo.
    let paths = vec![p("b", 1), p("a", 0), p("b", 0), p("a", 2)];
    assert_eq!(crate::clipboard::reveal_groups(&paths), vec![vec![p("b", 1), p("b", 0)], vec![p("a", 0), p("a", 2)]]);
}

/// THE QUESTION'S WORDS (the main session's, 7 December 2026, told to the owner): the photos in the accent, then "photos
/// in {n} folders → reveal in Finder" on a Mac ("… in Explorer" on Windows: the file manager's name as the row's label
/// takes it, handed in here for each platform), the body in the owner's words of 13 December 2026, "Shows each folder in
/// Finder, with its photos selected." (Explorer on Windows), the buttons Cancel and Reveal, Enter answering Reveal.
///
/// FALSIFIER (run red): `clipboard.rs`, `reveal_words`: the body's `file_manager = file_manager` given the folders'
/// count instead.
#[test]
fn the_reveal_question_says_the_photos_the_folders_and_the_file_manager() {
    use crate::confirm_dialog::{spec, ConfirmAnswer, ConfirmKind, Facts, RevealAsked, Told};
    for manager in ["Finder", "Explorer"] {
        let (title, body) = crate::clipboard::reveal_words(3, manager);
        let f = Facts { told: Told { reveal_question: RevealAsked { photos: 7, title: title.into(), body: body.into() }, ..Told::default() }, ..Facts::default() };
        let s = spec(ConfirmKind::RevealFolders, &f);
        assert_eq!((s.show_count, s.count, s.count_tone), (true, 7, ui::ConfirmCountTone::Accent));
        assert_eq!(s.title.as_str(), format!("photos in 3 folders → reveal in {manager}"));
        assert_eq!(s.body.as_str(), format!("Shows each folder in {manager}, with its photos selected."));
        let buttons: Vec<(&str, bool)> = s.buttons.iter().map(|b| (b.text.as_str(), b.primary)).collect();
        assert_eq!(buttons, vec![("Cancel", false), ("Reveal", true)]);
        assert_eq!(s.enter, ConfirmAnswer::Primary, "Enter answers Reveal");
    }
}

/// THE PINCH REACHES WHAT CTRL WITH THE WHEEL REACHES (the brief's part b): at each place of the window, a pinch
/// (`inspection::pinch`, its probe through the window's own input) and a real Ctrl + wheel step change the tile size
/// alike, at the same point of the roll (the anchor), or are both refused: over a tile before any hover was reported,
/// over the bottom bar and at the open Sort menu's place (both reach the roll), over the Folders panel and over the
/// title bar (both refused). With no place of the
/// pointer known at all, the middle of the roll's view. Fingers apart make the tiles larger, one column a step, and the
/// photo's zoom is never asked in the Library.
///
/// FALSIFIER (run red): `roll.slint`, the pointer layer's `scroll-event`: drop the `pinch-probe` line (the pinch is
/// refused where the wheel reaches the roll).
#[test]
fn a_pinch_changes_the_tile_size_wherever_ctrl_with_the_wheel_does() {
    let rig = Rig::new(&["a"], 40);
    let anchors: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let sizes = rig.view.borrow().sizes.clone();
    let a = anchors.clone();
    inspection::wire_roll_size(&rig.app, &Rc::new(Cell::new(Instant::now())), sizes.clone(), move |_, x, y| a.borrow_mut().push((x, y)));
    let zooms: Rc<Cell<u32>> = Rc::default();
    let z = zooms.clone();
    rig.app.on_zoom_at(move |_, _, _| z.set(z.get() + 1));
    let columns = || RollSize::viewport(&rig.app).photo_columns().count(f64::from(sizes.target(&rig.app)));
    let scale = f64::from(rig.app.window().scale_factor());
    let roll = crate::test_rig::by_id(&rig.app, "MainWindow::rollstage");
    // What each does at a window place: the columns' change and the anchor the size door was handed.
    let pinch_at = |at: Option<(f32, f32)>, steps: i32| {
        crate::tile_rows::note_pointer(at.map(|(x, y)| (f64::from(x) * scale, f64::from(y) * scale)));
        let (before, n) = (columns(), anchors.borrow().len());
        let went = inspection::pinch(&rig.app, steps, (-1.0, -1.0));
        flush();
        (went, columns() as i64 - before as i64, anchors.borrow().get(n).copied())
    };
    let wheel_at = |at: (f32, f32), dy: f32| {
        let (before, n) = (columns(), anchors.borrow().len());
        hold(&rig.app, slint::platform::Key::Control, true);
        crate::test_rig::wheel(&rig.app, at.0, at.1, dy);
        hold(&rig.app, slint::platform::Key::Control, false);
        flush();
        (columns() as i64 - before as i64, anchors.borrow().get(n).copied())
    };
    let tile = (roll.0 + 200.0, roll.1 + 150.0);
    let bottom = crate::test_rig::by_id(&rig.app, "LibraryBottomBar::sizeswitch");
    let on_bar = (bottom.0 + 4.0, bottom.1 + bottom.3 / 2.0);
    for (place, at) in [("a tile, no hover reported", tile), ("the bottom bar's size switch", on_bar)] {
        let (went, pinched, p_anchor) = pinch_at(Some(at), 1);
        let (wheeled, w_anchor) = wheel_at(at, 60.0);
        assert!(matches!(went, Pinched::Tiles(..)), "{place}: {went:?}");
        assert_eq!((pinched, p_anchor), (wheeled, w_anchor), "{place}: the pinch and the wheel alike");
        assert_eq!(pinched, -1, "{place}: fingers apart, one column fewer");
        assert_eq!(p_anchor, Some((at.0 - roll.0, at.1 - roll.1)), "{place}: at the pointer on the roll");
        assert_eq!(pinch_at(Some(at), -1).1, 1, "{place}: together, one more");
    }
    // Refused where the wheel is refused.
    let title = (roll.0 + 300.0, 10.0);
    assert!(title.1 < roll.1, "the title bar is above the roll");
    let mut refused = vec![("the title bar", title)];
    rig.app.set_motion_ui(false);
    rig.app.set_folders_panel_open(true);
    flush();
    refused.push(("the Folders panel", (250.0, 420.0)));
    for (place, at) in refused {
        let (went, pinched, _) = pinch_at(Some(at), 2);
        let (wheeled, _) = wheel_at(at, 60.0);
        assert_eq!((went, pinched, wheeled), (Pinched::Refused, 0, 0), "{place}: refused, as the wheel");
    }
    rig.app.set_folders_panel_open(false);
    rig.app.set_sort_open(true);
    flush();
    let menu = crate::test_rig::by_id(&rig.app, "MainWindow::sortmenu");
    let over_menu = (menu.0 + menu.2 / 2.0, menu.1 + menu.3 / 2.0);
    let (went, pinched, p_anchor) = pinch_at(Some(over_menu), 1);
    let (wheeled, w_anchor) = wheel_at(over_menu, 60.0);
    assert_eq!((pinched, p_anchor), (wheeled, w_anchor), "the open Sort menu's place: the pinch as the wheel ({went:?})");
    rig.app.set_sort_open(false);
    flush();
    // No place of the pointer known: the middle of the roll's view.
    let (went, pinched, anchor) = pinch_at(None, 1);
    let middle = (rig.app.get_roll_view_w() / 2.0, rig.app.get_roll_view_h() / 2.0);
    assert_eq!((went, pinched, anchor), (Pinched::Tiles(middle.0, middle.1), -1, Some(middle)), "the middle of the view");
    assert_eq!(zooms.get(), 0, "the photo's zoom is never asked in the Library");
    crate::tile_rows::note_pointer(None);
}

/// THE PHOTO VIEW'S PINCH IS AS IT WAS (the brief's part b, the review's question 6): each step one `zoom-at` at the
/// stage's pointer (its centre when the stage was never hovered), 1 in and -1 out, the tiles' size untouched, and the
/// log's line the one it always wrote, its anchor included.
///
/// FALSIFIER (run red): `inspection.rs`, `pinch_log`: the photo view's line without its anchor.
#[test]
fn the_photo_view_s_pinch_zooms_the_photo_and_logs_as_before() {
    let rig = Rig::new(&["a"], 4);
    let zooms: Rc<RefCell<Vec<(f32, f32, f32)>>> = Rc::default();
    let z = zooms.clone();
    rig.app.on_zoom_at(move |x, y, dir| z.borrow_mut().push((x, y, dir)));
    library(&rig.app, false);
    let width = rig.app.get_roll_tile_w();
    let went = inspection::pinch(&rig.app, 2, (30.0, 40.0));
    assert_eq!(went, Pinched::Photo(30.0, 40.0));
    assert_eq!(inspection::pinch_log(2, went), "pinch-zoom (macOS): 2 step(s) at (30,40)", "the base's line");
    let centre = (rig.app.get_stage_w() / 2.0, rig.app.get_stage_h() / 2.0);
    assert_eq!(inspection::pinch(&rig.app, -1, (-1.0, -1.0)), Pinched::Photo(centre.0, centre.1));
    assert_eq!(*zooms.borrow(), vec![(30.0, 40.0, 1.0), (30.0, 40.0, 1.0), (centre.0, centre.1, -1.0)]);
    assert_eq!(rig.app.get_roll_tile_w(), width, "the tiles keep their size in the photo view");
    library(&rig.app, true);
}

/// A PHOTO OPENED FROM FINDER while the Library is shown (`roll_stand::opened`, then the app's resolved open): the photo
/// view is shown with it, in the full view too, which stays (the main session's decision, 7 December 2026). A folder
/// opened from Finder leaves the Library shown and its roll is not sent to its top (a dropped folder's roll still is).
/// With the photo view shown nothing is remembered.
///
/// FALSIFIER (run red): `roll_stand.rs`, `drop_resolved`: a file from Finder through `toolbar-action` again (refused in
/// the full view: the Library stays).
#[test]
fn a_photo_opened_from_finder_over_the_library_shows_the_photo_view_and_a_folder_stays() {
    let app = boot(1280.0, 800.0);
    let weak = app.as_weak();
    let (file, dir, folder) = (Path::new("R/a/p000007.jpg"), Path::new("R/a"), Path::new("R/b"));
    for immersive in [false, true] {
        app.set_immersive(immersive);
        library(&app, true);
        roll_stand::opened(&weak, file);
        roll_stand::drop_resolved(&weak, file, dir, true);
        flush();
        assert_eq!((mounted(&app), app.get_library_view(), app.get_immersive()), (0, false, immersive),
            "a photo (full view {immersive}): the photo view is shown, the full view as it was");
    }
    app.set_immersive(false);
    library(&app, true);
    roll_stand::opened(&weak, folder);
    roll_stand::drop_resolved(&weak, folder, folder, false);
    flush();
    assert_eq!(mounted(&app), 1, "a folder: the Library stays shown");
    assert!(!roll_stand::take_top(folder), "and its roll is not sent to its top");
    roll_stand::dropped(&weak, folder);
    roll_stand::drop_resolved(&weak, folder, folder, false);
    assert!(roll_stand::take_top(folder), "a dropped folder's roll still is");
    library(&app, false);
    roll_stand::opened(&weak, file);
    roll_stand::drop_resolved(&weak, file, dir, true);
    flush();
    assert_eq!((mounted(&app), app.get_library_view()), (0, false), "the photo view shown: as before");
    library(&app, true);
    roll_stand::drop_resolved(&weak, file, dir, true);
    flush();
    assert_eq!(mounted(&app), 1, "nothing was remembered while the photo view was shown");
    library(&app, false);
}

/// A TICK WITH NOTHING CHANGED WALKS NONE OF THE CHOSEN PHOTOS (review 224: the reading still walked them every tick):
/// the window's timer reads the bar each tick; with photos chosen, the reading walks them once after a change (and once
/// more when the reader's saved values come in), and a hundred ticks with nothing changed walk none and say the same,
/// with a tile's menu open too (the Reveal count still reads the keys' photos then). A mark changed and a choice
/// changed each walk them again, and the rows follow.
///
/// FALSIFIER (run red): `roll_menubar.rs`, `reading_for`: settle the kept reading on every call (the chosen photos
/// walked each tick, as before).
#[test]
fn a_tick_with_nothing_changed_walks_none_of_the_chosen_photos() {
    use crate::roll_view::{wait_for_the_reading, walks};
    let (rig, _stamp) = timed(menu_rig(&["a", "b"], 40));
    let tick = || menu_bar_target(&rig.app, &rig.view).expect("the Library is shown");
    // A hundred ticks after the last change: the answer they give, all the same, and no walk.
    let unchanged = |said: &str| {
        let _ = tick();
        assert!(wait_for_the_reading(Duration::from_secs(60)), "{said}: the saved values were read");
        let settled = tick();
        let walked = walks();
        for _ in 0..100 { assert_eq!(tick(), settled, "{said}: an unchanged tick says the same"); }
        assert_eq!(walks() - walked, 0, "{said}: a hundred unchanged ticks walk none of the chosen photos");
        settled
    };
    rig.ctrl("a");
    let before = walks();
    assert!(matches!(tick().target, mm::LibraryTarget::Group { n: 80, .. }));
    assert!(walks() > before, "the choice made: its photos walked");
    let all = unchanged("80 chosen");
    assert_eq!(all.target, mm::LibraryTarget::Group { n: 80, flag_sets: true, reject_sets: true, uniform: 0 });
    // A mark changed: walked again, and Flag now unflags.
    let before = walks();
    press(&rig, mm::TAG_FLAG);
    assert_eq!(rig.last_said(), "Flagged 80 photos");
    assert!(matches!(tick().target, mm::LibraryTarget::Group { n: 80, flag_sets: false, .. }), "the rows follow the flag");
    assert!(walks() > before, "a mark changed: walked again");
    unchanged("80 flagged");
    // The choice changed: walked again, 79.
    let before = walks();
    rig.click_with(rig.rank_of("a", 0), true, false);
    assert!(matches!(tick().target, mm::LibraryTarget::Group { n: 79, .. }));
    assert!(walks() > before, "the choice changed: walked again");
    unchanged("79 chosen");
    // A tile's menu open: the menu's photos, the keys' 79 for Reveal, and still no walk a tick.
    rig.menu_left_open_on(rig.rank_of("b", 5));
    let open = unchanged("a tile's menu open");
    assert_eq!((open.menu, open.reveal), (true, 79));
}

/// THE REVEAL QUESTION'S SECOND LINE IN CHINESE (the owner's words, 13 December 2026), through the app's own lookup:
/// "在访达中显示每个文件夹，并选中其中的照片。" on a Mac and the same with 资源管理器 on Windows, the file manager's name
/// filled in as the title's line fills it.
///
/// FALSIFIER (run red): `zh-CN.json` without the line's entry (the English sentence with the Chinese name inside).
#[test]
fn the_reveal_question_s_second_line_reads_in_chinese() {
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    for (manager, name) in [("Finder", "访达"), ("Explorer", "资源管理器")] {
        let (title, body) = crate::clipboard::reveal_words(2, crate::i18n::tr(manager));
        assert_eq!(body, format!("在{name}中显示每个文件夹，并选中其中的照片。"), "{manager}: the second line");
        assert_eq!(title, format!("张照片（2 个文件夹）→ 在{name}中显示"), "{manager}: the title fills the name in alike");
    }
    crate::i18n::use_english();
}

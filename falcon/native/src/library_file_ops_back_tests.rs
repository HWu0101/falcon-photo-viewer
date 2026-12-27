//! UNDO AND RECOVER IN THE LIBRARY ARE NEVER LOST (the brief LIBFIX, 27 November 2026: two faults a review found in
//! `library_file_ops.rs`). A press during the fresh walk after the act is carried out (the engine takes the act back
//! from its own record, `FileActions::undo_move_held`, `recover_held`); a press that can no longer be done says so; an
//! act the Library does not cover (another top folder, the Timeline without the Picks folder it touched) is hidden and
//! comes back, and only an act whose record the engine dropped is retired. A child module of
//! `library_file_ops_tests.rs` (its [`Win`] and the real disk walk over generated files; the stand-in bin). Each row
//! names the edits that make it fail (each seen red).
use super::*;

#[path = "library_file_ops_undo_key_tests.rs"]
mod key_rows; // the audit's F17.3: Ctrl+Z in the Library takes back the Library's own newest delete or move (its rows use this file's helpers)

/// Marks three rejects in `a` and `b`, moves them over the Library and waits for the move's notice: its stamp. The
/// fresh walk after the move may not have started yet.
fn move_rejects(rig: &Rig, win: &Win) -> u64 {
    rig.mark(&[("a", 0), ("a", 1), ("b", 2)], "x");
    win.until(rig, "the rejects counted", |_| rig.app.get_lib_count_rejects() == 3);
    win.with(rig, |w| lf::ask(w, 2));
    assert_eq!(rig.app.get_confirm_kind(), 2, "Move's dialog");
    win.answer(rig, 2);
    win.until(rig, "the move's notice", |w| !w.notices.borrow().is_empty());
    assert_eq!(win.texts()[0], "Moved 3 file(s) → the Rejected folder of each photo's folder");
    win.notices.borrow()[0].seq.expect("the move's stamp")
}

fn moved_back(rig: &Rig) -> bool {
    photo(rig, "a", 0).is_file() && photo(rig, "a", 1).is_file() && photo(rig, "b", 2).is_file()
}

/// This file's step alone, with no frame of the roll between (the ticks before the roll's next frame), until `done`.
fn steps_until(win: &Win, rig: &Rig, what: &str, done: impl Fn(&Win) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(win) {
        win.with(rig, lf::step);
        rig.app.set_sel_busy(win.busy.load(Ordering::SeqCst));
        flush();
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// The tick with the Library open on the top folder `top` (the roll's frame, then this file's step) until `done`.
fn until_on(win: &Win, rig: &Rig, top: &Path, what: &str, done: impl Fn(&Win) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        rig.view.borrow_mut().frame(&rig.app, Some(top));
        flush();
        win.with(rig, lf::step);
        rig.app.set_sel_busy(win.busy.load(Ordering::SeqCst));
        flush();
        if done(win) { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// Until the fresh walk after the act has started (`RollView::walk_again`, at the end of a step: no roll is shown then).
fn until_walked_again(win: &Win, rig: &Rig, walks: usize) {
    if WALKS_AGAIN.with(Cell::get) != walks + 1 {
        win.until(rig, "the fresh walk after the act", |_| WALKS_AGAIN.with(Cell::get) == walks + 1);
    }
}

/// The roll's walk of `top` has ended.
fn walked(rig: &Rig, top: &Path) -> bool {
    let view = rig.view.borrow();
    view.folder().is_some_and(|f| *f == *top) && view.shown_snapshot().is_some_and(|s| s.progress == Progress::Finished)
}

/// UNDO PRESSED WHILE THE LIBRARY WALKS AGAIN AFTER THE MOVE: the fresh walk has dropped the shown roll; the notice
/// still offers Undo, the press is carried out at once (the engine's own record), every folder's files come back, the
/// notice of the undo says so, the move's notice stops offering Undo, and a fresh walk after the undo shows the truth
/// even though the undo ended before the walk showed anything.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `back_asked`: hand the engine the shown roll as before (`let Some(shown)
/// = ... shown_snapshot() else { return }` and `recover(shown, seq)` / `undo_move(shown, seq)`: the press is lost,
/// `fixA`); `walk_wanted`: the wanted walk dropped when there is no roll (`let Some(top) = roll.folder() else { walk.take();
/// return }`, `fixE`: the Library keeps the roll walked before the undo).
#[test]
fn undo_pressed_while_the_library_walks_again_after_the_move_brings_every_folder_back() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    let walks = WALKS_AGAIN.with(Cell::get);
    let seq = move_rejects(&rig, &win);
    until_walked_again(&win, &rig, walks);
    assert!(rig.view.borrow().shown_snapshot().is_none(), "the walk has dropped the shown roll");
    assert!(lf::offers(seq) && win.notices.borrow()[0].undoable, "the notice still offers Undo");
    assert!(lf::take_back(false, seq), "the press is the Library's");
    steps_until(&win, &rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.said.borrow().last().map(String::as_str), Some("Undoing move…"));
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(moved_back(&rig), "every folder's files are back");
    win.settled(&rig);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 2, "one fresh walk after the undo");
    assert_eq!(rig.shown().order.photos.len(), 9, "the roll shows every photo back");
    assert!(!lf::offers(seq), "taken back: no longer offered");
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the move's notice stops offering Undo");
}

/// RECOVER PRESSED WHILE THE LIBRARY WALKS AGAIN AFTER THE DELETE: as Undo; the files come back from the bin into
/// both folders and the notice says so.
///
/// FALSIFIER (run red): `fixA` (above).
#[test]
fn recover_pressed_while_the_library_walks_again_after_the_delete_brings_every_folder_back() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    choose(&rig, &[("a", 0), ("a", 1), ("b", 0)]);
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(&rig, "the per-folder dialog", |_| rig.app.get_confirm_kind() == 6);
    let walks = WALKS_AGAIN.with(Cell::get);
    win.answer(&rig, 2);
    until_walked_again(&win, &rig, walks);
    let bin = crate::platform::bin_noun();
    assert_eq!(win.texts(), [format!("Sent 3 file(s) to the {bin}")]);
    let seq = win.notices.borrow()[0].seq.expect("the delete's stamp");
    assert!(rig.view.borrow().shown_snapshot().is_none(), "the walk has dropped the shown roll");
    assert!(lf::offers(seq), "the notice still offers Recover");
    assert!(lf::take_back(true, seq), "the press is the Library's");
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.said.borrow().last().map(String::as_str), Some("Recovering…"));
    assert_eq!(win.texts()[1], format!("Recovered 3 file(s) from the {bin}"));
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "a", 1).is_file() && photo(&rig, "b", 0).is_file(), "every folder's files are back");
    win.settled(&rig);
    assert!(!lf::offers(seq));
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the delete's notice stops offering Recover");
}

/// A PRESS THAT CAN NO LONGER BE DONE SAYS SO: the move's record is taken by the engine between the tick that offered
/// Undo and the press (as an Empty that ends between two ticks drops it); the press shows the Library's own notice of
/// a take-back that brought nothing back, as a failure, and the move's notice stops offering Undo.
///
/// FALSIFIER (run red): `library_file_ops.rs`, `back_asked`: the refusal only logged (`fixB`).
#[test]
fn a_press_that_can_no_longer_be_done_says_nothing_came_back() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    let seq = move_rejects(&rig, &win);
    win.settled(&rig);
    assert!(lf::offers(seq));
    win.actions.undo_move_held(seq).expect("the engine's record taken behind the Library's back");
    assert!(lf::take_back(false, seq), "the notice still offered Undo at the last tick");
    win.with(&rig, lf::step);
    {
        let notices = win.notices.borrow();
        let last = notices.last().unwrap();
        assert_eq!(last.text, "Undo move: 0 file(s) back in their folders", "the press is answered");
        assert_eq!(last.kind, 3, "as a failure");
    }
    assert!(!lf::offers(seq));
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the move's notice stops offering Undo");
    win.until(&rig, "the engine's own undo ends", |w| w.texts().iter().any(|t| t == "Undo move: 3 file(s) back in their folders"));
    win.settled(&rig);
}

/// LEAVE TO ANOTHER TOP FOLDER AND RETURN: on another top folder the move's Undo is hidden, not retired (its notice
/// keeps it); back on the first folder it is offered again and brings every folder's files back.
///
/// FALSIFIER (run red): `library_file_ops.rs`, `offered`: retire what is no longer offered, as before (`gone` from
/// `d.moves`/`d.deletes` less the new offers while the Library is shown, `fixC`).
#[test]
fn undo_is_hidden_on_another_top_folder_and_offered_again_back_on_the_first() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    let seq = move_rejects(&rig, &win);
    win.settled(&rig);
    assert!(lf::offers(seq));
    let other = Real::new(&["z"], 2);
    write_real_photos(&other, 48, 32);
    until_on(&win, &rig, &other.root, "the other top folder walked", |_| walked(&rig, &other.root));
    assert!(!lf::offers(seq) && !lf::any_move(), "another top folder: Undo hidden");
    assert!(win.retired.borrow().is_empty() && win.notices.borrow()[0].undoable, "not retired: the notice keeps its Undo");
    win.until(&rig, "back on the first top folder, Undo offered again", |_| walked(&rig, &rig.tree.root) && lf::offers(seq));
    assert!(win.retired.borrow().is_empty());
    assert!(lf::take_back(false, seq));
    win.until(&rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(moved_back(&rig), "every folder's files are back");
}

/// THE TIMELINE AND BACK: a delete that touched a Picks folder is not covered by the Timeline (it leaves Picks folders
/// out): Recover is hidden there, not retired; back in the Folder view it is offered again and brings both folders'
/// files back.
///
/// FALSIFIER (run red): `fixC` (above).
#[test]
fn recover_is_hidden_in_the_timeline_without_its_picks_folder_and_offered_again_in_the_folder_view() {
    use crate::roll_model::{Cut, TimelineLevel};
    let rig = library_of(&["a", "a/Picks", "b"], 2);
    let win = Win::new(&rig);
    choose(&rig, &[("a/Picks", 0), ("b", 0)]);
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(&rig, "the per-folder dialog", |_| rig.app.get_confirm_kind() == 6);
    win.answer(&rig, 2);
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    let seq = win.notices.borrow()[0].seq.expect("the delete's stamp");
    let picks = rig.tree.root.join("a").join("Picks").join("p000000.jpg");
    assert!(!picks.exists() && !photo(&rig, "b", 0).exists());
    win.settled(&rig);
    assert!(lf::offers(seq));
    // The Timeline (dates first, as the export's rows do it).
    RollView::wire_timeline(&rig.app, &rig.view);
    let snap = rig.shown();
    let dates = snap.order.photos.iter().enumerate()
        .map(|(i, &p)| (p, DateSlot::Known(1_700_000_000 + i as i64 * 86_400), 0)).collect();
    rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
    win.until(&rig, "the dates", |_| rig.shown().folders.values().all(|n| (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread)));
    rig.app.invoke_roll_pick_timeline(true);
    win.until(&rig, "the Timeline, Recover hidden", |_| rig.shown().cut == Cut::Timeline(TimelineLevel::AllPhotos) && !lf::offers(seq));
    let shown = rig.shown();
    assert!(shown.folders.iter().all(|(ix, n)| !n.path.ends_with("Picks") || !shown.included_folders.contains(ix)), "the Timeline leaves the Picks folder out");
    assert!(win.retired.borrow().is_empty() && win.notices.borrow()[0].recover, "not retired: the notice keeps its Recover");
    rig.app.invoke_roll_pick_timeline(false);
    win.until(&rig, "the Folder view, Recover offered again", |_| rig.shown().cut == Cut::Folder && lf::offers(seq));
    assert!(win.retired.borrow().is_empty());
    assert!(lf::take_back(true, seq));
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], format!("Recovered 2 file(s) from the {}", crate::platform::bin_noun()));
    assert!(picks.is_file() && photo(&rig, "b", 0).is_file(), "both folders' files are back");
}

/// AN ACT WHOSE RECORD THE ENGINE DROPPED IS RETIRED: Empty sends the moved files on from both Rejected folders, the
/// engine drops the move's record, and the move's notice stops offering Undo for good.
///
/// FALSIFIER (run red): `library_file_ops.rs`, `offered`: nothing retired (`changed.then_some(Vec::new())`, `fixD`).
#[test]
fn a_move_whose_record_the_engine_dropped_is_retired() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    let seq = move_rejects(&rig, &win);
    win.settled(&rig);
    assert!(lf::offers(seq) && win.retired.borrow().is_empty());
    win.with(&rig, |w| lf::ask(w, 3));
    win.until(&rig, "Empty's dialog", |_| rig.app.get_confirm_kind() == 3);
    win.answer(&rig, 2);
    win.until(&rig, "the empty's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], crate::platform::empty_rejected_toast_text(3));
    win.until(&rig, "the move's notice retired", |w| w.retired.borrow().contains(&seq));
    assert!(!lf::offers(seq) && !lf::any_move());
    assert_eq!(win.retired.borrow().as_slice(), [seq]);
}

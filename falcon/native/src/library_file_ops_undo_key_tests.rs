//! CTRL+Z IN THE LIBRARY TAKES BACK THE LIBRARY'S OWN NEWEST DELETE OR MOVE (the interaction audit's F17.3, fixed 27
//! December 2026). After Delete or Move rejected over the Library, Ctrl+Z took back an OLDER star or flag, or nothing:
//! the key's decision (`transfers::undo_step`) did not know the acts the Library's notices offer back
//! (`library_file_ops.rs`). The Library's newest delete or move (`library_file_ops::undo_top`) is now one candidate
//! more in the one line of history, ordered by its stamp (`transfers::library_top`), and its step presses the notice's
//! own Recover or Undo (`library_file_ops::take_back`), so every safeguard of that button holds. While the act is
//! still on its way (pressed, its result not said yet) the key does nothing, and takes nothing older back.
//!
//! A child module of `library_file_ops_back_tests.rs` (its helpers, the file rows' [`Win`], the real disk walk over
//! generated files and the stand-in bin: nothing reaches the real Recycle Bin). The engine here stands on the app's ONE
//! act clock ([`win_on_the_act_clock`]), as in the app, so a delete or a move and a star are ordered as Ctrl+Z orders
//! them. `transfers::undo` itself needs the window's whole shared state, which only `main()` builds, so the rows wire the
//! key as `undo` takes it over the Library ([`wire_ctrl_z`]: the real decision over the real marks and the real door,
//! then the step's own arm), and a source row pins that `undo`, the bell's cue and the Mac's Undo row read the same
//! fact. Each row names the edits that make it fail, and says which of them were run red.
use super::*;
use crate::library_file_ops::FileAct;
use crate::transfers::{self, LibraryTop, UndoStep};

/// A row's window pieces ([`Win`]) with the Library's file actions on the app's ONE act clock: the rig's marks take
/// their stamps off it (`library_marks::bind`), and so do the engine's deletes and moves, as in the app (`main.rs`).
fn win_on_the_act_clock(rig: &Rig) -> Win {
    let busy = Arc::new(AtomicBool::new(false));
    let bin = rig.tree.root.with_extension("bin");
    fs::create_dir_all(&bin).unwrap();
    let actions = crate::library_files::install_with_bin_folder_on(busy.clone(), rig._keep.0.clone(), rig.tree.root.clone(), bin.clone());
    Win { state: lf::State::default(), said: RefCell::default(), notices: RefCell::default(), retired: RefCell::default(), busy, actions, bin }
}

/// The Library's newest act as the key, the bell's Undo control and the Mac's Undo row read it: `transfers::library_top`
/// over the real marks and the real door.
fn library_top(app: &ui::MainWindow) -> Option<LibraryTop> {
    transfers::library_top(library_marks::undo_top(), lf::undo_top(), app.get_library_mounted())
}

/// The step Ctrl+Z takes over this rig, by the key's own decision (`transfers::undo_step`) from the facts
/// `transfers::undo` reads: here no delete of the photo view waits, the photo view has no act of its own (no arm, no
/// photo on its way back, no list of several folders), and the Library is shown or not as the window says.
fn key_step(app: &ui::MainWindow) -> UndoStep {
    transfers::undo_step(false, library_top(app), None, None, false, None, app.get_library_mounted())
}

/// CTRL+Z AS THE APP TAKES IT OVER THE LIBRARY (`transfers::undo`): the key's decision ([`key_step`]), then the step's
/// arm as `undo` runs it: the Library's newest marking action is stepped back and shown
/// (`transfers::library_undo_shown`), or the notice's own door is pressed for the Library's newest delete or move
/// (`library_file_ops::take_back`); any other step here does nothing. The real key ladder reaches this through the
/// window's `undo`.
fn wire_ctrl_z(rig: &Rig) {
    // The photo view's own pieces behind the Library: an empty list, as the rig's.
    let table = Rc::new(crate::folder_table::FolderTable::new());
    table.land_open("X:/elsewhere", false);
    let store = Rc::new(crate::review_store::ReviewStore::new(table));
    store.install(Arc::new(crate::identity::ShotIndex::first(0)), Vec::new(), Vec::new());
    let list = Arc::new(Mutex::new(crate::identity::LiveList::new(Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::first(0)))));
    let (aw, view, notices) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
    rig.app.on_undo(move || {
        let Some(app) = aw.upgrade() else { return };
        match key_step(&app) {
            UndoStep::Library => {
                transfers::library_undo_shown(&app, true, &view, &list, &notices, &Cell::new(false), &Cell::new(0), "", &|_, _| {}, &store, 0);
            }
            UndoStep::LibraryFiles { recover, seq } => {
                lf::take_back(recover, seq);
            }
            _ => {}
        }
    });
}

/// The photo's stars as the roll draws them.
fn stars(rig: &Rig, shoot: &str, row: u32) -> u8 {
    rig.bits(rig.rank_of(shoot, row)) & 7
}

/// Rates the outlined photo three stars with the Library's own key: the action's stamp. (A first press on a tile out
/// of view only brings it into view.)
fn star(rig: &Rig, shoot: &str, row: u32) -> u64 {
    rig.outline(rig.rank_of(shoot, row));
    for _ in 0..2 {
        if stars(rig, shoot, row) == 3 { break; }
        rig.key("3");
        rig.frames(2);
    }
    assert_eq!(stars(rig, shoot, row), 3, "{shoot}/{row} rated");
    library_marks::undo_top().expect("the star's stamp")
}

/// The photo's stars in its folder's review data once the writer has run. After a file action's fresh walk this is
/// what tells a star that stays from one taken back: the roll's badge is unread again until its folder is drawn, which
/// no row here does.
fn saved_stars(rig: &Rig, shoot: &str, row: u32) -> u32 {
    rig.save();
    rig.tree.saved(shoot).and_then(|saved| saved.photos.get(&format!("p{row:06}")).map(|p| p.rating as u32)).unwrap_or(0)
}

/// Delete over the Library by the Del key, up to its dialog: several photos chosen, or one photo outlined.
fn delete_asked(rig: &Rig, win: &Win, photos: &[(&str, u32)]) {
    match photos {
        [(shoot, row)] => rig.outline(rig.rank_of(shoot, *row)),
        many => choose(rig, many),
    }
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(rig, "Delete's dialog", |_| rig.app.get_confirm_kind() == 6);
}

/// [`delete_asked`], then the dialog's primary button. The delete is queued; no tick has run since, so its result is
/// not said yet.
fn delete_pressed(rig: &Rig, win: &Win, photos: &[(&str, u32)]) {
    delete_asked(rig, win, photos);
    win.answer(rig, 2);
    assert_eq!(rig.app.get_confirm_kind(), 0, "the dialog closes as the delete is queued");
}

/// [`delete_pressed`], then the ticks until the delete's notice: its stamp.
fn deleted(rig: &Rig, win: &Win, photos: &[(&str, u32)]) -> u64 {
    let before = win.notices.borrow().len();
    delete_pressed(rig, win, photos);
    win.until(rig, "the delete's notice", |w| w.notices.borrow().len() > before);
    let notices = win.notices.borrow();
    let notice = notices.last().unwrap();
    assert!(notice.recover && !notice.undoable, "the delete's notice offers Recover");
    notice.seq.expect("the delete's stamp")
}

/// A DELETE KEPT ON ITS WAY: while this stands, a delete's job waits at the stand-in bin before it sends its first file
/// (the file `hold` in the bin folder, `library_files::install_with_bin_folder_on`). Dropped: the job goes on.
struct Hold(PathBuf);
fn hold_at_the_bin(win: &Win) -> Hold {
    let path = win.bin.join("hold");
    fs::write(&path, b"").unwrap();
    Hold(path)
}
impl Drop for Hold {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// `n` ticks (the roll's frame, then the Library's file step).
fn ticks(win: &Win, rig: &Rig, n: usize) {
    let seen = Cell::new(0);
    win.until(rig, "some ticks", |_| {
        seen.set(seen.get() + 1);
        seen.get() >= n
    });
}

/// What the Library last said (the short notification).
fn last_said(win: &Win) -> Option<String> {
    win.said.borrow().last().cloned()
}

/// CTRL+Z AFTER A DELETE OVER THE LIBRARY BRINGS THE DELETE BACK, NOT AN OLDER STAR. A person rates a photo, deletes
/// three other photos of two folders, and presses Ctrl+Z (twice before the next tick): the delete's files come back
/// from the bin into both folders through the notice's own Recover, ONCE; the star stays and is still the next act;
/// the delete's notice stops offering Recover; and the next Ctrl+Z takes back the star.
///
/// FALSIFIERS: `transfers.rs`, `library_top`: the Library's delete or move left out (`files.filter(|_| false)`: the
/// star goes and nothing comes back, "the older star stays"; this is the code before the fix, run red);
/// `library_file_ops.rs`, `take_back`: the `!d.back.contains(..)` test dropped ("two presses, one Recover", run red).
#[test]
fn library_ctrl_z_recovers_the_newest_delete_and_leaves_the_older_star() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let star = star(&rig, "c", 1);
    let seq = deleted(&rig, &win, &[("a", 0), ("a", 1), ("b", 0)]);
    assert!(seq > star, "one clock: the delete is the newer act ({seq} after {star})");
    win.settled(&rig);
    assert!(lf::offers(seq), "the delete's notice offers Recover");
    // The cue: the Library's newest act is this delete, under the stamp its notice's row carries (the rim's row).
    assert_eq!(library_top(&rig.app), Some(LibraryTop::Files(FileAct { recover: true, seq, offered: true })));
    assert_eq!(win.notices.borrow()[0].seq, Some(seq));
    rig.ctrl("z", false);
    rig.ctrl("z", false);
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "the older star stays");
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], format!("Recovered 3 file(s) from the {}", crate::platform::bin_noun()));
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "a", 1).is_file() && photo(&rig, "b", 0).is_file(), "every folder's files are back");
    win.settled(&rig);
    assert_eq!(win.said.borrow().iter().filter(|s| s.as_str() == "Recovering…").count(), 1, "two presses, one Recover");
    assert_eq!(win.notices.borrow().len(), 2, "no second recovery");
    assert!(!lf::offers(seq), "taken back: no longer offered");
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the delete's notice stops offering Recover");
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "the star is still there, and is the next act");
    assert_eq!(library_top(&rig.app), Some(LibraryTop::Marks(star)));
    rig.ctrl("z", false);
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (None, 0), "the next Ctrl+Z takes back the star");
    assert_eq!(win.notices.borrow().len(), 2, "and nothing of the delete again");
}

/// CTRL+Z AFTER MOVE REJECTED OVER THE LIBRARY UNDOES THE MOVE, NOT AN OLDER MARK. A person marks three rejects (three
/// older acts), moves them, and presses Ctrl+Z: every folder's files come back through the notice's own Undo, the
/// reject marks are untouched (the photos are back as rejects), and the move's notice stops offering Undo.
///
/// FALSIFIERS: `transfers.rs`, `library_top`: the Library's delete or move left out (as above: the newest reject mark
/// is taken back instead, "the older reject mark is not taken back", run red); `library_file_ops.rs`, `undo_top`: the
/// moves left out of the offered acts (`d.deletes` alone: the same line).
#[test]
fn library_ctrl_z_undoes_the_newest_move_and_leaves_the_older_marks() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let seq = move_rejects(&rig, &win);
    let marks = library_marks::undo_top().expect("the reject marks' newest stamp");
    assert!(seq > marks, "one clock: the move is the newer act ({seq} after {marks})");
    win.settled(&rig);
    assert!(lf::offers(seq), "the move's notice offers Undo");
    assert_eq!(library_top(&rig.app), Some(LibraryTop::Files(FileAct { recover: false, seq, offered: true })));
    rig.ctrl("z", false);
    assert_eq!(library_marks::undo_top(), Some(marks), "the older reject mark is not taken back");
    win.until(&rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(last_said(&win).as_deref(), Some("Undoing move…"));
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(moved_back(&rig), "every folder's files are back");
    win.settled(&rig);
    assert!(!lf::offers(seq), "taken back: no longer offered");
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the move's notice stops offering Undo");
    assert_eq!(library_marks::undo_top(), Some(marks), "the marks' history is as it was: no mark was taken back");
    rig.save();
    for (folder, name) in [("a", "p000000"), ("a", "p000001"), ("b", "p000002")] {
        assert!(rig.tree.saved(folder).unwrap().photos[name].reject, "Undo move must keep the reject on {folder}/{name}");
    }
}

/// CTRL+Z PRESSED WHILE THE DELETE IS STILL ON ITS WAY TAKES BACK NOTHING OLDER. A person rates a photo, confirms a
/// delete and presses Ctrl+Z before the delete's result is said: at once (no tick since the press), and again after
/// ticks during which the job still runs. The older star stays each time, the Undo control is not lit, and no press is
/// kept (nothing comes back by itself once the delete has ended). Once the notice offers Recover, Ctrl+Z brings the
/// photos back.
///
/// FALSIFIERS: `library_file_ops.rs`, `answered`: the delete's press not noted as on its way (`on_its_way` not called
/// in the Delete arm: the star goes, "the older star stays while the delete is on its way", run red);
/// `library_files.rs`, `idle`: the file queue left out (`!self.busy.load(..)` alone: the first tick forgets the delete
/// on its way, "the older star stays across the ticks", run red).
#[test]
fn library_ctrl_z_while_the_delete_is_on_its_way_takes_back_nothing_older() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let star = star(&rig, "c", 1);
    let held = hold_at_the_bin(&win);
    delete_pressed(&rig, &win, &[("a", 0), ("a", 1), ("b", 0)]);
    rig.ctrl("z", false);
    assert_eq!((stars(&rig, "c", 1), library_marks::undo_top()), (3, Some(star)), "the older star stays while the delete is on its way");
    ticks(&win, &rig, 3);
    assert!(win.notices.borrow().is_empty() && photo(&rig, "a", 0).is_file(), "the delete still runs");
    let Some(LibraryTop::Files(act)) = library_top(&rig.app) else { panic!("the delete on its way is the Library's newest act") };
    assert!(act.recover && !act.offered && act.seq > star, "a delete, newer than the star, not offered back yet");
    assert!(!LibraryTop::Files(act).control_enabled(false), "the Undo control is not lit: nothing can take it back yet");
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay);
    rig.ctrl("z", false);
    assert_eq!((stars(&rig, "c", 1), library_marks::undo_top()), (3, Some(star)), "the older star stays across the ticks");
    drop(held);
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    let seq = win.notices.borrow()[0].seq.expect("the delete's stamp");
    assert_eq!(seq, act.seq, "the stamp it was on its way under is the stamp its notice carries");
    win.settled(&rig);
    assert_eq!(win.notices.borrow().len(), 1, "the presses before the result were not kept: nothing comes back by itself");
    assert!(!photo(&rig, "a", 0).exists() && lf::offers(seq), "the delete stands, and its notice offers Recover");
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "the star was never taken back");
    rig.ctrl("z", false);
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "a", 1).is_file() && photo(&rig, "b", 0).is_file(), "every folder's files are back");
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "and the star is still the Library's newest marking action");
}

/// CTRL+Z PRESSED WHILE THE MOVE IS STILL ON ITS WAY TAKES BACK NOTHING OLDER: the press comes before the move's
/// result is said (no tick since the dialog's answer: the move runs, or has ended with its notice not shown yet); the
/// reject marks made before it stay, and the press is not kept. Once the notice offers Undo, Ctrl+Z undoes the move.
///
/// FALSIFIER: `library_file_ops.rs`, `answered`: the move's press not noted as on its way (`on_its_way` not called in
/// the Move arm: the newest reject mark is taken back, "the older reject mark stays while the move is on its way", run
/// red).
#[test]
fn library_ctrl_z_while_the_move_is_on_its_way_takes_back_nothing_older() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    rig.mark(&[("a", 0), ("a", 1), ("b", 2)], "x");
    win.until(&rig, "the rejects counted", |_| rig.app.get_lib_count_rejects() == 3);
    let marks = library_marks::undo_top().expect("the reject marks' newest stamp");
    win.with(&rig, |w| lf::ask(w, 2));
    assert_eq!(rig.app.get_confirm_kind(), 2, "Move's dialog");
    win.answer(&rig, 2);
    rig.ctrl("z", false);
    assert_eq!(library_marks::undo_top(), Some(marks), "the older reject mark stays while the move is on its way");
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay, "the move on its way is the Library's newest act");
    win.until(&rig, "the move's notice", |w| !w.notices.borrow().is_empty());
    let seq = win.notices.borrow()[0].seq.expect("the move's stamp");
    win.settled(&rig);
    assert_eq!(win.notices.borrow().len(), 1, "the press before the result was not kept: nothing comes back by itself");
    assert!(!moved_back(&rig) && lf::offers(seq), "the move stands, and its notice offers Undo");
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFiles { recover: false, seq });
    rig.ctrl("z", false);
    win.until(&rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(moved_back(&rig), "every folder's files are back");
    assert_eq!(library_marks::undo_top(), Some(marks), "the marks' history is as it was");
}

/// THE ONE LINE IS ORDERED BY THE PRESS, NOT BY WHEN A JOB ENDS. A person confirms a delete and rates another photo
/// while the delete still runs: the star was made after the delete's press, so it is the newer act though the delete
/// ends later. Ctrl+Z takes back the star first (at once, the delete still on its way and untouched); the delete goes
/// on, stays deleted and is offered; the next Ctrl+Z brings it back.
///
/// FALSIFIERS: `transfers.rs`, `library_top`: the delete or move preferred whatever its stamp (`(_, Some(act))` before
/// the `mark > act.seq` arm: the star stays at the first press, "the star made after the delete's press is taken back
/// first", run red); the Library's delete or move left out (the last press does nothing, "then the delete", run red).
#[test]
fn library_ctrl_z_takes_a_star_made_after_the_delete_s_press_first_and_then_the_delete() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let held = hold_at_the_bin(&win);
    delete_pressed(&rig, &win, &[("a", 0)]);
    let star = star(&rig, "c", 1);
    rig.ctrl("z", false);
    assert_eq!(stars(&rig, "c", 1), 0, "the star made after the delete's press is taken back first");
    assert!(win.notices.borrow().is_empty() && photo(&rig, "a", 0).is_file(), "the delete is still on its way, untouched");
    drop(held);
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    let seq = win.notices.borrow()[0].seq.expect("the delete's stamp");
    assert!(seq < star, "the delete was pressed first ({seq} before {star}), and ended later");
    win.settled(&rig);
    assert!(!photo(&rig, "a", 0).exists() && lf::offers(seq), "the delete stands, and its notice offers Recover");
    rig.ctrl("z", false);
    win.with(&rig, lf::step);
    assert_eq!(last_said(&win).as_deref(), Some("Recovering…"), "then the delete");
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert!(photo(&rig, "a", 0).is_file(), "the photo is back");
}

/// CTRL+Z WHILE ANOTHER FILE OPERATION RUNS IS THE NOTICE'S BUTTON PRESSED THEN: the engine refuses, the Library says
/// the button's own refusal, nothing older is taken back and the move stays offered; once the operation has ended,
/// Ctrl+Z undoes the move.
///
/// FALSIFIER: `transfers.rs`, `library_top`: the Library's delete or move left out (the older reject mark is taken
/// back and nothing is said, "the button's own refusal", run red).
#[test]
fn library_ctrl_z_while_another_file_operation_runs_says_the_button_s_refusal_and_takes_back_nothing() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let seq = move_rejects(&rig, &win);
    let marks = library_marks::undo_top().expect("the reject marks' newest stamp");
    win.settled(&rig);
    assert!(lf::offers(seq));
    win.busy.store(true, Ordering::SeqCst); // another file operation holds the one busy flag
    rig.ctrl("z", false);
    win.with(&rig, lf::step);
    assert_eq!(last_said(&win).as_deref(), Some("Busy with another file operation — undo cancelled"), "the button's own refusal");
    assert_eq!(library_marks::undo_top(), Some(marks), "nothing older is taken back");
    assert!(!moved_back(&rig) && lf::offers(seq) && win.retired.borrow().is_empty(), "nothing moved, and the move is still offered");
    win.busy.store(false, Ordering::SeqCst);
    rig.ctrl("z", false);
    win.until(&rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(moved_back(&rig), "every folder's files are back");
    assert_eq!(library_marks::undo_top(), Some(marks));
}

/// CTRL+Z ON A MOVE THE ENGINE NO LONGER HOLDS SAYS SO, AS THE BUTTON DOES: the record is taken between the tick that
/// offered Undo and the press; the press is answered with the Library's notice of a take-back that brought nothing
/// back, as a failure; that press takes back nothing older; and the move's notice stops offering Undo.
///
/// FALSIFIER: `transfers.rs`, `library_top`: the Library's delete or move left out (the older reject mark is taken
/// back and nothing is said, "the press is answered", run red).
#[test]
fn library_ctrl_z_on_a_move_the_engine_no_longer_holds_says_so_and_takes_back_nothing_older() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let seq = move_rejects(&rig, &win);
    let marks = library_marks::undo_top().expect("the reject marks' newest stamp");
    win.settled(&rig);
    assert!(lf::offers(seq));
    win.actions.undo_move_held(seq).expect("the engine's record taken behind the Library's back");
    rig.ctrl("z", false);
    win.with(&rig, lf::step);
    {
        // The press's answer comes first in the tick (the door, then the engine's results): the notice after the move's.
        let notices = win.notices.borrow();
        let answer = notices.get(1).expect("the press is answered");
        assert_eq!(answer.text, "Undo move: 0 file(s) back in their folders", "the press is answered");
        assert_eq!(answer.kind, 3, "as a failure");
    }
    assert_eq!(library_marks::undo_top(), Some(marks), "that press takes back nothing older");
    assert!(!lf::offers(seq));
    assert_eq!(win.retired.borrow().as_slice(), [seq], "the move's notice stops offering Undo");
    win.until(&rig, "the engine's own undo ends", |w| w.texts().iter().any(|t| t == "Undo move: 3 file(s) back in their folders"));
    win.settled(&rig);
}

/// ONLY IN THE LIBRARY THAT COVERS THE ACT. A person deletes photos of two folders, then shows another top folder: the
/// delete's Recover is hidden there, and Ctrl+Z there takes nothing back (and retires nothing). Back on the first top
/// folder the notice offers Recover again, and Ctrl+Z brings both folders' files back.
///
/// FALSIFIERS: `library_file_ops.rs`, `undo_top`: every record the engine holds in place of the offered ones (the
/// deletes read from `d.held`: the files come back while another top folder is shown, "Ctrl+Z on another top folder
/// takes nothing back", run red); `transfers.rs`, `library_top`: the Library's delete or move left out (nothing is
/// said back on the first top folder, "back on its own top folder", run red).
#[test]
fn library_ctrl_z_takes_a_delete_back_only_in_the_library_that_covers_it() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let seq = deleted(&rig, &win, &[("a", 0), ("b", 0)]);
    win.settled(&rig);
    assert!(lf::offers(seq));
    let other = Real::new(&["z"], 2);
    write_real_photos(&other, 48, 32);
    until_on(&win, &rig, &other.root, "the other top folder walked", |_| walked(&rig, &other.root));
    assert!(!lf::offers(seq) && !lf::any_delete(), "another top folder: Recover hidden");
    assert_eq!(key_step(&rig.app), UndoStep::NothingInLibrary, "and the key has nothing of this Library to take back");
    rig.ctrl("z", false);
    let ticks = Cell::new(0);
    until_on(&win, &rig, &other.root, "three ticks on the other top folder", |_| {
        ticks.set(ticks.get() + 1);
        ticks.get() >= 3
    });
    assert!(win.notices.borrow().len() == 1 && !photo(&rig, "a", 0).exists() && !photo(&rig, "b", 0).exists(), "Ctrl+Z on another top folder takes nothing back");
    assert!(win.retired.borrow().is_empty() && win.notices.borrow()[0].recover, "and the notice keeps its Recover");
    win.until(&rig, "back on the first top folder, Recover offered again", |_| walked(&rig, &rig.tree.root) && lf::offers(seq));
    rig.ctrl("z", false);
    win.with(&rig, lf::step);
    assert_eq!(last_said(&win).as_deref(), Some("Recovering…"), "back on its own top folder Ctrl+Z recovers the delete");
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], format!("Recovered 2 file(s) from the {}", crate::platform::bin_noun()));
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "b", 0).is_file(), "both folders' files are back");
}

/// A DELETE ON ITS WAY HOLDS THE KEY ONLY IN THE LIBRARY IT WAS PRESSED IN, as an offered act is offered only there.
/// A person rates a photo and confirms a delete that still runs: in that Library the key does nothing. On another top
/// folder the delete on its way is no act of the Library shown (the key's step is the marks' own again); back on the
/// first top folder, the delete still running, the key does nothing again and the star stays. Once the delete has
/// ended, Ctrl+Z brings it back.
///
/// FALSIFIER: `library_file_ops.rs`, `offered`: the acts on their way not asked each tick (the `flight.here` line
/// dropped: on the other top folder the delete on its way is still the Library's newest act, "another top folder: the
/// delete on its way is not this Library's act", run red).
#[test]
fn library_ctrl_z_holds_for_a_delete_on_its_way_only_in_the_library_it_was_pressed_in() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let star = star(&rig, "c", 1);
    let held = hold_at_the_bin(&win);
    delete_pressed(&rig, &win, &[("a", 0), ("b", 0)]);
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay, "in its own Library the delete on its way is the newest act");
    let other = Real::new(&["z"], 2);
    write_real_photos(&other, 48, 32);
    until_on(&win, &rig, &other.root, "the other top folder walked", |_| walked(&rig, &other.root));
    assert!(win.notices.borrow().is_empty() && photo(&rig, "a", 0).is_file(), "the delete still runs");
    assert_eq!(lf::undo_top(), None, "another top folder: the delete on its way is not this Library's act");
    assert_eq!(key_step(&rig.app), UndoStep::Library, "the key's step there is the marks' own");
    win.until(&rig, "back on the first top folder", |_| walked(&rig, &rig.tree.root));
    assert!(win.notices.borrow().is_empty() && photo(&rig, "a", 0).is_file(), "the delete still runs");
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay, "back in its own Library it is the newest act again");
    rig.ctrl("z", false);
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "the older star stays");
    drop(held);
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    let seq = win.notices.borrow()[0].seq.expect("the delete's stamp");
    win.until(&rig, "Recover offered", |_| lf::offers(seq));
    rig.ctrl("z", false);
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "b", 0).is_file(), "both folders' files are back");
    assert_eq!((library_marks::undo_top(), saved_stars(&rig, "c", 1)), (Some(star), 3), "and the star is still the Library's newest marking action");
}

/// A DELETE THAT SENT NOTHING IS NO ACT TO TAKE BACK, AND IS IN NOBODY'S WAY ONCE ITS RESULT IS SAID. A person rates a
/// photo and confirms the delete of another whose file has left the folder since the count: nothing goes to the bin,
/// the notice offers no Recover. Its result said, the delete is on its way no longer (also while another file
/// operation keeps the engine from ever being idle), and Ctrl+Z takes back the star: the newest act that can be taken
/// back.
///
/// FALSIFIER: `library_file_ops.rs`, `delete_result`: the result not counted as the delete's landing (`landed(true)`
/// dropped: the delete stays on its way for as long as the other operation runs, "its result said, the delete is on
/// its way no longer", run red).
#[test]
fn library_ctrl_z_after_a_delete_that_sent_nothing_takes_back_the_star_before_it() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    let star = star(&rig, "c", 1);
    delete_asked(&rig, &win, &[("a", 0)]);
    fs::remove_file(photo(&rig, "a", 0)).unwrap(); // the photo leaves the folder behind the Library's back
    win.answer(&rig, 2);
    win.busy.store(true, Ordering::SeqCst); // another file operation runs from here on: the engine is never idle
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay, "pressed: on its way");
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    {
        let notices = win.notices.borrow();
        assert!(!notices[0].recover && notices[0].seq.is_none(), "nothing went to the bin: no Recover ({})", notices[0].text);
    }
    assert_eq!(lf::undo_top(), None, "its result said, the delete is on its way no longer");
    assert_eq!(library_top(&rig.app), Some(LibraryTop::Marks(star)), "the star is the newest act that can be taken back");
    win.busy.store(false, Ordering::SeqCst);
    rig.app.set_sel_busy(false);
    rig.ctrl("z", false);
    assert_eq!(stars(&rig, "c", 1), 0, "Ctrl+Z takes back the star");
}

/// AN ACT WHOSE RESULT NEVER COMES DOES NOT HOLD THE KEY FOR THE REST OF THE SESSION. A delete that sent nothing (as
/// above) has its result taken from the engine behind the Library's back, so the Library never says it: for the
/// Library the delete is still on its way. At the next tick the engine is idle, so nothing can be on its way, and
/// Ctrl+Z takes back the star.
///
/// FALSIFIER: `library_file_ops.rs`, `results`: the acts on their way not forgotten when the engine is idle (the
/// `if idle { .. }` lines dropped: the key does nothing for the rest of the session, "the engine is idle: nothing is
/// on its way", run red).
#[test]
fn library_ctrl_z_is_not_held_by_a_delete_whose_result_never_came() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = win_on_the_act_clock(&rig);
    wire_ctrl_z(&rig);
    star(&rig, "c", 1);
    delete_asked(&rig, &win, &[("a", 0)]);
    fs::remove_file(photo(&rig, "a", 0)).unwrap();
    win.answer(&rig, 2);
    let end = Instant::now() + Duration::from_secs(30);
    while win.actions.take_delete_result().is_none() {
        assert!(Instant::now() < end, "never: the delete's result");
        std::thread::yield_now();
    }
    while !win.actions.idle() {
        assert!(Instant::now() < end, "never: the engine idle");
        std::thread::yield_now();
    }
    assert_eq!(key_step(&rig.app), UndoStep::LibraryFilesOnTheirWay, "no result said: for the Library the delete is still on its way");
    win.with(&rig, lf::step);
    assert!(win.notices.borrow().is_empty(), "the Library never heard of the result");
    assert_eq!(lf::undo_top(), None, "the engine is idle: nothing is on its way");
    rig.ctrl("z", false);
    assert_eq!(stars(&rig, "c", 1), 0, "Ctrl+Z takes back the star");
}

/// THE DECISION, STATE BY STATE (`transfers::library_top`, then `transfers::undo_step`): the Library's own delete or
/// move against its marks and against the photo view's acts, by their stamps; still on its way; only while the Library
/// is shown.
///
/// FALSIFIERS: `transfers.rs`, `undo_step`: the `offered: true` pattern dropped from the `LibraryFiles` arm (an act on
/// its way is pressed as if its notice offered it, "still on its way", run red); `library_top`: `files` taken while
/// the Library is not shown (`files.filter(|_| mounted)` without its filter: "not shown").
#[test]
fn library_ctrl_z_takes_the_newest_act_of_the_one_line_by_its_stamp() {
    use crate::support::{UndoArm, UndoEntry};
    let cull = UndoEntry::Cull { id: crate::identity::ShotIndex::first(1).id_at(0).expect("an id"), rating: 0, mark: 0 };
    let act = |recover, seq, offered| Some(FileAct { recover, seq, offered });
    let step = |marks, files, arm: Option<UndoArm>, returning, mounted| {
        transfers::undo_step(false, transfers::library_top(marks, files, mounted), arm, returning, false, arm.map(|_| &cull), mounted)
    };
    // The Library's own delete or move against its marks: the newer stamp.
    assert_eq!(step(Some(2), act(true, 9, true), None, None, true), UndoStep::LibraryFiles { recover: true, seq: 9 }, "a delete after a star: the delete");
    assert_eq!(step(Some(2), act(false, 9, true), None, None, true), UndoStep::LibraryFiles { recover: false, seq: 9 }, "a move after a star: the move");
    assert_eq!(step(Some(9), act(true, 2, true), None, None, true), UndoStep::Library, "a star after a delete: the star");
    assert_eq!(step(None, act(true, 2, true), None, None, true), UndoStep::LibraryFiles { recover: true, seq: 2 }, "a delete alone");
    // Still on its way: the press does nothing, and takes nothing older back.
    assert_eq!(step(Some(2), act(true, 9, false), None, None, true), UndoStep::LibraryFilesOnTheirWay, "still on its way");
    assert_eq!(step(Some(2), act(false, 9, false), Some(UndoArm::Stack(4)), None, true), UndoStep::LibraryFilesOnTheirWay, "nor the photo view's older star");
    assert_eq!(step(Some(12), act(true, 9, false), None, None, true), UndoStep::Library, "a star made after its press is the newer act");
    // Against the photo view's acts, in the Library: the newer stamp; the photo view's delete or move stays held.
    assert_eq!(step(None, act(true, 9, true), Some(UndoArm::Stack(4)), None, true), UndoStep::LibraryFiles { recover: true, seq: 9 });
    assert_eq!(step(None, act(true, 9, true), Some(UndoArm::Stack(12)), None, true), UndoStep::PhotoInLibrary, "the photo view's newer star first");
    assert_eq!(step(None, act(true, 9, true), Some(UndoArm::Delete(12)), None, true), UndoStep::HeldInLibrary, "the photo view's newer delete is held: the key does not skip it to the Library's older delete");
    assert_eq!(step(None, act(false, 9, true), Some(UndoArm::Move(12)), None, true), UndoStep::HeldInLibrary);
    // A photo still on its way back that is newer: the press takes nothing.
    assert_eq!(step(None, act(true, 9, true), None, Some(12), true), UndoStep::NothingInLibrary);
    assert_eq!(step(None, act(true, 9, true), None, Some(4), true), UndoStep::LibraryFiles { recover: true, seq: 9 });
    // Only while the Library is shown: on a list of several folders in the photo view only the marks are the Library's.
    assert_eq!(transfers::library_top(None, act(true, 9, true), false), None, "not shown");
    assert_eq!(transfers::library_top(Some(2), act(true, 9, true), false), Some(LibraryTop::Marks(2)), "not shown");
    assert_eq!(step(None, act(true, 9, true), Some(UndoArm::Delete(4)), None, false), UndoStep::PhotoView);
    // A delete of the photo view's pressed since the last tick waits first, as before.
    assert_eq!(transfers::undo_step(true, transfers::library_top(None, act(true, 9, true), true), None, None, false, None, true), UndoStep::Waits);
}

/// THE BELL'S UNDO CONTROL FOLLOWS THE KEY (`LibraryTop::control_enabled`, `pill_label`, which `publish_history`
/// publishes as `can-cull-undo` and `cull-undo-label`): lit when a press can do its work (a marking action always; the
/// Library's delete or move once its notice offers it and no other file operation runs, as the engine refuses both
/// take-backs then; never while it is on its way), and labelled "Undo move" for a move alone.
///
/// FALSIFIERS: `transfers.rs`, `LibraryTop::control_enabled`: `act.offered` alone (lit while the engine can only
/// refuse, "another file operation runs", run red); `pill_label`: the delete labelled as the move (`recover: false`
/// dropped from the pattern: "a delete reads the plain word").
#[test]
fn library_ctrl_z_and_the_bell_s_undo_control_agree() {
    let marks = LibraryTop::Marks(4);
    let files = |recover, offered| LibraryTop::Files(FileAct { recover, seq: 9, offered });
    assert_eq!((marks.seq(), files(true, true).seq()), (4, 9), "the rim follows the act's stamp");
    assert!(marks.control_enabled(false) && marks.control_enabled(true), "a marking action is taken back whatever runs");
    for recover in [false, true] {
        assert!(files(recover, true).control_enabled(false), "offered, nothing else running: lit");
        assert!(!files(recover, true).control_enabled(true), "another file operation runs: the engine refuses the take-back");
        assert!(!files(recover, false).control_enabled(false), "still on its way: nothing can take it back yet");
    }
    assert_eq!((files(false, true).pill_label(), files(false, false).pill_label()), ("Undo move", "Undo move"), "a move reads as the photo view's");
    assert_eq!((files(true, true).pill_label(), marks.pill_label()), ("Undo", "Undo"), "a delete reads the plain word");
}

/// RULE: THE KEY, THE BELL'S CUE AND THE MAC'S UNDO ROW READ THE SAME FACT THE SAME WAY. The Library's newest delete
/// or move (`library_file_ops::undo_top`) has exactly three readers in the app: Ctrl+Z's handler (`undo`), the tick's
/// publication of the Undo control (`publish_history`) and the Mac's Undo row (`menu_undo_kind`), and each hands it to
/// `library_top`, the one ordering against the Library's marks. In the key's handler the step of the Library's own
/// delete or move presses the notice's own door (`library_file_ops::take_back`) and ends the press there, so the photo
/// view's arms after it are never reached for it.
///
/// Why no behaviour test: the handlers need the window's whole shared state, which only `main()` builds, and the Mac's
/// row compiles only there; the rows above run the decision and the door these three places call.
///
/// FALSIFIERS: `transfers.rs`, `undo`: the `UndoStep::LibraryFiles` arm's `take_back` call removed ("the step presses
/// the notice's own door"); `publish_history`: the marks read alone, as before the fix (`library_marks::undo_top()`
/// with no `library_top`: the bell's Undo control names an older star while the key takes the delete back, "three
/// readers"; this is the code before the fix, run red).
#[test]
fn library_ctrl_z_and_its_cue_and_the_mac_row_read_the_library_s_file_acts() {
    use crate::test_source::{app_code, function_of, handler, name_at, rows_with};
    let app = app_code();
    let readers = rows_with(&app, "library_file_ops::undo_top(");
    let mut names: Vec<&str> = readers
        .iter()
        .map(|(_, rows, i)| {
            let opens = function_of(rows, *i).expect("the reader stands in a function");
            rows[opens].split("fn ").nth(1).and_then(|rest| rest.split('(').next()).unwrap_or_default()
        })
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["menu_undo_kind", "publish_history", "undo"], "three readers: the Mac's row, the bell's cue and the key");
    for (file, rows, i) in &readers {
        assert!(rows[*i].contains("library_top("), "{file}:{}: the fact is ordered against the marks by `library_top`", i + 1);
    }
    let undo = handler(&app, "undo");
    let arm = name_at(&undo, "UndoStep::LibraryFiles").next().expect("Ctrl+Z has the step of the Library's own delete or move");
    let body = &undo[arm..];
    let body = &body[..body[1..].find("UndoStep::").map_or(body.len(), |next| next + 1)];
    let pressed = body.find("library_file_ops::take_back(").expect("the step presses the notice's own door");
    assert!(body[pressed..].contains("return"), "and the press ends there");
}

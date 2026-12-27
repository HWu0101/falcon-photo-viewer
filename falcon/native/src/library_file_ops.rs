//! THE LIBRARY'S FILE ACTIONS, THE SCREEN SIDE (the brief LIBFILES, 27 November 2026): Copy picks, Move rejected and
//! Empty from the Review panel over the Library, Delete from the Library's right-click menu and the Del key, and the
//! notices' Undo (a move) and Recover (a delete). The working parts across folders are `library_files.rs` (the engine:
//! what is copied, moved, counted and sent to the bin, in every folder); this file is what the person sees and presses.
//!
//! - **The buttons' numbers**: Copy reads the panel's set (`lib-count-out-col1`, `library_export::publish`), Move the
//!   Library's rejected photos (`lib-count-rejects`, `roll_review.rs`), Empty the files in the Rejected folders of the
//!   Library's folders (`lib-count-bin`, [`count_bin`]: counted off the window thread once the walk has ended, again
//!   after each action of this file, never each frame).
//! - **Each question** is the one confirm dialog's (`confirm_dialog_core.rs`: kinds 1, 2, 3 and 6, told through
//!   `tell_library_files`); its answer comes back through `library-files-answer` ([`answered`]). Over SEVERAL folders it
//!   says the owner's picked words with the per-folder list (`library_file_words.rs`); over ONE folder the photo view's
//!   own words. Copy's and Move's words follow the roll while the dialog is open ([`retell`]); Empty and Delete are
//!   asked over a plan the engine counted, and a plan the roll moved on from is refused by the engine and said.
//! - **The scope**: Copy takes the panel's displayed photos (the tab's list, rejected photos by its switch); Move every
//!   rejected photo the Library shows; Empty the Rejected folder of every folder the Library shows; Delete the photos
//!   the menu or the key named ([`ask_delete`]).
//! - **The results** are the engine's, said as one notice each ([`results`]), with every count that did not go
//!   through; a move's notice offers Undo and a delete's Recover, each for every folder of that one action, while the
//!   Library shows a roll that covers the action ([`offers`]: the engine's own records decide). Elsewhere (another top
//!   folder, the Timeline without a Picks folder the action touched, the photo view) the button is hidden and comes
//!   back with the Library's cover, as the photo view's comes back with its folder; a notice stops offering it for
//!   good only when the engine no longer holds the record ([`offered`]). The notices' buttons call the photo view's
//!   `undo-move` and `recover-delete`, which hand a Library stamp here first ([`take_back`]): stamps come from one
//!   clock, so a stamp is the Library's or the photo view's, never both. The engine takes the act back from its own
//!   record, so a press while the Library walks its folders again is carried out at once ([`back_asked`]).
//! - **Ctrl+Z over the Library** reaches these acts in the app's one line of history, by their stamps (the interaction
//!   audit's F17.3, 27 December 2026): [`undo_top`] is the Library's newest delete or move, which
//!   `transfers::library_top` orders against its marks, and `transfers::undo_step` against the photo view's acts. For an
//!   act its notice offers back, the key presses that notice's own door ([`take_back`]), so the button's safeguards are
//!   the key's. An act still on its way (pressed, its result not said yet: [`on_its_way`]) can be taken back by nothing
//!   yet, and the key takes nothing OLDER back in its place.
//! - **After an action** the Library shows the truth: new Picks folders are taken in by the walk that runs
//!   (`RollView::take_in`, as the export's); anything that removed or returned photos asks ONE fresh walk that keeps
//!   the person's place (`RollView::walk_again`), since the roll has no way to list one shown folder again.
//! - Nothing here passes the photo view's write gate (`library_open::permit`): that gate holds the file actions of a
//!   photo OPENED from a Library of several folders, which stay held (not this job's).
use crate::confirm_dialog::{self, ConfirmKind, LibraryFiles};
use crate::library_export::{folder_name, folders_of, members, split_of, top_folder};
use crate::library_file_words as words;
use crate::library_files::delete::{DeletePlan, DeleteResult};
use crate::library_files::empty::{EmptyRejectedPlan, EmptyRejectedResult};
use crate::library_files::{self, FileActions, FileResult, PicksDestination, ResultKind, SubmitError};
use crate::operation_notices::NotifEntry;
use crate::roll_model::{MarkSelection, RollSnapshot};
use crate::support::{self, CopyContent};
use crate::window_state::{Frame, Shared};
use crate::{i18n, log_event, roll_view, show_transient_toast, MainWindow};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Instant;

const REJECT: u8 = 16;

/// The folder tag of this file's notices (`NotifEntry::dir`): no real folder's, so the bell's rows offer their Undo and
/// Recover by [`offers`] alone, never because the photo view stands on some folder.
pub(crate) const NOTICE_DIR: &str = "\u{0}library";

/// What the Library's menu or the Del key asked to delete: the photos as ranks of `shown`, and the same photos as the
/// marks' selection ("Mark as rejected", the dialog's middle choice).
pub(crate) struct DeleteAsk {
    pub(crate) shown: Arc<RollSnapshot>,
    pub(crate) ranks: Vec<usize>,
    pub(crate) marks: MarkSelection,
}

/// What the rest of the app hands this file between ticks, and what it reads of it: on the window's thread.
#[derive(Default)]
struct Door {
    delete: Option<DeleteAsk>,
    /// Stamps the notices' buttons asked to take back (`true`: a Recover).
    back: Vec<(bool, u64)>,
    /// The moves and the deletes the Library offers to take back now ([`offered`]).
    moves: Vec<u64>,
    deletes: Vec<u64>,
    /// Every stamp the engine held at the last tick, offered or not: a notice is retired when its stamp leaves it.
    held: Vec<u64>,
    /// The deletes and the moves pressed over the Library whose results are not said yet, oldest first
    /// ([`on_its_way`], [`landed`]).
    flights: Vec<Flight>,
}

/// A delete or a move the engine accepted at a press over the Library, until its result is said.
struct Flight {
    /// A delete; false: a move.
    delete: bool,
    /// The act's stamp (`FileActions::newest_stamp`, read at the press).
    seq: u64,
    /// The Library's top folder at the press (`None`: not known then).
    root: Option<PathBuf>,
    /// The Library is shown on that top folder: true at the press, which is made there, then asked each tick
    /// ([`offered`]).
    here: bool,
}

thread_local! {
    static DOOR: RefCell<Door> = RefCell::default();
}

/// THE LIBRARY'S NEWEST DELETE OR MOVE IN THE ONE LINE OF HISTORY ([`undo_top`]): what Ctrl+Z, the bell's Undo control
/// and the Mac's Undo row order against the Library's marks and the photo view's acts (`transfers::library_top`,
/// `transfers::undo_step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileAct {
    /// A delete, which its notice's Recover takes back ([`take_back`]'s `recover`); false: a move, its notice's Undo.
    pub(crate) recover: bool,
    /// The act's stamp, off the app's one act clock, taken at the press: a star made while the act runs is the newer
    /// act, whichever ends first.
    pub(crate) seq: u64,
    /// Its notice offers the button now ([`offers`]). False: the act is still on its way (pressed, its result not said
    /// yet), so nothing can take it back yet.
    pub(crate) offered: bool,
}

/// The newest delete or move Ctrl+Z reaches in the Library shown now: of the acts its notices offer to take back
/// ([`offered`]: the Library is shown and its roll covers the act, so never another top folder's) and of the acts
/// still on their way under the shown top folder. `None`: the Library has no such act, or is not shown.
pub(crate) fn undo_top() -> Option<FileAct> {
    DOOR.with(|d| {
        let d = d.borrow();
        let moves = d.moves.iter().map(|&seq| FileAct { recover: false, seq, offered: true });
        let deletes = d.deletes.iter().map(|&seq| FileAct { recover: true, seq, offered: true });
        // An act whose notice already offers the button is on its way no longer, whatever this list still says.
        let flights = d.flights.iter().filter(|f| f.here && !d.moves.contains(&f.seq) && !d.deletes.contains(&f.seq));
        moves.chain(deletes).chain(flights.map(|f| FileAct { recover: f.delete, seq: f.seq, offered: false })).max_by_key(|act| act.seq)
    })
}

/// The engine accepted a delete (or a move) pressed over the Library: until its result is said ([`landed`]) it is the
/// Library's newest act and nothing can take it back yet, so Ctrl+Z pressed meanwhile does nothing; above all it takes
/// nothing OLDER back in its place ([`undo_top`]).
fn on_its_way(w: &Window<'_>, actions: &FileActions, delete: bool) {
    let flight = Flight { delete, seq: actions.newest_stamp(), root: top_now(w), here: true };
    DOOR.with(|d| d.borrow_mut().flights.push(flight));
}

/// The result of a delete (or a move) is said: the oldest one on its way is on its way no longer. The engine reports
/// each kind in the order of the presses (one move runs at a time; the deletes go through the one file queue).
fn landed(delete: bool) {
    DOOR.with(|d| {
        let mut d = d.borrow_mut();
        if let Some(at) = d.flights.iter().position(|f| f.delete == delete) {
            d.flights.remove(at);
        }
    });
}

/// The Library's menu and the Del key: these photos are asked about at the next tick.
pub(crate) fn ask_delete(ask: DeleteAsk) {
    DOOR.with(|d| d.borrow_mut().delete = Some(ask));
}

/// Whether the Library's menu or the Del key asked a delete since the last look, which this takes (a row's way to see
/// the press without the tick's step).
#[cfg(test)]
pub(crate) fn take_delete_asked() -> bool {
    DOOR.with(|d| d.borrow_mut().delete.take().is_some())
}

/// A notice's Undo (`recover` false) or Recover: true when the stamp is one the Library offers; it is taken back at the
/// next tick, from the engine's own record ([`back_asked`]: no shown roll or ended walk needed), and the photo view's
/// handler does nothing.
pub(crate) fn take_back(recover: bool, seq: u64) -> bool {
    DOOR.with(|d| {
        let mut d = d.borrow_mut();
        let live = if recover { d.deletes.contains(&seq) } else { d.moves.contains(&seq) };
        if live && !d.back.contains(&(recover, seq)) {
            d.back.push((recover, seq));
        }
        live
    })
}

/// Whether the Library can take this act back now: its notice's button is offered.
pub(crate) fn offers(seq: u64) -> bool {
    DOOR.with(|d| {
        let d = d.borrow();
        d.moves.contains(&seq) || d.deletes.contains(&seq)
    })
}

/// Whether the Library has a move to undo (`can-undo-move`) or a delete to recover (`can-recover`).
pub(crate) fn any_move() -> bool {
    DOOR.with(|d| !d.borrow().moves.is_empty())
}
pub(crate) fn any_delete() -> bool {
    DOOR.with(|d| !d.borrow().deletes.is_empty())
}

/// Where a question stands.
#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    /// Copy's dialog is open.
    Copy,
    /// Move's dialog is open.
    Move,
    /// Empty's count runs (`prepare_empty_rejected`), then its dialog is open over the plan.
    EmptyCounting(mpsc::Receiver<EmptyRejectedPlan>),
    Empty(EmptyRejectedPlan),
    /// Delete's count runs (`prepare_delete`), then its dialog is open over the plan.
    DeleteCounting(mpsc::Receiver<DeletePlan>, MarkSelection),
    Delete(DeletePlan, MarkSelection),
}

/// What Copy's and Move's words were last told from: the shown publication, its review counts, the tab, the rejected
/// photos' switch, the FILES switch and the place.
type ToldKey = (usize, u64, u64, i32, bool, i32, i32);

/// The Library's file actions between ticks (kept in `transfers::State`).
#[derive(Default)]
pub(crate) struct State {
    stage: RefCell<Stage>,
    told: Cell<Option<ToldKey>>,
    /// The copy that runs: what it copies (its result's noun), 0 RAW + image, 1 RAW only, 2 image only.
    copy_content: Cell<i32>,
    /// Empty's count for the button: what it was last asked for (the roll's session, its folders, [`State::changes`]),
    /// and the count that runs.
    bin_key: Cell<Option<(usize, usize, u64)>>,
    bin_run: RefCell<Option<mpsc::Receiver<EmptyRejectedPlan>>>,
    /// How many results changed files so far: the button's count is asked again after each.
    changes: Cell<u64>,
    /// The top folder a fresh walk is wanted of ([`walk_wanted`]).
    walk: RefCell<Option<PathBuf>>,
    walk_outputs: RefCell<Vec<crate::roll_model::arrivals::OwnOutputs>>,
}

/// WHAT THE LIBRARY'S FILE ACTIONS READ AND WRITE OF THE WINDOW: the app's own pieces ([`with_window`]), or a row's.
pub(crate) struct Window<'a> {
    pub(crate) app: &'a MainWindow,
    pub(crate) state: &'a State,
    pub(crate) confirm: &'a confirm_dialog::State,
    pub(crate) roll: &'a RefCell<roll_view::RollView>,
    /// The Library's file actions (`library_files::actions`).
    pub(crate) actions: Option<Rc<FileActions>>,
    /// The notices waiting for the bell and the card (`notices.pending`).
    pub(crate) notices: &'a RefCell<Vec<NotifEntry>>,
    /// The app's short notification (`show_transient_toast`).
    pub(crate) say: &'a dyn Fn(&str),
    /// "Mark as rejected": these photos get the reject mark through the Library's marks (`roll_view::mark_rejected`).
    pub(crate) reject: &'a dyn Fn(&MarkSelection),
    /// These stamps' notices stop offering their buttons (`operation_notices::retire_row_offer`), and the bell's rows are
    /// made again (also with none: the offers changed, [`offers`]).
    pub(crate) retire: &'a dyn Fn(&[u64]),
}

/// The app's [`Window`], for the length of `act`.
fn with_window<R>(app: &MainWindow, shared: &Shared, act: impl FnOnce(&Window<'_>) -> R) -> R {
    let say = |text: &str| show_transient_toast(app, &shared.notices.toast_counts_unread, &shared.notices.toast_left, text, 10_000);
    let reject = |marks: &MarkSelection| roll_view::mark_rejected(app, &shared.library.roll, marks, &shared.notices.pending);
    let retire = |seqs: &[u64]| {
        for &seq in seqs {
            crate::operation_notices::retire_row_offer(&mut shared.notices.log.borrow_mut(), seq);
        }
        crate::operation_notices::rebuild_notif_model(
            &shared.notices.model, &shared.notices.log.borrow(), Instant::now(), &shared.folder_opening.memory.scanned_dir.borrow(),
        );
    };
    act(&Window {
        app,
        state: &shared.transfers.library_files,
        confirm: &shared.confirm_dialog,
        roll: &shared.library.roll,
        actions: library_files::actions(),
        notices: &shared.notices.pending,
        say: &say,
        reject: &reject,
        retire: &retire,
    })
}

/// The panel's three buttons, the Del key and the dialog's answers over the Library (once, where the window is wired).
pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_files_ask(move |kind| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| ask(w, kind));
        }
    });
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_files_answer(move |code| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| answered(w, code));
        }
    });
}

/// The frame pipeline's step (after the roll's frame and the export's step).
pub(crate) fn frame(frame: &Frame<'_>) {
    with_window(frame.app, frame.shared, step);
}

fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn idle(w: &Window<'_>) -> bool {
    matches!(*w.state.stage.borrow(), Stage::Idle)
}

/// A question is given up: its dialog closes (when it is this file's) and nothing is changed.
fn drop_question(w: &Window<'_>, why: &str) {
    log_event(&format!("library files: {why}"));
    let was = std::mem::take(&mut *w.state.stage.borrow_mut());
    if matches!(was, Stage::Copy | Stage::Move | Stage::Empty(_) | Stage::Delete(..)) && w.app.get_confirm_kind() != 0 {
        w.app.set_confirm_kind(0);
    }
    w.state.told.set(None);
}

/// A refusal of the engine at a press: said in the photo view's words for a busy queue, in ours for a roll that moved
/// on; anything else is logged.
fn refused(w: &Window<'_>, what: &str, why: SubmitError) {
    match why {
        SubmitError::Busy => (w.say)(i18n::tr("Busy with another file operation — try again in a moment")),
        SubmitError::ListChanged { .. } => (w.say)(i18n::tr("The Library's list changed — nothing was changed, try again")),
        _ => {}
    }
    drop_question(w, &format!("{what} refused ({why:?})"));
}

/// The panel's button of `kind` (the confirm dialog's number: 1 Copy, 2 Move, 3 Empty) was pressed over the Library.
pub(crate) fn ask(w: &Window<'_>, kind: i32) {
    let app = w.app;
    if !app.get_library_mounted() || app.get_opening_photo() || app.get_sel_busy() || app.get_confirm_kind() != 0 || !idle(w) {
        return;
    }
    match kind {
        1 | 2 => {
            *w.state.stage.borrow_mut() = if kind == 1 { Stage::Copy } else { Stage::Move };
            w.state.told.set(None);
            // Told before the open with the rejected photos' switch as the open sets it (`copy_set`), so the first
            // frame of the dialog has its words.
            if retell(w) {
                confirm_dialog::ask(app, w.confirm, if kind == 1 { ConfirmKind::CopyPicks } else { ConfirmKind::MoveRejects });
            } else {
                drop_question(w, "nothing to ask about");
            }
        }
        3 => {
            let scope = w.roll.try_borrow().ok().and_then(|roll| roll.file_scope());
            let (Some(scope), Some(actions)) = (scope, w.actions.as_ref()) else { return };
            match actions.prepare_empty_rejected(scope) {
                Ok(rx) => *w.state.stage.borrow_mut() = Stage::EmptyCounting(rx),
                Err(why) => refused(w, "Empty's count", why),
            }
        }
        _ => {}
    }
}

/// The photos Copy takes of the panel's list, and how many of the list are rejected.
fn copy_set(w: &Window<'_>, roll: &roll_view::RollView) -> Option<(Arc<RollSnapshot>, Vec<usize>, usize)> {
    let (shown, ranks, _) = roll.review_set()?;
    // The rejected photos' switch as the dialog shows it; before the dialog is open, as its open sets it.
    let filt = w.app.get_filter_mode();
    let include = support::include_rejects_effective(w.app.get_confirm_kind() == ConfirmKind::CopyPicks as i32, w.app.get_include_rejects(), filt);
    let (set, rejects) = members(shown, ranks, filt, include);
    Some((shown.clone(), set, rejects))
}

/// Every rejected photo the Library shows.
fn move_set(roll: &roll_view::RollView) -> Option<(Arc<RollSnapshot>, Vec<usize>)> {
    let shown = roll.shown_snapshot()?;
    let set = (0..shown.order.photos.len()).filter(|&rank| shown.review_list.value(rank) & REJECT != 0).collect();
    Some((shown, set))
}

/// Where Copy puts its copies: the switch "COPY TO" when the two places differ for the set, else each photo's own
/// folder (which is the top folder for every photo, the one place both choices name).
fn copy_place(app: &MainWindow, split: bool) -> PicksDestination {
    if split && app.get_lib_copy_dest() == 0 { PicksDestination::Root } else { PicksDestination::EachFolder }
}

/// Copy's and Move's words, told again when what they are counted from changed (the roll's publication, a mark, the
/// dialog's switches). False: there is nothing to ask about (no roll, or no photo).
fn retell(w: &Window<'_>) -> bool {
    let app = w.app;
    let copy = match *w.state.stage.borrow() {
        Stage::Copy => true,
        Stage::Move => false,
        _ => return true,
    };
    let Ok(roll) = w.roll.try_borrow() else { return true };
    let (filt, content, dest) = (app.get_filter_mode(), app.get_copy_content(), app.get_lib_copy_dest());
    let include = app.get_confirm_kind() == ConfirmKind::CopyPicks as i32 && app.get_include_rejects();
    let told = if copy {
        let Some((shown, set, _)) = copy_set(w, &roll) else { return false };
        let relists = roll.review_set().map_or(0, |(_, _, relists)| relists);
        let key = (Arc::as_ptr(&shown) as usize, shown.review_counts.source_revision, relists, filt, include, content, dest);
        if w.state.told.get() == Some(key) {
            return true;
        }
        w.state.told.set(Some(key));
        copy_words(&shown, &set, filt, CopyContent::from_i32(content), dest == 0)
    } else {
        let Some((shown, set)) = move_set(&roll) else { return false };
        let key = (Arc::as_ptr(&shown) as usize, shown.review_counts.source_revision, 0, 0, false, 0, 0);
        if w.state.told.get() == Some(key) {
            return true;
        }
        w.state.told.set(Some(key));
        move_words(&shown, &set)
    };
    let any = told.count > 0;
    w.confirm.tell_library_files(told);
    // The dialog's own step ran before this one in the frame: an open dialog takes the new words now, not a frame late.
    if app.get_confirm_kind() != 0 {
        confirm_dialog::step(app, w.confirm);
    }
    any
}

/// Copy's dialog over `set` of `shown`, with the switch "COPY TO" each time: over one place the photo view's words; with
/// the two places apart, the words of the place chosen (`one`: the one Picks folder in the top folder).
pub(crate) fn copy_words(shown: &RollSnapshot, set: &[usize], filt: i32, content: CopyContent, one: bool) -> LibraryFiles {
    let n = set.len();
    let split = split_of(shown, set);
    let folders = folders_of(shown, set).len();
    let top = top_folder(shown).map(|p| folder_name(p)).unwrap_or_default();
    let content_i = match content {
        CopyContent::Both => 0,
        CopyContent::RawOnly => 1,
        CopyContent::JpgOnly => 2,
    };
    let (title, body) = if split && one {
        (words::copy_title_one(filt, n, folders), words::copy_body_one(&top))
    } else if split && folders >= 2 {
        (words::copy_title_each(filt, folders), words::copy_body_each(filt, content))
    } else {
        (support::out_confirm_title(filt, n), support::out_confirm_body(filt, n, content_i))
    };
    // The row "COPY TO" is asked each time (DECISIONS LB21, LQ9: "ask each time"), also when the two places are one.
    LibraryFiles { count: count_i32(n), title: title.into(), body: body.into(), places: true, enabled: n > 0, ..LibraryFiles::default() }
}

/// The folders `set` lies in with how many of it each holds, in the Library's order.
fn per_folder(shown: &RollSnapshot, set: &[usize]) -> Vec<(PathBuf, usize)> {
    let mut out: Vec<(u32, PathBuf, usize)> = Vec::new();
    for &rank in set {
        let Some(key) = shown.order.photos.get(rank) else { continue };
        match out.iter_mut().find(|(ix, _, _)| *ix == key.folder) {
            Some(row) => row.2 += 1,
            None => {
                if let Some(node) = shown.folders.get(&key.folder) {
                    out.push((key.folder, node.path.as_ref().clone(), 1));
                }
            }
        }
    }
    out.into_iter().map(|(_, dir, n)| (dir, n)).collect()
}

/// Move's dialog over `set` of `shown`: over one folder the photo view's words (told as none: the dialog's own); over
/// several, the picked words and one line a folder.
pub(crate) fn move_words(shown: &RollSnapshot, set: &[usize]) -> LibraryFiles {
    let rows = per_folder(shown, set);
    let top = top_folder(shown).map(|p| p.as_ref().clone()).unwrap_or_default();
    let mut told = LibraryFiles { count: count_i32(set.len()), enabled: !set.is_empty(), ..LibraryFiles::default() };
    if rows.len() >= 2 {
        told.title = words::move_title(rows.len()).into();
        told.body = words::move_body().into();
        told.list = rows.iter().map(|(dir, n)| words::folder_line(*n, &top, dir, true).into()).collect();
    }
    told
}

/// Empty's dialog over the engine's count `plan` (the Library's top folder `top`): over one Rejected folder the photo
/// view's words for its drive; over several, the picked words and one line a Rejected folder. A drive with no bin keeps
/// the built rule: every folder on such a drive, the "gone for good" words and button; some, the bin's words and one
/// warning line that counts the files that cannot come back.
pub(crate) fn empty_words(plan: &EmptyRejectedPlan, top: &Path) -> LibraryFiles {
    let folders = plan.folders();
    let files: usize = folders.values().map(|n| n.files).sum();
    let for_good: usize = folders.values().map(|n| n.for_good).sum();
    let all_for_good = files > 0 && for_good == files;
    let mut told = LibraryFiles { count: count_i32(files), enabled: files > 0, ..LibraryFiles::default() };
    if folders.len() >= 2 {
        told.title = words::empty_title(folders.len(), all_for_good).into();
        told.list = folders.iter().map(|(dir, n)| words::folder_line(n.files, top, dir, true).into()).collect();
        told.label = if all_for_good { crate::platform::no_bin_confirm() } else { i18n::tr(crate::platform::PLATFORM.empty_to_trash).to_string() }.into();
    } else {
        let (title, body, label) = support::empty_words(all_for_good, files);
        (told.title, told.body, told.label) = (title.into(), body.into(), label.into());
    }
    if for_good > 0 && !all_for_good {
        told.notices.push(words::empty_for_good_notice(for_good).into());
    }
    told
}

/// Delete's dialog over the engine's count `plan` (the Library's top folder `top`; `marks`: the photos asked about, for
/// one photo's name). One photo: the built single-photo dialog. Several photos of one folder: the built selection
/// dialog. Several folders: the picked words and one line a folder. A photo that cannot come back (a drive with no bin,
/// or a file only in the cloud) keeps the built rule: all of them, the "for good" words and button; some, one warning
/// line that counts them.
pub(crate) fn delete_words(plan: &DeletePlan, top: &Path, marks: &MarkSelection) -> LibraryFiles {
    let rows: Vec<(&PathBuf, usize)> = plan.folders.iter().map(|(dir, n)| (dir, n.bin.photos + n.for_good.photos)).filter(|(_, n)| *n > 0).collect();
    let photos: usize = rows.iter().map(|(_, n)| n).sum();
    let files: usize = plan.folders.values().map(|n| n.bin.files + n.for_good.files).sum();
    let for_good: usize = plan.folders.values().map(|n| n.for_good.photos).sum();
    let all_for_good = photos > 0 && for_good == photos;
    let route = if all_for_good { support::DeleteRoute::NoBin } else { support::DeleteRoute::Bin { asks: true } };
    // The photo files asked about (a pair is two), to tell the sidecars among the plan's files when every asked photo
    // was counted.
    let shots: Vec<crate::Shot> = marks.photos().map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect();
    let images: usize = shots.iter().map(|s| usize::from(s.raw.is_some()) + usize::from(s.jpg.is_some())).sum();
    let sidecars = if shots.len() == photos { files.saturating_sub(images) } else { 0 };
    let mut told = LibraryFiles { count: count_i32(photos), enabled: photos > 0, ..LibraryFiles::default() };
    if rows.len() >= 2 {
        told.heading = if all_for_good { crate::platform::no_bin_title_many(photos) } else { support::bulk_delete_title(photos) }.into();
        told.title = words::delete_line(rows.len(), all_for_good).into();
        told.body = words::delete_body(all_for_good).into();
        told.list = rows.iter().map(|(dir, n)| words::folder_line(*n, top, dir, false).into()).collect();
        told.label = if all_for_good { crate::platform::no_bin_confirm() } else { i18n::tr(crate::platform::PLATFORM.move_to_trash).to_string() }.into();
    } else {
        let w = match (photos, shots.first()) {
            (1, Some(shot)) if shots.len() == 1 => crate::one_delete_words(&route, shot, sidecars),
            _ => support::bulk_delete_words(&route, photos, files, sidecars),
        };
        told.plain = true;
        (told.title, told.body, told.label) = (w.title.into(), w.body.into(), w.confirm.into());
    }
    if for_good > 0 && !all_for_good {
        told.notices.push(words::delete_for_good_notice(for_good).into());
    }
    told
}

/// The Library's top folder now (`None`: no roll).
fn top_now(w: &Window<'_>) -> Option<PathBuf> {
    w.roll.try_borrow().ok()?.folder().map(|p| p.to_path_buf())
}

/// Empty's count for the panel's button: asked once the walk has ended, for the folders the Library shows, and again
/// after each result that changed files; while a count runs the last number stands.
fn count_bin(w: &Window<'_>) {
    let app = w.app;
    let running = w.state.bin_run.borrow_mut().take();
    if let Some(rx) = running {
        match rx.try_recv() {
            Ok(plan) => app.set_lib_count_bin(count_i32(plan.folders().values().map(|n| n.files).sum())),
            Err(mpsc::TryRecvError::Empty) => *w.state.bin_run.borrow_mut() = Some(rx),
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        return;
    }
    if !app.get_library_mounted() || !app.get_sel_open() {
        return;
    }
    let Ok(roll) = w.roll.try_borrow() else { return };
    let (Some(session), Some(shown)) = (roll.session_identity(), roll.shown_snapshot()) else {
        if w.state.bin_key.replace(None).is_some() {
            app.set_lib_count_bin(0);
        }
        return;
    };
    if shown.progress == crate::roll_model::Progress::Walking {
        return;
    }
    let key = (session, shown.included_folders.len(), w.state.changes.get());
    if w.state.bin_key.get() == Some(key) {
        return;
    }
    let (Some(scope), Some(actions)) = (roll.file_scope(), w.actions.as_ref()) else { return };
    if let Ok(rx) = actions.prepare_empty_rejected(scope) {
        w.state.bin_key.set(Some(key));
        *w.state.bin_run.borrow_mut() = Some(rx);
    }
}

/// Delete was asked (the door): its count starts.
fn delete_asked(w: &Window<'_>, ask: DeleteAsk) {
    let app = w.app;
    if !app.get_library_mounted() || app.get_opening_photo() || app.get_confirm_kind() != 0 || !idle(w) {
        return;
    }
    let Some(actions) = w.actions.as_ref() else { return };
    let selection = w.roll.try_borrow().ok().and_then(|roll| {
        // The ranks are of the snapshot the menu or the key read; a roll that published since is the engine's to refuse.
        roll.shown_snapshot().filter(|now| Arc::ptr_eq(now, &ask.shown))?;
        roll.file_selection_of(&ask.ranks)
    });
    let Some(selection) = selection else {
        refused(w, "Delete's count", SubmitError::ListChanged { selected: ask.ranks.len() });
        return;
    };
    match actions.prepare_delete(selection) {
        Ok(rx) => *w.state.stage.borrow_mut() = Stage::DeleteCounting(rx, ask.marks),
        Err(why) => refused(w, "Delete's count", why),
    }
}

/// A notice's Undo or Recover (the door), handed to the engine, which takes the act back from its own record: the
/// record names the top folder and every folder, so a press while the Library walks its folders again (the fresh walk
/// after the act itself, with nothing or only part of the roll shown) is carried out at once, never lost. A press while
/// a photo opens waits for the next tick. Nothing is silent: the working words, the photo view's busy refusal, or, when
/// the engine no longer holds the record, the Library's own notice of a take-back that brought nothing back.
fn back_asked(w: &Window<'_>, recover: bool, seq: u64) {
    let app = w.app;
    if app.get_opening_photo() {
        DOOR.with(|d| d.borrow_mut().back.push((recover, seq)));
        return;
    }
    if i64::from(app.get_toast_seq()) == seq as i64 {
        app.invoke_dismiss_toast();
    }
    let Some(actions) = w.actions.as_ref() else { return };
    let done = if recover { actions.recover_held(seq) } else { actions.undo_move_held(seq) };
    match done {
        Ok(()) => {
            if recover { (w.say)(i18n::tr("Recovering…")) } else { (w.say)(i18n::tr("Undoing move…")) }
            log_event(&format!("library files: {} of stamp {seq} queued", if recover { "Recover" } else { "Undo move" }));
        }
        Err(SubmitError::Busy) if recover => (w.say)(i18n::tr("Busy with another file operation — try again in a moment")),
        Err(SubmitError::Busy) => (w.say)(i18n::tr("Busy with another file operation — undo cancelled")),
        Err(why) => {
            log_event(&format!("library files: taking back stamp {seq} refused ({why:?})"));
            let text = if recover { words::recovered(0) } else { words::move_undone(0) };
            w.notices.borrow_mut().push(notice(text, true, false));
        }
    }
}

/// One tick: the button's count, what the door holds, the counts' answers, the open dialog's words, the engine's
/// results, what can be taken back, and any fresh walk.
pub(crate) fn step(w: &Window<'_>) {
    count_bin(w);
    let (delete, back) = DOOR.with(|d| {
        let mut d = d.borrow_mut();
        (d.delete.take(), std::mem::take(&mut d.back))
    });
    if let Some(ask) = delete {
        delete_asked(w, ask);
    }
    for (recover, seq) in back {
        back_asked(w, recover, seq);
    }
    let stage = std::mem::take(&mut *w.state.stage.borrow_mut());
    match stage {
        Stage::EmptyCounting(rx) => match rx.try_recv() {
            Ok(plan) => {
                let told = empty_words(&plan, &top_now(w).unwrap_or_default());
                if told.count == 0 {
                    drop_question(w, "Empty: the Rejected folders hold no file");
                    w.app.set_lib_count_bin(0);
                } else {
                    w.confirm.tell_library_files(told);
                    *w.state.stage.borrow_mut() = Stage::Empty(plan);
                    confirm_dialog::ask(w.app, w.confirm, ConfirmKind::EmptyRejected);
                }
            }
            Err(mpsc::TryRecvError::Empty) => *w.state.stage.borrow_mut() = Stage::EmptyCounting(rx),
            Err(mpsc::TryRecvError::Disconnected) => drop_question(w, "Empty's count ended without an answer"),
        },
        Stage::DeleteCounting(rx, marks) => match rx.try_recv() {
            Ok(plan) => {
                let told = delete_words(&plan, &top_now(w).unwrap_or_default(), &marks);
                if told.count == 0 {
                    (w.say)(i18n::tr("These photos are no longer where the Library listed them — nothing deleted"));
                    drop_question(w, "Delete: no photo of the asked ones can be deleted");
                } else {
                    w.confirm.tell_library_files(told);
                    *w.state.stage.borrow_mut() = Stage::Delete(plan, marks);
                    confirm_dialog::ask(w.app, w.confirm, ConfirmKind::Delete);
                }
            }
            Err(mpsc::TryRecvError::Empty) => *w.state.stage.borrow_mut() = Stage::DeleteCounting(rx, marks),
            Err(mpsc::TryRecvError::Disconnected) => drop_question(w, "Delete's count ended without an answer"),
        },
        other => *w.state.stage.borrow_mut() = other,
    }
    // A dialog of this file's that was closed by another hand (a folder opening, the app's own close) is given up.
    if matches!(*w.state.stage.borrow(), Stage::Copy | Stage::Move | Stage::Empty(_) | Stage::Delete(..)) && w.app.get_confirm_kind() == 0 {
        drop_question(w, "the dialog was closed");
    }
    if !retell(w) {
        drop_question(w, "nothing left to ask about");
    }
    results(w);
    offered(w);
    walk_wanted(w);
}

/// An answer to one of this file's questions (the dispatcher's number: 0 Cancel, 1 the delete's "Mark as rejected",
/// 2 the primary button).
pub(crate) fn answered(w: &Window<'_>, code: i32) {
    let app = w.app;
    let stage = std::mem::take(&mut *w.state.stage.borrow_mut());
    w.state.told.set(None);
    let close = || app.set_confirm_kind(0);
    let Some(actions) = w.actions.as_ref() else {
        close();
        return;
    };
    let started = |what: &str, said: &str| {
        close();
        app.set_sel_busy(true);
        (w.say)(said);
        log_event(&format!("library files: {what} started"));
    };
    match (code, stage) {
        (2, Stage::Copy) => {
            let Ok(roll) = w.roll.try_borrow() else { return close() };
            let Some((shown, set, _)) = copy_set(w, &roll) else { return close() };
            let place = copy_place(app, split_of(&shown, &set));
            let content = app.get_copy_content();
            let Some(selection) = roll.file_selection_of(&set).filter(|_| !set.is_empty()) else { return close() };
            drop(roll);
            match actions.copy_picks(selection, place, CopyContent::from_i32(content)) {
                Ok(()) => {
                    // The progress card's title, as the photo view's Copy picks names its set.
                    app.set_web_progress_run_title(support::out_copy_progress_title(app.get_filter_mode(), set.len()).as_str().into());
                    w.state.copy_content.set(content);
                    started("Copy", i18n::tr("Copying picks…"));
                }
                Err(why) => {
                    close();
                    refused(w, "Copy", why);
                }
            }
        }
        (2, Stage::Move) => {
            let Ok(roll) = w.roll.try_borrow() else { return close() };
            let Some((_, set)) = move_set(&roll) else { return close() };
            let Some(selection) = roll.file_selection_of(&set).filter(|_| !set.is_empty()) else { return close() };
            drop(roll);
            match actions.move_rejected(selection) {
                Ok(()) => {
                    on_its_way(w, actions, false);
                    started("Move", i18n::tr("Moving rejects…"));
                }
                Err(why) => {
                    close();
                    refused(w, "Move", why);
                }
            }
        }
        (2, Stage::Empty(plan)) => match actions.empty_rejected(plan.after_confirmation(|_, _| true)) {
            Ok(()) => started("Empty", i18n::tr("Emptying ./Rejected…")),
            Err(why) => {
                close();
                refused(w, "Empty", why);
            }
        },
        (2, Stage::Delete(plan, _)) => match actions.delete(plan.after_confirmation()) {
            Ok(()) => {
                on_its_way(w, actions, true);
                close();
                log_event("library files: Delete queued");
            }
            Err(why) => {
                close();
                refused(w, "Delete", why);
            }
        },
        (1, Stage::Delete(_, marks)) => {
            close();
            (w.reject)(&marks);
        }
        (_, Stage::EmptyCounting(rx)) => *w.state.stage.borrow_mut() = Stage::EmptyCounting(rx),
        (_, Stage::DeleteCounting(rx, marks)) => *w.state.stage.borrow_mut() = Stage::DeleteCounting(rx, marks),
        _ => close(),
    }
}

/// A notice of this file's: its severity from what did not go through.
fn notice(text: String, failed: bool, partial: bool) -> NotifEntry {
    let now = Instant::now();
    let entry = if failed { NotifEntry::error(text, now) } else if partial { NotifEntry::warn(text, now) } else { NotifEntry::success(text, now) };
    entry.in_dir(NOTICE_DIR)
}

/// The engine's results, each said as one notice; a result that changed files asks the roll to show it.
fn results(w: &Window<'_>) {
    let Some(actions) = w.actions.clone() else { return };
    // Asked before the results are taken: with the engine idle now, every act accepted so far has its result among
    // the ones taken below (`FileActions::idle`).
    let idle = actions.idle();
    while let Some(result) = actions.take_result() {
        file_result(w, &result);
    }
    while let Some(result) = actions.take_delete_result() {
        delete_result(w, &result);
    }
    while let Some(result) = actions.take_empty_rejected_result() {
        empty_result(w, &result);
    }
    // So nothing is on its way after them: an act whose result never came (its worker ended without one) must not
    // hold Ctrl+Z over the Library for the rest of the session ([`on_its_way`]).
    if idle {
        DOOR.with(|d| d.borrow_mut().flights.clear());
    }
}

/// A result changed files under `root`: the button's count is asked again, and the roll shows the truth by a fresh
/// walk (when it still shows that top folder). The closed Folders panel's kept names go too
/// (`folders_panel::forget_kept`).
fn changed(w: &Window<'_>, root: &Path) {
    crate::folders_panel::forget_kept();
    w.state.changes.set(w.state.changes.get() + 1);
    *w.state.walk.borrow_mut() = Some(root.to_path_buf());
}

fn file_result(w: &Window<'_>, result: &FileResult) {
    if matches!(result.kind, ResultKind::Move) {
        landed(false);
    }
    let sum = |f: fn(&library_files::FolderResult) -> usize| result.folders.values().map(f).sum::<usize>();
    let (done, there, refused_n, cloud, cancelled, skipped) =
        (sum(|r| r.completed), sum(|r| r.already_there), sum(|r| r.refused), sum(|r| r.cloud), sum(|r| r.cancelled), sum(|r| r.skipped));
    let (side_refused, side_cloud) = (sum(|r| r.side_refused + r.side_cancelled), sum(|r| r.side_cloud));
    let received: Vec<&PathBuf> = result.folders.iter().filter(|(_, r)| r.completed > 0).map(|(dir, _)| dir).collect();
    let root = result.root().to_path_buf();
    for (dir, r) in &result.folders {
        if r.refused + r.side_refused > 0 || r.manifest_failed {
            log_event(&format!("library files: {} — {} refused, {} sidecar(s) refused, record not saved: {}", dir.display(), r.refused, r.side_refused, r.manifest_failed));
        }
    }
    let failed = refused_n > 0 || result.barrier_refused;
    let partial = cancelled + side_refused + result.missing_keys > 0 || result.interrupted;
    let tail = |verb: support::SideVerb| {
        format!(
            "{}{}{}{}{}{}",
            support::clause_already_there(there),
            support::clause_skipped(skipped + result.missing_keys),
            words::clause_cloud(cloud + side_cloud),
            support::clause_failed(refused_n),
            words::clause_not_reached(cancelled),
            support::clause_side_files(side_refused, verb),
        )
    };
    let mut entry = match result.kind {
        _ if result.barrier_refused => notice(words::not_started(), true, false),
        ResultKind::Copy(place) => {
            let content = CopyContent::from_i32(w.state.copy_content.get());
            let head = match place {
                PicksDestination::Root => words::copied_one(done, &folder_name(&root), content),
                PicksDestination::EachFolder if received.len() >= 2 => words::copied_each(done, received.len(), content),
                PicksDestination::EachFolder => words::copied_folder(done, content),
            };
            let picks = |dir: &Path| dir.join(support::PICKS_SUBFOLDER);
            let made: Vec<PathBuf> = match place {
                PicksDestination::Root if done > 0 => vec![picks(&root)],
                PicksDestination::Root => Vec::new(),
                PicksDestination::EachFolder => received.iter().map(|dir| picks(dir)).collect(),
            };
            let mut entry = notice(format!("{head}{}", tail(support::SideVerb::Copied)), failed, partial);
            if let Some(first) = made.first() {
                entry.reveal_path = first.display().to_string();
            }
            take_in(w, &root, made);
            entry
        }
        ResultKind::Move => {
            let head = if received.len() >= 2 { words::moved_each(done) } else { support::moved_to_rejected_text(done) };
            notice(format!("{head}{}", tail(support::SideVerb::Moved)), failed, partial)
        }
        ResultKind::Undo => notice(format!("{}{}", words::move_undone(done), tail(support::SideVerb::Restored)), failed, partial),
    };
    // A move, and an undo that left files in Rejected, can be taken back: the engine kept its record under this stamp.
    if let Some(seq) = result.stamp {
        entry.undoable = true;
        entry.seq = Some(seq);
    }
    log_event(&format!("library files: {} — {done} done, {there} already there, {refused_n} refused, {cloud} cloud-only, {cancelled} cancelled", entry.text));
    w.notices.borrow_mut().push(entry);
    if done > 0 && !matches!(result.kind, ResultKind::Copy(_)) {
        changed(w, &root);
    } else if done > 0 {
        w.state.changes.set(w.state.changes.get() + 1);
    }
    if w.state.walk.borrow().as_deref() == Some(&root) {
        w.state.walk_outputs.borrow_mut().extend(result.outputs.clone());
    }
}

/// New Picks folders go to the walk that runs; a Picks folder the roll already shows, or a walk that cannot take them,
/// asks a fresh walk.
fn take_in(w: &Window<'_>, root: &Path, made: Vec<PathBuf>) {
    if made.is_empty() {
        return;
    }
    let Ok(mut roll) = w.roll.try_borrow_mut() else { return };
    if roll.folder().as_deref() != Some(root) {
        return;
    }
    if !roll.take_in(&made) {
        *w.state.walk.borrow_mut() = Some(root.to_path_buf());
    }
}

fn delete_result(w: &Window<'_>, result: &DeleteResult) {
    if !result.recovering {
        landed(true);
    }
    w.roll.borrow().forget_selected(result.departed_names());
    let sum = |f: fn(&library_files::delete::DeleteFolderResult) -> usize| result.folders.values().map(f).sum::<usize>();
    let (bin, for_good, by_hand) = (sum(|r| r.bin.files), sum(|r| r.for_good.files), sum(|r| r.bin_without_receipt));
    let (refused_n, missing, cancelled) = (sum(|r| r.refused), sum(|r| r.missing), sum(|r| r.cancelled));
    let (returned, not_back) = (sum(|r| r.returned), sum(|r| r.occupied + r.not_in_bin));
    for (dir, r) in &result.folders {
        if r.refused + r.missing + r.occupied + r.not_in_bin > 0 || r.route_changed {
            log_event(&format!(
                "library files: {} — {} refused, {} missing, {} place taken, {} not in the bin, route changed: {}",
                dir.display(), r.refused, r.missing, r.occupied, r.not_in_bin, r.route_changed
            ));
        }
    }
    let mut entry = if result.writer_unconfirmed {
        notice(words::not_started(), true, false)
    } else if result.recovering {
        let text = format!("{}{}{}", words::recovered(returned), words::clause_not_back(not_back + refused_n + missing), words::clause_not_reached(cancelled));
        notice(text, false, not_back + refused_n + missing + cancelled > 0 || result.interrupted)
    } else {
        let left = refused_n + missing + result.excluded.len();
        let head = match (bin, for_good) {
            (_, 0) => words::sent_to_bin(bin),
            (0, _) => words::deleted_for_good(for_good),
            _ => format!("{} · {}", words::sent_to_bin(bin), words::deleted_for_good(for_good)),
        };
        let text = format!("{head}{}{}{}", words::clause_left(left), words::clause_not_reached(cancelled), words::clause_by_hand(by_hand));
        notice(text, refused_n > 0, left + cancelled + by_hand > 0 || result.interrupted)
    };
    // Files in the bin with a receipt can come back: the engine kept its record under this stamp.
    if let Some(seq) = result.stamp {
        entry.recover = true;
        entry.seq = Some(seq);
    }
    log_event(&format!("library files: {}", entry.text));
    w.notices.borrow_mut().push(entry);
    if bin + for_good + returned > 0 {
        changed(w, result.root());
    }
}

fn empty_result(w: &Window<'_>, result: &EmptyRejectedResult) {
    let sum = |f: fn(&library_files::empty::EmptyFolderResult) -> usize| result.folders.values().map(f).sum::<usize>();
    let (bin, for_good, by_hand) = (sum(|r| r.bin), sum(|r| r.for_good), sum(|r| r.bin_without_receipt));
    let (left, cancelled) = (sum(|r| r.refused + r.changed), sum(|r| r.cancelled));
    let entry = if result.writer_unconfirmed {
        notice(words::not_started(), true, false)
    } else {
        let head = match (bin, for_good) {
            (_, 0) => crate::platform::empty_rejected_toast_text(bin),
            (0, _) => crate::platform::empty_for_good_toast_text(for_good),
            _ => format!("{} {}", crate::platform::empty_rejected_toast_text(bin), crate::platform::empty_for_good_toast_text(for_good)),
        };
        let _ = by_hand; // an emptied file is never offered back: nothing to say of its receipt
        notice(format!("{head}{}{}", words::clause_left(left), words::clause_not_reached(cancelled)), sum(|r| r.refused) > 0, left + cancelled > 0 || result.interrupted)
    };
    log_event(&format!("library files: {}", entry.text));
    w.notices.borrow_mut().push(entry);
    if bin + for_good > 0 {
        changed(w, result.root());
    }
}

/// What the Library offers to take back now, and which notices are retired.
///
/// - **Offered**: the engine's records the shown roll covers (`FileActions::move_stamps`, `recover_stamps`), as the
///   photo view offers an act while the person is on its folder. While the roll walks (or has nothing shown yet), a
///   record its partial roll already covers is offered, and what was offered stays when its top folder is the one
///   walked (the fresh walk after the act itself lists the act's folders again); another top folder's goes at once.
///   Nothing while the Library is not shown. An act the roll does not cover (another top folder; the Timeline without
///   a Picks folder the act touched) is only hidden: its button comes back when the Library covers it again.
/// - **Retired** (its notice stops offering the button for good): ONLY an act whose record the engine no longer holds
///   (`FileActions::held`: taken back, or its files emptied from the Rejected folder), wherever the person is.
/// - **On its way** ([`on_its_way`]): an act counts for Ctrl+Z while the Library is shown on the act's top folder, as
///   an offered one does. A top folder not known, at the press or now, counts as the act's: for that moment the key
///   takes nothing older back.
fn offered(w: &Window<'_>) {
    let Some(actions) = w.actions.as_ref() else { return };
    let held = actions.held();
    let mounted = w.app.get_library_mounted();
    if let Ok(roll) = w.roll.try_borrow() {
        let top = roll.folder();
        DOOR.with(|d| {
            for flight in &mut d.borrow_mut().flights {
                flight.here = mounted && top.as_deref().zip(flight.root.as_deref()).is_none_or(|(now, then)| now == then);
            }
        });
    }
    let (moves, deletes) = DOOR.with(|d| {
        let d = d.borrow();
        if !mounted {
            return (Vec::new(), Vec::new());
        }
        let Ok(roll) = w.roll.try_borrow() else { return (d.moves.clone(), d.deletes.clone()) };
        let shown = roll.shown_snapshot();
        let covered = shown.as_ref().map(|s| (actions.move_stamps(s), actions.recover_stamps(s)));
        if shown.as_ref().is_some_and(|s| s.progress != crate::roll_model::Progress::Walking) {
            return covered.unwrap_or_default();
        }
        // The walk runs: what it covers so far, and what was offered under the walked top folder.
        let top = roll.folder();
        let stays = |seq: &u64| held.iter().any(|h| h.stamp == *seq && h.ready && top.as_deref().is_none_or(|t| h.root.as_path() == t));
        let (mut moves, mut deletes) = covered.unwrap_or_default();
        moves.extend(d.moves.iter().copied().filter(stays));
        deletes.extend(d.deletes.iter().copied().filter(stays));
        for list in [&mut moves, &mut deletes] {
            list.sort_unstable();
            list.dedup();
        }
        (moves, deletes)
    });
    let held: Vec<u64> = held.iter().map(|h| h.stamp).collect();
    let gone: Option<Vec<u64>> = DOOR.with(|d| {
        let mut d = d.borrow_mut();
        let gone: Vec<u64> = d.held.iter().copied().filter(|seq| !held.contains(seq)).collect();
        let changed = !gone.is_empty() || d.moves != moves || d.deletes != deletes;
        (d.moves, d.deletes, d.held) = (moves, deletes, held);
        changed.then_some(gone)
    });
    if let Some(gone) = gone {
        (w.retire)(&gone);
    }
}

/// One fresh walk of the top folder a result changed, when the Library is shown on it and no file operation still
/// runs (a walk during a run could list a folder half moved).
fn walk_wanted(w: &Window<'_>) {
    // A take-in the walk refused is the export's to hear (`library_export::take_in_wanted`, the step before this one):
    // it asks the fresh walk then.
    let Ok(mut roll) = w.roll.try_borrow_mut() else { return };
    if !w.app.get_library_mounted() || w.app.get_sel_busy() {
        return;
    }
    let mut walk = w.state.walk.borrow_mut();
    let Some(root) = walk.as_deref() else { return };
    // No roll yet (the moment between a walk's end and the next one's start), or a walk with nothing shown yet, cannot
    // be walked again (`RollView::walk_again`): the wish waits (a take-back pressed in the first moments of the fresh
    // walk after the act can end before that walk shows anything).
    let Some(top) = roll.folder() else { return };
    if *top == *root && roll.shown_snapshot().is_none() {
        return;
    }
    if *top != *root {
        log_event(&format!("library files: the wanted fresh walk of {} dropped — the Library shows another folder", root.display()));
        walk.take();
        w.state.walk_outputs.borrow_mut().clear();
        return;
    }
    log_event(&format!("library files: a fresh walk of {} asked", root.display()));
    walk.take();
    drop(walk);
    roll.walk_again(w.app);
    w.state.walk_outputs.borrow_mut().clear();
}

#[cfg(test)]
impl State {
    /// Where a question stands, for the rows: its name.
    pub(crate) fn stage_name(&self) -> &'static str {
        match &*self.stage.borrow() {
            Stage::Idle => "idle",
            Stage::Copy => "copy",
            Stage::Move => "move",
            Stage::EmptyCounting(_) => "empty-counting",
            Stage::Empty(_) => "empty",
            Stage::DeleteCounting(..) => "delete-counting",
            Stage::Delete(..) => "delete",
        }
    }
    /// The top folder of a wanted fresh walk, for the rows.
    pub(crate) fn walk_wanted(&self) -> Option<PathBuf> {
        self.walk.borrow().clone()
    }
}

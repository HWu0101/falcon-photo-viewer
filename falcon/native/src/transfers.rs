//! Photo-view copy, move and web export, and the shared edit/file undo controls.
//!
//! `wire` registers the window callbacks; `frame` runs each step at its original
//! place in the timer. The file queue still executes undo-move jobs and the
//! notification drain receives the act stamp through `claim_move`.
//!
//! Readable by others: `Step` selects each timer call. `claim_move` supplies the move's
//! act stamp to notifications, `menu_undo_kind` supplies the Mac menu's Undo label, and
//! `try_start` gates file actions still wired in the window. `hold_position` raises the flag a
//! landing that arrives on its own waits for (Empty ./Rejected in `delete_recover` calls it too), and
//! `holding_position` answers folder opening's holds. The older Library tests call
//! `library_undo_shown` through a test shim. Window setup supplies the borrowed `State` fields.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use slint::{ComponentHandle, Weak};

use crate::support::{
    self, CopyContent, ExportProgress, MARK_REJECT, OUT_QUALITY_TIERS, OpGuard, OpSeverity,
    PICKS_SUBFOLDER, RawExportPolicy, RunGuard, UndoEntry, UndoRedo, WM_OPACITY_TIERS,
    WM_SIZE_TIERS, divergence_clauses, eff_pct, export_marked, sync_cull_ui, unopenable_clause,
};
use crate::export_editor::load_wm_logo;
use crate::library_file_ops::FileAct;
use crate::operation_notices::rebuild_notif_model;
use crate::tick::{self, NotifEntry};
use crate::window_state::{Frame, Shared};
use crate::{
    MainWindow, file_queue, i18n, identity, library_marks, library_open, log_event,
    next_act_seq, platform, review_store, roll_view, say_edit_result, show_transient_toast,
};

pub(crate) struct State {
    // borrowed from files until it moves
    pub(crate) result: Arc<Mutex<Option<support::OpResult>>>,
    // borrowed from files until it moves
    pub(crate) busy: Arc<AtomicBool>,
    // borrowed from files until it moves
    pub(crate) cancel: Arc<AtomicBool>,
    // borrowed from files until it moves
    pub(crate) progress: Arc<ExportProgress>,
    // borrowed from files until it moves
    pub(crate) queue: file_queue::FileQueue,
    // borrowed from files until it moves
    pub(crate) file_history: Rc<RefCell<support::FileHistory>>,
    // borrowed from files until it moves
    pub(crate) undo_stack: Rc<RefCell<UndoRedo>>,
    // borrowed from files until it moves
    pub(crate) rim_targets: Rc<Cell<(Option<u64>, Option<u64>)>>,
    // borrowed from files until it moves
    pub(crate) reload_req: Arc<Mutex<Option<PathBuf>>>,
    // Export from the Library (`library_export.rs`): its run between the press and its result, on this file's result
    // channel and busy flag.
    pub(crate) library_export: crate::library_export::State,
    // The Library's file actions (`library_file_ops.rs`): the question that stands, the count for its Empty button and
    // a wanted fresh walk.
    pub(crate) library_files: crate::library_file_ops::State,
    // transfers' own
    pub(crate) local: Local,
}

/// The worker records the subject, file identities and sidecar owners before letting
/// the snapshot go, even when the window has already left the folder.
struct MovedFiles {
    folder: String,
    pairs: Vec<(PathBuf, PathBuf)>,
    subject: String,
    tracking: support::MoveTracking,
}

impl MovedFiles {
    fn new(folder: String, shots: &[crate::Shot], pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        let subject = support::moved_subject(shots, &pairs);
        let tracking = support::MoveTracking::capture(shots, &pairs);
        Self { folder, pairs, subject, tracking }
    }

    /// File history lasts for the session. Only the edit stack and reread belong to the live list.
    fn record(
        self, scanned_dir: &str, seq: u64,
        park: impl FnOnce(&str, &[(PathBuf, PathBuf)]) -> Vec<support::ParkedStep>,
    ) -> support::MoveRecord {
        let Self { folder, pairs, subject, tracking } = self;
        let steps = if folder == scanned_dir { park(&folder, &pairs) } else { Vec::new() };
        support::MoveRecord { folder, pairs, seq, steps, subject, tracking }
    }
}
type HistoryText = (Option<u64>, i32, String, String);

/// The values only transfer and history wiring read or write.
pub(crate) struct Local {
    move_slot: Arc<Mutex<Option<MovedFiles>>>,
    move_claim: Cell<Option<u64>>,
    undo_waiting: Cell<u32>,
    // Copy and Move share the one-time warning about unapplied rotations.
    rot_move_notice: Cell<bool>,
    // The last-action sentence takes a shots lock and recomposes text, and publishing
    // a string marks the panel layout dirty. Recompute only when its act stamp or
    // matching notification row changes.
    history_text: RefCell<HistoryText>,
    pending_web: RefCell<Option<PendingWeb>>,        // waiting for the collision answer
    pending_cloud: RefCell<Option<ParkedCloudRun>>, // waiting for download consent
    // A file operation that ends in a reread is running (the Move; Empty ./Rejected): a landing that arrives on its
    // own waits for it (`support::LandingHolds`, and the reread's `due`). Raised by `State::hold_position`, lowered
    // by the guard it hands back; read by `State::holding_position`.
    position_op: Arc<AtomicBool>,
}

impl Default for Local {
    fn default() -> Self {
        Self {
            move_slot: Arc::default(),
            move_claim: Cell::new(None),
            undo_waiting: Cell::new(0),
            rot_move_notice: Cell::new(false),
            history_text: RefCell::new((None, i32::MIN, String::new(), String::new())),
            pending_web: RefCell::new(None),
            pending_cloud: RefCell::new(None),
            position_op: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl State {
    /// A file operation that ends in a reread starts: the flag goes up now, and comes down when the returned guard
    /// drops, however the worker that holds it ends. Both callers (the Move here, Empty ./Rejected in
    /// `delete_recover`) take the guard on the interface thread and move it into their worker.
    pub(crate) fn hold_position(&self) -> support::FlagGuard {
        self.local.position_op.store(true, Ordering::SeqCst);
        support::FlagGuard(self.local.position_op.clone())
    }

    /// Is such an operation running? Folder opening's landing holds and the reread's `due` ask.
    pub(crate) fn holding_position(&self) -> bool {
        self.local.position_op.load(Ordering::SeqCst)
    }
}

/// These steps stay interleaved with the reread, display and notification work.
pub(crate) enum Step {
    FoldMove,
    ResumeUndo,
    ExportProgress,
    MoveAvailable,
    HistorySurfaces,
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step) {
    let state = &frame.shared.transfers;
    match step {
        Step::FoldMove => fold_move(frame),
        Step::ResumeUndo => {
            // A Ctrl+Z pressed during a landing takes its turn here. If the
            // photo is still on its way back, the handler parks it again.
            for _ in 0..state.local.undo_waiting.take() {
                frame.app.invoke_undo();
            }
        }
        Step::ExportProgress => publish_export_progress(frame),
        Step::MoveAvailable => {
            fold_move(frame);
            // The toast, the chord and the handler all check the current folder; a move of the Library's is offered by
            // the Library's own records (`library_file_ops::any_move`).
            frame.app.set_can_undo_move(
                state.file_history.borrow().move_arm(&frame.shared.folder_opening.memory.scanned_dir.borrow()).is_some()
                    || crate::library_file_ops::any_move()
            );
        }
        Step::HistorySurfaces => publish_history(frame),
    }
}

/// Take the stamp just before the notification drain publishes the move's result.
pub(crate) fn claim_move(frame: &Frame<'_>) -> Option<u64> {
    fold_move(frame);
    let state = &frame.shared.transfers;
    state.local.move_claim.take().filter(|s| state.file_history.borrow().move_by_seq(*s).is_some())
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let awz = app.as_weak();
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_undo(move || undo(&awz, &shared));
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_redo(move || redo(&awz, &shared));
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_copy_picks(move |content| copy_picks(&awz, &shared, content));
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_move_rejects(move || move_rejects(&awz, &shared));
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_undo_move(move |seq| undo_move(&awz, &shared, seq));
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_export_cloud_go(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if let Some((p, collide, agreed)) = shared.transfers.local.pending_cloud.borrow_mut().take() {
                log_event("web-export: cloud question — user chose DOWNLOAD AND EXPORT");
                launch_web(&awz, &shared, p, collide, agreed);
            }
        });
    }
    {
        let shared = shared.clone();
        app.on_export_cloud_cancel(move || {
            if shared.transfers.local.pending_cloud.borrow_mut().take().is_some() {
                log_event("web-export: cloud question — cancelled, nothing exported or downloaded");
            }
        });
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_export_collide_skip(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if let Some(p) = shared.transfers.local.pending_web.borrow_mut().take() {
                log_event("web-export: collision modal — user chose SKIP EXISTING");
                ask_cloud(&awz, &shared, p, support::WebCollide::Skip);
            }
        });
    }
    {
        let (awz, shared) = (awz.clone(), shared.clone());
        app.on_export_collide_overwrite(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if let Some(p) = shared.transfers.local.pending_web.borrow_mut().take() {
                log_event("web-export: collision modal — user chose OVERWRITE");
                ask_cloud(&awz, &shared, p, support::WebCollide::Overwrite);
            }
        });
    }
    {
        let shared = shared.clone();
        app.on_export_collide_cancel(move || {
            if shared.transfers.local.pending_web.borrow_mut().take().is_some() {
                log_event("web-export: collision modal — cancelled, nothing exported");
            }
        });
    }
    {
        let shared = shared.clone();
        app.on_export_web(move || export_web(&awz, &shared));
    }
    let shared = shared.clone();
    app.on_cancel_export(move || shared.transfers.progress.cancel.store(true, Ordering::Relaxed));
}

pub(crate) fn try_start(awz: &Weak<MainWindow>, shared: &Shared, msg: &str) -> bool {
    if !library_open::permit(library_open::WriteAction::Files) { return false; }
    begin(awz, shared, Some(msg))
}

/// The start of a file operation once its own write gate allowed it ([`try_start`]'s, or the Library's Apply and
/// Discard, whose list of several folders is theirs to write: `library_rotations.rs`): it waits for the file queue,
/// takes the ONE busy flag (false: another operation runs; the close, the quit and the save sequence wait on this
/// flag), lowers the quit latch, closes the dialog that asked, greys the buttons and, with `msg`, says it has started.
pub(crate) fn begin(awz: &Weak<MainWindow>, shared: &Shared, msg: Option<&str>) -> bool {
    let state = &shared.transfers;
    let busy = &state.busy;
    let toast_left = &shared.notices.toast_left;
    let tcu = &shared.notices.toast_counts_unread;
    let op_cancel_so = &state.cancel;
    let queue_so = &state.queue;
    // Delete round, Stage B: these operations can touch the files a queued delete, Recover or
    // Undo move is about to, so they wait for the queue. Their callers return silently, so this
    // says so. The toast paints under a confirm scrim, so a dialog that asked for this closes.
    if !queue_so.quiet() {
        log_event("file op: the file queue is running — refused");
        if let Some(a) = awz.upgrade() {
            a.set_confirm_kind(0);
            show_transient_toast(&a, tcu, toast_left, i18n::tr("Busy with another file operation — try again in a moment"), 10_000);
        }
        return false;
    }
    if busy.swap(true, Ordering::SeqCst) {
        return false; // another op already running
    }
    // v0.8.128 (A1.3): reset the quit-cancel beside the export sheet's own `progress.cancel`
    // reset (launch_web). A latch left raised by a previous run would cancel the next
    // batch before its first file — the shape the export flag already guards against.
    op_cancel_so.store(false, Ordering::Relaxed);
    if let Some(a) = awz.upgrade() {
        a.set_confirm_kind(0);
        a.set_sel_busy(true);
        // "…in progress" feedback = a TRANSIENT toast only (NOT a logged event) — so it can't
        // leave a permanent ghost row and can't double-count the unread badge. The worker's
        // RESULT (via sel_status_slot) is the one real logged event, replacing this toast.
        // v0.8.120 (Y43): …and dismissing it no longer DIS-counts the badge either.
        if let Some(msg) = msg {
            show_transient_toast(&a, tcu, toast_left, msg, 10_000); // ~10 s; the result normally replaces it well before this
        }
    }
    true
}

/// THE STEP Ctrl+Z TAKES BEFORE ITS ARMS ([`undo_step`]): one decision for the key (`undo`) and for the macOS menu
/// bar's Undo row while the Library is shown (`menu_undo_kind`, `menubar_model::library_undo_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UndoStep {
    /// A delete pressed since the last tick has no record until the tick's drain: the press waits for it, then is taken
    /// again.
    Waits,
    /// The Library's newest marking or turning action is the newest of the one line of history: it is taken back.
    Library,
    /// In the Library: its own newest delete (`recover`) or move is the newest of the one line, and its notice offers it
    /// back: the key presses that notice's Recover or Undo for the act of stamp `seq` (`library_file_ops::take_back`).
    LibraryFiles { recover: bool, seq: u64 },
    /// In the Library: its own newest delete or move is the newest of the one line and is still on its way (pressed,
    /// its result not said yet). Nothing can take it back yet: the press does nothing, and takes nothing older back.
    LibraryFilesOnTheirWay,
    /// On a list of several folders the newest act is of a held kind: the held notice, nothing else.
    HeldSeveral,
    /// In the Library: the photo view's own star, mark or turn is taken back there.
    PhotoInLibrary,
    /// In the Library: the photo view's newest act is a delete or a move, held: the held notice, nothing else.
    HeldInLibrary,
    /// In the Library: nothing to take back; the press does nothing.
    NothingInLibrary,
    /// The photo view: its own arms decide, as below in `undo`.
    PhotoView,
}

/// THE LIBRARY'S NEWEST ACT IN THE ONE LINE OF HISTORY ([`library_top`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryTop {
    /// Its newest marking or turning action, by its stamp (`library_marks::undo_top`).
    Marks(u64),
    /// Its newest delete or move (`library_file_ops::undo_top`).
    Files(FileAct),
}

impl LibraryTop {
    /// The act's stamp, off the app's one act clock.
    pub(crate) fn seq(self) -> u64 {
        match self {
            LibraryTop::Marks(seq) => seq,
            LibraryTop::Files(act) => act.seq,
        }
    }

    /// Whether the Undo control is lit for this act, as `support::undo_control_enabled` answers for the photo view's
    /// arms: lit when a press can do its work. A marking action always can. A delete or a move of the Library's can
    /// once its notice offers it back and while no other file operation holds the busy flag: the engine refuses both
    /// take-backs then (`recover_held`, `undo_move_held`), and only then (a running file queue is no refusal).
    pub(crate) fn control_enabled(self, op_busy: bool) -> bool {
        match self {
            LibraryTop::Marks(_) => true,
            LibraryTop::Files(act) => act.offered && !op_busy,
        }
    }

    /// The Undo control's label for this act (`support::undo_pill_label`'s two strings): "Undo move" for a move of the
    /// Library's, as for the photo view's; "Undo" for a delete and for a marking action.
    pub(crate) fn pill_label(self) -> &'static str {
        support::undo_pill_label(match self {
            LibraryTop::Files(FileAct { recover: false, seq, .. }) => Some(support::UndoArm::Move(seq)),
            _ => None,
        })
    }
}

/// The newer of the Library's two newest acts, by their stamps (one clock, so never equal): its newest marking or
/// turning action (`marks`, `library_marks::undo_top`) and its newest delete or move (`files`,
/// `library_file_ops::undo_top`). A delete or a move counts only while the Library is shown (`mounted`): on a list of
/// several folders in the photo view only the marks are the Library's. The one answer for Ctrl+Z ([`undo_step`]), for
/// the Undo control (`publish_history`) and for the Mac's Undo row (`menu_undo_kind`).
pub(crate) fn library_top(marks: Option<u64>, files: Option<FileAct>, mounted: bool) -> Option<LibraryTop> {
    match (marks, files.filter(|_| mounted)) {
        (Some(mark), Some(act)) if mark > act.seq => Some(LibraryTop::Marks(mark)),
        (_, Some(act)) => Some(LibraryTop::Files(act)),
        (mark, None) => mark.map(LibraryTop::Marks),
    }
}

/// What Ctrl+Z does first, from the facts `undo` reads: a delete still on its way (`stash`), the Library's newest act
/// (`library_top`, [`library_top`]), the photo view's live arm (`support::live_undo_arm`), a photo still on its way back
/// (`returning`), a list of several folders (`several`), the photo view's newest entry (`top`), and whether the Library
/// is shown (`mounted`).
pub(crate) fn undo_step(stash: bool, library_top: Option<LibraryTop>, arm: Option<support::UndoArm>, returning: Option<u64>,
    several: bool, top: Option<&UndoEntry>, mounted: bool) -> UndoStep {
    if stash {
        return UndoStep::Waits;
    }
    // STAGE 5 (`library_marks.rs`; the owner's P5, 22 November 2026): ONE LINE OF HISTORY IN TIME ORDER. An act of the
    // Library's takes back first when its stamp is newer than the photo view's arm and than a photo still on its way
    // back: a marking or turning action made from the Library (the roll, or the photo view on a list of several
    // folders), or a delete or a move made over the Library (the interaction audit's F17.3, 27 December 2026: before it
    // the key took back an older star in the delete's place, or nothing).
    if let Some(newest) = library_top.filter(|l| arm.is_none_or(|a| l.seq() > a.seq()) && returning.is_none_or(|r| l.seq() > r)) {
        return match newest {
            LibraryTop::Marks(_) => UndoStep::Library,
            LibraryTop::Files(FileAct { recover, seq, offered: true }) => UndoStep::LibraryFiles { recover, seq },
            LibraryTop::Files(_) => UndoStep::LibraryFilesOnTheirWay,
        };
    }
    // R57 R9: on a list of several folders an ordinary star or mark entry still steps, each photo in its own folder
    // through the Library's manager; a held kind (a delete or a move, or an ordinary turn made before the list landed)
    // says the held notice.
    let several_mark = several && matches!(arm, Some(support::UndoArm::Stack(_)))
        && matches!(top, Some(UndoEntry::Cull { .. } | UndoEntry::Bulk { .. }));
    if several && !several_mark {
        return UndoStep::HeldSeveral;
    }
    // In the Library the photo view's own star, mark or turn is taken back as there (P4); its delete or move is held.
    if mounted {
        return if matches!(arm, Some(support::UndoArm::Stack(_))) && top.is_some_and(steps_from_the_library) {
            UndoStep::PhotoInLibrary
        } else if arm.is_some() {
            UndoStep::HeldInLibrary
        } else {
            UndoStep::NothingInLibrary
        };
    }
    UndoStep::PhotoView
}

fn undo(awz_u: &Weak<MainWindow>, shared: &Shared) {
    let state = &shared.transfers;
    let undo_u = &state.undo_stack;
    let history_u = &state.file_history;
    let waiting_u = &state.local.undo_waiting;
    let take_out_u = &shared.delete_recover.take_out_stash;
    let sd_u = &shared.folder_opening.memory.scanned_dir;
    let tcu_u = &shared.notices.toast_counts_unread;
    let tleft_u = &shared.notices.toast_left;
    // Stage 5: a list of several folders no longer holds every Undo; its marks are the Library's (below).
    let several = library_open::marks_through_library();
    // Delete round, Stage B: a delete pressed since the last tick is the newest thing done, and it
    // has no record until the tick's drain, so this press waits for it, then takes it back
    // (`UndoStep::Waits`, as the Mac's Undo row reads it).
    if take_out_u.borrow().is_some() {
        waiting_u.set(waiting_u.get() + 1);
        return;
    }
    // ── v0.8.186 (U1): WHICH HISTORY DOES Ctrl+Z REACH? ─────────────────────────────────────
    //
    // Three kinds. v0.8.37 (FIX A2) ordered the cull stack against the delete record by a PROXY
    // — "an EMPTY stack + a live delete record means the delete is the latest reversible
    // action" — which was sound for those two while the delete's own rescan emptied the stack
    // (it no longer does: keeping prepared work, 2 November). It cannot order the delete
    // record against the MOVE record, and this round puts moves on Ctrl+Z (the owner's design:
    // one button, one chord, a label that follows the context). Delete-then-move and
    // move-then-delete are both reachable, both leave the stack empty, and both leave BOTH
    // records live in the same folder — the proxy answers "the delete" to both, so after
    // delete → Move rejected → Ctrl+Z it would have pulled files back out of the Recycle Bin
    // while the move the photographer had just made stayed done.
    //
    // So the arm is chosen by ACT STAMP: newest wins, folder gates applied first, through the
    // same `support::live_undo_arm` the tick publishes the pill's enablement and label from.
    // A2's rule is now implemented exactly rather than approximated — an edit made after a
    // delete still pops first, because it is genuinely newer.
    let (arm, returning) = {
        let st = undo_u.borrow();
        let hist = history_u.borrow();
        let arm = support::live_undo_arm(
            st.top_seq(),
            hist.delete_arm(&sd_u.borrow()),
            &sd_u.borrow(), // R2: the folder on screen gates both records
            hist.move_arm(&sd_u.borrow()),
        );
        (arm, hist.newest_returning())
    };
    // The Library's own act is taken back first when it is the newest of the one line of history: a marking action by
    // the Library's history (its Undo shows as the reference's does, `library_undo_shown`), a delete or a move made
    // over the Library by its notice's own Recover or Undo. Otherwise, on a list of several folders, and in the Library
    // for a delete or a move of the PHOTO VIEW's, the newest act is of a held kind: the key says the held notice and
    // does NOTHING ELSE (it never skips over it to an older mark). The one decision, which the Mac's Undo row reads
    // too: [`undo_step`].
    let mounted = awz_u.upgrade().is_some_and(|a| a.get_library_mounted());
    let library = library_top(library_marks::undo_top(), crate::library_file_ops::undo_top(), mounted);
    let step = undo_step(false, library, arm, returning, several, undo_u.borrow().undo.last().map(|act| &act.entry), mounted);
    match step {
        UndoStep::Waits => {
            waiting_u.set(waiting_u.get() + 1);
            return;
        }
        UndoStep::Library => {
            if let Some(a) = awz_u.upgrade() {
                library_history(&a, shared, true);
            }
            return;
        }
        // The key presses the notice's own button, through the door that button comes through
        // (`library_file_ops::take_back`), so the button's safeguards are the key's: presses before the tick are one
        // take-back, from the engine's own record; a busy engine's refusal is said; a record the engine no longer
        // holds is said as a failure. No redo entry, as for the photo view's delete and move below.
        UndoStep::LibraryFiles { recover, seq } => {
            crate::library_file_ops::take_back(recover, seq);
            return;
        }
        // Nothing can take the act back until its result is said, and the key never skips over it to an older act.
        UndoStep::LibraryFilesOnTheirWay => return,
        UndoStep::HeldSeveral => {
            library_open::permit(library_open::WriteAction::History); // the held notice, once
            return;
        }
        UndoStep::HeldInLibrary => {
            if let Some(a) = awz_u.upgrade() { library_marks::say_held(&a, tcu_u, tleft_u); }
            return;
        }
        UndoStep::NothingInLibrary => return,
        // The roll's outline goes to the photo in the Library (P4, `step_history`).
        UndoStep::PhotoInLibrary | UndoStep::PhotoView => {}
    }
    // R57 R9: on a list of several folders an ordinary star or mark entry steps, each photo in its own folder through
    // the Library's manager (`step_marks_through`, below).
    let several_mark = several && matches!(arm, Some(support::UndoArm::Stack(_)))
        && matches!(undo_u.borrow().undo.last().map(|act| &act.entry), Some(UndoEntry::Cull { .. } | UndoEntry::Bulk { .. }));
    // Queue entry 6: while a folder is still loading, Ctrl+Z takes back a star, a flag, a reject
    // or a turn (the stack), as those work then. Taking back a delete or a move is a file action,
    // and it waits for the whole folder, as Del and Move rejected do. Asked here, before either
    // handler (which refuse too) and before the nudge below spends its one answer.
    if !matches!(arm, Some(support::UndoArm::Stack(_))) && awz_u.upgrade().is_some_and(|a| a.get_opening_photo()) {
        return;
    }
    if support::undo_waits_for_landing(arm, returning) {
        waiting_u.set(waiting_u.get() + 1);
        return;
    }
    match arm {
        // THE MOVE ARM invokes the handler that already owns this reversal rather than
        // repeating its body (L26): `on_undo_move` re-checks the folder, consumes the record,
        // drives the worker + rescan and raises its own result. NO REDO ENTRY, deliberately,
        // and the asymmetry is the delete precedent's: re-moving a photographer's files from a
        // keystroke is destructive automation, so Ctrl+Y will not re-move them.
        Some(support::UndoArm::Move(s)) => {
            if let Some(a) = awz_u.upgrade() {
                a.invoke_undo_move(s as i32);
            }
            return;
        }
        // THE DELETE ARM, unchanged in every respect but its ordering: `on_recover_delete`
        // owns the dir gate, the restore, the landing rescan and the events row. There is
        // deliberately no redo-of-delete either.
        Some(support::UndoArm::Delete(s)) => {
            if let Some(a) = awz_u.upgrade() {
                a.invoke_recover_delete(s as i32);
            }
            return;
        }
        // THE STACK: the step is taken below, by the history's own command.
        Some(support::UndoArm::Stack(_)) => {}
        // NOTHING IS REVERSIBLE HERE — but a delete in ANOTHER folder still answers the keypress,
        // as it has since v0.8.37: `on_recover_delete` refuses it with the honest "another folder"
        // sentence, once, and forgets nothing, so coming back still brings it back. It is not one
        // of `live_undo_arm`'s candidates precisely because the visible controls light on that
        // function, and a lit control that can only refuse is the L15/L21 defect (v0.8.184's
        // ruling). A keyboard answer to a keyboard press is a different contract.
        None => {
            let nudge = history_u.borrow_mut().nudge_once();
            if let (Some(s), Some(a)) = (nudge, awz_u.upgrade()) {
                a.invoke_recover_delete(s as i32);
            }
            return;
        }
    };
    step_history(awz_u, shared, Direction::Undo, several_mark);
}

fn redo(awz_h: &Weak<MainWindow>, shared: &Shared) {
    let undo_h = &shared.transfers.undo_stack;
    let tcu_h = &shared.notices.toast_counts_unread;
    let tleft_h = &shared.notices.toast_left;
    // STAGE 5 (P5): Redo re-applies the most recently undone act of the one line: of the two redo sides (the photo
    // view's and the Library's), the one with the OLDER stamp was undone last. A held kind says the held notice.
    let library = library_marks::redo_top();
    let photo = undo_h.borrow().redo_top_seq();
    if library.is_some_and(|l| photo.is_none_or(|p| l < p)) {
        if let Some(a) = awz_h.upgrade() {
            library_history(&a, shared, false);
        }
        return;
    }
    // R57 R9: the Undo's twin: an ordinary star or mark entry steps through the Library's manager; a turn is held.
    // (The photo view on several folders records its turns in the Library's line, so such a turn is an ordinary one
    // made before the list landed.)
    let several = library_open::marks_through_library();
    let several_mark = several
        && matches!(undo_h.borrow().redo.last().map(|act| &act.entry), Some(UndoEntry::Cull { .. } | UndoEntry::Bulk { .. }));
    if several && !several_mark {
        library_open::permit(library_open::WriteAction::History); // the held notice, once
        return;
    }
    if let Some(a) = awz_h.upgrade().filter(|a| a.get_library_mounted()) {
        let stepped_here = undo_h.borrow().redo.last().is_some_and(|act| steps_from_the_library(&act.entry));
        if !stepped_here {
            if photo.is_some() { library_marks::say_held(&a, tcu_h, tleft_h); }
            return;
        }
    }
    step_history(awz_h, shared, Direction::Redo, several_mark);
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Direction {
    Undo,
    Redo,
}

fn step_history(awz_u: &Weak<MainWindow>, shared: &Shared, direction: Direction, several_mark: bool) {
    let cmd_u = &shared.photo_marks.commands;
    let cur_undo = &shared.photos.current;
    let rot_u = &shared.photos.rot;
    let rotinv_u = shared.rotation.invalidator();
    let meta_u = &shared.photos.meta;
    let sos_u = shared.navigation.show_or_say();
    let roll_u = &shared.library.roll;
    let shots_uu = &shared.photos.shots;
    let tcu_u = &shared.notices.toast_counts_unread;
    let tleft_u = &shared.notices.toast_left;
    let np_u = &shared.notices.pending;
    let sd_u = &shared.folder_opening.memory.scanned_dir;
    let (action, log_prefix, rating_result, rotation_result) = match direction {
        Direction::Undo => ("reverted", "bulk-undo", "Rating restored", "Rotation restored"),
        Direction::Redo => ("re-applied", "bulk-redo", "Rating re-applied", "Rotation re-applied"),
    };
    // THE STEP ITSELF is the history's own command. It moves the entry to the other branch under
    // the same stamp, writes the values or the turn and bumps `sel_gen` once. What follows is only what the screen says.
    let cur_now = *cur_undo.borrow();
    let (seq, stepped) = if several_mark {
        let Some(a) = awz_u.upgrade() else { return };
        let write = |targets: &[(usize, review_store::Review)]| roll_view::photo_view_write(&a, shots_uu, &cmd_u.store, targets, np_u);
        let Some(step) = cmd_u.step_marks_through(direction == Direction::Undo, cur_now, &write) else { return };
        step
    } else {
        let step = match direction {
            Direction::Undo => cmd_u.undo(rot_u, rotinv_u, cur_now),
            Direction::Redo => cmd_u.redo(rot_u, rotinv_u, cur_now),
        };
        let Some(step) = step else { return };
        step
    };
    match stepped {
        review_store::Stepped::Cull { position: idx, now } => {
            // v0.8.126 (R8 [VD]): show it — or say, by name, why it is not shown. This used
            // to be a bare `pj_u(idx)`, whose refusal in compare was explained as a navigation
            // problem while the restore itself went unmentioned and invisible.
            // Stage 5 (P4): in the Library the roll's outline goes to the photo instead (the photo view is hidden).
            if !awz_u.upgrade().is_some_and(|a| roll_outline_to(&a, roll_u, shots_uu, &cmd_u.store, idx)) {
                sos_u(idx, rating_result);
            }
            if let Some(a) = awz_u.upgrade() {
                sync_cull_ui(&a, now.rating, now.mark);
                // v0.8.34 (Rider): a cull UNDO is a cull mutation too — flash the immersive chip the same
                // way on_set_rating / set_mark_bit do (they don't see the undo-stack pop path). Mirrors
                // step_immersive_reveal's arm; single-view immersive only.
                if a.get_immersive() && !a.get_compare() {
                    shared.arm_cull_reveal(&a); // glass trial, brief 6: the line's linger while it is on
                }
            }
        }
        // v0.8.0: a rotation went back — refresh the panel, and jump to it so the change is visible.
        // Stage 5 (P4): in the Library the roll's outline goes to the photo instead (the photo view is hidden).
        review_store::Stepped::Rot { position: idx, .. } => {
            meta_u.exif_built.set(None);
            if !awz_u.upgrade().is_some_and(|a| roll_outline_to(&a, roll_u, shots_uu, &cmd_u.store, idx)) {
                sos_u(idx, rotation_result); // v0.8.126 (R8 [VD])
            }
        }
        // v0.8.129 (W1-0): ONE grouped revert. `sync_cull_ui` fires only if the shot on screen
        // was one of them, and the sentence names the APPLIED count, not the recorded one — a
        // photo the walk could not write (no longer in the list) is skipped and SAID rather
        // than counted as done.
        review_store::Stepped::Bulk { verb, applied, total, touched_current } => {
            if let Some(a) = awz_u.upgrade() {
                if touched_current {
                    sync_cull_ui(&a, cmd_u.store.rating_at(cur_now), cmd_u.store.marks_at(cur_now));
                    if a.get_immersive() && !a.get_compare() {
                        shared.arm_cull_reveal(&a); // glass trial, brief 6: the line's linger while it is on
                    }
                }
                if applied > 0 {
                    // v0.8.131 (F-P1 rules 1+2): SAY IT, on the card, and never navigate. The
                    // sentence used to go to `show_or_say`, whose text arm exists only in
                    // compare's Held state, so a grouped revert in single view printed nowhere
                    // and JUMPED the stage to the lowest reverted index. It also reaches a
                    // CHANNEL now: the two grouped arms logged nothing at all.
                    let sentence = support::bulk_edit_sentence(verb, action, applied, total);
                    log_event(&format!("{log_prefix}: {}", support::bulk_edit_sentence_english(verb, action, applied, total)));
                    // v0.8.184 (W1): F-P1 rule 1 said SAY IT and never navigate — which makes
                    // this sentence the whole of the feedback, and the Events-header pill can
                    // raise it with the events panel covering the card.
                    say_edit_result(&a, tcu_u, tleft_u, np_u, &sd_u.borrow(), &sentence, 5_000, Some(seq));
                }
            }
        }
        // v1.0.0-rc (queue item 27, sheet 2.1 B2 b): ONE Ctrl+Z reverts the whole rotated batch;
        // `exif_built` resets ONCE for the group, and the sentence is `bulk_edit_sentence`'s own
        // grammar, which is what the grouped MARK arm above speaks. There is no navigation and
        // no per-shot toast: F-P1 rule 1, verbatim.
        review_store::Stepped::BulkRot { applied, total } => {
            meta_u.exif_built.set(None);
            if let Some(a) = awz_u.upgrade() {
                if applied > 0 {
                    let sentence = support::bulk_edit_sentence("Rotation", action, applied, total);
                    log_event(&format!(
                        "{log_prefix}: {}",
                        support::bulk_edit_sentence_english("Rotation", action, applied, total)
                    ));
                    say_edit_result(&a, tcu_u, tleft_u, np_u, &sd_u.borrow(), &sentence, 5_000, Some(seq));
                }
            }
        }
    }
}

/// Stage 5 (`library_marks.rs`; the owner's P4 and P5): one Undo (`back`) or Redo of the Library's newest marking
/// action, shown as the reference shows its own: a group says its counted sentence (P11's words when photos are no
/// longer in the Library) and nothing moves; one photo: in the Library the roll's outline goes to it and the roll moves
/// just enough, in the photo view the photo is shown (`show_or_say`) when it is in the list on screen.
fn library_history(app: &MainWindow, shared: &Shared, back: bool) {
    library_undo_shown(
        app, back, &shared.library.roll, &shared.photos.shots, &shared.notices.pending,
        &shared.notices.toast_counts_unread, &shared.notices.toast_left, &shared.folder_opening.memory.scanned_dir.borrow(),
        &**shared.navigation.show_or_say(), &shared.photo_marks.commands.store, *shared.photos.current.borrow(),
    );
}

pub(crate) fn library_undo_shown(
    a: &MainWindow,
    back: bool,
    roll: &Rc<RefCell<roll_view::RollView>>,
    shots: &Mutex<identity::LiveList>,
    notif_pending: &RefCell<Vec<NotifEntry>>,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    dir: &str,
    show_or_say: &dyn Fn(usize, &str),
    store: &review_store::ReviewStore,
    cur: usize,
) {
    // The photo on the photo view's stage (while it is shown), so a group step that touched it refreshes its controls.
    let stage = (!a.get_library_mounted()).then(|| {
        let name = shots.lock().unwrap_or_else(|e| e.into_inner()).get(cur).map(|s| s.name.clone());
        store.index().folder_at(cur).zip(name)
    }).flatten();
    let Some(shown) = roll_view::mark_step(a, roll, back, notif_pending, stage.as_ref().map(|(f, n)| (*f, n.as_str()))) else { return };
    let action = if back { "reverted" } else { "re-applied" };
    let turn = shown.verb == library_marks::TURN_VERB;
    if shown.group {
        // The reference's grouped step: the photo on stage shows what it holds now when the group touched it (its
        // marks; a turn's picture follows from the photo view's copy, `roll_view::mark_step`), and nothing moves.
        if shown.touched_current && !turn && !a.get_compare() {
            sync_cull_ui(a, store.rating_at(cur), store.marks_at(cur));
        }
        if shown.applied > 0 {
            let sentence = library_marks::group_sentence(shown.verb, action, shown.applied, shown.total);
            let logged = library_marks::group_sentence_english(shown.verb, action, shown.applied, shown.total);
            log_event(&format!("library {}: {logged}", if back { "undo" } else { "redo" }));
            say_edit_result(a, counts_unread, toast_left, notif_pending, dir, &sentence, 5_000, Some(shown.seq));
        }
        return;
    }
    let Some((folder, name, now, _)) = shown.first else { return };
    if a.get_library_mounted() {
        if let Ok(mut view) = roll.try_borrow_mut() {
            if let Some((_, key)) = view.locate_photo(folder, &name) {
                view.focus(a, key);
            }
        }
    } else if let Some(idx) = roll_view::list_position(shots, folder, &name) {
        if turn {
            // The reference's own words for a turn's step (`step_history`, `Stepped::Rot`); its picture follows from the
            // photo view's copy (`roll_view::mark_step`).
            show_or_say(idx, if back { "Rotation restored" } else { "Rotation re-applied" });
        } else {
            show_or_say(idx, if back { "Rating restored" } else { "Rating re-applied" });
            sync_cull_ui(a, now.rating, now.mark);
        }
    }
}

/// The photo view's own entries Ctrl+Z and Ctrl+Y take back while the Library is shown (the roll's outline goes to the
/// photo, P4): a star, a mark and a turn, one photo or a group. A delete or a move is held there.
fn steps_from_the_library(entry: &UndoEntry) -> bool {
    matches!(entry, UndoEntry::Cull { .. } | UndoEntry::Bulk { .. } | UndoEntry::Rot { .. } | UndoEntry::BulkRot { .. })
}

/// Stage 5 (P4): an Undo or Redo of the photo view's own mark taken in the Library moves the roll's outline to that
/// photo (just enough) instead of the hidden photo view's. `false`: not in the Library (the photo view shows it).
fn roll_outline_to(
    a: &MainWindow,
    roll: &Rc<RefCell<roll_view::RollView>>,
    shots: &Mutex<identity::LiveList>,
    store: &review_store::ReviewStore,
    idx: usize,
) -> bool {
    if !a.get_library_mounted() {
        return false;
    }
    let name = shots.lock().unwrap_or_else(|e| e.into_inner()).get(idx).map(|s| s.name.clone());
    let place = store.index().folder_at(idx).zip(name);
    let key = place.and_then(|(folder, name)| roll.try_borrow().ok()?.locate_photo(folder, &name));
    if let (Some((_, key)), Ok(mut view)) = (key, roll.try_borrow_mut()) {
        view.focus(a, key);
    }
    true
}

fn copy_picks(awz_cp: &Weak<MainWindow>, shared: &Shared, content: i32) {
    let state = &shared.transfers;
    let photos = &shared.photos;
    let shots_cp = &photos.shots;
    let cur_dir_cp = &shared.folder_opening.memory.cur_dir;
    let slot = &state.result;
    let busy = &state.busy;
    let rot_cp = &photos.rot;
    let notice_cp = &state.local.rot_move_notice;
    let notif_cp = &shared.notices.pending;
    let review_cp = &photos.review;
    let fm_cp = &shared.review_selection.filter_mode;
    let folders_cp = &photos.folders;
    let op_cancel_cp = &state.cancel;
    if awz_cp.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
    if !library_open::permit(library_open::WriteAction::Files) { return; }
    let dir = cur_dir_cp.borrow().clone();
    if dir.is_empty() || !try_start(awz_cp, shared, i18n::tr("Copying picks…")) {
        return;
    }
    let snap = shots_cp.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // v0.8.69 (E/H2): when XMP sync is ON, enqueue any pending rating deltas onto the durable writer
    // before the copy handoff (the copied image bytes themselves carry no embedded rating).
    // Fix round 1 (1 November, CS-26): the worker waits for them (`writer_barrier`) and then
    // carries each copied file's XMP sidecar into ./Picks, so the stars and applied turns travel.
    if let Some(a) = awz_cp.upgrade() {
        support::sync_xmp_ratings(a.get_xmp_sync(), &snap, &review_cp.ratings(), &folders_cp.row().xmp_journal);
    }
    // ── v0.8.130 (W2-1, design section 6 + the M8 "displayed" ruling) — THE TARGET SET
    // The button no longer means "every flagged photo in the folder". It means whatever
    // its adapting label says, and that is always the panel's DISPLAYED feed —
    // `sel_mode_ok` AND the active digit chip — so it can never act on a photograph the
    // user cannot see. On the hidden Selected category with a digit lit, that is
    // selected∩rating (owner ruling Q10's consequence), and the confirm names THAT count.
    //
    // `export_marked` needs no signature change for this: it consumes `marks & want` at
    // exactly one line, so an explicit set is an index-parallel vec of 1s with want = 1
    // (the :5892 test has always done it this way).
    let idxs: Vec<usize> = awz_cp
        .upgrade()
        .map(|a| {
            let order = if support::out_col1_targets(fm_cp.get()) {
                shared.displayed_order(&a, true)
            } else {
                Vec::new()
            };
            // v0.8.132 (OQ1): …minus the REJECTED photographs when the confirm's toggle
            // says so, through the same `out_effective_targets` the confirm's own headline
            // count came out of. The toggle is read RAW here rather than through
            // `include_rejects_effective`: the surface that invoked this handler IS the
            // toggle's surface, and its sibling on the web sheet has already set
            // `export-open = false` by the time ITS handler runs (the Slint click arm
            // closes the sheet first), so a gate on "is a surface open" would quietly
            // substitute the category default for the answer the user just gave.
            support::out_effective_targets(order, &review_cp.marks(), a.get_include_rejects()).0
        })
        .unwrap_or_default();
    let mut mv = vec![0u8; snap.len()];
    for &i in &idxs {
        if i < mv.len() {
            mv[i] = 1;
        }
    }
    // S2 (review item 6): one-time notice if any COPIED pick still carries an unapplied rotation —
    // the copy takes ORIGINAL bytes, so a straightened JPG would arrive un-straightened. Never auto-applies.
    if !notice_cp.get() {
        let pend = idxs.iter().filter(|&&i| rot_cp.delta_of(i) != 0).count();
        if pend > 0 {
            notice_cp.set(true);
            notif_cp.borrow_mut().push(NotifEntry::warn(
                tr_plural!(
                    pend,
                    "{n} pick(s) have unapplied rotations — Apply rotations first if you want them upright elsewhere",
                    "{n} pick(s) have unapplied rotations — Apply rotations first if you want them upright elsewhere"
                ),
                Instant::now(),
            ));
        }
    }
    let content = CopyContent::from_i32(content);
    // The progress card, as Export's (the owner, 6 December 2026: "when doing copy picks there's no progress bar like
    // export, add it"): its title names the set (`support::out_copy_progress_title`), it stands at 0 of the photos to
    // copy at once, and the worker counts each photo; its `RunGuard` ends the card as Export's ends.
    let total = mv.iter().filter(|&&m| m == 1).count();
    if let Some(a) = awz_cp.upgrade() {
        a.set_web_progress_run_title(support::out_copy_progress_title(fm_cp.get(), total).as_str().into());
    }
    state.progress.begin_copy(total);
    let (slot, busy, cancel, progress) = (slot.clone(), busy.clone(), op_cancel_cp.clone(), state.progress.clone());
    std::thread::spawn(move || {
        // Drop guard clears sel_busy (+ surfaces a banner) even if the copy panics.
        let _guard = OpGuard { busy: busy.clone(), slot: slot.clone(), kind: 0, origin: Some(dir.clone()) };
        let _run = RunGuard(progress.clone());
        // Fix round 1 (1 November, CS-26): the star writes queued above land before the
        // sidecars are carried (bounded, logged on timeout; the Delete path's barrier).
        support::writer_barrier_for(vec![PathBuf::from(&dir)], std::time::Duration::from_secs(10));
        let (ok, sk, fail, nc, att, (dv_dest, dv_src), (unopen, unopen_fmts), (_side_ok, side_not), _moves) = support::export_marked_counted(
            // v0.8.130 (W2-4): manifest = TRUE. ./Picks is a Falcon-created output
            // folder, and the record it leaves is what makes "Select new / edited" answerable.
            Path::new(&dir), &snap, &mv, 1, PICKS_SUBFOLDER, false, content, &cancel, true, Some(&progress),
        );
        // v0.8.194 HOTFIX (§1F) — EXECUTOR-INITIATED, THE OWNER MAY VETO (two literals to
        // revert). The order named the export DIALOG; this is the same click's completion
        // toast, and leaving it would have shipped a sheet that says "just the image"
        // answered by "Copied 12 JPG(s) → ./Picks" — a contradiction inside one flow, over
        // exactly the PNG folder the owner was looking at. `CopyContent::JpgOnly` selects
        // `Shot::jpg`, the finished-image slot of whatever format; the count was always
        // right and only the noun was wrong.
        // Language packs (round 2): one whole counted head per mode (English keeps "(s)" for
        // every count), and each ` · ` clause its own counted message (support::clause_*).
        let head = match content {
            CopyContent::RawOnly => tr_plural!(ok, "Copied {n} RAW(s) → ./Picks", "Copied {n} RAW(s) → ./Picks"),
            CopyContent::JpgOnly => tr_plural!(ok, "Copied {n} image(s) → ./Picks", "Copied {n} image(s) → ./Picks"),
            CopyContent::Both => tr_plural!(ok, "Copied {n} file(s) → ./Picks", "Copied {n} file(s) → ./Picks"),
        };
        // The "no-content" note names the MISSING file for the chosen mode (a RAW-only copy
        // skips image-only picks → "had no RAW"; an image-only copy skips RAW-only picks →
        // "had no image"). Both can't hit no_content (every capture has ≥1 file), so its
        // label is unused.
        let no_content = match (nc, content) {
            (0, _) => String::new(),
            (_, CopyContent::JpgOnly) => tr_plural!(nc, " · {n} had no image", " · {n} had no image"),
            _ => tr_plural!(nc, " · {n} had no RAW", " · {n} had no RAW"),
        };
        // v0.8.128 (A1.3): `att` is the count the "skip (exists)" line used to swallow — an
        // existing destination whose size does not match its source (the truncation class,
        // including files truncated by builds before the marker protocol). It is NOT a
        // failure (nothing was touched) and it is NOT a plain skip, so it gets its own
        // clause and, like a failure, sends the reader to the log.
        // v0.8.131 (F-P9): the two DIVERGENCE clauses are counted and NON-ERROR — this is
        // the app's own headline workflow (copy → edit in ./Picks → re-copy), and calling
        // it "needs attention" in error styling described the feature as a fault. Neither
        // says "edited": intent is unobservable, and a size that differs is all we know.
        let msg = format!(
            "{head}{}{}{}{}{}{}{}",
            support::clause_already_there(sk),
            no_content,
            // v1.0.0-rc (queue item 27, sheet 2.2b, OWNER RULING): the copy KEPT the file and
            // says so. Placed with the content facts and above the diagnostics, because it is
            // news about what travelled rather than about what went wrong — the severity is
            // untouched (`OpSeverity::from_err(fail > 0)`), since the copy did what was asked.
            // BOTH modes, JpgOnly and Both: the fact is about the FILE, not the mode.
            unopenable_clause(unopen, &unopen_fmts),
            // v0.8.134 (F-8): the two clauses come from `support::divergence_clauses`,
            // which the MOVE composer below also consumes and the F-8 row asserts - the
            // COUNTED half of F-P9's "counted AND logged" rule had no test at all.
            divergence_clauses(dv_dest, dv_src),
            // Fix round 1 (1 November, CS-26, owner's wording): sidecars that did not travel.
            // Not an error colour on its own — the photos arrived.
            support::clause_side_files(side_not, support::SideVerb::Copied),
            support::clause_need_attention(att),
            support::clause_failed(fail)
        );
        // v0.8.131 (F-P9 rule 2): `att` no longer feeds the error styling on its own — only
        // a real failure does. (It still sends the reader to the log, in its own clause.)
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((msg, OpSeverity::from_err(fail > 0), 0, Some(dir)));
    });
}

fn move_rejects(awz: &Weak<MainWindow>, shared: &Shared) {
    let state = &shared.transfers;
    let photos = &shared.photos;
    let shots_mv = &photos.shots;
    let sd_mv = &shared.folder_opening.memory.scanned_dir;
    let slot = &state.result;
    let busy = &state.busy;
    let rl = &state.reload_req;
    let mv_slot = &state.local.move_slot;
    let rot_mv = &photos.rot;
    let notice_mv = &state.local.rot_move_notice;
    let notif_mv = &shared.notices.pending;
    let op_cancel_mv = &state.cancel;
    let undo_mv = &state.undo_stack;
    let review_mv = &photos.review;
    let folders_mv = &photos.folders;
    if awz.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
    if !library_open::permit(library_open::WriteAction::Files) { return; }
    let dir = sd_mv.borrow().clone();
    if dir.is_empty() || !try_start(awz, shared, i18n::tr("Moving rejects…")) {
        return;
    }
    support::note_file_press(undo_mv); // R7
    let position_guard = state.hold_position(); // a Date taken landing waits for its reread
    let snap = shots_mv.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mv = review_mv.marks().to_vec();
    // Fix round 1 (1 November, CS-26): as the copy does — queue the pending star writes now and
    // let the worker wait for them, so none lands on an old `IMG.xmp` after it has moved (a
    // fresh orphan) and the moved sidecar holds the latest star.
    if let Some(a) = awz.upgrade() {
        support::sync_xmp_ratings(a.get_xmp_sync(), &snap, &review_mv.ratings(), &folders_mv.row().xmp_journal);
    }
    // S2 (review item 6): one-time notice if any MOVED reject still carries an unapplied rotation.
    if !notice_mv.get() {
        let pend = mv.iter().enumerate().filter(|(i, m)| **m & MARK_REJECT != 0 && rot_mv.delta_of(*i) != 0).count();
        if pend > 0 {
            notice_mv.set(true);
            notif_mv.borrow_mut().push(NotifEntry::warn(
                tr_plural!(
                    pend,
                    "{n} moved photo(s) have unapplied rotations — Apply rotations first if you want them upright elsewhere",
                    "{n} moved photo(s) have unapplied rotations — Apply rotations first if you want them upright elsewhere"
                ),
                Instant::now(),
            ));
        }
    }
    let (slot, busy, rl, mv_slot) = (slot.clone(), busy.clone(), rl.clone(), mv_slot.clone());
    let cancel = op_cancel_mv.clone(); // v0.8.128 (A1.3): the file-boundary latch
    std::thread::spawn(move || {
        // Drop guard clears sel_busy (+ surfaces a banner) even if the move panics.
        let _guard = OpGuard { busy: busy.clone(), slot: slot.clone(), kind: 1, origin: Some(dir.clone()) };
        let _position = position_guard;
        support::writer_barrier_for(vec![PathBuf::from(&dir)], std::time::Duration::from_secs(10)); // fix round 1 (CS-26), as the copy
        // v0.8.130 (W2-4, spec R-C): manifest = FALSE. A `falcon_export.json` in ./Rejected
        // would be recycled by Empty-to-Bin, would permanently arm that button's
        // `count-bin > 0` enablement and would corrupt the count its confirm leads with.
        // (v0.8.131, J14: the block's indentation is straightened — it was one of the three
        // the audit's test-integrity finder listed.)
        let (ok, sk, fail, _nc, att, (dv_dest, dv_src), _un, (_side_ok, side_not), moves) = export_marked(
            Path::new(&dir), &snap, &mv, MARK_REJECT, "Rejected", true, CopyContent::Both,
            &cancel, false,
        );
        // v0.8.131 (F-P9): the MOVE surfaces the same two non-error divergences as the
        // copy. ./Rejected carries no manifest of its own, so `dv_dest` is only ever
        // non-zero where one exists — but the clause is here so the two paths cannot drift.
        let msg = format!(
            "{}{}{}{}{}{}",
            support::moved_to_rejected_text(ok), // language packs (round 2): whole messages
            support::clause_skipped(sk),
            divergence_clauses(dv_dest, dv_src), // v0.8.134 (F-8): the copy path's own composer
            support::clause_side_files(side_not, support::SideVerb::Moved), // fix round 1 (CS-26)
            support::clause_need_attention(att),
            support::clause_failed(fail)
        );
        // Publish the move before the reread. History keeps it even while away, but only its
        // own folder offers Undo. A no-op re-move arms nothing and leaves older records alone.
        if !moves.is_empty() {
            let moved = MovedFiles::new(dir.clone(), &snap, moves);
            *mv_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(moved);
        }
        *rl.lock().unwrap_or_else(|e| e.into_inner()) = Some(PathBuf::from(&dir)); // tick re-scans and lands by photo
        // v0.8.131 (F-P9 rule 2): only a real failure is an error. R48 (Delete round): with none, and no clause
        // above saying anything, it's clean, and doesn't light the bell.
        let said = sk + dv_dest + dv_src + side_not + att;
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((msg, OpSeverity::of_result(fail, said), 1, Some(dir)));
    });
}

fn undo_move(awz_um: &Weak<MainWindow>, shared: &Shared, seq: i32) {
    // A move of the Library's (its notice's Undo) is the Library's to take back, over every folder of that move
    // (`library_file_ops.rs`); stamps come from one clock, so a stamp is the Library's or the open folder's.
    if seq >= 0 && crate::library_file_ops::take_back(false, seq as u64) { return; }
    let state = &shared.transfers;
    let busy = &state.busy;
    let queue_um = &state.queue;
    let history_um = &state.file_history;
    let log_um = &shared.notices.log;
    let model_um = &shared.notices.model;
    let tcu_um = &shared.notices.toast_counts_unread;
    let tleft_um = &shared.notices.toast_left;
    let np_um = &shared.notices.pending;
    let sd_um = &shared.folder_opening.memory.scanned_dir;
    if !library_open::permit(library_open::WriteAction::Files) { return; }
    if awz_um.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
    let seq = seq as u64; // Delete round: the row, the toast or Ctrl+Z names the move it takes back
    // R2 (safety round): the folder ON SCREEN. `cur_dir` stays on the last folder with photos
    // after an empty landing, so it let an A move be undone while empty B was showing.
    let dir = sd_um.borrow().clone();
    // Only undo the CURRENT folder's move (the tag must match — defensive; the button is already
    // gated on the same check via can_undo_move).
    // v0.8.186 (U1): the same `move_undo_live` the tick publishes `can-undo-move` from and
    // that `live_undo_arm` gates the Ctrl+Z move arm with — one rule, three readers.
    if !history_um.borrow().move_live(seq, &dir) {
        return; // no record, or not this folder — every surface is already gated on this
    }
    // ── v0.8.186 (fix wave, review finding 5): SAY THE BUSY REFUSAL ────────────────
    // While another file operation holds `sel_busy` this refuses (Delete round: it no longer
    // takes `sel_busy` itself, and a running queue is no reason to refuse). So a lit "Undo move"
    // — on any of its six invokers — could be clicked to no effect and no explanation, which is
    // the L15 silent no-op the whole undo surface exists to avoid.
    // The pill is also greyed pre-flight now (`support::undo_control_enabled`), but the
    // CHORD is not gated and the toast/row pills read `can-undo-move`, which carries no busy
    // term — so the spoken refusal is the floor under all of them, not a duplicate of the
    // greying. Routed through `say_edit_result` for the v0.8.184 W1 reason: with the events
    // panel open (the surface two of these invokers live ON) a toast is painted behind it.
    // The sentence is the house form, word for word the delete path's own refusal
    // ("Busy with another file operation — delete cancelled").
    if busy.load(Ordering::SeqCst) {
        log_event("undo-move: a file op is in progress — refused");
        if let Some(a) = awz_um.upgrade() {
            say_edit_result(
                &a,
                tcu_um,
                tleft_um,
                np_um,
                &sd_um.borrow(),
                i18n::tr("Busy with another file operation — undo cancelled"),
                10_000,
                None, // a refusal describes no act — nothing for a rim to point at
            );
        }
        return;
    }
    if let Some(a) = awz_um.upgrade() {
        a.set_confirm_kind(0);
    }
    // Consume — the reversed files re-appear as rejects on reload. Older moves stay.
    if file_queue::press_undo_move(history_um, queue_um, seq, Instant::now()) {
        // At the press, not at the job's report, so a lit pill never does nothing.
        tick::retire_row_offer(&mut log_um.borrow_mut(), seq);
        rebuild_notif_model(model_um, &log_um.borrow(), Instant::now(), &dir);
    }
}

// ── v0.8.187 (W1, owner design D24): THE EXPORT RUN, HELD BETWEEN THE QUESTION AND THE ANSWER ─
//
// The collision modal splits `on_export_web` in two. Everything the worker needs is resolved on
// the UI thread as it always was — the shots snapshot, the target set, the watermark raster, the
// rotation inputs — and then EITHER launched immediately (no collisions: today's flow, one
// extra directory stat per deliverable) or PARKED here while the user answers "N of M already
// exist". Parking the resolved inputs rather than re-resolving them after the answer is what
// makes the modal's numbers and the run's behaviour the same fact: the sheet's toggle, the
// selection and the folder can all move while a modal is open, and a re-resolve would silently
// export a different set from the one the user was counted for.
struct PendingWeb {
    dir: String,
    // The SAME `Arc` the tick and the workers share — parking a run must not deep-copy a
    // 12k-shot folder, and the snapshot is immutable by construction.
    shots: Arc<Vec<falcon_decode::Shot>>,
    marks: Vec<u8>,
    filt: i32,
    long: u32,
    quality: u8,
    wm: Option<falcon_decode::Watermark>,
    auto_orient: bool,
    deltas: HashMap<String, u8>,
    suffix: Option<String>,
    // v1.0.0-rc EXPORT FORMAT (F2): the container, captured with the rest of the recipe. A run
    // parked behind the collision modal keeps the format it was launched with, so the modal's
    // "N of M" and the files that land are about the same deliverables.
    fmt: falcon_decode::WebFormat,
    // RAW-only source policy, captured with the rest of the immutable run recipe —
    // the pre-run scan, the modal's numbers and the run itself must all be about ONE answer,
    // and the sheet is still on screen (and still flippable) while the modal is up.
    raw_policy: RawExportPolicy,
}

type ParkedCloudRun = (PendingWeb, support::WebCollide, HashSet<usize>);

fn launch_web(awz: &Weak<MainWindow>, shared: &Shared, p: PendingWeb, collide: support::WebCollide, agreed: HashSet<usize>) {
    let state = &shared.transfers;
    let slot = &state.result;
    let busy = &state.busy;
    let progress_lw = &state.progress;
    // v0.8.131 (F-P7): the op toast names the SET, from the same composition the sheet's
    // progress card uses (published by the out-column block).
    let base_title = awz
        .upgrade()
        .map(|a| a.get_out_web_progress_title().to_string())
        .unwrap_or_else(|| i18n::tr("Exporting").to_string());
    // Language packs (round 2): the toast's trailing ellipsis is part of a message.
    if !try_start(awz, shared, &tr_format!("{title}…", title = base_title)) {
        return;
    }
    // v0.8.134 (R2): the progress card's title is CAPTURED here, not bound live. Its
    // source, `out-web-progress-title`, is republished every tick by the out-column's gated
    // pass from the DISPLAYED count - and this run's own sheet closing resets the
    // include-rejects toggle under it - so the card reverted to the category default one
    // tick into a run that was still exporting the set the title named. The op toast one
    // line up already captured its string; the card now reads the same captured value.
    if let Some(a) = awz.upgrade() {
        a.set_web_progress_run_title(base_title.as_str().into());
    }
    // Arm the live progress state (#18) BEFORE the worker starts so the progress card shows at 0/N.
    progress_lw.cancel.store(false, Ordering::Relaxed);
    progress_lw.done.store(0, Ordering::Relaxed);
    progress_lw.total.store(0, Ordering::Relaxed);
    progress_lw.set_status("", "");
    progress_lw.copying.store(false, Ordering::Relaxed);
    progress_lw.running.store(true, Ordering::Relaxed);
    let (slot, busy, progress) = (slot.clone(), busy.clone(), progress_lw.clone());
    std::thread::spawn(move || {
        // Drop guard clears sel_busy (+ surfaces a banner) even if the export panics; RunGuard
        // clears `running` on the same unwind so the progress card can't get stuck.
        let _guard = OpGuard { busy: busy.clone(), slot: slot.clone(), kind: 2, origin: Some(p.dir.clone()) };
        let _run = RunGuard(progress.clone());
        let (msg, fail) = support::export_web_run_downloading(
            Path::new(&p.dir), &p.shots, &p.marks, p.filt, 1, p.long, p.quality, p.wm,
            p.auto_orient, &p.deltas, p.suffix.as_deref(), p.fmt, p.raw_policy,
            collide, agreed, &progress,
        );
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(web_result(&p.dir, msg, fail));
    });
}

/// The photo view's export result as its worker posts it: the line, its severity, kind 2, and the folder whose export
/// folder "Show" opens: the run's folder only when its export folder is there at the run's end (one look whether that
/// one folder is a folder: `operation_notices::export_show_origin`, the Library's rule too), else none (no "Show"; the
/// export folder could not be made).
pub(crate) fn web_result(dir: &str, msg: String, fail: bool) -> support::OpResult {
    let path = Path::new(dir);
    let there = path.join(support::EXPORT_SUBFOLDER).is_dir();
    (msg, OpSeverity::from_err(fail), 2, Some(crate::operation_notices::export_show_origin(Some(path), there, None)))
}

fn ask_cloud(awz: &Weak<MainWindow>, shared: &Shared, p: PendingWeb, collide: support::WebCollide) {
    let pc = &shared.transfers.local.pending_cloud;
    let cloud = support::web_cloud_scan(
        Path::new(&p.dir), &p.shots, &p.marks, 1, p.suffix.as_deref(), p.fmt, p.raw_policy,
        collide, falcon_decode::file_is_cloud_placeholder,
    );
    if cloud.is_empty() {
        *pc.borrow_mut() = None;
        launch_web(awz, shared, p, collide, HashSet::new());
        return;
    }
    log_event(&format!("web-export: {} cloud-only photo(s) would be downloaded — asking", cloud.len()));
    if let Some(a) = awz.upgrade() {
        shared.confirm_dialog.tell_cloud(cloud.len() as i32);
        crate::confirm_dialog::ask(&a, &shared.confirm_dialog, crate::confirm_dialog::ConfirmKind::ExportCloud);
    }
    *pc.borrow_mut() = Some((p, collide, cloud.into_iter().collect()));
}

fn export_web(awz: &Weak<MainWindow>, shared: &Shared) {
    let state = &shared.transfers;
    let photos = &shared.photos;
    let shots_ex = &photos.shots;
    let fm_ex = &shared.review_selection.filter_mode;
    let review_ex2 = &photos.review;
    let cur_dir_ex = &shared.folder_opening.memory.cur_dir;
    let auto_orient_ex = &photos.auto_orient;
    let rot_ex = &photos.rot;
    let pending_ex = &state.local.pending_web;
    let pending_cloud_ex = &state.local.pending_cloud;
    if awz.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
    if !library_open::permit(library_open::WriteAction::Files) { return; }
    let dir = cur_dir_ex.borrow().clone();
    if dir.is_empty() {
        return;
    }
    *pending_cloud_ex.borrow_mut() = None; // a new export replaces any parked question
    // The sheet's recipe, read once on the UI thread with its watermark guard (`sheet_recipe`, shared with the
    // Library's run, `library_export.rs`): `None` = the guard blocked the run and said why.
    let Some(SheetRecipe { long, quality, wm, fmt, raw_policy, suffix }) = sheet_recipe(awz, shared) else { return };
    let filt_ew = fm_ex.get(); // v0.8.131 (F-P7): the category the completion sentence names
    let snap = shots_ex.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // v0.8.130 (W2-1): the SAME target set as the copy button beside it — the adapting
    // column's displayed feed. `export_web_run` grew a `want` parameter for this, threaded
    // to BOTH its progress precount and its loop gate (they were two independent
    // MARK_FLAG literals, so retargeting one would have desynced the progress bar).
    let idxs: Vec<usize> = awz
        .upgrade()
        .map(|a| {
            // v0.8.132 (OQ1): the SAME effective-set call as the copy button beside it —
            // one helper, three consumers (this, the copy handler, and the published
            // counts). See the copy handler's note for why the toggle is read raw.
            //
            // v0.8.181 (pre-merge review): …and a FOURTH consumer nobody had counted, the
            // watermark preview's sample pick, which was walking a different rule entirely.
            // The category gate + the effective-set call are one named helper now, so the
            // preview and the export cannot name two different first photographs.
            support::out_export_target_list(
                fm_ex.get(),
                shared.displayed_order(&a, true),
                &review_ex2.marks(),
                a.get_include_rejects(),
            )
        })
        .unwrap_or_default();
    let mut mv = vec![0u8; snap.len()];
    for &i in &idxs {
        if i < mv.len() {
            mv[i] = 1;
        }
    }
    // v0.8.0: snapshot the rotation inputs for the worker — the live auto flag + the
    // (name-keyed) manual deltas (empty in 1a). The worker reads each shot's EXIF base
    // itself and BAKES the composed rotation into the exported pixels.
    let ao = auto_orient_ex.load(Ordering::Relaxed);
    let deltas = rot_ex.row().rotations.borrow().clone();
    let pending = PendingWeb {
        dir: dir.clone(),
        shots: snap,
        marks: mv,
        filt: filt_ew,
        long,
        quality,
        wm,
        auto_orient: ao,
        deltas,
        suffix,
        fmt,
        raw_policy,
    };
    // ── v0.8.187 (W1 ii): THE PRE-SCAN, BEFORE ANY RENDER ────────────────────────────────
    // One `metadata()` per deliverable against a set the user just chose — cheap beside the
    // full decode + Lanczos + encode each of those files is about to cost — and it happens
    // HERE, on the UI thread, before a single pixel is decoded. That ordering is the whole
    // honesty of the modal: a question raised after the first render would be asking about
    // a run that had already started writing, and its "N of M" would be a number about a
    // folder the run itself was changing.
    let (collisions, deliverables) = support::web_collision_scan(
        Path::new(&pending.dir), &pending.shots, &pending.marks, 1,
        pending.suffix.as_deref(), pending.fmt, pending.raw_policy,
    );
    if collisions == 0 {
        *pending_ex.borrow_mut() = None;
        ask_cloud(awz, shared, pending, support::WebCollide::NotAsked);
        return;
    }
    log_event(&format!(
        "web-export: {collisions} of {deliverables} deliverable(s) already exist — asking"
    ));
    if let Some(a) = awz.upgrade() {
        shared.confirm_dialog.tell_collide(collisions as i32, support::web_collide_title(collisions, deliverables));
        crate::confirm_dialog::ask(&a, &shared.confirm_dialog, crate::confirm_dialog::ConfirmKind::ExportCollide);
    }
    *pending_ex.borrow_mut() = Some(pending);
}

/// The export sheet's recipe for one run: the long edge, the quality, the watermark, the format, the RAW-only choice and
/// the file names' suffix.
pub(crate) struct SheetRecipe {
    pub(crate) long: u32,
    pub(crate) quality: u8,
    pub(crate) wm: Option<falcon_decode::Watermark>,
    pub(crate) fmt: falcon_decode::WebFormat,
    pub(crate) raw_policy: RawExportPolicy,
    pub(crate) suffix: Option<String>,
}

/// THE SHEET'S RECIPE, READ ONCE AT THE PRESS ON THE UI THREAD, for the photo view's run ([`export_web`]) and the
/// Library's (`library_export.rs`): the watermark guard (a requested watermark that did not render blocks the run with an
/// error notice and `None`; a missing typeface only warns), then the values of the sheet and the selected preset's name
/// as the suffix when the sheet asks for it.
pub(crate) fn sheet_recipe(awz: &Weak<MainWindow>, shared: &Shared) -> Option<SheetRecipe> {
    let wm_cache_ex = &shared.export_editor.wm_cache;
    let path_ex = &shared.export_editor.export_image_path;
    let pending_ew = &shared.notices.pending;
    // GUARD (#9): the user asked for a watermark (wm_type != 0) but its logo never rendered
    // (Text failed — e.g. a missing font/glyph — or the Image PNG went missing). Exporting now
    // would silently ship CLEAN, un-watermarked files. Block + tell them so they can fix it,
    // instead of letting a whole batch go out unbranded without any signal (H9 / trust).
    if let Some(a) = awz.upgrade() {
        // v0.8.151 (F5) — THE BELT the async logo load owes this guard. The load left the
        // UI thread, so "wm_cache is None" now has a second meaning it never had: not only
        // "the PNG is missing/broken" but also "the worker has not answered yet". The guard
        // below would then refuse a perfectly good export with a sentence telling the user
        // to re-pick a file that is fine. Resolving it HERE, synchronously, is exactly what
        // v0.8.150 did at every one of these moments — and it happens only when the cache
        // is empty AND a path is remembered, i.e. never on the ordinary path.
        if a.get_wm_type() == 1 && wm_cache_ex.borrow().is_none() {
            let p = path_ex.borrow().clone();
            if !p.is_empty() {
                if let Ok((rgba, w, h)) = load_wm_logo(Path::new(&p)) {
                    shared.cache_export_logo((rgba, w, h));
                }
            }
        }
        if a.get_wm_type() != 0 && wm_cache_ex.borrow().is_none() {
            let why = if a.get_wm_type() == 2 {
                i18n::tr("Watermark not ready — the text didn't render (check the font/characters). Nothing exported.")
            } else {
                i18n::tr("Watermark not ready — the logo PNG is missing or failed to load. Re-pick it. Nothing exported.")
            };
            pending_ew.borrow_mut().push(NotifEntry::error(why, Instant::now()));
            log_event("web-export: BLOCKED — watermark requested but wm_cache is None (would have shipped clean)");
            return None;
        }
        // v0.8.120 (design-sweep O12): the SUBSTITUTION warning, beside the guard above.
        // The guard catches "nothing rendered"; this catches the quieter case where
        // something DID render — in the wrong typeface. `raster_text_watermark` logs the
        // substitution and sets `wm-font-missing`, but the only on-screen surface was
        // inside the preset EDITOR, and the day-to-day path never opens it. A warn (not an
        // error): the export is legitimate and proceeds, it just must not be silent.
        // WINDOWS-SCOPED IN PRACTICE — `load_ui_font()` reads %SystemRoot%\Fonts with no
        // cfg gate and returns None off Windows, so on macOS a missing family produces NO
        // raster at all and the BLOCK above fires first; this arm is then unreachable
        // there, and harmless.
        // v0.8.121 (Round-B fix F16 = audit Y11): ONE sentence, from `support::
        // wm_font_missing_text`, shared with the editor line and the list warning — the
        // sheet used to state this one fact in two vocabularies ("a system font is used" /
        // "a substitute typeface") on the two surfaces a user meets in sequence.
        if a.get_wm_type() == 2 && a.get_wm_font_missing() {
            let fam = a.get_wm_font().to_string();
            pending_ew.borrow_mut().push(NotifEntry::warn(
                support::wm_font_missing_text(&fam),
                Instant::now(),
            ));
            log_event(&format!(
                "web-export: font “{fam}” not installed — exporting with the system fallback"
            ));
        }
    }
    // Build the chosen watermark + read output settings on the UI thread; move into worker.
    let (long, quality, wm, fmt, raw_policy) = if let Some(a) = awz.upgrade() {
        // type 1 Image or 2 Text — both keep their rendered logo in wm_cache.
        let wm = if a.get_wm_type() != 0 {
            wm_cache_ex.borrow().as_ref().map(|(rgba, w, h)| falcon_decode::Watermark {
                rgba: rgba.clone(),
                w: *w,
                h: *h,
                scale: eff_pct(a.get_wm_size_pct(), &WM_SIZE_TIERS, a.get_wm_size_tier()) as f32 / 100.0,
                opacity: eff_pct(a.get_wm_opacity_pct(), &WM_OPACITY_TIERS, a.get_wm_opacity_tier()) as f32 / 100.0,
                pos_x: a.get_wm_pos_x(),
                pos_y: a.get_wm_pos_y(),
            })
        } else {
            None
        };
        let q = eff_pct(a.get_out_quality_custom(), &OUT_QUALITY_TIERS, a.get_out_quality_tier()).clamp(1, 100) as u8;
        // v1.0.0-rc EXPORT FORMAT (F2): read HERE, on the UI thread, with the long edge and
        // the quality — one snapshot of the sheet, so a format flip mid-run cannot rename
        // the files a running export is already writing.
        // queue 36 (§1.C): …and the RAW-only answer, read in the SAME snapshot. It is a
        // run-scoped question whose control stays live behind the collision modal, so
        // reading it later — or worker-side — would let the answer change under a run that
        // had already been costed and asked about.
        (
            a.get_out_long().max(320) as u32,
            q,
            wm,
            falcon_decode::WebFormat::from_index(a.get_out_format()),
            RawExportPolicy::from_index(a.get_raw_export_mode()),
        )
    } else {
        (2048, 80, None, falcon_decode::WebFormat::default(), RawExportPolicy::Skip)
    };
    // ── v0.8.187 (W1 i, owner design D24): THE FILENAME SUFFIX ───────────────────────────
    // The sheet's toggle, resolved against the SELECTED preset's name. `sel-preset` is the
    // Export button's own enablement term (it refuses at < 0), so a run always has a preset
    // — but the index is read defensively here because this is where a wrong answer would
    // become a wrong FILENAME. The name is sanitized inside `web_deliverable_name`, so this
    // site never has to remember to.
    let suffix: Option<String> = awz.upgrade().and_then(|a| {
        if !a.get_wm_append_preset_name() {
            return None;
        }
        let i = a.get_sel_preset();
        (i >= 0)
            .then(|| slint::Model::row_data(&a.get_wm_preset_names(), i as usize))
            .flatten()
            .map(|n| n.to_string())
            .filter(|n| !n.trim().is_empty())
    });
    Some(SheetRecipe { long, quality, wm, fmt, raw_policy, suffix })
}

fn fold_move(frame: &Frame<'_>) {
    let shared = frame.shared;
    let state = &shared.transfers;
    let move_slot_t = &state.local.move_slot;
    let scanned_dir_t = &shared.folder_opening.memory.scanned_dir;
    let act_seq_t = &shared.act_seq;
    let shots_t = &shared.photos.shots;
    let undo_stack_t = &state.undo_stack;
    let file_history_t = &state.file_history;
    let move_claim_t = &state.local.move_claim;
    let moved = move_slot_t.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(moved) = moved {
        let seq = next_act_seq(act_seq_t);
        let record = moved.record(&scanned_dir_t.borrow(), seq, |folder, pairs| {
            // R44: the moved photos take their undo steps with them, as a delete's do, from the
            // list these indices address. So this comes before the reread that would drop them.
            let (on_screen, on_screen_ids) = shots_t.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
            shared.folder_opening.note_own_move(Path::new(folder), pairs);
            support::park_steps(&mut undo_stack_t.borrow_mut(), identity::FolderIx::of(folder), &on_screen_ids, &support::photos_in_pairs(&on_screen, pairs))
        });
        file_history_t.borrow_mut().push_move(record);
        move_claim_t.set(Some(seq));
    }
}

fn publish_export_progress(frame: &Frame<'_>) {
    publish_progress_card(frame.app, &frame.shared.transfers.progress);
}

/// The progress card (Export's, and Copy picks' on it) as the tick writes it from the progress state; its own function
/// so a test runs exactly what the tick runs (`progress_bars_tests.rs`).
pub(crate) fn publish_progress_card(app: &MainWindow, export_progress_t: &ExportProgress) {
    let running = export_progress_t.running.load(Ordering::Relaxed);
    let done = export_progress_t.done.load(Ordering::Relaxed) as i32;
    // The card appears: its bar stands at the photos done, at once; after that each count eases there, picture by
    // picture (`bar_ease.rs`).
    if running && !app.get_export_running() {
        crate::bar_ease::Bars::snap(app, crate::bar_ease::Which::Export, done as f32);
    }
    app.set_export_running(running);
    app.set_export_copying(export_progress_t.copying.load(Ordering::Relaxed)); // Copy picks on the card: no Cancel, no phase
    app.set_export_done(done);
    app.set_export_total(export_progress_t.total.load(Ordering::Relaxed) as i32);
    crate::bar_ease::Bars::to(app, crate::bar_ease::Which::Export, Instant::now(), done as f32);
    let export_status = export_progress_t.status();
    app.set_export_filename(export_status.filename.into());
    app.set_export_phase(i18n::tr(export_status.phase).into()); // language packs (round 2): the worker's English id, translated where shown
    app.set_export_stopping(export_progress_t.cancel.load(Ordering::Relaxed));
}

fn publish_history(frame: &Frame<'_>) {
    let app = frame.app;
    let shared = frame.shared;
    let state = &shared.transfers;
    let undo_stack_t = &state.undo_stack;
    let file_history_t = &state.file_history;
    let scanned_dir_t = &shared.folder_opening.memory.scanned_dir;
    let sel_busy_t = &state.busy;
    let notif_log_t = &shared.notices.log;
    let rim_targets_t = &state.rim_targets;
    let review_t = &shared.photos.review;
    let shots_t = &shared.photos.shots;
    let roll_tick = &shared.library.roll;
    // v0.8.184 (D1): publish the CULL-HISTORY pair for the four surfaces this round mounts —
    // both context menus' Undo/Redo rows and the Events header's pill pair. Same shape as
    // `can-recover` directly above, one line later, from the same two cells plus the stack.
    //
    // DERIVED PER TICK, DELIBERATELY, and the alternative is the one L44 names: the undo stack
    // has six writer families (push_undo, push_undo_bulk, push_undo_rot, both pop arms, the
    // folder-swap reset, rebase_only's prune) and an enumerated hook list is one new writer
    // away from a control that lies. Two `len()` reads and an `Option` peek cost nothing, and
    // the enablement can then never be staler than one frame.
    //
    // The predicate is `on_undo`'s OWN dispatch (L21/L26) — v0.8.184 mirrored its first branch;
    // v0.8.186 (U1) makes it literally the same call, `support::live_undo_arm`.
    //
    // ── v0.8.186 (U1/U2/U3/U4): ONE DERIVATION, FIVE PUBLISHES ──────────────────────────────
    //
    // The arm that Ctrl+Z would take decides all of it: whether the pill is lit, what the pill
    // SAYS ("Undo move" only when a move is the newest act), which events row wears the accent
    // rim, which wears the light one, and whether the PINNED last-action row is mounted at all.
    // Computing it once here is what makes those five agree by construction rather than by
    // five hand-kept mirrors (L44: one publisher). The pinned row and the accent rim are
    // mutually exclusive from the same number — the row is mounted exactly when no live events
    // row carries the target stamp, which is the owner's ask: a description of the last action
    // "for things that do not trigger a notification".
    'surfaces: {
        let st = undo_stack_t.borrow();
        let hist = file_history_t.borrow();
        let (arm, redo_armed) = support::cull_undo_armed(
            st.top_seq(),
            st.redo.len(),
            hist.delete_arm(&scanned_dir_t.borrow()),
            &scanned_dir_t.borrow(), // R2: the folder on screen gates both records
            hist.move_arm(&scanned_dir_t.borrow()),
        );
        // Delete round (commit 6): the newest thing to take back is a step on its way back with its
        // photo, so Ctrl+Z waits for that landing. For that moment (a job and a listing, 0.1 to 0.3 s
        // on a drive with a bin) everything stays as it is, rather than greying and relighting or
        // naming the step before: the pill is lit, and a click on it waits like the key does. A
        // row landing in that moment moves the rows under the rim, so it follows its stamp, as a
        // dismissed row's handler does (v0.8.186, finding 8).
        // Stage 5 (P5): the Library's newest act when it is newer than the arm (a marking action, or a delete or a move
        // of the Library's own: `library_top`, the answer `undo` takes), and its redo side; the controls, the label, the
        // rims and the pinned row follow the one line as `on_undo` / `on_redo` take it.
        let library_undo = library_top(library_marks::undo_top(), crate::library_file_ops::undo_top(), app.get_library_mounted())
            .filter(|l| arm.is_none_or(|a| l.seq() > a.seq()));
        let library_redo = library_marks::redo_top();
        let redo_armed = redo_armed || library_redo.is_some();
        if support::undo_waits_for_landing(arm, hist.newest_returning()) {
            let (target, redo_target) = rim_targets_t.get();
            let log = notif_log_t.borrow();
            app.set_undo_target_row(support::seq_row_index(log.iter().map(|e| e.seq), target));
            app.set_redo_target_row(support::seq_row_index(log.iter().map(|e| e.seq), redo_target));
            app.set_undo_target_line(crate::operation_notices::line_rim(&log, target, app.get_notif_open())); // R38
            break 'surfaces;
        }
        // v0.8.186 (fix wave, review finding 5): ENABLEMENT, not just armedness. The move arm
        // is the one whose handler can still refuse after it is armed (a live `sel_busy`), and
        // the atomic is the authority the tick re-derives everything else from
        // (the v0.8.120 O7 rule). The LABEL and the RIM stay on `arm` — a greyed pill still
        // says what it would undo, which is the honest state, not a blank. The Library's own
        // delete or move follows the same rule (`LibraryTop::control_enabled`): greyed while
        // another file operation runs, and while the act itself is still on its way.
        let op_busy = sel_busy_t.load(Ordering::Relaxed);
        app.set_can_cull_undo(library_undo.map_or_else(|| support::undo_control_enabled(arm, op_busy), |l| l.control_enabled(op_busy)));
        app.set_can_cull_redo(redo_armed);
        // THE LINKAGE ROWS. The model is rebuilt from `notif_log` newest-first, so its order is
        // this iteration's order — the index published here indexes the SAME list Slint is
        // rendering. Zero allocation: the match walks the log's own iterator. A delete or a move
        // of the Library's has its notice's row, which carries its stamp: the rim is on the row
        // whose Recover or Undo the key presses.
        let target = library_undo.map(LibraryTop::seq).or(arm.map(|a| a.seq()));
        let redo_target = match (st.redo_top_seq(), library_redo) {
            (Some(p), Some(l)) => Some(p.min(l)),
            (p, l) => p.or(l),
        };
        let log = notif_log_t.borrow();
        let undo_row = support::seq_row_index(log.iter().map(|e| e.seq), target);
        app.set_undo_target_row(undo_row);
        app.set_redo_target_row(support::seq_row_index(log.iter().map(|e| e.seq), redo_target));
        // R38: a fold of two or more deletes names none on its row, so Undo's rim is on its line while the
        // fold is open, and the pinned row names it while it's closed. Never both.
        let undo_line = crate::operation_notices::line_rim(&log, target, app.get_notif_open());
        app.set_undo_target_line(undo_line);
        let matched = if undo_line >= 0 { i32::MAX } else { undo_row }; // a line has it: as good as a row
        // v0.8.186 (fix wave, review finding 8): the two TARGET STAMPS, parked where the row
        // handlers can reach them. `notif-dismiss` and `notif-clear` rebuild the model
        // SYNCHRONOUSLY, so between that rebuild and this tick the published indices point into
        // a list that no longer exists — one frame of the accent rim on the WRONG row. Those
        // handlers re-run `seq_row_index` against the fresh log using these stamps, which is
        // exact rather than approximate: dismissing a row changes the LIST, never the HISTORY,
        // so the stamps they need are precisely the ones published here.
        rim_targets_t.set((target, redo_target));
        // THE TWO STRING PUBLISHES, BEHIND THE MEMO. Everything above is Cell/len reads; the
        // label and the sentence are not, so they are recomputed only when the history moves.
        // See `Local::history_text` for why the key is (target stamp, matched row).
        let mut memo = state.local.history_text.borrow_mut();
        if (memo.0, memo.1) != (target, matched) {
            memo.0 = target;
            memo.1 = matched;
            let label = library_undo.map_or_else(|| support::undo_pill_label(arm), LibraryTop::pill_label);
            if memo.2 != label {
                memo.2 = label.to_string();
                app.set_cull_undo_label(label.into());
            }
            // THE PINNED LAST-ACTION ROW (U4). Composed only when the act Ctrl+Z would reverse
            // has NO row of its own — a rating, a flag, a rotation and a grouped edit raise no
            // notification and rely on this row for their history feedback.
            // The sentence comes from the act plus the LIVE state of what it touched, because
            // the entry records what to RESTORE, not what happened. "" = nothing honest to say,
            // and "" is also what mounts nothing.
            let library_act = library_undo.filter(|l| matched < 0 && matches!(l, LibraryTop::Marks(_))).and_then(|_| library_marks::newest());
            let last_act = match arm {
                // Stage 5: the Library's action, in the reference's own words, from its first photo as the roll has it.
                _ if library_act.is_some() => library_act.as_ref().map_or_else(String::new, |act| {
                    let now = act.edits.first().and_then(|e| roll_tick.try_borrow().ok()?.photo_now(e.folder, &e.name));
                    now.map_or_else(String::new, |(subject, now)| library_marks::last_act_sentence(act, &subject, now))
                }),
                // The Library's own delete or move is the act Ctrl+Z reaches: its notice's row names it (the rim
                // above). With that row dismissed, or the act still on its way, nothing is pinned: never the older
                // act of the photo view's below, which this press does not take back.
                _ if matches!(library_undo, Some(LibraryTop::Files(_))) => String::new(),
                Some(support::UndoArm::Stack(_)) if matched < 0 => {
                    st.undo.last().map_or_else(String::new, |a| {
                        // A step names its photo by id: where that photo stands now is asked of
                        // the list on screen. A photo that is not there reads as no subject and
                        // unset values, which says nothing.
                        let place = |id: &identity::ShotId| review_t.position_of(*id).unwrap_or(usize::MAX);
                        let (idx, subject) = match &a.entry {
                            UndoEntry::Cull { id, .. } | UndoEntry::Rot { id, .. } => (
                                place(id),
                                shots_t
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .get(place(id))
                                    .map(|s| s.seq_stem())
                                    .unwrap_or_default(),
                            ),
                            // The grouped acts name a COUNT, not a photograph, so they need no
                            // subject — but they do need one target's live values to read the
                            // direction off, and the first edit is the op's own witness.
                            UndoEntry::Bulk { edits, .. } => {
                                (edits.first().map_or(usize::MAX, |(id, _, _)| place(id)), String::new())
                            }
                            // v1.0.0-rc (item 27): the grouped ROTATION is the same shape — a count,
                            // no subject — and its first turn is the op's own witness.
                            UndoEntry::BulkRot { turns } => {
                                (turns.first().map_or(usize::MAX, |(_, id, _)| place(id)), String::new())
                            }
                        };
                        support::last_act_sentence(
                            &a.entry,
                            &subject,
                            review_t.ratings().get(idx).copied().unwrap_or(0),
                            review_t.marks().get(idx).copied().unwrap_or(0),
                        )
                    })
                }
                // The two RECORD arms always raise a result row of their own; these cover the
                // case where the photographer dismissed or cleared it while the reversal lived.
                // R38: named with the pair's label (`shown_name`), and not "Deleted" for a photo sent to the bin.
                // A delete with no record has no arm, so every record here went to the bin.
                Some(support::UndoArm::Delete(s)) if matched < 0 => {
                    hist.delete_by_seq(s).map_or_else(String::new, |r| platform::pinned_sent_text(&r.shown_name()))
                }
                Some(support::UndoArm::Move(s)) if matched < 0 => hist.move_by_seq(s).map_or_else(
                    String::new,
                    |m| support::moved_to_rejected_text(m.pairs.len()),
                ),
                // Either nothing is reversible, or a live row already carries the act — and in
                // that second case the ACCENT RIM is on that row, which is the same cue in the
                // place it belongs. The two are mutually exclusive by construction.
                _ => String::new(),
            };
            if memo.3 != last_act {
                memo.3 = last_act;
                app.set_last_act_text(memo.3.as_str().into());
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn menu_undo_kind(frame: &Frame<'_>) -> crate::menubar_model::UndoKind {
    use crate::menubar_model as mm;
    let state = &frame.shared.transfers;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    let u = state.undo_stack.borrow();
    let hist = state.file_history.borrow();
    let arm = support::live_undo_arm(
        u.top_seq(),
        hist.delete_arm(&scanned_dir_t.borrow()),
        &scanned_dir_t.borrow(),
        hist.move_arm(&scanned_dir_t.borrow()),
    );
    // While the Library is shown, what ⌘Z does there: the key's own first step (`undo_step`), from the facts `undo` reads.
    if frame.app.get_library_mounted() {
        return mm::library_undo_kind(undo_step(
            frame.shared.delete_recover.take_out_stash.borrow().is_some(),
            library_top(library_marks::undo_top(), crate::library_file_ops::undo_top(), true),
            arm,
            hist.newest_returning(),
            library_open::marks_through_library(),
            u.undo.last().map(|act| &act.entry),
            true,
        ));
    }
    mm::undo_kind_for(arm, hist.nudge_seq().is_some())
}

#[cfg(test)]
#[path = "transfers_tests.rs"]
mod tests;

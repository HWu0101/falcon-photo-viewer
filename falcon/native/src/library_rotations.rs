//! APPLY ROTATIONS AND DISCARD ROTATIONS OVER THE LIBRARY, AND THE CLOSE'S LIBRARY PART (the brief LTURN, sections 6
//! to 8; the owner's decisions of 15 November 2026: unapplied turns "in every folder", one notice with the count when
//! saves fail, "wait, with close anyway"). THE REFERENCE is the photo view on one folder (`rotation_controls.rs`: its
//! Review panel's two Rotations buttons, its question, its run, its result line; `settings_quit.rs`: its close
//! reminder). The backend is `library_saving::rotations` (the count, `prepare`; the run, `RotationPlan::run`; the job,
//! `RotationJob`); this file owns the job on the window thread. Nothing here draws.
//!
//! - **The buttons** (`main_window.slint`, the panel's `buttons` over the Library): lit from the Library's Rotated
//!   count (`lib-count-rotated`), greyed while a file operation runs (`sel-busy`: a Library job holds the photo view's
//!   busy flag), faded while the count waits ([`frame`] writes `lib-rotations-wait` from `RollView::rotations_wait`).
//! - **The question** ([`ask`], the panel's `library-rotations-ask`): a press counts off the window thread (`prepare`
//!   over the roll's shown publication, `RollView::file_scope`); the tick takes the count ([`frame`]) and asks kind 5
//!   (Apply), kind 12 (review when Auto-orient is off) or kind 4 (Discard) through the dialog's one door, the count TOLD
//!   (`confirm_dialog::State::tell_library_rotations`: the photos, the folders holding them and, for Apply, the plan's
//!   online-only total in `cloud_download_notice`'s words). Nothing is asked while the walk is not finished or a folder
//!   waits for its review data to be read again, as the photo view's Apply asks nothing while its folder waits; a folder
//!   whose review data cannot be read is left out of the plan.
//! - **The run** ([`answered`], `library-rotations-answer`, from the dialog's one dispatcher when the Library asked):
//!   the file operations' start (`transfers::begin`: the ONE busy flag the close, the quit and the save sequence read,
//!   refused while another file operation runs, so a Library Apply and the photo view's Apply never run together; risks
//!   R2, R10), then `RotationPlan::run` with the quit latch (`transfers.cancel`). Apply also greys the sort rows
//!   (`applying_rotations`, as the photo view's Apply) and says the photo view's "Applying rotations…". A refusal because
//!   the roll's list changed (risk R6) counts again and asks again with the new numbers: the cloud agreement needs a
//!   fresh count.
//! - **The result** ([`frame`] polls the job on its owner thread; [`finished`]): the photo view's copy of the turns the
//!   job changed and, for Apply, its rebase (`RotationResult::rebase_photo_view`, risk R8), before its next draw and
//!   also while it is parked behind the roll; the roll's thumbnails of each photo written or needing inspection; for
//!   Apply the photo view's result line (`support::rotation_apply_line`) through the same result channel
//!   (`transfers.result`). Saves that fail enter the Library's one notice with the count (LQ13 B, `library_notices.rs`),
//!   as every Library save does. Discard says nothing and is not undone, as the photo view's.
//! - **Quitting** ([`finish_for_quit`], from the save sequence's file-operation step): the job is cancelled and
//!   finished (`cancel_and_finish`, risk R1), and its partial result handled as any result.
//! - **The close's Library part** ([`close_part`], from `settings_quit.rs`): no roll session, no part (risk R4); a known
//!   count, whatever its state (a folder whose review data cannot be read adds nothing: risk R5); still counting: the
//!   close waits on the tick ([`frame`]) at most a second, never blocking the window thread, then decides on what is
//!   known.
use crate::library_files::SubmitError;
use crate::library_saving::rotations::{self, Action, FolderIssue, RotationJob, RotationPlan, RotationResult};
use crate::*;
use std::sync::mpsc;

pub(crate) mod review;

/// How long a close waits for a Library count still being worked out.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// The Library's question, its job and its close wait (kept in `rotation_controls::State`).
#[derive(Default)]
pub(crate) struct State {
    /// A press whose count waits for the roll's shown listing to be its newest (`prepare` refused it as changed): Apply
    /// (true) or Discard.
    wanted: Cell<Option<bool>>,
    /// The count asked by a press, arriving off the window thread, and what it is for (Apply: true).
    counting: RefCell<Option<(mpsc::Receiver<RotationPlan>, bool, bool)>>,
    /// Apply with Auto-orient off, shared by both views.
    review: review::State,
    /// The counted plan the open question is about, and what it asked (Apply: true).
    asked: RefCell<Option<(RotationPlan, bool)>>,
    /// The running job and the flags it holds up.
    running: RefCell<Option<Running>>,
    /// A close waiting for the Library's count, until this instant.
    close_wait: Cell<Option<Instant>>,
    /// The wait is over: the close it asks again decides on what is known.
    close_decide: Cell<bool>,
}

/// A running Library job: Apply or Discard, and the flags it holds up until it is dropped (the busy flag and, for
/// Apply, the sort rows' switch).
struct Running {
    job: RotationJob,
    apply: bool,
    _busy: support::FlagGuard,
    _applying: Option<support::FlagGuard>,
}

/// WHAT THE LIBRARY'S APPLY AND DISCARD READ AND WRITE OF THE WINDOW: the app's own pieces ([`with_window`], from the
/// window's shared state), or a row's.
pub(crate) struct Window<'a> {
    pub(crate) app: &'a MainWindow,
    pub(crate) state: &'a State,
    pub(crate) confirm: &'a confirm_dialog::State,
    pub(crate) roll: &'a RefCell<roll_view::RollView>,
    /// The ONE busy flag of the file operations and the quit latch (`transfers`).
    pub(crate) busy: &'a Arc<AtomicBool>,
    pub(crate) cancel: &'a Arc<AtomicBool>,
    /// The sort rows' switch (`rotation_controls::State::applying_rotations`).
    pub(crate) applying: &'a Arc<AtomicBool>,
    /// The file operations' result channel (`transfers.result`).
    pub(crate) result: &'a Mutex<Option<support::OpResult>>,
    /// The file operations' start once their write gate allowed them (`transfers::begin`).
    pub(crate) begin: &'a dyn Fn(Option<&str>) -> bool,
    /// The app's short notification (`show_transient_toast`).
    pub(crate) say: &'a dyn Fn(&str),
    /// The photo view: its turn state, its list, its metadata, its history and its pixel invalidator.
    pub(crate) rot: &'a RotState,
    pub(crate) shots: &'a Mutex<identity::LiveList>,
    pub(crate) meta: &'a meta::PerShotMeta,
    pub(crate) history: &'a RefCell<support::UndoRedo>,
    pub(crate) invalidate: &'a dyn Fn(usize),
    /// Its panels follow a change of turns (the EXIF panel rebuilt, the Review panel's badges and counts).
    pub(crate) touched: &'a dyn Fn(),
    /// Whether a file is still only in the cloud, for the count's cloud line (the platform's placeholder check).
    pub(crate) cloud: &'a rotations::CloudCheck,
}

thread_local! {
    /// The platform's placeholder check, once for the window thread.
    static CLOUD_CHECK: rotations::CloudCheck = Arc::new(falcon_decode::file_is_cloud_placeholder);
}

/// The app's [`Window`], for the length of `act`.
fn with_window<R>(app: &MainWindow, shared: &Shared, act: impl FnOnce(&Window<'_>) -> R) -> R {
    let aw = app.as_weak();
    let begin = |msg: Option<&str>| transfers::begin(&aw, shared, msg);
    let say = |text: &str| show_transient_toast(app, &shared.notices.toast_counts_unread, &shared.notices.toast_left, text, 10_000);
    let touched = || {
        shared.photos.meta.exif_built.set(None);
        shared.photo_marks.commands.note_rotation_change();
    };
    act(&Window {
        app,
        state: &shared.rotation.library,
        confirm: &shared.confirm_dialog,
        roll: &shared.library.roll,
        busy: &shared.transfers.busy,
        cancel: &shared.transfers.cancel,
        applying: &shared.rotation.applying_rotations,
        result: &shared.transfers.result,
        begin: &begin,
        say: &say,
        rot: &shared.photos.rot,
        shots: &shared.photos.shots,
        meta: &shared.photos.meta,
        history: &shared.transfers.undo_stack,
        invalidate: shared.rotation.invalidator(),
        touched: &touched,
        cloud: &CLOUD_CHECK.with(Arc::clone),
    })
}

/// The panel's two callbacks over the Library (once, where the window is wired).
pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_rotation_review_answer(move |yes| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| review::answer(w, yes));
        }
    });
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_rotations_ask(move |apply| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| ask(w, apply));
        }
    });
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_rotations_answer(move |apply| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| answered(w, apply));
        }
    });
}

/// A press on Apply rotations (`apply`) or Discard rotations over the Library: the count starts.
pub(crate) fn ask(w: &Window<'_>, apply: bool) {
    // The buttons' own gates, asked again at the press (a press can be one frame behind what they show).
    if w.app.get_modal_open() || w.busy.load(Ordering::SeqCst) || w.state.running.borrow().is_some() {
        return;
    }
    w.state.review.cancel();
    w.state.wanted.set((!count(w, apply)).then_some(apply));
}

pub(crate) fn review_folder(app: &MainWindow, shared: &Shared) {
    with_window(app, shared, review::folder);
}

/// Starts the count for a question. False: the roll's shown listing is not its newest yet (asked again on the tick).
fn count(w: &Window<'_>, apply: bool) -> bool {
    let Some(scope) = w.roll.try_borrow().ok().and_then(|view| view.file_scope()) else { return true };
    let Some(saving) = library_persistence::sessions() else { return true };
    let counted = rotations::prepare_with(&saving.borrow(), scope, w.cloud.clone());
    match counted {
        Ok(rx) => {
            *w.state.counting.borrow_mut() = Some((rx, apply, w.rot.auto.get()));
            true
        }
        Err(SubmitError::ListChanged { .. }) => false,
        Err(_) => true,
    }
}

/// The counted plan: the question, unless the walk is not finished, a folder waits (the button fades meanwhile) or
/// nothing is left to apply or discard.
fn question(w: &Window<'_>, plan: RotationPlan, apply: bool) {
    let waits = plan.progress != roll_model::Progress::Finished
        || plan.issues.values().any(|issue| matches!(issue, FolderIssue::Waiting | FolderIssue::Listing(library_record::FolderState::InProgress)));
    let (photos, online, folders) = plan.folders()
        .fold((0usize, 0usize, 0usize), |(p, o, f), (_, n)| (p + n.photos, o + n.online_only, f + usize::from(n.photos > 0)));
    if waits || photos == 0 || w.app.get_modal_open() {
        return;
    }
    if apply && !w.rot.auto.get() {
        review::library(w, plan);
        return;
    }
    let cloud = if apply { review_selection::cloud_download_notice(online) } else { String::new() };
    if online > 0 && apply {
        log_event(&format!("library rotation apply: {online} cloud-only file(s) would be downloaded — asking"));
    }
    w.confirm.tell_library_rotations(count_i32(photos), count_i32(folders), cloud);
    *w.state.asked.borrow_mut() = Some((plan, apply));
    let kind = if apply { confirm_dialog::ConfirmKind::ApplyRotations } else { confirm_dialog::ConfirmKind::DiscardRotations };
    confirm_dialog::ask(w.app, w.confirm, kind);
}

fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The person agreed (the dialog's one dispatcher, `library-rotations-answer`): the run starts over the plan the
/// question counted.
pub(crate) fn answered(w: &Window<'_>, apply: bool) {
    if apply && w.app.get_confirm_kind() != confirm_dialog::ConfirmKind::ApplyRotations as i32 { return; }
    let asked = w.state.asked.borrow_mut().take();
    let (Some((plan, asked)), Some(saving)) = (asked, library_persistence::sessions()) else {
        w.app.set_confirm_kind(0);
        return;
    };
    if asked != apply || (apply && !w.rot.auto.get()) {
        w.app.set_confirm_kind(0);
        return;
    }
    // The file operations' start: the one busy flag (refused while another operation runs), the quit latch lowered,
    // the dialog closed.
    if !(w.begin)(None) {
        w.app.set_confirm_kind(0);
        return;
    }
    let busy = support::FlagGuard(w.busy.clone());
    let action = if apply { Action::Apply { download_counted: true } } else { Action::Discard };
    let started = plan.run(&saving, action, w.cancel.clone());
    match started {
        Ok(job) => {
            let applying = apply.then(|| {
                w.applying.store(true, Ordering::SeqCst);
                w.app.set_applying_rotations(true);
                support::FlagGuard(w.applying.clone())
            });
            if apply {
                (w.say)(i18n::tr("Applying rotations…"));
            }
            log_event(&format!("library rotation {}: started", if apply { "apply" } else { "discard" }));
            *w.state.running.borrow_mut() = Some(Running { job, apply, _busy: busy, _applying: applying });
        }
        Err(SubmitError::ListChanged { .. }) => {
            drop(busy);
            log_event("library rotations: the roll's list changed since the count — counting again");
            w.state.wanted.set((!count(w, apply)).then_some(apply));
        }
        Err(_) => drop(busy),
    }
}

/// The frame pipeline's step (after the photo view's own Apply drain).
pub(crate) fn frame(frame: &Frame<'_>) {
    with_window(frame.app, frame.shared, step);
}

/// One tick: a waiting count, the question, the job's result, the buttons' fade and a close waiting for the
/// Library's count.
pub(crate) fn step(w: &Window<'_>) {
    let state = w.state;
    review::step(w);
    if let Some(apply) = state.wanted.get() {
        if !w.app.get_library_mounted() || count(w, apply) {
            state.wanted.set(None);
        }
    }
    let arrived = state.counting.borrow().as_ref().map(|(rx, apply, auto)| (rx.try_recv(), *apply, *auto));
    if let Some((got, apply, auto)) = arrived {
        match got {
            Ok(plan) => {
                state.counting.borrow_mut().take();
                if !apply || auto == w.rot.auto.get() {
                    question(w, plan, apply);
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                state.counting.borrow_mut().take();
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    let result = state.running.borrow_mut().as_mut().and_then(|running| running.job.poll().map(|r| (r, running.apply)));
    if let Some((result, apply)) = result {
        let running = state.running.borrow_mut().take();
        finished(w, &result, apply);
        drop(running); // the busy flag and the sort rows' switch come down after the result line is written
    }
    let wait = w.roll.try_borrow().is_ok_and(|view| panel_wait(w.app, &view));
    if w.app.get_lib_rotations_wait() != wait {
        w.app.set_lib_rotations_wait(wait);
    }
    if let Some(until) = state.close_wait.get() {
        if close_count(w.roll) != LibraryClose::Checking || Instant::now() >= until {
            state.close_wait.set(None);
            state.close_decide.set(true);
            w.app.invoke_close_requested();
        }
    }
}

/// Whether the buttons fade (`lib-rotations-wait`): the Review panel is open over the Library and the roll waits
/// (`RollView::rotations_wait`). What the open panel waits on is not work ahead: while its count is still counting, the
/// reads it waits on are read as awaited (`RollView::await_count`), so hands on the app do not narrow them.
pub(crate) fn panel_wait(app: &MainWindow, view: &roll_view::RollView) -> bool {
    let panel_open = app.get_library_mounted() && app.get_sel_open();
    view.await_count(panel_open);
    panel_open && view.rotations_wait()
}

/// A job's result (also a partial one, at quit): the photo view's copy and rebase, the roll's thumbnails, and for Apply
/// the result line. The manager is not borrowed here (`poll` and `cancel_and_finish` release it, risk R9).
fn finished(w: &Window<'_>, result: &RotationResult, apply: bool) {
    // The photo view on a list of several folders: each photo's display turn from the journal NOW, set before its
    // pictures are invalidated (risk R7). A list of one folder took its folder back with the turns inside the job's last
    // drain (`library_persistence::return_released_photo`).
    if !result.completed.is_empty() {
        if let Some(saving) = library_persistence::sessions() {
            let now: Vec<_> = {
                let saving = saving.borrow();
                result.completed.iter()
                    .filter_map(|(key, _)| Some((key.folder, key.name.to_string(), saving.turn_of(key.folder, &key.name)?)))
                    .collect()
            };
            roll_view::show_turn_values(&now);
        }
    }
    let (shots, index) = w.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
    if apply {
        // The written base, the source metadata and the ordinary history, before the photo view's next draw or action.
        result.rebase_photo_view(&shots, &index, w.rot, w.meta, w.history, |place| (w.invalidate)(place));
    } else {
        // Discard writes no file: each discarded photo's pictures in the photo view, at the turn it shows now.
        for place in places_of(&shots, &index, &result.completed) {
            (w.invalidate)(place);
        }
    }
    if !result.completed.is_empty() {
        (w.touched)();
    }
    if !apply {
        log_event(&format!("library rotation discard: {} photo(s)", result.completed.len()));
        return;
    }
    // The roll's thumbnail of each photo written, and of each needing inspection, read again from its file.
    if let Ok(mut view) = w.roll.try_borrow_mut() {
        for key in result.completed.iter().map(|(key, _)| key).chain(&result.needs_inspection) {
            view.changed_thumbnail(key.folder, &key.name, None);
        }
    }
    let failed: Vec<String> = result.failed.iter().chain(&result.needs_inspection).map(|key| key.name.to_string()).collect();
    let cloud_now = result.skipped_cloud.iter().map(|(_, files)| files).sum();
    let line = support::rotation_apply_line(result.completed.len(), &failed, cloud_now);
    log_event(&format!("library rotation apply: {} written, {} failed, cancelled {}", result.completed.len(), failed.len(), result.cancelled));
    *w.result.lock().unwrap_or_else(|e| e.into_inner()) = Some((line, OpSeverity::from_err(!failed.is_empty()), -1, None));
}

/// The places in the photo view's list of the photos `keys` name (one pass over the list).
fn places_of(shots: &[Shot], index: &identity::ShotIndex, keys: &[(identity::ReviewKey, Option<u8>)]) -> Vec<usize> {
    if keys.is_empty() {
        return Vec::new();
    }
    let named: HashSet<(identity::FolderIx, &str)> = keys.iter().map(|(key, _)| (key.folder, key.name.as_ref())).collect();
    shots.iter().enumerate()
        .filter(|(place, shot)| index.folder_at(*place).is_some_and(|folder| named.contains(&(folder, shot.name.as_str()))))
        .map(|(place, _)| place)
        .collect()
}

/// The save sequence's file-operation step (risk R1, LQ14 A): a running Library job is cancelled after the photo in
/// flight and finished, and its partial result handled as any result; then its busy flag comes down.
pub(crate) fn finish_for_quit(app: &MainWindow, shared: &Shared) {
    with_window(app, shared, finish_job);
}

/// [`finish_for_quit`] on a [`Window`].
pub(crate) fn finish_job(w: &Window<'_>) {
    let Some(running) = w.state.running.borrow_mut().take() else { return };
    let Running { job, apply, _busy, _applying } = running;
    log_event("shutdown: finishing the Library's rotation job (it stops after the photo in flight)");
    if let Some(result) = job.cancel_and_finish() {
        finished(w, &result, apply);
    }
}

/// The Library's part in a close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryClose {
    /// No roll session: the Library has no part (risk R4).
    Absent,
    /// Count work is queued or the worker is busy.
    Checking,
    /// The photos with turns not applied, in every folder of the roll, as far as they are known, and how many folders
    /// hold them.
    Known { photos: usize, folders: usize },
}

/// The Library's part in a close, as the roll's newest count says it.
pub(crate) fn close_count(roll: &RefCell<roll_view::RollView>) -> LibraryClose {
    let Ok(view) = roll.try_borrow() else { return LibraryClose::Checking };
    match view.close_rotations() {
        None => LibraryClose::Absent,
        Some(roll_model::CloseRotations::Checking) => LibraryClose::Checking,
        Some(roll_model::CloseRotations::Counted { pending_photos, .. }) => LibraryClose::Known {
            photos: pending_photos,
            folders: view.close_rotation_folders().unwrap_or(usize::from(pending_photos > 0)),
        },
    }
}

/// What the close reads of the Library (`settings_quit.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClosePart {
    /// The Library's count is known: its photos and the folders holding them.
    Known { photos: usize, folders: usize },
    /// No roll session, or still counting after the wait.
    Unknown,
}

/// The Library's part for the close being decided: `None` = wait (the tick asks the close again when the count is
/// known, or after a second); a second close during the wait decides at once.
pub(crate) fn close_part(state: &State, roll: &RefCell<roll_view::RollView>) -> Option<ClosePart> {
    let decide = state.close_decide.replace(false) | state.close_wait.take().is_some();
    let part = close_decision(close_count(roll), decide);
    if part.is_none() {
        state.close_wait.set(Some(Instant::now() + CLOSE_WAIT));
    }
    part
}

/// What a close reads of the Library's part: `None` = wait for a count still being worked out, unless the wait is over
/// (`decide`), when nothing is known of it.
pub(crate) fn close_decision(count: LibraryClose, decide: bool) -> Option<ClosePart> {
    match count {
        LibraryClose::Absent => Some(ClosePart::Unknown),
        LibraryClose::Known { photos, folders } => Some(ClosePart::Known { photos, folders }),
        LibraryClose::Checking if decide => Some(ClosePart::Unknown),
        LibraryClose::Checking => None,
    }
}

#[cfg(test)]
impl State {
    /// A close waiting for the Library's count until `until` (what `close_part` arms on `Checking`).
    pub(crate) fn wait_until(&self, until: Instant) {
        self.close_wait.set(Some(until));
    }
}

/// Whether the open folder lies outside the Library's roll (its turns are then not in the Library's count, risk R3).
pub(crate) fn outside_the_library(roll: &RefCell<roll_view::RollView>, folder: identity::FolderIx) -> bool {
    roll.try_borrow().map_or(true, |view| view.locate(folder).is_none())
}

/// The close reminder's one count of photos, and of the folders holding them (risk R3): the Library's known count, the
/// open folder's own turns added only when its folder is outside the Library's roll (inside it, the Library's index
/// already holds them, so the larger of the two is the count, and the open folder is one of the Library's); unknown,
/// the open folder's alone. `open`: the open folder's turns that need the reminder (its folder counts as one when they
/// are counted).
pub(crate) fn reminder_count(part: ClosePart, open: usize, outside: bool) -> (usize, usize) {
    let here = usize::from(open > 0);
    match part {
        ClosePart::Known { photos, folders } if outside => (photos + open, folders + here),
        ClosePart::Known { photos, folders } => (photos.max(open), folders.max(here)),
        ClosePart::Unknown => (open, here),
    }
}


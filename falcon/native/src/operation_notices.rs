//! The window's events list, notification and transient toasts, and corner reveal countdowns.
//! `wire` registers the panel and toast callbacks. `frame` folds events and drives reveal at two
//! separate points in the timer.
//!
//! Readable by others: `pending` is the UI-thread intake, `log` and `model` support operation rows,
//! and `toast_counts_unread` / `toast_left` feed the existing toast publishers. The timer reads
//! `chip_left`, `raw_left` and `info_left` for its cadence. The toast publishers and model rebuild
//! keep their existing per-cell interface. Cull edits arm through `Shared::arm_cull_reveal`, the
//! info key uses `Shared::apply_info_key`, and folder opening calls `State::expire_restore_toast`.
//! `State::push_pending` queues the close notice.

use crate::*;

/// Requests for a notification from outside this file, taken at the top of each tick's fold ([`present`]). Payloads
/// remain native paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoticeRequest {
    /// A drive or card holding the open Library's folder was disconnected (`roll_view`, one per departure).
    VolumeDeparted(std::path::PathBuf),
}

/// What a drive's disconnection says; `{root}` is the drive as the title bar's folder row names it ([`drive_name`]).
/// FIRST IDEA of the main session (30 November 2026), not the owner's words. Plain text, not translated.
const DRIVE_GONE_WORDS: &str = "Drive disconnected: {root}";

/// The drive at `root` as the title bar's folder row names it (`title_row::crumbs`: "E:" for `E:\`, the mount's own
/// name for a card on the Mac, `/Volumes/CARD` → "CARD"); the path as written when it has no name (`/`). No volume
/// label is read.
fn drive_name(root: &std::path::Path) -> String {
    crate::title_row::crumbs(root, None).pop().map_or_else(|| root.display().to_string(), |c| c.text)
}

/// Each request as the notification it shows, in order: a drive's disconnection is one ordinary logged notification,
/// a card and a row in the bell's list, information (the owner, 30 November 2026: "a notification should be sufficient
/// to remind the user"). Nothing follows when the drive returns. Pure: testable without a window.
pub(crate) fn present(requests: Vec<NoticeRequest>, now: Instant) -> Vec<NotifEntry> {
    requests
        .into_iter()
        .map(|request| match request {
            NoticeRequest::VolumeDeparted(root) => NotifEntry::info(DRIVE_GONE_WORDS.replace("{root}", &drive_name(&root)), now),
        })
        .collect()
}

pub(crate) fn compare_photo_removed(shot: &falcon_decode::Shot, now: Instant) -> NotifEntry {
    let name = support::photo_subject(shot);
    NotifEntry::info(tr_format!("{name} is removed by another program", name = name), now)
}

pub(crate) struct State {
    pub(crate) requests: RefCell<Vec<NoticeRequest>>,
    pub(crate) pending: Rc<RefCell<Vec<NotifEntry>>>,
    pub(crate) log: Rc<RefCell<VecDeque<NotifEntry>>>,
    pub(crate) model: Rc<slint::VecModel<NotifRow>>,
    pub(crate) toast_counts_unread: Rc<Cell<bool>>,
    pub(crate) toast_left: Rc<Cell<i32>>,
    pub(crate) chip_left: Rc<Cell<i32>>,
    pub(crate) raw_left: Rc<Cell<i32>>,
    pub(crate) info_left: Rc<Cell<i32>>,
    toast_jump_dir: Rc<RefCell<String>>,
    notif_unread: Rc<Cell<i32>>,
    local: Local,
}

struct Local {
    toast_prev: Rc<Cell<Option<Instant>>>,
    notif_refresh: Rc<Cell<u32>>,
}

impl State {
    pub(crate) fn new() -> Self {
        // Unified events / notifications centre (top-right bell). `notif_pending` is the UI-thread intake
        // (ratings save, op progress, watermark guard); worker op-results still arrive via `sel_status_slot`.
        // `step_notifs` folds both into `notif_log` (bounded), the toast, and the unread badge each tick.
        let notif_log: Rc<RefCell<VecDeque<NotifEntry>>> = Rc::new(RefCell::new(VecDeque::new()));
        let notif_pending: Rc<RefCell<Vec<NotifEntry>>> = Rc::new(RefCell::new(Vec::new()));
        // v0.8.120 (design-sweep Y43): is the toast currently on screen a LOGGED event (so its × may
        // decrement the unread badge) or a transient one (so it must not)? See `show_transient_toast`.
        let toast_counts_unread: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        // v0.8.120 (design-sweep O6): the folder the LIVE toast's Resume belongs to — the transient half
        // of the folder-identity rule (the persisted row is re-decided on every model rebuild).
        let toast_jump_dir: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let notif_unread = Rc::new(Cell::new(0i32));
        let toast_left = Rc::new(Cell::new(0i32)); // v0.8.155 (D2): MILLISECONDS remaining, not ticks
        // v0.8.155 (D2, owner ruling 2): the previous tick's Instant — `step_notifs` spends the real
        // delta against `toast_left`, so the linger is 10 s of wall clock whether the app is running
        // the 62.5 Hz active clock or the 8 Hz idle one (and this wave puts a lingering toast on the
        // latter). Lives here, beside the counter it is paired with.
        let toast_prev: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        // v0.8.33 (M8): immersive reveal-linger countdowns (frames; mirror `toast_left`). Re-armed by a
        // cull mutation (chip, in the on_set_rating / set_mark_bit callbacks), by a bottom-corner peek,
        // or by hovering the revealed RAW panel; `step_immersive_reveal` ticks them down + drives the
        // `chip-revealed` / `raw-revealed` bools the UI crossfades from. One linger value, live-tuned.
        let chip_left = Rc::new(Cell::new(0i32));
        let raw_left = Rc::new(Cell::new(0i32));
        // v0.8.92 (L25): the third reveal countdown — the FULLY-OFF info panel's bottom-right corner
        // stub in NORMAL (non-immersive) view. Armed by the same corner zone flag the cull chip reads
        // (mutually exclusive contexts) or by hovering the revealed stub; same linger + fade grammar.
        let info_left = Rc::new(Cell::new(0i32));
        let notif_refresh = Rc::new(Cell::new(0u32)); // paces the "relative time" refresh while the panel is open
        let notif_model = Rc::new(slint::VecModel::<NotifRow>::default());
        Self {
            requests: RefCell::default(),
            pending: notif_pending,
            log: notif_log,
            model: notif_model,
            toast_counts_unread,
            toast_left,
            chip_left,
            raw_left,
            info_left,
            toast_jump_dir,
            notif_unread,
            local: Local { toast_prev, notif_refresh },
        }
    }

    pub(crate) fn push_pending(&self, entry: impl FnOnce() -> NotifEntry) {
        self.pending.borrow_mut().push(entry());
    }

    pub(crate) fn expire_restore_toast(&self) {
        self.toast_left.set(0);
    }
}

impl Shared {
    pub(crate) fn arm_cull_reveal(&self, app: &MainWindow) {
        self.notices.chip_left.set(reveal_arm(app));
    }

    pub(crate) fn apply_info_key(&self, app: &MainWindow, panel_min_seen: &Cell<(bool, bool, i32)>) {
        apply_info_key(app, &self.notices.info_left, panel_min_seen);
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // ── events centre: bell open/close, clear, dismiss-toast ──
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_toggle_notif(move || {
            let _t = crate::late_frames::callback("events_open");
            let log_tn = &shared.notices.log;
            let unread_tn = &shared.notices.notif_unread;
            let model_tn = &shared.notices.model;
            let dir_tn = &shared.folder_opening.memory.scanned_dir; // v0.8.120 (O6): the panel opens onto the LIVE folder (v0.8.121/F20: the SCAN domain's answer)

            if let Some(a) = awz.upgrade() {
                let opening = !a.get_notif_open();
                a.set_notif_open(opening);
                if opening {
                    unread_tn.set(0);
                    a.set_notif_unread(0);
                    a.set_toast_show(false); // the open panel supersedes the transient toast
                    a.set_toast_more(0); // D1: chain ended → clear the "+N" superseded counter
                    let _ = support::clear_bulk_ask(&a); // v0.8.131 (F-P5): superseding the card is a No
                    collapse_folds(&mut log_tn.borrow_mut()); // R34: all collapse on a panel open
                    rebuild_notif_model(model_tn, &log_tn.borrow(), Instant::now(), &dir_tn.borrow()); // refresh relative times + re-scope each row's Resume (O6)
                }
            }
        });
    }
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_notif_clear(move || {
            let log_nc = &shared.notices.log;
            let unread_nc = &shared.notices.notif_unread;
            let model_nc = &shared.notices.model;

            log_nc.borrow_mut().clear();
            unread_nc.set(0);
            model_nc.set_vec(Vec::new());
            if let Some(a) = awz.upgrade() {
                // v0.8.186 (fix wave, finding 8): the model just emptied SYNCHRONOUSLY, so the rim
                // indices this tick published now point at rows that are gone. −1 both, here,
                // rather than one frame late — and the pinned last-action row takes over next tick,
                // which is the correct answer: the act is still reversible, it just lost its row.
                a.set_undo_target_row(-1);
                a.set_redo_target_row(-1);
                a.set_undo_target_line(-1); // R38: and no fold is left to carry a line's
                a.set_notif_unread(0);
                a.set_toast_show(false);
                a.set_toast_more(0); // D1: chain ended → clear the "+N" superseded counter
                let _ = support::clear_bulk_ask(&a); // v0.8.131 (F-P5): clearing the centre is a No
            }
        });
    }
    {
        // Delete round (R34): a fold's arrow, and "Show {n} more" under its lines, by the fold's own id. The
        // rows are rebuilt at once, and the rim on a line follows next tick (`line_rim`).
        let fold = shared.clone();
        app.on_notif_fold(move |id| {
            let _t = crate::late_frames::callback("events_fold");
            let (log_nf, model_nf, dir_nf) = (&fold.notices.log, &fold.notices.model, &fold.folder_opening.memory.scanned_dir);

            if toggle_fold(&mut log_nf.borrow_mut(), id as u64) {
                rebuild_notif_model(model_nf, &log_nf.borrow(), Instant::now(), &dir_nf.borrow());
            }
        });
        let fold_more = shared.clone();
        app.on_notif_fold_more(move |id| {
            let _t = crate::late_frames::callback("events_fold_more");
            let (log_nm, model_nm, dir_nm) = (&fold_more.notices.log, &fold_more.notices.model, &fold_more.folder_opening.memory.scanned_dir);

            if show_more_lines(&mut log_nm.borrow_mut(), id as u64) {
                rebuild_notif_model(model_nm, &log_nm.borrow(), Instant::now(), &dir_nm.borrow());
            }
        });
    }
    {
        // × on one event row → drop that entry. The model mirrors the log 1:1 (newest first), so the
        // row index maps straight to the log index.
        let shared = shared.clone();
        let awz_nd = app.as_weak();
        app.on_notif_dismiss(move |i| {
            let log_nd = &shared.notices.log;
            let model_nd = &shared.notices.model;
            let dir_nd = &shared.folder_opening.memory.scanned_dir; // v0.8.120 (O6); v0.8.121 (F20): the scan domain's folder
            let rim_nd = &shared.transfers.rim_targets; // v0.8.186 (fix wave, finding 8)

            let idx = i as usize;
            {
                let mut log = log_nd.borrow_mut();
                if idx >= log.len() {
                    return;
                }
                log.remove(idx);
            }
            rebuild_notif_model(model_nd, &log_nd.borrow(), std::time::Instant::now(), &dir_nd.borrow());
            // v0.8.186 (fix wave, finding 8): the rebuild above is SYNCHRONOUS and every row below
            // the dismissed one just shifted up by one, so the indices published last tick now name
            // the wrong rows — the accent rim would sit on a neighbour until the next frame. The
            // stamps do not move (a dismissal changes the list, not the history), so re-running the
            // SAME derivation against the fresh log is exact, and the rim never blinks.
            if let Some(a) = awz_nd.upgrade() {
                let (target, redo_target) = rim_nd.get();
                let log = log_nd.borrow();
                a.set_undo_target_row(support::seq_row_index(log.iter().map(|e| e.seq), target));
                a.set_redo_target_row(support::seq_row_index(log.iter().map(|e| e.seq), redo_target));
            }
        });
    }
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_dismiss_toast(move || {
            let tl_dt = &shared.notices.toast_left;
            let unread_dt = &shared.notices.notif_unread;
            let tcu_dt = &shared.notices.toast_counts_unread;

            tl_dt.set(0);
            // Clicking × ACKNOWLEDGES this notification → drop it from the unread count so the bell
            // doesn't stay yellow for something the user already saw + dismissed (user request). An
            // auto-timeout does NOT decrement — an ignored toast stays unread until the panel is opened.
            // v0.8.120 (design-sweep Y43): …and only when the dismissed toast IS a counted event.
            // Seven sites raise a toast without pushing a NotifEntry (transfers::try_start's "…in progress", the
            // delete/recover refusals), so they never incremented `unread` — yet dismissing one
            // decremented it, and the bell could go grey while an unread warning still sat in the
            // log: a status indicator claiming there is nothing new. `show_transient_toast` clears
            // the flag; step_notifs sets it when it raises a logged entry.
            let counted = tcu_dt.replace(false);
            let u = if counted { (unread_dt.get() - 1).max(0) } else { unread_dt.get() };
            unread_dt.set(u);
            if let Some(a) = awz.upgrade() {
                a.set_toast_show(false);
                a.set_notif_unread(u);
                a.set_toast_more(0); // D1: chain ended → clear the "+N" superseded counter
                let _ = support::clear_bulk_ask(&a); // v0.8.131 (F-P5): the × is a No — flag AND subject
            }
        });
    }
}

pub(crate) enum Step {
    Fold(Instant),
    Reveal,
}

pub(crate) fn frame(frame: &Frame, step: Step) {
    match step {
        Step::Fold(now) => fold(frame, now),
        Step::Reveal => reveal(frame),
    }
}

fn fold(frame: &Frame, now: Instant) {
    let app = frame.app;
    let shared = frame.shared;
    let notices = &shared.notices;
    let cur_dir_t = &shared.folder_opening.memory.cur_dir;
    let scanned_dir_t = &shared.folder_opening.memory.scanned_dir;
    let sel_status_slot_t = &shared.transfers.result;
    let notif_pending_t = &notices.pending;
    let notif_log_t = &notices.log;
    let notif_unread_t = &notices.notif_unread;
    let toast_left_t = &notices.toast_left;
    let notif_refresh_t = &notices.local.notif_refresh;
    let notif_model_t = &notices.model;
    let sel_busy_t = &shared.transfers.busy; // v0.8.120 (O7): the tick re-derives the UI busy flag from it
    let toast_jump_dir_t = &notices.toast_jump_dir; // v0.8.120 (O6)
    let toast_counts_unread_t = &notices.toast_counts_unread; // v0.8.120 (Y43)
    let toast_prev_t = &notices.local.toast_prev; // v0.8.155 (D2)
    let file_history_t = &shared.transfers.file_history;

    // The requests queued since the last tick become notifications in this tick, whichever view is in front. Most
    // ticks have none: one borrow.
    if !notices.requests.borrow().is_empty() {
        let requests = std::mem::take(&mut *notices.requests.borrow_mut());
        notif_pending_t.borrow_mut().extend(present(requests, now));
    }

    // 11b) unified events centre: drain worker results + UI events → log + toast + bell badge.
    step_notifs(
        app, now, cur_dir_t, scanned_dir_t, sel_status_slot_t, notif_pending_t, notif_log_t, notif_unread_t,
        toast_left_t, notif_refresh_t, notif_model_t,
        sel_busy_t, toast_jump_dir_t, toast_counts_unread_t,
        toast_prev_t, // v0.8.155 (D2): the wall-clock countdown's previous-tick Instant
        file_history_t,
        // v0.8.186 (U3): the record this move's result armed, so its row and toast are tagged with
        // the act their Undo reverses. A record Ctrl+Z has already taken offers nothing.
        &|| transfers::claim_move(frame),
    );
}

fn reveal(frame: &Frame) {
    let app = frame.app;
    let chip_left_t = &frame.shared.notices.chip_left;
    let raw_left_t = &frame.shared.notices.raw_left;
    let info_left_t = &frame.shared.notices.info_left;

    // v0.8.33 (M8): drive the two immersive reveal surfaces (cull chip + RAW peek) — the linger
    // countdowns re-armed by the cull callbacks + the corner/panel hover flags from ui.rs.
    // v0.8.92 (L25): + the third surface — the fully-off info panel's corner-stub reveal.
    step_immersive_reveal(app, chip_left_t, raw_left_t, info_left_t);
}

/// v0.8.120 (design-sweep Y43): raise a TRANSIENT toast — one that deliberately never becomes a
/// logged event (transfers::try_start's "…in progress" feedback, the delete/recover refusals).
///
/// Those sites never incremented `notif_unread`, but `on_dismiss_toast` decremented it
/// unconditionally: a corrupt-settings warning could land (bell amber, badge "1") and time out
/// unread, and then dismissing the transient "Moving rejects…" toast that was covering the photo
/// dropped the badge to 0 and greyed the bell — while the unread warning was still in the log. The
/// status indicator claimed there was nothing new. `toast_counts_unread` says which kind is on
/// screen; step_notifs sets it true when it raises a LOGGED entry, and this clears it. Collecting
/// the five identical eight-line blocks here also means no site can forget the flag.
/// v0.8.155 (D2, owner ruling 2): the linger is WALL-CLOCK MILLISECONDS, not ticks. Every call site
/// used to pass a FRAME count that `step_notifs` decremented once per tick, so a toast's real life
/// was a function of how busy the app was — and the same wave takes the toast OFF the active tick
/// set, which would have stretched every one of them 8x (16 ms → 125 ms per tick) if the unit had
/// stayed. The conversion, recorded once so nobody re-derives it: 300→5_000, 400→6_500,
/// 600/900/1800→10_000, i.e. each old count × 16 ms, rounded, and CLAMPED at the ruled 10 s cap
/// (the 1800-frame undoable toast was 28.8 s; the ruling is "10 s linger, was 30").
pub(crate) fn show_transient_toast(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    text: &str,
    ms: i32,
) {
    // v1.0.0-rc (queue item 30, §1.C): THE TEARDOWN RUNS FIRST, because this raise is one of the
    // two DISPLACEMENTS that owe the user a sentence about what they just killed. It used to sit
    // eight lines lower, after the text write, which is the only reason the composition could not
    // have been written before: nothing had asked the teardown what it cleared.
    let killed = support::clear_bulk_ask(a);
    write_toast_card(a, counts_unread, &support::toast_with_ask_notice(text, killed.as_ref()), None);
    toast_left.set(ms.min(support::TOAST_MS_MAX)); // v0.8.155 (D2): one clamp, whatever a caller asks for
}

/// A short card with a panel button, raised only where it can be seen: the same teardown, notice and clamped time
/// on screen as [`show_transient_toast`], and the button's pill on the card. While the bell's panel is open it covers
/// the card, so nothing is written and the answer is `false` (the end-of-folder notice, `roll_events`, keeps its
/// once-per-run request for a later end). `true` when the card was written.
pub(crate) fn show_button_toast(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    text: &str,
    button: PanelButton,
    ms: i32,
) -> bool {
    if a.get_notif_open() {
        return false;
    }
    let killed = support::clear_bulk_ask(a);
    write_toast_card(a, counts_unread, &support::toast_with_ask_notice(text, killed.as_ref()), Some(button));
    toast_left.set(ms.min(support::TOAST_MS_MAX));
    true
}

/// v1.0.0-rc (queue item 30, §1.A — OWNER RULING 2.3a): **THE ASK-FIRST QUESTION'S OWN RAISER.**
///
/// The same card write as [`show_transient_toast`] — the two share [`write_toast_card`] so they
/// cannot drift in what a raised card LOOKS like — and one difference: the linger is
/// [`support::ASK_MS`], set WITHOUT the notice clamp. See that constant for why the exception is
/// ruled rather than convenient.
///
/// `bulk_rate_request` is the only caller, and the write order there is unchanged and still
/// load-bearing: raise FIRST, `arm_bulk_ask` SECOND, because raising tears down any pending ask and
/// capture-then-raise would wipe the capture it had just made (F-P5 rule 1).
///
/// It deliberately does NOT carry §1.C's cancellation notice. A newer QUESTION supersedes an older
/// one and says so by being a question: press 4 then 5 and the card reads "Rate all 12 photos 5★?"
/// and nothing else — a notice under it would explain a thing the sentence above it already is.
pub(crate) fn show_ask_toast(a: &MainWindow, counts_unread: &Cell<bool>, toast_left: &Cell<i32>, text: &str) {
    let _ = support::clear_bulk_ask(a);
    write_toast_card(a, counts_unread, text, None);
    toast_left.set(support::ASK_MS); // NO clamp — see `support::ASK_MS`
}

/// The target of a notice's button: "Open Settings" (`toast-settings`), "Open Folders panel" (`toast-folders`, the
/// end-of-folder notice's) or "Close anyway" (`toast-close-anyway`, the notice of a close that waits for the Library's
/// saves, `library_notices.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelButton { OpenSettings, OpenFolders, CloseAnyway }

/// Write a transient card: `text`, and the pill of `button` if any (every other pill goes).
///
/// It does NOT tear the ask down: that is the caller's, because only the caller knows whether this
/// raise is a displacement that owes a notice (§1.C) or a question replacing a question.
pub(crate) fn write_toast_card(a: &MainWindow, counts_unread: &Cell<bool>, text: &str, button: Option<PanelButton>) {
    a.set_toast_text(text.into());
    a.set_toast_kind(0); // informational: a refusal/progress note, never a warning colour
    a.set_toast_reveal_path("".into());
    a.set_toast_undoable(false);
    a.set_toast_jump(-1); // v0.8.37 (FIX A3): no stale Resume/Recover action leaks onto a transient toast
    a.set_toast_recover(false);
    a.set_toast_seq(-1); // Delete round: this card takes back no act, so a Recover can't dismiss it (R36)
    a.set_toast_role(0);
    a.set_toast_picture_on(false);
    a.set_toast_picture(slint::Image::default());
    // v0.8.129 (W1-5): …and the selection [Restore] pill. The toast carries no entry identity (H8),
    // so the demotion discipline is exactly this: every raiser clears every OTHER raiser's pill, and
    // the newest toast is the only one with an action.
    a.set_toast_restore(false);
    // v0.8.130 (W2-2, L18): …and the ask-first [Yes][No] arming flag. Every dismissal path of a
    // staged surface shares ONE verb semantic, and here the semantic is No: a replaced, timed-out
    // or dismissed question can never later be answered Yes.
    // v0.8.131 (F-P5): through the ONE teardown helper, which clears the CAPTURED SUBJECT too —
    // the flag alone left a live target vector behind every dismissal.
    // v1.0.0-rc (item 30): …and that call moved UP into each raiser, above the text write, so a
    // displacement can name the question it killed. The teardown is still exactly one call per
    // raise, still `support::clear_bulk_ask`, and still runs on every raise.
    a.set_toast_acm_key("".into());
    a.set_toast_settings(button == Some(PanelButton::OpenSettings));
    a.set_toast_folders(button == Some(PanelButton::OpenFolders));
    a.set_toast_close_anyway(button == Some(PanelButton::CloseAnyway));
    a.set_toast_show(true);
    counts_unread.set(false); // v0.8.120 (Y43): nothing was counted, so its × must not discount
}

/// ── v0.8.184 (fix wave W1, review RED): SAY IT WHERE IT CAN BE SEEN. ────────────────────────────
///
/// The ONE raiser for every sentence the cull-history handlers produce without navigating. See
/// `support::edit_say_route` for why the channel has to be chosen at all: the events panel covers
/// the toast card completely, and v0.8.184's header pills are the first invokers that can fire
/// with that panel open (the chords cannot — `notif-open` rides `popup-open`).
///
/// PANEL OPEN → the SAME sentence, pushed as a `NotifEntry` into the pending queue the tick already
/// drains. `step_notifs` rebuilds the model every tick the panel is open, so the row appears in the
/// list the user is looking at, and it PERSISTS instead of expiring — strictly more feedback than
/// the toast it replaces. It is deliberately the same push the delete-recovery result uses.
/// PANEL CLOSED → `show_transient_toast`, byte-for-byte the pre-fix behaviour.
///
/// `kind: 0` (informational) mirrors `show_transient_toast`'s own `set_toast_kind(0)` — these are
/// results and refusals, never warnings — and `in_dir` tags the row to the scan domain's folder,
/// the same identity the delete result's row carries, so a folder swap cannot leave it stranded.
///
/// L39 NOTE: this raises, it never dismisses. Callers that need a teardown do it BEFORE the
/// handler runs (`on_recover_delete`'s own `invoke_dismiss_toast` is the precedent), never after.
/// v0.8.186 (U3): `seq` tags the panel row with the act it is announcing, so the linkage rims can
/// find it. The undo arms pass the stamp of the act they just reverted — which is the stamp that
/// act KEEPS on the redo branch, so its own sentence becomes the light-rimmed "this is what Ctrl+Y
/// would re-apply" row. The TOAST arm takes no stamp: a toast is not in the list the rims are
/// drawn on, and it is gone in five seconds.
pub(crate) fn say_edit_result(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    notif_pending: &RefCell<Vec<NotifEntry>>,
    dir: &str,
    text: &str,
    ms: i32,
    seq: Option<u64>,
) {
    match support::edit_say_route(a.get_notif_open()) {
        support::EditSay::Toast => show_transient_toast(a, counts_unread, toast_left, text, ms),
        support::EditSay::PanelRow => {
            let mut ev = NotifEntry::new(text, 0, std::time::Instant::now()).in_dir(dir);
            if let Some(s) = seq {
                ev = ev.with_seq(s);
            }
            notif_pending.borrow_mut().push(ev);
        }
    }
}

/// A sentence for the bell's list ONLY ([`NotifEntry::list_only`]): it is folded into the list at the next tick and
/// raises no card, so the card on screen stays (the Library's "Select new / edited" whose answer comes while a card
/// shows, `roll_select_new.rs`).
pub(crate) fn note_in_list(notif_pending: &RefCell<Vec<NotifEntry>>, text: &str) {
    notif_pending.borrow_mut().push(NotifEntry::info(text, std::time::Instant::now()).list_only());
}

/// Glass trial lane G, G4: what `FALCON_DEBUG_EVENTS` does when its time comes: the notifications panel opened
/// through the bell's own callback (`toggle-notif`, which also clears the unread count and fades the toast
/// out). Already open: nothing (the bell would close it).
pub(crate) fn debug_events_open(a: &MainWindow) {
    if a.get_notif_open() {
        log_event("dbg: FALCON_DEBUG_EVENTS the notifications panel is already open; nothing to do");
        return;
    }
    a.invoke_toggle_notif();
    log_event(&format!("dbg: FALCON_DEBUG_EVENTS the notifications panel is open now: {}", a.get_notif_open()));
}

/// Compact relative timestamp for the events list.
pub(crate) fn rel_time(created: Instant, now: Instant) -> String {
    let s = now.saturating_duration_since(created).as_secs();
    // Language packs (round 2): counted messages, so a pack can inflect its unit; English keeps
    // one abbreviated form for every count.
    if s < 5 {
        i18n::tr("just now").to_string()
    } else if s < 60 {
        tr_plural!(s, "{n}s ago", "{n}s ago")
    } else if s < 3600 {
        tr_plural!(s / 60, "{n}m ago", "{n}m ago")
    } else {
        tr_plural!(s / 3600, "{n}h ago", "{n}h ago")
    }
}

/// Rebuild the Slint events model (newest first) from the log — called on a new event and on panel open.
pub(crate) fn rebuild_notif_model(
    model: &slint::VecModel<NotifRow>,
    log: &VecDeque<NotifEntry>,
    now: Instant,
    // v0.8.120 (design-sweep O6): the folder the rows are being built FOR. Every call site is a
    // moment the panel can be acted on — a new event, the ~1 s open-panel refresh, the bell's own
    // open, a row dismissal — so a row's Resume pill is re-decided against the live folder each
    // time it could be clicked, the way `undoable` is re-decided against `can_undo_move`.
    //
    // v0.8.121 (Round-B fix F20 = audit Y3): this is the SCAN domain's folder — the folder a scan
    // last landed on, photo-less ones included — not `cur_dir`, which is deliberately "the last
    // folder that had PHOTOS" (next-launch memory) and therefore still names the previous folder
    // after a swap into an empty one. With `cur_dir` here a Resume row survived that swap with a
    // live pill whose click could only bounce off an empty shot list, silently.
    live_dir: &str,
) {
    let rows: Vec<NotifRow> = log
        .iter()
        .map(|e| {
            // Delete round (R34): an open fold's lines, brought up to date in place. A closed fold, or a row that
            // doesn't fold, has none (the same empty model each time, so the row isn't changed by it).
            let fold = e.fold.as_ref();
            let open = fold.is_some_and(|f| f.open && f.folds());
            if let Some(f) = fold.filter(|_| open) {
                f.sync_lines(now, e.dir == live_dir);
            }
            NotifRow {
                key: e.key as i32,
                text: e.text.as_str().into(),
                kind: e.kind,
                when: rel_time(e.created, now).into(),
                reveal_path: e.reveal_path.as_str().into(),
                // Delete round: both offers are the row's own, in its own folder. Another folder keeps
                // the row and its record, and the offer comes back with the folder. A row of the Library's file
                // actions is offered while the Library can take its act back (`library_file_ops::offers`).
                undoable: e.undoable && (e.dir == live_dir || e.seq.is_some_and(crate::library_file_ops::offers)),
                seq: e.seq.map_or(-1, |s| s as i32),
                jump_to: resume_target(&e.dir, live_dir, e.jump_to), // D2 + O6: a persisted-row Resume, scoped to its own folder
                jump_name: e.jump_name.as_str().into(),
                recover: e.recover && (e.dir == live_dir || e.seq.is_some_and(crate::library_file_ops::offers)), // v0.8.120 (O5): ANDed with the live `can-recover` at the mount
                // v0.8.121 (Round-B fix F19 = audit Y16): the colour-profile failure's "Open Settings"
                // pill was the ONLY toast action with no persisted twin — Undo, Resume and Recover all
                // had one. A background thumbnail warning or a finished copy inside the dwell window
                // replaced the toast and the route to the fix went with it, leaving a logged row that
                // states the problem and offers nothing. No live gate is needed: Settings is always
                // openable, so unlike Recover/Resume this pill cannot go stale.
                acm_key: e.acm_key.as_str().into(),
                open_settings: e.panel_button == Some(PanelButton::OpenSettings),
                // The waiting close's "Close anyway", as on its notice (`library_notices.rs`): its entry stands only
                // while the wait lasts, so the pill needs no live gate.
                close_anyway: e.panel_button == Some(PanelButton::CloseAnyway),
                fold: fold.map_or(0, |f| f.lines.len() as i32),
                fold_id: fold.map_or(-1, |f| f.id as i32),
                open,
                lines: fold.filter(|_| open).map_or_else(slint::ModelRc::default, |f| f.model.clone().into()),
                more: fold.filter(|_| open).map_or(0, |f| f.lines.len().saturating_sub(f.shown).min(FOLD_LINES_SHOWN) as i32),
                away: fold.is_some() && e.dir != live_dir, // R39
                recovered: fold.is_some_and(|f| f.lines.iter().all(|l| l.recovered)), // R37
            }
        })
        .collect();
    // Each row is known by its entry's key and written in place (`model_rows::write`): replacing the list
    // (`set_vec`) would destroy and make again every row and its lines, with a hovered pill's hover (its background
    // would visibly bounce) and the renderer's work for each row. So the ~1 s refresh while the panel is open writes
    // only the rows whose words changed, an event arriving makes its one row, a dismissal drops its one row, and the
    // newest 50 kept drop the oldest. (Lag round, 1 December 2026: an event arriving over 20 rows cost a 2.6 to 2.8 ms
    // picture with the list replaced, 1.6 to 2.4 ms with its one row added; over 200 rows 15 to 17 ms against 8.4 to
    // 9 ms, at 4K and 150 %.)
    crate::model_rows::write(model, rows, |r| r.key);
}

/// D1: superseded-toast "+N" counter accounting (pure; unit-tested in `toast_counter_tests`). A new
/// toast REPLACES the visible one instantly; this returns how many notifications were superseded
/// before their timeout so the toast can show a "+N" chip pointing the user at the events centre.
///
/// * `current`  — the running "+N" count of the live toast chain (0 = fresh / no chip).
/// * `was_live` — a toast was already up (shown + not yet expired) when this batch arrived.
/// * `added`    — how many notifications arrived THIS tick (only the newest is ever shown).
///
/// Every notification in the batch beyond the one that ends up visible was superseded instantly
/// (+ `added-1`). If a toast was already live it too is replaced (+1) and the count keeps
/// accumulating; a batch arriving with NO live toast starts a FRESH chain (count = `added-1`, i.e. 0
/// for the common lone toast). The count is reset to 0 by the callers when the chain ends — timeout
/// (`step_notifs` countdown), dismiss (×), or panel open.
/// v0.8.104 (Round-A C7): WHICH entry of a same-tick batch is raised as the toast. Pure; the caller
/// supplies `(kind, undoable)` per pending entry in push order.
///
/// The fold used to be plain newest-wins, and on the ordinary returning-photographer boot that ate
/// the one surface the user cannot miss: the A4 "your monitor profile isn't available" warn is pushed
/// in the boot block, then the D2 "resume where you were?" ask is pushed a few lines later in the
/// SAME synchronous block, so both are in `notif_pending` before the first tick and the warn was
/// reduced to a bare, non-interactive "+1" chip. The photographer then culled a whole session in sRGB
/// believing he was in his calibrated profile — verbatim the harm the A4 doc says the notice exists
/// to prevent. (The events-centre row and the Settings/welcome card survived; the toast did not.)
///
/// The ladder, highest first:
///   1. **undoable** — a time-limited Undo must stay reachable; burying it loses data, not attention. The
///      caller passes a delete's Recover here only if that delete went wrong: a clean delete's stays on
///      Ctrl+Z and its row, and a red in the same tick has the card (R31).
///   2. **error**, then **warn** — a problem outranks a routine info in the same tick.
///   3. everything else, where NEWEST-WINS is preserved exactly (ties break to the last push).
///
/// Nothing is lost either way: every entry still lands in the events centre in push order, and the
/// resume ask keeps its own Resume button on its persisted row (see the D2 note on `NotifEntry`).
pub(crate) fn toast_pick(batch: &[(i32, bool)]) -> Option<usize> {
    let rank = |&(kind, undoable): &(i32, bool)| -> i32 {
        if undoable {
            4
        } else if kind >= 3 {
            3
        } else if kind == 2 {
            2
        } else {
            1
        }
    };
    // `>=` so equal-priority entries resolve to the LAST one — today's newest-wins, unchanged.
    batch
        .iter()
        .enumerate()
        .fold(None::<(usize, i32)>, |best, (i, e)| {
            let r = rank(e);
            match best {
                Some((_, br)) if r < br => best,
                _ => Some((i, r)),
            }
        })
        .map(|(i, _)| i)
}

pub(crate) fn toast_supersede_count(current: i32, was_live: bool, added: usize) -> i32 {
    if added == 0 {
        return current; // no new notifications this tick → unchanged
    }
    let superseded_in_batch = added as i32 - 1; // all but the newest never got their own dwell
    if was_live {
        current + 1 + superseded_in_batch // the live toast is replaced, plus the batch's own extras
    } else {
        superseded_in_batch // fresh chain: no live toast to supersede
    }
}

/// 10c) unified events centre. Drains worker op-results (`sel_status_slot`) + UI-thread events
/// (`notif_pending`) into the bounded `notif_log`, raises the newest as a top-right toast (with a
/// tick countdown; an undoable-move toast lingers while Undo is still available), and keeps the bell's
/// unread badge + list model in sync. THE single place all warnings/results surface (H1 visibility).
#[allow(clippy::type_complexity)]
pub(crate) fn step_notifs(
    app: &MainWindow,
    now: Instant,
    cur_dir: &RefCell<String>,
    // v0.8.121 (Round-B fix F20 = audit Y3): the SCAN domain's folder — written on every landing,
    // photo-less ones included. `cur_dir` above is the photos-only next-launch memory and is the
    // right answer for op PROVENANCE (a result's "Show" folder, the entry's own dir tag); it is the
    // WRONG answer for "is that offer still about the folder on screen", which is what the O6
    // folder-identity rule asks. Two cells, two questions — see support::LastScannedDir, which
    // documents the same split for the rescan queues.
    live_dir: &RefCell<String>,
    sel_status_slot: &Mutex<Option<crate::support::OpResult>>,
    pending: &RefCell<Vec<NotifEntry>>,
    log: &RefCell<VecDeque<NotifEntry>>,
    unread: &Cell<i32>,
    toast_left: &Cell<i32>,
    refresh_ctr: &Cell<u32>,
    model: &slint::VecModel<NotifRow>,
    // v0.8.120 (design-sweep O7): the AUTHORITY on "a cull file op is running". The UI property was
    // written in exactly two places — `true` inside transfers::try_start, `false` by the drain below — and the
    // drain treated ANY value in `sel_status_slot` as "the op finished", so a clipboard confirmation
    // written into that same slot mid-copy cleared it: the busy state vanished from the UI and
    // "Move rejected" / "Empty → Bin" / "Apply rotations" lit up while the copy was still writing
    // files. The clipboard confirmations are events now (they moved to `notif_pending`), and this
    // makes the divergence structurally impossible: the property is re-derived from the atomic
    // every tick, so no writer anywhere can leave the two disagreeing.
    sel_busy: &AtomicBool,
    // v0.8.120 (design-sweep O6): the folder the LIVE toast's Resume belongs to ("" = none). The
    // persisted row is re-decided on every rebuild; the transient toast needs its own memory,
    // because it can outlive a folder swap by up to its 6 s linger.
    toast_dir: &RefCell<String>,
    // v0.8.120 (design-sweep Y43): does the visible toast correspond to a LOGGED event? Seven sites
    // raise a toast WITHOUT pushing a NotifEntry (transfers::try_start's "…in progress", the delete refusals,
    // the cross-folder recover refusal), so they never incremented `unread` — yet dismissing one
    // with its × decremented it, and the bell went grey while an unread warning was still sitting
    // in the log. `on_dismiss_toast` decrements only while this is true.
    toast_counts_unread: &Cell<bool>,
    // v0.8.155 (D2, owner ruling 2): the PREVIOUS tick's Instant, so the toast countdown can spend
    // real elapsed milliseconds instead of one unit per tick. `None` on the first tick of the
    // process (nothing has elapsed yet), which is why the delta below defaults to 0.
    toast_prev: &Cell<Option<Instant>>,
    // Delete round: the deletes and moves. A delete's result reads it (R9), and so does the toast's
    // Undo, which goes when its own move has.
    history: &RefCell<crate::support::FileHistory>,
    // v0.8.186 (U3): asked when a Move rejected's result arrives: the stamp of the record that move
    // armed (`None` = it armed none, such as a re-move with nothing to do). It tags the move's own
    // op-result row, so the row's Undo takes that move and the undo rim can find it; see
    // `NotifEntry::seq`. A question rather than a value, because the worker posts its pairs just before
    // its result, so a result seen here always finds its pairs, even when they came too late for this
    // tick's fold (step #11).
    move_armed: &dyn Fn() -> Option<u64>,
) {
    // v0.8.120 (O7): the busy flag, re-derived. Cheap (an atomic load + a Slint property compare)
    // and total — it runs before anything below can write it.
    let busy_now = sel_busy.load(Ordering::SeqCst);
    if app.get_sel_busy() != busy_now {
        app.set_sel_busy(busy_now);
    }
    // v0.8.36 (ITEMs 1–3): surface background-writer save FAILURES + a corrupt-settings warning (once)
    // into the events centre, and keep this instance's open-folders heartbeat fresh. Co-located here
    // because step_notifs already owns `pending` (the events queue), `cur_dir`, and `app`.
    // 1.0.15 (SAVE-O2, review R2): the writer queues a failure's notice once, when it starts, and its
    // retries stay quiet until that file saves again (report_writer_failure in durable_writer.rs).
    for m in writer_take_fails() {
        pending.borrow_mut().push(NotifEntry::error(m, now));
    }
    if let Some(m) = take_settings_warn() {
        pending.borrow_mut().push(NotifEntry::warn(m, now));
    }
    if !app.get_empty_state() {
        // Only heartbeat when a photo folder is actually on screen — `cur_dir` may point at a remembered
        // (not-open) folder in the empty state, which we must not register as "open".
        let d = cur_dir.borrow().clone();
        if !d.is_empty() {
            heartbeat_open_folder(Path::new(&d));
        }
    }
    // Worker op-result → a pending event. v0.8.134 (F-2): the severity is the WRITER's, carried in
    // the slot, because "error red, else success" had no third answer and the conversion-refusal
    // notice — nothing lost, nothing converted — rendered green. The "Show" folder is
    // captured with a web worker's result; legacy immediate results use the current folder. An event opens
    // the folder it happened in — never whatever folder is open later.
    if let Some(result) = sel_status_slot.try_lock().ok().and_then(|mut g| g.take()) {
        // v0.8.120 (O7): the `app.set_sel_busy(false)` that used to sit here is GONE — the flag is
        // re-derived from the atomic at the top of this fn, so a drained entry can no longer assert
        // "the op finished" on the UI's behalf. (OpGuard writes the slot and THEN clears the atomic,
        // so at worst the dimmed state survives one extra tick, which is the honest direction.)
        let move_seq = if result.2 == 1 { move_armed() } else { None };
        let event = op_result_notification(result, &cur_dir.borrow(), move_seq.is_some(), move_seq, now);
        pending.borrow_mut().push(event);
    }
    // Fold pending → log (newest first, bounded), and choose which entry the toast raises.
    // v0.8.104 (Round-A C7): the choice is `toast_pick`, not "the last one drained" — see its doc.
    let mut acm_key = String::new();
    let mut newest: Option<(String, i32, String, bool, (i32, String), Option<PanelButton>, bool, String, Option<u64>, (bool, bool, Option<slint::Image>, bool))> = None;
    let (added, counted, lit, quiet) = {
        let mut p = pending.borrow_mut();
        p.retain_mut(|e| delete_result_still_true(e, &history.borrow())); // R9
        let n = p.len();
        // R30: clean deletes never feed the bell, or the "+N". Everything else is as it was. A list-only entry is no
        // card a newer one replaces, so it is not in the "+N" either.
        let counted = p.iter().filter(|e| e.clean_delete().is_none() && !e.list_only).count();
        // R48: nor does a clean Move rejected or Undo move. It still counts for the "+N", as a card it replaces.
        let lit = p.iter().filter(|e| e.clean_delete().is_none() && !e.clean_move).count();
        // The list-only entries ([`NotifEntry::list_only`]): never on the card, but they light the bell.
        let quiet = p.iter().filter(|e| e.list_only).count();
        if n > 0 {
            let mut lg = log.borrow_mut();
            // R29: a clean delete joins the list quietly when a newer press has overtaken it, or when a red
            // or amber line is on the card, which holds its full 8 or 10 s.
            let (newest_press, problem_up) = (history.borrow().newest_press, app.get_toast_show() && app.get_toast_kind() >= 2);
            let may_raise: Vec<usize> = (0..n)
                .filter(|&i| !p[i].list_only && !p[i].clean_delete().is_some_and(|press| problem_up || press < newest_press))
                .collect();
            // v0.8.120 (design-sweep O5): a delete's Recover is a time-limited reversal exactly like
            // a move's Undo, so it rides the SAME top band of the ladder — burying it under a
            // same-tick info would lose the user a recovery, not an announcement.
            // R31: a clean delete's doesn't. It's on Ctrl+Z and on its row, and a red in the same tick
            // takes the card. So only a Recover that goes with a problem rides that band.
            let pick = toast_pick(
                &may_raise.iter().map(|&i| &p[i]).map(|e| (e.kind, e.undoable || (e.recover && e.clean_delete().is_none()))).collect::<Vec<_>>(),
            ).map(|at| may_raise[at]);
            for (i, e) in p.drain(..).enumerate() {
                if Some(i) == pick {
                    acm_key.clone_from(&e.acm_key);
                    newest = Some((
                        e.text.clone(),
                        e.kind,
                        e.reveal_path.clone(),
                        e.undoable,
                        (e.jump_to, e.jump_name.clone()),
                        e.panel_button,
                        e.recover,
                        e.dir.clone(),
                        e.seq,
                        (e.clean_delete().is_some(), e.delete_press.is_some(), e.picture.clone(), e.clean_move),
                    ));
                }
                join_or_push(&mut lg, e); // R32
            }
            while lg.len() > 50 {
                lg.pop_back();
            }
        }
        (n, counted, lit, quiet)
    };
    // R37: the lines brought back while the panel was open go once it has closed, however it closed.
    let purged = !app.get_notif_open() && purge_recovered(&mut log.borrow_mut());
    if added > 0 || purged {
        rebuild_notif_model(model, &log.borrow(), now, &live_dir.borrow());
    }
    // List-only entries with no card raised this tick light the bell themselves (a raised card's `lit` counts them),
    // and only while the bell's list is closed, as every other entry.
    if newest.is_none() && quiet > 0 && !app.get_notif_open() {
        unread.set((unread.get() + quiet as i32).min(999));
        app.set_notif_unread(unread.get());
    }
    if let Some((text, kind, reveal_path, undoable, (jump_to, jump_name), panel_button, recover, entry_dir, seq, (clean, about_delete, picture, clean_move))) =
        newest
    {
        // v0.8.120 (O6): the toast's Resume is resolved through the SAME helper the row uses, and
        // the folder it belongs to is remembered for the countdown's re-check below.
        let jump_to = resume_target(&entry_dir, &live_dir.borrow(), jump_to);
        *toast_dir.borrow_mut() = entry_dir;
        // If the panel is open the user is already seeing events — don't badge or toast over them.
        if !app.get_notif_open() {
            // D1: a new toast REPLACES the visible one at once; tally how many were superseded before
            // their timeout for the "+N" chip. `was_live` (a toast currently up) MUST be read here,
            // before set_toast_show(true) below flips it. Reset to 0 on chain-end (see the countdown).
            // R29, R30: a delete's card has no "+N", and a clean delete's isn't a notification superseded.
            let more = if about_delete {
                0
            } else {
                toast_supersede_count(app.get_toast_more(), app.get_toast_show() && app.get_toast_role() != CARD_CLEAN_DELETE, counted)
            };
            app.set_toast_more(more);
            unread.set((unread.get() + lit as i32).min(999));
            app.set_notif_unread(unread.get());
            // v1.0.0-rc (queue item 30, §1.C): THE TEARDOWN RUNS BEFORE THE TEXT WRITE. This is
            // the second of the two DISPLACEMENT raisers — a scan landing is exactly the event
            // that kills a question the photographer is still reading — and the sentence it owes
            // names the count and the stars the CAPTURE held, so the capture has to be in hand
            // before the card's text is composed. The line itself is v0.8.130's, moved, not a
            // second teardown: still `support::clear_bulk_ask`, still once per raise.
            let killed = support::clear_bulk_ask(app);
            app.set_toast_text(
                support::toast_with_ask_notice(&text, killed.as_ref()).as_str().into(),
            );
            app.set_toast_kind(kind);
            app.set_toast_reveal_path(reveal_path.as_str().into());
            app.set_toast_undoable(undoable);
            app.set_toast_seq(seq.map_or(-1, |s| s as i32)); // Delete round: what its Undo or Recover takes back
            app.set_toast_jump(jump_to); // D2: -1 = no Resume button
            app.set_toast_jump_name(jump_name.as_str().into());
            // v0.8.120 (design-sweep O5): the delete result is a NotifEntry now, so its Recover
            // rides the entry rather than being written straight onto the toast properties behind
            // this channel's back. Set FROM the entry (never sticky — the same reset discipline the
            // line below documents for `toast_settings`), so a prior delete's pill still cannot
            // leak onto e.g. a "moved N files" toast.
            app.set_toast_recover(recover);
            // v0.8.129 (W1-5): …and the selection [Restore] pill goes down with it. The toast
            // carries no entry identity, so the demotion discipline is that every raiser clears
            // every other raiser's action: a logged event landing during the ~10 s recovery window
            // takes the card, and it must not inherit a pill that would restore a selection the new
            // sentence says nothing about.
            app.set_toast_restore(false);
            // v0.8.104 (Round-A C12): the "Open Settings" pill. Set from the entry (never sticky —
            // same reset discipline as `toast_recover`, so it cannot leak onto the next toast).
            app.set_toast_acm_key(acm_key.into());
            app.set_toast_settings(panel_button == Some(PanelButton::OpenSettings));
            // …and the "Open Folders panel" pill, by the same rule.
            app.set_toast_folders(panel_button == Some(PanelButton::OpenFolders));
            app.set_toast_close_anyway(panel_button == Some(PanelButton::CloseAnyway));
            // R29: a clean delete's card, and the picture if it names one photo. A blank tile if its
            // thumbnail hadn't loaded (R35). Set from the entry, as the pills are.
            app.set_toast_role(if clean { CARD_CLEAN_DELETE } else { 0 });
            app.set_toast_picture_on(picture.is_some());
            app.set_toast_picture(picture.unwrap_or_default());
            app.set_toast_show(true);
            // Undoable moves linger (the button must stay reachable while the op is reversible,
            // capped at 30 s); warnings/errors longer than info. v0.8.45 (Fix 5): the RESUME ask no
            // longer rides the undo linger — its 30 s read as "persists forever" (user feel-test,
            // v0.8.44). 360 frames ≈ 6 s: a beat above plain info (300) because it carries an
            // action, under warnings (480). After the timeout the ask stays actionable from the
            // events panel — the D2 persisted row's own Resume button (the toast's twin).
            // v0.8.120 (O5): a Recover lingers like an Undo — the recovery window is what the
            // linger exists to protect (the pre-v0.8.120 delete toast set 1800 by hand).
            //
            // v0.8.155 (D2, OWNER RULING 2): MILLISECONDS OF WALL CLOCK, and the top of the ladder
            // is 10 s (was 1800 frames ≈ 28.8 s — the ruled "10 s linger, was 30"). The three
            // shorter rungs keep the durations they measured to at 16 ms/tick, rounded: 360 → 6 s,
            // 480 → 8 s, 300 → 5 s, so only the rung the owner named actually moves. The unit had
            // to change with the ruling's other half: this wave takes the toast off the ACTIVE tick
            // set, and a frame counter would have made every one of these 8x longer at the 125 ms
            // idle cadence — the linger would have become a function of how busy the app is.
            // R29: a clean delete's card is the exception to the Recover rung: about 3 s.
            toast_left.set(if clean {
                support::CLEAN_DELETE_CARD_MS
            } else if undoable || recover {
                support::TOAST_MS_MAX
            } else if jump_to >= 0 {
                6_000
            } else if kind >= 2 {
                8_000
            } else {
                5_000
            });
            // v0.8.120 (Y43): this toast IS a logged event — dismissing it may decrement the badge.
            // R30: a clean delete fed no badge, so its × has nothing to take off. R48: nor did a clean move.
            toast_counts_unread.set(!clean && !clean_move);
        }
    } else if app.get_notif_open() {
        // Panel open with no new event: refresh ~1×/s so relative times ("2m ago") don't freeze.
        refresh_ctr.set(refresh_ctr.get() + 1);
        if refresh_ctr.get() >= 60 {
            refresh_ctr.set(0);
            rebuild_notif_model(model, &log.borrow(), now, &live_dir.borrow());
        }
    }
    // v0.8.120 (design-sweep O6): the TRANSIENT half of the folder-identity rule. A live Resume
    // toast can outlive a folder swap by up to its 6 s linger (a drag-and-drop folder open is well
    // inside that), and `on_sel_jump` only bounds-checks against the CURRENT folder's length — so
    // the click would land on an unrelated photo. Same helper, same answer, retired in place.
    if app.get_toast_jump() >= 0
        && resume_target(&toast_dir.borrow(), &live_dir.borrow(), 0) < 0
    {
        app.set_toast_jump(-1);
    }
    // ── Toast countdown — also drop an undoable toast the moment its Undo is no longer available.
    //
    // v0.8.155 (D2, OWNER RULING 2 + Q27): WALL CLOCK, AND FROZEN WHILE A DIALOG BLOCKS THE CARD.
    // This used to be `toast_left - 1` once per tick, which made the linger a tick-count. Two
    // things broke that: the ruling itself (a toast must last 10 real seconds), and this wave
    // taking the toast off the ACTIVE tick set — at the 125 ms idle cadence a 300-tick toast would
    // have lived 37 s. `now` is the tick's own Instant, already a parameter; `toast_prev` holds the
    // previous one, so the delta is real elapsed time whatever the cadence.
    //
    // THE PAUSE IS Q27, and it is deliberately a FREEZE of the remaining time rather than a
    // deadline push: the offer on the card (Recover, Undo, Resume) is unreachable under a
    // scrim-bearing modal — the modal paints over the toast — so the seconds the user spent blocked
    // from clicking it must not be spent. `toast-blocked` is the Slint-side predicate, enumerated
    // from the MOUNT ORDER of everything that draws above the toast card (see its declaration),
    // not from `modal-blocking` alone: the welcome panel is above the toast and is not in that set.
    //
    // v1.0.0-rc (queue item 30, §1.B — owner ruling 2.3a): that predicate has a THIRD term now, and
    // it is not about mount order at all — the pointer resting ON the card. Q27 covers the seconds
    // the user could not spend; this covers the ones they are demonstrably spending, which is what
    // an ask-first question about twelve photographs needed. Same freeze, same function, one more
    // reason to enter it.
    //
    // NOT CLAMPED, deliberately: a machine that suspends for a minute SHOULD come back to an
    // expired toast — that is what "wall-clock deadline" means, and a per-tick clamp would quietly
    // reintroduce the "linger depends on how often we ran" property this replaces.
    let elapsed_ms = toast_prev
        .get()
        .map(|p| now.saturating_duration_since(p).as_millis() as i32)
        .unwrap_or(0)
        .max(0);
    toast_prev.set(Some(now));
    if app.get_toast_show() {
        let n = toast_spend(toast_left.get(), elapsed_ms, app.get_toast_blocked());
        toast_left.set(n);
        // R36: a card whose act has been taken back clears at once, by every route.
        // (An act of the Library's is live while the Library can take it back, `library_file_ops::offers`.)
        let library_act = crate::library_file_ops::offers(app.get_toast_seq() as u64);
        let act_taken = !library_act
            && ((app.get_toast_undoable() && !history.borrow().move_live(app.get_toast_seq() as u64, &live_dir.borrow()))
                || (app.get_toast_recover() && !history.borrow().has_delete(app.get_toast_seq() as u64)));
        if n <= 0 || act_taken {
            app.set_toast_show(false);
            app.set_toast_more(0); // D1: the toast chain ended → clear the "+N" superseded counter
            toast_counts_unread.set(false); // v0.8.120 (Y43): a TIMED-OUT toast stays unread, so nothing to decrement
            // v0.8.131 (F-P5): a question that timed out is a No — flag AND captured subject. This
            // is the path v0.8.130 relied on `toastcard.hot` unmounting to cover, untested.
            // v1.0.0-rc (item 30, §1.C): and a SILENT one — the user walked away for 20 s, so
            // there is no displacing card to carry a notice and nothing to say it on.
            let _ = support::clear_bulk_ask(app);
        }
    }
}

/// v0.8.155 (D2, owner ruling 2 + Q27): ONE STEP of the notification toast's countdown, in
/// wall-clock milliseconds. `elapsed_ms` is the real time since the previous tick — so the linger is
/// 10 s of clock whether the app is ticking at 62.5 Hz or at the 8 Hz idle rate this wave lets a
/// lingering toast fall back to. `blocked` FREEZES the remaining time rather than pushing a
/// deadline: while a scrim-bearing modal paints over the card its pills are unreachable, and the
/// seconds a user spent blocked from clicking [Recover] must not be charged against the offer.
///
/// v1.0.0-rc (queue item 30, §1.B): `blocked` is also TRUE while the pointer is on the card — the
/// same freeze for the opposite reason (the user is spending those seconds on the offer, not being
/// kept from it). This function is unchanged; only what its caller passes has widened.
pub(crate) fn toast_spend(left_ms: i32, elapsed_ms: i32, blocked: bool) -> i32 {
    if blocked {
        left_ms
    } else {
        left_ms - elapsed_ms.max(0)
    }
}

/// v0.8.33 (M8): drive the two immersive corner-reveal surfaces. Mirrors the toast countdown — a
/// hold (a corner-zone / panel hover, or a cull mutation that pre-armed `chip_left` in the
/// on_set_rating / set_mark_bit callbacks) reloads the shared linger; idle frames tick it down;
/// `> 0` ⇒ the surface is revealed. The CULL CHIP is bottom-right, single-view immersive only
/// (suppressed in compare — state ambiguity). The RAW/JPG PEEK is bottom-left, any immersive.
/// Corner/panel hover flags are computed off the stage TouchArea in ui.rs (the PREFERRED
/// zero-new-hit-surface route) and read back here; the linger is live-tuned via the DEVELOPER
/// slider. Outside a surface's live context the countdown is forced to 0 so a stranded value can
/// never resurface on a mode exit. v0.8.92 (L25): a THIRD surface joins — the fully-off info
/// panel's bottom-right "i"-stub reveal, NORMAL (non-immersive) view, same zone flag + grammar.
pub(crate) fn step_immersive_reveal(
    app: &MainWindow,
    chip_left: &Cell<i32>,
    raw_left: &Cell<i32>,
    info_left: &Cell<i32>, // v0.8.92 (L25): the fully-off info panel's corner-stub reveal
) {
    let imm = app.get_immersive();
    // Glass trial, brief 6: with the fullscreen line the cull card's countdown is the line's (its band
    // feeds `chip-corner-hot`, its controls `chip-panel-hot`), loaded with the line's own linger; the
    // RAW peek has no context (the line carries JPG / RAW and the zoom).
    let line = app.get_fs_line_on();
    let arm = reveal_arm(app);
    // Cull card (bottom-right): only alive in single-view immersive. Held by the corner zone OR
    // hovering the revealed card (v0.8.35: the card now hosts the interactive EXIF action row, so it
    // has panel hover — chip-panel-hot — exactly like the RAW peek's raw-panel-hot below).
    let chip_ctx = imm && !app.get_compare();
    let chip_hot = chip_ctx && (app.get_chip_corner_hot() || app.get_chip_panel_hot());
    let chip_new = if chip_ctx { reveal_linger_step(chip_left.get(), chip_hot, arm) } else { 0 };
    chip_left.set(chip_new);
    app.set_chip_revealed(chip_new > 0);
    // RAW/zoom peek (bottom-left): single-view immersive (its corner hover rides the single-view
    // stage TouchArea, which is unmounted in compare); held by the corner zone OR hovering whichever
    // develop surface is up (`raw-panel-hot` — the panel, or since v0.8.98 the magnifier stub).
    // v0.8.97: …and only while the develop panel EXISTS. The Hidden cell gives that panel its first
    // hidden state, and its mount gate carries `raw-open`, so without this term the countdown would
    // run — and `raw-revealed` go true — over a panel that cannot mount. Mirrors `info_ctx` below.
    // v0.8.98 (v0.8.97-audit C13): deliberately NO `raw-min` term. Parked is not gone — the hover
    // arms the peek and the MAGNIFIER STUB is what mounts (its .slint gate grew the same
    // `raw-revealed || raw-reveal-eff-i` disjunct the panel carries), so one click expands. Before
    // that the countdown ran with nothing at either end of it: a silent nothing, the L25 class.
    let raw_ctx = chip_ctx && app.get_raw_open() && !line;
    let raw_hot = raw_ctx && (app.get_raw_corner_hot() || app.get_raw_panel_hot());
    let raw_new = if raw_ctx { reveal_linger_step(raw_left.get(), raw_hot, arm) } else { 0 };
    raw_left.set(raw_new);
    app.set_raw_revealed(raw_new > 0);
    // v0.8.92 (L25): the FULLY-OFF info panel's "i"-stub reveal (bottom-right): NORMAL view only —
    // it consumes the SAME corner-zone flag the immersive cull chip does (chip-corner-hot, one zone
    // one flag; the `imm` split makes the two consumers mutually exclusive) and is alive only while
    // the panel is fully off via Settings (`!info_open` — the minimized stub already covers every
    // other state) AND out of compare (`!compare` — v0.8.92-audit: compare mounts over the single-
    // view stage and its corner TouchArea unmounts, exactly as the two sibling reveal surfaces above
    // gate; without this a stub revealed at the compare edge floats over the A/B split). Held by the
    // zone OR hovering the revealed stub (info-stub-hot, the raw-panel-hot pattern); outside its
    // context the countdown is forced to 0, same as the two surfaces above.
    let info_ctx = !imm && !app.get_info_open() && !app.get_compare();
    let info_hot = info_ctx && (app.get_chip_corner_hot() || app.get_info_stub_hot());
    let info_new = if info_ctx { reveal_linger_step(info_left.get(), info_hot, arm) } else { 0 };
    info_left.set(info_new);
    app.set_info_revealed(info_new > 0);
}

/// Glass trial, brief 6: the ticks a reveal of the fullscreen cull surface lingers. With the fullscreen
/// line (the new glass chosen, single-view fullscreen) the "Fullscreen line lingers" row's; otherwise today's
/// `reveal_linger_frames(reveal-linger-sec)`, unchanged. ONE function for the tick and for every mark
/// change that arms the countdown (through `Shared::arm_cull_reveal`), so the line has one owner of its countdown.
pub(crate) fn reveal_arm(app: &MainWindow) -> i32 {
    if app.get_fs_line_on() {
        app.get_glass_line_linger().max(1)
    } else {
        reveal_linger_frames(app.get_reveal_linger_sec())
    }
}

// ── v0.9.69 (OWNER RULING §8b): `step_mac_bar_reveal` IS RETIRED ────────────────────────────────
// The fourth reveal surface — the immersive TOP-EDGE band that slid Falcon's 44 px bar, traffic
// lights included, back over the photograph — is deleted, along with `support::mac_bar_reveal_ctx`,
// the `bar-revealed` / `top-edge-hot` properties and the stage TouchArea's `top-hot` zone. The three
// v0.8.33/v0.8.92 CORNER reveals are untouched: they, and `reveal_linger_step`, are unchanged.
//
// WHY, in the owner's terms: a mac fullscreen already has a way to reach the window controls, and it
// is the system's own auto-revealing strip. v0.9.67 spent the round emptying that strip and then
// building a Falcon-shaped replacement for it; §8b decouples the two instead — OS fullscreen with
// the chrome UP is the maximize workspace (Falcon's bar, permanently visible, every button live),
// and TRUE IMMERSIVE gives the strip back to macOS with the real lights in it.
//
// AND IT IS THE CLICK DEFECT'S OWN MECHANISM. The tester reported a fullscreen bar whose traffic
// lights worked while Settings / Review / the rest were "visible and NOT clickable". That state is
// this reveal, exactly: the revealed bar was mounted for its LOOK only — every input gate inside it
// reads `!root.immersive` (see main_window.slint's own note: "a place for the OS's own buttons to
// be, not a second route into Falcon's controls") — while the three lights are AppKit `NSView`s that
// no Slint gate can reach. Retiring the reveal deletes the only state in which Falcon can show a bar
// it will not let the user press. See the round record for the mechanisms this rules OUT.

/// v0.8.93 (ruling 1): THE i-key dispatch body — ONE implementation, called by the keyboard handler
/// and by the rig test, so what the tests prove is literally what the keyboard runs.
///
/// While the panel is ON this is the v0.8.92 behaviour unchanged (flip `info-min`). While it is
/// FULLY-OFF the key stops being a dead end (L25 / VISUAL-THINKERS): it PROGRAMMATICALLY ARMS the
/// existing bottom-right corner reveal — the same `info_left` countdown `step_immersive_reveal`
/// drives for the hover zone, loaded with the same `reveal_linger_frames(reveal-linger-sec)` the
/// cull-chip mutation arms use (photo_marks.rs on_set_rating / set_mark_bit). No parallel timer, no new
/// timing constant: the stub lingers, hovering it holds it, and it fades exactly like the hover
/// reveal. `info-revealed` is set true here so the stub is up in the SAME frame as the keypress
/// (the tick would otherwise take one frame) — and so an immediate second press sees it.
///
/// The armed countdown DIES on the compare/immersive edges by construction: it IS `info_left`, and
/// the tick force-expires that Cell whenever `info_ctx` is false (rig-tested both ways).
///
/// v0.8.98: `panel_min_seen` is threaded through for the RestoreExpanded arm only — a recovery is not
/// an arrangement, so it must not bank anything into the open folder's memory (see
/// `apply_panels_restore`). The other three arms never touch it: SetMin IS a per-panel arrangement
/// and must record exactly as before.
pub(crate) fn apply_info_key(
    app: &MainWindow,
    info_left: &Cell<i32>,
    panel_min_seen: &Cell<(bool, bool, i32)>,
) {
    // Glass trial, step 3 (branch `claude/glass-trial`): while the Pills layout shows (the switch on,
    // "Panels: Pills", the normal view), the key toggles the right pill and the opened panel, and from
    // the pill it always opens the panel. Everything else is the dispatch below, unchanged. Lane G, G2: A/B
    // Compare too, where the right pill now stands for the info side as in the normal view.
    if app.get_glass_on() && app.get_glass_pills() && !app.get_immersive() && app.get_info_open() {
        let (min, view) = crate::glass_trial::pills_info_key(app.get_info_min(), app.get_info_view());
        app.set_info_view(view);
        app.set_info_min(min);
        return;
    }
    match support::info_key_action(
        app.get_info_open(),
        app.get_info_min(),
        app.get_info_revealed(),
        app.get_immersive(),
        app.get_compare(),
    ) {
        support::InfoKeyAction::SetMin(m) => app.set_info_min(m),
        support::InfoKeyAction::ArmReveal => {
            info_left.set(reveal_linger_frames(app.get_reveal_linger_sec()));
            app.set_info_revealed(true);
        }
        // The SAME restore the revealed stub's click performs (main_window.slint's stub TouchArea
        // calls `restore-panels`, which lands in the very body below): one recovery semantic, every
        // input route (L18). v0.8.97 (ruling 4): that recovery now brings the develop panel back too.
        // v0.8.98: …and it is INVISIBLE to the per-folder recorder — see `apply_panels_restore`.
        support::InfoKeyAction::RestoreExpanded => photo_details::apply_panels_restore(app, panel_min_seen),
        support::InfoKeyAction::Nothing => {}
    }
}

/// One entry in the unified events / notifications centre (top-right bell).
pub(crate) struct NotifEntry {
    pub(crate) text: String,
    pub(crate) kind: i32,     // severity: 0 info / 1 success / 2 warn / 3 error
    pub(crate) reveal_path: String, // ABSOLUTE result-folder path for a "Show" button ("" = none) — captured at
    // creation so a historical event opens the folder it happened in, not the folder open now
    pub(crate) undoable: bool, // this result armed a move record → an "Undo" button on the toast and the row
    // D2 (W4): a shot index for a "Resume" button on the toast (-1 = none) — the resume-at-last-
    // shot ask on folder open. It rides the PERSISTED events-panel row too: `rebuild_notif_model`
    // copies it (`operation_notices::rebuild_notif_model`) and the row mounts its own Resume button
    // (main_window.slint, `if row.jump-to >= 0`). v0.8.105 (W15): this comment used to end
    // "Toast-only (the events-panel row doesn't carry it; it goes stale)", which had been false
    // since the row shipped — and `toast_pick`'s ladder LEANS on the persisted row when it demotes
    // the resume ask below a warn, so a reader checking that premise found it denied here.
    pub(crate) jump_to: i32,
    // R6 (Date taken sort): that photo's name. `jump_to` only says an offer stands: the order can
    // change on its own after the offer, so the button finds the photo by this at the click.
    pub(crate) jump_name: String,
    // v0.8.104 (Round-A C12): an "Open Settings" pill on the toast. The A4 boot-failure notice's own
    // recovery (Settings → Output colour gamut → Load profile…) had to be RECALLED from the one
    // surface every affected user sees, because the toast carries no route at all — H6 / §14.4
    // "affordance visible, not recalled". Owner ruling: the pill opens Settings PLAINLY — no deep
    // link or scroll-to-section.
    pub(crate) panel_button: Option<PanelButton>,
    /// Only double-conversion warnings carry this display action. Its live section gates both pills.
    pub(crate) acm_key: String,
    // v0.8.120 (design-sweep O5): a "Recover" pill — the delete result's own action, on the toast
    // AND on the persisted events row (gated there by the live `can-recover`, see below). Set only
    // by the delete path; every other entry leaves it false, the `panel_button` discipline. The
    // pill takes this row's own record, by `seq`, so an older row's works out of order.
    pub(crate) recover: bool,
    // v0.8.120 (design-sweep O6): the folder this event was created in ("" = not folder-scoped).
    // `jump_to` is a raw shot index with no folder identity, and `notif_log` is never cleared on a
    // folder swap — so an events row saying "You were at DSC_0912.NEF last time — resume?" kept a
    // fully live Resume pill after the user opened a DIFFERENT folder, and clicking it silently
    // jumped THAT folder to index 47 (an unrelated photo), losing the photographer's place with no
    // undo and no way to tell what happened. Both surfaces that can act on `jump_to` now resolve it
    // through `resume_target` below.
    pub(crate) dir: String,
    // ── v0.8.186 (U3): THE LINKAGE KEY ───────────────────────────────────────────────────────
    // The act stamp (`support::Act::seq`) of the history entry this row DESCRIBES — `None` for
    // every row that describes no reversible act, which is most of them. The owner's ruling: the
    // Undo button and the event row it would reverse must be visibly the same thing ("a blue rim
    // around the same undo button in the events panel and the corresponding notification"), and
    // a shared stamp is the only key that survives the row list being re-ordered, trimmed to 50,
    // or partly dismissed. The tick matches it against the live undo/redo target and publishes
    // ONE row index per direction (`support::seq_row_index` → `undo-target-row` /
    // `redo-target-row`); no row carries rim state of its own (L44: one publisher).
    //
    // WRITERS, exhaustively (the census this comment exists to keep honest): the delete result
    // (`delete_result_entry`), the move result (the op-result drain in `operation_notices::step_notifs`, tagged only while
    // it armed a record), and `operation_notices::say_edit_result`'s panel-row arm, which carries the stamp of
    // the act whose reversal it is announcing. Everything else leaves it `None` — the
    // `panel_button` discipline.
    pub(crate) seq: Option<u64>,
    // Delete round (R29): this is about a delete, and the stamp of its press, whatever route it went by (a
    // for-good delete has no `seq`). Its card has no "+N". See `clean_delete`.
    pub(crate) delete_press: Option<u64>,
    // Delete round (R29, R35): the small picture of the one photo this names, from the strip's thumbnail at
    // the press, for its card. Memory only. A row that folds hands it to its line ([`Fold`]).
    pub(crate) picture: Option<slint::Image>,
    // Delete round (R32, R33): this row folds, a run of deletes one at a time or a selection's photos.
    pub(crate) fold: Option<Fold>,
    // Delete round, R48 (owner, 11 November 2026: "2 B just make sure the notification is still there even
    // though the bell doesn't light up"): a clean Move rejected or Undo move. Its card and its row are as any
    // success's; only the bell's light and count leave it out. Set only by `op_result_notification`.
    pub(crate) clean_move: bool,
    // The entry goes ONLY into the bell's list, with no card of its own, so the card on screen stays (the owner, 13
    // December 2026, of the Library's "Select new / edited" whose answer comes while another card shows: "the message
    // goes only into the list of notifications, so that card stays and keeps acting on the photos it was about"). It
    // lights the bell and counts as unread as any other entry. Set only by [`note_in_list`].
    pub(crate) list_only: bool,
    pub(crate) created: Instant,
    /// The entry's own number, one per entry made in this run ([`next_key`]): its row in the events centre is known
    /// by it, so the list is written in place (`rebuild_notif_model`).
    pub(crate) key: u32,
}

/// A new entry's [`NotifEntry::key`].
fn next_key() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl NotifEntry {
    /// Base constructor: `reveal_path`/`undoable`/`jump_to`/`panel_button` default to "no button"
    /// (""/false/-1/None). Prefer the severity-named shortcuts below; use `with_resume` for the
    /// Resume-button toasts and `with_open_settings` for the colour-profile failure notice.
    pub(crate) fn new(text: impl Into<String>, kind: i32, created: Instant) -> Self {
        NotifEntry {
            text: text.into(),
            kind,
            reveal_path: String::new(),
            undoable: false,
            jump_to: -1,
            jump_name: String::new(),
            panel_button: None,
            acm_key: String::new(),
            recover: false,
            dir: String::new(),
            seq: None,
            delete_press: None,
            picture: None,
            fold: None,
            clean_move: false,
            list_only: false,
            created,
            key: next_key(),
        }
    }
    /// R29, R30: this is a clean delete's result: the stamp of its press. It asks for no attention: it never
    /// feeds the bell, its card is short, a newer press overtakes it, and it never takes the card from a
    /// red or amber line.
    pub(crate) fn clean_delete(&self) -> Option<u64> {
        self.delete_press.filter(|_| self.kind < 2)
    }
    /// Info toast/event (kind 0).
    pub(crate) fn info(text: impl Into<String>, created: Instant) -> Self {
        Self::new(text, 0, created)
    }
    /// Success toast/event (kind 1).
    pub(crate) fn success(text: impl Into<String>, created: Instant) -> Self {
        Self::new(text, 1, created)
    }
    /// Warning toast/event (kind 2).
    pub(crate) fn warn(text: impl Into<String>, created: Instant) -> Self {
        Self::new(text, 2, created)
    }
    /// Error toast/event (kind 3).
    pub(crate) fn error(text: impl Into<String>, created: Instant) -> Self {
        Self::new(text, 3, created)
    }
    /// Attach a shot index for a "Resume" button (toast-only; the events row lets it go stale). Builder.
    pub(crate) fn with_resume(mut self, idx: i32, name: &str) -> Self {
        self.jump_to = idx;
        self.jump_name = name.to_string();
        self
    }
    /// v0.8.104 (C12): attach the "Open Settings" pill — the recovery route for a failure whose fix
    /// lives in Settings. Both the toast and its saved event row carry the button.
    pub(crate) fn with_open_settings(mut self) -> Self {
        self.panel_button = Some(PanelButton::OpenSettings);
        self
    }
    /// The "Close anyway" pill: the entry of a close that waits for the Library's saves (`library_notices.rs`), which
    /// carries its notice's button in the bell's list for as long as the wait lasts. Builder.
    pub(crate) fn with_close_anyway(mut self) -> Self {
        self.panel_button = Some(PanelButton::CloseAnyway);
        self
    }
    /// v0.8.120 (design-sweep O6): tag the entry with the folder it was created in, so a
    /// folder-scoped action (`jump_to`, `recover`) can be withdrawn once that folder is no longer
    /// open. Builder.
    pub(crate) fn in_dir(mut self, dir: &str) -> Self {
        self.dir = dir.to_string();
        self
    }
    /// v0.8.120 (design-sweep O5): attach the delete result's "Recover" pill. Builder.
    pub(crate) fn with_recover(mut self) -> Self {
        self.recover = true;
        self
    }
    /// v0.8.186 (U3): tag this row with the act stamp it describes, so the undo/redo rims can find
    /// it. See the field's own note for the writer census. Builder.
    pub(crate) fn with_seq(mut self, seq: u64) -> Self {
        self.seq = Some(seq);
        self
    }
    /// The entry goes only into the bell's list, never on a card ([`NotifEntry::list_only`]). Builder.
    pub(crate) fn list_only(mut self) -> Self {
        self.list_only = true;
        self
    }
    /// R29: this is about the delete of that press. Builder.
    pub(crate) fn about_delete(mut self, press: u64) -> Self {
        self.delete_press = Some(press);
        self
    }
    /// R32, R33: the row's words, Recover and stamp, from what of its fold is still gone. A run of one, or a
    /// selection with one photo left, reads by name as an ordinary row. A run of two or more says how many and
    /// names none of them: its `seq` is `None`, so the pinned row names what Ctrl+Z takes back (R38). A
    /// selection says how many, with a Recover for all of them on the row. With nothing left, only while the
    /// panel is open (R37), the words stand and offer nothing.
    pub(crate) fn refold(&mut self) {
        let Some(fold) = &self.fold else { return };
        let live: Vec<&FoldLine> = fold.lines.iter().filter(|l| !l.recovered).collect();
        let Some(newest) = live.first() else {
            self.recover = false;
            self.seq = None;
            return;
        };
        let folded = fold.lines.len() >= 2;
        match fold.kind {
            FoldKind::Run { to_bin } => {
                self.text = match (folded, to_bin) {
                    (true, true) => platform::sent_run_text(live.len()),
                    (true, false) => platform::deleted_many_text(platform::GoneFrom::Drive, live.len()),
                    (false, true) => platform::sent_one_text(&newest.subject),
                    (false, false) => platform::deleted_one_text(platform::GoneFrom::Drive, &newest.subject),
                };
                self.seq = if folded { None } else { newest.seq };
                self.recover = !folded && newest.seq.is_some();
            }
            FoldKind::Selection { seq } => {
                self.text = if live.len() >= 2 { platform::sent_selected_text(live.len()) } else { platform::sent_one_text(&newest.subject) };
                self.seq = Some(seq);
                self.recover = true;
            }
        }
        self.created = newest.created;
    }
}

/// R34: how many of a fold's newest lines show when it opens, and how many more "Show {n} more" adds.
pub(crate) const FOLD_LINES_SHOWN: usize = 50;

/// R32, R33 (Delete round). The owner: "ignored delete messages should not keep counting up (consider folding
/// into an expandable notification card like deleted n photos [expand]-> show each one)", and of the layout,
/// "A fits the notification panel better as everything there is a vertical list". A row that lists its
/// photos under an arrow: a run, the top row of the list while clean deletes one at a time keep landing on it,
/// or a selection deleted together ("2 can use the foldable notification"). Still one row per log entry,
/// because `notif-dismiss(i)` and the rims index the log, and the lines are the fold's own.
pub(crate) struct Fold {
    pub(crate) kind: FoldKind,
    /// Newest first: a run's deletes, or a selection's photos in its order.
    pub(crate) lines: Vec<FoldLine>,
    /// R34: what the panel opens it by, its first press's stamp. Never a row index: a row above it can go.
    pub(crate) id: u64,
    pub(crate) open: bool,
    /// How many of the newest lines the open fold shows.
    pub(crate) shown: usize,
    /// The open fold's lines as the panel has them. Changed only by insert, remove and `set_row_data`, so the
    /// times change in place and a hovered Recover doesn't bounce (R34). A closed fold
    /// gets a new, empty one.
    pub(crate) model: Rc<slint::VecModel<NotifLine>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoldKind {
    /// Clean deletes one at a time, in the row's folder. `to_bin`: each went to the bin, with a record. It's
    /// in the run key, so a "Deleted … for good" never joins a "Sent …" (R32).
    Run { to_bin: bool },
    /// A selection that went to the bin together: one record, with this stamp. A line brings back its own
    /// photo, and Ctrl+Z all that's left of it in one press (R33).
    Selection { seq: u64 },
}

/// One photo in a fold.
pub(crate) struct FoldLine {
    /// The record its Recover takes: a run line's own, or the selection's. `None`: it went for good (R39).
    pub(crate) seq: Option<u64>,
    /// Which line it is in its fold: a run's press stamps, a selection's places.
    pub(crate) key: u64,
    pub(crate) name: String,
    /// How a message names it, with the pair's label when both files went.
    pub(crate) subject: String,
    /// R35: the strip's thumbnail, cloned at the press, a blank tile if it hadn't loaded. Memory only, and
    /// dropped with the line.
    pub(crate) picture: slint::Image,
    pub(crate) created: Instant,
    /// R37: brought back with the panel open. Nothing counts it, and it shows, dimmed, until the panel closes,
    /// so the next line can't slide under the pointer.
    pub(crate) recovered: bool,
}

impl Fold {
    /// What a clean result folds into, from its job's report, with the pictures its press held, by photo.
    pub(crate) fn from_seed(seed: crate::file_queue::FoldSeed, seq: u64, pictures: &mut Vec<(String, slint::Image)>, now: Instant) -> Self {
        let mut picture = |name: &str| pictures.iter().position(|(n, _)| n == name).map_or_else(slint::Image::default, |at| pictures.remove(at).1);
        let line = |seq: Option<u64>, key: u64, name: String, subject: String, picture: slint::Image| FoldLine { seq, key, name, subject, picture, created: now, recovered: false };
        let (kind, lines) = match seed {
            crate::file_queue::FoldSeed::One { name, subject, to_bin } => {
                let pic = picture(&name);
                (FoldKind::Run { to_bin }, vec![line(to_bin.then_some(seq), seq, name, subject, pic)])
            }
            crate::file_queue::FoldSeed::Selection(photos) => (
                FoldKind::Selection { seq },
                photos.into_iter().enumerate().map(|(at, (name, subject))| {
                    let pic = picture(&name);
                    line(Some(seq), at as u64, name, subject, pic)
                }).collect(),
            ),
        };
        Self { kind, lines, id: seq, open: false, shown: FOLD_LINES_SHOWN, model: Default::default() }
    }

    /// R34: the arrow shows from two lines; a row of one is an ordinary row.
    pub(crate) fn folds(&self) -> bool {
        self.lines.len() >= 2
    }

    /// The fold has changed: at one line or none it isn't open any more ("cleared when 2 becomes 1"), and a
    /// closed fold keeps no lines for the panel.
    fn settle(&mut self) {
        if !self.folds() {
            self.close();
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.shown = FOLD_LINES_SHOWN;
        self.model = Default::default();
    }

    /// R34: the open fold's lines as the panel shows them, newest first, by insert, remove and `set_row_data`.
    /// The two lists agree in order, so dropping what's gone leaves what stays in place, and what's new goes in
    /// where it belongs. A line is rewritten only when it has changed: its picture never does, and two empty
    /// images are never equal, so it isn't compared.
    pub(crate) fn sync_lines(&self, now: Instant, here: bool) {
        use slint::Model;
        let want: Vec<NotifLine> = self.lines.iter().take(self.shown).map(|l| {
            let (title, tag) = support::label_parts(&l.subject, &l.name);
            NotifLine {
                key: l.key as i32,
                seq: l.seq.map_or(-1, |s| s as i32),
                name: l.name.as_str().into(),
                title: title.into(),
                tag: tag.into(),
                when: rel_time(l.created, now).into(),
                picture: l.picture.clone(),
                recover: here && l.seq.is_some(), // R39: `line.recover = e.dir == live_dir`
                recovered: l.recovered,
            }
        }).collect();
        let keys: HashSet<i32> = want.iter().map(|l| l.key).collect();
        let mut at = 0;
        while at < self.model.row_count() {
            if self.model.row_data(at).is_some_and(|have| keys.contains(&have.key)) {
                at += 1;
            } else {
                self.model.remove(at);
            }
        }
        let same = |a: &NotifLine, b: &NotifLine| {
            (a.key, a.seq, &a.name, &a.title, &a.tag, &a.when, a.recover, a.recovered) == (b.key, b.seq, &b.name, &b.title, &b.tag, &b.when, b.recover, b.recovered)
        };
        for (at, line) in want.into_iter().enumerate() {
            match self.model.row_data(at) {
                Some(have) if have.key == line.key => {
                    if !same(&have, &line) {
                        self.model.set_row_data(at, line);
                    }
                }
                _ => self.model.insert(at, line),
            }
        }
    }
}

/// R32: a clean delete of one photo joins the run on top of the list: the same folder, the same kind, to the
/// bin or for good, and nothing else has landed on top since. Anything else is a row of its own, which ends
/// the run: stars and arrows raise no row, so they never do, and time doesn't. A row that folds hands its
/// picture to its line, as the card has had it.
pub(crate) fn join_or_push(log: &mut VecDeque<NotifEntry>, mut e: NotifEntry) {
    if e.fold.is_some() {
        e.picture = None;
    }
    let joins = match (&e.fold, log.front()) {
        (Some(Fold { kind: kind @ FoldKind::Run { .. }, lines, .. }), Some(top)) => {
            lines.len() == 1 && top.dir == e.dir && top.fold.as_ref().is_some_and(|f| f.kind == *kind)
        }
        _ => false,
    };
    let Some(line) = joins.then(|| e.fold.take().and_then(|mut f| f.lines.pop())).flatten() else {
        log.push_front(e);
        return;
    };
    let Some(top) = log.front_mut() else { return };
    if let Some(fold) = &mut top.fold {
        fold.lines.insert(0, line);
        fold.lines.truncate(support::FILE_HISTORY_CAP); // R39: lines with no record have a cap of their own
    }
    top.refold();
}

/// Lines leave their folds, and a fold with none left goes. `ghost`: they stay, dimmed, until the panel
/// closes (R37). A row that doesn't fold is left to `rest`.
fn lines_leave(log: &mut VecDeque<NotifEntry>, gone: impl Fn(&FoldLine) -> bool, ghost: bool, rest: impl Fn(&mut NotifEntry)) {
    for e in log.iter_mut() {
        let Some(fold) = &mut e.fold else {
            rest(e);
            continue;
        };
        let before = fold.lines.len();
        let changed = if ghost {
            fold.lines.iter_mut().filter(|l| !l.recovered && gone(l)).map(|l| l.recovered = true).count() > 0
        } else {
            fold.lines.retain(|l| !gone(l));
            fold.lines.len() != before
        };
        if changed {
            fold.settle();
            e.refold();
        }
    }
    log.retain(|e| e.fold.as_ref().is_none_or(|f| !f.lines.is_empty()));
}

/// R33, R36, R37: a delete has been taken back, by a Recover, a line's own or Ctrl+Z. The bell list is what's
/// still gone, so its line leaves its fold and the count drops, and a row with no line left goes. With the
/// panel open the line stays, dimmed, reading "Recovered", until the panel closes ([`purge_recovered`]).
/// `photo` is the one photo of a selection a line brought back. A row that doesn't fold stops offering it,
/// as ever ([`retire_row_offer`]).
pub(crate) fn taken_back(log: &mut VecDeque<NotifEntry>, seq: u64, photo: Option<&str>, panel_open: bool) {
    lines_leave(log, |l| l.seq == Some(seq) && photo.is_none_or(|p| l.name == p), panel_open, |e| {
        if e.seq == Some(seq) {
            e.recover = false;
            e.undoable = false;
        }
    });
}

/// R37: the panel has closed, so the lines brought back while it was open go now. `true`: something went.
pub(crate) fn purge_recovered(log: &mut VecDeque<NotifEntry>) -> bool {
    if !log.iter().any(|e| e.fold.as_ref().is_some_and(|f| f.lines.iter().any(|l| l.recovered))) {
        return false;
    }
    lines_leave(log, |l| l.recovered, false, |_| {});
    true
}

/// R34: "all collapse on a panel open".
pub(crate) fn collapse_folds(log: &mut VecDeque<NotifEntry>) {
    for fold in log.iter_mut().filter_map(|e| e.fold.as_mut()) {
        if fold.open {
            fold.close();
        }
    }
}

/// R34: a fold's arrow, by its id: open it with its newest lines, or close it. Several can be open. `false`:
/// no such fold, or one with nothing to open.
pub(crate) fn toggle_fold(log: &mut VecDeque<NotifEntry>, id: u64) -> bool {
    let Some(fold) = log.iter_mut().filter_map(|e| e.fold.as_mut()).find(|f| f.id == id && f.folds()) else { return false };
    if fold.open {
        fold.close();
    } else {
        fold.open = true;
    }
    true
}

/// R34: "Show 50 more" under an open fold.
pub(crate) fn show_more_lines(log: &mut VecDeque<NotifEntry>, id: u64) -> bool {
    let Some(fold) = log.iter_mut().filter_map(|e| e.fold.as_mut()).find(|f| f.id == id && f.open) else { return false };
    fold.shown += FOLD_LINES_SHOWN;
    true
}

/// R33: what a fold line's Recover takes back. A run's line is its own delete, and so is a selection's line when
/// its photo is all that's left of it. Otherwise that one photo is split off into a record of its own, under a
/// new `stamp`, and the second value is the photo, so its line leaves the selection's fold. `None`: no such
/// record, a photo it doesn't hold, or another folder, where a line offers nothing (R39).
pub(crate) fn line_recover_target(history: &RefCell<support::FileHistory>, seq: u64, photo: &str, live_dir: &str, stamp: impl FnOnce() -> u64) -> Option<(u64, Option<String>)> {
    let split = {
        let hist = history.borrow();
        let record = hist.delete_by_seq(seq).filter(|r| support::recover_offer_live(&r.dir, live_dir))?;
        let left: Vec<&str> = record.outcome.get().map_or_else(Vec::new, |o| o.left.iter().map(|p| p.name.as_str()).collect());
        match &left[..] {
            _ if record.photos == 0 => false,
            [only] if *only == photo => false,
            many if many.contains(&photo) => true,
            _ => return None,
        }
    };
    if !split {
        return Some((seq, None));
    }
    let stamp = stamp();
    history.borrow_mut().split_photo(seq, photo, stamp).then(|| (stamp, Some(photo.to_string())))
}

/// R38: the line that wears Undo's rim, by its delete's stamp: in an open run, where its row names none of
/// its deletes. −1: no open line shows it, and then the pinned row names it. A fold stays open behind a closed
/// panel until the next open collapses it, so `panel_open` keeps the pinned row's words ready for that open.
pub(crate) fn line_rim(log: &VecDeque<NotifEntry>, target: Option<u64>, panel_open: bool) -> i32 {
    let Some(target) = target.filter(|_| panel_open) else { return -1 };
    let shows = log.iter().filter_map(|e| e.fold.as_ref()).any(|f| {
        matches!(f.kind, FoldKind::Run { .. }) && f.open && f.lines.iter().take(f.shown).any(|l| !l.recovered && l.seq == Some(target))
    });
    if shows { target as i32 } else { -1 }
}

/// v0.8.121 (Round-B fix F23a = audit A15): the delete result's events-centre ENTRY, as a pure fn.
///
/// The construction used to be inline in `on_delete_recycle`, a closure the tipgeom rig cannot
/// install (it boots a window with zero callback wiring), so the guarding test hand-built its own
/// `NotifEntry` and its stated falsifier — "drop `.with_recover()` from the delete push" — left the
/// suite green. That is the exact L28 shape `custom_icc_boot_apply` was extracted to close.
///
/// The rules, in one place: SEVERITY follows `fail` and the OFFER follows `can_recover`, and since
/// v0.8.131 (F-P11) those are INDEPENDENT. A clean recycle is a success (kind 1) with a Recover; a
/// total failure is an error (kind 3) with none; and a PARTIAL is now an error that still offers
/// Recover, because the caller re-stats the batch and hands us the subset that really reached the
/// bin. The old wording said a partial "offers nothing … cannot know which files a (0, N) partial
/// left in the bin" — that was true only while nobody looked, and looking is one `symlink_metadata`
/// per file. Every entry is tagged with the folder it ran in.
///
/// v0.8.186 (U3): `seq` is the delete record's own act stamp, and it rides the entry for exactly
/// the same reason the Recover pill does — it is the row that DESCRIBES the reversible act, so it
/// is the row the undo rim belongs on. Not when nothing was recorded (`can_recover` false):
/// there is no act to point at, and a rim on a row whose recovery is gone would be a lie.
///
/// R29, R30: `fail` is how many photos are still in the folder, so nothing failed is a clean delete,
/// whatever route it went by. It remembers its press (`NotifEntry::clean_delete`), the stamp this takes.
pub(crate) fn delete_result_entry(
    msg: impl Into<String>,
    fail: usize,
    dir: &str,
    can_recover: bool,
    seq: u64,
    created: Instant,
) -> NotifEntry {
    let mut ev = NotifEntry::new(msg, if fail > 0 { 3 } else { 1 }, created).in_dir(dir).about_delete(seq);
    if can_recover {
        ev = ev.with_recover().with_seq(seq);
    }
    ev
}

/// What the card is, for what's said over it. `toast-role` on the window. R29, R30: a clean delete's card
/// isn't a superseded notification, and R36: any Del clears a "Recovered" card.
pub(crate) const CARD_CLEAN_DELETE: i32 = 1;
pub(crate) const CARD_RECOVERED: i32 = 2;

/// R36: a clean Recover's say, when its landing is over. Nothing if the photo is there to be seen. If the
/// person has moved on, a short card names it, as the strip alone doesn't. It's no row: the bell list is
/// what's still gone. With the panel open a card couldn't be read, and a red or amber line holds its seconds.
pub(crate) fn say_recovered(app: &MainWindow, words: &str, on_screen: bool, toast_counts_unread: &Cell<bool>, toast_left: &Cell<i32>) {
    if on_screen || app.get_notif_open() || (app.get_toast_show() && app.get_toast_kind() >= 2) {
        return;
    }
    crate::show_transient_toast(app, toast_counts_unread, toast_left, words, support::RECOVERED_CARD_MS);
    app.set_toast_role(CARD_RECOVERED);
}

/// R17, R36: a clean Recover's landing is over, whether its photo landed or not (`named` is what the
/// landing took, or what nothing landed on). The working message goes only now, as the person has been
/// waiting for the photo and not for the file, and then the Recover says so if the photo isn't there to be
/// seen. `at` is the list on screen, the photo on screen and Compare's two halves if it's open.
pub(crate) fn recover_over(
    app: &MainWindow,
    named: Option<crate::support::Named>,
    at: (&[Shot], usize, Option<(usize, usize)>),
    working_said: &RefCell<Option<(u64, String)>>,
    log: &RefCell<VecDeque<NotifEntry>>,
    model: &slint::VecModel<NotifRow>,
    now: Instant,
    live_dir: &str,
    toast_left: &Cell<i32>,
    toast_counts_unread: &Cell<bool>,
) {
    let Some(crate::support::Named { files, clean: Some(clean), .. }) = named else { return };
    let said = working_said.borrow_mut().take();
    if let Some((_, text)) = said {
        retire_working_message(app, &text, log, model, now, live_dir, toast_left, toast_counts_unread);
    }
    let on_screen = support::recovered_on_screen(&files, at.0, at.1, at.2);
    say_recovered(app, &clean.words, on_screen, toast_counts_unread, toast_left);
}

/// R6, R45: the photo on screen changed at a delete's or a Recover's landing, so it shows its preview at once
/// and sharpens in place, even zoomed on Always sharp (`support::on_preview_landing`). The hold stays for
/// arrows. `was_on` and `now_on` are the photo on screen either side of the landing.
pub(crate) fn note_preview_landing(landing: &RefCell<Option<String>>, was_on: Option<String>, now_on: Option<String>) {
    if now_on != was_on {
        *landing.borrow_mut() = now_on;
    }
}

/// R36: any Del clears a "Recovered" card, at the press: that photo may be the one going.
pub(crate) fn clear_recovered_card(app: &MainWindow, toast_left: &Cell<i32>) {
    if app.get_toast_show() && app.get_toast_role() == CARD_RECOVERED {
        toast_left.set(0);
        app.set_toast_show(false);
    }
}

/// Delete round (R9): a delete's result, folded with what history knows by then. A Ctrl+Z can take the
/// record before its result is folded, and then a lit Recover would do nothing. The clean "Sent" goes
/// with it, so the person reads only that the photo came back. A failure still speaks, with no pill.
/// `false` drops the entry.
pub(crate) fn delete_result_still_true(entry: &mut NotifEntry, history: &crate::support::FileHistory) -> bool {
    if !entry.recover || entry.seq.is_some_and(|s| history.has_delete(s)) {
        return true;
    }
    entry.recover = false;
    entry.kind >= 2
}

/// Delete round: this act has been taken back, or can't be any more, so its own row stops offering it.
/// Every other row keeps its own. A line about it in a fold leaves at once (R32: a line's life is its
/// record's), as the bin check's amber line now says it can't come back.
pub(crate) fn retire_row_offer(log: &mut VecDeque<NotifEntry>, seq: u64) {
    lines_leave(log, |l| l.seq == Some(seq), false, |e| {
        if e.seq == Some(seq) {
            e.recover = false;
            e.undoable = false;
        }
    });
}

/// R17: a job's working message goes when the job has reported, or for a clean Recover when its photo has
/// landed ([`recover_over`]). A result raises its own card or row the same tick, and a Recover that says
/// nothing must not leave "Recovering…" standing. It may be a row (the panel was open, `say_edit_result`) or
/// the card, and only the card still showing these words goes.
pub(crate) fn retire_working_message(
    app: &MainWindow,
    text: &str,
    log: &RefCell<VecDeque<NotifEntry>>,
    model: &slint::VecModel<NotifRow>,
    now: Instant,
    live_dir: &str,
    toast_left: &Cell<i32>,
    toast_counts_unread: &Cell<bool>,
) {
    let was = log.borrow().len();
    log.borrow_mut().retain(|e| !(e.kind == 0 && e.seq.is_none() && e.text == text));
    if log.borrow().len() != was {
        rebuild_notif_model(model, &log.borrow(), now, live_dir);
    }
    if app.get_toast_show() && !toast_counts_unread.get() && app.get_toast_text() == text {
        toast_left.set(0);
        app.set_toast_show(false);
    }
}

/// v0.8.120 (design-sweep O6): the ONE folder-identity rule both Resume surfaces resolve through —
/// the transient toast and the persisted events row (L27: one helper, every re-target edge).
/// An entry with no folder tag (`""`) is not folder-scoped and keeps its target; a tagged entry
/// keeps it only while that folder is still the open one. Pure — table-tested.
pub(crate) fn resume_target(entry_dir: &str, cur_dir: &str, jump_to: i32) -> i32 {
    if entry_dir.is_empty() || entry_dir == cur_dir {
        jump_to
    } else {
        -1
    }
}

/// v0.8.120 (design-sweep Y44): where an op result's "Show" button should open.
///
/// `result_subfolder` answers "which ./SUBFOLDER did this op write into", which is right for a
/// copy (0 → ./Picks), a move (1 → ./Rejected) and an export (2 → ./export) — and wrong for the
/// one op that moves files the OTHER way. `on_undo_move` published its result under kind 1, so its
/// toast read "Undid — restored 12 file(s) to the folder" next to a "Show" that opened ./Rejected,
/// where none of the restored files are, and the same wrong target was baked permanently into the
/// events-panel row. Kind 3 is the undo: its result folder IS the shoot folder.
pub(crate) fn result_reveal_path(kind: i32, cur_dir: &str) -> String {
    if cur_dir.is_empty() {
        return String::new();
    }
    match kind {
        3 => cur_dir.to_string(),
        _ => result_subfolder(kind)
            .map(|sub| Path::new(cur_dir).join(sub).display().to_string())
            .unwrap_or_default(),
    }
}

/// THE ONE RULE FOR AN EXPORT'S "SHOW" (the owner's list of 6 December 2026, line 6: "when every file you chose was
/// skipped, so that no export folder was made, 'Show' still offers a folder that does not exist"): the folder whose
/// export folder "Show" opens, given only where that export folder is there after the run: `first` when `first_there`,
/// else `received` (a folder whose export folder received files), else "" (no "Show": an empty origin gives an empty
/// `reveal_path` in [`op_result_notification`]). The photo view's export passes its one folder and one look at whether
/// its export folder is a folder, at the run's end (`transfers::launch_web`); the Library's passes what its worker
/// found (`library_export::finished`). Nothing is read here.
pub(crate) fn export_show_origin(first: Option<&Path>, first_there: bool, received: Option<&Path>) -> String {
    first.filter(|_| first_there).or(received).map(|dir| dir.display().to_string()).unwrap_or_default()
}

/// Capture result navigation from the worker's own origin. A new folder or later export may
/// already be live when this event is drained; neither can retarget this result's Show action.
pub(crate) fn op_result_notification(
    result: crate::support::OpResult,
    current_dir: &str,
    can_undo_move: bool,
    move_seq: Option<u64>,
    now: Instant,
) -> NotifEntry {
    let (text, severity, kind, origin) = result;
    let dir = origin.unwrap_or_else(|| current_dir.to_string());
    let undoable = kind == 1 && can_undo_move;
    NotifEntry {
        text, kind: severity.notif_kind(), reveal_path: result_reveal_path(kind, &dir),
        undoable, jump_to: -1, jump_name: String::new(), panel_button: None, acm_key: String::new(), recover: false, dir,
        seq: if undoable { move_seq } else { None }, delete_press: None, picture: None, fold: None,
        clean_move: severity == crate::support::OpSeverity::Clean, list_only: false, created: now, // R48
        key: next_key(),
    }
}

/// Result-subfolder name for an op kind (0 Selected / 1 Rejected / 2 Web; -1 → none).
/// v0.8.120 (Y44): kind 3 (undo-move) deliberately falls through to None — it wrote into the
/// PARENT folder, not a subfolder. `result_reveal_path` is the caller-facing answer.
pub(crate) fn result_subfolder(kind: i32) -> Option<&'static str> {
    match kind {
        0 => Some(crate::support::PICKS_SUBFOLDER),
        1 => Some("Rejected"),
        2 => Some(crate::support::EXPORT_SUBFOLDER),
        _ => None,
    }
}

#[cfg(test)]
#[path = "operation_notices_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "drive_notice_tests.rs"]
mod drive_notice_tests;

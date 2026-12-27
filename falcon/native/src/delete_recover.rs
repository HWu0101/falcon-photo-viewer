//! Delete, recovery and Empty Rejected.
//! Readable by others: Opening clears the pending confirmation on a folder
//! change and still applies each pressed take-out. Transfers reads the one
//! pending press. The timer keeps the original result and publication order.

use crate::*;

type BulkPending = Option<(u64, String, Vec<(usize, String)>, support::DeleteRoute)>;

/// How many files a folder's `./Rejected` holds (`support::rejected_file_count` in the app).
type CountRejected = dyn Fn(&Path) -> usize + Send + Sync;

/// What the listing threads and the timer share.
struct RejectedShared {
    /// The folders being listed now. `true`: asked again since its listing began, so it is listed once more
    /// before it answers (the folder may have changed in between: a file operation just ended).
    listing: Mutex<HashMap<String, bool>>,
    /// The counts that came in since the timer last looked.
    found: Mutex<Vec<(String, usize)>>,
    run: Box<CountRejected>,
}

/// THE REVIEW PANEL'S COUNT OF `./Rejected`, LISTED OFF THE INTERFACE THREAD. The count drives the Empty button
/// (enabled when it is above zero) and leads the Empty confirm. Listing the folder is a disk read that takes as
/// long as the drive takes (a sleeping or network drive: seconds), so the timer does not do it at the three moments
/// that come by themselves (the panel's open, a file operation's end, a folder change: [`rejected_count`]): it
/// ASKS, a thread of its own lists the folder, and the timer shows the answer on the tick it finds it
/// ([`RejectedCounter::step`]). It never waits for one.
///
/// WHAT SHOWS WHILE AN ANSWER IS OUT: the last count known for THAT folder, put on screen at the ask itself, so a
/// folder change never leaves the folder before's number or its enabled button behind. A folder with no count
/// known yet shows none (zero, the Empty button as for an empty `./Rejected`): the button is destructive and its
/// confirm leads with the count.
///
/// THE EMPTY CONFIRM IS THE EXCEPTION: the person pressed Empty, and the confirm must never lead with a count
/// older than its own opening (audit A14: a confirm that says 8 and bins 408). In the tick the confirm opens the
/// folder is listed on the interface thread ([`RejectedCounter::read_now`]), as it always was: one listing, at a
/// click that is about to delete.
///
/// An answer is shown only for the folder on screen when it comes in. A folder asked again while its listing
/// runs is listed once more before it answers, so the count shown is never older than the last ask. One thread a
/// folder at most: a drive that never answers holds one thread, and other folders' counts are not behind it.
pub(crate) struct RejectedCounter {
    shared: Arc<RejectedShared>,
    /// The last count that came in for each folder. Interface thread only.
    known: RefCell<HashMap<String, usize>>,
}

/// The folders whose last count is remembered; past it the memory starts again (a count is one listing away). 512:
/// the owner, 3 December 2026 (message 780), "double that 256 limit".
const KNOWN_REJECTED_COUNTS: usize = 512;

impl RejectedCounter {
    fn new() -> Self {
        Self::with_runner(Box::new(support::rejected_file_count))
    }

    pub(crate) fn with_runner(run: Box<CountRejected>) -> Self {
        Self { shared: Arc::new(RejectedShared { listing: Default::default(), found: Default::default(), run }), known: RefCell::default() }
    }

    /// Have `dir`'s `./Rejected` listed on a thread of its own. Never waits: with a listing of `dir` running, that
    /// listing is told to run once more.
    fn ask(&self, dir: &str) {
        {
            let mut listing = self.shared.listing.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(again) = listing.get_mut(dir) {
                *again = true;
                return;
            }
            listing.insert(dir.to_owned(), false);
        }
        let (shared, folder) = (self.shared.clone(), dir.to_owned());
        let started = std::thread::Builder::new().name("falcon-rejected-count".into()).spawn(move || {
            // A lister that panics ends its thread; the folder is asked for afresh at its next moment.
            let _listed = Listed(&shared, &folder);
            loop {
                let count = (shared.run)(Path::new(&folder));
                let mut listing = shared.listing.lock().unwrap_or_else(|e| e.into_inner());
                if listing.get(&folder).copied() == Some(true) {
                    listing.insert(folder.clone(), false);
                    continue;
                }
                // The answer goes in before the folder leaves the list of running listings, under that list's
                // lock: an ask that finds no listing running starts one after this answer, never before it.
                shared.found.lock().unwrap_or_else(|e| e.into_inner()).push((folder.clone(), count));
                listing.remove(&folder);
                return;
            }
        });
        if let Err(e) = started {
            log_event(&format!("review panel: couldn't start the ./Rejected count ({e}): the last known count stays"));
            self.shared.listing.lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
        }
    }

    /// The last count that has come in for `dir` and been taken in by a tick (a test waits on it).
    #[cfg(test)]
    pub(crate) fn known(&self, dir: &str) -> Option<usize> {
        self.known.borrow().get(dir).copied()
    }

    /// ONE TICK OF THE COUNT. `on_screen`: the folder on screen, empty when none is open. `wanted`: this tick is one
    /// of the moments the count is wanted ([`rejected_count`]). Answers the count to show from this tick on, when
    /// that changes: at a wanted moment the folder's own last known count, or none (zero) when it has none yet, and
    /// none with no folder open (nothing is listed then: an empty path would name a `./Rejected` under the
    /// process's working directory); and an answer that came in for the folder on screen. Never waits for a listing
    /// or for the listing threads.
    pub(crate) fn step(&self, on_screen: &str, wanted: bool) -> Option<usize> {
        let mut show = None;
        let mut known = self.known.borrow_mut();
        if wanted {
            if on_screen.is_empty() {
                show = Some(0);
            } else {
                self.ask(on_screen);
                // The window may be showing another folder's count (the folder before this one): the count on
                // screen is always this folder's own.
                show = Some(known.get(on_screen).copied().unwrap_or(0));
            }
        }
        let found = match self.shared.found.try_lock() {
            Ok(mut found) => std::mem::take(&mut *found),
            Err(std::sync::TryLockError::Poisoned(found)) => std::mem::take(&mut *found.into_inner()),
            // A listing thread is putting its answer in at this instant: the next tick takes it.
            Err(std::sync::TryLockError::WouldBlock) => Vec::new(),
        };
        for (dir, count) in found {
            if known.len() >= KNOWN_REJECTED_COUNTS && !known.contains_key(&dir) {
                known.clear();
            }
            if dir == on_screen {
                show = Some(count);
            }
            known.insert(dir, count);
        }
        show
    }

    /// THE EMPTY CONFIRM OPENS: the count of the folder on screen as it is NOW, listed on this thread (the one
    /// place the interface thread lists `./Rejected`; see the type's doc). It is the count to show and the last
    /// known one from here on. A listing of that folder still out began before this one, so it is told to list
    /// once more before it answers, and an answer already in is dropped: no older count can follow the fresh one.
    pub(crate) fn read_now(&self, on_screen: &str) -> usize {
        if on_screen.is_empty() {
            return 0;
        }
        // The tripwire's one exception for this listing (`ui_thread::forbid` in `rejected_file_count`): it is on the
        // interface thread on purpose, here and nowhere else.
        let count = crate::ui_thread::allowed("the Rejected folder is counted on the interface thread when the Empty confirm opens", 8,
            || (self.shared.run)(Path::new(on_screen)));
        if let Some(again) = self.shared.listing.lock().unwrap_or_else(|e| e.into_inner()).get_mut(on_screen) {
            *again = true;
        }
        // After the lock above: a listing that was not in the list has put its answer in already.
        let found = std::mem::take(&mut *self.shared.found.lock().unwrap_or_else(|e| e.into_inner()));
        let mut known = self.known.borrow_mut();
        for (dir, older) in found {
            if dir != on_screen {
                known.insert(dir, older);
            }
        }
        known.insert(on_screen.to_owned(), count);
        count
    }
}

/// A folder's listing thread ends by a panic of its lister: the folder leaves the list of running listings, so its
/// next ask starts a new one. A thread that ends in order has taken the folder out itself, under the list's lock
/// with its answer; this guard must not act then, because a newer listing may have entered the list since.
struct Listed<'a>(&'a RejectedShared, &'a str);

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.listing.lock().unwrap_or_else(|e| e.into_inner()).remove(self.1);
        }
    }
}

pub(crate) struct State {
    del_bulk_pending: Rc<RefCell<BulkPending>>,
    empty_for_good: Rc<Cell<bool>>,
    pub(crate) take_out_stash: Rc<RefCell<Option<file_queue::TakeOut>>>,
    pub(crate) del_pending: Rc<RefCell<DelPending>>,
    bin_check: file_queue::BinCheck,
    /// The Review panel's count of `./Rejected`, listed on a thread of its own.
    rejected: RejectedCounter,
    local: Local,
}

struct Local {
    last_sel_open: Cell<bool>,
    last_sel_busy: Cell<bool>,
    last_rejected_gen: Cell<u64>,
    last_confirm_kind: Cell<i32>,
}

impl State {
    pub(crate) fn new() -> Self {
        // v0.8.130 (W2-4): the OPEN folder's `falcon_export.json` records, or None when this folder is
        // not one Falcon exported into. Written at exactly two doors -- boot and `apply_scan` -- and
        // read by `on_ctx_populate` (availability) and by the Select new/edited handler.
        // The folder's own: `folder_table::FolderRow::export_manifest`.
        // v0.8.130 (W2-2): the bulk delete's captured identity — (folder generation, folder, the
        // (index, name) of every target). The SINGLE delete's `del_pending` tuple, plural. Verified
        // target by target at the confirm, exactly as the single one is.
        let del_bulk_pending: Rc<RefCell<BulkPending>> =
            Rc::new(RefCell::new(None));
        // R21 (Delete round): does a delete in this folder ask first? Kept with the folder's list, from the
        // thread that read it, refreshed at each reread and never saved. It asks until a list has said.
        // The folder's own: `folder_table::FolderRow::drive_asks`.
        // R23: what the open Empty ./Rejected dialog told the person, read at its confirm.
        let empty_for_good = Rc::new(Cell::new(false));
        // R14: the check that what left the folder is in the Recycle Bin, at a quiet second, on its own thread.
        let bin_check = file_queue::BinCheck::new();
        // Delete round, Stage B: a delete pressed since the last tick (`file_queue::TakeOut`), for the tick's
        // first drain (`take_out`). A second Del while one is here is ignored.
        let take_out_stash = Rc::new(RefCell::new(None::<file_queue::TakeOut>));
        // v0.8.15 (F1): the delete popup's captured shot identity, FOLDER-SCOPED. Declared HERE (ahead of
        // apply_scan) so the folder-swap choke point can clear it (F4) — apply_scan captures a clone. Set at
        // popup-open to (folder generation, cur_dir, index, shot name); re-verified against the live folder by
        // both confirm handlers via `delete_identity_check`. `None` = no delete popup pending.
        let del_pending: Rc<RefCell<DelPending>> = Rc::new(RefCell::new(None));
        let last_sel_open: Cell<bool> = Cell::new(false);
        let last_sel_busy: Cell<bool> = Cell::new(false);
        let last_rejected_gen: Cell<u64> = Cell::new(u64::MAX);
        let last_confirm_kind: Cell<i32> = Cell::new(0);
        Self {
            del_bulk_pending, empty_for_good, take_out_stash, del_pending, bin_check,
            rejected: RejectedCounter::new(),
            local: Local {
                last_sel_open, last_sel_busy, last_rejected_gen, last_confirm_kind,
            },
        }
    }
}

type DeleteOne = dyn Fn(&MainWindow, &[Shot], usize);

/// The keyboard Delete door, shared by the normal window and the headless member-reread test.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wire_delete_key(app: &MainWindow, shots_dk: Arc<Mutex<identity::LiveList>>,
    cull_target: Rc<dyn Fn() -> usize>, gate_dk: Rc<dyn Fn() -> bool>, ss_dk: Rc<RefCell<support::SelectSet>>,
    open_bulk_dk: Rc<dyn Fn()>, take_out_stash: Rc<RefCell<Option<file_queue::TakeOut>>>,
    delete_one_dk: Rc<DeleteOne>) {
    let awz = app.as_weak();
    let photo_gate = app.as_weak();
    app.on_delete_key(move || {
        if !library_open::permit(library_open::WriteAction::Files) { return; }
        let Some(app) = awz.upgrade() else { return };
        if take_out_stash.borrow().is_some() { return; }
        let snap = shots_dk.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let c = cull_target(); // R5: in Compare, the active half, as X and the stars
        if app.invoke_menu_action("delete".into(), true) { return; }
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
        let has_shot = c < snap.len();
        // ONE gate (pure, tested). text_focus is structurally false here — see delete_key_allowed.
        if !delete_key_allowed(has_shot, app.get_modal_open(), false) {
            return;
        }
        // R6 (owner chose A, and the refusal either way): "a second Del could delete a photo you never
        // saw". A stand-in passes: the person can see what it is. R5: in Compare it's the active half
        // that has to be showing, the way X asks.
        if gate_dk() {
            return;
        }
        // v0.8.130 (W2-2, design section 8): with a live selection the Del key deletes the
        // WHOLE selection, behind its own count-naming confirm. The gate is the SAME predicate
        // P / X / the digits use — in compare or immersive, or with nothing selected, this
        // falls straight through to the single-photo path below.
        // v0.8.135 (W1): the Review panel is no longer one of its terms (the owner's
        // supersession of N1), so a Del over a live selection is plural wherever the selection
        // is legible — which, with the Selected chip and the tile rims on screen, is everywhere.
        if bulk_armed(&app, &ss_dk) {
            open_bulk_dk();
            return;
        }
        // v0.8.28: the capture + popup-body composition now lives in the shared open_delete_confirm
        // (also used by the context-menu Delete… items). The KEY targets the CURRENT shot `c`.
        delete_one_dk(&app, &snap, c);
    });
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let state = &shared.delete_recover;
    let folders = &shared.photos.folders;
    let shots = &shared.photos.shots;
    let current = &shared.photos.current;
    let select_set = &shared.review_selection.select_set;
    let del_pending = &state.del_pending;
    let del_bulk_pending = &state.del_bulk_pending;
    let empty_for_good = &state.empty_for_good;
    let take_out_stash = &state.take_out_stash;
    let sel_status_slot = &shared.transfers.result;
    let sel_busy = &shared.transfers.busy;
    let file_queue = &shared.transfers.queue;
    let file_history = &shared.transfers.file_history;
    let generation = shared.folder_opening.generation();
    let scanned_dir = &shared.folder_opening.memory.scanned_dir;
    let cur_dir = &shared.folder_opening.memory.cur_dir;
    let toast_counts_unread = &shared.notices.toast_counts_unread;
    let toast_left = &shared.notices.toast_left;
    let notif_log = &shared.notices.log;
    let notif_model = &shared.notices.model;
    let notif_pending = &shared.notices.pending;
    let cull_gate = &shared.photo_marks.cull_gate;
    let cull_target = &shared.photo_marks.cull_target;
    let commands = &shared.photo_marks.commands;
    let bulk_apply = &shared.photo_marks.bulk_apply;
    let nav_count = &shared.navigation.nav_count;
    let act_seq = &shared.act_seq;
    let confirm_dialog = &shared.confirm_dialog;
    let start_op = {
        let shared = shared.clone();
        let awz = app.as_weak();
        move |msg: &str| transfers::try_start(&awz, &shared, msg)
    };

    // ── Empty ./Rejected → Recycle Bin (#24): the recoverable "discard later" tail of the cull. ──
    // R23 (Delete round): on a drive with no bin it follows Delete's rule, words and call, decided here when
    // the dialog opens and read at its confirm.
    {
        let folders_ea = folders.clone();
        let for_good_ea = empty_for_good.clone();
        let confirm_ea = confirm_dialog.clone();
        let awz = app.as_weak();
        app.on_empty_rejected_ask(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            let Some(a) = awz.upgrade() else { return };
            let for_good = support::HAS_FOR_GOOD_ROUTE && folders_ea.row().drive_asks.get();
            for_good_ea.set(for_good);
            let (title, body, confirm) = support::empty_words(for_good, a.get_count_bin().max(0) as usize);
            confirm_ea.tell_empty(title, body, confirm);
            confirm_dialog::ask(&a, &confirm_ea, confirm_dialog::ConfirmKind::EmptyRejected);
        });
    }
    {
        let slot = sel_status_slot.clone();
        let busy = sel_busy.clone();
        let start = start_op.clone();
        // R2 (safety round): the folder ON SCREEN, never `cur_dir`. An empty landing or a plain launch
        // ("No folder open") leaves `cur_dir` on the previous or remembered folder, and Empty recycled
        // THAT folder's ./Rejected. With no folder open this is "" and the guard below refuses.
        let sd_er = scanned_dir.clone();
        let history_er = file_history.clone();
        let log_er = notif_log.clone();
        let position_er = shared.clone();
        let for_good_er = empty_for_good.clone(); // R23: what the dialog said
        let photo_gate = app.as_weak();
        app.on_empty_rejected(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let dir = sd_er.borrow().clone();
            if dir.is_empty() || !start(i18n::tr("Emptying ./Rejected…")) {
                return;
            }
            // Recycling the moved files makes this folder's undos invalid, and their rows stop offering them.
            for seq in history_er.borrow_mut().drop_moves_in(&dir) {
                tick::retire_row_offer(&mut log_er.borrow_mut(), seq);
            }
            let position_guard = position_er.transfers.hold_position();
            let (slot, busy) = (slot.clone(), busy.clone());
            let for_good = for_good_er.get();
            std::thread::spawn(move || {
                let _guard = OpGuard { busy: busy.clone(), slot: slot.clone(), kind: -1, origin: None };
                let _position = position_guard;
                let (_ok, fail, msg) = if for_good { support::empty_rejected_for_good(Path::new(&dir)) } else { empty_rejected_to_bin(Path::new(&dir)) };
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((msg, OpSeverity::from_err(fail > 0), -1, None));
            });
        });
    }
    // Delete round, Stage B (R21, R27): a press that goes at once. The dialog's own gate for another file
    // operation, spoken the same way, and then the same stash as a confirm, for the tick's first drain.
    let press_now: Rc<dyn Fn(file_queue::TakeOut)> = {
        let take_out = take_out_stash.clone();
        let busy = sel_busy.clone();
        let (tcu, tleft) = (toast_counts_unread.clone(), toast_left.clone());
        let awz = app.as_weak();
        Rc::new(move |press: file_queue::TakeOut| {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            // never race a background cull file-op (move/copy/empty): they can touch this shot's files.
            if busy.load(Ordering::SeqCst) {
                log_event("delete: a file op is in progress — ignored");
                if let Some(a) = awz.upgrade() {
                    show_transient_toast(&a, &tcu, &tleft, i18n::tr("Busy with another file operation — delete cancelled"), 10_000);
                }
                return;
            }
            *take_out.borrow_mut() = Some(press);
        })
    };
    // R21, R22, R27: one photo, from the key or a menu. What the person read and what runs are the same
    // decision: the route, here. If it can come back, don't stop me. If it can't, tell me before, not after.
    let delete_one: Rc<DeleteOne> = {
        let gen_d1 = generation.clone();
        let cur_dir_d1 = cur_dir.clone();
        let del_pending_d1 = del_pending.clone();
        let confirm_d1 = confirm_dialog.clone();
        let folders_d1 = folders.clone();
        let press_now_d1 = press_now.clone();
        Rc::new(move |app: &MainWindow, snap: &[Shot], idx: usize| {
            let shot = &snap[idx];
            let route = support::delete_route(folders_d1.row().drive_asks.get(), &[shot]);
            let gen_now = gen_d1.load(Ordering::Relaxed);
            let dir_now = cur_dir_d1.borrow().clone();
            if route.asks() {
                open_delete_confirm(app, shot, idx, gen_now, dir_now, route, &del_pending_d1, &confirm_d1);
            } else {
                press_now_d1(file_queue::TakeOut { dir: dir_now, gen: gen_now, name: shot.name.clone(), photos: 0, targets: vec![(idx, shot.clone())], route });
            }
        })
    };
    // v0.8.130 (W2-2, design section 8): the PLURAL delete confirm. It is confirm-kind 6 — the
    // dialog that already exists — with a count-bearing title and body composed Rust-side, which
    // keeps its 480px width, its Enter=Cancel mapping and its middle "Mark as rejected" button for
    // free. A new kind would have bought a second copy of all three.
    //
    // v0.8.135 (W1 c, the F-P1 rule): all three early returns SPEAK. This body is reached by a Del
    // press that the gate has already armed, so every one of them is "the user asked for a plural
    // delete and got silence" — the un-diagnosable class the wave exists to close. The dormancy
    // return is a log line (it is a mode question, and the modes are visible on screen); the two
    // EMPTY-SET returns also raise a sentence, because there the screen still shows a live count.
    //
    // R25 (owner chose B): it opens only when it must. A selection goes at once when the photo on screen is
    // in it and nothing asks; the count dialog is for the photos going not being the one being looked at, and
    // for what can't come back. A selection of one is a single delete by name.
    let open_bulk_delete: Rc<dyn Fn()> = {
        let ss = select_set.clone();
        let shots_bd = shots.clone();
        let cur_bd = current.clone();
        let gen_bd = generation.clone();
        let cur_dir_bd = cur_dir.clone();
        let pending = del_bulk_pending.clone();
        let del_pending_bd = del_pending.clone();
        let confirm_bd = confirm_dialog.clone();
        let folders_bd = folders.clone();
        let press_now_bd = press_now.clone();
        let gate_bd = cull_gate.clone();
        let tcu = toast_counts_unread.clone();
        let tleft = toast_left.clone();
        let awz = app.as_weak();
        Rc::new(move || {
            let Some(a) = awz.upgrade() else { return };
            if a.get_modal_open() || a.get_compare() || a.get_immersive() {
                log_event(&format!(
                    "bulk delete refused: modal={} compare={} immersive={} — nothing opened",
                    a.get_modal_open(),
                    a.get_compare(),
                    a.get_immersive()
                ));
                return;
            }
            let idxs = support::bulk_targets(&ss.borrow()); // v0.8.132 (OQ2 (a))
            if idxs.is_empty() {
                log_event("bulk delete: the selection resolved to no targets — nothing opened");
                show_transient_toast(&a, &tcu, &tleft, i18n::tr("Nothing to delete — the selection is empty"), 5_000);
                return;
            }
            let snap = shots_bd.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let live: Vec<usize> = idxs.iter().copied().filter(|&i| i < snap.len()).collect();
            if live.is_empty() {
                log_event(&format!(
                    "bulk delete: {} selected index(es) matched no live shot — nothing opened",
                    idxs.len()
                ));
                show_transient_toast(
                    &a,
                    &tcu,
                    &tleft,
                    i18n::tr("Nothing to delete — those photos have left this folder"),
                    5_000,
                );
                return;
            }
            // R21, R24: decided here, once, for the words and the call (R22).
            let photos: Vec<&Shot> = live.iter().map(|&i| &snap[i]).collect();
            let route = support::delete_route(folders_bd.row().drive_asks.get(), &photos);
            let on_screen = *cur_bd.borrow();
            let gen_now = gen_bd.load(Ordering::Relaxed);
            let dir_now = cur_dir_bd.borrow().clone();
            if support::selection_goes_at_once(&route, &live, on_screen) {
                // R6: the same refusal as a key on the photo on screen, because this reaches it.
                if gate_bd() {
                    return;
                }
                // R25: a selection of one is a single delete, by name. Several are one press, one record.
                let (name, count) = match &photos[..] {
                    [one] => (one.name.clone(), 0),
                    many => (format!("{} photos", many.len()), many.len()),
                };
                press_now_bd(file_queue::TakeOut {
                    dir: dir_now,
                    gen: gen_now,
                    name,
                    photos: count,
                    targets: live.iter().map(|&i| (i, snap[i].clone())).collect(),
                    route,
                });
                return;
            }
            if let [one] = live[..] {
                open_delete_confirm(&a, &snap[one], one, gen_now, dir_now, route, &del_pending_bd, &confirm_bd);
                return;
            }
            let mut names: Vec<(usize, String)> = Vec::with_capacity(live.len());
            let (mut files, mut sidecars) = (0usize, 0usize);
            for &i in &live {
                let s = &snap[i];
                names.push((i, s.name.clone()));
                if let Some(raw) = &s.raw {
                    if raw.is_file() {
                        files += 1;
                    }
                    if sidecar_path_for(raw, true).is_file() {
                        sidecars += 1;
                    }
                }
                if let Some(jpg) = &s.jpg {
                    if jpg.is_file() {
                        files += 1;
                    }
                    if sidecar_path_for(jpg, false).is_file() {
                        sidecars += 1;
                    }
                }
            }
            let words = support::bulk_delete_words(&route, names.len(), files, sidecars);
            confirm_bd.tell_delete(words.title, words.body, words.confirm);
            *pending.borrow_mut() = Some((gen_now, dir_now, names, route));
            a.set_del_bulk(true);
            confirm_dialog::ask(&a, &confirm_bd, confirm_dialog::ConfirmKind::Delete);
        })
    };
    {
        let open_bd = open_bulk_delete.clone();
        let take_out_bd = take_out_stash.clone(); // as the key: its places would address the shorter list
        let photo_gate = app.as_weak();
        app.on_bulk_delete_ask(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            if take_out_bd.borrow().is_some() { return; }
            open_bd() });
    }

    // ── v0.8.13: Delete/Backspace → the "Delete photo?" popup (recycle-or-reject) ───────────────────────
    // Delete round, Stage B (R21, R27): only where the photo can't come back, or the count needs saying. On a
    // fixed disk it goes at once.
    // v0.8.15 (F1): the shot identity captured when the popup OPENS is now FOLDER-SCOPED — (folder gen,
    // cur_dir, index, name). Both confirm handlers re-verify ALL FOUR against the live folder before acting
    // (see `delete_identity_check`): a folder swap while the popup is open (live Open button / winit drop)
    // bumps the generation, so a stale (index, name) collision on a different folder can no longer confirm.
    // `del_pending` itself is declared above (ahead of apply_scan, which clears it on any swap — F4).
    wire_delete_key(app, shots.clone(), cull_target.clone(), cull_gate.clone(), select_set.clone(),
        open_bulk_delete.clone(), take_out_stash.clone(), delete_one.clone());
    {
        // v0.8.28: context-menu Delete… — resolves the sentinel (-1 = current for the viewer menu, else the
        // Selection-tile menu's TARGET shot idx — mirrors rotate-shot) and funnels through the SAME capture
        // path as the Delete key. A menu acts on an EXPLICIT shot, in Compare too, and Compare stays (R5).
        // modal_open still blocks so a second modal can't stack over settings/loading/an open
        // confirm/export/reminder.
        let shots_ds = shots.clone();
        let cur_ds = current.clone();
        let delete_one_ds = delete_one.clone();
        let gate_ds = cull_gate.clone(); // R6, R27
        let take_out_ds = take_out_stash.clone(); // as the key: its place would address the shorter list
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_delete_shot(move |idx: i32| {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            if take_out_ds.borrow().is_some() { return; }
            let Some(app) = awz.upgrade() else { return };
            let snap = shots_ds.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let on_screen = *cur_ds.borrow();
            let idx = if idx < 0 { on_screen } else { idx as usize };
            let has_shot = idx < snap.len();
            if !delete_key_allowed(has_shot, app.get_modal_open(), false) {
                return;
            }
            // R6, R27: another photo's tile shows what it is. The photo on screen can't go before it's shown.
            if idx == on_screen && !app.get_compare() && gate_ds() {
                return;
            }
            delete_one_ds(&app, &snap, idx);
        });
    }
    {
        // delete-recycle(): the danger button. Its gates and identity checks, then a stash for the tick's
        // first drain (`take_out`). Ordering matches the proven sync move-rescan discipline — flush the
        // current folder's selection FIRST, then recycle the shot's file(s) + sidecars (Delete round, Stage
        // B: a job on the file queue, `file_queue::run_job`), then ask for a reread so the tick drives the
        // SAME rescan (scan_folder → flush_old → apply_scan) every move op uses: shot list / generation /
        // latches all reset by that one path, and what is ready for the files that stayed is carried across
        // it (`photo_open::RescanCarry`). The list changes at the press, and still only through
        // `apply_scan`, so the last-shot-in-folder case lands in the normal empty-folder state.
        let shots_dr = shots.clone();
        let cur_dir_dr = cur_dir.clone();
        let gen_dr = generation.clone(); // F1: the live folder generation to match the captured one against
        let take_out_dr = take_out_stash.clone();
        let busy_dr = sel_busy.clone();
        let del_pending_dr = del_pending.clone();
        let del_bulk_pending_dr = del_bulk_pending.clone(); // v0.8.130 (W2-2)
        let toast_left_dr = toast_left.clone();
        let tcu_dr = toast_counts_unread.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_delete_recycle(move || {
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            let Some(app) = awz.upgrade() else { return };
            // never race a background cull file-op (move/copy/empty): they can touch this shot's files.
            if busy_dr.load(Ordering::SeqCst) {
                log_event("delete-recycle: a file op is in progress — ignored");
                // v0.8.16: an AUDIBLE refusal here too — same idiom as the identity-mismatch refusal below,
                // so a red button that "does nothing" while busy is never silent.
                show_transient_toast(
                    &app,
                    &tcu_dr,
                    &toast_left_dr,
                    i18n::tr("Busy with another file operation — delete cancelled"),
                    10_000,
                );
                app.set_confirm_kind(0);
                return;
            }
            // ── v0.8.130 (W2-2): THE PLURAL ARM ──────────────────────────────────────────────
            if app.get_del_bulk() {
                // R22: the route the dialog opened with, and nothing asks the drive again.
                let Some((pgen, pdir, targets, route)) = del_bulk_pending_dr.borrow().clone() else {
                    log_event("delete-recycle (bulk): no captured identity — refusing");
                    app.set_del_bulk(false);
                    app.set_confirm_kind(0);
                    return;
                };
                let dir = cur_dir_dr.borrow().clone();
                let snap = shots_dr.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let live_gen = gen_dr.load(Ordering::Relaxed);
                let live_names: Vec<&str> = snap.iter().map(|s| s.name.as_str()).collect();
                // The SAME folder-scoped identity check, applied per target. ALL or NOTHING: a
                // batch that has partly drifted is not a batch the user confirmed, and quietly
                // deleting the surviving subset would be a decision made on their behalf.
                let ok_targets: Vec<usize> = targets
                    .iter()
                    .filter(|(i, n)| {
                        delete_identity_check(pgen, &pdir, *i, n, live_gen, &dir, &live_names)
                            == DeleteIdentity::Ok
                    })
                    .map(|(i, _)| *i)
                    .collect();
                *del_bulk_pending_dr.borrow_mut() = None;
                app.set_del_bulk(false);
                if ok_targets.len() != targets.len() {
                    log_event(&format!(
                        "delete-recycle (bulk): folder-scoped identity refused {} of {} target(s) — nothing deleted",
                        targets.len() - ok_targets.len(),
                        targets.len()
                    ));
                    show_transient_toast(&app, &tcu_dr, &toast_left_dr, i18n::tr("Folder changed — delete cancelled"), 10_000);
                    app.set_confirm_kind(0);
                    return;
                }
                let targets: Vec<(usize, Shot)> = ok_targets.iter().filter_map(|&i| snap.get(i).map(|s| (i, s.clone()))).collect();
                // ONE DeleteRecord for the whole batch — its files are already plural, so bulk Recover
                // works structurally, and a selection deleted together comes back with one press (owner:
                // "If they are selected and deleted at the same time, bring back all 3").
                *take_out_dr.borrow_mut() = Some(file_queue::TakeOut {
                    dir,
                    gen: live_gen,
                    name: format!("{} photos", targets.len()),
                    photos: targets.len(), // language packs (round 2): shown translated
                    targets,
                    route,
                });
                app.set_confirm_kind(0);
                return;
            }
            let Some((pgen, pdir, idx, name, route)) = del_pending_dr.borrow().clone() else {
                log_event("delete-recycle: no captured shot identity — refusing");
                app.set_confirm_kind(0);
                return;
            };
            let dir = cur_dir_dr.borrow().clone();
            let snap = shots_dr.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // F1: FOLDER-SCOPED re-verify. The captured (gen, dir, idx, name) must ALL still match the live
            // folder. A folder swap under the open popup (live Open button / winit drop) bumps the generation,
            // so a stale (idx, name) collision on a DIFFERENT folder — IMG_0001 at index 0 in every camera
            // import — can no longer recycle the wrong folder's file. Any divergence → refuse, nothing recycled.
            let live_gen = gen_dr.load(Ordering::Relaxed);
            let live_names: Vec<&str> = snap.iter().map(|s| s.name.as_str()).collect();
            let verdict = delete_identity_check(pgen, &pdir, idx, &name, live_gen, &dir, &live_names);
            if verdict != DeleteIdentity::Ok {
                log_event(&format!(
                    "delete-recycle: folder-scoped identity {verdict:?} at confirm (idx {idx}, name {name}) — refusing"
                ));
                *del_pending_dr.borrow_mut() = None;
                // F2: an AUDIBLE refusal — a neutral/info toast so a red button that "does nothing" is never
                // silent. Matches the kind-0 severity the informational toasts use (the log line stays too).
                show_transient_toast(&app, &tcu_dr, &toast_left_dr, i18n::tr("Folder changed — delete cancelled"), 10_000);
                app.set_confirm_kind(0);
                return;
            }
            let shot = &snap[idx];
            *del_pending_dr.borrow_mut() = None;
            *take_out_dr.borrow_mut() = Some(file_queue::TakeOut {
                dir,
                gen: live_gen,
                name: name.clone(),
                photos: 0, // one photograph: `name` is its name
                targets: vec![(idx, shot.clone())],
                route,
            });
            app.set_confirm_kind(0); // close the popup: nobody waits for the tick, or for the job
        });
    }
    // ── v0.8.37 (FIX A1/A2): Recover one delete, by its stamp — restore its files from the OS Recycle
    //    Bin, then rescan + land on the restored shot. Shared by the toast and row Recover pills and
    //    Ctrl+Z (on_undo invokes this when a delete is the latest undoable op). DIR-gated: only recovers
    //    into the folder the delete ran in; a mismatch surfaces the honest "another folder" toast, nothing else.
    //    Deliberately NO redo-of-delete — re-deleting via a keystroke would be destructive automation. ──
    {
        let history_rc = file_history.clone();
        let log_rc = notif_log.clone(); // the taken record's own row stops offering it
        let model_rc = notif_model.clone();
        // v0.8.122 (M6 = the v0.8.121 verify's S3 finding): the SCAN domain's folder, not `cur_dir`
        // — the same cell the `can-recover` pill reads, through the same predicate.
        let scanned_dir_rc = scanned_dir.clone();
        let queue_rc = file_queue.clone();
        let toast_left_rc = toast_left.clone();
        let notif_rc = notif_pending.clone(); // v0.8.184 (W1): where the refusal goes with the panel open
        let tcu_rc = toast_counts_unread.clone();
        let nav_rc = nav_count.clone(); // R2 (Delete round)
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_recover_delete(move |seq| {
            // A delete of the Library's (its notice's Recover) is the Library's to take back, over every folder of that
            // delete (`library_file_ops.rs`); stamps come from one clock.
            if seq >= 0 && crate::library_file_ops::take_back(true, seq as u64) { return; }
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(app) = awz.upgrade() else { return };
            let seq = seq as u64; // Delete round: the row, the toast or Ctrl+Z names the delete it takes back
            // v0.8.131: the pill's dismissal, Rust-side and FIRST, so the refusal sentence below
            // outlives it (the F-P1 class). R36: only a card about this act goes, so an older row's
            // Recover or a Ctrl+Z can't wipe a red line.
            if app.get_toast_seq() == seq as i32 {
                app.invoke_dismiss_toast();
            }
            let Some((rec_dir, rec_gen)) = history_rc.borrow().delete_by_seq(seq).map(|r| (r.dir.clone(), r.gen)) else {
                // No record (already consumed / never set). The toast button only shows while a record
                // exists and Ctrl+Z names one it has just found, so this is belt-and-braces.
                return;
            };
            let live_dir = scanned_dir_rc.borrow().clone();
            // FIX A2: DIR-gated. The files return to the record's folder, so only recover while the user
            // is still on that folder. A mismatch (they swapped away) → honest neutral toast, nothing
            // touched and nothing forgotten: coming back makes the record live again. Ctrl+Z says this
            // once (`FileHistory::nudged`).
            //
            // v0.8.122 (M6 = the v0.8.121 verify's S3 finding): the guard reads the SCAN domain's
            // folder through `support::recover_offer_live` — the SAME predicate the tick evaluates
            // for the row's `can-recover` pill. F20 moved the pill and left this guard on `cur_dir`
            // (the photos-only next-launch memory, which does NOT move on a photo-less landing), so
            // after "delete in A → open a photo-less B" the pill correctly vanished while Ctrl+Z —
            // which never consults the pill — still restored into A and reloaded it. Now the two
            // agree by construction: the pill hides exactly when this refuses.
            if !support::recover_offer_live(&rec_dir, &live_dir) {
                log_event(&format!("recover: refused — delete ran in {:?} (folder gen {}), now on {:?}", rec_dir, rec_gen, live_dir));
                // R39: named, in the words a fold from another folder uses.
                let (subject, photos) = history_rc.borrow().delete_by_seq(seq).map_or_else(Default::default, |r| (r.subject.clone(), r.photos));
                // v0.8.184 (W1): routed for the same reason as the undo arms, and this one was
                // ALREADY reachable with the panel open before this round — the events row's own
                // Recover pill invokes exactly this body, and its refusal landed behind the panel
                // the pill lives on. `notif_rc` is the queue this handler already pushes its
                // RESULT into, so the refusal now joins its own story in the same list.
                say_edit_result(
                    &app,
                    &tcu_rc,
                    &toast_left_rc,
                    &notif_rc,
                    &live_dir,
                    &platform::cross_folder_recover_text(&subject, photos),
                    10_000,
                    None, // v0.8.186 (U3): a refusal describes no act — nothing for a rim to point at
                );
                return;
            }
            // Same folder → the job restores from the bin, then the tick drives the proven post-op rescan
            // landing on the restored photo, by its files, wherever the order on screen puts it now. No
            // explicit flush needed: the reread's landing's own flush_old persists the current
            // selection, and the recovered shot's rating/marks re-apply for free from the retained
            // selection-leftover entry (the same machinery that restores state on undo-move).
            // R2: the press reads the count here, so a step the person takes while the job runs counts.
            let nav_at_press = nav_rc.get();
            if file_queue::press_recover(&history_rc, &queue_rc, seq, nav_at_press, Instant::now()) {
                // At the press, not at the job's report, so a lit pill never does nothing. R33, R37: its line
                // leaves its fold, or with the panel open stays, dimmed, until the panel closes.
                operation_notices::taken_back(&mut log_rc.borrow_mut(), seq, None, app.get_notif_open());
                rebuild_notif_model(&model_rc, &log_rc.borrow(), Instant::now(), &live_dir);
            }
        });
    }
    {
        // v0.8.15 (F3): delete-flag-reject() — the mount-gated MIDDLE button ("Mark as rejected"), the safe
        // alternative to deleting. It USED to act Slint-side via `set-reject(true)`, which marks the CURRENT
        // shot — but after a folder swap `apply_scan` resets `current` to the new folder's start, so it could
        // flag an unrelated photo. Now it runs the SAME folder-scoped identity check as delete-recycle and,
        // on pass, SETS reject on the VERIFIED index (not `current`) through the same marks/undo/sel_gen state
        // path the 'x'/reject action uses (idempotent — already-rejected stays rejected); on any mismatch it
        // shows the SAME "folder changed" toast + closes, never touching a shot.
        let shots_fr = shots.clone();
        let cur_dir_fr = cur_dir.clone();
        let gen_fr = generation.clone();
        let del_pending_fr = del_pending.clone();
        let cmd_fr = commands.clone(); // the marks' command: its Undo step (v0.8.186, U1), the edit, the bump
        let cur_fr = current.clone();
        let toast_left_fr = toast_left.clone();
        let tcu_fr = toast_counts_unread.clone(); // v0.8.120 (Y43)
        let bulk_fr = bulk_apply.clone(); // v0.8.130 (W2-2): the plural dialog's safe alternative
        let del_bulk_pending_fr = del_bulk_pending.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_delete_flag_reject(move || {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(app) = awz.upgrade() else { return };
            // v0.8.130 (W2-2): in the PLURAL dialog the safe alternative is plural too —
            // otherwise the one non-destructive way out of a 12-photo delete would silently act
            // on one photo. Straight through the shared bulk executor (grouped undo included).
            if app.get_del_bulk() {
                // v0.8.131 (J8): the SAME captured-target identity check the plural delete runs,
                // for the same reason — this dialog named N photographs, and the safe alternative
                // must act on those, not on whatever the live selection has become while the modal
                // stood. All-or-nothing: a batch that has partly drifted is not the batch the user
                // is looking at.
                let Some((pgen, pdir, targets, _)) = del_bulk_pending_fr.borrow().clone() else {
                    log_event("delete-flag-reject (bulk): no captured identity — refusing");
                    app.set_del_bulk(false);
                    app.set_confirm_kind(0);
                    return;
                };
                let dir = cur_dir_fr.borrow().clone();
                let snap = shots_fr.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let live_gen = gen_fr.load(Ordering::Relaxed);
                let live_names: Vec<&str> = snap.iter().map(|s| s.name.as_str()).collect();
                let ok_targets: Vec<usize> = targets
                    .iter()
                    .filter(|(i, n)| {
                        delete_identity_check(pgen, &pdir, *i, n, live_gen, &dir, &live_names)
                            == DeleteIdentity::Ok
                    })
                    .map(|(i, _)| *i)
                    .collect();
                *del_bulk_pending_fr.borrow_mut() = None;
                app.set_del_bulk(false);
                app.set_confirm_kind(0);
                if ok_targets.len() != targets.len() {
                    log_event(&format!(
                        "delete-flag-reject (bulk): folder-scoped identity refused {} of {} target(s) — nothing marked",
                        targets.len() - ok_targets.len(),
                        targets.len()
                    ));
                    show_transient_toast(&app, &tcu_fr, &toast_left_fr, i18n::tr("Folder changed — nothing marked"), 10_000);
                    return;
                }
                bulk_fr(BulkOp::Set(MARK_REJECT), &ok_targets);
                return;
            }
            let Some((pgen, pdir, idx, name, _)) = del_pending_fr.borrow().clone() else {
                log_event("delete-flag-reject: no captured shot identity — refusing");
                app.set_confirm_kind(0);
                return;
            };
            let live_gen = gen_fr.load(Ordering::Relaxed);
            let live_dir = cur_dir_fr.borrow().clone();
            let snap = shots_fr.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let live_names: Vec<&str> = snap.iter().map(|s| s.name.as_str()).collect();
            let verdict = delete_identity_check(pgen, &pdir, idx, &name, live_gen, &live_dir, &live_names);
            if verdict != DeleteIdentity::Ok {
                log_event(&format!(
                    "delete-flag-reject: folder-scoped identity {verdict:?} at confirm (idx {idx}, name {name}) — refusing"
                ));
                *del_pending_fr.borrow_mut() = None;
                // F2: same audible refusal as the recycle path — never silently mark/close.
                show_transient_toast(&app, &tcu_fr, &toast_left_fr, i18n::tr("Folder changed — delete cancelled"), 10_000);
                app.set_confirm_kind(0);
                return;
            }
            // identity OK → SET reject at the VERIFIED index via the same state path on_set_reject uses:
            // replace the mark byte with MARK_REJECT (clears any flag; idempotent if already rejected), push
            // undo, bump sel_gen to rebuild the Selection panel/badges. No cull_gate here — the folder-scoped
            // check is the stronger authority (a confirmed dialog button must not "still loading"-bounce).
            if let Some(id) = cmd_fr.store.id_at(idx) {
                cmd_fr.set_mark(id, &|_| MARK_REJECT);
            }
            // idx == current under the identity check (no swap) + modal gate (no nav) — refresh the live badge.
            if idx == *cur_fr.borrow() {
                app.set_flagged(false);
                app.set_rejected(true);
            }
            *del_pending_fr.borrow_mut() = None;
            app.set_confirm_kind(0);
        });
    }

    {
        // Delete round (R33): a fold line's own Recover. A run's line is its own delete, and goes through
        // `recover-delete` as the row's pill and Ctrl+Z do. A line of a selection with others left brings
        // back that one photo: a record of its own is split off (`FileHistory::split_photo`) and recovered
        // the same way, and the selection keeps the rest, so Ctrl+Z still takes all that's left in one press.
        let history_rl = file_history.clone();
        let log_rl = notif_log.clone();
        let model_rl = notif_model.clone();
        let dir_rl = scanned_dir.clone();
        let aseq_rl = act_seq.clone();
        let awz = app.as_weak();
        app.on_recover_line(move |seq, photo| {
            if !library_open::permit(library_open::WriteAction::Files) { return; }
            let Some(app) = awz.upgrade() else { return };
            let live_dir = dir_rl.borrow().clone();
            let Some((take, photo)) = operation_notices::line_recover_target(&history_rl, seq as u64, photo.as_str(), &live_dir, || next_act_seq(&aseq_rl)) else { return };
            app.invoke_recover_delete(take as i32);
            // The selection's line leaves by its photo, once its record has been taken by that press.
            if let Some(photo) = photo.filter(|_| !history_rl.borrow().has_delete(take)) {
                operation_notices::taken_back(&mut log_rl.borrow_mut(), seq as u64, Some(&photo), app.get_notif_open());
                rebuild_notif_model(&model_rl, &log_rl.borrow(), Instant::now(), &live_dir);
            }
        });
    }
}

pub(crate) struct QueueFrame<'a> {
    pub(crate) now: Instant,
    pub(crate) landing_name_t: &'a RefCell<Option<support::Named>>,
    pub(crate) working_said_t: &'a RefCell<Option<(u64, String)>>,
}

pub(crate) enum Step<'a> {
    Press { take_out_t: &'a dyn Fn(file_queue::TakeOut) },
    Completions(QueueFrame<'a>),
    Working(QueueFrame<'a>),
    BinCheck(QueueFrame<'a>),
    RejectedCount { gen_now: u64 },
    Edge { now: Instant, c: usize, len: usize },
    RecoverLiveness,
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::Press { take_out_t } => take_press(frame, take_out_t),
        Step::Completions(input) => fold_results(frame, input),
        Step::Working(input) => working_card(frame, input),
        Step::BinCheck(input) => bin_check(frame, input),
        Step::RejectedCount { gen_now } => rejected_count(frame, gen_now),
        Step::Edge { now, c, len } => frame_edge(frame, now, c, len),
        Step::RecoverLiveness => recover_liveness(frame),
    }
}

fn take_press(frame: &Frame<'_>, take_out_t: &dyn Fn(file_queue::TakeOut)) {
    let take_out_stash_t = &frame.shared.delete_recover.take_out_stash;

    let pressed = take_out_stash_t.borrow_mut().take();
    if let Some(press) = pressed {
        take_out_t(press);
    }
}

fn fold_results(frame: &Frame<'_>, input: QueueFrame<'_>) {
    let QueueFrame { now, landing_name_t, working_said_t } = input;
    let app = frame.app;
    let file_queue_t = &frame.shared.transfers.queue;
    let file_history_t = &frame.shared.transfers.file_history;
    let notif_pending_t = &frame.shared.notices.pending;
    let reread_t = &frame.shared.folder_opening.rereads.reread;
    let notif_log_t = &frame.shared.notices.log;
    let notif_model_t = &frame.shared.notices.model;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir; // v0.8.121 (F20): the events centre's folder identity
    let toast_left_t = &frame.shared.notices.toast_left;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;

    for done in file_queue_t.take_results() {
        let ended = done.ends_wait();
        if working_said_t.borrow().as_ref().is_some_and(|(seq, _)| Some(*seq) == ended) {
            if let Some((_, text)) = working_said_t.borrow_mut().take() {
                operation_notices::retire_working_message(app, &text, notif_log_t, notif_model_t, now, &scanned_dir_t.borrow(), toast_left_t, toast_counts_unread_t);
            }
        }
        file_queue::fold_file_done(done, &file_queue::FoldTo {
            history: file_history_t,
            pending: notif_pending_t,
            landing_name: landing_name_t,
            reread: reread_t,
        }, now);
    }
}

fn working_card(frame: &Frame<'_>, input: QueueFrame<'_>) {
    let QueueFrame { now, landing_name_t, working_said_t } = input;
    let app = frame.app;
    let file_queue_t = &frame.shared.transfers.queue;
    let notif_pending_t = &frame.shared.notices.pending;
    let notif_log_t = &frame.shared.notices.log;
    let notif_model_t = &frame.shared.notices.model;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    let toast_left_t = &frame.shared.notices.toast_left;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;

    let said = working_said_t.borrow().as_ref().map(|(seq, _)| *seq);
    let due = file_queue::working_due(file_queue_t, landing_name_t.borrow().as_ref(), now, said);
    if let Some(waited) = due {
        let older = working_said_t.borrow_mut().take();
        if let Some((_, text)) = older {
            operation_notices::retire_working_message(app, &text, notif_log_t, notif_model_t, now, &scanned_dir_t.borrow(), toast_left_t, toast_counts_unread_t);
        }
        say_edit_result(app, toast_counts_unread_t, toast_left_t, notif_pending_t, &scanned_dir_t.borrow(), &waited.text, 10_000, None);
        *working_said_t.borrow_mut() = Some((waited.seq, waited.text));
    }
}

fn bin_check(frame: &Frame<'_>, input: QueueFrame<'_>) {
    let QueueFrame { now, landing_name_t, working_said_t: _ } = input;
    let file_queue_t = &frame.shared.transfers.queue;
    let file_history_t = &frame.shared.transfers.file_history;
    let notif_pending_t = &frame.shared.notices.pending;
    let reread_t = &frame.shared.folder_opening.rereads.reread;
    let notif_log_t = &frame.shared.notices.log;
    let notif_model_t = &frame.shared.notices.model;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    let bin_check_t = &frame.shared.delete_recover.bin_check;

    let found = bin_check_t.take_found();
    if !found.is_empty() {
        let to = file_queue::FoldTo { history: file_history_t, pending: notif_pending_t, landing_name: landing_name_t, reread: reread_t };
        if file_queue::fold_bin_check(found, &to, notif_log_t, now) {
            rebuild_notif_model(notif_model_t, &notif_log_t.borrow(), now, &scanned_dir_t.borrow());
        }
    }
    if !bin_check_t.running() && file_queue_t.quiet() && reread_t.borrow().quiet_a_second(now) {
        let asks = file_history_t.borrow_mut().take_bin_asks();
        if !asks.is_empty() {
            bin_check_t.start(asks);
        }
    }
}

fn rejected_count(frame: &Frame<'_>, gen_now: u64) {
    let app = frame.app;
    let state = &frame.shared.delete_recover;
    let local = &state.local;
    let sel_busy_qt = &frame.shared.transfers.busy;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    let empty_for_good_t = &state.empty_for_good;
    let last_sel_open = &local.last_sel_open;
    let last_sel_busy = &local.last_sel_busy;
    let last_rejected_gen = &local.last_rejected_gen;
    let last_confirm_kind = &local.last_confirm_kind;

    {
        let open_now = app.get_sel_open();
        let busy_now = sel_busy_qt.load(Ordering::Relaxed);
        let opened = open_now && !last_sel_open.get();
        let op_done = open_now && last_sel_busy.get() && !busy_now;
        let gen_moved = open_now && last_rejected_gen.get() != gen_now;
        // v0.8.121 (Round-B fix F9 = audit A14): …and the DIALOG-OPEN edge. Nothing bumps the
        // folder generation when Explorer/Finder, a card ingest, a sync client or a second
        // Falcon window writes into ./Rejected while the panel sits open, and there is no
        // filesystem watcher — so the confirm could lead with a big red "8" and then bin 408
        // files (the op re-reads the directory), or announce 8 for a folder emptied externally.
        // One extra read_dir, on an explicit user action that is about to be destructive, and on this
        // thread: the number must be there in the picture the confirm opens in.
        let confirm_opened =
            support::confirm_open_edge(app.get_confirm_kind(), last_confirm_kind.get(), 3);
        last_confirm_kind.set(app.get_confirm_kind());
        let wanted = opened || op_done || gen_moved;
        // v0.8.119 (design-sweep Y45): the count — the confirm leads with the number and the button's
        // enablement is `count > 0`. The headline PHRASE is composed beside it so its singular/plural
        // and its platform trash noun can never disagree with the count they sit next to.
        // R2 (safety round): the folder ON SCREEN is counted, the one the Empty handler recycles.
        // At the confirm's open the folder is listed here and now ([`RejectedCounter::read_now`]): the
        // confirm never leads with a count older than its own opening. At the three moments that come
        // by themselves the listing runs on a thread of its own and this step only asks for it and
        // shows its answer ([`RejectedCounter::step`]): a slow drive never holds the tick for those.
        let shown = if confirm_opened {
            Some(state.rejected.read_now(scanned_dir_t.borrow().as_str()))
        } else {
            state.rejected.step(scanned_dir_t.borrow().as_str(), wanted)
        };
        if let Some(n) = shown {
            app.set_count_bin(n as i32);
            frame.shared.confirm_dialog.tell_empty_title(support::empty_words(empty_for_good_t.get(), n).0);
        }
        if wanted || confirm_opened {
            last_rejected_gen.set(gen_now);
        }
        last_sel_open.set(open_now);
        last_sel_busy.set(busy_now);
    }
}

pub(crate) fn frame_slide(frame: &Frame<'_>, now: Instant, c: usize, cmp_wacc_t: &Cell<i32>) -> bool {
    let app = frame.app;
    let film_t = &frame.shared.thumbnails.film;
    let nav = &frame.shared.navigation;
    let strip = &frame.shared.filmstrip;
    let hd_t = &nav.held_dir;
    let scr_t = &nav.scrubbing;
    let wacc_t = &nav.wheel_accum;
    let li_t = &nav.last_input;
    let film_dragging_t = &strip.film_dragging;
    let film_follow_t = &strip.film_follow;
    let film_target_t = &strip.film_target;

    let tile_slide_live = step_tile_slide(
        app, film_t, now,
        *hd_t.borrow() != 0 || *scr_t.borrow() || film_dragging_t.get() || wacc_t.get() != 0 || cmp_wacc_t.get() != 0,
        tile_slide::Watch {
            current: c, follow: film_follow_t.get(), target: film_target_t.get(),
            cols: app.get_grid_cols(), strip_w: app.get_strip_w(), input: li_t.get(),
        },
    );
    tile_slide_live
}

fn frame_edge(frame: &Frame<'_>, now: Instant, c: usize, len: usize) {
    let app = frame.app;
    let film_t = &frame.shared.thumbnails.film;
    let state = &frame.shared.comparison;
    let compare_t = &state.compare;
    let cmp_a_idx_t = &state.cmp_a_idx;
    let cmp_b_idx_t = &state.cmp_b_idx;
    let film_pos_t = &frame.shared.filmstrip.film_pos;

    step_blue_edge(
        app, film_t, now,
        blue_edge::Stage { current: c, halves: compare_t.get().then(|| (cmp_a_idx_t.get(), cmp_b_idx_t.get())) },
        film_pos_t.get(), len,
    );
}

fn recover_liveness(frame: &Frame<'_>) {
    let app = frame.app;
    let file_history_t = &frame.shared.transfers.file_history; // publishes `can-recover`
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;

    // A delete of the Library's is offered by the Library's own records (`library_file_ops::any_delete`).
    app.set_can_recover(file_history_t.borrow().delete_arm(&scanned_dir_t.borrow()).is_some() || crate::library_file_ops::any_delete());
}

/// Delete round (R41 to R43): the movement's clock, once a tick, after the strip and the grid have placed a
/// landing's slide (`tile_slide.rs`). `gestures`: a held arrow, a scrub, a strip drag or banked wheel notches,
/// which keep the snap at a landing and end a slide at once; so do a drag from the grid and "Interface
/// motion" off, read here. `watch`: what the person could have moved since it began. The tick starts, steps and
/// ends the clock and never writes it to the window: each picture takes it ([`picture_tile_slide`]), so this asks
/// for a picture while one is owed. Whether a slide is running, for the posture.
pub(crate) fn step_tile_slide(app: &MainWindow, film: &Film, now: Instant, gestures: bool, watch: crate::tile_slide::Watch) -> bool {
    let hold = gestures || app.get_sel_dragging() || !app.get_motion_ui();
    let mut slide = film.slide.borrow_mut();
    slide.step(now, hold, watch);
    if slide.owes_picture() {
        app.window().request_redraw();
    }
    slide.live()
}

/// The movement's clock for one picture, drawn at `now` (`window_render.rs`, the "before rendering" hook; a rig
/// calls it after its tick): the tick's curve at the picture's own time (`TileSlide::picture`), written to both
/// clocks when it changed, so the last write is exactly 0 (L48). Whether a slide still runs, for which the caller
/// asks for the next picture.
pub(crate) fn picture_tile_slide(app: &MainWindow, film: &Film, now: Instant) -> bool {
    let Ok(mut slide) = film.slide.try_borrow_mut() else { return false };
    let written = slide.picture(now);
    let live = slide.live();
    drop(slide);
    if let Some(k) = written {
        // One clock today, so the fade ends with the slide. Two properties, so one can be tuned alone.
        app.set_tile_slide_k(k);
        app.set_tile_fade_k(k);
        // The tiles are home: the grid hands a resting pointer to Slint once more, so the tile now under it wears the
        // hover look. A landing during a slide handed it over while the tiles were still on their way, where Slint
        // found another tile or none (`tile_rows::hover_new_tiles`).
        if k == 0.0 {
            if let Some(area) = crate::folder_grid::grid_dock_area(app) {
                crate::tile_rows::hover_new_tiles(app.window(), area);
            }
        }
    }
    live
}

/// Delete round (R46): the blue edge, once a tick, after the strip's and the grid's steps have settled their
/// place and scroll for this frame (`blue_edge.rs`). Nothing to do, and nothing read, unless a photo the person
/// brought back is waiting or an edge is lit. The strip counts when it's on screen (as `tile_slide::seen`
/// reads it), the grid when its step refills (`grid_refills`). The events panel and a sheet cover both, with a
/// click-away over the strip, so the edge waits for them. The sides go to the window only when one changes;
/// when the last goes, so does the pointer's hold, as an unmounted edge can't say it's been left.
pub(crate) fn step_blue_edge(app: &MainWindow, film: &Film, now: Instant, stage: crate::blue_edge::Stage, film_pos: f32, len: usize) {
    let mut edge = film.edge.borrow_mut();
    if !edge.live() {
        return;
    }
    let strip = (!app.get_immersive() && !app.get_empty_state() && app.get_film_visible())
        .then(|| crate::blue_edge::StripView { pos: film_pos, half: app.get_strip_w() / (2.0 * crate::tile_slide::STRIP_PITCH) });
    let grid = folder_grid::grid_refills(app, len).then(|| {
        let cols = app.get_grid_cols().max(1) as usize;
        let leading = if photo_open::pending_edges(app).0 { cols } else { 0 };
        crate::blue_edge::GridView { scroll: film.grid_buttons.get().row_scroll(app), view_h: app.get_grid_vp_h(), cols, leading }
    });
    let covered = app.get_notif_open() || app.get_modal_open();
    if let Some([left, right, top, bottom]) = edge.step(now, stage, strip, grid, app.get_blue_edge_hot(), covered) {
        app.set_blue_edge_left(left);
        app.set_blue_edge_right(right);
        app.set_blue_edge_top(top);
        app.set_blue_edge_bottom(bottom);
        if [left, right, top, bottom] == crate::blue_edge::OFF {
            app.set_blue_edge_hot(false);
        }
    }
}

#[cfg(test)]
#[path = "delete_recover_tests.rs"]
mod tests;
